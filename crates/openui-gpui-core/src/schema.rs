//! JSON Schema subset used by OpenUI libraries.
//!
//! OpenUI reads component and function arguments from a JSON Schema document.
//! The key order of a `properties` object is the positional argument order, so
//! this module works on [`OrderedJson`] and never sorts properties.
//!
//! The evaluator uses the library-aware [`PropKind`] classification and the
//! value checks here; the signature builder in [`crate::signature`] uses the
//! raw [`SchemaKind`] classification:
//!
//! - a slot whose options are all component refs accepts any registered
//!   component, and data there is a type mismatch;
//! - an array needs a list value, and each item is checked against `items`;
//! - nullish values pass here; required/default recovery is the caller's job.

use indexmap::IndexMap;

use crate::js;
use crate::library::Library;
use crate::ordered::{OrderedJson, OrderedObject};
use crate::types::Value;

/// A scalar JSON Schema type a literal can be checked against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScalarType {
    /// `string`
    String,
    /// `number` or `integer`
    Number,
    /// `boolean`
    Boolean,
    /// `null`
    Null,
}

/// Which JSON Schema keyword introduced a union.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnionKind {
    /// `anyOf`
    AnyOf,
    /// `oneOf`
    OneOf,
}

/// A raw classification of one JSON Schema fragment.
///
/// This view does not know the library, so `$ref` stays a reference. Use
/// [`Library::prop_kind`] when component and action names should be resolved.
#[derive(Clone, Debug, PartialEq)]
pub enum SchemaKind {
    /// A `$ref` such as `#/$defs/Card`; the payload is the definition name.
    Ref(String),
    /// An `enum` list, in declaration order.
    Enum(Vec<OrderedJson>),
    /// A `const` value.
    Const(OrderedJson),
    /// One or more primitive types.
    Scalar(Vec<ScalarType>),
    /// An array; the payload is the raw `items` fragment, if any.
    Array(Option<OrderedJson>),
    /// An object with ordered properties and a required-name list.
    Object {
        /// Properties in positional order.
        properties: OrderedObject,
        /// Names listed in `required`.
        required: Vec<String>,
    },
    /// An `anyOf` or `oneOf` union, with raw options in order.
    Union {
        /// The union keyword.
        kind: UnionKind,
        /// Raw option fragments.
        options: Vec<OrderedJson>,
    },
    /// Anything else, including a missing `type`.
    Any,
}

/// A library-aware classification of one prop schema.
#[derive(Clone, Debug, PartialEq)]
pub enum PropKind {
    /// One or more primitive types.
    Scalar(Vec<ScalarType>),
    /// An `enum` list.
    Enum(Vec<OrderedJson>),
    /// A `const` value.
    Const(OrderedJson),
    /// An array with an optional item classification.
    Array(Option<Box<PropKind>>),
    /// An object with classified properties.
    Object {
        /// Properties in positional order, each classified.
        properties: Vec<(String, PropKind)>,
        /// Names listed in `required`.
        required: Vec<String>,
    },
    /// A slot whose options are all component refs.
    ComponentSlot(Vec<String>),
    /// An action slot such as `ActionExpression` or a restricted union.
    ActionSlot(ActionSlot),
    /// A mixed union, in schema order.
    Union(Vec<PropKind>),
    /// A named schema that is neither a component nor an action.
    Ref(String),
    /// Anything unrecognised.
    Any,
}

/// The actions a slot accepts.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ActionSlot {
    /// Concrete action names the slot lists, in schema order.
    pub names: Vec<String>,
    /// `true` for `ActionExpression`, which accepts any action.
    pub any: bool,
}

/// The definition name of a `$ref` (`#/$defs/Card` → `Card`).
pub fn ref_name(reference: &str) -> &str {
    reference.rsplit('/').next().unwrap_or(reference)
}

/// Reads the first `anyOf`/`oneOf` options array, if present.
fn union_options(fragment: &OrderedObject) -> Option<(UnionKind, &[OrderedJson])> {
    if let Some(options) = fragment.get("anyOf").and_then(OrderedJson::as_array) {
        return Some((UnionKind::AnyOf, options));
    }
    if let Some(options) = fragment.get("oneOf").and_then(OrderedJson::as_array) {
        return Some((UnionKind::OneOf, options));
    }
    None
}

/// Reads a `required` array of strings, ignoring other values.
pub fn required_names(object: &OrderedObject) -> Vec<String> {
    object
        .get("required")
        .and_then(OrderedJson::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(|value| value.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Maps one JSON Schema `type` name to a scalar type.
fn scalar_type(name: &str) -> Option<ScalarType> {
    match name {
        "string" => Some(ScalarType::String),
        "number" | "integer" => Some(ScalarType::Number),
        "boolean" => Some(ScalarType::Boolean),
        "null" => Some(ScalarType::Null),
        _ => None,
    }
}

/// Classifies a raw JSON Schema fragment.
pub fn classify_schema(fragment: &OrderedJson) -> SchemaKind {
    let Some(object) = fragment.as_object() else {
        return SchemaKind::Any;
    };
    if let Some(reference) = object.get("$ref").and_then(OrderedJson::as_str) {
        return SchemaKind::Ref(ref_name(reference).to_owned());
    }
    if let Some((kind, options)) = union_options(object) {
        return SchemaKind::Union {
            kind,
            options: options.to_vec(),
        };
    }
    if let Some(values) = object.get("enum").and_then(OrderedJson::as_array) {
        return SchemaKind::Enum(values.to_vec());
    }
    if let Some(value) = object.get("const") {
        return SchemaKind::Const(value.clone());
    }

    match object.get("type") {
        Some(OrderedJson::String(name)) => match name.as_str() {
            "array" => SchemaKind::Array(
                object
                    .get("items")
                    .filter(|items| items.as_object().is_some())
                    .cloned(),
            ),
            "object" => SchemaKind::Object {
                properties: object
                    .get("properties")
                    .and_then(OrderedJson::as_object)
                    .cloned()
                    .unwrap_or_default(),
                required: required_names(object),
            },
            other => match scalar_type(other) {
                Some(scalar) => SchemaKind::Scalar(vec![scalar]),
                None => SchemaKind::Any,
            },
        },
        Some(OrderedJson::Array(names)) => {
            let mut types = Vec::new();
            for name in names {
                if let Some(name) = name.as_str() {
                    if let Some(scalar) = scalar_type(name) {
                        types.push(scalar);
                    }
                }
            }
            if types.is_empty() {
                SchemaKind::Any
            } else {
                SchemaKind::Scalar(types)
            }
        }
        _ => SchemaKind::Any,
    }
}

/// Builds a parameter definition from one property fragment.
///
/// `index` is the positional index (the key order of `properties`).
pub fn param_from_fragment(
    name: &str,
    fragment: &OrderedJson,
    required: bool,
    bindable: bool,
    index: usize,
) -> ParamDef {
    ParamDef {
        name: name.to_owned(),
        required,
        default: fragment.get("default").cloned(),
        schema: fragment.clone(),
        bindable,
        index,
    }
}

/// One positional component prop, function param, or action param.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamDef {
    /// The property name.
    pub name: String,
    /// Whether the schema's `required` list names it.
    pub required: bool,
    /// The prop's `default`, when the schema carries one.
    pub default: Option<OrderedJson>,
    /// The raw JSON Schema fragment.
    pub schema: OrderedJson,
    /// Whether the signature marks the prop `$binding<…>`.
    pub bindable: bool,
    /// The positional index, from the key order of `properties`.
    pub index: usize,
}

impl ParamDef {
    /// Whether the argument may be omitted at the end of a positional call.
    ///
    /// A required prop with a `default` counts as optional (`prompt.md` §3.1).
    pub fn is_optional(&self) -> bool {
        !self.required || self.default.is_some()
    }

    /// The JSON Schema fragment for this prop.
    pub fn schema(&self) -> &OrderedJson {
        &self.schema
    }
}

/// Builds the ordered parameters of an object schema fragment.
///
/// `bindable` names the props whose stored signature carries `$binding`.
pub fn params_from_schema(fragment: &OrderedJson, bindable: &[String]) -> Vec<ParamDef> {
    let Some(object) = fragment.as_object() else {
        return Vec::new();
    };
    let properties = object
        .get("properties")
        .and_then(OrderedJson::as_object)
        .cloned()
        .unwrap_or_default();
    let required = required_names(object);
    properties
        .iter()
        .enumerate()
        .map(|(index, (name, value))| {
            param_from_fragment(
                name,
                value,
                required.iter().any(|entry| entry == name),
                bindable.iter().any(|entry| entry == name),
                index,
            )
        })
        .collect()
}

/// Builds a name-to-index map for a parameter list.
pub fn param_index(params: &[ParamDef]) -> IndexMap<String, usize> {
    params
        .iter()
        .map(|param| (param.name.clone(), param.index))
        .collect()
}

/// Returns the first value `true` in an ordered JSON value, matching
/// JavaScript truthiness for schema fragments.
pub fn json_truthy(value: &OrderedJson) -> bool {
    match value {
        OrderedJson::Null => false,
        OrderedJson::Bool(value) => *value,
        OrderedJson::Number(value) => *value != 0.0 && !value.is_nan(),
        OrderedJson::String(value) => !value.is_empty(),
        OrderedJson::Array(_) | OrderedJson::Object(_) => true,
    }
}

impl Library {
    /// Resolves a named definition from the library schema's `$defs`.
    pub fn def(&self, name: &str) -> Option<&OrderedJson> {
        self.schema()
            .get("$defs")
            .and_then(OrderedJson::as_object)
            .and_then(|defs| defs.get(name))
    }

    /// Returns `true` when `name` is a component.
    pub fn is_component(&self, name: &str) -> bool {
        self.component(name).is_some()
    }

    /// Returns `true` when `name` is `ActionExpression`, `OpenUrl`,
    /// `ToAssistant`, or a custom action. A component of the same name wins.
    pub fn is_action(&self, name: &str) -> bool {
        if self.is_component(name) {
            return false;
        }
        matches!(name, "ActionExpression" | "OpenUrl" | "ToAssistant")
            || self.action(name).is_some()
    }

    /// Classifies a prop schema with component and action names resolved.
    pub fn prop_kind(&self, fragment: &OrderedJson) -> PropKind {
        self.prop_kind_at(fragment, 0)
    }

    fn prop_kind_at(&self, fragment: &OrderedJson, depth: usize) -> PropKind {
        if depth > 32 {
            return PropKind::Any;
        }
        match classify_schema(fragment) {
            SchemaKind::Ref(name) => {
                if self.is_component(&name) {
                    return PropKind::ComponentSlot(vec![name]);
                }
                if self.is_action(&name) {
                    return PropKind::ActionSlot(ActionSlot {
                        any: name == "ActionExpression",
                        names: if name == "ActionExpression" {
                            Vec::new()
                        } else {
                            vec![name]
                        },
                    });
                }
                match self.def(&name) {
                    Some(definition) if !definition.is_null() => {
                        self.prop_kind_at(definition, depth + 1)
                    }
                    _ => PropKind::Ref(name),
                }
            }
            SchemaKind::Enum(values) => PropKind::Enum(values),
            SchemaKind::Const(value) => PropKind::Const(value),
            SchemaKind::Scalar(types) => PropKind::Scalar(types),
            SchemaKind::Array(items) => {
                PropKind::Array(items.map(|items| Box::new(self.prop_kind_at(&items, depth + 1))))
            }
            SchemaKind::Object {
                properties,
                required,
            } => PropKind::Object {
                properties: properties
                    .iter()
                    .map(|(name, value)| (name.to_owned(), self.prop_kind_at(value, depth + 1)))
                    .collect(),
                required,
            },
            SchemaKind::Union { options, .. } => {
                let kinds: Vec<PropKind> = options
                    .iter()
                    .map(|option| self.prop_kind_at(option, depth + 1))
                    .collect();
                if !kinds.is_empty() && kinds.iter().all(PropKind::is_component_slot) {
                    let mut names = Vec::new();
                    for kind in &kinds {
                        if let PropKind::ComponentSlot(options) = kind {
                            for name in options {
                                if !names.contains(name) {
                                    names.push(name.clone());
                                }
                            }
                        }
                    }
                    return PropKind::ComponentSlot(names);
                }
                if !kinds.is_empty() && kinds.iter().all(PropKind::is_action_slot) {
                    let mut slot = ActionSlot::default();
                    for kind in &kinds {
                        if let PropKind::ActionSlot(action) = kind {
                            slot.any |= action.any;
                            for name in &action.names {
                                if !slot.names.contains(name) {
                                    slot.names.push(name.clone());
                                }
                            }
                        }
                    }
                    return PropKind::ActionSlot(slot);
                }
                PropKind::Union(kinds)
            }
            SchemaKind::Any => PropKind::Any,
        }
    }

    /// Returns the component names a slot accepts when every option is a
    /// component ref.
    pub fn component_slot_names(&self, fragment: &OrderedJson) -> Option<Vec<String>> {
        match self.prop_kind(fragment) {
            PropKind::ComponentSlot(names) => Some(names),
            _ => None,
        }
    }

    /// Returns the action names a slot accepts, or `ActionExpression`'s
    /// any-action slot.
    pub fn action_slot(&self, fragment: &OrderedJson) -> Option<ActionSlot> {
        match self.prop_kind(fragment) {
            PropKind::ActionSlot(slot) => Some(slot),
            _ => None,
        }
    }

    /// Returns `true` when the value matches the fragment for the scalar,
    /// array, object, union, component-slot, and action-slot cases.
    ///
    /// Nullish values pass; required/default recovery happens in the caller.
    /// A component-only slot accepts any registered component and rejects data.
    pub fn accepts_value(&self, fragment: &OrderedJson, value: &Value) -> bool {
        self.accepts_kind(&self.prop_kind(fragment), value, 0)
    }

    /// Checks a value against an already classified prop.
    pub fn accepts_kind(&self, kind: &PropKind, value: &Value, depth: usize) -> bool {
        if depth > 64 || value.is_nullish() {
            return true;
        }
        match kind {
            PropKind::Any | PropKind::Ref(_) => true,
            PropKind::Scalar(types) => types.iter().any(|scalar| match scalar {
                ScalarType::String => matches!(value, Value::String(_)),
                ScalarType::Number => matches!(value, Value::Number(_)),
                ScalarType::Boolean => matches!(value, Value::Bool(_)),
                ScalarType::Null => matches!(value, Value::Null),
            }),
            PropKind::Enum(values) => {
                let actual = value.to_json();
                values.iter().any(|expected| expected == &actual)
            }
            PropKind::Const(expected) => expected == &value.to_json(),
            PropKind::Array(items) => {
                let Some(values) = value.as_array() else {
                    return false;
                };
                match items {
                    Some(items) => values
                        .iter()
                        .all(|item| self.accepts_kind(items, item, depth + 1)),
                    None => true,
                }
            }
            PropKind::Object {
                properties,
                required,
            } => {
                let Value::Object(object) = value else {
                    return false;
                };
                for key in required {
                    match object.get(key) {
                        Some(value) if !value.is_nullish() => {}
                        _ => return false,
                    }
                }
                for (name, prop) in properties {
                    if let Some(value) = object.get(name) {
                        if !self.accepts_kind(prop, value, depth + 1) {
                            return false;
                        }
                    }
                }
                true
            }
            // `language.md` §8.4: a slot that takes only components accepts any
            // registered component. Restricted unions shape the prompt/schema
            // only; they do not reject another registered component here.
            PropKind::ComponentSlot(_) => match value {
                Value::Element(element) => self.component(&element.type_name).is_some(),
                _ => false,
            },
            // One action evaluates to a plan; several written as a plain list
            // stay data and are not an error (`language.md` §6.3).
            PropKind::ActionSlot(_) => match value {
                Value::Plan(_) => true,
                Value::Array(items) => items.iter().all(|item| matches!(item, Value::Plan(_))),
                _ => false,
            },
            PropKind::Union(options) => options
                .iter()
                .any(|option| self.accepts_kind(option, value, depth + 1)),
        }
    }

    /// Converts a number or boolean to its JavaScript text when a union has a
    /// plain `string` case but the value fits no option as written.
    ///
    /// This mirrors the Swift validator's prop coercion; callers use it only
    /// while validating component props, not literal function arguments.
    pub fn coerce_scalar_text(&self, fragment: &OrderedJson, value: &Value) -> Option<Value> {
        if !matches!(value, Value::Number(_) | Value::Bool(_)) {
            return None;
        }
        let kind = self.prop_kind(fragment);
        if self.accepts_kind(&kind, value, 0) || !kind_has_plain_string(&kind, self, 0) {
            return None;
        }
        Some(Value::string(js::to_js_string(value)))
    }

    /// Returns the prop metadata for `component`, if registered.
    pub fn prop(&self, component: &str, prop: &str) -> Option<&ParamDef> {
        self.component(component)
            .and_then(|component| component.params.get(*component.param_index.get(prop)?))
    }

    /// The ordered props of a component.
    pub fn props(&self, component: &str) -> Option<&[ParamDef]> {
        self.component(component)
            .map(|component| component.params.as_slice())
    }

    /// The positional index of a component prop.
    pub fn prop_index(&self, component: &str, prop: &str) -> Option<usize> {
        self.component(component)
            .and_then(|component| component.param_index.get(prop).copied())
    }

    /// Whether a prop is marked `$binding<…>` in the stored signature.
    pub fn is_bindable(&self, component: &str, prop: &str) -> bool {
        self.prop(component, prop)
            .is_some_and(|param| param.bindable)
    }

    /// The schema default of a component prop.
    pub fn default_value(&self, component: &str, prop: &str) -> Option<&OrderedJson> {
        self.prop(component, prop)
            .and_then(|param| param.default.as_ref())
    }

    /// Whether a prop is listed in the component schema's `required`.
    pub fn is_required(&self, component: &str, prop: &str) -> bool {
        self.prop(component, prop)
            .is_some_and(|param| param.required)
    }

    /// Whether a prop may be omitted at the end of a positional call.
    ///
    /// A required prop with a `default` counts as optional.
    pub fn is_optional(&self, component: &str, prop: &str) -> bool {
        self.prop(component, prop)
            .is_some_and(ParamDef::is_optional)
    }
}

/// Whether a classified prop has a plain `string` option.
fn kind_has_plain_string(kind: &PropKind, library: &Library, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    match kind {
        PropKind::Scalar(types) => types.contains(&ScalarType::String),
        PropKind::Union(options) => options
            .iter()
            .any(|option| kind_has_plain_string(option, library, depth + 1)),
        PropKind::Ref(name) => library.def(name).is_some_and(|definition| {
            kind_has_plain_string(&library.prop_kind(definition), library, depth + 1)
        }),
        _ => false,
    }
}

impl PropKind {
    fn is_component_slot(&self) -> bool {
        matches!(self, Self::ComponentSlot(_))
    }

    fn is_action_slot(&self) -> bool {
        matches!(self, Self::ActionSlot(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> OrderedJson {
        OrderedJson::parse(text).expect("valid JSON")
    }

    #[test]
    fn classifies_scalars_enums_unions_and_arrays() {
        assert_eq!(
            classify_schema(&parse(r#"{"type":"string"}"#)),
            SchemaKind::Scalar(vec![ScalarType::String])
        );
        assert_eq!(
            classify_schema(&parse(r#"{"type":"integer"}"#)),
            SchemaKind::Scalar(vec![ScalarType::Number])
        );
        assert_eq!(
            classify_schema(&parse(r#"{"type":["number","string"]}"#)),
            SchemaKind::Scalar(vec![ScalarType::Number, ScalarType::String])
        );
        assert_eq!(
            classify_schema(&parse(r#"{"enum":["a","b"]}"#)),
            SchemaKind::Enum(vec![parse(r#""a""#), parse(r#""b""#)])
        );
        assert!(matches!(
            classify_schema(&parse(r#"{"type":"array","items":{"type":"string"}}"#)),
            SchemaKind::Array(Some(_))
        ));
        assert!(matches!(
            classify_schema(&parse(r#"{"anyOf":[{"type":"string"},{"type":"number"}]}"#)),
            SchemaKind::Union {
                kind: UnionKind::AnyOf,
                ..
            }
        ));
        assert_eq!(
            classify_schema(&parse(r##"{"$ref":"#/$defs/Card"}"##)),
            SchemaKind::Ref("Card".to_owned())
        );
    }

    #[test]
    fn classifies_objects_with_positional_properties() {
        let schema = parse(
            r#"{"type":"object","properties":{"b":{"type":"string"},"a":{"type":"number"}},"required":["a"]}"#,
        );
        let SchemaKind::Object {
            properties,
            required,
        } = classify_schema(&schema)
        else {
            panic!("object");
        };
        assert_eq!(properties.keys().collect::<Vec<_>>(), ["b", "a"]);
        assert_eq!(required, ["a"]);
    }
}
