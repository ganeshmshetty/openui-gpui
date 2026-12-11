//! `#[derive(OpenUIModel)]`.
//!
//! Three shapes share the derive:
//!
//! - a named struct: registered in `$defs` and listed like a component;
//! - `#[openui(inline)]` on a struct: an object written inline;
//! - an enum: a union, written inline unless `#[openui(name = "...")]` names it.

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, Type};

use crate::attr::OpenUiAttr;
use crate::fields::{Owner, contains_leaf, decode_tokens, defs_tokens, parse_fields, props_tokens};
use crate::names::{doc_text, to_snake_case, unraw, validate_type_name};

/// Expands the model derive.
pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "an OpenUI model cannot be generic",
        ));
    }
    match &input.data {
        Data::Struct(data) => {
            let attr = OpenUiAttr::parse(&input.attrs)?;
            attr.reject(
                &["rename", "default", "skip", "integer", "returns", "actions"],
                "a model",
            )?;
            if attr.inline && attr.name.is_some() {
                return Err(syn::Error::new(
                    input.ident.span(),
                    "a model is either named (`name = \"...\"`) or inline (`inline`), not both",
                ));
            }
            expand_struct(input, data, &attr)
        }
        Data::Enum(data) => {
            let attr = OpenUiAttr::parse(&input.attrs)?;
            attr.reject(
                &["rename", "default", "skip", "integer", "returns", "actions"],
                "a model union",
            )?;
            expand_union(input, data, &attr)
        }
        Data::Union(_) => Err(syn::Error::new_spanned(
            input,
            "#[derive(OpenUIModel)] applies to a struct (object) or an enum (union)",
        )),
    }
}

fn expand_struct(
    input: &DeriveInput,
    data: &syn::DataStruct,
    attr: &OpenUiAttr,
) -> syn::Result<TokenStream> {
    let fields = parse_fields(data, Owner::Model)?;
    let ident = &input.ident;
    let inline = attr.inline;
    let name_span = attr
        .name
        .as_ref()
        .map_or_else(|| input.ident.span(), |name| name.span());
    let name = attr
        .name
        .as_ref()
        .map(|name| name.value())
        .unwrap_or_else(|| unraw(&input.ident));
    if !inline {
        validate_type_name(&name, "model", true)
            .map_err(|error| syn::Error::new(name_span, error.to_string()))?;
    } else if let Some(field) = fields
        .iter()
        .filter(|field| !field.skip)
        .find(|field| contains_leaf(&field.ty, &unraw(&input.ident)))
    {
        return Err(syn::Error::new(
            field.span,
            format!(
                "an inline model cannot reference itself (`{}`); remove #[openui(inline)] to \
                 make `{name}` a named model, which is referenced with `$ref`",
                unraw(&input.ident)
            ),
        ));
    }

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
    let props = props_tokens(&fields, inline);
    let inline_props = props_tokens(&fields, true);
    let defs = defs_tokens(&fields);
    let decode = decode_tokens(&fields, &syn::Ident::new("props", Span::call_site()));
    let model_schema_body = if inline {
        quote! {
            ::openui_gpui::typed::object_schema(
                &<Self>::__openui_inline_props(),
                true,
                true,
            )
        }
    } else {
        quote! {
            ::openui_gpui::typed::named_object_schema(
                &<Self>::__openui_props(),
                #name,
                #description_ref,
            )
        }
    };
    let defs_body = if inline {
        quote! { #defs }
    } else {
        quote! {
            if !__openui_defs.enter(#name) {
                return;
            }
            #defs
            __openui_defs.define(
                #name,
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_schema(),
            );
        }
    };

    Ok(quote! {
        impl #ident {
            #[doc(hidden)]
            fn __openui_props() -> ::std::vec::Vec<::openui_gpui::typed::TypedProp> {
                #props
                __openui_props
            }

            #[doc(hidden)]
            fn __openui_inline_props() -> ::std::vec::Vec<::openui_gpui::typed::TypedProp> {
                #inline_props
                __openui_props
            }

            /// Decodes evaluated props into this model's typed fields.
            pub fn from_props(
                props: &::openui_gpui::PropMap,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                ::std::result::Result::Ok(Self { #decode })
            }
        }

        impl ::openui_gpui::typed::OpenUiModelSchema for #ident {
            fn openui_name() -> &'static str {
                #name
            }

            fn openui_is_inline() -> bool {
                #inline
            }

            fn openui_model_schema() -> ::openui_gpui::OrderedJson {
                #model_schema_body
            }

            fn openui_inline_schema() -> ::openui_gpui::OrderedJson {
                ::openui_gpui::typed::object_schema(
                    &<Self>::__openui_inline_props(),
                    true,
                    true,
                )
            }

            fn openui_model_signature() -> ::std::string::String {
                if <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_is_inline() {
                    <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_inline_signature()
                } else {
                    #name.to_owned()
                }
            }

            fn openui_inline_signature() -> ::std::string::String {
                ::openui_gpui::typed::object_signature(&<Self>::__openui_inline_props())
            }

            fn model_spec() -> ::openui_gpui::typed::ModelSpec {
                ::openui_gpui::typed::ModelSpec {
                    name: #name.to_owned(),
                    description: #description_tokens,
                    signature:
                        <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_signature(),
                    inline: <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_is_inline(),
                    schema:
                        <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_schema(),
                }
            }

            fn model_from_props(
                props: &::openui_gpui::PropMap,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                <Self>::from_props(props)
            }

            fn openui_model_decode(
                value: &::openui_gpui::Value,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                match value {
                    ::openui_gpui::Value::Object(map) => <Self>::from_props(map),
                    other => ::std::result::Result::Err(
                        ::openui_gpui::typed::DecodeError::expected("object", other.type_name()),
                    ),
                }
            }

            fn openui_model_defs(__openui_defs: &mut ::openui_gpui::typed::Defs) {
                #defs_body
            }
        }

        impl ::openui_gpui::typed::OpenUiPropType for #ident {
            fn openui_schema() -> ::openui_gpui::OrderedJson {
                if <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_is_inline() {
                    <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_inline_schema()
                } else {
                    ::openui_gpui::typed::ref_schema(
                        <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_name(),
                    )
                }
            }

            fn openui_inline_schema() -> ::openui_gpui::OrderedJson {
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_inline_schema()
            }

            fn openui_signature() -> ::std::string::String {
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_signature()
            }

            fn openui_inline_signature() -> ::std::string::String {
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_inline_signature()
            }

            fn openui_defs(defs: &mut ::openui_gpui::typed::Defs) {
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_defs(defs);
            }

            fn openui_decode(
                value: &::openui_gpui::Value,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_decode(value)
            }
        }
    })
}

struct UnionCase {
    variant: syn::Ident,
    wire: Option<String>,
    payload: Option<Type>,
    span: Span,
}

fn expand_union(
    input: &DeriveInput,
    data: &syn::DataEnum,
    attr: &OpenUiAttr,
) -> syn::Result<TokenStream> {
    let named = attr.name.is_some();
    let is_inline = !named;
    if named && attr.inline {
        return Err(syn::Error::new(
            input.ident.span(),
            "a union is either named (`name = \"...\"`) or inline (`inline`), not both",
        ));
    }
    if data.variants.is_empty() {
        return Err(syn::Error::new_spanned(
            input,
            "an OpenUI union needs at least one variant",
        ));
    }
    let mut cases = Vec::with_capacity(data.variants.len());
    for variant in &data.variants {
        let variant_attr = OpenUiAttr::parse(&variant.attrs)?;
        variant_attr.reject(
            &[
                "name",
                "description",
                "default",
                "skip",
                "inline",
                "integer",
                "returns",
                "actions",
            ],
            "a union variant",
        )?;
        let span = variant.span();
        match &variant.fields {
            Fields::Unit => {
                let wire = variant_attr
                    .rename
                    .as_ref()
                    .map(|rename| rename.value())
                    .unwrap_or_else(|| to_snake_case(&unraw(&variant.ident)));
                cases.push(UnionCase {
                    variant: variant.ident.clone(),
                    wire: Some(wire),
                    payload: None,
                    span,
                });
            }
            Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                if variant_attr.rename.is_some() {
                    return Err(syn::Error::new(
                        span,
                        "`rename` applies to unit variants only; name the payload type instead",
                    ));
                }
                cases.push(UnionCase {
                    variant: variant.ident.clone(),
                    wire: None,
                    payload: Some(fields.unnamed[0].ty.clone()),
                    span,
                });
            }
            Fields::Unnamed(_) => {
                return Err(syn::Error::new(
                    span,
                    "a union case takes exactly one type: `Case(Type)`",
                ));
            }
            Fields::Named(_) => {
                return Err(syn::Error::new(
                    span,
                    "a union case cannot have named fields; declare a model struct and use \
                     `Case(Model)`",
                ));
            }
        }
    }
    if !named {
        if let Some(case) = cases.iter().find(|case| {
            case.payload
                .as_ref()
                .is_some_and(|payload| contains_leaf(payload, &unraw(&input.ident)))
        }) {
            return Err(syn::Error::new(
                case.span,
                format!(
                    "an inline union cannot reference itself; add #[openui(name = \"{}\")] to \
                     make it a named union referred to with `$ref`",
                    input.ident
                ),
            ));
        }
    }

    let input_ident = &input.ident;
    let name_span = attr
        .name
        .as_ref()
        .map_or_else(|| input.ident.span(), |name| name.span());
    let name = attr
        .name
        .as_ref()
        .map(|name| name.value())
        .unwrap_or_else(|| unraw(&input.ident));
    if named {
        validate_type_name(&name, "model", true)
            .map_err(|error| syn::Error::new(name_span, error.to_string()))?;
    }
    let description = attr
        .description
        .as_ref()
        .map(|description| description.value())
        .or_else(|| doc_text(&input.attrs));
    let description_tokens = match &description {
        Some(description) => quote! { ::std::option::Option::Some(#description.to_owned()) },
        None => quote! { ::std::option::Option::None },
    };

    let case_schemas: Vec<TokenStream> = cases
        .iter()
        .map(|case| match (&case.payload, &case.wire) {
            (Some(payload), _) => quote! {
                <#payload as ::openui_gpui::typed::OpenUiPropType>::openui_schema()
            },
            (None, Some(wire)) => quote! {
                ::openui_gpui::typed::const_string_schema(#wire)
            },
            (None, None) => unreachable!(),
        })
        .collect();
    let case_signatures: Vec<TokenStream> = cases
        .iter()
        .map(|case| match (&case.payload, &case.wire) {
            (Some(payload), _) => quote! {
                <#payload as ::openui_gpui::typed::OpenUiPropType>::openui_signature()
            },
            (None, Some(wire)) => quote! {
                ::openui_gpui::OrderedJson::String(#wire.to_owned()).to_json_string()
            },
            (None, None) => unreachable!(),
        })
        .collect();
    let case_defs: Vec<TokenStream> = cases
        .iter()
        .filter_map(|case| {
            case.payload.as_ref().map(|payload| {
                quote! {
                    <#payload as ::openui_gpui::typed::OpenUiPropType>::openui_defs(
                        __openui_defs,
                    );
                }
            })
        })
        .collect();
    let decodes: Vec<TokenStream> = cases
        .iter()
        .map(|case| {
            let variant = &case.variant;
            match (&case.payload, &case.wire) {
                (Some(payload), _) => quote! {
                    if let ::std::result::Result::Ok(__openui_case) =
                        <#payload as ::openui_gpui::typed::OpenUiPropType>::openui_decode(value)
                    {
                        return ::std::result::Result::Ok(Self::#variant(__openui_case));
                    }
                },
                (None, Some(wire)) => quote! {
                    if value.as_str() == ::std::option::Option::Some(#wire) {
                        return ::std::result::Result::Ok(Self::#variant);
                    }
                },
                (None, None) => unreachable!(),
            }
        })
        .collect();

    let model_schema = if named {
        quote! {
            {
                let mut __openui_object = ::openui_gpui::OrderedObject::new();
                __openui_object.insert(
                    "anyOf",
                    ::openui_gpui::OrderedJson::Array(<Self>::__openui_case_schemas()),
                );
                __openui_object.insert("id", ::openui_gpui::OrderedJson::String(#name.to_owned()));
                if let ::std::option::Option::Some(__openui_description) = #description_tokens {
                    __openui_object.insert(
                        "description",
                        ::openui_gpui::OrderedJson::String(__openui_description),
                    );
                }
                ::openui_gpui::OrderedJson::Object(__openui_object)
            }
        }
    } else {
        quote! {
            {
                let mut __openui_object = ::openui_gpui::OrderedObject::new();
                __openui_object.insert(
                    "anyOf",
                    ::openui_gpui::OrderedJson::Array(<Self>::__openui_case_schemas()),
                );
                ::openui_gpui::OrderedJson::Object(__openui_object)
            }
        }
    };
    let defs_body = if named {
        quote! {
            if !__openui_defs.enter(#name) {
                return;
            }
            #(#case_defs)*
            __openui_defs.define(
                #name,
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_schema(),
            );
        }
    } else {
        quote! { #(#case_defs)* }
    };

    Ok(quote! {
        impl #input_ident {
            #[doc(hidden)]
            fn __openui_case_schemas() -> ::std::vec::Vec<::openui_gpui::OrderedJson> {
                ::std::vec![#(#case_schemas),*]
            }

            #[doc(hidden)]
            fn __openui_case_signatures() -> ::std::vec::Vec<::std::string::String> {
                ::std::vec![#(#case_signatures),*]
            }
        }

        impl ::openui_gpui::typed::OpenUiModelSchema for #input_ident {
            fn openui_name() -> &'static str {
                #name
            }

            fn openui_is_inline() -> bool {
                #is_inline
            }

            fn openui_model_schema() -> ::openui_gpui::OrderedJson {
                #model_schema
            }

            fn openui_inline_schema() -> ::openui_gpui::OrderedJson {
                {
                    let mut __openui_object = ::openui_gpui::OrderedObject::new();
                    __openui_object.insert(
                        "anyOf",
                        ::openui_gpui::OrderedJson::Array(<Self>::__openui_case_schemas()),
                    );
                    ::openui_gpui::OrderedJson::Object(__openui_object)
                }
            }

            fn openui_model_signature() -> ::std::string::String {
                if <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_is_inline() {
                    <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_inline_signature()
                } else {
                    #name.to_owned()
                }
            }

            fn openui_inline_signature() -> ::std::string::String {
                <Self>::__openui_case_signatures().join(" | ")
            }

            fn model_spec() -> ::openui_gpui::typed::ModelSpec {
                ::openui_gpui::typed::ModelSpec {
                    name: #name.to_owned(),
                    description: #description_tokens,
                    signature:
                        <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_signature(),
                    inline: <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_is_inline(),
                    schema:
                        <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_schema(),
                }
            }

            fn model_from_props(
                _props: &::openui_gpui::PropMap,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                ::std::result::Result::Err(::openui_gpui::typed::DecodeError::new(
                    "a union model is decoded from a value, not from props",
                ))
            }

            fn openui_model_decode(
                value: &::openui_gpui::Value,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                #(#decodes)*
                ::std::result::Result::Err(::openui_gpui::typed::DecodeError::new(
                    ::std::concat!(
                        "value does not match any case of union `",
                        #name,
                        "`"
                    ),
                ))
            }

            fn openui_model_defs(__openui_defs: &mut ::openui_gpui::typed::Defs) {
                #defs_body
            }
        }

        impl ::openui_gpui::typed::OpenUiPropType for #input_ident {
            fn openui_schema() -> ::openui_gpui::OrderedJson {
                if <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_is_inline() {
                    <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_inline_schema()
                } else {
                    ::openui_gpui::typed::ref_schema(
                        <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_name(),
                    )
                }
            }

            fn openui_inline_schema() -> ::openui_gpui::OrderedJson {
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_inline_schema()
            }

            fn openui_signature() -> ::std::string::String {
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_signature()
            }

            fn openui_inline_signature() -> ::std::string::String {
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_inline_signature()
            }

            fn openui_is_union() -> bool {
                true
            }

            fn openui_defs(defs: &mut ::openui_gpui::typed::Defs) {
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_defs(defs);
            }

            fn openui_decode(
                value: &::openui_gpui::Value,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                <Self as ::openui_gpui::typed::OpenUiModelSchema>::openui_model_decode(value)
            }
        }
    })
}
