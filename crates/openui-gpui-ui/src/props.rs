//! Small helpers for reading evaluated props in renderers.

use std::sync::Arc;

use openui_gpui::core::types::{ActionPlan, ElementNode, PropMap, Value};

/// Returns a prop value.
pub fn value<'a>(props: &'a PropMap, key: &str) -> Option<&'a Value> {
    props.get(key)
}

/// Returns a string prop.
pub fn text(props: &PropMap, key: &str) -> Option<String> {
    props.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Returns a string prop or an empty string.
pub fn text_or_empty(props: &PropMap, key: &str) -> String {
    text(props, key).unwrap_or_default()
}

/// Returns a numeric prop.
pub fn number(props: &PropMap, key: &str) -> Option<f64> {
    props.get(key).and_then(Value::as_number)
}

/// Returns a boolean prop.
pub fn boolean(props: &PropMap, key: &str) -> Option<bool> {
    props.get(key).and_then(Value::as_bool)
}

/// Returns an array prop.
pub fn array<'a>(props: &'a PropMap, key: &str) -> Option<&'a [Value]> {
    props.get(key).and_then(Value::as_array)
}

/// Returns an object prop.
pub fn object<'a>(props: &'a PropMap, key: &str) -> Option<&'a indexmap::IndexMap<String, Value>> {
    props.get(key).and_then(Value::as_object)
}

/// Returns a component element prop.
pub fn element<'a>(props: &'a PropMap, key: &str) -> Option<&'a Arc<ElementNode>> {
    props.get(key).and_then(Value::as_element)
}

/// Returns an action plan prop.
pub fn plan<'a>(props: &'a PropMap, key: &str) -> Option<&'a Arc<ActionPlan>> {
    props.get(key).and_then(Value::as_plan)
}

/// Returns the children array of an element, when present.
pub fn children(element: &ElementNode) -> &[Value] {
    element
        .props
        .get("children")
        .and_then(Value::as_array)
        .unwrap_or(&[])
}

/// Returns a component prop as a number with a fallback.
pub fn number_or(props: &PropMap, key: &str, fallback: f64) -> f64 {
    number(props, key).unwrap_or(fallback)
}

/// Returns a string prop from a set of allowed values with a fallback.
pub fn enum_or(props: &PropMap, key: &str, allowed: &[&str], fallback: &str) -> String {
    text(props, key)
        .filter(|value| allowed.contains(&value.as_str()))
        .unwrap_or_else(|| fallback.to_owned())
}
