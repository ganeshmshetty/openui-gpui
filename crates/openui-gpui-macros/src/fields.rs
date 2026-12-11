//! Shared struct-field reading and code generation.
//!
//! Field declaration order is positional order everywhere. This module turns
//! one struct's fields into a `Vec<TypedProp>` expression, a decoder body, and
//! the recursive `$defs` walk.

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{DataStruct, Expr, GenericArgument, Ident, Type};

use crate::attr::OpenUiAttr;
use crate::names::{doc_text, unraw, validate_prop_name};

/// What kind of declaration owns the fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    Component,
    Model,
    Function,
    Action,
    Tool,
}

impl Owner {
    pub(crate) fn noun(self) -> &'static str {
        match self {
            Self::Component => "a component",
            Self::Model => "a model",
            Self::Function => "a function",
            Self::Action => "an action",
            Self::Tool => "a tool",
        }
    }

    pub(crate) fn rejects_runtime_types(self) -> bool {
        matches!(self, Self::Function | Self::Action | Self::Tool)
    }
}

/// One parsed prop field.
pub(crate) struct PropField {
    pub ident: Ident,
    pub ty: Type,
    pub wire: String,
    pub description: Option<String>,
    /// Non-optional by type (not `Option<T>`).
    pub required: bool,
    pub default: Option<Expr>,
    pub inline: bool,
    pub actions: Option<Vec<Type>>,
    pub skip: bool,
    pub span: proc_macro2::Span,
    pub wire_span: proc_macro2::Span,
}

impl PropField {
    /// Whether the prop counts as optional for positional ordering.
    ///
    /// A default makes a prop optional in the signature but not for ordering:
    /// `#[openui(default)] variant: String, value: String` is valid (the
    /// reference `Text` component does this), so only `Option<T>` closes
    /// positional optionality.
    pub(crate) fn optional_for_order(&self) -> bool {
        !self.required
    }
}

/// Parses a named-field struct, applies the ordering and duplicate rules, and
/// returns the fields in declaration order.
pub(crate) fn parse_fields(data: &DataStruct, owner: Owner) -> syn::Result<Vec<PropField>> {
    let mut fields = Vec::with_capacity(data.fields.len());
    for field in &data.fields {
        let Some(ident) = field.ident.clone() else {
            return Err(syn::Error::new_spanned(
                field,
                format!(
                    "{} cannot have tuple fields; declare named fields",
                    owner.noun()
                ),
            ));
        };
        let attr = OpenUiAttr::parse(&field.attrs)?;
        let span = ident.span();
        let wire_span = attr.name.as_ref().map_or(span, |name| name.span());
        attr.reject(&["rename", "integer", "returns"], owner.noun())?;

        let ty = field.ty.clone();
        let skip = attr.skip;
        if !skip {
            validate_type(&ty).map_err(|message| syn::Error::new(span, message))?;
        }
        if attr.actions.is_some() && !is_action_plan(&ty) {
            return Err(syn::Error::new(
                span,
                "`actions(...)` is only valid on an `OpenUiActionPlan` prop",
            ));
        }
        if attr.inline && attr.actions.is_some() {
            return Err(syn::Error::new(
                span,
                "`inline` and `actions(...)` cannot be combined on one prop",
            ));
        }
        if owner.rejects_runtime_types() {
            for runtime_type in ["OpenUiBinding", "OpenUiChildren", "OpenUiActionPlan"] {
                if contains_leaf(&ty, runtime_type) {
                    return Err(syn::Error::new(
                        span,
                        format!(
                            "`{runtime_type}` is not valid on {}; {}s take data only",
                            owner.noun(),
                            owner.noun()
                        ),
                    ));
                }
            }
        }

        let wire = attr
            .name
            .as_ref()
            .map(|name| name.value())
            .unwrap_or_else(|| unraw(&ident));
        if !skip {
            validate_prop_name(&wire, owner.noun())
                .map_err(|error| syn::Error::new(wire_span, error.to_string()))?;
        }
        let description = attr
            .description
            .as_ref()
            .map(|description| description.value())
            .or_else(|| doc_text(&field.attrs));
        fields.push(PropField {
            ident,
            required: outer_option_inner(&ty).is_none(),
            ty,
            wire,
            description,
            default: attr.default,
            inline: attr.inline,
            actions: attr.actions,
            skip,
            span,
            wire_span,
        });
    }

    let mut seen: Vec<(String, proc_macro2::Span)> = Vec::new();
    for field in fields.iter().filter(|field| !field.skip) {
        if seen.iter().any(|(name, _)| name == &field.wire) {
            return Err(syn::Error::new(
                field.wire_span,
                format!(
                    "duplicate OpenUI wire name `{}`; rename one prop with #[openui(name = \"...\")]",
                    field.wire
                ),
            ));
        }
        seen.push((field.wire.clone(), field.span));
    }

    let mut optional_seen: Option<&str> = None;
    for field in fields.iter().filter(|field| !field.skip) {
        if field.optional_for_order() {
            optional_seen.get_or_insert(field.wire.as_str());
        } else if let Some(previous) = optional_seen {
            return Err(syn::Error::new(
                field.span,
                format!(
                    "required prop `{}` follows optional prop `{previous}`; OpenUI positional \
                     arguments require required props (non-`Option`) before optional ones",
                    field.wire
                ),
            ));
        }
    }

    Ok(fields)
}

/// The `Vec<TypedProp>` construction statements (`__openui_props`).
pub(crate) fn props_tokens(fields: &[PropField], inline_default: bool) -> TokenStream {
    let pushes = fields
        .iter()
        .filter(|field| !field.skip)
        .map(|field| prop_expr(field, inline_default));
    quote! {
        let mut __openui_props: ::std::vec::Vec<::openui_gpui::typed::TypedProp> =
            ::std::vec::Vec::new();
        #(__openui_props.push(#pushes);)*
    }
}

fn prop_expr(field: &PropField, inline_default: bool) -> TokenStream {
    let ty = &field.ty;
    let wire = &field.wire;
    let required = field.required;
    let description = match &field.description {
        Some(description) => quote! { ::std::option::Option::Some(#description.to_owned()) },
        None => quote! { ::std::option::Option::None },
    };
    let default = match &field.default {
        Some(default) => quote! {
            ::std::option::Option::Some({
                let __openui_default: #ty = #default;
                ::openui_gpui::typed::OpenUiDefault::openui_default(__openui_default)
            })
        },
        None => quote! { ::std::option::Option::None },
    };
    if let Some(actions) = &field.actions {
        let schema = quote! {
            ::openui_gpui::typed::action_union_schema(&[
                #(<#actions as ::openui_gpui::typed::OpenUiPropType>::openui_schema()),*
            ])
        };
        let signature = quote! {
            [
                #(<#actions as ::openui_gpui::typed::OpenUiPropType>::openui_signature()),*
            ].join(" | ")
        };
        return quote! {
            ::openui_gpui::typed::TypedProp {
                name: #wire.to_owned(),
                description: #description,
                required: #required,
                default: #default,
                schema: #schema,
                bindable: false,
                signature: #signature,
            }
        };
    }
    let schema_inline = field.inline || inline_default;
    let schema = if schema_inline {
        quote! { <#ty as ::openui_gpui::typed::OpenUiPropType>::openui_inline_schema() }
    } else {
        quote! { <#ty as ::openui_gpui::typed::OpenUiPropType>::openui_schema() }
    };
    // The signature prints an inline object only when the prop itself asked
    // for one. A function or tool writes schemas inline, but still names its
    // named model params.
    let signature = if field.inline {
        quote! { <#ty as ::openui_gpui::typed::OpenUiPropType>::openui_inline_signature() }
    } else {
        quote! { <#ty as ::openui_gpui::typed::OpenUiPropType>::openui_signature() }
    };
    quote! {
        ::openui_gpui::typed::TypedProp {
            name: #wire.to_owned(),
            description: #description,
            required: #required,
            default: #default,
            schema: #schema,
            bindable: <#ty as ::openui_gpui::typed::OpenUiPropType>::openui_bindable(),
            signature: #signature,
        }
    }
}

/// The recursive `$defs` statements (`__openui_defs`).
pub(crate) fn defs_tokens(fields: &[PropField]) -> TokenStream {
    let calls = fields.iter().filter(|field| !field.skip).flat_map(|field| {
        if let Some(actions) = &field.actions {
            let calls: Vec<TokenStream> = actions
                .iter()
                .map(|action| {
                    quote! {
                        <#action as ::openui_gpui::typed::OpenUiPropType>::openui_defs(
                            __openui_defs,
                        );
                    }
                })
                .collect();
            calls
        } else {
            let ty = &field.ty;
            vec![quote! {
                <#ty as ::openui_gpui::typed::OpenUiPropType>::openui_defs(__openui_defs);
            }]
        }
    });
    quote! { #(#calls)* }
}

/// The struct field initializers reading a `PropMap` named `map`.
pub(crate) fn decode_tokens(fields: &[PropField], map: &Ident) -> TokenStream {
    let inits = fields.iter().map(|field| {
        let ident = &field.ident;
        let ty = &field.ty;
        let wire = &field.wire;
        if field.skip {
            let value = match &field.default {
                Some(default) => quote! {{
                    let __openui_default: #ty = #default;
                    __openui_default
                }},
                None => quote! { ::core::default::Default::default() },
            };
            return quote! { #ident: #value };
        }
        let decode = quote! {
            <#ty as ::openui_gpui::typed::OpenUiPropType>::openui_decode(__openui_raw)
                .map_err(|__openui_error| __openui_error.at(#wire))?
        };
        let value = if let Some(default) = &field.default {
            quote! {{
                match #map.get(#wire) {
                    ::std::option::Option::Some(__openui_raw)
                        if !__openui_raw.is_nullish() => #decode,
                    _ => {
                        let __openui_default: #ty = #default;
                        __openui_default
                    }
                }
            }}
        } else if field.required {
            quote! {{
                match #map.get(#wire) {
                    ::std::option::Option::Some(__openui_raw) => {
                        if __openui_raw.is_nullish() {
                            return ::std::result::Result::Err(
                                ::openui_gpui::typed::DecodeError::null_required(#wire),
                            );
                        }
                        #decode
                    }
                    ::std::option::Option::None => {
                        return ::std::result::Result::Err(
                            ::openui_gpui::typed::DecodeError::missing(#wire),
                        );
                    }
                }
            }}
        } else {
            quote! {{
                match #map.get(#wire) {
                    ::std::option::Option::Some(__openui_raw) => #decode,
                    ::std::option::Option::None => ::core::default::Default::default(),
                }
            }}
        };
        quote! { #ident: #value }
    });
    quote! { #(#inits),* }
}

// ---------------------------------------------------------------------------
// Type inspection
// ---------------------------------------------------------------------------

/// The last path segment of a type, if it is a path type.
pub(crate) fn leaf_ident(ty: &Type) -> Option<&Ident> {
    match ty {
        Type::Paren(inner) => leaf_ident(&inner.elem),
        Type::Group(inner) => leaf_ident(&inner.elem),
        Type::Path(path) if path.qself.is_none() => {
            path.path.segments.last().map(|segment| &segment.ident)
        }
        _ => None,
    }
}

/// The generic type arguments of a path type.
fn generic_types(ty: &Type) -> Option<Vec<&Type>> {
    let Type::Path(path) = ty else {
        return None;
    };
    if path.qself.is_some() {
        return None;
    }
    let segment = path.path.segments.last()?;
    let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    Some(
        arguments
            .args
            .iter()
            .filter_map(|argument| match argument {
                GenericArgument::Type(ty) => Some(ty),
                _ => None,
            })
            .collect(),
    )
}

/// `Option<T>`'s `T`, if the type is `Option`.
pub(crate) fn outer_option_inner(ty: &Type) -> Option<&Type> {
    if leaf_ident(ty).map(unraw).as_deref() == Some("Option") {
        return generic_types(ty)?.first().copied();
    }
    None
}

/// Whether the type is `OpenUiActionPlan`, possibly behind `Option`.
pub(crate) fn is_action_plan(ty: &Type) -> bool {
    if leaf_ident(ty).map(unraw).as_deref() == Some("OpenUiActionPlan") {
        return true;
    }
    outer_option_inner(ty).is_some_and(is_action_plan)
}

/// Whether any leaf of the type is `name` (through Option, Vec, maps, Box).
pub(crate) fn contains_leaf(ty: &Type, name: &str) -> bool {
    if leaf_ident(ty).map(unraw).as_deref() == Some(name) {
        return true;
    }
    if let Some(generics) = generic_types(ty) {
        if generics.iter().any(|inner| contains_leaf(inner, name)) {
            return true;
        }
    }
    false
}

/// Rejects types the schema cannot express, with a message that names the fix.
fn validate_type(ty: &Type) -> Result<(), String> {
    match ty {
        Type::Paren(inner) => validate_type(&inner.elem),
        Type::Group(inner) => validate_type(&inner.elem),
        Type::Path(path) => {
            if path.qself.is_some() {
                return Err(format!(
                    "unsupported prop type `{}`; use a named type or a supported container",
                    ty.to_token_stream()
                ));
            }
            let Some(segment) = path.path.segments.last() else {
                return Err("unsupported empty prop type".to_owned());
            };
            let leaf = unraw(&segment.ident);
            let Some(generics) = generic_types(ty) else {
                if leaf == "String"
                    || matches!(
                        leaf.as_str(),
                        "bool"
                            | "i8"
                            | "i16"
                            | "i32"
                            | "i64"
                            | "isize"
                            | "u8"
                            | "u16"
                            | "u32"
                            | "u64"
                            | "usize"
                            | "f32"
                            | "f64"
                            | "OpenUiChildren"
                            | "OpenUiValue"
                            | "OpenUiActionPlan"
                            | "OpenUiRules"
                    )
                {
                    return Ok(());
                }
                if matches!(
                    leaf.as_str(),
                    "Date"
                        | "DateTime"
                        | "NaiveDate"
                        | "NaiveDateTime"
                        | "SystemTime"
                        | "Duration"
                        | "Instant"
                        | "Path"
                        | "PathBuf"
                        | "OsStr"
                        | "OsString"
                        | "Uuid"
                        | "Url"
                ) {
                    return Err(format!(
                        "`{leaf}` is not an OpenUI prop type; the model writes plain JSON, so \
                         use String (for example an ISO-8601 date), a model struct, or OpenUiValue"
                    ));
                }
                // Any other named type is assumed to derive model, choice, or
                // component; a missing derive surfaces as a trait error.
                return Ok(());
            };
            match leaf.as_str() {
                "Option" | "Vec" | "Box" | "OpenUiBinding" => {
                    if generics.len() != 1 {
                        return Err(format!(
                            "`{leaf}` takes exactly one type argument in a prop type"
                        ));
                    }
                    validate_type(generics[0])
                }
                "HashMap" | "IndexMap" => {
                    if generics.len() != 2 {
                        return Err(format!(
                            "`{leaf}` takes exactly two type arguments: `{leaf}<String, T>`"
                        ));
                    }
                    if leaf_ident(generics[0]).map(unraw).as_deref() != Some("String") {
                        return Err(format!(
                            "`{leaf}` prop keys must be `String`, not `{}`",
                            generics[0].to_token_stream()
                        ));
                    }
                    validate_type(generics[1])
                }
                _ => Err(format!(
                    "unsupported generic prop type `{leaf}<...>`; supported containers are \
                     Option, Vec, HashMap, IndexMap, Box, and OpenUiBinding"
                )),
            }
        }
        Type::Tuple(tuple) => Err(if tuple.elems.is_empty() {
            "`()` is not a prop type; use OpenUiValue for untyped data".to_owned()
        } else {
            format!(
                "unsupported tuple prop type `{}`; use a named model struct or a Vec",
                ty.to_token_stream()
            )
        }),
        Type::Reference(_) => Err(format!(
            "unsupported reference prop type `{}`; props own their values (use String, not &str)",
            ty.to_token_stream()
        )),
        Type::Array(_) | Type::Slice(_) => Err(format!(
            "unsupported array prop type `{}`; use Vec<T>",
            ty.to_token_stream()
        )),
        Type::BareFn(_) | Type::TraitObject(_) | Type::ImplTrait(_) => Err(format!(
            "unsupported prop type `{}`; take an action as `OpenUiActionPlan` or children as \
             `OpenUiChildren`",
            ty.to_token_stream()
        )),
        Type::Ptr(_) => Err("raw pointers are not prop types".to_owned()),
        _ => Err(format!(
            "unsupported prop type `{}`; see the typed module docs for the supported types",
            ty.to_token_stream()
        )),
    }
}
