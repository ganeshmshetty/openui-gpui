//! `#[derive(OpenUIComponent)]`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput};

use crate::attr::OpenUiAttr;
use crate::fields::{Owner, decode_tokens, defs_tokens, parse_fields, props_tokens};
use crate::names::{doc_text, unraw, validate_type_name};

/// Expands the component derive.
pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "an OpenUI component cannot be generic; children are `OpenUiChildren` or a typed `Vec<Child>`",
        ));
    }
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            input,
            "#[derive(OpenUIComponent)] applies to a struct with named fields",
        ));
    };
    let attr = OpenUiAttr::parse(&input.attrs)?;
    attr.reject(
        &[
            "rename", "default", "skip", "inline", "integer", "returns", "actions",
        ],
        "a component",
    )?;
    if attr.inline {
        return Err(syn::Error::new(
            input.ident.span(),
            "components are always named; `inline` applies to models",
        ));
    }
    let fields = parse_fields(data, Owner::Component)?;

    let name_span = attr
        .name
        .as_ref()
        .map_or_else(|| input.ident.span(), |name| name.span());
    let name = attr
        .name
        .as_ref()
        .map(|name| name.value())
        .unwrap_or_else(|| unraw(&input.ident));
    validate_type_name(&name, "component", true)
        .map_err(|error| syn::Error::new(name_span, error.to_string()))?;

    let description = attr
        .description
        .as_ref()
        .map(|description| description.value())
        .or_else(|| doc_text(&input.attrs));
    let description_tokens = match &description {
        Some(description) => quote! { ::std::option::Option::Some(#description.to_owned()) },
        None => quote! { ::std::option::Option::None },
    };

    let ident = &input.ident;
    let props = props_tokens(&fields, false);
    let defs = defs_tokens(&fields);
    let decode = decode_tokens(
        &fields,
        &syn::Ident::new("props", proc_macro2::Span::call_site()),
    );

    Ok(quote! {
        impl #ident {
            #[doc(hidden)]
            fn __openui_props() -> ::std::vec::Vec<::openui_gpui::typed::TypedProp> {
                #props
                __openui_props
            }

            /// Decodes evaluated props into this component's typed fields.
            pub fn from_props(
                props: &::openui_gpui::PropMap,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                ::std::result::Result::Ok(Self { #decode })
            }
        }

        impl ::openui_gpui::typed::OpenUiComponentSchema for #ident {
            fn openui_name() -> &'static str {
                #name
            }

            fn component_spec() -> ::openui_gpui::typed::ComponentSpec {
                ::openui_gpui::typed::ComponentSpec::new(
                    #name,
                    #description_tokens,
                    <Self>::__openui_props(),
                )
            }

            fn component_from_props(
                props: &::openui_gpui::PropMap,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                <Self>::from_props(props)
            }

            fn openui_component_defs(__openui_defs: &mut ::openui_gpui::typed::Defs) {
                if !__openui_defs.enter(Self::openui_name()) {
                    return;
                }
                #defs
                __openui_defs.define(
                    Self::openui_name(),
                    <Self as ::openui_gpui::typed::OpenUiComponentSchema>::component_spec().schema(),
                );
            }
        }

        impl ::openui_gpui::typed::OpenUiPropType for #ident {
            fn openui_schema() -> ::openui_gpui::OrderedJson {
                ::openui_gpui::typed::ref_schema(
                    <Self as ::openui_gpui::typed::OpenUiComponentSchema>::openui_name(),
                )
            }

            fn openui_signature() -> ::std::string::String {
                <Self as ::openui_gpui::typed::OpenUiComponentSchema>::openui_name().to_owned()
            }

            fn openui_defs(defs: &mut ::openui_gpui::typed::Defs) {
                <Self as ::openui_gpui::typed::OpenUiComponentSchema>::openui_component_defs(defs);
            }

            fn openui_decode(
                value: &::openui_gpui::Value,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                <Self as ::openui_gpui::typed::OpenUiComponentSchema>::component_from_value(value)
            }
        }
    })
}
