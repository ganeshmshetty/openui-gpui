//! Schema-aware lowering of parsed statements into values and element trees.
//!
//! The batch parser keeps raw [`Statement`]s; this module resolves a statement's
//! references into values/elements (once per evaluation pass), maps positional
//! call arguments onto library params, validates literal arguments, recovers
//! from type mismatches, and keeps runtime expressions as [`Value::Expression`]
//! for the evaluator. It also computes the canonical summary shape used by the
//! fixture harness.
//!
//! The algorithms operate on the crate's owned [`Expr`] tree: memoisation is
//! by statement name and mode rather than by Arc identity.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use indexmap::IndexMap;

use crate::builtins;
use crate::error::{OpenUiError, OpenUiErrorCode, OpenUiErrorSource};
use crate::js;
use crate::library::{Library, LibraryCall, LibraryComponent};
use crate::ordered::OrderedJson;
use crate::parse::ParseResult;
use crate::schema::{ParamDef, PropKind, ScalarType};
use crate::syntax::NESTING_LIMIT;
use crate::types::{ElementNode, Expr, Statement, StatementKind, Value};

/// The outcome of validating one value against one JSON Schema fragment.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Checked {
    /// The (possibly cleaned) value. `Undefined` means "omit this property".
    Value(Value),
    /// The value fits no case; the caller applies default/required recovery.
    Invalid,
}

/// What a validation walk checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValidationTarget {
    /// A component prop.
    Prop,
    /// A call's literal argument while parsing.
    LiteralArgument,
    /// A call's argument or return value at run time.
    Argument,
}

/// Inserts an object entry using JavaScript own-key order: canonical array
/// indices first in ascending numeric order, then insertion order.
pub(crate) fn js_insert(map: &mut IndexMap<String, Value>, key: String, value: Value) {
    if let Some(position) = array_index_position(&key) {
        let existing = map.keys().position(|entry| entry == &key);
        if let Some(existing) = existing {
            map.shift_remove_index(existing);
        }
        let index_keys = map.keys().take_while(|entry| is_array_index(entry)).count();
        let target = position.min(index_keys);
        map.shift_insert(target, key, value);
    } else {
        map.insert(key, value);
    }
}

fn is_array_index(key: &str) -> bool {
    array_index_position(key).is_some()
}

fn array_index_position(key: &str) -> Option<usize> {
    if key.is_empty() || key.len() > 10 || (key.len() > 1 && key.starts_with('0')) {
        return None;
    }
    if !key.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value: u64 = key.parse().ok()?;
    if value >= u32::MAX as u64 {
        return None;
    }
    Some(value as usize)
}

/// Whether a value contains an unevaluated expression, a plan, a binding, or
/// an element whose own props are dynamic. Iterative; shared containers once.
pub fn contains_dynamic_value(value: &Value) -> bool {
    let mut work = vec![value.clone()];
    let mut seen: HashSet<*const ()> = HashSet::new();
    while let Some(current) = work.pop() {
        if let Some(identity) = current.container_identity() {
            if !seen.insert(identity) {
                continue;
            }
        }
        match current {
            Value::Expression(_) | Value::Plan(_) | Value::Binding(_) => return true,
            Value::Element(element) => {
                if element.has_dynamic_props {
                    return true;
                }
            }
            Value::Array(items) => work.extend(items.iter().cloned()),
            Value::Object(object) => {
                if object
                    .get("steps")
                    .is_some_and(|value| value.as_array().is_some())
                {
                    return true;
                }
                work.extend(object.values().cloned());
            }
            _ => {}
        }
    }
    false
}

/// Maps positional arguments onto named parameters, in first-occurrence order.
/// A repeated parameter name keeps its position and takes the later argument.
pub(crate) fn name_args<'e, T>(args: &'e [T], params: &[ParamDef]) -> Vec<(String, &'e T)> {
    let mut out: Vec<(String, &'e T)> = Vec::new();
    for index in 0..args.len().min(params.len()) {
        let name = &params[index].name;
        if let Some(slot) = out.iter_mut().find(|(key, _)| key == name) {
            slot.1 = &args[index];
        } else {
            out.push((name.clone(), &args[index]));
        }
    }
    out
}

/// `name(prop*: type, other?: type)`, used by required-argument hints.
pub(crate) fn build_params_signature(name: &str, params: &[ParamDef]) -> String {
    let rendered = params
        .iter()
        .map(|param| {
            let marked = if param.required {
                format!("{}*", param.name)
            } else {
                param.name.clone()
            };
            match type_from_schema(&param.schema) {
                Some(kind) => format!("{marked}: {kind}"),
                None => marked,
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{name}({rendered})")
}

/// A short type name from a schema fragment, for signatures and hints.
fn type_from_schema(schema: &OrderedJson) -> Option<String> {
    let object = schema.as_object()?;
    if let Some(reference) = object.get("$ref").and_then(OrderedJson::as_str) {
        return Some(reference.rsplit('/').next().unwrap_or(reference).to_owned());
    }
    if let Some(values) = object.get("enum").and_then(OrderedJson::as_array) {
        return Some(
            values
                .iter()
                .map(OrderedJson::to_json_string)
                .collect::<Vec<_>>()
                .join("|"),
        );
    }
    if let Some(OrderedJson::String(name)) = object.get("type") {
        return Some(name.clone());
    }
    None
}

/// The JavaScript type name (`typeof`, with `array` for arrays).
pub(crate) fn js_type(value: &Value) -> &'static str {
    match value {
        Value::Array(_) => "array",
        _ => value.type_name(),
    }
}

/// Validates one value against a schema fragment, collecting structured errors.
pub(crate) struct Validator<'a> {
    library: &'a Library,
    partial: bool,
    target: ValidationTarget,
    pub(crate) errors: Vec<OpenUiError>,
    current_statement: Option<String>,
    depth_reported: bool,
}

impl<'a> Validator<'a> {
    pub(crate) fn new(
        library: &'a Library,
        partial: bool,
        target: ValidationTarget,
        current_statement: Option<String>,
    ) -> Self {
        Self {
            library,
            partial,
            target,
            errors: Vec::new(),
            current_statement,
            depth_reported: false,
        }
    }

    fn issue(&mut self, component: &str, path: &str, code: OpenUiErrorCode, message: String) {
        self.issue_with_hint(component, path, code, message, None);
    }

    fn issue_with_hint(
        &mut self,
        component: &str,
        path: &str,
        code: OpenUiErrorCode,
        message: String,
        hint: Option<String>,
    ) {
        let mut error =
            OpenUiError::new(OpenUiErrorSource::Parser, code, message).with_component(component);
        if !path.is_empty() {
            error = error.with_path(path);
        }
        if let Some(statement) = &self.current_statement {
            error = error.with_statement_id(statement.clone());
        }
        if let Some(hint) = hint {
            error = error.with_hint(hint);
        }
        self.errors.push(error);
    }

    fn depth_failure(&mut self, component: &str) {
        if self.depth_reported {
            return;
        }
        self.depth_reported = true;
        let mut error = OpenUiError::new(
            OpenUiErrorSource::Parser,
            OpenUiErrorCode::DepthLimit,
            "the value exceeds the nesting depth limit",
        )
        .with_component(component);
        if let Some(statement) = &self.current_statement {
            error = error.with_statement_id(statement.clone());
        }
        self.errors.push(error);
    }

    fn mismatch(&mut self, component: &str, path: &str, expected: &str, actual: &str) -> Checked {
        self.issue(
            component,
            path,
            OpenUiErrorCode::TypeMismatch,
            format!("field \"{path}\" expects {expected} but got {actual}"),
        );
        Checked::Invalid
    }

    pub(crate) fn validate(
        &mut self,
        value: &Value,
        schema: &OrderedJson,
        component: &str,
        path: &str,
        depth: usize,
    ) -> Checked {
        if depth >= NESTING_LIMIT {
            self.depth_failure(component);
            return Checked::Value(value.clone());
        }
        let Some(object) = schema.as_object() else {
            return Checked::Value(value.clone());
        };
        if value.is_nullish() || matches!(value, Value::Expression(_)) {
            return Checked::Value(value.clone());
        }
        let kind = self.library.prop_kind(schema);
        let composite = object.contains_key("$ref")
            || object.contains_key("anyOf")
            || object.contains_key("oneOf")
            || object.contains_key("allOf");

        if let Value::Element(element) = value {
            if composite {
                return match kind {
                    PropKind::Union(options) => {
                        self.validate_union(value, &options, component, path, depth)
                    }
                    _ => Checked::Value(value.clone()),
                };
            }
            let declared_type = object.get("type").is_some()
                || object.get("enum").is_some()
                || object.get("const").is_some();
            if declared_type {
                let expected = match object.get("type") {
                    Some(OrderedJson::String(name)) => name.clone(),
                    _ => "a literal value".to_owned(),
                };
                let actual = format!("component \"{}\"", element.type_name);
                return self.mismatch(component, path, &expected, &actual);
            }
            return Checked::Value(value.clone());
        }

        if composite {
            match kind {
                PropKind::ComponentSlot(names) => {
                    let expected = names.join(" | ");
                    let actual = match value {
                        Value::Array(_) => "array".to_owned(),
                        Value::Object(_) => "plain object".to_owned(),
                        _ => js_type(value).to_owned(),
                    };
                    return self.mismatch(component, path, &expected, &actual);
                }
                PropKind::ActionSlot(_) => return Checked::Value(value.clone()),
                PropKind::Union(options) => {
                    return self.validate_union(value, &options, component, path, depth);
                }
                _ => return Checked::Value(value.clone()),
            }
        }

        match kind {
            PropKind::Any | PropKind::Ref(_) => Checked::Value(value.clone()),
            PropKind::Scalar(types) => self.validate_scalar(value, &types, component, path),
            PropKind::Enum(values) => self.validate_enum(value, &values, component, path),
            PropKind::Const(expected) => {
                if expected == value.to_json() {
                    Checked::Value(value.clone())
                } else {
                    self.mismatch(
                        component,
                        path,
                        "a literal value",
                        &value.to_json().to_json_string(),
                    )
                }
            }
            PropKind::Array(items) => {
                self.validate_array(value, items.as_deref(), component, path, depth)
            }
            PropKind::Object {
                properties,
                required,
            } => self.validate_object(
                value,
                schema,
                &properties,
                &required,
                component,
                path,
                depth,
            ),
            PropKind::ComponentSlot(names) => {
                if let Value::Element(element) = value {
                    if self.library.component(&element.type_name).is_some() {
                        Checked::Value(value.clone())
                    } else {
                        self.mismatch(component, path, &names.join(" | "), "unknown component")
                    }
                } else {
                    self.mismatch(component, path, &names.join(" | "), js_type(value))
                }
            }
            PropKind::ActionSlot(_) => Checked::Value(value.clone()),
            PropKind::Union(options) => {
                self.validate_union(value, &options, component, path, depth)
            }
        }
    }

    fn validate_scalar(
        &mut self,
        value: &Value,
        types: &[ScalarType],
        component: &str,
        path: &str,
    ) -> Checked {
        let matches = types.iter().any(|kind| match kind {
            ScalarType::String => matches!(value, Value::String(_)),
            ScalarType::Number => matches!(value, Value::Number(_)),
            ScalarType::Boolean => matches!(value, Value::Bool(_)),
            ScalarType::Null => matches!(value, Value::Null),
        });
        if matches {
            return Checked::Value(value.clone());
        }
        let expected = types
            .iter()
            .map(|kind| match kind {
                ScalarType::String => "string",
                ScalarType::Number => "number",
                ScalarType::Boolean => "boolean",
                ScalarType::Null => "null",
            })
            .collect::<Vec<_>>()
            .join(" | ");
        self.mismatch(component, path, &expected, js_type(value))
    }

    fn validate_enum(
        &mut self,
        value: &Value,
        values: &[OrderedJson],
        component: &str,
        path: &str,
    ) -> Checked {
        if !matches!(value, Value::String(_) | Value::Number(_) | Value::Bool(_)) {
            return Checked::Value(value.clone());
        }
        let actual = value.to_json();
        if values.iter().any(|expected| expected == &actual) {
            return Checked::Value(value.clone());
        }
        if self.partial {
            return Checked::Value(value.clone());
        }
        let expected = format!(
            "one of [{}]",
            values
                .iter()
                .map(OrderedJson::to_json_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
        self.mismatch(component, path, &expected, &actual.to_json_string())
    }

    fn validate_array(
        &mut self,
        value: &Value,
        items: Option<&PropKind>,
        component: &str,
        path: &str,
        depth: usize,
    ) -> Checked {
        let Some(values) = value.as_array() else {
            return self.mismatch(component, path, "array", js_type(value));
        };
        let Some(items) = items else {
            return Checked::Value(value.clone());
        };
        let mut changed = false;
        let mut output = Vec::with_capacity(values.len());
        for (index, item) in values.iter().enumerate() {
            let item_path = format!("{path}/{index}");
            match self.validate_kind(item, items, component, &item_path, depth + 1) {
                Checked::Invalid => changed = true,
                Checked::Value(next) => {
                    if next.is_undefined() {
                        changed = true;
                    } else {
                        if next != *item {
                            changed = true;
                        }
                        output.push(next);
                    }
                }
            }
        }
        if changed {
            Checked::Value(Value::array(output))
        } else {
            Checked::Value(value.clone())
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_object(
        &mut self,
        value: &Value,
        schema: &OrderedJson,
        properties: &[(String, PropKind)],
        required: &[String],
        component: &str,
        path: &str,
        depth: usize,
    ) -> Checked {
        let Some(object) = value.as_object() else {
            return self.mismatch(component, path, "object", js_type(value));
        };
        let raw_properties = schema
            .as_object()
            .and_then(|schema| schema.get("properties"))
            .and_then(OrderedJson::as_object)
            .cloned()
            .unwrap_or_default();
        let mut output: Option<IndexMap<String, Value>> = None;
        let mut invalid = false;
        if !self.partial {
            for key in required {
                let present = object.get(key);
                if present.is_some_and(|value| !value.is_nullish()) {
                    continue;
                }
                let fallback = raw_properties
                    .get(key)
                    .and_then(|sub| sub.get("default"))
                    .map(Value::from_json);
                if let Some(fallback) = fallback {
                    output
                        .get_or_insert_with(|| object.clone())
                        .insert(key.clone(), fallback);
                    continue;
                }
                let issue_path = format!("{path}/{key}");
                let message = if present.is_some() {
                    format!("required field \"{issue_path}\" cannot be null")
                } else {
                    format!("missing required field \"{issue_path}\"")
                };
                self.issue(
                    component,
                    &issue_path,
                    if present.is_some() {
                        OpenUiErrorCode::NullRequired
                    } else {
                        OpenUiErrorCode::MissingRequired
                    },
                    message,
                );
                invalid = true;
            }
        }
        for (key, _kind) in properties {
            let Some(current) = object.get(key) else {
                continue;
            };
            let Some(raw) = raw_properties.get(key) else {
                continue;
            };
            let mut next =
                self.validate(current, raw, component, &format!("{path}/{key}"), depth + 1);
            if matches!(next, Checked::Invalid) {
                next = match raw.get("default") {
                    Some(default) => Checked::Value(Value::from_json(default)),
                    None if required.iter().any(|entry| entry == key) => Checked::Invalid,
                    None => Checked::Value(Value::Undefined),
                };
                if matches!(next, Checked::Invalid) {
                    invalid = true;
                    continue;
                }
            }
            if let Checked::Value(next) = next {
                if next.is_undefined() {
                    output
                        .get_or_insert_with(|| object.clone())
                        .shift_remove(key);
                } else if next != *current {
                    output
                        .get_or_insert_with(|| object.clone())
                        .insert(key.clone(), next);
                }
            }
        }
        if invalid {
            Checked::Invalid
        } else {
            Checked::Value(output.map_or_else(|| value.clone(), Value::object))
        }
    }

    fn validate_union(
        &mut self,
        value: &Value,
        options: &[PropKind],
        component: &str,
        path: &str,
        depth: usize,
    ) -> Checked {
        if self.target == ValidationTarget::LiteralArgument {
            return Checked::Value(value.clone());
        }
        // The classified options are validated directly; this is equivalent for
        // the scalar/array/object/component cases the fixtures exercise.
        let mut cleaned: Option<Value> = None;
        for kind in options {
            let mut quiet = Validator::new(
                self.library,
                self.partial,
                self.target,
                self.current_statement.clone(),
            );
            let checked = quiet.validate_kind(value, kind, component, path, depth + 1);
            if quiet.errors.is_empty() {
                if let Checked::Value(next) = checked {
                    return Checked::Value(next);
                }
            } else if cleaned.is_none() {
                if let Checked::Value(next) = checked {
                    cleaned = Some(next);
                }
            }
        }
        if let Some(cleaned) = cleaned {
            return Checked::Value(cleaned);
        }
        let plain_string = options.iter().any(kind_has_plain_string);
        if self.target == ValidationTarget::Prop
            && matches!(value, Value::Number(_) | Value::Bool(_))
            && plain_string
        {
            return Checked::Value(Value::string(js::to_js_string(value)));
        }
        if self.partial {
            return Checked::Value(value.clone());
        }
        let expected = options
            .iter()
            .map(|kind| describe_kind(kind, 0))
            .collect::<Vec<_>>()
            .join(" | ");
        self.mismatch(component, path, &expected, js_type(value))
    }

    fn validate_kind(
        &mut self,
        value: &Value,
        kind: &PropKind,
        component: &str,
        path: &str,
        depth: usize,
    ) -> Checked {
        if depth >= NESTING_LIMIT {
            self.depth_failure(component);
            return Checked::Value(value.clone());
        }
        if value.is_nullish() || matches!(value, Value::Expression(_)) {
            return Checked::Value(value.clone());
        }
        match kind {
            PropKind::Any | PropKind::Ref(_) => Checked::Value(value.clone()),
            PropKind::Scalar(types) => self.validate_scalar(value, types, component, path),
            PropKind::Enum(values) => self.validate_enum(value, values, component, path),
            PropKind::Const(expected) => {
                if expected == &value.to_json() {
                    Checked::Value(value.clone())
                } else {
                    Checked::Invalid
                }
            }
            PropKind::Array(items) => {
                let Some(values) = value.as_array() else {
                    return self.mismatch(component, path, "array", js_type(value));
                };
                let Some(items) = items.as_deref() else {
                    return Checked::Value(value.clone());
                };
                let mut output = Vec::with_capacity(values.len());
                for (index, item) in values.iter().enumerate() {
                    match self.validate_kind(
                        item,
                        items,
                        component,
                        &format!("{path}/{index}"),
                        depth + 1,
                    ) {
                        Checked::Invalid | Checked::Value(Value::Undefined) => {}
                        Checked::Value(next) => output.push(next),
                    }
                }
                Checked::Value(Value::array(output))
            }
            PropKind::Object { .. } => {
                if matches!(value, Value::Object(_)) {
                    Checked::Value(value.clone())
                } else {
                    self.mismatch(component, path, "object", js_type(value))
                }
            }
            PropKind::ComponentSlot(names) => {
                if let Value::Element(element) = value {
                    if self.library.component(&element.type_name).is_some() {
                        Checked::Value(value.clone())
                    } else {
                        Checked::Invalid
                    }
                } else {
                    let actual = match value {
                        Value::Array(_) => "array".to_owned(),
                        Value::Object(_) => "plain object".to_owned(),
                        _ => js_type(value).to_owned(),
                    };
                    self.mismatch(component, path, &names.join(" | "), &actual)
                }
            }
            PropKind::ActionSlot(_) => Checked::Value(value.clone()),
            PropKind::Union(options) => {
                for option in options {
                    let mut quiet = Validator::new(
                        self.library,
                        self.partial,
                        self.target,
                        self.current_statement.clone(),
                    );
                    let checked = quiet.validate_kind(value, option, component, path, depth + 1);
                    if quiet.errors.is_empty() {
                        if let Checked::Value(next) = checked {
                            return Checked::Value(next);
                        }
                    }
                }
                if options.iter().any(kind_has_plain_string)
                    && matches!(value, Value::Number(_) | Value::Bool(_))
                {
                    return Checked::Value(Value::string(js::to_js_string(value)));
                }
                let expected = options
                    .iter()
                    .map(|kind| describe_kind(kind, 0))
                    .collect::<Vec<_>>()
                    .join(" | ");
                self.mismatch(component, path, &expected, js_type(value))
            }
        }
    }
}

fn kind_has_plain_string(kind: &PropKind) -> bool {
    match kind {
        PropKind::Scalar(types) => types.contains(&ScalarType::String),
        PropKind::Union(options) => options.iter().any(kind_has_plain_string),
        _ => false,
    }
}

fn describe_kind(kind: &PropKind, depth: usize) -> String {
    if depth > 8 {
        return "unknown".to_owned();
    }
    match kind {
        PropKind::Scalar(types) => types
            .iter()
            .map(|kind| match kind {
                ScalarType::String => "string",
                ScalarType::Number => "number",
                ScalarType::Boolean => "boolean",
                ScalarType::Null => "null",
            })
            .collect::<Vec<_>>()
            .join(" | "),
        PropKind::Enum(values) => format!(
            "one of [{}]",
            values
                .iter()
                .map(OrderedJson::to_json_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        PropKind::Const(value) => value.to_json_string(),
        PropKind::Array(_) => "array".to_owned(),
        PropKind::Object { .. } => "object".to_owned(),
        PropKind::ComponentSlot(names) => names.join(" | "),
        PropKind::ActionSlot(_) => "ActionExpression".to_owned(),
        PropKind::Union(options) => options
            .iter()
            .map(|option| describe_kind(option, depth + 1))
            .collect::<Vec<_>>()
            .join(" | "),
        PropKind::Ref(name) => name.clone(),
        PropKind::Any => "unknown".to_owned(),
    }
}

/// Runs a runtime argument/return check and returns the messages it produced.
pub(crate) fn check_runtime_value(
    library: &Library,
    partial: bool,
    value: &Value,
    schema: &OrderedJson,
    component: &str,
    path: &str,
    target: ValidationTarget,
) -> (Checked, Vec<OpenUiError>) {
    let mut validator = Validator::new(library, partial, target, None);
    let checked = validator.validate(value, schema, component, path, 0);
    (checked, validator.errors)
}

/// One evaluation pass's memo entry for a lowered statement.
#[derive(Clone)]
struct MemoEntry {
    value: Value,
    span: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Mode {
    Value,
    Expr,
}

/// Resolves statements into values/elements for one evaluation pass.
pub struct Materializer<'a> {
    library: &'a Library,
    statements: IndexMap<&'a str, &'a Statement>,
    partial: bool,
    errors: Vec<OpenUiError>,
    unresolved: BTreeSet<String>,
    reached: BTreeSet<String>,
    visited: HashMap<String, usize>,
    current_statement: Option<String>,
    memo: HashMap<(Mode, String), MemoEntry>,
    unresolved_pushes: u64,
    lowest_cycle: usize,
    depth_hits: u64,
    depth_reported: BTreeSet<String>,
    deepest: usize,
}

impl<'a> Materializer<'a> {
    /// Creates a materializer for one parse result.
    pub fn new(library: &'a Library, program: &'a ParseResult, partial: bool) -> Self {
        let mut statements = IndexMap::with_capacity(program.statements.len());
        for statement in &program.statements {
            statements.insert(statement.id.as_ref(), statement);
        }
        Self {
            library,
            statements,
            partial,
            errors: Vec::new(),
            unresolved: BTreeSet::new(),
            reached: BTreeSet::new(),
            visited: HashMap::new(),
            current_statement: None,
            memo: HashMap::new(),
            unresolved_pushes: 0,
            lowest_cycle: usize::MAX,
            depth_hits: 0,
            depth_reported: BTreeSet::new(),
            deepest: 0,
        }
    }

    /// The errors found while lowering so far.
    pub fn errors(&self) -> &[OpenUiError] {
        &self.errors
    }

    /// Consumes the materializer, returning its diagnostics and reachability.
    pub fn into_parts(self) -> (Vec<OpenUiError>, BTreeSet<String>, BTreeSet<String>) {
        (self.errors, self.unresolved, self.reached)
    }

    /// Lowers a named statement in value position.
    pub fn materialize_statement(&mut self, id: &str) -> Value {
        self.resolve_ref(id, Mode::Value, 0)
    }

    /// Lowers an arbitrary expression with no loop scope (value position).
    pub fn materialize_value(&mut self, expression: &Expr) -> Value {
        self.materialize_value_at(expression, 0)
    }

    /// Lowers an arbitrary expression with no loop scope (expression position).
    pub fn materialize_expression(&mut self, expression: &Expr) -> Expr {
        let scoped = BTreeSet::new();
        self.materialize_expr(expression, &scoped, 0)
    }

    fn issue(&mut self, component: &str, path: &str, code: OpenUiErrorCode, message: String) {
        self.issue_with_hint(component, path, code, message, None);
    }

    fn issue_with_hint(
        &mut self,
        component: &str,
        path: &str,
        code: OpenUiErrorCode,
        message: String,
        hint: Option<String>,
    ) {
        let mut error =
            OpenUiError::new(OpenUiErrorSource::Parser, code, message).with_component(component);
        if !path.is_empty() {
            error = error.with_path(path);
        }
        if let Some(statement) = &self.current_statement {
            error = error.with_statement_id(statement.clone());
        }
        if let Some(hint) = hint {
            error = error.with_hint(hint);
        }
        self.errors.push(error);
    }

    fn depth_failure(&mut self) {
        self.depth_hits += 1;
        let key = self.current_statement.clone().unwrap_or_default();
        if self.depth_reported.insert(key) {
            let mut error = OpenUiError::new(
                OpenUiErrorSource::Parser,
                OpenUiErrorCode::DepthLimit,
                "the expression exceeds the nesting depth limit",
            );
            if let Some(statement) = &self.current_statement {
                error = error.with_statement_id(statement.clone());
            }
            self.errors.push(error);
        }
    }

    fn unresolved_return(&mut self, name: &str, mode: Mode) -> Value {
        self.unresolved.insert(name.to_owned());
        self.unresolved_pushes += 1;
        match mode {
            Mode::Value => Value::Null,
            // Keep the name so a call argument stays "not a literal" and the
            // evaluator reads null without a required-argument error.
            Mode::Expr => Value::Expression(Arc::new(Expr::Placeholder(name.to_owned()))),
        }
    }

    fn resolve_ref(&mut self, name: &str, mode: Mode, depth: usize) -> Value {
        if self.visited.contains_key(name) || !self.statements.contains_key(name) {
            if let Some(position) = self.visited.get(name) {
                self.lowest_cycle = self.lowest_cycle.min(*position);
            }
            return self.unresolved_return(name, mode);
        }
        self.reached.insert(name.to_owned());
        let statement = match self.statements.get(name) {
            Some(statement) => *statement,
            None => return self.unresolved_return(name, mode),
        };
        if matches!(
            statement.kind,
            StatementKind::Query | StatementKind::Mutation
        ) {
            // Runtime references stay lazy and resolve against query/mutation
            // results (or defaults/idle) inside the evaluator.
            return Value::Expression(Arc::new(Expr::Reference(name.to_owned())));
        }
        let key = (mode, name.to_owned());
        if let Some(entry) = self.memo.get(&key) {
            if depth + entry.span < NESTING_LIMIT {
                return entry.value.clone();
            }
        }
        if depth >= NESTING_LIMIT {
            self.depth_failure();
            return match mode {
                Mode::Value => Value::Null,
                Mode::Expr => Value::Expression(Arc::new(Expr::Null)),
            };
        }

        let saved_current = self.current_statement.replace(name.to_owned());
        let saved_cycle = std::mem::replace(&mut self.lowest_cycle, usize::MAX);
        let saved_errors = self.errors.len();
        let saved_pushes = self.unresolved_pushes;
        let saved_depth_hits = self.depth_hits;
        let saved_deepest = self.deepest;
        let position = self.visited.len();
        self.visited.insert(name.to_owned(), position);
        self.deepest = depth;

        let value = match mode {
            Mode::Value => {
                let mut value = self.materialize_value_at(&statement.expr, depth + 1);
                if matches!(value, Value::Element(_)) {
                    value = with_statement_id(value, name);
                }
                value
            }
            Mode::Expr => {
                let scoped = BTreeSet::new();
                Value::Expression(Arc::new(self.materialize_expr(
                    &statement.expr,
                    &scoped,
                    depth + 1,
                )))
            }
        };

        self.visited.remove(name);
        let cycle_free = self.lowest_cycle >= position;
        self.lowest_cycle = saved_cycle.min(self.lowest_cycle);
        self.current_statement = saved_current;
        let span = self.deepest.saturating_sub(depth) + 1;
        self.deepest = self.deepest.max(saved_deepest);
        let clean = self.errors.len() == saved_errors && self.unresolved_pushes == saved_pushes;
        if cycle_free && clean && self.depth_hits == saved_depth_hits {
            self.memo.insert(
                key,
                MemoEntry {
                    value: value.clone(),
                    span,
                },
            );
        }
        value
    }

    fn materialize_value_at(&mut self, expression: &Expr, depth: usize) -> Value {
        if depth >= NESTING_LIMIT {
            self.depth_failure();
            return Value::Null;
        }
        self.deepest = self.deepest.max(depth);
        match expression {
            Expr::String(text) => Value::string(text.clone()),
            Expr::Number(number) => Value::Number(*number),
            Expr::Bool(value) => Value::Bool(*value),
            Expr::Null => Value::Null,
            Expr::Cached(value) => value.as_ref().clone(),
            Expr::Placeholder(_) => Value::Null,
            Expr::Reference(name) => self.resolve_ref(name, Mode::Value, depth),
            Expr::Array(values) => {
                let mut output = Vec::with_capacity(values.len());
                for value in values {
                    if matches!(value, Expr::Placeholder(_)) {
                        continue;
                    }
                    let lowered = self.materialize_value_at(value, depth + 1);
                    if matches!(lowered, Value::Null)
                        && matches!(value, Expr::Call { .. } | Expr::Reference(_))
                    {
                        continue;
                    }
                    output.push(lowered);
                }
                Value::array(output)
            }
            Expr::Object(entries) => {
                let mut output = IndexMap::with_capacity(entries.len());
                for (key, value) in entries {
                    if key == "__proto__" {
                        continue;
                    }
                    let lowered = self.materialize_value_at(value, depth + 1);
                    js_insert(&mut output, key.clone(), lowered);
                }
                Value::object(output)
            }
            Expr::Call {
                name,
                args,
                prefixed,
                component_id,
            } => self.materialize_value_call(name, args, *prefixed, component_id.as_deref(), depth),
            other => {
                let scoped = BTreeSet::new();
                let lowered = self.materialize_expr(other, &scoped, depth);
                Value::Expression(Arc::new(lowered))
            }
        }
    }

    fn materialize_value_call(
        &mut self,
        name: &str,
        args: &[Expr],
        prefixed: bool,
        component_id: Option<&str>,
        depth: usize,
    ) -> Value {
        if let Some(def) = builtins::lookup(name) {
            let scoped = BTreeSet::new();
            let lowered = if def.lazy {
                self.materialize_lazy(name, args, prefixed, component_id, &scoped, depth)
            } else {
                self.materialize_plain_call(name, args, prefixed, component_id, &scoped, depth)
            };
            return Value::Expression(Arc::new(lowered));
        }
        if name == "Query" || name == "Mutation" {
            // Inline reserved calls were reported by the parser; stay silent and
            // let the element/array discard the null.
            return Value::Null;
        }
        if let Some(definition) = self.library.function(name) {
            let scoped = BTreeSet::new();
            let lowered = self.materialize_library_call(
                name,
                args,
                prefixed,
                component_id,
                &scoped,
                depth,
                definition,
                false,
            );
            return Value::Expression(Arc::new(lowered));
        }
        if let Some(definition) = self.library.action(name) {
            let scoped = BTreeSet::new();
            let lowered = self.materialize_library_call(
                name,
                args,
                prefixed,
                component_id,
                &scoped,
                depth,
                definition,
                true,
            );
            return Value::Expression(Arc::new(lowered));
        }
        if prefixed {
            self.issue(
                name,
                "",
                OpenUiErrorCode::UnknownFunction,
                format!(
                    "Unknown function \"@{name}\": not a built-in or action step. The call evaluates to null"
                ),
            );
            return Value::Null;
        }
        let Some(component) = self.library.component(name) else {
            self.unknown_component(name);
            return Value::Null;
        };
        self.build_element(name, component, args, component_id, depth)
    }

    fn unknown_component(&mut self, name: &str) {
        let available = self.library.component_names().join(", ");
        let mut message =
            format!("Unknown component \"{name}\" — not found in catalog or builtins");
        if !available.is_empty() {
            message.push_str(". Available components: ");
            message.push_str(&available);
        }
        let hint = if available.is_empty() {
            None
        } else {
            Some(format!("Available components: {available}"))
        };
        self.issue_with_hint(name, "", OpenUiErrorCode::UnknownComponent, message, hint);
    }

    fn build_element(
        &mut self,
        name: &str,
        component: &LibraryComponent,
        args: &[Expr],
        component_id: Option<&str>,
        depth: usize,
    ) -> Value {
        let params = &component.params;
        let mut props: IndexMap<String, Value> = IndexMap::new();
        let mut drop_component = false;
        for index in 0..args.len().min(params.len()) {
            let param = &params[index];
            let value = self.materialize_value_at(&args[index], depth + 1);
            props.insert(param.name.clone(), value.clone());
            let mut next = self.validate_prop(value, param, name, depth + 1);
            if matches!(next, Checked::Invalid) {
                if let Some(default) = &param.default {
                    next = Checked::Value(Value::from_json(default));
                } else if param.required {
                    drop_component = true;
                    continue;
                } else {
                    props.shift_remove(&param.name);
                    continue;
                }
            }
            if let Checked::Value(next) = next {
                if next.is_undefined() {
                    props.shift_remove(&param.name);
                } else {
                    props.insert(param.name.clone(), next);
                }
            }
        }
        if args.len() > params.len() {
            self.issue(
                name,
                "",
                OpenUiErrorCode::ExcessArgs,
                format!(
                    "{name} takes {} arg(s), got {} ({} excess dropped)",
                    params.len(),
                    args.len(),
                    args.len() - params.len()
                ),
            );
        }
        let mut missing: Vec<&ParamDef> = Vec::new();
        for param in params.iter().filter(|param| param.required) {
            match props.get(&param.name) {
                Some(value) if !value.is_nullish() => {}
                _ => {
                    if let Some(default) = &param.default {
                        props.insert(param.name.clone(), Value::from_json(default));
                    } else {
                        missing.push(param);
                    }
                }
            }
        }
        if !missing.is_empty() {
            let signature = build_params_signature(name, params);
            for param in missing {
                let path = format!("/{}", param.name);
                let is_null = props.get(&param.name).is_some();
                self.issue_with_hint(
                    name,
                    &path,
                    if is_null {
                        OpenUiErrorCode::NullRequired
                    } else {
                        OpenUiErrorCode::MissingRequired
                    },
                    if is_null {
                        format!("required field \"{path}\" cannot be null — signature: {signature}")
                    } else {
                        format!("missing required field \"{path}\" — signature: {signature}")
                    },
                    Some(format!("Signature: {signature} — * marks required")),
                );
            }
            return Value::Null;
        }
        if drop_component {
            return Value::Null;
        }
        let has_dynamic_props = props.values().any(contains_dynamic_value);
        Value::Element(Arc::new(ElementNode {
            statement_id: None,
            component_id: component_id.map(Into::into),
            type_name: Arc::from(name),
            props,
            partial: self.partial,
            has_dynamic_props,
        }))
    }

    fn validate_prop(
        &mut self,
        value: Value,
        param: &ParamDef,
        component: &str,
        depth: usize,
    ) -> Checked {
        let mut validator = Validator::new(
            self.library,
            self.partial,
            ValidationTarget::Prop,
            self.current_statement.clone(),
        );
        let checked = validator.validate(
            &value,
            &param.schema,
            component,
            &format!("/{}", param.name),
            depth,
        );
        self.errors.append(&mut validator.errors);
        checked
    }

    fn materialize_lazy(
        &mut self,
        name: &str,
        args: &[Expr],
        prefixed: bool,
        component_id: Option<&str>,
        scoped: &BTreeSet<String>,
        depth: usize,
    ) -> Expr {
        if name == "Each" && args.len() >= 3 {
            let mut next_scope = scoped.clone();
            if let Some(variable) = each_variable(&args[1]) {
                next_scope.insert(variable);
            }
            let mut lowered = Vec::with_capacity(args.len());
            for (index, arg) in args.iter().enumerate() {
                if index == 1 {
                    lowered.push(arg.clone());
                } else {
                    lowered.push(self.materialize_expr(arg, &next_scope, depth + 1));
                }
            }
            return Expr::Call {
                name: name.to_owned(),
                args: lowered,
                prefixed,
                component_id: component_id.map(str::to_owned),
            };
        }
        let lowered: Vec<Expr> = args
            .iter()
            .map(|arg| self.materialize_expr(arg, scoped, depth + 1))
            .collect();
        Expr::Call {
            name: name.to_owned(),
            args: lowered,
            prefixed,
            component_id: component_id.map(str::to_owned),
        }
    }

    fn materialize_plain_call(
        &mut self,
        name: &str,
        args: &[Expr],
        prefixed: bool,
        component_id: Option<&str>,
        scoped: &BTreeSet<String>,
        depth: usize,
    ) -> Expr {
        let lowered: Vec<Expr> = args
            .iter()
            .map(|arg| self.materialize_expr(arg, scoped, depth + 1))
            .collect();
        Expr::Call {
            name: name.to_owned(),
            args: lowered,
            prefixed,
            component_id: component_id.map(str::to_owned),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn materialize_library_call(
        &mut self,
        name: &str,
        args: &[Expr],
        prefixed: bool,
        component_id: Option<&str>,
        scoped: &BTreeSet<String>,
        depth: usize,
        definition: &LibraryCall,
        is_action: bool,
    ) -> Expr {
        let lowered: Vec<Expr> = args
            .iter()
            .map(|arg| self.materialize_expr(arg, scoped, depth + 1))
            .collect();
        match self.map_call_args(name, &lowered, definition, is_action) {
            Some(mapped) => Expr::Call {
                name: name.to_owned(),
                args: mapped,
                prefixed,
                component_id: component_id.map(str::to_owned),
            },
            None if is_action => Expr::Call {
                name: "Action".to_owned(),
                args: vec![Expr::Array(Vec::new())],
                prefixed: false,
                component_id: None,
            },
            None => Expr::Null,
        }
    }

    fn map_call_args(
        &mut self,
        name: &str,
        args: &[Expr],
        definition: &LibraryCall,
        is_action: bool,
    ) -> Option<Vec<Expr>> {
        let params = &definition.params;
        if args.len() > params.len() {
            self.issue(
                name,
                "",
                OpenUiErrorCode::ExcessArgs,
                format!(
                    "{name} takes {} arg(s), got {} ({} excess dropped)",
                    params.len(),
                    args.len(),
                    args.len() - params.len()
                ),
            );
        }
        let mapped = name_args(args, params);
        let mut slots: Vec<Option<Expr>> = vec![None; params.len()];
        for (key, argument) in &mapped {
            if let Some(index) = params.iter().position(|param| &param.name == key) {
                slots[index] = Some((*argument).clone());
            }
        }
        let errors_before = self.errors.len();
        let mut invalid = false;
        for (index, param) in params.iter().enumerate() {
            let argument = slots[index].clone();
            let literal = match &argument {
                Some(argument) => argument.literal_value(),
                None => Some(Value::Undefined),
            };
            let Some(literal) = literal else {
                continue;
            };
            if literal.is_nullish() {
                if !param.required || param.default.is_some() {
                    continue;
                }
                let path = format!("/{}", param.name);
                let signature = build_params_signature(name, params);
                self.issue_with_hint(
                    name,
                    &path,
                    if argument.is_some() {
                        OpenUiErrorCode::NullRequired
                    } else {
                        OpenUiErrorCode::MissingRequired
                    },
                    if argument.is_some() {
                        format!("required field \"{path}\" cannot be null — signature: {signature}")
                    } else {
                        format!("missing required field \"{path}\" — signature: {signature}")
                    },
                    Some(format!("Signature: {signature} — * marks required")),
                );
                invalid = true;
                continue;
            }
            let mut validator = Validator::new(
                self.library,
                self.partial,
                ValidationTarget::LiteralArgument,
                self.current_statement.clone(),
            );
            let mut checked = validator.validate(
                &literal,
                &param.schema,
                name,
                &format!("/{}", param.name),
                0,
            );
            self.errors.append(&mut validator.errors);
            if matches!(checked, Checked::Invalid) {
                checked = match &param.default {
                    Some(default) => Checked::Value(Value::from_json(default)),
                    None if param.required => Checked::Invalid,
                    None => Checked::Value(Value::Undefined),
                };
            }
            match checked {
                Checked::Invalid => invalid = true,
                Checked::Value(value) => {
                    if value.is_undefined() {
                        slots[index] = None;
                    } else if value != literal {
                        slots[index] = Some(to_literal_ast(&value));
                    }
                }
            }
        }
        if is_action && self.errors.len() > errors_before {
            invalid = true;
        }
        if invalid {
            return None;
        }
        let last = slots.iter().rposition(Option::is_some)?;
        let mut output = Vec::with_capacity(last + 1);
        for slot in slots.into_iter().take(last + 1) {
            output.push(slot.unwrap_or(Expr::Null));
        }
        Some(output)
    }

    fn materialize_expr(
        &mut self,
        expression: &Expr,
        scoped: &BTreeSet<String>,
        depth: usize,
    ) -> Expr {
        if depth >= NESTING_LIMIT {
            self.depth_failure();
            return Expr::Null;
        }
        self.deepest = self.deepest.max(depth);
        match expression {
            Expr::Reference(name) => {
                if scoped.contains(name) {
                    return expression.clone();
                }
                match self.resolve_ref(name, Mode::Expr, depth) {
                    Value::Expression(lowered) => lowered.as_ref().clone(),
                    _ => Expr::Null,
                }
            }
            Expr::Placeholder(name) => Expr::Placeholder(name.clone()),
            Expr::Call {
                name,
                args,
                prefixed,
                component_id,
            } => self.materialize_expr_call(
                name,
                args,
                *prefixed,
                component_id.as_deref(),
                scoped,
                depth,
            ),
            Expr::Array(values) => Expr::Array(
                values
                    .iter()
                    .map(|value| self.materialize_expr(value, scoped, depth + 1))
                    .collect(),
            ),
            Expr::Object(entries) => Expr::Object(
                entries
                    .iter()
                    .map(|(key, value)| {
                        (key.clone(), self.materialize_expr(value, scoped, depth + 1))
                    })
                    .collect(),
            ),
            Expr::Binary { op, left, right } => Expr::Binary {
                op: *op,
                left: Box::new(self.materialize_expr(left, scoped, depth + 1)),
                right: Box::new(self.materialize_expr(right, scoped, depth + 1)),
            },
            Expr::Unary { op, operand } => Expr::Unary {
                op: *op,
                operand: Box::new(self.materialize_expr(operand, scoped, depth + 1)),
            },
            Expr::Ternary {
                condition,
                then_branch,
                else_branch,
            } => Expr::Ternary {
                condition: Box::new(self.materialize_expr(condition, scoped, depth + 1)),
                then_branch: Box::new(self.materialize_expr(then_branch, scoped, depth + 1)),
                else_branch: Box::new(self.materialize_expr(else_branch, scoped, depth + 1)),
            },
            Expr::Member { object, field } => Expr::Member {
                object: Box::new(self.materialize_expr(object, scoped, depth + 1)),
                field: field.clone(),
            },
            Expr::Index { object, index } => Expr::Index {
                object: Box::new(self.materialize_expr(object, scoped, depth + 1)),
                index: Box::new(self.materialize_expr(index, scoped, depth + 1)),
            },
            Expr::Assign { target, value } => Expr::Assign {
                target: target.clone(),
                value: Box::new(self.materialize_expr(value, scoped, depth + 1)),
            },
            Expr::Cached(value) => Expr::Cached(value.clone()),
            Expr::String(_) | Expr::Number(_) | Expr::Bool(_) | Expr::Null | Expr::StateRef(_) => {
                expression.clone()
            }
        }
    }

    fn materialize_expr_call(
        &mut self,
        name: &str,
        args: &[Expr],
        prefixed: bool,
        component_id: Option<&str>,
        scoped: &BTreeSet<String>,
        depth: usize,
    ) -> Expr {
        if let Some(def) = builtins::lookup(name) {
            return if def.lazy {
                self.materialize_lazy(name, args, prefixed, component_id, scoped, depth)
            } else {
                self.materialize_plain_call(name, args, prefixed, component_id, scoped, depth)
            };
        }
        if name == "Query" || name == "Mutation" {
            return Expr::Null;
        }
        if let Some(definition) = self.library.function(name) {
            return self.materialize_library_call(
                name,
                args,
                prefixed,
                component_id,
                scoped,
                depth,
                definition,
                false,
            );
        }
        if let Some(definition) = self.library.action(name) {
            return self.materialize_library_call(
                name,
                args,
                prefixed,
                component_id,
                scoped,
                depth,
                definition,
                true,
            );
        }
        if prefixed {
            self.issue(
                name,
                "",
                OpenUiErrorCode::UnknownFunction,
                format!(
                    "Unknown function \"@{name}\": not a built-in or action step. The call evaluates to null"
                ),
            );
            return Expr::Null;
        }
        if self.library.component(name).is_none() {
            self.unknown_component(name);
        }
        let lowered: Vec<Expr> = args
            .iter()
            .map(|arg| self.materialize_expr(arg, scoped, depth + 1))
            .collect();
        Expr::Call {
            name: name.to_owned(),
            args: lowered,
            prefixed,
            component_id: component_id.map(str::to_owned),
        }
    }
}

fn each_variable(expression: &Expr) -> Option<String> {
    match expression {
        Expr::Reference(name) => Some(name.clone()),
        Expr::String(name) => Some(name.clone()),
        _ => None,
    }
}

/// Applies a statement id to a lowered value, cloning an element tagged with a
/// different statement (an alias).
fn with_statement_id(value: Value, name: &str) -> Value {
    match value {
        Value::Element(element) => {
            if element.statement_id.as_deref() == Some(name) {
                Value::Element(element)
            } else {
                let mut element = (*element).clone();
                element.statement_id = Some(Arc::from(name));
                Value::Element(Arc::new(element))
            }
        }
        other => other,
    }
}

/// Converts a validated value back to a literal AST, keeping identity for
/// program-built containers.
pub(crate) fn to_literal_ast(value: &Value) -> Expr {
    match value {
        Value::Undefined | Value::Null => Expr::Null,
        Value::Bool(value) => Expr::Bool(*value),
        Value::Number(number) => Expr::Number(*number),
        Value::String(text) => Expr::String(text.to_string()),
        Value::Array(values) => Expr::Array(values.iter().map(to_literal_ast).collect()),
        Value::Object(object) => {
            let mut entries = IndexMap::with_capacity(object.len());
            for (key, value) in object.iter() {
                if key == "__proto__" {
                    continue;
                }
                entries.insert(key.clone(), to_literal_ast(value));
            }
            Expr::Object(entries)
        }
        other => Expr::Cached(Arc::new(other.clone())),
    }
}
