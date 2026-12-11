//! Shared conformance-test support.
//!
//! Provides fixture discovery, the canonical tree summary used by the
//! upstream suite, and the suite's comparison rules. Engine tests plug in an
//! expression evaluator for `@Set` previews, which the spec summarizes with
//! the state at stream end.
//!
//! This module is compiled into integration tests only.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use openui_gpui_core::ordered::{OrderedJson, OrderedObject};
use openui_gpui_core::types::{ActionPlan, ActionStep, ElementNode, Expr, Value};

/// The vendored fixture root.
pub fn fixtures_root() -> PathBuf {
    if let Some(root) = std::env::var_os("OPENUI_FIXTURES") {
        return PathBuf::from(root);
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/1.0")
}

/// One fixture case folder.
#[derive(Clone, Debug)]
pub struct Case {
    /// The area name, for example `grammar`.
    pub area: String,
    /// The case folder name.
    pub name: String,
    /// The absolute folder path.
    pub dir: PathBuf,
}

impl Case {
    /// The case's program input text, when present.
    pub fn input(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join("input.oui")).ok()
    }

    /// The streaming chunks, when present.
    pub fn chunks(&self) -> Option<Vec<String>> {
        let text = std::fs::read_to_string(self.dir.join("chunks.json")).ok()?;
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        value
            .as_array()?
            .iter()
            .map(|chunk| chunk.as_str().map(str::to_owned))
            .collect()
    }

    /// The edit-mode patch, when present.
    pub fn patch(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join("patch.oui")).ok()
    }

    /// The expected program result, when present.
    pub fn expected(&self) -> Option<serde_json::Value> {
        let text = std::fs::read_to_string(self.dir.join("expected.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// The interaction script, when present.
    pub fn interactions(&self) -> Option<serde_json::Value> {
        let text = std::fs::read_to_string(self.dir.join("interactions.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// The validation cases, when present.
    pub fn validation(&self) -> Option<serde_json::Value> {
        let text = std::fs::read_to_string(self.dir.join("validation.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Whether the case is a roundtrip case.
    pub fn is_roundtrip(&self) -> bool {
        self.name.contains("roundtrip")
    }
}

/// Returns every case folder in an area, sorted by name.
pub fn cases(area: &str) -> Vec<Case> {
    let area_dir = fixtures_root().join(area);
    let mut cases = Vec::new();
    let Ok(entries) = std::fs::read_dir(&area_dir) else {
        return cases;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            cases.push(Case {
                area: area.to_owned(),
                name: path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                dir: path,
            });
        }
    }
    cases.sort_by(|a, b| a.name.cmp(&b.name));
    cases
}

/// Loads the fixture `library.json` as an ordered JSON document.
pub fn library_json() -> OrderedJson {
    let text = std::fs::read_to_string(fixtures_root().join("library.json")).expect("library.json");
    OrderedJson::parse(&text).expect("valid library JSON")
}

/// Converts a value to the canonical summary shape.
///
/// `evaluate` resolves a deferred expression such as a `@Set` value with the
/// state at stream end.
pub fn canonical_value(value: &Value, evaluate: &dyn Fn(&Expr) -> Value) -> OrderedJson {
    match value {
        Value::Undefined | Value::Null => OrderedJson::Null,
        Value::Bool(value) => OrderedJson::Bool(*value),
        Value::Number(value) => OrderedJson::Number(*value),
        Value::String(value) => OrderedJson::String(value.to_string()),
        Value::Array(items) => OrderedJson::Array(
            items
                .iter()
                .map(|item| canonical_value(item, evaluate))
                .collect(),
        ),
        Value::Object(object) => {
            let mut result = OrderedObject::new();
            for (key, value) in object.iter() {
                if value.is_undefined() {
                    continue;
                }
                result.insert(key.clone(), canonical_value(value, evaluate));
            }
            OrderedJson::Object(result)
        }
        Value::Element(element) => canonical_element(element, evaluate),
        Value::Plan(plan) => canonical_plan(plan, evaluate),
        Value::Binding(binding) => {
            let mut result = OrderedObject::new();
            result.insert("$binding", OrderedJson::String(binding.target.to_string()));
            OrderedJson::Object(result)
        }
        Value::Expression(expression) => canonical_value(&evaluate(expression), evaluate),
    }
}

/// Converts a component element to `{ type, props }` with null/absent props
/// omitted and array nulls preserved.
pub fn canonical_element(element: &ElementNode, evaluate: &dyn Fn(&Expr) -> Value) -> OrderedJson {
    let mut props = OrderedObject::new();
    for (key, value) in &element.props {
        if value.is_nullish() {
            continue;
        }
        props.insert(key.clone(), canonical_value(value, evaluate));
    }
    let mut result = OrderedObject::new();
    result.insert("type", OrderedJson::String(element.type_name.to_string()));
    result.insert("props", OrderedJson::Object(props));
    OrderedJson::Object(result)
}

/// Converts an action plan to `{ actions: [{ action, args }] }`.
pub fn canonical_plan(plan: &ActionPlan, evaluate: &dyn Fn(&Expr) -> Value) -> OrderedJson {
    let mut actions = Vec::with_capacity(plan.steps.len());
    for step in &plan.steps {
        actions.push(canonical_step(step, evaluate));
    }
    let mut result = OrderedObject::new();
    result.insert("actions", OrderedJson::Array(actions));
    OrderedJson::Object(result)
}

fn canonical_step(step: &ActionStep, evaluate: &dyn Fn(&Expr) -> Value) -> OrderedJson {
    let mut result = OrderedObject::new();
    match step {
        ActionStep::Run { statement_id, .. } => {
            result.insert("action", OrderedJson::String("Run".to_owned()));
            result.insert(
                "args",
                OrderedJson::Array(vec![OrderedJson::String(statement_id.to_string())]),
            );
        }
        ActionStep::ContinueConversation { message, context } => {
            result.insert("action", OrderedJson::String("ToAssistant".to_owned()));
            let mut args = vec![canonical_value(message, evaluate)];
            if let Some(context) = context {
                args.push(canonical_value(context, evaluate));
            }
            result.insert("args", OrderedJson::Array(args));
        }
        ActionStep::OpenUrl { url } => {
            result.insert("action", OrderedJson::String("OpenUrl".to_owned()));
            result.insert(
                "args",
                OrderedJson::Array(vec![OrderedJson::String(url.clone())]),
            );
        }
        ActionStep::Set { target, value } => {
            result.insert("action", OrderedJson::String("Set".to_owned()));
            result.insert(
                "args",
                OrderedJson::Array(vec![
                    OrderedJson::String(target.to_string()),
                    canonical_value(&evaluate(value), evaluate),
                ]),
            );
        }
        ActionStep::Reset { targets } => {
            result.insert("action", OrderedJson::String("Reset".to_owned()));
            result.insert(
                "args",
                OrderedJson::Array(
                    targets
                        .iter()
                        .map(|target| OrderedJson::String(target.to_string()))
                        .collect(),
                ),
            );
        }
        ActionStep::CustomAction { name, params } => {
            result.insert("action", OrderedJson::String(name.to_string()));
            let mut args = Vec::with_capacity(params.len());
            for value in params.values() {
                args.push(canonical_value(value, evaluate));
            }
            result.insert("args", OrderedJson::Array(args));
        }
    }
    OrderedJson::Object(result)
}

/// Compares `errors` as a multiset. An expected entry without `statementId`
/// matches any actual statement id.
pub fn compare_errors(
    actual: &[openui_gpui_core::OpenUiError],
    expected: &[serde_json::Value],
) -> Result<(), String> {
    let mut unmatched: Vec<&openui_gpui_core::OpenUiError> = actual.iter().collect();
    for entry in expected {
        let code = entry["code"].as_str().unwrap_or_default();
        let statement = entry.get("statementId").and_then(serde_json::Value::as_str);
        let position = unmatched.iter().position(|error| {
            error.code.as_str() == code
                && statement
                    .is_none_or(|statement| error.statement_id.as_deref() == Some(statement))
        });
        match position {
            Some(position) => {
                unmatched.remove(position);
            }
            None => {
                return Err(format!(
                    "no actual error matches expected {entry}; actual codes: {:?}",
                    actual
                        .iter()
                        .map(|error| (error.code.as_str(), error.statement_id.as_deref()))
                        .collect::<Vec<_>>()
                ));
            }
        }
    }
    if unmatched.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "unexpected actual errors: {:?}",
            unmatched
                .iter()
                .map(|error| (error.code.as_str(), error.statement_id.as_deref()))
                .collect::<Vec<_>>()
        ))
    }
}

/// Converts a string slice to a name set.
pub fn name_set(names: &[String]) -> std::collections::BTreeSet<&str> {
    names.iter().map(String::as_str).collect()
}

/// Compares two string lists as sets.
pub fn compare_name_sets(actual: &[String], expected: &serde_json::Value) -> Result<(), String> {
    let expected: std::collections::BTreeSet<&str> = expected
        .as_array()
        .map(|values| {
            values
                .iter()
                .filter_map(serde_json::Value::as_str)
                .collect()
        })
        .unwrap_or_default();
    let actual = name_set(actual);
    if actual == expected {
        Ok(())
    } else {
        Err(format!("expected names {expected:?}, got {actual:?}"))
    }
}

/// Compares an ordered JSON summary to an expected `serde_json` value.
pub fn compare_json(actual: &OrderedJson, expected: &serde_json::Value) -> Result<(), String> {
    let expected = OrderedJson::from_serde_json(expected);
    if *actual == expected {
        Ok(())
    } else {
        Err(format!(
            "expected {}\n     got {}",
            expected.to_json_string(),
            actual.to_json_string()
        ))
    }
}
