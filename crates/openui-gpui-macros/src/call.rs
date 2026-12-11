//! `#[derive(OpenUIFunction)]` and `#[derive(OpenUIAction)]`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput};

use crate::attr::OpenUiAttr;
use crate::fields::{
    Owner, decode_tokens, defs_tokens, outer_option_inner, parse_fields, props_tokens,
};
use crate::names::{doc_text, unraw, validate_type_name};

fn named_struct<'a>(input: &'a DeriveInput, what: &str) -> syn::Result<&'a syn::DataStruct> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            format!("an OpenUI {what} cannot be generic"),
        ));
    }
    match &input.data {
        Data::Struct(data) => Ok(data),
        _ => Err(syn::Error::new_spanned(
            input,
            format!(
                "#[derive({})] applies to a struct with named fields",
                match what {
                    "function" => "OpenUIFunction",
                    _ => "OpenUIAction",
                }
            ),
        )),
    }
}

/// Expands the function derive.
pub(crate) fn expand_function(input: &DeriveInput) -> syn::Result<TokenStream> {
    let data = named_struct(input, "function")?;
    let attr = OpenUiAttr::parse(&input.attrs)?;
    attr.reject(
        &["rename", "default", "skip", "inline", "integer", "actions"],
        "a function",
    )?;
    let fields = parse_fields(data, Owner::Function)?;
    let ident = &input.ident;
    let name_span = attr
        .name
        .as_ref()
        .map_or_else(|| input.ident.span(), |name| name.span());
    let name = attr
        .name
        .as_ref()
        .map(|name| name.value())
        .unwrap_or_else(|| unraw(&input.ident));
    validate_type_name(&name, "function", true)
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
    let returns_ty = attr
        .returns
        .clone()
        .unwrap_or_else(|| syn::parse_quote!(::openui_gpui::typed::OpenUiValue));
    let (returns_schema, returns_signature) = match outer_option_inner(&returns_ty) {
        Some(inner) => (
            quote! {
                ::openui_gpui::typed::nullable_schema(
                    <#inner as ::openui_gpui::typed::OpenUiPropType>::openui_inline_schema(),
                )
            },
            quote! { <#inner as ::openui_gpui::typed::OpenUiPropType>::openui_inline_signature() },
        ),
        None => (
            quote! { <#returns_ty as ::openui_gpui::typed::OpenUiPropType>::openui_inline_schema() },
            quote! {
                <#returns_ty as ::openui_gpui::typed::OpenUiPropType>::openui_inline_signature()
            },
        ),
    };
    let props = props_tokens(&fields, true);
    let defs = defs_tokens(&fields);
    let decode = decode_tokens(
        &fields,
        &syn::Ident::new("args", proc_macro2::Span::call_site()),
    );

    Ok(quote! {
        impl #ident {
            #[doc(hidden)]
            fn __openui_props() -> ::std::vec::Vec<::openui_gpui::typed::TypedProp> {
                #props
                __openui_props
            }

            /// Decodes evaluated named arguments into the param struct.
            pub fn from_args(
                args: &::openui_gpui::PropMap,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                ::std::result::Result::Ok(Self { #decode })
            }
        }

        impl ::openui_gpui::typed::OpenUiFunctionSchema for #ident {
            type Return = #returns_ty;

            fn function_spec() -> ::openui_gpui::typed::FunctionSpec {
                ::openui_gpui::typed::FunctionSpec::new(
                    #name,
                    #description_tokens,
                    <Self>::__openui_props(),
                    ::std::option::Option::Some(#returns_schema),
                    ::std::option::Option::Some(#returns_signature),
                )
            }

            fn function_from_args(
                args: &::openui_gpui::PropMap,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                <Self>::from_args(args)
            }

            fn openui_function_defs(__openui_defs: &mut ::openui_gpui::typed::Defs) {
                #defs
            }
        }
    })
}

/// Expands the action derive.
pub(crate) fn expand_action(input: &DeriveInput) -> syn::Result<TokenStream> {
    let data = named_struct(input, "action")?;
    let attr = OpenUiAttr::parse(&input.attrs)?;
    attr.reject(
        &[
            "rename", "default", "skip", "inline", "integer", "returns", "actions",
        ],
        "an action",
    )?;
    let fields = parse_fields(data, Owner::Action)?;
    let ident = &input.ident;
    let name_span = attr
        .name
        .as_ref()
        .map_or_else(|| input.ident.span(), |name| name.span());
    let name = attr
        .name
        .as_ref()
        .map(|name| name.value())
        .unwrap_or_else(|| unraw(&input.ident));
    validate_type_name(&name, "action", true)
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
    let description_ref = match &description {
        Some(description) => quote! { ::std::option::Option::Some(#description) },
        None => quote! { ::std::option::Option::None },
    };
    let props = props_tokens(&fields, true);
    let defs = defs_tokens(&fields);
    let decode = decode_tokens(
        &fields,
        &syn::Ident::new("args", proc_macro2::Span::call_site()),
    );

    Ok(quote! {
        impl #ident {
            #[doc(hidden)]
            fn __openui_props() -> ::std::vec::Vec<::openui_gpui::typed::TypedProp> {
                #props
                __openui_props
            }

            /// Decodes evaluated action arguments into the param struct.
            pub fn from_args(
                args: &::openui_gpui::PropMap,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                ::std::result::Result::Ok(Self { #decode })
            }
        }

        impl ::openui_gpui::typed::OpenUiActionSchema for #ident {
            fn openui_action_name() -> &'static str {
                #name
            }

            fn action_spec() -> ::openui_gpui::typed::ActionSpec {
                ::openui_gpui::typed::ActionSpec::new(
                    #name,
                    #description_tokens,
                    <Self>::__openui_props(),
                )
            }

            fn action_from_args(
                args: &::openui_gpui::PropMap,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                <Self>::from_args(args)
            }

            fn openui_action_def() -> ::openui_gpui::OrderedJson {
                ::openui_gpui::typed::named_object_schema(
                    &<Self>::__openui_props(),
                    #name,
                    #description_ref,
                )
            }

            fn openui_action_defs(__openui_defs: &mut ::openui_gpui::typed::Defs) {
                if !__openui_defs.enter(#name) {
                    return;
                }
                #defs
                __openui_defs.define(
                    #name,
                    <Self as ::openui_gpui::typed::OpenUiActionSchema>::openui_action_def(),
                );
            }
        }

        impl ::openui_gpui::typed::OpenUiPropType for #ident {
            fn openui_schema() -> ::openui_gpui::OrderedJson {
                ::openui_gpui::typed::ref_schema(
                    <Self as ::openui_gpui::typed::OpenUiActionSchema>::openui_action_name(),
                )
            }

            fn openui_signature() -> ::std::string::String {
                ::std::format!(
                    "@{}",
                    <Self as ::openui_gpui::typed::OpenUiActionSchema>::openui_action_name(),
                )
            }

            fn openui_defs(defs: &mut ::openui_gpui::typed::Defs) {
                <Self as ::openui_gpui::typed::OpenUiActionSchema>::openui_action_defs(defs);
            }

            fn openui_decode(
                value: &::openui_gpui::Value,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                if let ::openui_gpui::Value::Plan(plan) = value {
                    for step in &plan.steps {
                        if let ::openui_gpui::core::types::ActionStep::CustomAction {
                            name,
                            params,
                        } = step
                        {
                            if name.as_ref()
                                == <Self as ::openui_gpui::typed::OpenUiActionSchema>::openui_action_name()
                            {
                                return <Self as ::openui_gpui::typed::OpenUiActionSchema>::action_from_args(params);
                            }
                        }
                    }
                }
                ::std::result::Result::Err(::openui_gpui::typed::DecodeError::expected(
                    ::std::concat!(
                        "action plan for @",
                        #name,
                    ),
                    value.type_name(),
                ))
            }
        }
    })
}
