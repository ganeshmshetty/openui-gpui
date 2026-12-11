//! Typed OpenUI component library layer.
//!
//! This module is the schema half of the typed API: a Rust struct declares the
//! props a model may write, and the derive macros turn it into the ordered
//! JSON Schema fragment, the prompt signature, and a decoder that reads
//! evaluated language values back into the struct. It has no dependency on
//! GPUI; rendering comes later.
//!
//! # Defining a component
//!
//! ```
//! use openui_gpui::{OpenUIComponent, OpenUIChoice, OpenUIModel};
//! use openui_gpui::typed::{ComponentSpec, OpenUiComponentSchema, OpenUiModelSchema};
//!
//! #[derive(OpenUIChoice, Clone, Copy)]
//! enum Status {
//!     Open,
//!     Closed,
//! }
//!
//! #[derive(OpenUIModel)]
//! /// One data series.
//! struct Series {
//!     name: String,
//!     values: Vec<f64>,
//! }
//!
//! #[derive(OpenUIComponent)]
//! /// Sales overview.
//! struct RevenueCard {
//!     /// Card title.
//!     title: String,
//!     series: Vec<Series>,
//!     #[openui(default = 0.0)]
//!     total: f64,
//!     status: Option<Status>,
//! }
//!
//! let spec: ComponentSpec = RevenueCard::component_spec();
//! assert_eq!(
//!     spec.signature,
//!     "RevenueCard(title: string, series: Series[], total?: number, status?: \"open\" | \"closed\")"
//! );
//! ```
//!
//! Field declaration order is positional order. Required props (non-`Option`,
//! no default) must come before optional props; a `#[openui(default = …)]`
//! prop counts as optional for that rule and still lists its default in the
//! schema, as the OpenUI library spec does.
//!
//! # Traits
//!
//! The derives implement one schema trait per kind
//! ([`OpenUiComponentSchema`], [`OpenUiModelSchema`], [`OpenUiChoiceSchema`],
//! [`OpenUiFunctionSchema`], [`OpenUiActionSchema`], [`OpenUiToolSchema`]) and
//! [`OpenUiPropType`] for field-position types. [`TypedLibrary`] assembles the
//! derived specs into the LibrarySpec JSON core already validates and parses.
//!
//! # Runtime placeholders
//!
//! [`OpenUiChildren`], [`OpenUiBinding`], [`OpenUiActionPlan`],
//! [`OpenUiRules`], and [`OpenUiValue`] are type and schema handles. They
//! carry decoded core [`Value`]s where a renderer will need them; they do not
//! render anything.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use indexmap::IndexMap;

use openui_gpui_core::error::OpenUiLibraryError;
use openui_gpui_core::library::{Library, LibrarySpec};
use openui_gpui_core::ordered::{OrderedJson, OrderedObject};
use openui_gpui_core::types::{ActionPlan, PropMap, Value};

/// The `$schema` URI the library schema uses.
pub const SCHEMA_URI: &str = "https://json-schema.org/draft/2020-12/schema";

// ---------------------------------------------------------------------------
// Spec types
// ---------------------------------------------------------------------------

/// One declared prop of a component, model, function, action, or tool.
#[derive(Clone, Debug, PartialEq)]
pub struct TypedProp {
    /// The wire name (what the model writes).
    pub name: String,
    /// The prop description from `///` docs, when present.
    pub description: Option<String>,
    /// Whether the prop is non-optional by type (`Option<T>` is optional).
    ///
    /// A prop with a [`default`](Self::default) still reports `required` here;
    /// [`Self::is_optional`] also accounts for the default, mirroring
    /// `ParamDef::is_optional` in core.
    pub required: bool,
    /// The schema constant default, when the prop declared one.
    pub default: Option<OrderedJson>,
    /// The value type's JSON Schema fragment, without description or default.
    pub schema: OrderedJson,
    /// Whether the prop's signature type is `$binding<T>`.
    pub bindable: bool,
    /// The type text used in the parent signature (before `$binding` wrapping).
    pub signature: String,
}

impl TypedProp {
    /// Creates a prop.
    pub fn new(name: impl Into<String>, schema: OrderedJson, signature: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: None,
            required: true,
            default: None,
            schema,
            bindable: false,
            signature: signature.into(),
        }
    }

    /// Whether the prop may be omitted at the end of a positional call.
    pub fn is_optional(&self) -> bool {
        !self.required || self.default.is_some()
    }

    /// The signature fragment, for example `title: string` or
    /// `value?: $binding<string>`.
    pub fn signature_text(&self) -> String {
        let value_type = if self.bindable {
            format!("$binding<{}>", self.signature)
        } else {
            self.signature.clone()
        };
        let optional = if self.is_optional() { "?" } else { "" };
        format!("{}{}: {}", self.name, optional, value_type)
    }

    /// The JSON Schema fragment with `default` first and `description` last.
    pub fn fragment(&self) -> OrderedJson {
        let mut object = OrderedObject::new();
        if let Some(default) = &self.default {
            object.insert("default", default.clone());
        }
        if let Some(body) = self.schema.as_object() {
            for (key, value) in body.iter() {
                object.insert(key, value.clone());
            }
        } else {
            object.insert("allOf", OrderedJson::Array(vec![self.schema.clone()]));
        }
        if let Some(description) = &self.description {
            object.insert("description", OrderedJson::String(description.clone()));
        }
        OrderedJson::Object(object)
    }
}

/// A validated-enough typed description of one component.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentSpec {
    /// The component name the model writes.
    pub name: String,
    /// The component description from `///` docs.
    pub description: Option<String>,
    /// The prompt signature.
    pub signature: String,
    /// Props in positional order.
    pub props: Vec<TypedProp>,
}

impl ComponentSpec {
    /// Builds a component spec, deriving the signature from the props.
    pub fn new(
        name: impl Into<String>,
        description: Option<String>,
        props: Vec<TypedProp>,
    ) -> Self {
        let name = name.into();
        let signature = component_signature(&name, &props);
        Self {
            name,
            description,
            signature,
            props,
        }
    }

    /// The component's `$defs` object schema in positional order.
    pub fn schema(&self) -> OrderedJson {
        named_object_schema(&self.props, &self.name, self.description.as_deref())
    }
}

/// The kind of definition a [`ModelSpec`] holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelKind {
    /// A named object, listed like a component.
    Object,
    /// An object written inline where it is used.
    InlineObject,
    /// A named union (`anyOf`).
    Union,
    /// A union written inline where it is used.
    InlineUnion,
}

/// A typed description of one model (data) type.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelSpec {
    /// The type name; an inline model's name is diagnostic only.
    pub name: String,
    /// The description from `///` docs.
    pub description: Option<String>,
    /// The prompt signature: the type name when named, else the object/union.
    pub signature: String,
    /// Whether the model is inline (not registered as a library entry).
    pub inline: bool,
    /// The model's schema, including `id` when named.
    pub schema: OrderedJson,
}

impl ModelSpec {
    /// Whether the model is an inline object or union.
    pub fn is_inline(&self) -> bool {
        self.inline
    }
}

/// A typed description of a choice enum.
#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceSpec {
    /// The type name (diagnostic only; choices are inline).
    pub name: String,
    /// The wire values in declaration order.
    pub values: Vec<OrderedJson>,
    /// The prompt signature, for example `"open" | "closed"`.
    pub signature: String,
    /// The schema fragment, for example `{"type":"string","enum":[…]}`.
    pub schema: OrderedJson,
}

/// A typed description of a pure library function.
#[derive(Clone, Debug, PartialEq)]
pub struct FunctionSpec {
    /// The function name the model writes after `@`.
    pub name: String,
    /// The description from `///` docs.
    pub description: Option<String>,
    /// Params in positional order.
    pub params: Vec<TypedProp>,
    /// The return schema, when the function returns a value.
    pub returns: Option<OrderedJson>,
    /// The prompt signature, including `→ Return`.
    pub signature: String,
}

impl FunctionSpec {
    /// Builds a function spec and its signature.
    pub fn new(
        name: impl Into<String>,
        description: Option<String>,
        params: Vec<TypedProp>,
        returns: Option<OrderedJson>,
        returns_signature: Option<String>,
    ) -> Self {
        let name = name.into();
        let mut signature = format!("{name}({})", signature_parameters(&params));
        if let Some(returns) = &returns_signature {
            signature.push_str(" → ");
            signature.push_str(returns);
        }
        Self {
            name,
            description,
            params,
            returns,
            signature,
        }
    }

    /// The `schema.functions` object: description, params, returns.
    pub fn schema(&self) -> OrderedJson {
        let mut object = OrderedObject::new();
        if let Some(description) = &self.description {
            object.insert("description", OrderedJson::String(description.clone()));
        }
        object.insert("params", object_schema(&self.params, true, true));
        if let Some(returns) = &self.returns {
            object.insert("returns", returns.clone());
        }
        OrderedJson::Object(object)
    }
}

/// A typed description of a custom host-handled action.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionSpec {
    /// The action name the model writes after `@`.
    pub name: String,
    /// The description from `///` docs.
    pub description: Option<String>,
    /// Params in positional order.
    pub params: Vec<TypedProp>,
    /// The prompt signature (actions never print a return type).
    pub signature: String,
}

impl ActionSpec {
    /// Builds an action spec and its signature.
    pub fn new(
        name: impl Into<String>,
        description: Option<String>,
        params: Vec<TypedProp>,
    ) -> Self {
        let name = name.into();
        let signature = format!("{name}({})", signature_parameters(&params));
        Self {
            name,
            description,
            params,
            signature,
        }
    }

    /// The `schema.actions` object: description and params.
    pub fn schema(&self) -> OrderedJson {
        let mut object = OrderedObject::new();
        if let Some(description) = &self.description {
            object.insert("description", OrderedJson::String(description.clone()));
        }
        object.insert("params", object_schema(&self.params, true, true));
        OrderedJson::Object(object)
    }
}

/// A typed description of an MCP-style tool.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    /// The tool name (`snake_case` by default).
    pub name: String,
    /// The description from `///` docs.
    pub description: Option<String>,
    /// The input schema, in field order.
    pub input_schema: OrderedJson,
    /// The output schema; `{}` when the tool returns nothing.
    pub output_schema: OrderedJson,
}

// ---------------------------------------------------------------------------
// Traits
// ---------------------------------------------------------------------------

/// A type usable as a prop, model field, function param, or tool field.
///
/// Implementations for primitives, containers, and the runtime placeholders
/// live here; the derives implement it for choices, models, and components.
pub trait OpenUiPropType: Sized {
    /// The JSON Schema fragment for the value type (no `$binding` wrapper).
    fn openui_schema() -> OrderedJson;

    /// The signature type text, for example `string`, `Series[]`, `"a" | "b"`.
    fn openui_signature() -> String;

    /// The schema written inline instead of `$ref`ed where the owner asks.
    fn openui_inline_schema() -> OrderedJson {
        Self::openui_schema()
    }

    /// The signature written inline instead of by name.
    fn openui_inline_signature() -> String {
        Self::openui_signature()
    }

    /// Whether an array item of this type needs parentheses in a signature.
    fn openui_is_union() -> bool {
        false
    }

    /// Whether the prop's signature type is `$binding<T>`.
    fn openui_bindable() -> bool {
        false
    }

    /// Collects the named `$defs` entries this type transitively references.
    fn openui_defs(_defs: &mut Defs) {}

    /// Decodes an evaluated value into this type.
    fn openui_decode(value: &Value) -> Result<Self, DecodeError>;
}

/// A component's generated schema, signature, decoder, and definitions.
pub trait OpenUiComponentSchema: Sized {
    /// The component name the model writes.
    fn openui_name() -> &'static str;

    /// The ordered component spec.
    fn component_spec() -> ComponentSpec;

    /// Decodes an evaluated prop map into the struct.
    fn component_from_props(props: &PropMap) -> Result<Self, DecodeError>;

    /// Decodes a component instance into the struct.
    fn component_from_value(value: &Value) -> Result<Self, DecodeError> {
        match value {
            Value::Element(element) => Self::component_from_props(&element.props),
            other => Err(DecodeError::expected(
                "component instance",
                other.type_name(),
            )),
        }
    }

    /// Collects this component's `$defs` entry and everything its props reach.
    fn openui_component_defs(defs: &mut Defs);
}

/// A model's generated schema, signature, decoder, and definitions.
pub trait OpenUiModelSchema: Sized {
    /// The model's type name.
    fn openui_name() -> &'static str;

    /// Whether the model is written inline instead of registered by name.
    fn openui_is_inline() -> bool;

    /// The schema a field uses: `$ref` when named, inline otherwise.
    fn openui_model_schema() -> OrderedJson;

    /// The schema written inline (object or `anyOf`).
    fn openui_inline_schema() -> OrderedJson;

    /// The signature a field prints: the name when named, inline otherwise.
    fn openui_model_signature() -> String;

    /// The inline signature text.
    fn openui_inline_signature() -> String;

    /// The ordered model spec.
    fn model_spec() -> ModelSpec;

    /// Decodes an object's props into the model.
    fn model_from_props(props: &PropMap) -> Result<Self, DecodeError>;

    /// Decodes a value into the model.
    fn openui_model_decode(value: &Value) -> Result<Self, DecodeError>;

    /// Collects this model's `$defs` entry (when named) and its references.
    fn openui_model_defs(defs: &mut Defs);
}

/// A choice enum's wire mapping and schema.
pub trait OpenUiChoiceSchema: Sized {
    /// The schema fragment: an enum with `type` string or number.
    fn openui_choice_schema() -> OrderedJson;

    /// The signature, for example `"open" | "closed"` or `1 | 2`.
    fn openui_choice_signature() -> String;

    /// The wire values in declaration order.
    fn openui_wire_values() -> Vec<OrderedJson>;

    /// The wire value for one enum value.
    fn as_wire(&self) -> OrderedJson;

    /// Parses a wire value.
    fn from_wire(value: &Value) -> Option<Self>;

    /// The ordered choice spec.
    fn choice_spec() -> ChoiceSpec;
}

/// A pure library function's schema and argument decoder.
pub trait OpenUiFunctionSchema: Sized {
    /// The function's return type.
    type Return;

    /// The ordered function spec.
    fn function_spec() -> FunctionSpec;

    /// Decodes the evaluated named arguments into the param struct.
    fn function_from_args(args: &PropMap) -> Result<Self, DecodeError>;

    /// Collects the models the params reference.
    fn openui_function_defs(defs: &mut Defs);
}

/// The host implementation contract a `#[derive(OpenUIFunction)]` type fulfils.
pub trait OpenUiFunction: OpenUiFunctionSchema {
    /// Runs the function. Arguments are the struct's fields.
    fn call(&self) -> Result<Self::Return, String>;
}

/// A custom action's schema and argument decoder.
pub trait OpenUiActionSchema: Sized {
    /// The action name the model writes after `@`.
    fn openui_action_name() -> &'static str;

    /// The ordered action spec.
    fn action_spec() -> ActionSpec;

    /// Decodes the evaluated named arguments into the param struct.
    fn action_from_args(args: &PropMap) -> Result<Self, DecodeError>;

    /// The `$defs` entry a restricted action slot references.
    fn openui_action_def() -> OrderedJson;

    /// Collects the action def and any model defs its params reference.
    fn openui_action_defs(defs: &mut Defs);
}

/// A typed tool declaration.
pub trait OpenUiToolSchema: Sized {
    /// The MCP-style tool spec.
    fn tool_spec() -> ToolSpec;

    /// Collects the models the tool's fields reference.
    fn openui_tool_defs(defs: &mut Defs);
}

/// A value usable as a schema constant (`#[openui(default = …)]`).
pub trait OpenUiDefault {
    /// Converts the constant to ordered JSON.
    fn openui_default(self) -> OrderedJson;
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

/// A decode failure with a dotted/indexed path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError {
    /// The path to the offending value, for example `series[0].name`.
    pub path: String,
    /// The human-readable problem.
    pub message: String,
}

impl DecodeError {
    /// Creates an error at the root.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            path: String::new(),
            message: message.into(),
        }
    }

    /// Creates a missing-prop error.
    pub fn missing(name: &str) -> Self {
        Self {
            path: name.to_owned(),
            message: "missing required prop".to_owned(),
        }
    }

    /// Creates a type mismatch error.
    pub fn expected(expected: &str, actual: &str) -> Self {
        Self::new(format!("expected {expected}, got {actual}"))
    }

    /// Creates a null-required-prop error.
    pub fn null_required(name: &str) -> Self {
        Self {
            path: name.to_owned(),
            message: "required prop is null".to_owned(),
        }
    }

    /// Prefixes the path with a prop or field name.
    pub fn at(mut self, segment: &str) -> Self {
        self.path = if self.path.starts_with('[') {
            format!("{segment}{}", self.path)
        } else if self.path.is_empty() {
            segment.to_owned()
        } else {
            format!("{segment}.{}", self.path)
        };
        self
    }

    /// Prefixes the path with an array index.
    pub fn at_index(mut self, index: usize) -> Self {
        self.path = if self.path.is_empty() {
            format!("[{index}]")
        } else {
            format!("[{index}].{}", self.path)
        };
        self
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            formatter.write_str(&self.message)
        } else {
            write!(formatter, "{}: {}", self.path, self.message)
        }
    }
}

impl std::error::Error for DecodeError {}

fn decode_number(value: &Value) -> Result<f64, DecodeError> {
    match value {
        Value::Number(number) if number.is_finite() => Ok(*number),
        Value::Number(_) => Err(DecodeError::new("expected a finite number")),
        other => Err(DecodeError::expected("number", other.type_name())),
    }
}

fn decode_integer(value: &Value) -> Result<i64, DecodeError> {
    let number = decode_number(value)?;
    if number.fract() != 0.0 {
        return Err(DecodeError::new(format!(
            "expected an integer, got {number}"
        )));
    }
    if number < i64::MIN as f64 || number > i64::MAX as f64 {
        return Err(DecodeError::new("integer is out of range"));
    }
    Ok(number as i64)
}

fn decode_unsigned(value: &Value) -> Result<u64, DecodeError> {
    let number = decode_integer(value)?;
    u64::try_from(number).map_err(|_| DecodeError::new("expected an unsigned integer"))
}

// ---------------------------------------------------------------------------
// Primitive and container prop types
// ---------------------------------------------------------------------------

impl OpenUiPropType for String {
    fn openui_schema() -> OrderedJson {
        typed_schema("string")
    }

    fn openui_signature() -> String {
        "string".to_owned()
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        value
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| DecodeError::expected("string", value.type_name()))
    }
}

impl OpenUiPropType for bool {
    fn openui_schema() -> OrderedJson {
        typed_schema("boolean")
    }

    fn openui_signature() -> String {
        "boolean".to_owned()
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        value
            .as_bool()
            .ok_or_else(|| DecodeError::expected("boolean", value.type_name()))
    }
}

macro_rules! float_prop {
    ($($type:ty),*) => {$(
        impl OpenUiPropType for $type {
            fn openui_schema() -> OrderedJson {
                typed_schema("number")
            }

            fn openui_signature() -> String {
                "number".to_owned()
            }

            fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
                Ok(decode_number(value)? as $type)
            }
        }
    )*};
}

float_prop!(f32, f64);

macro_rules! signed_prop {
    ($($type:ty),*) => {$(
        impl OpenUiPropType for $type {
            fn openui_schema() -> OrderedJson {
                typed_schema("number")
            }

            fn openui_signature() -> String {
                "number".to_owned()
            }

            fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
                let number = decode_integer(value)?;
                <$type>::try_from(number)
                    .map_err(|_| DecodeError::new("integer is out of range"))
            }
        }
    )*};
}

signed_prop!(i8, i16, i32, i64, isize);

macro_rules! unsigned_prop {
    ($($type:ty),*) => {$(
        impl OpenUiPropType for $type {
            fn openui_schema() -> OrderedJson {
                typed_schema("number")
            }

            fn openui_signature() -> String {
                "number".to_owned()
            }

            fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
                let number = decode_unsigned(value)?;
                <$type>::try_from(number)
                    .map_err(|_| DecodeError::new("integer is out of range"))
            }
        }
    )*};
}

unsigned_prop!(u8, u16, u32, u64, usize);

impl<T: OpenUiPropType> OpenUiPropType for Option<T> {
    fn openui_schema() -> OrderedJson {
        T::openui_schema()
    }

    fn openui_inline_schema() -> OrderedJson {
        T::openui_inline_schema()
    }

    fn openui_signature() -> String {
        T::openui_signature()
    }

    fn openui_inline_signature() -> String {
        T::openui_inline_signature()
    }

    fn openui_is_union() -> bool {
        T::openui_is_union()
    }

    fn openui_bindable() -> bool {
        T::openui_bindable()
    }

    fn openui_defs(defs: &mut Defs) {
        T::openui_defs(defs);
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        if value.is_nullish() {
            Ok(None)
        } else {
            T::openui_decode(value).map(Some)
        }
    }
}

impl<T: OpenUiPropType> OpenUiPropType for Box<T> {
    fn openui_schema() -> OrderedJson {
        T::openui_schema()
    }

    fn openui_inline_schema() -> OrderedJson {
        T::openui_inline_schema()
    }

    fn openui_signature() -> String {
        T::openui_signature()
    }

    fn openui_inline_signature() -> String {
        T::openui_inline_signature()
    }

    fn openui_is_union() -> bool {
        T::openui_is_union()
    }

    fn openui_bindable() -> bool {
        T::openui_bindable()
    }

    fn openui_defs(defs: &mut Defs) {
        T::openui_defs(defs);
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        T::openui_decode(value).map(Box::new)
    }
}

impl<T: OpenUiPropType> OpenUiPropType for Vec<T> {
    fn openui_schema() -> OrderedJson {
        let mut object = OrderedObject::new();
        object.insert("type", OrderedJson::String("array".to_owned()));
        object.insert("items", T::openui_schema());
        OrderedJson::Object(object)
    }

    fn openui_inline_schema() -> OrderedJson {
        let mut object = OrderedObject::new();
        object.insert("type", OrderedJson::String("array".to_owned()));
        object.insert("items", T::openui_inline_schema());
        OrderedJson::Object(object)
    }

    fn openui_signature() -> String {
        array_signature(T::openui_signature(), T::openui_is_union())
    }

    fn openui_inline_signature() -> String {
        array_signature(T::openui_inline_signature(), T::openui_is_union())
    }

    fn openui_defs(defs: &mut Defs) {
        T::openui_defs(defs);
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        let Some(items) = value.as_array() else {
            return Err(DecodeError::expected("array", value.type_name()));
        };
        let mut decoded = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            decoded.push(T::openui_decode(item).map_err(|error| error.at_index(index))?);
        }
        Ok(decoded)
    }
}

fn map_schema<T: OpenUiPropType>() -> OrderedJson {
    let mut property_names = OrderedObject::new();
    property_names.insert("type", OrderedJson::String("string".to_owned()));
    let mut object = OrderedObject::new();
    object.insert("type", OrderedJson::String("object".to_owned()));
    object.insert("propertyNames", OrderedJson::Object(property_names));
    object.insert("additionalProperties", T::openui_schema());
    OrderedJson::Object(object)
}

fn map_inline_schema<T: OpenUiPropType>() -> OrderedJson {
    let mut property_names = OrderedObject::new();
    property_names.insert("type", OrderedJson::String("string".to_owned()));
    let mut object = OrderedObject::new();
    object.insert("type", OrderedJson::String("object".to_owned()));
    object.insert("propertyNames", OrderedJson::Object(property_names));
    object.insert("additionalProperties", T::openui_inline_schema());
    OrderedJson::Object(object)
}

fn decode_map<T: OpenUiPropType, M: FromIterator<(String, T)>>(
    value: &Value,
) -> Result<M, DecodeError> {
    let Some(object) = value.as_object() else {
        return Err(DecodeError::expected("object", value.type_name()));
    };
    let mut entries = Vec::with_capacity(object.len());
    for (key, item) in object {
        let decoded = T::openui_decode(item).map_err(|error| error.at(key))?;
        entries.push((key.clone(), decoded));
    }
    Ok(entries.into_iter().collect())
}

impl<T: OpenUiPropType> OpenUiPropType for HashMap<String, T> {
    fn openui_schema() -> OrderedJson {
        map_schema::<T>()
    }

    fn openui_inline_schema() -> OrderedJson {
        map_inline_schema::<T>()
    }

    fn openui_signature() -> String {
        format!("Record<string, {}>", T::openui_signature())
    }

    fn openui_inline_signature() -> String {
        format!("Record<string, {}>", T::openui_inline_signature())
    }

    fn openui_defs(defs: &mut Defs) {
        T::openui_defs(defs);
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        decode_map(value)
    }
}

impl<T: OpenUiPropType> OpenUiPropType for IndexMap<String, T> {
    fn openui_schema() -> OrderedJson {
        map_schema::<T>()
    }

    fn openui_inline_schema() -> OrderedJson {
        map_inline_schema::<T>()
    }

    fn openui_signature() -> String {
        format!("Record<string, {}>", T::openui_signature())
    }

    fn openui_inline_signature() -> String {
        format!("Record<string, {}>", T::openui_inline_signature())
    }

    fn openui_defs(defs: &mut Defs) {
        T::openui_defs(defs);
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        decode_map(value)
    }
}

// ---------------------------------------------------------------------------
// Runtime placeholders
// ---------------------------------------------------------------------------

/// Any component instances in a content slot (`any[]`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenUiChildren {
    values: Vec<Value>,
}

impl OpenUiChildren {
    /// Wraps evaluated child values.
    pub fn new(values: Vec<Value>) -> Self {
        Self { values }
    }

    /// The children in order.
    pub fn as_slice(&self) -> &[Value] {
        &self.values
    }

    /// Consumes the holder.
    pub fn into_vec(self) -> Vec<Value> {
        self.values
    }

    /// The number of children.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether there are no children.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

impl OpenUiPropType for OpenUiChildren {
    fn openui_schema() -> OrderedJson {
        let mut object = OrderedObject::new();
        object.insert("type", OrderedJson::String("array".to_owned()));
        object.insert("items", OrderedJson::Object(OrderedObject::new()));
        OrderedJson::Object(object)
    }

    fn openui_signature() -> String {
        "any[]".to_owned()
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        value
            .as_array()
            .map(|items| Self::new(items.to_vec()))
            .ok_or_else(|| DecodeError::expected("array", value.type_name()))
    }
}

/// Any dynamic data value (`any`), carried as a core [`Value`].
#[derive(Clone, Debug, PartialEq)]
pub struct OpenUiValue(pub Value);

impl OpenUiValue {
    /// The inner value.
    pub fn as_value(&self) -> &Value {
        &self.0
    }

    /// Consumes the wrapper.
    pub fn into_value(self) -> Value {
        self.0
    }
}

impl From<Value> for OpenUiValue {
    fn from(value: Value) -> Self {
        Self(value)
    }
}

impl OpenUiPropType for OpenUiValue {
    fn openui_schema() -> OrderedJson {
        OrderedJson::Object(OrderedObject::new())
    }

    fn openui_signature() -> String {
        "any".to_owned()
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        Ok(Self(value.clone()))
    }
}

/// A two-way binding to a `$state` variable, plus an optional literal value.
///
/// The schema keeps only the value type; the `$binding<T>` marker lives in the
/// parent signature.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenUiBinding<T> {
    /// The state target including `$`, or empty for a literal initial value.
    pub target: String,
    /// The literal initial value, when the model wrote one.
    pub value: Option<T>,
}

impl<T> OpenUiBinding<T> {
    /// A binding to `target` (`$name`).
    pub fn new(target: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            value: None,
        }
    }

    /// A literal initial value, not bound to a variable.
    pub fn literal(value: T) -> Self {
        Self {
            target: String::new(),
            value: Some(value),
        }
    }

    /// Whether the prop arrived as a `$variable` binding.
    pub fn is_bound(&self) -> bool {
        !self.target.is_empty()
    }
}

impl<T: OpenUiPropType> OpenUiPropType for OpenUiBinding<T> {
    fn openui_schema() -> OrderedJson {
        T::openui_schema()
    }

    fn openui_inline_schema() -> OrderedJson {
        T::openui_inline_schema()
    }

    fn openui_signature() -> String {
        T::openui_signature()
    }

    fn openui_inline_signature() -> String {
        T::openui_inline_signature()
    }

    fn openui_is_union() -> bool {
        T::openui_is_union()
    }

    fn openui_bindable() -> bool {
        true
    }

    fn openui_defs(defs: &mut Defs) {
        T::openui_defs(defs);
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        if let Value::Binding(binding) = value {
            return Ok(Self {
                target: binding.target.to_string(),
                value: None,
            });
        }
        Ok(Self {
            target: String::new(),
            value: Some(T::openui_decode(value)?),
        })
    }
}

/// An action plan prop (`ActionExpression` by default).
#[derive(Clone, Debug, PartialEq)]
pub struct OpenUiActionPlan {
    /// The evaluated plan.
    pub plan: Arc<ActionPlan>,
}

impl OpenUiActionPlan {
    /// The plan's steps in execution order.
    pub fn steps(&self) -> &[openui_gpui_core::types::ActionStep] {
        &self.plan.steps
    }
}

impl OpenUiPropType for OpenUiActionPlan {
    fn openui_schema() -> OrderedJson {
        ref_schema("ActionExpression")
    }

    fn openui_signature() -> String {
        "ActionExpression".to_owned()
    }

    fn openui_defs(defs: &mut Defs) {
        defs.define_builtin("ActionExpression", action_expression_schema());
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        match value {
            Value::Plan(plan) => Ok(Self {
                plan: Arc::clone(plan),
            }),
            other => Err(DecodeError::expected("action plan", other.type_name())),
        }
    }
}

/// Form validation rules (`OpenUIRules`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenUiRules {
    /// The field is required.
    pub required: Option<bool>,
    /// The value must be an email address.
    pub email: Option<bool>,
    /// The value must be a URL.
    pub url: Option<bool>,
    /// The value must be numeric.
    pub numeric: Option<bool>,
    /// The minimum numeric value.
    pub min: Option<f64>,
    /// The maximum numeric value.
    pub max: Option<f64>,
    /// The minimum string length.
    pub min_length: Option<f64>,
    /// The maximum string length.
    pub max_length: Option<f64>,
    /// A regular expression source the value must match.
    pub pattern: Option<String>,
}

impl OpenUiRules {
    fn rule_props() -> Vec<TypedProp> {
        let mut props = Vec::with_capacity(9);
        for (name, ty) in [
            ("required", "boolean"),
            ("email", "boolean"),
            ("url", "boolean"),
            ("numeric", "boolean"),
            ("min", "number"),
            ("max", "number"),
            ("minLength", "number"),
            ("maxLength", "number"),
            ("pattern", "string"),
        ] {
            let mut prop = TypedProp::new(name, typed_schema(ty), ty);
            prop.required = false;
            props.push(prop);
        }
        props
    }
}

impl OpenUiPropType for OpenUiRules {
    fn openui_schema() -> OrderedJson {
        object_schema(&Self::rule_props(), true, true)
    }

    fn openui_signature() -> String {
        object_signature(&Self::rule_props())
    }

    fn openui_decode(value: &Value) -> Result<Self, DecodeError> {
        let Some(object) = value.as_object() else {
            return Err(DecodeError::expected("object", value.type_name()));
        };
        fn boolean(
            object: &IndexMap<String, Value>,
            key: &str,
        ) -> Result<Option<bool>, DecodeError> {
            match object.get(key) {
                None | Some(Value::Null) | Some(Value::Undefined) => Ok(None),
                Some(value) => value
                    .as_bool()
                    .map(Some)
                    .ok_or_else(|| DecodeError::expected("boolean", value.type_name()).at(key)),
            }
        }
        fn number(object: &IndexMap<String, Value>, key: &str) -> Result<Option<f64>, DecodeError> {
            match object.get(key) {
                None | Some(Value::Null) | Some(Value::Undefined) => Ok(None),
                Some(value) => decode_number(value).map(Some).map_err(|e| e.at(key)),
            }
        }
        fn text(
            object: &IndexMap<String, Value>,
            key: &str,
        ) -> Result<Option<String>, DecodeError> {
            match object.get(key) {
                None | Some(Value::Null) | Some(Value::Undefined) => Ok(None),
                Some(value) => value
                    .as_str()
                    .map(|text| Some(text.to_owned()))
                    .ok_or_else(|| DecodeError::expected("string", value.type_name()).at(key)),
            }
        }
        Ok(Self {
            required: boolean(object, "required")?,
            email: boolean(object, "email")?,
            url: boolean(object, "url")?,
            numeric: boolean(object, "numeric")?,
            min: number(object, "min")?,
            max: number(object, "max")?,
            min_length: number(object, "minLength")?,
            max_length: number(object, "maxLength")?,
            pattern: text(object, "pattern")?,
        })
    }
}

// ---------------------------------------------------------------------------
// Default constants
// ---------------------------------------------------------------------------

impl OpenUiDefault for OrderedJson {
    fn openui_default(self) -> OrderedJson {
        self
    }
}

impl OpenUiDefault for bool {
    fn openui_default(self) -> OrderedJson {
        OrderedJson::Bool(self)
    }
}

impl OpenUiDefault for String {
    fn openui_default(self) -> OrderedJson {
        OrderedJson::String(self)
    }
}

impl OpenUiDefault for &str {
    fn openui_default(self) -> OrderedJson {
        OrderedJson::String(self.to_owned())
    }
}

macro_rules! number_default {
    ($($type:ty),*) => {$(
        impl OpenUiDefault for $type {
            fn openui_default(self) -> OrderedJson {
                OrderedJson::Number(self as f64)
            }
        }
    )*};
}

number_default!(f32, f64, i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

impl<T: OpenUiDefault> OpenUiDefault for Option<T> {
    fn openui_default(self) -> OrderedJson {
        self.map_or(OrderedJson::Null, OpenUiDefault::openui_default)
    }
}

impl<T: OpenUiDefault> OpenUiDefault for Vec<T> {
    fn openui_default(self) -> OrderedJson {
        OrderedJson::Array(
            self.into_iter()
                .map(OpenUiDefault::openui_default)
                .collect(),
        )
    }
}

impl<T: OpenUiDefault> OpenUiDefault for HashMap<String, T> {
    fn openui_default(self) -> OrderedJson {
        map_default(self.into_iter().collect())
    }
}

impl<T: OpenUiDefault> OpenUiDefault for IndexMap<String, T> {
    fn openui_default(self) -> OrderedJson {
        map_default(self)
    }
}

fn map_default<T: OpenUiDefault>(entries: IndexMap<String, T>) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(entries.len());
    for (key, value) in entries {
        object.insert(key, value.openui_default());
    }
    OrderedJson::Object(object)
}

// ---------------------------------------------------------------------------
// Schema helpers
// ---------------------------------------------------------------------------

/// A `{ "type": name }` schema fragment.
pub fn typed_schema(type_name: &str) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(1);
    object.insert("type", OrderedJson::String(type_name.to_owned()));
    OrderedJson::Object(object)
}

/// A `{ "type": "string", "const": value }` fragment.
pub fn const_string_schema(value: &str) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(2);
    object.insert("type", OrderedJson::String("string".to_owned()));
    object.insert("const", OrderedJson::String(value.to_owned()));
    OrderedJson::Object(object)
}

/// A `{ "$ref": "#/$defs/Name" }` fragment.
pub fn ref_schema(name: &str) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(1);
    object.insert("$ref", OrderedJson::String(format!("#/$defs/{name}")));
    OrderedJson::Object(object)
}

/// An `anyOf` union; one option stays itself, an empty union is `{}`.
pub fn any_of(options: Vec<OrderedJson>) -> OrderedJson {
    match options.as_slice() {
        [] => OrderedJson::Object(OrderedObject::new()),
        [only] => only.clone(),
        _ => {
            let mut object = OrderedObject::with_capacity(1);
            object.insert("anyOf", OrderedJson::Array(options));
            OrderedJson::Object(object)
        }
    }
}

/// Wraps a schema as nullable: `{"anyOf":[schema,{"type":"null"}]}`.
///
/// Function/action returns use this for `Option<T>` values; the prompt
/// signature still prints the inner type (`→ number`).
pub fn nullable_schema(schema: OrderedJson) -> OrderedJson {
    any_of(vec![schema, typed_schema("null")])
}

/// A restricted action slot schema (`anyOf` of action `$ref`s).
pub fn action_union_schema(options: &[OrderedJson]) -> OrderedJson {
    any_of(options.to_vec())
}

/// The built-in `ActionExpression` `$defs` entry.
pub fn action_expression_schema() -> OrderedJson {
    fn object_entry(properties: Vec<(&str, OrderedJson)>, required: &[&str]) -> OrderedJson {
        let mut property_object = OrderedObject::with_capacity(properties.len());
        for (name, schema) in properties {
            property_object.insert(name, schema);
        }
        let mut object = OrderedObject::with_capacity(4);
        object.insert("type", OrderedJson::String("object".to_owned()));
        object.insert("properties", OrderedJson::Object(property_object));
        object.insert(
            "required",
            OrderedJson::Array(
                required
                    .iter()
                    .map(|name| OrderedJson::String((*name).to_owned()))
                    .collect(),
            ),
        );
        object.insert("additionalProperties", OrderedJson::Bool(false));
        OrderedJson::Object(object)
    }
    fn const_string(value: &str) -> OrderedJson {
        let mut object = OrderedObject::with_capacity(2);
        object.insert("type", OrderedJson::String("string".to_owned()));
        object.insert("const", OrderedJson::String(value.to_owned()));
        OrderedJson::Object(object)
    }
    let open_url = object_entry(
        vec![
            ("type", const_string("open_url")),
            ("url", typed_schema("string")),
        ],
        &["type", "url"],
    );
    let continue_conversation = object_entry(
        vec![
            ("type", const_string("continue_conversation")),
            ("context", typed_schema("string")),
        ],
        &["type"],
    );
    let custom = {
        let mut params = OrderedObject::with_capacity(2);
        params.insert("type", OrderedJson::String("object".to_owned()));
        params.insert("propertyNames", typed_schema("string"));
        params.insert(
            "additionalProperties",
            OrderedJson::Object(OrderedObject::new()),
        );
        object_entry(
            vec![
                ("type", typed_schema("string")),
                ("params", OrderedJson::Object(params)),
            ],
            &["type"],
        )
    };
    let mut object = OrderedObject::with_capacity(2);
    object.insert(
        "anyOf",
        OrderedJson::Array(vec![open_url, continue_conversation, custom]),
    );
    object.insert("id", OrderedJson::String("ActionExpression".to_owned()));
    OrderedJson::Object(object)
}

fn array_signature(item: String, is_union: bool) -> String {
    if is_union {
        format!("({item})[]")
    } else {
        format!("{item}[]")
    }
}

fn signature_parameters(props: &[TypedProp]) -> String {
    props
        .iter()
        .map(TypedProp::signature_text)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The inline object signature `{a: T, b?: U}` from props.
pub fn object_signature(props: &[TypedProp]) -> String {
    format!("{{{}}}", signature_parameters(props))
}

/// A component signature `Name(a: T, b?: U)`.
pub fn component_signature(name: &str, props: &[TypedProp]) -> String {
    format!("{name}({})", signature_parameters(props))
}

fn object_schema_object(
    props: &[TypedProp],
    additional_properties: bool,
    defaults_are_required: bool,
) -> OrderedObject {
    let mut properties = OrderedObject::with_capacity(props.len());
    for prop in props {
        properties.insert(prop.name.clone(), prop.fragment());
    }
    let mut object = OrderedObject::with_capacity(5);
    object.insert("type", OrderedJson::String("object".to_owned()));
    object.insert("properties", OrderedJson::Object(properties));
    let required: Vec<OrderedJson> = props
        .iter()
        .filter(|prop| {
            if defaults_are_required {
                prop.required || prop.default.is_some()
            } else {
                prop.required && prop.default.is_none()
            }
        })
        .map(|prop| OrderedJson::String(prop.name.clone()))
        .collect();
    if !required.is_empty() {
        object.insert("required", OrderedJson::Array(required));
    }
    if additional_properties {
        object.insert("additionalProperties", OrderedJson::Bool(false));
    }
    object
}

/// A full object schema (`additionalProperties: false`) from props.
pub fn object_schema(
    props: &[TypedProp],
    additional_properties: bool,
    defaults_are_required: bool,
) -> OrderedJson {
    OrderedJson::Object(object_schema_object(
        props,
        additional_properties,
        defaults_are_required,
    ))
}

/// A full object schema with `id` and optional `description`, in the order the
/// reference LibrarySpec writes them.
pub fn named_object_schema(
    props: &[TypedProp],
    name: &str,
    description: Option<&str>,
) -> OrderedJson {
    let mut object = object_schema_object(props, true, true);
    object.insert("id", OrderedJson::String(name.to_owned()));
    if let Some(description) = description {
        object.insert("description", OrderedJson::String(description.to_owned()));
    }
    OrderedJson::Object(object)
}

/// A `{"type":"string","enum":[…]}` or `{"type":"number","enum":[…]}` schema.
pub fn choice_schema(values: &[OrderedJson], integer: bool) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(2);
    object.insert(
        "type",
        OrderedJson::String(if integer { "number" } else { "string" }.to_owned()),
    );
    object.insert("enum", OrderedJson::Array(values.to_vec()));
    OrderedJson::Object(object)
}

/// A choice signature such as `"open" | "closed"` or `1 | 2`.
pub fn choice_signature(values: &[OrderedJson]) -> String {
    values
        .iter()
        .map(OrderedJson::to_json_string)
        .collect::<Vec<_>>()
        .join(" | ")
}

/// A tool input schema: no `additionalProperties`, and a defaulted field is
/// optional, as MCP tool schemas are written.
pub fn tool_object_schema(props: &[TypedProp]) -> OrderedJson {
    object_schema(props, false, false)
}

/// Whether `name` is a language identifier.
pub fn is_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Names a library may not use for a component, function, or action.
pub const RESERVED_NAMES: &[&str] = &[
    "true",
    "false",
    "null",
    "Query",
    "Mutation",
    "Action",
    "Count",
    "First",
    "Last",
    "Sum",
    "Avg",
    "Min",
    "Max",
    "Sort",
    "Filter",
    "Round",
    "Abs",
    "Floor",
    "Ceil",
    "Each",
    "Run",
    "ToAssistant",
    "OpenUrl",
    "Set",
    "Reset",
    "ActionExpression",
];

/// Whether a component, function, or action name is reserved.
pub fn is_reserved_name(name: &str) -> bool {
    RESERVED_NAMES.contains(&name)
}

/// A `$defs` builder in first-reference order.
#[derive(Clone, Debug, Default)]
pub struct Defs {
    entries: OrderedObject,
}

impl Defs {
    /// An empty definition set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Claims `name` for a recursive definition walk.
    ///
    /// Returns `false` when the name was already claimed or defined, which
    /// stops self-referential models from recursing forever.
    pub fn enter(&mut self, name: &str) -> bool {
        if self.entries.contains_key(name) {
            return false;
        }
        self.entries.insert(name, OrderedJson::Null);
        true
    }

    /// Writes a named definition at its claimed position.
    pub fn define(&mut self, name: impl Into<String>, schema: OrderedJson) {
        self.entries.insert(name.into(), schema);
    }

    /// Writes a definition only when the name is absent or still a claim.
    pub fn define_builtin(&mut self, name: &str, schema: OrderedJson) {
        if self
            .entries
            .get(name)
            .is_none_or(|existing| existing.is_null())
        {
            self.entries.insert(name, schema);
        }
    }

    /// Looks up a definition.
    pub fn get(&self, name: &str) -> Option<&OrderedJson> {
        self.entries.get(name)
    }

    /// Whether a definition exists.
    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// The definition names in first-reference order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys()
    }

    /// The number of definitions.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are no definitions.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Consumes the builder into an ordered JSON object.
    pub fn into_object(self) -> OrderedObject {
        self.entries
    }

    /// Borrows the definitions as an ordered JSON object.
    pub fn as_object(&self) -> &OrderedObject {
        &self.entries
    }
}

// ---------------------------------------------------------------------------
// Typed library assembly
// ---------------------------------------------------------------------------

enum LibraryEntry {
    Component(ComponentSpec),
    Model(ModelSpec),
}

impl LibraryEntry {
    fn name(&self) -> &str {
        match self {
            Self::Component(component) => &component.name,
            Self::Model(model) => &model.name,
        }
    }

    fn description(&self) -> Option<&str> {
        match self {
            Self::Component(component) => component.description.as_deref(),
            Self::Model(model) => model.description.as_deref(),
        }
    }

    fn signature(&self) -> &str {
        match self {
            Self::Component(component) => &component.signature,
            Self::Model(model) => &model.signature,
        }
    }

    fn schema(&self) -> OrderedJson {
        match self {
            Self::Component(component) => component.schema(),
            Self::Model(model) => model.schema.clone(),
        }
    }
}

/// A typed library builder that emits a LibrarySpec JSON and validates it
/// through core's [`Library`].
///
/// ```
/// use openui_gpui::{OpenUIComponent, OpenUIChoice};
/// use openui_gpui::typed::TypedLibrary;
///
/// #[derive(OpenUIComponent)]
/// struct Badge {
///     label: String,
/// }
///
/// let library = TypedLibrary::new()
///     .id("demo")
///     .root::<Badge>()
///     .build()
///     .expect("valid library");
/// assert!(library.component("Badge").is_some());
/// ```
#[derive(Default)]
pub struct TypedLibrary {
    id: Option<String>,
    version: Option<String>,
    root: Option<String>,
    entries: Vec<LibraryEntry>,
    functions: Vec<FunctionSpec>,
    actions: Vec<ActionSpec>,
    tools: Vec<ToolSpec>,
    groups: Vec<(String, Vec<String>, Option<Vec<String>>)>,
    defs: Defs,
    /// The first component registered twice, reported by [`TypedLibrary::build`].
    duplicate_component: Option<String>,
}

impl TypedLibrary {
    /// An empty library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the library id.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets the library version (host metadata; not emitted by `toSpec`).
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    /// Registers the root component.
    pub fn root<T: OpenUiComponentSchema>(mut self) -> Self {
        self.root = Some(T::openui_name().to_owned());
        self.register_component::<T>();
        self
    }

    /// Sets the root component by name (for schema-only components).
    pub fn root_name(mut self, name: impl Into<String>) -> Self {
        self.root = Some(name.into());
        self
    }

    /// Registers a component.
    pub fn component<T: OpenUiComponentSchema>(mut self) -> Self {
        self.register_component::<T>();
        self
    }

    /// Registers a named model (listed like a component).
    pub fn model<T: OpenUiModelSchema>(mut self) -> Self {
        T::openui_model_defs(&mut self.defs);
        let spec = T::model_spec();
        if !spec.inline {
            self.entries.push(LibraryEntry::Model(spec));
        }
        self
    }

    /// Registers a pure library function.
    pub fn function<T: OpenUiFunctionSchema>(mut self) -> Self {
        T::openui_function_defs(&mut self.defs);
        self.functions.push(T::function_spec());
        self
    }

    /// Registers a custom action.
    pub fn action<T: OpenUiActionSchema>(mut self) -> Self {
        T::openui_action_defs(&mut self.defs);
        self.actions.push(T::action_spec());
        self
    }

    /// Registers a typed tool.
    pub fn tool<T: OpenUiToolSchema>(mut self) -> Self {
        T::openui_tool_defs(&mut self.defs);
        self.tools.push(T::tool_spec());
        self
    }

    /// Adds a component group; names and notes are validated by core.
    pub fn group(
        mut self,
        name: impl Into<String>,
        components: impl IntoIterator<Item = impl Into<String>>,
        notes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let notes: Vec<String> = notes.into_iter().map(Into::into).collect();
        self.groups.push((
            name.into(),
            components.into_iter().map(Into::into).collect(),
            if notes.is_empty() { None } else { Some(notes) },
        ));
        self
    }

    fn register_component<T: OpenUiComponentSchema>(&mut self) {
        let spec = T::component_spec();
        if self.duplicate_component.is_none() {
            let name = spec.name.clone();
            if self.entries.iter().any(|entry| entry.name() == name) {
                self.duplicate_component = Some(name);
            }
        }
        T::openui_component_defs(&mut self.defs);
        self.entries.push(LibraryEntry::Component(spec));
    }

    /// The definitions referenced so far.
    pub fn defs(&self) -> &Defs {
        &self.defs
    }

    /// Builds the LibrarySpec JSON.
    pub fn to_ordered_json(&self) -> OrderedJson {
        let mut defs = self.defs.clone();
        for entry in &self.entries {
            let name = entry.name();
            if !defs.contains(name) {
                defs.define(name, entry.schema());
            }
        }

        let mut components = OrderedObject::with_capacity(self.entries.len());
        let mut properties = OrderedObject::with_capacity(self.entries.len());
        let mut required = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let mut entry_object = OrderedObject::with_capacity(2);
            entry_object.insert(
                "signature",
                OrderedJson::String(entry.signature().to_owned()),
            );
            if let Some(description) = entry.description() {
                entry_object.insert("description", OrderedJson::String(description.to_owned()));
            }
            components.insert(entry.name(), OrderedJson::Object(entry_object));
            properties.insert(entry.name(), ref_schema(entry.name()));
            required.push(OrderedJson::String(entry.name().to_owned()));
        }

        let mut schema = OrderedObject::with_capacity(8);
        schema.insert("$schema", OrderedJson::String(SCHEMA_URI.to_owned()));
        schema.insert("type", OrderedJson::String("object".to_owned()));
        schema.insert("properties", OrderedJson::Object(properties));
        if !required.is_empty() {
            schema.insert("required", OrderedJson::Array(required));
        }
        schema.insert("additionalProperties", OrderedJson::Bool(false));
        schema.insert("$defs", OrderedJson::Object(defs.into_object()));
        if !self.functions.is_empty() {
            let mut functions = OrderedObject::with_capacity(self.functions.len());
            for function in &self.functions {
                functions.insert(function.name.clone(), function.schema());
            }
            schema.insert("functions", OrderedJson::Object(functions));
        }
        if !self.actions.is_empty() {
            let mut actions = OrderedObject::with_capacity(self.actions.len());
            for action in &self.actions {
                actions.insert(action.name.clone(), action.schema());
            }
            schema.insert("actions", OrderedJson::Object(actions));
        }

        let mut top = OrderedObject::new();
        if let Some(root) = &self.root {
            top.insert("root", OrderedJson::String(root.clone()));
        }
        top.insert("components", OrderedJson::Object(components));
        if !self.groups.is_empty() {
            let groups = self
                .groups
                .iter()
                .map(|(name, components, notes)| {
                    let mut group = OrderedObject::with_capacity(3);
                    group.insert("name", OrderedJson::String(name.clone()));
                    group.insert(
                        "components",
                        OrderedJson::Array(
                            components
                                .iter()
                                .map(|component| OrderedJson::String(component.clone()))
                                .collect(),
                        ),
                    );
                    if let Some(notes) = notes {
                        group.insert(
                            "notes",
                            OrderedJson::Array(
                                notes
                                    .iter()
                                    .map(|note| OrderedJson::String(note.clone()))
                                    .collect(),
                            ),
                        );
                    }
                    OrderedJson::Object(group)
                })
                .collect();
            top.insert("componentGroups", OrderedJson::Array(groups));
        }
        if !self.functions.is_empty() {
            top.insert(
                "functions",
                OrderedJson::Object(call_entries(self.functions.iter().map(|function| {
                    (&function.name, &function.signature, &function.description)
                }))),
            );
        }
        if !self.actions.is_empty() {
            top.insert(
                "actions",
                OrderedJson::Object(call_entries(
                    self.actions
                        .iter()
                        .map(|action| (&action.name, &action.signature, &action.description)),
                )),
            );
        }
        if !self.tools.is_empty() {
            let tools = self
                .tools
                .iter()
                .map(|tool| {
                    let mut object = OrderedObject::with_capacity(4);
                    object.insert("name", OrderedJson::String(tool.name.clone()));
                    if let Some(description) = &tool.description {
                        object.insert("description", OrderedJson::String(description.clone()));
                    }
                    object.insert("inputSchema", tool.input_schema.clone());
                    object.insert("outputSchema", tool.output_schema.clone());
                    OrderedJson::Object(object)
                })
                .collect();
            top.insert("tools", OrderedJson::Array(tools));
        }
        top.insert("schema", OrderedJson::Object(schema));
        if let Some(id) = &self.id {
            top.insert("id", OrderedJson::String(id.clone()));
        }
        OrderedJson::Object(top)
    }

    /// Builds and validates the library with core's [`Library`].
    pub fn build(self) -> Result<Library, OpenUiLibraryError> {
        if let Some(name) = &self.duplicate_component {
            return Err(OpenUiLibraryError::DuplicateComponent { name: name.clone() });
        }
        Library::from_ordered_json(&self.to_ordered_json())
    }

    /// Builds the validated spec directly.
    pub fn build_spec(self) -> Result<LibrarySpec, OpenUiLibraryError> {
        Ok(self.build()?.to_spec())
    }

    /// Serializes the library JSON.
    pub fn to_json(&self) -> String {
        self.to_ordered_json().to_json_string()
    }
}

fn call_entries<'a>(
    calls: impl Iterator<Item = (&'a String, &'a String, &'a Option<String>)>,
) -> OrderedObject {
    let mut entries = OrderedObject::new();
    for (name, signature, description) in calls {
        let mut entry = OrderedObject::with_capacity(2);
        entry.insert("signature", OrderedJson::String(signature.clone()));
        if let Some(description) = description {
            entry.insert("description", OrderedJson::String(description.clone()));
        }
        entries.insert(name.clone(), OrderedJson::Object(entry));
    }
    entries
}
