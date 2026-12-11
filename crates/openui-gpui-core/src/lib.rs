#![forbid(unsafe_code)]
//! Pure Rust implementation of OpenUI Lang 1.0/1.1/1.3.
//!
//! This crate is the headless engine: lexing, batch and streaming parsing,
//! evaluation, materialization, state, validation rules, edit merging, the
//! `]]>openui:` message protocol, `LibrarySpec` handling, and deterministic
//! system-prompt generation.
//!
//! It has no UI toolkit dependency and no async runtime dependency. A host
//! supplies tool implementations and renders the materialized element tree.

pub mod builtins;
pub mod error;
pub mod eval;
pub mod js;
pub mod lex;
pub mod library;
pub mod materialize;
pub mod merge;
pub mod message;
pub mod ordered;
pub mod parse;
pub mod prompt;
pub mod rules;
pub mod runtime;
pub mod schema;
pub mod serialize;
pub mod signature;
pub mod source;
pub mod stream;
pub mod syntax;
pub mod types;

pub use error::{
    ErrorSeverity, OpenUiError, OpenUiErrorCode, OpenUiErrorSource, OpenUiLibraryError,
};
pub use ordered::{OrderedJson, OrderedObject};
