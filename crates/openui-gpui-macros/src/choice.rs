//! `#[derive(OpenUIChoice)]`.

use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields};

use crate::attr::OpenUiAttr;
use crate::names::{to_snake_case, unraw, validate_type_name};

/// Expands the choice derive.
pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "an OpenUI choice enum cannot be generic",
        ));
    }
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            input,
            "#[derive(OpenUIChoice)] applies to an enum with unit variants",
        ));
    };
    let attr = OpenUiAttr::parse(&input.attrs)?;
    attr.reject(
        &["rename", "default", "skip", "inline", "returns", "actions"],
        "a choice enum",
    )?;
    if data.variants.is_empty() {
        return Err(syn::Error::new_spanned(
            input,
            "an OpenUI choice needs at least one variant",
        ));
    }

    let ident = &input.ident;
    let integer = attr.integer;
    let name_span = attr
        .name
        .as_ref()
        .map_or_else(|| input.ident.span(), |name| name.span());
    let name = attr
        .name
        .as_ref()
        .map(|name| name.value())
        .unwrap_or_else(|| unraw(&input.ident));
    validate_type_name(&name, "choice", false)
        .map_err(|error| syn::Error::new(name_span, error.to_string()))?;

    let mut wires = Vec::with_capacity(data.variants.len());
    let mut variants = Vec::with_capacity(data.variants.len());
    let mut seen: HashSet<String> = HashSet::new();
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
            "a choice variant",
        )?;
        let span = variant.span();
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new(
                span,
                "a choice variant cannot have fields; choices are unit enums",
            ));
        }
        if integer {
            if variant_attr.rename.is_some() {
                return Err(syn::Error::new(
                    span,
                    "`rename` applies to string choices; an integer choice writes its discriminant",
                ));
            }
        } else {
            let wire = variant_attr
                .rename
                .as_ref()
                .map(|rename| rename.value())
                .unwrap_or_else(|| to_snake_case(&unraw(&variant.ident)));
            if !seen.insert(wire.clone()) {
                return Err(syn::Error::new(
                    span,
                    format!(
                        "duplicate choice wire value {wire:?}; rename one variant with \
                         #[openui(rename = \"...\")]"
                    ),
                ));
            }
            wires.push(quote! { #wire });
        }
        variants.push(variant.ident.clone());
    }

    let wire_values: Vec<TokenStream> = if integer {
        variants
            .iter()
            .map(|variant| {
                quote! {
                    ::openui_gpui::OrderedJson::Number(
                        (Self::#variant as i64) as f64,
                    )
                }
            })
            .collect()
    } else {
        wires
            .iter()
            .map(|wire| quote! { ::openui_gpui::OrderedJson::String(#wire.to_owned()) })
            .collect()
    };
    let as_wire: Vec<TokenStream> = if integer {
        variants
            .iter()
            .map(|variant| {
                quote! {
                    Self::#variant => ::openui_gpui::OrderedJson::Number(
                        (Self::#variant as i64) as f64,
                    )
                }
            })
            .collect()
    } else {
        variants
            .iter()
            .zip(wires.iter())
            .map(|(variant, wire)| {
                quote! {
                    Self::#variant => ::openui_gpui::OrderedJson::String(#wire.to_owned())
                }
            })
            .collect()
    };
    let from_wire = if integer {
        quote! {
            let __openui_number = value.as_number()?;
            #(
                if __openui_number == (Self::#variants as i64) as f64 {
                    return ::std::option::Option::Some(Self::#variants);
                }
            )*
            ::std::option::Option::None
        }
    } else {
        let arms: Vec<TokenStream> = variants
            .iter()
            .zip(wires.iter())
            .map(|(variant, wire)| {
                quote! {
                    #wire => ::std::option::Option::Some(Self::#variant)
                }
            })
            .collect();
        quote! {
            match value.as_str()? {
                #(#arms,)*
                _ => ::std::option::Option::None,
            }
        }
    };

    Ok(quote! {
        impl #ident {
            #[doc(hidden)]
            fn __openui_wire_values() -> ::std::vec::Vec<::openui_gpui::OrderedJson> {
                ::std::vec![#(#wire_values),*]
            }
        }

        impl ::openui_gpui::typed::OpenUiChoiceSchema for #ident {
            fn openui_choice_schema() -> ::openui_gpui::OrderedJson {
                ::openui_gpui::typed::choice_schema(
                    &<Self>::__openui_wire_values(),
                    #integer,
                )
            }

            fn openui_choice_signature() -> ::std::string::String {
                ::openui_gpui::typed::choice_signature(&<Self>::__openui_wire_values())
            }

            fn openui_wire_values() -> ::std::vec::Vec<::openui_gpui::OrderedJson> {
                <Self>::__openui_wire_values()
            }

            fn as_wire(&self) -> ::openui_gpui::OrderedJson {
                match self {
                    #(#as_wire,)*
                }
            }

            fn from_wire(
                value: &::openui_gpui::Value,
            ) -> ::std::option::Option<Self> {
                #from_wire
            }

            fn choice_spec() -> ::openui_gpui::typed::ChoiceSpec {
                ::openui_gpui::typed::ChoiceSpec {
                    name: #name.to_owned(),
                    values: <Self>::__openui_wire_values(),
                    signature:
                        <Self as ::openui_gpui::typed::OpenUiChoiceSchema>::openui_choice_signature(),
                    schema:
                        <Self as ::openui_gpui::typed::OpenUiChoiceSchema>::openui_choice_schema(),
                }
            }
        }

        impl ::openui_gpui::typed::OpenUiPropType for #ident {
            fn openui_schema() -> ::openui_gpui::OrderedJson {
                <Self as ::openui_gpui::typed::OpenUiChoiceSchema>::openui_choice_schema()
            }

            fn openui_signature() -> ::std::string::String {
                <Self as ::openui_gpui::typed::OpenUiChoiceSchema>::openui_choice_signature()
            }

            fn openui_decode(
                value: &::openui_gpui::Value,
            ) -> ::std::result::Result<Self, ::openui_gpui::typed::DecodeError> {
                <Self as ::openui_gpui::typed::OpenUiChoiceSchema>::from_wire(value)
                    .ok_or_else(|| {
                        ::openui_gpui::typed::DecodeError::new(
                            ::std::format!(
                                "expected one of {}, got {}",
                                <Self as ::openui_gpui::typed::OpenUiChoiceSchema>::openui_choice_signature(),
                                value.type_name(),
                            ),
                        )
                    })
            }
        }

        impl ::openui_gpui::typed::OpenUiDefault for #ident {
            fn openui_default(self) -> ::openui_gpui::OrderedJson {
                <Self as ::openui_gpui::typed::OpenUiChoiceSchema>::as_wire(&self)
            }
        }
    })
}
