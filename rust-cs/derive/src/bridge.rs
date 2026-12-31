//! Describe an external type without inspecting its crate or implementing a
//! foreign trait on it. The generated local view uses the normal POD derive.
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Error, Expr, Ident, Member, Result, Token, TypePath, Visibility, braced,
    parse::{Parse, ParseStream},
};

pub(super) struct Bridge {
    visibility: Visibility,
    source: TypePath,
    view: Ident,
    fields: Vec<Field>,
    create: Option<Expr>,
}

struct Field {
    name: Ident,
    ty: TypePath,
    access: Access,
}

enum Access {
    Path(Vec<Member>),
    Methods {
        get: Box<Expr>,
        set: Option<Box<Expr>>,
    },
}

impl Parse for Bridge {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let visibility = input.parse()?;
        let source = input.parse()?;
        input.parse::<Token![as]>()?;
        let view = input.parse()?;
        let body;
        braced!(body in input);
        let mut fields = Vec::new();
        while !body.is_empty() {
            let name: Ident = body.parse()?;
            body.parse::<Token![:]>()?;
            let ty = body.parse()?;
            let access = if body.peek(syn::token::Brace) {
                let methods;
                braced!(methods in body);
                let mut get = None;
                let mut set = None;
                while !methods.is_empty() {
                    let key: Ident = methods.parse()?;
                    let slot = match key.to_string().as_str() {
                        "get" => &mut get,
                        "set" => &mut set,
                        _ => return Err(Error::new(key.span(), "expected get or set")),
                    };
                    if slot.is_some() {
                        return Err(Error::new(key.span(), "duplicate accessor"));
                    }
                    methods.parse::<Token![:]>()?;
                    *slot = Some(Box::new(methods.parse()?));
                    if !methods.is_empty() {
                        methods.parse::<Token![,]>()?;
                    }
                }
                Access::Methods {
                    get: get.ok_or_else(|| Error::new(name.span(), "a getter is required"))?,
                    set,
                }
            } else if body.peek(Token![=]) {
                body.parse::<Token![=]>()?;
                let mut path = vec![body.parse()?];
                while body.peek(Token![.]) {
                    body.parse::<Token![.]>()?;
                    path.push(body.parse()?);
                }
                Access::Path(path)
            } else {
                Access::Path(vec![Member::Named(name.clone())])
            };
            if !body.is_empty() && (body.peek(Token![,]) || matches!(access, Access::Path(_))) {
                body.parse::<Token![,]>()?;
            }
            fields.push(Field { name, ty, access });
        }
        if fields.is_empty() {
            return Err(body.error("a bridge needs at least one field"));
        }
        let mut create = None;
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
            if !input.is_empty() {
                let key: Ident = input.parse()?;
                if key != "create" {
                    return Err(Error::new(key.span(), "expected create"));
                }
                input.parse::<Token![:]>()?;
                create = Some(input.parse()?);
                input.parse::<Option<Token![,]>>()?;
            }
        }
        Ok(Self {
            visibility,
            source,
            view,
            fields,
            create,
        })
    }
}

impl Bridge {
    pub fn expand(self, resource: bool) -> Result<TokenStream> {
        let Self {
            visibility,
            source,
            view,
            fields,
            create,
        } = self;
        let mut declarations = Vec::new();
        let mut reads = Vec::new();
        let mut writes = Vec::new();
        for Field { name, ty, access } in fields {
            declarations.push(quote!(pub #name: #ty));
            match access {
                Access::Path(path) => {
                    reads.push(quote!(#name: source #(.#path)*));
                    writes.push(quote!(source #(.#path)* = view.#name;));
                }
                Access::Methods { get, set } => {
                    reads.push(quote!(#name: {
                        let get: fn(&#source) -> #ty = #get;
                        get(source)
                    }));
                    if let Some(set) = set {
                        writes.push(quote!({
                            let set: fn(&mut #source, #ty) = #set;
                            set(source, view.#name);
                        }));
                    }
                }
            }
        }
        let read = quote!(|source| Self { #(#reads,)* });
        let write = quote!(|source, view| { #(#writes)* });
        let registration = match (resource, writes.is_empty(), create) {
            (true, _, Some(expr)) => {
                return Err(Error::new_spanned(
                    expr,
                    "native resources are created by Rust",
                ));
            }
            (false, true, Some(expr)) => {
                return Err(Error::new_spanned(
                    expr,
                    "a read-only view cannot construct components",
                ));
            }
            (false, false, Some(expr)) => {
                quote!(builder.register_component_adapter_with_constructor::<#source, Self>(#read, #write, #expr))
            }
            (false, false, None) => {
                quote!(builder.register_component_adapter::<#source, Self>(#read, #write))
            }
            (false, true, None) => {
                quote!(builder.register_readonly_component_adapter::<#source, Self>(#read))
            }
            (true, false, None) => {
                quote!(builder.register_resource_adapter::<#source, Self>(#read, #write))
            }
            (true, true, None) => {
                quote!(builder.register_readonly_resource_adapter::<#source, Self>(#read))
            }
        };
        Ok(quote! {
            #[repr(C)]
            #[derive(Clone, Copy, ::rust_cs::CSharpPod)]
            #visibility struct #view {
                #(#declarations,)*
            }
            impl #view {
                /// Register this generated view before loading scripts or generating an editor project.
                #visibility fn register(builder: &mut ::rust_cs_bevy::DynamicBuilder)
                    -> ::core::result::Result<(), ::rust_cs::Error>
                {
                    #registration
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_incomplete_declarations_and_ambiguous_access() {
        for (source, message) in [
            ("C as View {}", "at least one field"),
            ("C as View { a: f32 { set: write } }", "getter is required"),
            (
                "C as View { a: f32 { get: read, get: read } }",
                "duplicate accessor",
            ),
            ("C as View { a: f32 { read: read } }", "expected get or set"),
            ("C as View { a: f32 }, unknown: make", "expected create"),
            (
                "C as View { a: f32 { get: read } }, create: make",
                "read-only",
            ),
        ] {
            let error = syn::parse_str::<Bridge>(source)
                .and_then(|b| b.expand(false))
                .unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
        }
        let bridge = syn::parse_str::<Bridge>("C as View { a: f32 }, create: make").unwrap();
        assert!(
            bridge
                .expand(true)
                .unwrap_err()
                .to_string()
                .contains("created by Rust")
        );
    }
}
