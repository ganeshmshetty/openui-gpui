//! Spec-surface tests for documented language behaviour that the vendored 1.0
//! fixtures do not exercise.
//!
//! Every assertion below cites the rule in a comment; nothing here depends on
//! parser internals.

mod support;

use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;

use openui_gpui_core::OpenUiErrorCode;
use openui_gpui_core::eval::{EvalOutput, Evaluator, HostFunction, MAX_RENDERED_NODES};
use openui_gpui_core::library::Library;
use openui_gpui_core::merge::merge_statements;
use openui_gpui_core::message::{
    BuildMessageInput, MessageContext, ParseMessageOptions, build_message, parse_message,
};
use openui_gpui_core::ordered::OrderedJson;
use openui_gpui_core::parse::{MESSAGE_BYTES, ParseOptions, ParseResult, parse_with_options};
use openui_gpui_core::prompt::{PromptOptions, generate_system_prompt};
use openui_gpui_core::runtime::{ActionContext, Effect, OpenUiEvent, Runtime};
use openui_gpui_core::serialize::serialize_tree;
use openui_gpui_core::syntax::NESTING_LIMIT;
use openui_gpui_core::types::{ActionStep, ElementNode, Value};

fn library() -> Library {
    Library::from_ordered_json(&support::library_json()).expect("fixture library")
}

fn library_arc() -> Arc<Library> {
    Arc::new(library())
}

fn options() -> ParseOptions {
    ParseOptions {
        root_component: Some("Stack".to_owned()),
        streaming: false,
    }
}

fn parse_program(text: &str) -> ParseResult {
    parse_with_options(text, &options())
}

fn host_upper(name: &str, args: &IndexMap<String, Value>) -> Result<Value, String> {
    match name {
        "Upper" => {
            let text = args.get("text").and_then(Value::as_str).unwrap_or_default();
            if text == "boom" {
                Err("uppercase failed".to_owned())
            } else {
                Ok(Value::string(text.to_uppercase()))
            }
        }
        other => Err(format!("no implementation for @{other}")),
    }
}

fn evaluate(library: &Library, program: &ParseResult) -> (EvalOutput, IndexMap<String, Value>) {
    let mut defaults = Evaluator::new(library, program);
    let state = defaults.evaluate_state_defaults();
    let host: &HostFunction<'_> = &host_upper;
    let mut evaluator = Evaluator::new(library, program)
        .with_state(&state)
        .with_host_function(host);
    (evaluator.evaluate_entry(), state)
}

fn child_elements(root: &ElementNode) -> Vec<Value> {
    root.props
        .get("children")
        .and_then(Value::as_array)
        .map(<[Value]>::to_vec)
        .unwrap_or_default()
}

fn text_of(value: &Value) -> Option<String> {
    value
        .as_element()
        .and_then(|element| element.props.get("text"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn fetches(effects: &[Effect]) -> Vec<(String, Value)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Fetch { query, args, .. } => Some((query.to_string(), args.clone())),
            _ => None,
        })
        .collect()
}

fn events(effects: &[Effect]) -> Vec<OpenUiEvent> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Event(event) => Some(event.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn multiline_ternaries_are_one_statement_in_both_layouts() {
    // language.md 1.4 rule 3: a ternary stays open from `?` to the first
    // complete operand after `:`; the next line may also start with `?`.
    let text = concat!(
        "$count = 2\n",
        "one = $count > 0\n",
        "  ? \"one\"\n",
        "  : \"zero\"\n",
        "two = $count > 0\n",
        "? \"two\"\n",
        ": \"zero\"\n",
        "root = Stack([Text(one), Text(two)])\n",
    );
    let library = library();
    let program = parse_program(text);
    assert!(program.meta.errors.is_empty(), "{:?}", program.meta.errors);
    assert_eq!(program.statements.len(), 4, "ternaries must not split");

    let (output, _) = evaluate(&library, &program);
    assert!(output.errors.is_empty(), "{:?}", output.errors);
    let root = output.root.expect("root");
    let children = child_elements(&root);
    let texts: Vec<_> = children.iter().filter_map(text_of).collect();
    assert_eq!(texts, ["one", "two"]);
}

#[test]
fn fences_extract_the_program_and_ignore_prose_and_helper_blocks() {
    // language.md 1.2: join blocks whose first code line starts a statement,
    // skip `openui-js`, ignore outside prose, and allow code on the opener.
    let library = library();
    let response = concat!(
        "Here is the page (inline ```code``` is not a fence):\n",
        "\n",
        "```openui-js\n",
        "console.log(\"not the program\");\n",
        "```\n",
        "\n",
        "```openui root = Stack([title])\n",
        "title = Text(\"Hi\")\n",
        "```\n",
        "\n",
        "Anything after this is chat.\n",
    );
    let program = parse_program(response);
    assert!(program.meta.errors.is_empty(), "{:?}", program.meta.errors);
    let (output, _) = evaluate(&library, &program);
    let root = output.root.expect("root");
    let children = child_elements(&root);
    assert_eq!(children.len(), 1);
    assert_eq!(text_of(&children[0]).as_deref(), Some("Hi"));

    // When the only fence is a helper block (no statement on its first code
    // line), statements outside the fence are the program.
    let response = concat!(
        "```js\n",
        "console.log(1);\n",
        "```\n",
        "root = Stack([title])\n",
        "title = Text(\"Outside\")\n",
    );
    let program = parse_program(response);
    let (output, _) = evaluate(&library, &program);
    let root = output.root.expect("root");
    assert_eq!(
        text_of(&child_elements(&root)[0]).as_deref(),
        Some("Outside")
    );
}

#[test]
fn each_shadows_and_scopes_the_loop_variable() {
    // language.md 3.5: the loop variable exists only inside the template and
    // shadows a statement of the same name; a nested @Each shadows the outer
    // variable. There is no index variable.
    let text = concat!(
        "item = \"statement\"\n",
        "rows = [{name: \"a\"}, {name: \"b\"}]\n",
        "root = Stack([list, fallback])\n",
        "list = Stack(@Each(rows, item, Stack([Text(item.name), ",
        "Stack(@Each([{name: \"inner\"}], item, Text(item.name))), ",
        "Stack(@Each([1], cell, Text(item.name)))])))\n",
        "fallback = Text(item)\n",
    );
    let library = library();
    let program = parse_program(text);
    assert!(program.meta.errors.is_empty(), "{:?}", program.meta.errors);
    let (output, _) = evaluate(&library, &program);
    assert!(output.errors.is_empty(), "{:?}", output.errors);

    let root = output.root.expect("root");
    let children = child_elements(&root);
    let list = children[0].as_element().expect("list element");
    let rows: Vec<_> = child_elements(list)
        .iter()
        .map(|value| value.as_element().expect("row element").clone())
        .collect();
    assert_eq!(rows.len(), 2);
    for (row, name) in rows.iter().zip(["a", "b"]) {
        let cells = child_elements(row);
        assert_eq!(
            text_of(&cells[0]).as_deref(),
            Some(name),
            "outer loop variable"
        );
        let inner = cells[1].as_element().expect("nested each stack");
        assert_eq!(text_of(&child_elements(inner)[0]).as_deref(), Some("inner"));
        // A differently named nested loop leaves the outer item visible.
        let other = cells[2].as_element().expect("second nested each stack");
        assert_eq!(text_of(&child_elements(other)[0]).as_deref(), Some(name));
    }
    assert_eq!(text_of(&children[1]).as_deref(), Some("statement"));

    // A non-array gives [] (language.md 3.5).
    let program = parse_program("root = Stack(@Each(\"not an array\", item, Text(item)))\n");
    let (output, _) = evaluate(&library, &program);
    let root = output.root.expect("root");
    assert!(child_elements(&root).is_empty());
}

#[test]
fn custom_functions_coerce_and_report_runtime_errors() {
    // language.md 3.6: positional args, unknown-function null, a throwing
    // implementation reports runtime-error and evaluates to null; a required
    // argument that is null at call time evaluates to null with no error.
    let text = concat!(
        "root = Stack([a, b, c, d])\n",
        "a = Text(@Upper(\"hi\"))\n",
        "b = Text(@Upper(\"boom\") == null ? \"failed\" : \"ok\")\n",
        "c = Text(@Upper($unset) == null ? \"unset\" : \"value\")\n",
        "d = Text(@Nope(1) == null ? \"unknown\" : \"value\")\n",
    );
    let library = library();
    let program = parse_program(text);
    assert!(program.meta.errors.is_empty(), "{:?}", program.meta.errors);
    let (output, _) = evaluate(&library, &program);
    let root = output.root.expect("root");
    let texts: Vec<_> = child_elements(&root).iter().filter_map(text_of).collect();
    assert_eq!(texts, ["HI", "failed", "unset", "unknown"]);

    let runtime_errors: Vec<_> = output
        .errors
        .iter()
        .filter(|error| error.code == OpenUiErrorCode::RuntimeError)
        .collect();
    assert_eq!(
        runtime_errors.len(),
        1,
        "only the throwing call: {runtime_errors:?}"
    );
    let unknown: Vec<_> = output
        .errors
        .iter()
        .filter(|error| error.code == OpenUiErrorCode::UnknownFunction)
        .collect();
    assert_eq!(unknown.len(), 1);
    assert!(
        !output
            .errors
            .iter()
            .any(|error| error.statement_id.as_deref() == Some("c")),
        "a null required runtime argument is not an error"
    );
}

#[test]
fn custom_actions_in_a_restricted_slot_emit_named_events() {
    // language.md 6.3: a custom action sends `type` = name, `params` keyed by
    // the action's param names, and an empty humanFriendlyMessage. The
    // `Button.share` slot is the library's restricted action slot.
    let source = concat!(
        "$text = \"hello\"\n",
        "root = Stack([copy])\n",
        "copy = Button(\"Copy\", null, null, @CopyToClipboard($text))\n",
    );
    let mut runtime = Runtime::new(library_arc());
    let update = runtime.set_source(source, false);
    let _ = runtime.take_effects();
    let tree = update.tree.expect("tree");
    let button = child_elements(&tree)[0]
        .as_element()
        .expect("button")
        .clone();
    let plan = button
        .props
        .get("share")
        .and_then(Value::as_plan)
        .expect("share action plan");
    assert_eq!(plan.steps.len(), 1);
    let ActionStep::CustomAction { name, params } = &plan.steps[0] else {
        panic!("custom action step");
    };
    assert_eq!(name.as_ref(), "CopyToClipboard");
    assert_eq!(params.get("text"), Some(&Value::string("hello")));

    let sent = events(&runtime.run_action(plan, ActionContext::new()));
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].event_type.as_ref(), "CopyToClipboard");
    assert_eq!(sent[0].params.get("text"), Some(&Value::string("hello")));
    assert_eq!(sent[0].human_friendly_message, "");
}

#[test]
fn dependent_queries_wait_for_their_dependency_result() {
    // language.md 6.1: a query that reads another query's result waits for it,
    // then runs with that result in its arguments.
    let mut runtime = Runtime::new(library_arc());
    runtime.set_source(
        "root = Stack([])\na = Query(\"ta\", {}, {id: 0})\nb = Query(\"tb\", {id: a.id}, null)",
        false,
    );
    let first = fetches(&runtime.take_effects());
    assert_eq!(first.len(), 1, "only the independent query runs: {first:?}");
    assert_eq!(first[0].0, "a");

    let mut result = IndexMap::new();
    result.insert("id".to_owned(), Value::Number(7.0));
    let _ = runtime.deliver_query(Arc::from("a"), Ok(Value::object(result)));
    let second = fetches(&runtime.take_effects());
    assert_eq!(second.len(), 1, "the dependent query starts: {second:?}");
    assert_eq!(second[0].0, "b");
    assert_eq!(
        second[0].1.to_json().to_json_string(),
        "{\"id\":7}",
        "the dependency result is the dependent query's argument"
    );
}

#[test]
fn refresh_intervals_emit_a_wake_and_wake_fetches_again() {
    // language.md 6.1: the optional fourth Query argument runs it again on a
    // timer. The host receives a Wake effect and calls `wake` when it fires.
    let mut runtime = Runtime::new(library_arc());
    runtime.set_source("root = Stack([])\nq = Query(\"poll\", {}, null, 5)", false);
    let effects = runtime.take_effects();
    assert_eq!(fetches(&effects).len(), 1, "initial fetch: {effects:?}");
    let wake = effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Wake { query, after } if query.as_ref() == "q" => Some(*after),
            _ => None,
        })
        .expect("refresh wake");
    assert_eq!(wake, Duration::from_secs(5));

    // A refresh while the initial fetch is still in flight is coalesced into
    // a refetch, so settle the first result before waking the timer.
    let _ = runtime.deliver_query(Arc::from("q"), Ok(Value::object(IndexMap::new())));
    let _ = runtime.take_effects();
    let _ = runtime.wake(Arc::from("q"));
    assert_eq!(fetches(&runtime.take_effects()).len(), 1);
}

#[test]
fn alias_hidden_query_dependencies_wait_for_their_source() {
    // parser.ts materializes query arguments before collecting reads: an
    // alias can hide a query reference that the raw statement does not show.
    let mut runtime = Runtime::new(library_arc());
    runtime.set_source(
        "root = Stack([])\na = Query(\"ta\", {}, {id: 0})\nx = a.id\nb = Query(\"tb\", {id: x}, null)",
        false,
    );
    let first = fetches(&runtime.take_effects());
    assert_eq!(first.len(), 1, "only a runs first: {first:?}");
    assert_eq!(first[0].0, "a");

    let mut result = IndexMap::new();
    result.insert("id".to_owned(), Value::Number(7.0));
    let _ = runtime.deliver_query(Arc::from("a"), Ok(Value::object(result)));
    let second = fetches(&runtime.take_effects());
    assert_eq!(second.len(), 1, "b starts after a delivers: {second:?}");
    assert_eq!(second[0].0, "b");
    assert_eq!(second[0].1.to_json().to_json_string(), "{\"id\":7}");
}

#[test]
fn alias_hidden_query_cycles_are_reported() {
    let mut runtime = Runtime::new(library_arc());
    runtime.set_source(
        "root = Stack([])\nx = b.id\ny = a.id\na = Query(\"ta\", {x: x}, null)\nb = Query(\"tb\", {y: y}, null)",
        false,
    );
    assert!(fetches(&runtime.take_effects()).is_empty());
    assert!(
        runtime
            .update()
            .errors
            .iter()
            .any(|error| error.code == OpenUiErrorCode::QueryCycle)
    );
}

#[test]
fn polling_queries_rearm_the_wake_after_every_result() {
    // language.md 6.1: the refresh interval keeps running. Each settled fetch
    // queues the next Wake, but only after the host's live timer has fired.
    let mut runtime = Runtime::new(library_arc());
    runtime.set_source("root = Stack([])\nq = Query(\"poll\", {}, null, 5)", false);

    let effects = runtime.take_effects();
    assert_eq!(fetches(&effects).len(), 1, "initial fetch: {effects:?}");
    let wake = |effects: &[Effect]| {
        effects.iter().find_map(|effect| match effect {
            Effect::Wake { query, after } if query.as_ref() == "q" => Some(*after),
            _ => None,
        })
    };
    assert_eq!(wake(&effects), Some(Duration::from_secs(5)));

    // The initial fetch settles while the timer is still live: no second timer.
    let _ = runtime.deliver_query(Arc::from("q"), Ok(Value::object(IndexMap::new())));
    assert_eq!(
        wake(&runtime.take_effects()),
        None,
        "the live timer already covers the next refresh"
    );

    // The host timer fires: wake fetches again and no new timer is queued yet.
    let _ = runtime.wake(Arc::from("q"));
    let fetch = runtime.take_effects();
    assert_eq!(fetches(&fetch).len(), 1, "wake fetches: {fetch:?}");
    assert_eq!(wake(&fetch), None, "no wake while in flight: {fetch:?}");

    let _ = runtime.deliver_query(Arc::from("q"), Ok(Value::object(IndexMap::new())));
    let after_first = runtime.take_effects();
    assert_eq!(
        wake(&after_first),
        Some(Duration::from_secs(5)),
        "first cycle re-arms: {after_first:?}"
    );

    let _ = runtime.wake(Arc::from("q"));
    let _ = runtime.take_effects();
    let _ = runtime.deliver_query(Arc::from("q"), Ok(Value::object(IndexMap::new())));
    let after_second = runtime.take_effects();
    assert_eq!(
        wake(&after_second),
        Some(Duration::from_secs(5)),
        "second cycle re-arms: {after_second:?}"
    );
}

#[test]
fn polling_host_loop_keeps_one_timer_per_interval() {
    // A deliver that lands while the initial timer is still live must not arm
    // a second timer. Fire every live timer once per interval: two intervals
    // produce exactly two fetches and one live timer at all times.
    let mut runtime = Runtime::new(library_arc());
    runtime.set_source("root = Stack([])\nq = Query(\"poll\", {}, null, 5)", false);

    let effects = runtime.take_effects();
    assert_eq!(fetches(&effects).len(), 1, "initial fetch: {effects:?}");
    let count_wakes = |effects: &[Effect]| {
        effects
            .iter()
            .filter(|effect| matches!(effect, Effect::Wake { query, .. } if query.as_ref() == "q"))
            .count()
    };
    let mut pending = count_wakes(&effects);
    assert_eq!(pending, 1, "initial timer");

    // The initial fetch settles before that timer fires.
    let _ = runtime.deliver_query(Arc::from("q"), Ok(Value::object(IndexMap::new())));
    pending += count_wakes(&runtime.take_effects());
    assert_eq!(pending, 1, "settling must not add a second live timer");

    let mut total_fetches = 0;
    for interval in 0..2 {
        let firing = pending;
        pending = 0;
        for _ in 0..firing {
            let _ = runtime.wake(Arc::from("q"));
            let effects = runtime.take_effects();
            let fetch_count = fetches(&effects).len();
            assert_eq!(fetch_count, 1, "interval {interval}: {effects:?}");
            total_fetches += fetch_count;

            let _ = runtime.deliver_query(Arc::from("q"), Ok(Value::object(IndexMap::new())));
            pending += count_wakes(&runtime.take_effects());
        }
        assert_eq!(pending, 1, "interval {interval}: exactly one live timer");
    }
    assert_eq!(total_fetches, 2, "one fetch per interval");
}

#[test]
fn edit_merge_honors_multiline_ternary_boundaries() {
    // language.md 7: the merge reads both texts with the same statement
    // boundaries as the parser, including a ternary that spans lines.
    let current = concat!(
        "$dark = false\n",
        "root = Stack([page])\n",
        "page = Text(\"light\")\n",
    );
    let patch = concat!(
        "page = $dark\n",
        "  ? darkPage\n",
        "  : lightPage\n",
        "darkPage = Text(\"dark\")\n",
        "lightPage = Text(\"light\")\n",
    );
    let merged = merge_statements(current, patch);
    assert_eq!(
        merged.statements,
        ["$dark", "root", "page", "darkPage", "lightPage"]
    );
    let program = parse_program(&merged.text);
    assert!(
        !program
            .meta
            .errors
            .iter()
            .any(|error| error.code == OpenUiErrorCode::ParseFailed),
        "{:?}\n{}",
        program.meta.errors,
        merged.text
    );
    let library = library();
    let (output, _) = evaluate(&library, &program);
    let root = output.root.expect("root");
    let page = &child_elements(&root)[0];
    assert!(page.as_element().is_some(), "page component");
    assert_eq!(text_of(page).as_deref(), Some("light"));
}

#[test]
fn message_protocol_round_trips_and_holds_partial_markers() {
    // prompt.md 7: marker lines wrap stored messages; readers keep the last
    // content section, decode attributes, keep context out of content, and
    // hold back a partial marker line while streaming.
    let attributes = IndexMap::from([("library".to_owned(), "support@1.2.0".to_owned())]);
    let context = MessageContext::Json(
        OrderedJson::parse("{\"formState\":{\"note\":\"rush\"}}").expect("context json"),
    );
    let message = build_message(BuildMessageInput {
        content: "root = Stack([])",
        context: Some(&context),
        attributes: &attributes,
        end: true,
    });
    let parsed = parse_message(&message, ParseMessageOptions::default());
    assert_eq!(parsed.content, "root = Stack([])");
    assert_eq!(
        parsed.attributes.get("library").map(String::as_str),
        Some("support@1.2.0")
    );
    assert_eq!(parsed.context, Some(context));
    assert!(parsed.end);
    assert!(
        !parsed.content.contains("]]>openui:"),
        "markers are not content"
    );

    let raw = "]]>openui:content\nroot = Stack([a])\n]]>openui:context\n{}\n]]>openui:content\nroot = Stack([b])\n]]>openui:end";
    let parsed = parse_message(raw, ParseMessageOptions::default());
    assert_eq!(parsed.content, "root = Stack([b])", "last content wins");
    assert_eq!(parsed.context, None, "earlier context is ignored");
    assert!(parsed.end);

    let partial = parse_message(
        "root = Stack([])\n]]>openui:con",
        ParseMessageOptions { streaming: true },
    );
    assert_eq!(partial.content, "root = Stack([])");
    assert!(!partial.content.contains("]]>"));
}

#[test]
fn inline_mode_prompt_and_text_only_responses() {
    // prompt.md 4.2: inline mode teaches prose plus fenced code; a question is
    // answered with text only. language.md 8.2: text with no statements is
    // `parse-failed`, so the host can keep the previous dashboard.
    let library = library();
    let inline = generate_system_prompt(&library, &PromptOptions::default().with_inline_mode(true));
    assert!(inline.contains("## Inline Mode"));
    assert!(inline.contains("Wrap openui-lang code in triple-backtick fences"));
    assert!(inline.contains("Text outside fences is shown as chat."));
    let default_prompt = generate_system_prompt(&library, &PromptOptions::default());
    assert!(!default_prompt.contains("## Inline Mode"));

    let answer = "The chart shows a steady increase over the last quarter.";
    let program = parse_program(answer);
    assert!(program.statements.is_empty());
    assert!(
        program
            .meta
            .errors
            .iter()
            .any(|error| error.code == OpenUiErrorCode::ParseFailed),
        "text-only answer is not a program: {:?}",
        program.meta.errors
    );
}

#[test]
fn serialization_round_trips_a_rendered_tree() {
    // language.md 9.2: the entry comes first, other named components follow
    // children-before-parents, and host state declarations come last. The
    // serialized text parses back to an equal tree.
    let text = concat!(
        "$query = \"\"\n",
        "root = Stack([header, card], \"column\")\n",
        "header = Text(\"Title\", \"heading\")\n",
        "input = Input(\"q\", \"Search\", $query)\n",
        "card = Card(\"Details\", [input, Text(\"Body\", \"body\"), Tag(\"new\", \"green\")])\n",
    );
    let library = library();
    let program = parse_program(text);
    let (output, state) = evaluate(&library, &program);
    assert!(output.errors.is_empty(), "{:?}", output.errors);
    let root = output.root.expect("root");

    let state_pairs: Vec<(String, Value)> = state
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let serialized = serialize_tree(&root, &library, &state_pairs);
    assert!(
        serialized.starts_with("root = Stack([header, card], \"column\")"),
        "{serialized}"
    );
    assert!(serialized.contains("\nheader = Text(\"Title\", \"heading\")"));
    let state_at = serialized.rfind("\n$query = ").expect("state line");
    let last_component = serialized.rfind("\ncard = ").expect("component line");
    assert!(state_at > last_component, "state comes after components");

    let reparsed = parse_program(&serialized);
    assert!(
        reparsed.meta.errors.is_empty(),
        "serialized text parses: {:?}\n{serialized}",
        reparsed.meta.errors
    );
    let (rebuilt, _) = evaluate(&library, &reparsed);
    assert_eq!(rebuilt.root.expect("rebuilt root"), root);
}

#[test]
fn input_and_node_limits_report_size_limit() {
    // Native guardrail: input is capped at 1 MiB and evaluation at 10,000
    // rendered entries.
    let oversized = format!("root = Stack([])\n{}", "x".repeat(MESSAGE_BYTES));
    let program = parse_program(&oversized);
    assert!(
        program
            .meta
            .errors
            .iter()
            .any(|error| error.code == OpenUiErrorCode::SizeLimit),
        "1 MiB cap: {:?}",
        program.meta.errors
    );

    let count = MAX_RENDERED_NODES + 1;
    let mut text = String::from("$x = \"v\"\nroot = Stack([");
    for index in 0..count {
        if index > 0 {
            text.push_str(", ");
        }
        text.push_str(&format!("t{index}"));
    }
    text.push_str("])\n");
    for index in 0..count {
        text.push_str(&format!("t{index} = Text($x)\n"));
    }
    let library = library();
    let program = parse_program(&text);
    let (output, _) = evaluate(&library, &program);
    assert!(output.rendered_nodes > MAX_RENDERED_NODES);
    assert!(
        output
            .errors
            .iter()
            .any(|error| error.code == OpenUiErrorCode::SizeLimit),
        "node cap: {:?}",
        output.errors.iter().map(|e| e.code).collect::<Vec<_>>()
    );
}

#[test]
fn nesting_depth_limit_is_a_diagnostic_not_a_panic() {
    // Native guardrail: expressions deeper than 128 report `depth-limit` for
    // the statement and still parse the rest of the program.
    let nested = format!(
        "{}{}",
        "[".repeat(NESTING_LIMIT + 2),
        "]".repeat(NESTING_LIMIT + 2)
    );
    let text = format!("root = Stack([])\nx = {nested}\n");
    let program = parse_program(&text);
    let depth: Vec<_> = program
        .meta
        .errors
        .iter()
        .filter(|error| error.code == OpenUiErrorCode::DepthLimit)
        .collect();
    assert_eq!(depth.len(), 1, "{:?}", program.meta.errors);
    assert_eq!(depth[0].statement_id.as_deref(), Some("x"));
    assert_eq!(program.entry.statement_id.as_deref(), Some("root"));
}
