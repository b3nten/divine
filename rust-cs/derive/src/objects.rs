//! Expansion for `#[derive(CSharpObject)]` and `#[csharp]` inherent impls.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{
    Attribute, Data, DeriveInput, FnArg, ImplItem, ItemImpl, PathArguments, Result, ReturnType,
    Type, Visibility,
};

use super::{err, is_lower_snake_case, is_upper_camel_case, pascal_case, unraw};

const RESERVED: &[&str] = &[
    "Host",
    "ScriptHost",
    "Bridge",
    "IRustValue",
    "RustValueAttribute",
    "RustPodAttribute",
    "RustObject",
];
const RESERVED_METHODS: &[&str] = &[
    "Equals",
    "Finalize",
    "GetHashCode",
    "GetType",
    "MemberwiseClone",
    "ReferenceEquals",
    "ToString",
];

pub(super) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let sp = ident.span();
    let raw = ident.to_string();
    let name = unraw(&raw);
    if !input.generics.params.is_empty() || input.generics.where_clause.is_some() {
        return Err(err(sp, "CSharpObject does not support generic types"));
    }
    if !is_upper_camel_case(name) {
        return Err(err(
            sp,
            format!("invalid C# type name `{name}`: expected ASCII UpperCamelCase"),
        ));
    }
    if RESERVED.contains(&name) {
        return Err(err(
            sp,
            format!("C# type name `{name}` is reserved by rust-cs"),
        ));
    }
    match &input.data {
        Data::Struct(_) => {}
        Data::Enum(_) => return Err(err(sp, "CSharpObject needs a struct, not an enum")),
        Data::Union(_) => return Err(err(sp, "CSharpObject needs a struct, not a union")),
    }
    Ok(quote! {
        #[automatically_derived]
        impl ::rust_cs::CSharpObject for #ident {
            const NAME: &'static str = #name;
        }
    })
}

pub(super) fn methods(input: ItemImpl) -> Result<TokenStream> {
    let self_ty = &input.self_ty;
    if input.trait_.is_some() {
        return Err(err(
            self_ty.span(),
            "#[csharp] only supports inherent impls",
        ));
    }
    if !input.generics.params.is_empty() || input.generics.where_clause.is_some() {
        return Err(err(
            self_ty.span(),
            "#[csharp] does not support generic impls",
        ));
    }
    let type_name = object_type(self_ty)?;
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut adds = Vec::new();
    for item in &input.items {
        let ImplItem::Fn(method) = item else { continue };
        if !matches!(method.vis, Visibility::Public(_)) {
            continue;
        }
        let ident = &method.sig.ident;
        let sp = ident.span();
        let raw = ident.to_string();
        let name = unraw(&raw);
        let sig = &method.sig;
        if sig.asyncness.is_some() {
            return Err(err(
                sp,
                format!("method `{raw}` must be synchronous; async is not supported"),
            ));
        }
        if sig.unsafety.is_some() {
            return Err(err(
                sp,
                format!("method `{raw}` must be safe; unsafe is not supported"),
            ));
        }
        if sig.abi.is_some() || sig.variadic.is_some() {
            return Err(err(
                sp,
                format!("method `{raw}` has an unsupported extern or variadic signature"),
            ));
        }
        if !sig.generics.params.is_empty() || sig.generics.where_clause.is_some() {
            return Err(err(sp, format!("method `{raw}` must not be generic")));
        }
        let mut args = sig.inputs.iter();
        let receiver_ok = matches!(args.next(), Some(FnArg::Receiver(r))
            if r.colon_token.is_none() && r.reference.as_ref().is_some_and(|(_, lt)| lt.is_none()));
        if !receiver_ok {
            return Err(err(
                sp,
                format!("method `{raw}` must take `&self` or `&mut self`"),
            ));
        }
        let mut types = Vec::new();
        for arg in args {
            let FnArg::Typed(arg) = arg else {
                return Err(err(
                    sp,
                    format!("method `{raw}` has an unsupported receiver"),
                ));
            };
            if matches!(arg.ty.as_ref(), Type::ImplTrait(_)) {
                return Err(err(
                    arg.ty.span(),
                    format!("method `{raw}` uses impl Trait, which is not supported"),
                ));
            }
            types.push(&arg.ty);
        }
        if types.len() > 3 {
            return Err(err(
                sp,
                format!(
                    "method `{raw}` takes {} arguments; at most 3 are supported",
                    types.len()
                ),
            ));
        }
        if !is_lower_snake_case(name) {
            return Err(err(
                sp,
                format!("invalid C# method name `{raw}`: expected ASCII lower_snake_case"),
            ));
        }
        let csharp_name = pascal_case(name);
        if csharp_name == type_name {
            let message = format!(
                "method `{name}` maps to `{csharp_name}`, which collides with the enclosing type `{type_name}`"
            );
            return Err(err(sp, message));
        }
        if RESERVED_METHODS.contains(&csharp_name.as_str()) {
            return Err(err(
                sp,
                format!(
                    "method `{name}` maps to `{csharp_name}`, which is reserved by System.Object"
                ),
            ));
        }
        if let Some((_, previous)) = seen.iter().find(|(seen, _)| seen == &csharp_name) {
            return Err(err(
                sp,
                format!("duplicate C# method `{csharp_name}` from `{previous}` and `{name}`"),
            ));
        }
        seen.push((csharp_name, name.to_owned()));
        let names: Vec<_> = (0..types.len()).map(|i| format_ident!("a{i}")).collect();
        let ret = match &sig.output {
            ReturnType::Default => quote!(()),
            ReturnType::Type(_, ty) if matches!(ty.as_ref(), Type::ImplTrait(_)) => {
                return Err(err(
                    ty.span(),
                    format!("method `{raw}` uses impl Trait, which is not supported"),
                ));
            }
            ReturnType::Type(_, ty) => quote!(#ty),
        };
        let cfgs: Vec<&Attribute> = method
            .attrs
            .iter()
            .filter(|a| a.path().is_ident("cfg"))
            .collect();
        adds.push(quote! {
            #(#cfgs)*
            methods.add::<(#(#types,)*), #ret>(#name, |object, (#(#names,)*)| Self::#ident(object #(, #names)*))?;
        });
    }
    let cfgs: Vec<&Attribute> = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("cfg"))
        .collect();
    Ok(quote! {
        #input
        #(#cfgs)*
        #[automatically_derived]
        impl ::rust_cs::__private::ObjectMethods for #self_ty {
            fn bind(methods: &mut ::rust_cs::__private::Methods<'_, Self>) -> ::core::result::Result<(), ::rust_cs::Error> {
                #(#adds)*
                ::core::result::Result::Ok(())
            }
        }
    })
}

fn object_type(ty: &Type) -> Result<String> {
    let Type::Path(path) = ty else {
        return Err(err(ty.span(), "#[csharp] requires a plain object type"));
    };
    let plain = path.qself.is_none()
        && !path.path.segments.is_empty()
        && path
            .path
            .segments
            .iter()
            .all(|s| matches!(s.arguments, PathArguments::None));
    if !plain {
        return Err(err(
            ty.span(),
            "#[csharp] does not support generic or qualified object types",
        ));
    }
    let raw = path.path.segments.last().unwrap().ident.to_string();
    Ok(unraw(&raw).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn derive_out(source: &str) -> Result<String> {
        derive(syn::parse_str(source)?).map(|t| t.to_string().replace(' ', ""))
    }
    fn methods_out(source: &str) -> Result<String> {
        methods(syn::parse_str(source)?).map(|t| t.to_string().replace(' ', ""))
    }
    fn error(result: Result<String>) -> String {
        result.expect_err("expected error").to_string()
    }

    #[test]
    fn derive_names_and_rejects_invalid_types() {
        let out = derive_out("struct r#Player { health: f32 }").unwrap();
        assert!(
            out.contains(
                r#"impl::rust_cs::CSharpObjectforr#Player{constNAME:&'staticstr="Player";}"#
            ),
            "{out}"
        );
        for source in ["struct Marker;", "struct Counter(u32);", "struct Empty {}"] {
            assert!(derive_out(source).is_ok(), "{source}");
        }
        for name in RESERVED {
            let message = error(derive_out(&format!("struct {name} {{ x: i32 }}")));
            assert!(message.contains("reserved"), "{name}: {message}");
        }
        for (source, expected) in [
            ("enum Mode { A }", "struct"),
            ("union Bits { x: u32 }", "struct"),
            ("struct Generic<T> { x: T }", "generic"),
            ("struct player { x: i32 }", "UpperCamelCase"),
        ] {
            let message = error(derive_out(source));
            assert!(message.contains(expected), "{source}: {message}");
        }
    }

    #[test]
    fn expands_public_methods_and_skips_the_rest() {
        let out = methods_out(
            r#"
            #[cfg(unix)]
            impl Player {
                pub fn damage(&mut self, amount: f32) { self.health -= amount; }
                pub fn is_alive(&self) -> bool { self.health > 0.0 }
                pub fn rename(&mut self, name: String, id: u64, active: bool) {}
                pub fn r#type(&self) {}
                #[cfg(target_os = "linux")]
                pub fn platform(&self) {}
                fn secret(self) {}
                pub(crate) async fn scoped(&self) {}
            }"#,
        )
        .unwrap();
        for needle in [
            "implPlayer{pubfndamage",
            "impl::rust_cs::__private::ObjectMethodsforPlayer",
            "fnbind(methods:&mut::rust_cs::__private::Methods<'_,Self>)->::core::result::Result<(),::rust_cs::Error>",
            r#"methods.add::<(f32,),()>("damage",|object,(a0,)|Self::damage(object,a0))?;"#,
            r#"methods.add::<(),bool>("is_alive",|object,()|Self::is_alive(object))?;"#,
            r#"methods.add::<(String,u64,bool,),()>("rename",|object,(a0,a1,a2,)|Self::rename(object,a0,a1,a2))?;"#,
            r#"methods.add::<(),()>("type",|object,()|Self::r#type(object))?;"#,
            r#"#[cfg(target_os="linux")]methods.add::<(),()>("platform",|object,()|Self::platform(object))?;"#,
        ] {
            assert!(out.contains(needle), "missing {needle:?} in {out}");
        }
        assert!(!out.contains("\"secret\"") && !out.contains("\"scoped\""));
        assert_eq!(out.matches("methods.add").count(), 5, "{out}");
        assert_eq!(out.matches("#[cfg(unix)]").count(), 2, "{out}");
    }

    #[test]
    fn rejects_unsupported_signatures_and_ambiguous_names() {
        for (source, expected) in [
            ("impl Trait for Player { fn f(&self) {} }", "inherent"),
            ("impl<T> Player<T> { pub fn f(&self) {} }", "generic"),
            (
                "impl Player { pub fn make() -> Player { todo!() } }",
                "&self",
            ),
            ("impl Player { pub fn consume(self) {} }", "&self"),
            ("impl Player { pub fn boxed(self: Box<Self>) {} }", "&self"),
            (
                "impl Player { pub fn static_ref(&'static self) {} }",
                "&self",
            ),
            ("impl Player { pub async fn run(&self) {} }", "synchronous"),
            ("impl Player { pub unsafe fn raw(&self) {} }", "unsafe"),
            ("impl Player { pub extern \"C\" fn c(&self) {} }", "extern"),
            (
                "impl Player { pub fn generic<T>(&self, x: T) {} }",
                "generic",
            ),
            (
                "impl Player { pub fn many(&self, a: i32, b: i32, c: i32, d: i32) {} }",
                "at most 3",
            ),
            ("impl Player { pub fn Bad(&self) {} }", "lower_snake_case"),
            (
                "impl Player { pub fn player(&self) {} }",
                "collides with the enclosing type",
            ),
            (
                "impl Player { pub fn to_string(&self) {} }",
                "System.Object",
            ),
            (
                "impl Player { pub fn foo(&self) {} pub fn foo(&self) {} }",
                "duplicate",
            ),
            (
                "impl Player { pub fn f(&self, x: impl Into<f32>) {} }",
                "impl Trait",
            ),
            ("impl &Player { pub fn f(&self) {} }", "object type"),
        ] {
            let message = error(methods_out(source));
            assert!(message.contains(expected), "{source}: {message}");
        }
    }
}
