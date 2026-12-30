//! Expansion for `#[derive(CSharpPod)]`.

use proc_macro2::TokenStream;
use syn::spanned::Spanned;
use syn::{Attribute, DeriveInput, Field, Meta, Token, Type, punctuated::Punctuated};

use super::{contains_ident, err, expand_with};

const POD_PRIMITIVES: &[&str] = &["i32", "u32", "i64", "u64", "f32", "f64"];

pub(super) fn derive(input: &DeriveInput) -> syn::Result<TokenStream> {
    expand_with(input, true)
}

/// Requires exactly one `#[repr(C)]` attribute and rejects `packed`/`align`.
pub(super) fn validate_repr(input: &DeriveInput) -> syn::Result<()> {
    let sp = input.ident.span();
    let reprs: Vec<&Attribute> = input
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("repr"))
        .collect();
    for attr in &reprs {
        if let Meta::List(list) = &attr.meta {
            if contains_ident(&list.tokens, "packed") {
                return Err(err(
                    attr.span(),
                    "CSharpPod does not support packed structs",
                ));
            }
            if contains_ident(&list.tokens, "align") {
                return Err(err(
                    attr.span(),
                    "CSharpPod does not support special alignment or repr(align)",
                ));
            }
        }
    }
    let exactly_repr_c = || err(sp, "CSharpPod requires exactly #[repr(C)]");
    if reprs.len() != 1 {
        return Err(exactly_repr_c());
    }
    let attr = reprs[0];
    let metas = attr
        .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        .map_err(|_| exactly_repr_c())?;
    let mut metas = metas.iter();
    let is_c = matches!(metas.next(), Some(Meta::Path(path)) if path.is_ident("C"));
    if !is_c || metas.next().is_some() {
        return Err(exactly_repr_c());
    }
    Ok(())
}

/// Restricts field types syntactically to the six supported primitive names.
/// The generated `assert_pod_field` call verifies the resolved field type.
pub(super) fn validate_field_type(field: &Field) -> syn::Result<()> {
    let ty = &field.ty;
    let simple_ident = match ty {
        Type::Path(path)
            if path.qself.is_none()
                && path.path.leading_colon.is_none()
                && path.path.segments.len() == 1 =>
        {
            let segment = path.path.segments.first().unwrap();
            matches!(segment.arguments, syn::PathArguments::None).then_some(&segment.ident)
        }
        _ => None,
    };
    let supported = simple_ident
        .is_some_and(|ident| POD_PRIMITIVES.iter().any(|primitive| ident == *primitive));
    if supported {
        Ok(())
    } else {
        Err(err(
            ty.span(),
            format!(
                "CSharpPod fields must be one of the primitive types i32, u32, i64, u64, f32 or f64, not `{}`",
                quote::quote!(#ty)
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expansion(source: &str) -> syn::Result<String> {
        let input: DeriveInput = syn::parse_str(source)?;
        derive(&input).map(|tokens| tokens.to_string().replace(' ', ""))
    }

    fn failure(source: &str) -> String {
        expansion(source).expect_err("expected failure").to_string()
    }

    #[test]
    fn expands_csharp_type_and_pod_contract() {
        let out = expansion("#[repr(C)] struct Position { pub x: f32, pub y: f32 }").unwrap();
        for needle in [
            "impl::rust_cs::CSharpTypeforPosition{",
            r#"constNAME:&'staticstr="Position""#,
            r#"field::<f32>("X")"#,
            r#"field::<f32>("Y")"#,
            r#"write_field::<f32>(&self.x,out)?"#,
            r#"read_field::<f32>(cursor)?"#,
            "constPOD:::core::option::Option<::rust_cs::__private::PodLayout>=::core::option::Option::Some(::rust_cs::__private::PodLayout{size:::core::mem::size_of::<Self>(),offsets:&[::core::mem::offset_of!(Self,x),::core::mem::offset_of!(Self,y)],})",
            "const_:()={",
            "::rust_cs::__private::assert_pod_field::<f32>();",
            "CSharpPodstructscannothavepadding",
            "unsafeimpl::rust_cs::CSharpPodforPosition{}",
        ] {
            assert!(out.contains(needle), "missing {needle:?} in {out}");
        }
        let at = |name: &str| out.find(name).unwrap();
        assert!(at("offset_of!(Self,x)") < at("offset_of!(Self,y)"));
    }

    #[test]
    fn csharp_type_derive_does_not_emit_pod_contract() {
        let input: DeriveInput = syn::parse_str("struct Position { pub x: f32 }").unwrap();
        let out = crate::expand(&input).unwrap().to_string().replace(' ', "");
        assert!(!out.contains("constPOD"), "{out}");
        assert!(!out.contains("CSharpPod"), "{out}");
        assert!(!out.contains("assert_pod_field"), "{out}");
    }

    #[test]
    fn accepts_all_supported_primitives_and_raw_field_names() {
        let out = expansion(
            "#[repr(C)] struct Numbers { pub a: i32, pub b: u32, pub c: i64, pub d: u64, pub e: f32, pub f: f64 }",
        )
        .unwrap();
        for primitive in POD_PRIMITIVES {
            let needle = format!("assert_pod_field::<{primitive}>();");
            assert!(out.contains(&needle), "missing {needle:?} in {out}");
        }
        assert!(expansion("#[repr(C,)] struct One { pub x: f32 }").is_ok());
        let raw = expansion("#[repr(C)] struct Raw { pub r#type: i32 }").unwrap();
        assert!(raw.contains("offset_of!(Self,r#type)"), "{raw}");
        assert!(raw.contains(r#"field::<i32>("Type")"#), "{raw}");
    }

    #[test]
    fn rejects_invalid_pod_inputs() {
        let cases = [
            ("struct Position { pub x: f32 }", "repr(C)"),
            (
                "#[repr(transparent)] struct Position { pub x: f32 }",
                "repr(C)",
            ),
            ("#[repr(C, u8)] struct Position { pub x: f32 }", "repr(C)"),
            (
                "#[repr(C)] #[repr(C)] struct Position { pub x: f32 }",
                "repr(C)",
            ),
            (
                "#[repr(C)] #[repr(transparent)] struct Position { pub x: f32 }",
                "repr(C)",
            ),
            ("#[repr(packed)] struct Position { pub x: f32 }", "packed"),
            (
                "#[repr(C, packed)] struct Position { pub x: f32 }",
                "packed",
            ),
            (
                "#[repr(C, packed(2))] struct Position { pub x: f32 }",
                "packed",
            ),
            ("#[repr(align(8))] struct Position { pub x: f32 }", "align"),
            (
                "#[repr(C, align(8))] struct Position { pub x: f32 }",
                "align",
            ),
            (
                "#[repr(C)] #[repr(align(8))] struct Position { pub x: f32 }",
                "align",
            ),
            (
                "#[repr(C)] struct Position { pub x: bool }",
                "primitive types i32, u32, i64, u64, f32 or f64",
            ),
            (
                "#[repr(C)] struct Position { pub x: u8 }",
                "primitive types i32, u32, i64, u64, f32 or f64",
            ),
            (
                "#[repr(C)] struct Position { pub x: usize }",
                "primitive types i32, u32, i64, u64, f32 or f64",
            ),
            (
                "#[repr(C)] struct Position { pub x: String }",
                "primitive types i32, u32, i64, u64, f32 or f64",
            ),
            (
                "#[repr(C)] struct Position { pub x: [f32; 2] }",
                "primitive types i32, u32, i64, u64, f32 or f64",
            ),
            (
                "#[repr(C)] struct Position { pub x: &'static f32 }",
                "primitive types i32, u32, i64, u64, f32 or f64",
            ),
            (
                "#[repr(C)] struct Position { pub x: core::primitive::i32 }",
                "primitive types i32, u32, i64, u64, f32 or f64",
            ),
            ("#[repr(C)] struct Position { x: f32 }", "public"),
            ("#[repr(C)] struct Position<T> { pub x: T }", "generic"),
            ("#[repr(C)] struct Position(pub f32);", "tuple"),
            ("#[repr(C)] struct Position;", "unit"),
            ("#[repr(C)] struct Position {}", "at least one field"),
            ("#[repr(C)] enum Mode { A }", "enum"),
            ("#[repr(C)] union Bits { pub x: u32 }", "union"),
            ("#[repr(C)] struct player { pub x: f32 }", "UpperCamelCase"),
            (
                "#[repr(C)] struct Position { pub camelCase: f32 }",
                "lower_snake_case",
            ),
            (
                "#[repr(C)] struct Position { pub position: f32 }",
                "collides with the enclosing type",
            ),
            (
                "#[repr(C)] struct Position { pub x: f32, pub r#x: f32 }",
                "duplicate",
            ),
            (
                "#[repr(C)] struct RustPodAttribute { pub x: f32 }",
                "reserved",
            ),
        ];
        for (source, expected) in cases {
            let message = failure(source);
            assert!(
                message.contains(expected),
                "{source}: expected {expected:?} in {message}"
            );
        }
    }
}
