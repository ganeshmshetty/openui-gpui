//! `#[derive(OpenUITool)]`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput};

use crate::attr::OpenUiAttr;
use crate::fields::{Owner, defs_tokens, parse_fields, props_tokens};
use crate::names::{doc_text, to_snake_case, unraw, validate_tool_name};

/// Expands the tool derive.
pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "an OpenUI tool cannot be generic",
        ));
    }
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            input,
            "#[derive(OpenUITool)] applies to a struct with named fields",
        ));
    };
    let attr = OpenUiAttr::parse(&input.attrs)?;
    attr.reject(
        &["rename", "default", "skip", "inline", "integer", "actions"],
        "a tool",
    )?;
    let fields = parse_fields(data, Owner::Tool)?;
    let ident = &input.ident;
    let name_span = attr
        .name
        .as_ref()
        .map_or_else(|| input.ident.span(), |name| name.span());
    let name = attr
        .name
        .as_ref()
        .map(|name| name.value())
        .unwrap_or_else(|| to_snake_case(&unraw(&input.ident)));
    validate_tool_name(&name).map_err(|error| syn::Error::new(name_span, error.to_string()))?;
    let description = attr
        .description
        .as_ref()
        .map(|description| description.value())
        .or_else(|| doc_text(&input.attrs));
    let description_tokens = match &description {
        Some(description) => quote! { ::std::option::Option::Some(#description.to_owned()) },
        None => quote! { ::std::option::Option::None },
    };
    let output = match &attr.returns {
        Some(returns) => quote! {
            <#returns as ::openui_gpui::typed::OpenUiPropType>::openui_inline_schema()
        },
        None => quote! { ::openui_gpui::OrderedJson::Object(::openui_gpui::OrderedObject::new()) },
    };
    let props = props_tokens(&fields, true);
    let defs = defs_tokens(&fields);

    Ok(quote! {
        impl #ident {
            #[doc(hidden)]
            fn __openui_props() -> ::std::vec::Vec<::openui_gpui::typed::TypedProp> {
                #props
                __openui_props
            }
        }

        impl ::openui_gpui::typed::OpenUiToolSchema for #ident {
            fn tool_spec() -> ::openui_gpui::typed::ToolSpec {
                ::openui_gpui::typed::ToolSpec {
                    name: #name.to_owned(),
                    description: #description_tokens,
                    input_schema: ::openui_gpui::typed::tool_object_schema(
                        &<Self>::__openui_props(),
                    ),
                    output_schema: #output,
                }
            }

            fn openui_tool_defs(__openui_defs: &mut ::openui_gpui::typed::Defs) {
                #defs
            }
        }
    })
}
