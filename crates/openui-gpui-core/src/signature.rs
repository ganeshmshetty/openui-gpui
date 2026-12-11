//! Signature derivation for components, functions, and actions.
//!
//! The system prompt prints the `signature` stored in a LibrarySpec verbatim;
//! a host that builds a library derives it from the JSON Schema. The one thing
//! the schema cannot express is `$binding<T>`, which lives only in the stored
//! signature, so callers pass the bindable prop names in.
//!
//! Format follows `prompt.md` §5.1:
//!
//! - primitives `string`, `number`, `boolean`, `any`, `null`;
//! - enums JSON-quoted and joined with ` | `;
//! - arrays `T[]`, with a union item parenthesized `(A | B)[]`;
//! - inline objects `{field: type, optional?: U}`;
//! - `$ref` names, with action refs prefixed `@` (`ActionExpression` excepted);
//! - optional props `name?:`, and a required prop with a `default` is optional;
//! - functions append ` → Return`; actions never do.

use crate::ordered::{OrderedJson, OrderedObject};
use crate::schema::required_names;

/// Names needed to render a signature: components, custom actions, and the
/// schema `$defs` used to recognize named unions.
#[derive(Clone, Copy, Debug, Default)]
pub struct SignatureContext<'a> {
    /// Registered component names.
    pub components: &'a [String],
    /// Registered custom action names (`OpenUrl` and `ToAssistant` are implied).
    pub actions: &'a [String],
    /// The library schema's `$defs`, when available.
    pub defs: Option<&'a OrderedObject>,
}

impl<'a> SignatureContext<'a> {
    /// Creates a context from the three name sources.
    pub fn new(
        components: &'a [String],
        actions: &'a [String],
        defs: Option<&'a OrderedObject>,
    ) -> Self {
        Self {
            components,
            actions,
            defs,
        }
    }

    fn is_component(&self, name: &str) -> bool {
        self.components.iter().any(|component| component == name)
    }

    fn is_action(&self, name: &str) -> bool {
        !self.is_component(name)
            && (matches!(name, "OpenUrl" | "ToAssistant")
                || self.actions.iter().any(|action| action == name))
    }

    fn def(&self, name: &str) -> Option<&'a OrderedJson> {
        self.defs.and_then(|defs| defs.get(name))
    }

    fn is_named_union(&self, name: &str) -> bool {
        self.def(name).is_some_and(|definition| {
            definition
                .as_object()
                .and_then(|object| {
                    object
                        .get("anyOf")
                        .or_else(|| object.get("oneOf"))
                        .and_then(OrderedJson::as_array)
                })
                .is_some()
        })
    }
}

/// Extracts the prop names marked `$binding<…>` from a stored signature.
pub fn bindable_props(signature: &str) -> Vec<String> {
    const MARKER: &[u8] = b": $binding<";
    let bytes = signature.as_bytes();
    let mut names = Vec::new();
    let mut index = 0;
    while index + MARKER.len() <= bytes.len() {
        if &bytes[index..index + MARKER.len()] != MARKER {
            index += 1;
            continue;
        }
        let mut end = index;
        if end > 0 && bytes[end - 1] == b'?' {
            end -= 1;
        }
        let mut start = end;
        while start > 0 && is_name_byte(bytes[start - 1]) {
            start -= 1;
        }
        if start < end {
            let name = String::from_utf8_lossy(&bytes[start..end]).into_owned();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        index += MARKER.len();
    }
    names
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether a stored signature has a restricted action slot
/// (`/[:|] @[A-Z]/`).
pub fn has_restricted_action_slot(signature: &str) -> bool {
    let bytes = signature.as_bytes();
    bytes.windows(4).any(|window| {
        (window[0] == b':' || window[0] == b'|')
            && window[1] == b' '
            && window[2] == b'@'
            && window[3].is_ascii_uppercase()
    })
}

/// Derives the type string for one schema fragment.
pub fn derive_type(fragment: &OrderedJson, context: SignatureContext<'_>) -> String {
    derive_type_inner(fragment, context, false, 0)
}

fn derive_type_non_null(fragment: &OrderedJson, context: SignatureContext<'_>) -> String {
    derive_type_inner(fragment, context, true, 0)
}

fn derive_type_inner(
    fragment: &OrderedJson,
    context: SignatureContext<'_>,
    drop_null: bool,
    depth: usize,
) -> String {
    if depth > 32 {
        return "any".to_owned();
    }
    let Some(object) = fragment.as_object() else {
        return "any".to_owned();
    };
    if let Some(reference) = object.get("$ref").and_then(OrderedJson::as_str) {
        let name = crate::schema::ref_name(reference);
        if context.is_action(name) {
            return format!("@{name}");
        }
        return name.to_owned();
    }
    if let Some(options) = union_options(object) {
        let rendered: Vec<String> = options
            .iter()
            .filter(|option| !(drop_null && is_null_schema(option)))
            .map(|option| derive_type_inner(option, context, false, depth + 1))
            .collect();
        if rendered.is_empty() {
            return "any".to_owned();
        }
        return rendered.join(" | ");
    }
    if let Some(values) = object.get("enum").and_then(OrderedJson::as_array) {
        return values
            .iter()
            .map(render_literal)
            .collect::<Vec<_>>()
            .join(" | ");
    }
    if let Some(value) = object.get("const") {
        return render_literal(value);
    }
    match object.get("type") {
        Some(OrderedJson::String(name)) => match name.as_str() {
            "array" => {
                let items = object.get("items");
                let Some(items) = items else {
                    return "any[]".to_owned();
                };
                let item = derive_type_inner(items, context, true, depth + 1);
                if is_union_schema(items, context, depth + 1) {
                    format!("({item})[]")
                } else {
                    format!("{item}[]")
                }
            }
            "object" => derive_object_type(object, context, depth + 1),
            "number" | "integer" => "number".to_owned(),
            "boolean" => "boolean".to_owned(),
            "string" => "string".to_owned(),
            "null" => "null".to_owned(),
            _ => "any".to_owned(),
        },
        Some(OrderedJson::Array(types)) => {
            let mut rendered = Vec::new();
            for name in types {
                let Some(name) = name.as_str() else {
                    continue;
                };
                if drop_null && name == "null" {
                    continue;
                }
                let scalar = match name {
                    "string" => "string",
                    "number" | "integer" => "number",
                    "boolean" => "boolean",
                    "null" => "null",
                    _ => continue,
                };
                rendered.push(scalar.to_owned());
            }
            if rendered.is_empty() {
                "any".to_owned()
            } else {
                rendered.join(" | ")
            }
        }
        _ => {
            if let Some(value) = object.get("additionalProperties") {
                if value.as_object().is_some() || value.as_bool() == Some(true) {
                    return derive_record(object, context, depth + 1);
                }
            }
            "any".to_owned()
        }
    }
}

fn derive_record(object: &OrderedObject, context: SignatureContext<'_>, depth: usize) -> String {
    let key = object
        .get("propertyNames")
        .map(|names| {
            names
                .get("type")
                .and_then(OrderedJson::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| "string".to_owned())
        })
        .unwrap_or_else(|| "string".to_owned());
    let value = object
        .get("additionalProperties")
        .filter(|value| value.as_object().is_some())
        .map(|value| derive_type_inner(value, context, false, depth))
        .unwrap_or_else(|| "any".to_owned());
    format!("Record<{key}, {value}>")
}

fn derive_object_type(
    object: &OrderedObject,
    context: SignatureContext<'_>,
    depth: usize,
) -> String {
    let properties = object
        .get("properties")
        .and_then(OrderedJson::as_object)
        .cloned()
        .unwrap_or_default();
    if properties.is_empty() {
        if let Some(value) = object.get("additionalProperties") {
            if value.as_object().is_some() || value.as_bool() == Some(true) {
                return derive_record(object, context, depth);
            }
        }
        return "{}".to_owned();
    }
    let required = required_names(object);
    let fields: Vec<String> = properties
        .iter()
        .map(|(name, field)| {
            let optional = is_optional_field(field, required.iter().any(|entry| entry == name));
            let field_type = derive_type_non_null(field, context);
            if optional {
                format!("{name}?: {field_type}")
            } else {
                format!("{name}: {field_type}")
            }
        })
        .collect();
    format!("{{{}}}", fields.join(", "))
}

fn is_union_schema(fragment: &OrderedJson, context: SignatureContext<'_>, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    let Some(object) = fragment.as_object() else {
        return false;
    };
    if union_options(object).is_some() {
        return true;
    }
    object
        .get("$ref")
        .and_then(OrderedJson::as_str)
        .is_some_and(|reference| context.is_named_union(crate::schema::ref_name(reference)))
}

fn union_options(object: &OrderedObject) -> Option<&[OrderedJson]> {
    object
        .get("anyOf")
        .and_then(OrderedJson::as_array)
        .or_else(|| object.get("oneOf").and_then(OrderedJson::as_array))
}

fn is_null_schema(fragment: &OrderedJson) -> bool {
    let Some(object) = fragment.as_object() else {
        return false;
    };
    match object.get("type") {
        Some(OrderedJson::String(name)) => name == "null",
        Some(OrderedJson::Array(names)) => {
            !names.is_empty() && names.iter().all(|name| name.as_str() == Some("null"))
        }
        _ => object.get("const").is_some_and(OrderedJson::is_null),
    }
}

fn is_nullable(fragment: &OrderedJson) -> bool {
    let Some(object) = fragment.as_object() else {
        return false;
    };
    if let Some(options) = union_options(object) {
        return options.iter().any(is_null_schema);
    }
    match object.get("type") {
        Some(OrderedJson::Array(types)) => types.iter().any(|name| name.as_str() == Some("null")),
        _ => false,
    }
}

fn is_optional_field(fragment: &OrderedJson, required: bool) -> bool {
    if !required {
        return true;
    }
    let Some(object) = fragment.as_object() else {
        return false;
    };
    object.contains_key("default") || is_nullable(fragment)
}

fn render_literal(value: &OrderedJson) -> String {
    match value {
        OrderedJson::Null => "null".to_owned(),
        OrderedJson::String(_) => value.to_json_string(),
        OrderedJson::Bool(_) | OrderedJson::Number(_) => value.to_json_string(),
        OrderedJson::Array(_) | OrderedJson::Object(_) => value.to_json_string(),
    }
}

/// Derives a component signature from its object schema.
///
/// `bindable` lists props whose stored signature marks them `$binding<…>`;
/// their value type still comes from the schema.
pub fn derive_component_signature(
    name: &str,
    schema: &OrderedJson,
    bindable: &[String],
    context: SignatureContext<'_>,
) -> String {
    let parameters = derive_parameters(schema, Some(bindable), context);
    format!("{name}({parameters})")
}

/// Derives a function or action signature.
///
/// Functions pass their `returns` schema and get ` → Type`; actions pass
/// `None` and never get an arrow.
pub fn derive_call_signature(
    name: &str,
    params: &OrderedJson,
    returns: Option<&OrderedJson>,
    context: SignatureContext<'_>,
) -> String {
    let parameters = derive_parameters(params, None, context);
    let signature = format!("{name}({parameters})");
    match returns {
        Some(returns) if !returns.is_null() => {
            format!("{signature} → {}", derive_type_non_null(returns, context))
        }
        _ => signature,
    }
}

fn derive_parameters(
    schema: &OrderedJson,
    bindable: Option<&[String]>,
    context: SignatureContext<'_>,
) -> String {
    let Some(object) = schema.as_object() else {
        return String::new();
    };
    let properties = object
        .get("properties")
        .and_then(OrderedJson::as_object)
        .cloned()
        .unwrap_or_default();
    let required = required_names(object);
    let parameters: Vec<String> = properties
        .iter()
        .map(|(name, field)| {
            let optional = is_optional_field(field, required.iter().any(|entry| entry == name));
            let mut field_type = derive_type_non_null(field, context);
            if bindable.is_some_and(|names| names.iter().any(|entry| entry == name)) {
                field_type = format!("$binding<{field_type}>");
            }
            if optional {
                format!("{name}?: {field_type}")
            } else {
                format!("{name}: {field_type}")
            }
        })
        .collect();
    parameters.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> OrderedJson {
        OrderedJson::parse(text).expect("valid JSON")
    }

    fn context<'a>(components: &'a [String], actions: &'a [String]) -> SignatureContext<'a> {
        SignatureContext::new(components, actions, None)
    }

    #[test]
    fn extracts_bindable_props_from_signatures() {
        assert_eq!(
            bindable_props("Input(name: string, value?: $binding<string>)"),
            ["value"]
        );
        assert_eq!(
            bindable_props("Pair(a: $binding<string | number>, b: number)"),
            ["a"]
        );
        assert!(bindable_props("Text(text: string)").is_empty());
    }

    #[test]
    fn detects_restricted_slots() {
        assert!(has_restricted_action_slot(
            "Button(share?: @CopyToClipboard | @OpenUrl)"
        ));
        assert!(!has_restricted_action_slot(
            "Button(action?: ActionExpression)"
        ));
        assert!(!has_restricted_action_slot("Button(@A @B)"));
    }

    #[test]
    fn derives_scalars_arrays_objects_and_unions() {
        let components = Vec::new();
        let actions = Vec::new();
        let context = context(&components, &actions);
        assert_eq!(
            derive_type(
                &json(r#"{"type":"array","items":{"type":"string"}}"#),
                context
            ),
            "string[]"
        );
        assert_eq!(
            derive_type(
                &json(
                    r##"{"type":"array","items":{"anyOf":[{"$ref":"#/$defs/Text"},{"$ref":"#/$defs/Image"}]}}"##
                ),
                context
            ),
            "(Text | Image)[]"
        );
        assert_eq!(
            derive_type(
                &json(
                    r#"{"type":"object","properties":{"src":{"type":"string"},"alt":{"type":"string"}},"required":["src"]}"#
                ),
                context
            ),
            "{src: string, alt?: string}"
        );
        assert_eq!(
            derive_type(&json(r#"{"type":["number","string"]}"#), context),
            "number | string"
        );
    }

    #[test]
    fn action_refs_get_a_prefix_and_defaults_make_props_optional() {
        let components = vec!["Button".to_owned()];
        let actions = vec!["CopyToClipboard".to_owned()];
        let context = context(&components, &actions);
        assert_eq!(
            derive_type(&json(r##"{"$ref":"#/$defs/CopyToClipboard"}"##), context),
            "@CopyToClipboard"
        );
        assert_eq!(
            derive_type(&json(r##"{"$ref":"#/$defs/ActionExpression"}"##), context),
            "ActionExpression"
        );
        let schema = json(
            r#"{"type":"object","properties":{"cabin":{"type":"string","default":"economy"}},"required":["cabin"]}"#,
        );
        assert_eq!(
            derive_component_signature("FlightCard", &schema, &[], context),
            "FlightCard(cabin?: string)"
        );
    }

    #[test]
    fn enums_and_bindings_render_in_derived_signatures() {
        let components = Vec::new();
        let actions = Vec::new();
        let context = context(&components, &actions);
        let schema = json(
            r#"{"type":"object","properties":{"tone":{"type":"string","enum":["muted","normal"]},"value":{"type":"string"}},"required":["tone"]}"#,
        );
        assert_eq!(
            derive_component_signature("TextLike", &schema, &["value".to_owned()], context),
            "TextLike(tone: \"muted\" | \"normal\", value?: $binding<string>)"
        );
    }

    #[test]
    fn function_signatures_append_the_return_arrow() {
        let components = Vec::new();
        let actions = Vec::new();
        let context = context(&components, &actions);
        let params = json(
            r#"{"type":"object","properties":{"part":{"type":"number"},"total":{"type":"number"}},"required":["part","total"]}"#,
        );
        assert_eq!(
            derive_call_signature(
                "Percent",
                &params,
                Some(&json(r#"{"type":"string"}"#)),
                context
            ),
            "Percent(part: number, total: number) → string"
        );
    }
}
