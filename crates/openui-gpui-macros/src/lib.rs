#![forbid(unsafe_code)]
//! Derive macros for typed OpenUI component libraries.
//!
//! Provides `OpenUIComponent`, `OpenUIModel`, `OpenUIChoice`, `OpenUIFunction`,
//! `OpenUIAction`, and `OpenUITool`. The generated code targets
//! `openui-gpui`'s typed schema layer and preserves struct field declaration
//! order as OpenUI positional argument order.

mod attr;
mod call;
mod choice;
mod component;
mod fields;
mod model;
mod names;
mod tool;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

/// Derives the ordered schema, signature, and prop decoder for a component.
///
/// Applies to a struct with named fields. `///` docs become descriptions;
/// `#[openui(name = "...")]`, `#[openui(default = ...)]`,
/// `#[openui(skip)]`, `#[openui(inline)]`, and `#[openui(actions(A, B))]`
/// adjust individual props.
#[proc_macro_derive(OpenUIComponent, attributes(openui))]
pub fn derive_component(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    component::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives a named model, an inline object (`#[openui(inline)]`), or a union
/// enum (`A | B` -> `anyOf`).
///
/// A struct is a named model unless `#[openui(inline)]` is written. A union is
/// inline unless `#[openui(name = "...")]` names it, which is required for a
/// recursive union.
#[proc_macro_derive(OpenUIModel, attributes(openui))]
pub fn derive_model(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    model::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives a string or integer choice enum (`#[openui(integer)]`).
///
/// A string variant writes its Rust name in snake_case unless
/// `#[openui(rename = "...")]` overrides it. An integer choice writes each
/// variant's discriminant. `as_wire`/`from_wire` are generated alongside the
/// schema and signature.
#[proc_macro_derive(OpenUIChoice, attributes(openui))]
pub fn derive_choice(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    choice::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives a pure library function's params, return schema, and decoder.
///
/// The type must also implement `openui_gpui::typed::OpenUiFunction` with
/// `fn call(&self) -> Result<Self::Return, String>`; the struct's fields are
/// the decoded arguments.
#[proc_macro_derive(OpenUIFunction, attributes(openui))]
pub fn derive_function(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    call::expand_function(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives a custom host-handled action's params and schema.
#[proc_macro_derive(OpenUIAction, attributes(openui))]
pub fn derive_action(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    call::expand_action(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives an MCP-style tool declaration.
#[proc_macro_derive(OpenUITool, attributes(openui))]
pub fn derive_tool(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    tool::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
