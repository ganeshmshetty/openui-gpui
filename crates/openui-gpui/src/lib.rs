#![forbid(unsafe_code)]
//! GPUI runtime for OpenUI Lang.
//!
//! Provides `OpenUiView`, `OpenUiSession`, the stable `NodeTree`, form
//! handling, the action runner, and async query/mutation execution on GPUI's
//! executor. Re-exports the core engine and derive macros.
//!
//! This crate ships no visual widgets; applications bring their own or opt
//! into `openui-gpui-ui`.
//!
//! The [`typed`] module is the schema-only typed component layer: derives
//! generate ordered JSON Schema, prompt signatures, and decoders without any
//! GPUI dependency.

#[cfg(feature = "gpui")]
pub mod check_spec;
#[cfg(feature = "gpui")]
pub mod library;
#[cfg(feature = "gpui")]
pub mod motion;
#[cfg(feature = "gpui")]
pub mod render;
pub mod state;
pub mod typed;
#[cfg(feature = "gpui")]
pub mod view;

#[cfg(feature = "gpui")]
pub use check_spec::{SpecCheckError, check_spec};
#[cfg(feature = "gpui")]
pub use library::{ComponentRenderer, OpenUiLibrary, OpenUiLibraryBuilder};
#[cfg(feature = "gpui")]
pub use motion::{
    BASE as MOTION_BASE, ENTER as MOTION_ENTER, EnterTracker, FAST as MOTION_FAST,
    MotionPreference, STAGGER as MOTION_STAGGER, ease_in_out_cubic, init_motion, motion_preference,
};
#[cfg(feature = "gpui")]
pub use render::{NodePath, PathSegment, RenderError, RenderScope, WidgetStore};
pub use state::{OpenUiState, OpenUiStateError};
#[cfg(feature = "gpui")]
pub use view::{
    OpenUiErrorCallback, OpenUiEventCallback, OpenUiParseResultCallback, OpenUiView, ToolProvider,
};

pub use openui_gpui_core as core;
pub use openui_gpui_core::error::OpenUiLibraryError;
pub use openui_gpui_core::library::{Library, LibrarySpec};
pub use openui_gpui_core::ordered;
pub use openui_gpui_core::ordered::{OrderedJson, OrderedObject};
pub use openui_gpui_core::parse::ParseResult;
pub use openui_gpui_core::prompt::PromptOptions;
pub use openui_gpui_core::runtime::{
    ActionContext, Effect, FieldValue, MutationId, OpenUiEvent, QueryId, QueryStateView, Runtime,
    ToolError, Update,
};
pub use openui_gpui_core::types::{ActionPlan, ActionStep, Binding, ElementNode, PropMap, Value};
pub use openui_gpui_macros::{
    OpenUIAction, OpenUIChoice, OpenUIComponent, OpenUIFunction, OpenUIModel, OpenUITool,
};
pub use typed::{
    ActionSpec, ChoiceSpec, ComponentSpec, DecodeError, Defs, FunctionSpec, ModelSpec,
    OpenUiActionPlan, OpenUiActionSchema, OpenUiBinding, OpenUiChildren, OpenUiChoiceSchema,
    OpenUiComponentSchema, OpenUiDefault, OpenUiFunction, OpenUiFunctionSchema, OpenUiModelSchema,
    OpenUiPropType, OpenUiRules, OpenUiToolSchema, OpenUiValue, ToolSpec, TypedLibrary, TypedProp,
};
