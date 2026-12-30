//! Derive macros for `rust_cs::CSharpType` and `rust_cs::CSharpPod`.

mod bridge;
mod objects;
mod pod;

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2, TokenTree};
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, Result, spanned::Spanned};

/// Define a numeric view of an external Bevy component. Call
/// `View::register(&mut builder)?` before loading scripts.
#[proc_macro]
pub fn bridge_component(input: TokenStream) -> TokenStream {
    syn::parse::<bridge::Bridge>(input)
        .and_then(|bridge| bridge.expand(false))
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

/// Define a numeric view of an existing Bevy resource. Fields accept
/// paths or getter/setter functions. A getter-only view is read-only.
#[proc_macro]
pub fn bridge_resource(input: TokenStream) -> TokenStream {
    syn::parse::<bridge::Bridge>(input)
        .and_then(|bridge| bridge.expand(true))
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

/// Name a Rust-owned type for use with `#[csharp]` and `ObjectStore`.
#[proc_macro_derive(CSharpObject)]
pub fn derive_csharp_object(input: TokenStream) -> TokenStream {
    syn::parse(input)
        .and_then(objects::derive)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

/// Expose the public instance methods of one inherent impl to C#.
#[proc_macro_attribute]
pub fn csharp(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return Error::new(Span::call_site(), "#[csharp] takes no arguments")
            .into_compile_error()
            .into();
    }
    syn::parse(item)
        .and_then(objects::methods)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

/// Derives `rust_cs::CSharpType` and `rust_cs::CSharpPod` for a non-generic
/// `#[repr(C)]` struct of public `Copy` numeric primitive fields with no padding.
#[proc_macro_derive(CSharpPod)]
pub fn derive_csharp_pod(input: TokenStream) -> TokenStream {
    syn::parse::<DeriveInput>(input)
        .and_then(|input| pod::derive(&input))
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

/// Derives `rust_cs::CSharpType` for a named, non-generic struct with public
/// fields. ASCII `lower_snake_case` fields map to PascalCase C# fields.
#[proc_macro_derive(CSharpType)]
pub fn derive_csharp_type(input: TokenStream) -> TokenStream {
    syn::parse::<DeriveInput>(input)
        .and_then(|input| expand(&input))
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn expand(input: &DeriveInput) -> Result<TokenStream2> {
    expand_with(input, false)
}

pub(crate) fn expand_with(input: &DeriveInput, pod: bool) -> Result<TokenStream2> {
    let ident = &input.ident;
    let sp = ident.span();
    let raw_type = ident.to_string();
    let type_name = unraw(&raw_type);
    let derive_name = if pod { "CSharpPod" } else { "CSharpType" };

    if !input.generics.params.is_empty() || input.generics.where_clause.is_some() {
        return Err(err(
            sp,
            format!("{derive_name} does not support generic structs"),
        ));
    }
    if let Some(attr) = input.attrs.iter().find(|attr| is_packed(attr)) {
        let sp = attr.span();
        return Err(err(
            sp,
            format!("{derive_name} does not support packed structs"),
        ));
    }
    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) if !fields.named.is_empty() => Ok(&fields.named),
            Fields::Named(_) => Err(err(sp, format!("{derive_name} needs at least one field"))),
            Fields::Unnamed(_) => Err(err(
                sp,
                format!("{derive_name} needs named fields, not a tuple struct"),
            )),
            Fields::Unit => Err(err(
                sp,
                format!("{derive_name} needs named fields, not a unit struct"),
            )),
        },
        Data::Enum(_) => Err(err(
            sp,
            format!("{derive_name} needs a struct, not an enum"),
        )),
        Data::Union(_) => Err(err(
            sp,
            format!("{derive_name} needs a struct, not a union"),
        )),
    }?;

    let mut errors: Option<Error> = None;
    let mut push = |error: Error| match &mut errors {
        Some(existing) => existing.combine(error),
        None => errors = Some(error),
    };
    if !is_upper_camel_case(type_name) {
        let message = format!("invalid C# type name `{type_name}`: expected ASCII UpperCamelCase");
        push(err(sp, message));
    } else if matches!(
        type_name,
        "Host"
            | "ScriptHost"
            | "Bridge"
            | "IRustValue"
            | "RustValueAttribute"
            | "RustPodAttribute"
            | "RustObject"
    ) {
        let message = format!("C# type name `{type_name}` is reserved by rust-cs");
        push(err(sp, message));
    }

    let mut seen: Vec<(String, String)> = Vec::with_capacity(fields.len());
    let mut defs = Vec::with_capacity(fields.len());
    let mut writes = Vec::with_capacity(fields.len());
    let mut reads = Vec::with_capacity(fields.len());
    let mut pod_fields: Vec<(&syn::Ident, &syn::Type)> = Vec::with_capacity(fields.len());
    for field in fields {
        let field_ident = field.ident.as_ref().expect("named fields have identifiers");
        let sp = field_ident.span();
        let raw_name = field_ident.to_string();
        let rust_name = unraw(&raw_name);
        let ty = &field.ty;
        if !matches!(&field.vis, syn::Visibility::Public(_)) {
            let message = format!(
                "field `{field_ident}` must be public; {derive_name} requires public fields"
            );
            push(err(sp, message));
        }
        if pod && let Err(error) = pod::validate_field_type(field) {
            push(error);
        }
        if !is_lower_snake_case(rust_name) {
            let message =
                format!("invalid field name `{raw_name}`: expected ASCII lower_snake_case");
            push(err(sp, message));
            continue;
        }
        let csharp_name = pascal_case(rust_name);
        if csharp_name == type_name {
            let message = format!(
                "field `{rust_name}` maps to `{csharp_name}`, which collides with the enclosing type `{type_name}`"
            );
            push(err(sp, message));
        }
        if let Some((_, previous)) = seen.iter().find(|(name, _)| name == &csharp_name) {
            let message =
                format!("duplicate C# field `{csharp_name}` from `{previous}` and `{rust_name}`");
            push(err(sp, message));
        }
        seen.push((csharp_name.clone(), rust_name.to_owned()));
        if pod {
            pod_fields.push((field_ident, ty));
        }
        defs.push(quote! { ::rust_cs::__private::field::<#ty>(#csharp_name) });
        writes.push(quote! { ::rust_cs::__private::write_field::<#ty>(&self.#field_ident, out)?; });
        reads.push(quote! { #field_ident: ::rust_cs::__private::read_field::<#ty>(cursor)?, });
    }
    if let Some(error) = errors {
        return Err(error);
    }
    if pod {
        pod::validate_repr(input)?;
    }

    let (pod_const, pod_extras) = if pod {
        let (names, types): (Vec<_>, Vec<_>) = pod_fields.into_iter().unzip();
        let metadata = quote! {
            const POD: ::core::option::Option<::rust_cs::__private::PodLayout> =
                ::core::option::Option::Some(::rust_cs::__private::PodLayout {
                    size: ::core::mem::size_of::<Self>(),
                    offsets: &[#(::core::mem::offset_of!(Self, #names)),*],
                });
        };
        let checks = quote! {
            const _: () = {
                #(::rust_cs::__private::assert_pod_field::<#types>();)*
                ::core::assert!(
                    0 #(+ ::core::mem::size_of::<#types>())* == ::core::mem::size_of::<#ident>(),
                    "CSharpPod structs cannot have padding"
                );
            };
            // SAFETY: repr(C), sealed numeric fields and the size assertion
            // mean all bytes are initialized and every bit pattern is valid.
            #[automatically_derived]
            unsafe impl ::rust_cs::CSharpPod for #ident {}
        };
        (metadata, checks)
    } else {
        (quote!(), quote!())
    };

    Ok(quote! {
        #[automatically_derived]
        impl ::rust_cs::CSharpType for #ident {
            const NAME: &'static str = #type_name;
            const FIELDS: &'static [::rust_cs::__private::Field] = &[#(#defs),*];
            #pod_const
            fn write_fields(&self, out: &mut ::std::vec::Vec<u8>) -> ::core::result::Result<(), ::rust_cs::Error> {
                #(#writes)*
                ::core::result::Result::Ok(())
            }
            fn read_fields(
                cursor: &mut ::rust_cs::__private::Cursor<'_>,
            ) -> ::core::result::Result<Self, ::rust_cs::Error> {
                ::core::result::Result::Ok(Self { #(#reads)* })
            }
        }
        #pod_extras
    })
}

fn err(span: Span, message: impl std::fmt::Display) -> Error {
    Error::new(span, message)
}

fn unraw(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

fn is_packed(attr: &syn::Attribute) -> bool {
    attr.path().is_ident("repr")
        && matches!(&attr.meta, syn::Meta::List(list) if contains_ident(&list.tokens, "packed"))
}

fn contains_ident(tokens: &TokenStream2, name: &str) -> bool {
    tokens.clone().into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == name,
        TokenTree::Group(group) => contains_ident(&group.stream(), name),
        _ => false,
    })
}

/// `[a-z][a-z0-9]*` parts joined by single underscores.
fn is_lower_snake_case(name: &str) -> bool {
    !name.is_empty()
        && name.split('_').all(|part| {
            let mut bytes = part.bytes();
            matches!(bytes.next(), Some(b'a'..=b'z'))
                && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

fn pascal_case(name: &str) -> String {
    let mut result = String::with_capacity(name.len());
    for part in name.split('_') {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            result.push(first.to_ascii_uppercase());
            result.extend(chars);
        }
    }
    result
}

fn is_upper_camel_case(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b'A'..=b'Z')) && bytes.all(|byte| byte.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;
    const REJECTED: &str = "\
struct player { pub x: i32 }|UpperCamelCase
struct _Player { pub x: i32 }|UpperCamelCase
struct Player_Name { pub x: i32 }|UpperCamelCase
struct Café { pub x: i32 }|UpperCamelCase
struct r#player { pub x: i32 }|UpperCamelCase
struct Host { pub x: i32 }|reserved
struct ScriptHost { pub x: i32 }|reserved
struct Bridge { pub x: i32 }|reserved
struct IRustValue { pub x: i32 }|reserved
struct RustValueAttribute { pub x: i32 }|reserved
struct Bad { pub camelCase: i32 }|lower_snake_case
struct Bad { pub _x: i32 }|lower_snake_case
struct Bad { pub x__y: i32 }|lower_snake_case
struct Secret { pub visible: i32, hidden: i32 }|public
struct Scoped { pub(crate) value: i32 }|public
struct Vec2 { pub vec2: f32 }|collides with the enclosing type
struct Dup { pub foo: i32, pub r#foo: i32 }|duplicate
enum Mode { A }|enum
union Bits { value: u32 }|union
struct Tuple(i32);|tuple
struct Unit;|unit
struct Empty {}|at least one field
struct Generic<T> { pub x: T }|generic
struct Borrowed<'a> { pub x: &'a str }|generic
struct ConstGeneric<const N: usize> { pub x: [u8; N] }|generic
struct WhereClause where i32: Copy { pub x: i32 }|generic
#[repr(packed)] struct Packed { pub x: i32 }|packed
#[repr(C, packed)] struct Packed { pub x: i32 }|packed
#[repr(packed(2))] struct Packed { pub x: i32 }|packed";

    fn cases(table: &str) -> impl Iterator<Item = (&str, &str)> {
        table.lines().map(|line| line.split_once('|').unwrap())
    }

    fn expansion(source: &str) -> Result<String> {
        let input: DeriveInput = syn::parse_str(source)?;
        expand(&input).map(|tokens| tokens.to_string().replace(' ', ""))
    }

    fn failure(source: &str) -> String {
        let error = expansion(source).expect_err("expected failure");
        error.into_compile_error().to_string()
    }

    #[test]
    fn expands_named_fields_in_declaration_order() {
        let tokens = expansion(
            "struct Player { pub position: Vec2, pub health: i32, pub label: crate::Text, pub r#type: bool }",
        )
        .unwrap();
        for needle in [
            "impl::rust_cs::CSharpTypeforPlayer",
            "constNAME:&'staticstr=\"Player\"",
            "field::<Vec2>(\"Position\")",
            "field::<i32>(\"Health\")",
            "field::<crate::Text>(\"Label\")",
            "field::<bool>(\"Type\")",
            "write_field::<Vec2>(&self.position,out)?",
            "write_field::<bool>(&self.r#type,out)?",
            "r#type:::rust_cs::__private::read_field::<bool>(cursor)?",
        ] {
            assert!(tokens.contains(needle), "missing {needle:?} in {tokens}");
        }
        let at = |name: &str| tokens.find(name).unwrap();
        assert!(at("\"Position\"") < at("\"Health\"") && at("\"Health\"") < at("\"Type\""));
    }

    #[test]
    fn names_validate_and_map_to_csharp_case() {
        for (rust, csharp) in [("a", "A"), ("get_x", "GetX"), ("a1_b2c", "A1B2c")] {
            assert!(is_lower_snake_case(rust), "{rust}");
            assert_eq!(pascal_case(rust), csharp);
        }
        for name in ["", "GetX", "_x", "x_", "x__y", "1x", "x_1", "x-y", "x_Y"] {
            assert!(!is_lower_snake_case(name), "{name}");
        }
        for name in ["", "2Player", "Player_Name", "Pla¥er", "r#Player"] {
            assert!(!is_upper_camel_case(name), "{name}");
        }
        for (source, name) in [
            ("struct Player { pub x: i32 }", "Player"),
            ("struct Vec2 { pub x: i32 }", "Vec2"),
            ("struct r#Player { pub x: i32 }", "Player"),
        ] {
            let output = expansion(source).unwrap();
            let needle = format!(r#"constNAME:&'staticstr="{name}""#);
            assert!(output.contains(&needle), "{output}");
        }
    }

    #[test]
    fn rejects_invalid_inputs() {
        for (source, expected) in cases(REJECTED) {
            let error = failure(source);
            assert!(error.contains(expected), "{source}: {error}");
        }
        let error = failure("struct Broken { Bad: i32, hidden: i32 }");
        assert!(error.contains("lower_snake_case"), "{error}");
        assert!(error.contains("public"), "{error}");
        assert!(error.contains("hidden"), "{error}");
        for source in [
            "#[repr(C)] struct Plain { pub x: i32 }",
            "#[repr(align(8))] struct Aligned { pub x: i32 }",
            "#[doc = \"packed\"] struct Documented { pub x: i32 }",
        ] {
            assert!(expansion(source).is_ok(), "{source}");
        }
    }
}
