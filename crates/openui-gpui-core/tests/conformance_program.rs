//! Level-1 program conformance: evaluate every fixture and compare the
//! canonical tree, errors, reachability metadata, and state defaults.
//!
//! Editing cases are merged with the spec's statement merge rules first;
//! streaming cases are also checked through [`StreamParser::finish`].

mod support;

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use indexmap::IndexMap;

use openui_gpui_core::eval::{EvalOutput, Evaluator, HostFunction};
use openui_gpui_core::library::Library;
use openui_gpui_core::ordered::{OrderedJson, OrderedObject};
use openui_gpui_core::parse::{ParseOptions, ParseResult, parse_with_options};
use openui_gpui_core::stream::StreamParser;
use openui_gpui_core::types::{Expr, Value};

fn fixture_library() -> Library {
    let text = std::fs::read_to_string(support::fixtures_root().join("library.json"))
        .expect("library.json");
    Library::from_json(&text).expect("valid library")
}

fn host_upper(name: &str, args: &IndexMap<String, Value>) -> Result<Value, String> {
    match name {
        "Upper" => {
            let text = args.get("text").and_then(Value::as_str).unwrap_or_default();
            Ok(Value::string(text.to_uppercase()))
        }
        other => Err(format!("no implementation for @{other}")),
    }
}

fn options() -> ParseOptions {
    ParseOptions {
        root_component: Some("Stack".to_owned()),
        streaming: false,
    }
}

fn evaluate(library: &Library, program: &ParseResult) -> (EvalOutput, IndexMap<String, Value>) {
    let mut defaults = Evaluator::new(library, program);
    let state = defaults.evaluate_state_defaults();
    let host: &HostFunction<'_> = &host_upper;
    let mut evaluator = Evaluator::new(library, program)
        .with_state(&state)
        .with_host_function(host);
    let output = evaluator.evaluate_entry();
    (output, state)
}

fn is_empty_name_list(value: Option<&serde_json::Value>) -> bool {
    value.is_none_or(|value| value.as_array().is_none_or(|items| items.is_empty()))
}

fn check_case(case: &support::Case, library: &Library) {
    let Some(expected) = case.expected() else {
        return;
    };
    let source = if let Some(input) = case.input() {
        input
    } else if let Some(chunks) = case.chunks() {
        chunks.concat()
    } else {
        return;
    };
    let (source, merged) = if case.area == "editing" {
        let patch = case.patch().unwrap_or_default();
        let (merged, names) = merge_program(&source, &patch);
        (merged, Some(names))
    } else {
        (source, None)
    };
    let program = parse_with_options(&source, &options());
    let (output, state) = evaluate(library, &program);
    let failure = |message: String| -> String {
        format!("{}/{}: {message}\nprogram:\n{source}", case.area, case.name)
    };

    let preview = |expression: &Expr| {
        let host: &HostFunction<'_> = &host_upper;
        let mut evaluator = Evaluator::new(library, &program)
            .with_state(&state)
            .with_host_function(host);
        evaluator.evaluate_expr(expression)
    };

    let root = match &output.root {
        Some(element) => support::canonical_element(element, &preview),
        None => OrderedJson::Null,
    };
    if let Err(message) = support::compare_json(&root, &expected["root"]) {
        panic!("{}", failure(format!("root mismatch: {message}")));
    }

    let expected_errors = expected["errors"].as_array().cloned().unwrap_or_default();
    if let Err(message) = support::compare_errors(&output.errors, &expected_errors) {
        panic!("{}", failure(format!("errors mismatch: {message}")));
    }
    check_error_objects(&output, &expected)
        .unwrap_or_else(|message| panic!("{}", failure(message)));

    let unresolved: Vec<String> = output.unresolved.iter().cloned().collect();
    if let Err(message) = support::compare_name_sets(&unresolved, &expected["unresolved"]) {
        panic!("{}", failure(format!("unresolved mismatch: {message}")));
    }

    let orphans: Vec<String> = program.meta.orphans.iter().cloned().collect();
    if let Err(message) = support::compare_name_sets(&orphans, &expected["orphans"]) {
        panic!("{}", failure(format!("orphans mismatch: {message}")));
    }
    if !is_empty_name_list(expected.get("orphans")) {
        let reached: BTreeSet<&String> = output.reached.iter().collect();
        for name in &program.meta.orphans {
            assert!(
                !reached.contains(name),
                "{}",
                failure(format!("orphan {name} was reached by the evaluator"))
            );
        }
    }

    if let Some(incomplete) = expected
        .get("incomplete")
        .and_then(serde_json::Value::as_bool)
    {
        assert_eq!(
            program.meta.incomplete,
            incomplete,
            "{}",
            failure("incomplete mismatch".to_owned())
        );
    }

    if let Some(expected_state) = expected.get("state") {
        let mut object = OrderedObject::new();
        for (name, value) in &state {
            object.insert(name.clone(), support::canonical_value(value, &preview));
        }
        if let Err(message) = support::compare_json(&OrderedJson::Object(object), expected_state) {
            panic!("{}", failure(format!("state mismatch: {message}")));
        }
    }

    if let Some(names) = merged {
        let expected_names: Vec<String> = expected["statements"]
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(
            names,
            expected_names,
            "{}",
            failure("merged statements mismatch".to_owned())
        );
    }
}

fn check_error_objects(output: &EvalOutput, expected: &serde_json::Value) -> Result<(), String> {
    let Some(objects) = expected
        .get("errorObjects")
        .and_then(|value| value.as_array())
    else {
        return Ok(());
    };
    for object in objects {
        let code = object["code"].as_str().unwrap_or_default();
        let statement = object
            .get("statementId")
            .and_then(serde_json::Value::as_str);
        let error = output.errors.iter().find(|error| {
            error.code.as_str() == code
                && statement
                    .is_none_or(|statement| error.statement_id.as_deref() == Some(statement))
        });
        let Some(error) = error else {
            return Err(format!("no error matches errorObjects entry {object}"));
        };
        for key in [
            "source",
            "code",
            "statementId",
            "component",
            "path",
            "toolName",
        ] {
            let Some(expected_value) = object.get(key) else {
                continue;
            };
            let actual = match key {
                "source" => serde_json::Value::String(error.source.as_str().to_owned()),
                "code" => serde_json::Value::String(error.code.as_str().to_owned()),
                "statementId" => error
                    .statement_id
                    .as_ref()
                    .map(|value| serde_json::Value::String(value.clone()))
                    .unwrap_or(serde_json::Value::Null),
                "component" => error
                    .component
                    .as_ref()
                    .map(|value| serde_json::Value::String(value.clone()))
                    .unwrap_or(serde_json::Value::Null),
                "path" => error
                    .path
                    .as_ref()
                    .map(|value| serde_json::Value::String(value.clone()))
                    .unwrap_or(serde_json::Value::Null),
                "toolName" => error
                    .tool_name
                    .as_ref()
                    .map(|value| serde_json::Value::String(value.clone()))
                    .unwrap_or(serde_json::Value::Null),
                _ => continue,
            };
            if &actual != expected_value {
                return Err(format!(
                    "errorObjects {key} mismatch: expected {expected_value}, got {actual}"
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn every_level_one_program_matches_expected() {
    let library = fixture_library();
    let mut checked = 0;
    for area in [
        "grammar",
        "streaming",
        "evaluation",
        "state",
        "actions",
        "errors",
        "entry",
        "editing",
    ] {
        for case in support::cases(area) {
            if case.expected().is_none() {
                continue;
            }
            check_case(&case, &library);
            checked += 1;
        }
    }
    assert_eq!(checked, 58, "expected 58 level-1 program cases");
}

#[test]
fn streaming_finish_evaluates_like_batch() {
    let library = fixture_library();
    for case in support::cases("streaming") {
        let Some(chunks) = case.chunks() else {
            continue;
        };
        let joined = chunks.concat();
        let batch = parse_with_options(&joined, &options());
        let (batch_output, _) = evaluate(&library, &batch);

        let mut parser = StreamParser::with_options(ParseOptions {
            root_component: Some("Stack".to_owned()),
            streaming: true,
        });
        for chunk in &chunks {
            parser.push(chunk);
        }
        let streamed = parser.finish().clone();
        let (streamed_output, _) = evaluate(&library, &streamed);

        assert_eq!(
            streamed_output.root, batch_output.root,
            "streaming/{} root differs after finish",
            case.name
        );
        assert_eq!(
            streamed_output
                .errors
                .iter()
                .map(|error| error.code)
                .collect::<Vec<_>>(),
            batch_output
                .errors
                .iter()
                .map(|error| error.code)
                .collect::<Vec<_>>(),
            "streaming/{} errors differ after finish",
            case.name
        );
        assert_eq!(
            streamed_output.unresolved, batch_output.unresolved,
            "streaming/{} unresolved differs after finish",
            case.name
        );
    }
}

// ----------------------------------------------------------------------
// A test-local edit merge: replace/append/delete, then reachability GC.
// The production merge lives in `merge.rs`; this keeps the conformance
// runner independent while that module is owned elsewhere.
// ----------------------------------------------------------------------

fn split_statements(text: &str) -> Vec<(String, String)> {
    let mut statements: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        match statement_head(line) {
            Some((name, body)) => statements.push((name, body)),
            None => {
                if let Some(last) = statements.last_mut() {
                    last.1.push('\n');
                    last.1.push_str(line);
                }
            }
        }
    }
    statements
}

fn statement_head(line: &str) -> Option<(String, String)> {
    if line.is_empty() || line.starts_with(char::is_whitespace) {
        return None;
    }
    let equals = line.find('=')?;
    if line[equals + 1..].starts_with('=') {
        return None;
    }
    let name = line[..equals].trim();
    if name.is_empty() {
        return None;
    }
    if !name
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '_' || character == '$')
    {
        return None;
    }
    let first = name.chars().next()?;
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return None;
    }
    Some((name.to_owned(), line[equals + 1..].trim().to_owned()))
}

fn merge_program(input: &str, patch: &str) -> (String, Vec<String>) {
    let patch = fenced_content(patch);
    let mut statements = split_statements(input);
    for (name, body) in split_statements(&patch) {
        if let Some(position) = statements.iter().position(|(key, _)| key == &name) {
            if body.trim() == "null" {
                statements.remove(position);
            } else {
                statements[position].1 = body;
            }
        } else if body.trim() != "null" {
            statements.push((name, body));
        }
    }

    if statements.iter().any(|(name, _)| name == "root") {
        let names: HashSet<String> = statements.iter().map(|(name, _)| name.clone()).collect();
        let mut roots = BTreeSet::new();
        roots.insert("root".to_owned());
        let mut keep = BTreeSet::new();
        while let Some(current) = roots.pop_first() {
            if !keep.insert(current.clone()) {
                continue;
            }
            let Some((_, body)) = statements.iter().find(|(name, _)| name == &current) else {
                continue;
            };
            for reference in references(body) {
                if names.contains(&reference) && !keep.contains(&reference) {
                    roots.insert(reference);
                }
            }
        }
        statements.retain(|(name, _)| name.starts_with('$') || keep.contains(name));
    }

    let names = statements.iter().map(|(name, _)| name.clone()).collect();
    let text = statements
        .iter()
        .map(|(name, body)| format!("{name} = {body}"))
        .collect::<Vec<_>>()
        .join("\n");
    (text, names)
}

fn fenced_content(patch: &str) -> String {
    let marker = "```openui";
    let Some(start) = patch.find(marker) else {
        return patch.to_owned();
    };
    let rest = patch[start + marker.len()..].trim_start_matches('\n');
    match rest.find("```") {
        Some(end) => rest[..end].to_owned(),
        None => rest.to_owned(),
    }
}

fn references(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut previous = '\0';
    for character in body.chars() {
        if character.is_ascii_alphanumeric() || character == '_' {
            current.push(character);
        } else {
            if !current.is_empty() && previous != '$' && previous != '@' {
                out.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
        previous = character;
    }
    if !current.is_empty() && previous != '$' && previous != '@' {
        out.push(current);
    }
    out
}

#[allow(dead_code)]
fn fixture_path(area: &str, name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/1.0")
        .join(area)
        .join(name)
}

#[allow(dead_code)]
fn arc_value(value: Value) -> Arc<Value> {
    Arc::new(value)
}

// ----------------------------------------------------------------------
// Focused evaluator unit tests (no fixtures for these behaviours).
// ----------------------------------------------------------------------

fn program_for(library: &Library, text: &str) -> ParseResult {
    let _ = library;
    parse_with_options(text, &options())
}

fn child_elements(root: &openui_gpui_core::types::ElementNode) -> Vec<Value> {
    root.props
        .get("children")
        .and_then(Value::as_array)
        .map(<[Value]>::to_vec)
        .unwrap_or_default()
}

#[test]
fn bindable_props_become_bindings_and_writes_evaluate() {
    let library = fixture_library();
    let text =
        "$name = \"x\"\nroot = Stack([i, t])\ni = Input(\"i\", \"P\", $name)\nt = Text($name)\n";
    let program = program_for(&library, text);
    let (output, state) = evaluate(&library, &program);
    assert!(output.errors.is_empty(), "{:?}", output.errors);
    let root = output.root.expect("root");
    let children = child_elements(&root);
    let input = child_elements(&root).first().cloned().expect("input");
    let Value::Element(input) = input else {
        panic!("input is an element");
    };
    assert_eq!(input.type_name.as_ref(), "Input");
    let binding = input
        .props
        .get("value")
        .and_then(Value::as_binding)
        .expect("binding");
    assert_eq!(binding.target.as_ref(), "$name");
    assert!(matches!(binding.expression.as_ref(), Expr::StateRef(name) if name == "$value"));

    let Value::Element(text_element) = &children[1] else {
        panic!("text element");
    };
    assert_eq!(text_element.props.get("text"), Some(&Value::string("x")));

    let host: &HostFunction<'_> = &host_upper;
    let mut evaluator = Evaluator::new(&library, &program)
        .with_state(&state)
        .with_host_function(host);
    assert_eq!(
        evaluator.evaluate_binding_write(binding, Value::string("late")),
        Value::string("late")
    );
    assert_eq!(
        evaluator.evaluate_binding_write(binding, Value::Null),
        Value::Undefined
    );
}

#[test]
fn unknown_function_is_null_and_reported_once() {
    let library = fixture_library();
    let text = "root = Stack([t])\nt = Text(@Nope(1) == null ? \"null\" : \"x\")\n";
    let program = program_for(&library, text);
    let (output, _) = evaluate(&library, &program);
    let root = output.root.expect("root");
    let children = child_elements(&root);
    let Value::Element(text_element) = &children[0] else {
        panic!("text element");
    };
    assert_eq!(text_element.props.get("text"), Some(&Value::string("null")));
    let unknown: Vec<_> = output
        .errors
        .iter()
        .filter(|error| error.code == openui_gpui_core::OpenUiErrorCode::UnknownFunction)
        .collect();
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0].statement_id.as_deref(), Some("t"));
}

#[test]
fn reference_cycles_cut_the_closing_reference() {
    let library = fixture_library();
    let text = "root = Stack([a])\na = Card(\"A\", [b])\nb = Card(\"B\", [a])\n";
    let program = program_for(&library, text);
    let (output, _) = evaluate(&library, &program);
    assert!(output.errors.is_empty(), "{:?}", output.errors);
    assert_eq!(output.unresolved, BTreeSet::from(["a".to_owned()]));
    let root = output.root.expect("root");
    let children = child_elements(&root);
    let Value::Element(a) = &children[0] else {
        panic!("card a");
    };
    assert_eq!(a.type_name.as_ref(), "Card");
    let a_children = a
        .props
        .get("children")
        .and_then(Value::as_array)
        .expect("a children");
    let Value::Element(b) = &a_children[0] else {
        panic!("card b");
    };
    let b_children = b
        .props
        .get("children")
        .and_then(Value::as_array)
        .expect("b children");
    assert!(b_children.is_empty(), "the cycle-closing card is omitted");
}

#[test]
fn each_expands_and_captures_the_loop_item() {
    let library = fixture_library();
    let text = concat!(
        "$sel = 0\n",
        "items = [{id: 1, name: \"one\"}, {id: 2, name: \"two\"}]\n",
        "root = Stack(@Each(items, row, Text(row.name)))\n",
    );
    let program = program_for(&library, text);
    let (output, _state) = evaluate(&library, &program);
    assert!(output.errors.is_empty(), "{:?}", output.errors);
    let root = output.root.expect("root");
    let children = child_elements(&root);
    assert_eq!(children.len(), 2);
    let mut texts = Vec::new();
    for child in &children {
        let Value::Element(element) = child else {
            panic!("each item is an element");
        };
        assert_eq!(element.type_name.as_ref(), "Text");
        texts.push(element.props.get("text").cloned().unwrap_or(Value::Null));
    }
    assert_eq!(texts, vec![Value::string("one"), Value::string("two")]);

    // A deferred @Set keeps the loop item, not a structural copy.
    let text = concat!(
        "$sel = 0\n",
        "items = [{id: 1}]\n",
        "root = Stack(@Each(items, row, Button(\"B\", @Set($sel, row.id))))\n",
    );
    let program = program_for(&library, text);
    let (output, state) = evaluate(&library, &program);
    assert!(output.errors.is_empty(), "{:?}", output.errors);
    let root = output.root.expect("root");
    let children = child_elements(&root);
    let Value::Element(button) = &children[0] else {
        panic!("button element");
    };
    let plan = button
        .props
        .get("action")
        .and_then(Value::as_plan)
        .expect("action plan");
    let openui_gpui_core::types::ActionStep::Set { value, .. } = &plan.steps[0] else {
        panic!("set step");
    };
    assert!(
        matches!(value.as_ref(), Expr::Cached(_)),
        "the loop item is captured as a value"
    );
    let host: &HostFunction<'_> = &host_upper;
    let mut evaluator = Evaluator::new(&library, &program)
        .with_state(&state)
        .with_host_function(host);
    assert_eq!(evaluator.evaluate_expr(value), Value::Number(1.0));
}

#[test]
fn state_defaults_use_earlier_values_builtins_and_auto_declare() {
    let library = fixture_library();
    let text = concat!(
        "$a = 2\n",
        "$b = $a + 1\n",
        "$count = @Count([1, 2, 3])\n",
        "$fn = @Upper(\"x\")\n",
        "root = Stack([Text($unused)])\n",
    );
    let program = program_for(&library, text);
    let mut evaluator = Evaluator::new(&library, &program);
    let defaults = evaluator.evaluate_state_defaults();
    assert_eq!(defaults.get("$a"), Some(&Value::Number(2.0)));
    assert_eq!(defaults.get("$b"), Some(&Value::Number(3.0)));
    assert_eq!(defaults.get("$count"), Some(&Value::Number(3.0)));
    assert_eq!(defaults.get("$fn"), Some(&Value::Null));
    assert_eq!(defaults.get("$unused"), Some(&Value::Null));
}

#[test]
fn query_and_mutation_calls_expose_evaluated_arguments() {
    let library = fixture_library();
    let text = concat!(
        "$status = \"open\"\n",
        "q = Query(\"listTickets\", {status: $status}, {rows: []}, 5)\n",
        "m = Mutation(\"createTicket\", {title: \"Bug\"})\n",
        "root = Stack([])\n",
    );
    let program = program_for(&library, text);
    let mut evaluator = Evaluator::new(&library, &program);
    let defaults = evaluator.evaluate_state_defaults();
    let mut evaluator = evaluator.with_state(&defaults);
    let query = evaluator.evaluate_query_call("q").expect("query");
    assert_eq!(query.tool, "listTickets");
    assert_eq!(
        query.args,
        Value::object(indexmap::indexmap! {
            "status".to_owned() => Value::string("open"),
        })
    );
    assert_eq!(
        query.defaults,
        Value::object(indexmap::indexmap! {
            "rows".to_owned() => Value::array(Vec::new()),
        })
    );
    assert_eq!(query.refresh, Some(5.0));
    let mutation = evaluator.evaluate_mutation_call("m").expect("mutation");
    assert_eq!(mutation.tool, "createTicket");
    assert_eq!(
        mutation.args,
        Value::object(indexmap::indexmap! {
            "title".to_owned() => Value::string("Bug"),
        })
    );
}
