//! Level-2 interaction replay for the 12 `interactions.json` fixtures.
//!
//! Mount = parse the program, finish the stream, seed tools that appear
//! before the first user interaction, then drive [`Runtime`]. Effects are
//! executed synchronously against a tool map; `Wake` is ignored.

mod support;

use std::collections::HashMap;
use std::sync::Arc;

use indexmap::IndexMap;
use openui_gpui_core::library::Library;
use openui_gpui_core::runtime::{ActionContext, Effect, Runtime, ToolError};
use openui_gpui_core::types::{Binding, Value};
use serde_json::{Value as Json, json};

struct Tools {
    results: HashMap<String, Json>,
    calls: Vec<(String, Json)>,
}

impl Tools {
    fn new() -> Self {
        Self {
            results: HashMap::new(),
            calls: Vec::new(),
        }
    }

    fn call(&mut self, tool: &str, args: &Value) -> Result<Value, ToolError> {
        let args_json = args.to_json().to_serde_json();
        let Some(result) = self.results.get(tool) else {
            return Err(ToolError::not_found(tool));
        };
        self.calls.push((tool.to_owned(), args_json));
        Ok(Value::from_serde_json(result))
    }
}

fn library() -> Arc<Library> {
    Arc::new(Library::from_ordered_json(&support::library_json()).expect("fixture library"))
}

fn register_upper(runtime: &mut Runtime) {
    runtime.register_function(
        "Upper",
        Arc::new(|_name: &str, args: &IndexMap<String, Value>| {
            let text = args.get("text").and_then(Value::as_str).unwrap_or("");
            Ok(Value::string(text.to_uppercase()))
        }),
    );
}

fn value_json(value: &Value) -> Json {
    value.to_json().to_serde_json()
}

fn event_json(event: &openui_gpui_core::runtime::OpenUiEvent) -> Json {
    let mut object = serde_json::Map::new();
    object.insert("type".to_owned(), json!(event.event_type.as_ref()));
    object.insert(
        "humanFriendlyMessage".to_owned(),
        json!(event.human_friendly_message),
    );
    let params: serde_json::Map<String, Json> = event
        .params
        .iter()
        .map(|(key, value)| (key.clone(), value_json(value)))
        .collect();
    object.insert("params".to_owned(), Json::Object(params));
    if let Some(form_name) = &event.form_name {
        object.insert("formName".to_owned(), json!(form_name.as_ref()));
    }
    if let Some(form_state) = &event.form_state {
        object.insert("formState".to_owned(), value_json(form_state));
    }
    Json::Object(object)
}

/// Runs every queued effect against the tool map, collecting events, until
/// no effect remains. `Wake` and `Redraw` are ignored.
fn drain(runtime: &mut Runtime, tools: &mut Tools, events: &mut Vec<Json>) {
    loop {
        let effects = runtime.take_effects();
        if effects.is_empty() {
            return;
        }
        for effect in effects {
            match effect {
                Effect::Fetch { query, tool, args } => {
                    let result = tools.call(&tool, &args);
                    let _ = runtime.deliver_query(query, result);
                }
                Effect::RunMutation {
                    mutation,
                    tool,
                    args,
                } => {
                    let result = tools.call(&tool, &args);
                    let _ = runtime.deliver_mutation(mutation, result);
                }
                Effect::Event(event) => events.push(event_json(&event)),
                Effect::Wake { .. } | Effect::Redraw => {}
            }
        }
    }
}

fn interactions() -> Vec<(String, Json)> {
    let mut found = Vec::new();
    for area in ["actions", "state"] {
        for case in support::cases(area) {
            if let Some(script) = case.interactions() {
                found.push((format!("{}/{}", case.area, case.name), script));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

#[test]
fn interaction_fixtures() {
    let cases = interactions();
    assert_eq!(cases.len(), 12, "expected 12 interaction cases");

    let mut failures = Vec::new();
    for (name, script) in cases {
        if let Err(message) = replay(&name, &script) {
            failures.push(format!("{name}: {message}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} interaction case(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn replay(name: &str, script: &Json) -> Result<(), String> {
    let case_dir = support::fixtures_root().join(name);
    let input = std::fs::read_to_string(case_dir.join("input.oui"))
        .map_err(|error| format!("read input: {error}"))?;
    let steps = script["interactions"]
        .as_array()
        .ok_or_else(|| "interactions array missing".to_owned())?;

    let mut tools = Tools::new();
    let first_user = steps
        .iter()
        .position(|step| step.get("click").is_some() || step.get("type").is_some())
        .unwrap_or(steps.len());
    for step in &steps[..first_user] {
        if let Some(tool) = step.get("tool").and_then(Json::as_str) {
            tools
                .results
                .insert(tool.to_owned(), step["result"].clone());
        }
    }

    let mut runtime = Runtime::new(library());
    register_upper(&mut runtime);
    let mut events = Vec::new();
    runtime.set_source(&input, false);
    drain(&mut runtime, &mut tools, &mut events);

    for step in &steps[first_user..] {
        if let Some(tool) = step.get("tool").and_then(Json::as_str) {
            tools
                .results
                .insert(tool.to_owned(), step["result"].clone());
            continue;
        }
        if let Some(click) = step.get("click").and_then(Json::as_str) {
            let plan = runtime
                .action_plan_for(click)
                .ok_or_else(|| format!("no action plan for button {click:?}"))?;
            let context = runtime.context_for(click);
            let _ = runtime.run_action(&plan, context);
            drain(&mut runtime, &mut tools, &mut events);
            continue;
        }
        if let Some(typing) = step.get("type").and_then(Json::as_array) {
            let field = typing
                .first()
                .and_then(Json::as_str)
                .ok_or_else(|| "type interaction missing field".to_owned())?;
            let text = typing
                .get(1)
                .and_then(Json::as_str)
                .ok_or_else(|| "type interaction missing text".to_owned())?;
            type_into(&mut runtime, field, text)?;
            drain(&mut runtime, &mut tools, &mut events);
            continue;
        }
        return Err(format!("unknown interaction: {step}"));
    }

    let expected = &script["expected"];

    if let Some(expected_events) = expected.get("events").and_then(Json::as_array) {
        if events.len() != expected_events.len() {
            return Err(format!(
                "events: expected {} {:?}, got {} {:?}",
                expected_events.len(),
                expected_events,
                events.len(),
                events
            ));
        }
        for (actual, wanted) in events.iter().zip(expected_events) {
            compare_event(actual, wanted)?;
        }
    }

    if let Some(expected_state) = expected.get("state").and_then(Json::as_object) {
        let actual = runtime.state_snapshot();
        let actual = value_json(&actual);
        for (key, wanted) in expected_state {
            let got = actual.get(key).cloned().unwrap_or(Json::Null);
            if !json_equal(&got, wanted) {
                return Err(format!("state {key}: expected {wanted}, got {got}"));
            }
        }
    }

    if let Some(expected_calls) = expected.get("toolCalls").and_then(Json::as_array) {
        let collapsed = collapse_calls(&tools.calls);
        let actual: Vec<Json> = collapsed
            .iter()
            .map(|(tool, args)| json!({"tool": tool, "args": args}))
            .collect();
        if actual.len() != expected_calls.len() {
            return Err(format!(
                "toolCalls: expected {expected_calls:?}, got {actual:?}"
            ));
        }
        for (got, wanted) in actual.iter().zip(expected_calls) {
            if !json_equal(got, wanted) {
                return Err(format!(
                    "toolCalls: expected {expected_calls:?}, got {actual:?}"
                ));
            }
        }
    }
    Ok(())
}

fn type_into(runtime: &mut Runtime, statement_id: &str, text: &str) -> Result<(), String> {
    let element = runtime
        .element_for(statement_id)
        .ok_or_else(|| format!("no rendered element for input {statement_id:?}"))?;
    let form = runtime.form_name_for(statement_id);
    let binding = element
        .props
        .get("value")
        .and_then(Value::as_binding)
        .cloned();
    runtime.set_field(form.as_deref(), statement_id, Value::string(text), "input");
    if let Some(rules) = element.props.get("rules").cloned() {
        runtime.register_field(form.as_deref(), statement_id, rules);
    }
    if let Some(binding) = binding {
        let _ = runtime.apply_binding(&binding, Value::string(text));
    }
    Ok(())
}

/// JSON structural equality; numbers compare as numbers (JS has one number
/// type, so `7` and `7.0` are the same fixture value).
fn json_equal(left: &Json, right: &Json) -> bool {
    match (left, right) {
        (Json::Number(a), Json::Number(b)) => a.as_f64() == b.as_f64(),
        (Json::Array(a), Json::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| json_equal(x, y))
        }
        (Json::Object(a), Json::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.get(key).is_some_and(|other| json_equal(value, other)))
        }
        _ => left == right,
    }
}

fn compare_event(actual: &Json, expected: &Json) -> Result<(), String> {
    let Some(wanted) = expected.as_object() else {
        return Err("event expectation is not an object".to_owned());
    };
    for (key, wanted_value) in wanted {
        match key.as_str() {
            "formName" if wanted_value.is_null() => {
                let present = actual.get("formName").is_some_and(|value| !value.is_null());
                if present {
                    return Err(format!("formName: expected null, got {actual}"));
                }
            }
            _ => {
                let got = actual.get(key).cloned().unwrap_or(Json::Null);
                if !json_equal(&got, wanted_value) {
                    return Err(format!(
                        "event {key}: expected {wanted_value}, got {got} in {actual}"
                    ));
                }
            }
        }
    }
    Ok(())
}

fn collapse_calls(calls: &[(String, Json)]) -> Vec<(String, Json)> {
    let mut collapsed: Vec<(String, Json)> = Vec::new();
    for (tool, args) in calls {
        if let Some((last_tool, last_args)) = collapsed.last() {
            if last_tool == tool && json_equal(last_args, args) {
                continue;
            }
        }
        collapsed.push((tool.clone(), args.clone()));
    }
    collapsed
}

#[allow(dead_code)]
fn binding_of(value: &Value) -> Option<&Arc<Binding>> {
    value.as_binding()
}

#[allow(dead_code)]
fn empty_context() -> ActionContext {
    ActionContext::new()
}
