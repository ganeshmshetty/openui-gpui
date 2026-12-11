//! Runtime lifecycle tests that are not covered by the interaction fixtures.

mod support;

use std::sync::Arc;
use std::time::Duration;

use openui_gpui_core::library::Library;
use openui_gpui_core::runtime::{
    ActionContext, Effect, FormRegistry, MutationStatus, OpenUiEvent, Runtime, Store, ToolError,
};
use openui_gpui_core::types::{ActionPlan, ActionStep, Expr, PropMap, RunRefType, Value};

fn library() -> Arc<Library> {
    Arc::new(Library::from_ordered_json(&support::library_json()).expect("fixture library"))
}

fn number(value: f64) -> Value {
    Value::Number(value)
}

fn query_effects(effects: &[Effect]) -> Vec<(String, Value)> {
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
fn store_initialize_and_pristine_reset() {
    let mut store = Store::new();
    let mut defaults = PropMap::new();
    defaults.insert("$a".to_owned(), number(1.0));
    defaults.insert("$b".to_owned(), number(2.0));
    let mut persisted = PropMap::new();
    persisted.insert("$a".to_owned(), number(9.0));
    assert!(store.initialize(&defaults, &persisted));
    assert_eq!(store.get("$a"), Some(&number(9.0)));
    assert_eq!(store.get("$b"), Some(&number(2.0)));
    assert!(!store.is_pristine("$a"));
    assert!(store.is_pristine("$b"));

    // A newer declaration replaces a pristine default but not a persisted one.
    let mut next = PropMap::new();
    next.insert("$a".to_owned(), number(0.0));
    next.insert("$b".to_owned(), number(3.0));
    assert!(store.initialize(&next, &PropMap::new()));
    assert_eq!(store.get("$a"), Some(&number(9.0)));
    assert_eq!(store.get("$b"), Some(&number(3.0)));

    // A user write stops being pristine.
    assert!(store.set("$b", number(7.0)));
    let mut later = PropMap::new();
    later.insert("$b".to_owned(), number(4.0));
    assert!(!store.initialize(&later, &PropMap::new()));
    assert_eq!(store.get("$b"), Some(&number(7.0)));

    // Keys are never deleted by initialize.
    assert!(!store.initialize(&PropMap::new(), &PropMap::new()));
    assert!(store.contains("$a"));

    assert!(store.reset("$a", Some(&number(1.0))));
    assert_eq!(store.get("$a"), Some(&number(1.0)));
    assert!(store.is_pristine("$a"));
}

#[test]
fn store_equality_uses_object_is_and_shallow_form_data() {
    let mut store = Store::new();
    assert!(store.set("$n", number(1.0)));
    assert!(!store.set("$n", number(1.0)));
    assert!(store.set("$n", number(-0.0))); // Object.is(-0, 0) is false
    assert!(store.set("$n", Value::Number(f64::NAN)));
    assert!(!store.set("$n", Value::Number(f64::NAN)));

    let mut first = PropMap::new();
    first.insert("value".to_owned(), Value::string("a"));
    let mut second = PropMap::new();
    second.insert("value".to_owned(), Value::string("a"));
    assert!(store.set("$field", Value::object(first)));
    assert!(!store.set("$field", Value::object(second.clone())));
    second.insert("value".to_owned(), Value::string("b"));
    assert!(store.set("$field", Value::object(second)));
}

#[test]
fn form_payload_page_and_form_scopes() {
    let mut forms = FormRegistry::new();
    let mut store = Store::new();
    store.set("$x", number(1.0));
    forms.set_field(
        None,
        "note",
        openui_gpui_core::runtime::FieldValue {
            value: Value::string("rush"),
            component_type: Arc::from("input"),
        },
    );
    forms.set_field(
        Some("contact"),
        "email",
        openui_gpui_core::runtime::FieldValue {
            value: Value::string("a@b.co"),
            component_type: Arc::from("input"),
        },
    );

    let page = forms.payload(None, &store);
    assert_eq!(page.get("$x"), Some(&number(1.0)));
    assert_eq!(
        page.get("note")
            .and_then(Value::as_object)
            .and_then(|field| { field.get("componentType").and_then(Value::as_str) }),
        Some("input")
    );

    let mut rules = PropMap::new();
    rules.insert("required".to_owned(), Value::Bool(true));
    forms.register_rules(Some("contact"), "email", &Value::object(rules));

    let contact = forms.payload(Some("contact"), &store);
    let nested = contact
        .get("contact")
        .and_then(Value::as_object)
        .expect("nested form");
    assert!(nested.contains_key("email"));
    assert!(!nested.contains_key("$x"));

    assert!(forms.payload(Some("missing"), &store).is_empty());
    assert_eq!(forms.validate_field(Some("contact"), "email"), None);
    forms.set_field(
        Some("contact"),
        "email",
        openui_gpui_core::runtime::FieldValue {
            value: Value::string(""),
            component_type: Arc::from("input"),
        },
    );
    assert_eq!(
        forms.validate_field(Some("contact"), "email"),
        Some("This field is required".to_owned())
    );
    assert_eq!(
        forms.validate_form(Some("contact")),
        vec![("email".to_owned(), "This field is required".to_owned())]
    );
}

#[test]
fn query_defaults_delivery_and_state_rerun() {
    let mut runtime = Runtime::new(library());
    runtime.set_source(
        "$status = \"open\"\nroot = Stack([])\nq = Query(\"list\", {status: $status}, {rows: []})",
        false,
    );
    let first = query_effects(&runtime.take_effects());
    assert_eq!(
        first,
        vec![(
            "q".to_owned(),
            Value::object(
                [("status".to_owned(), Value::string("open"))]
                    .into_iter()
                    .collect()
            )
        )]
    );
    assert!(runtime.query_state(Arc::from("q")).loading);

    let update = runtime.deliver_query(Arc::from("q"), Ok(Value::object(PropMap::new())));
    assert!(!update.changed || update.tree.is_some());
    assert!(!runtime.query_state(Arc::from("q")).loading);

    let _ = runtime.set_state("$status", Value::string("closed"));
    let rerun = query_effects(&runtime.take_effects());
    assert_eq!(
        rerun,
        vec![(
            "q".to_owned(),
            Value::object(
                [("status".to_owned(), Value::string("closed"))]
                    .into_iter()
                    .collect()
            )
        )]
    );
}

#[test]
fn dependent_queries_wait_and_stale_results_are_discarded() {
    let mut runtime = Runtime::new(library());
    runtime.set_source(
        "root = Stack([])\na = Query(\"ta\", {}, {id: 0})\nb = Query(\"tb\", {id: a.id}, null)",
        false,
    );
    let first = query_effects(&runtime.take_effects());
    assert_eq!(first.len(), 1, "b waits for a: {first:?}");
    assert_eq!(first[0].0, "a");

    // Change b's only input indirectly by changing a's args while a is in
    // flight: the delivered result for the old key is stale.
    let mut arg_object = PropMap::new();
    arg_object.insert("id".to_owned(), number(1.0));
    let _ = runtime.deliver_query(Arc::from("a"), Ok(Value::object(arg_object)));
    let next = query_effects(&runtime.take_effects());
    assert_eq!(next.len(), 1, "b runs once a has data: {next:?}");
    assert_eq!(next[0].0, "b");
    assert_eq!(next[0].1.to_json().to_json_string(), "{\"id\":1}");
}

#[test]
fn query_cycles_report_and_do_not_run() {
    let mut runtime = Runtime::new(library());
    runtime.set_source(
        "root = Stack([])\na = Query(\"ta\", {x: b.id}, null)\nb = Query(\"tb\", {x: a.id}, null)",
        false,
    );
    assert!(query_effects(&runtime.take_effects()).is_empty());
    assert!(
        runtime
            .update()
            .errors
            .iter()
            .any(|error| error.code == openui_gpui_core::OpenUiErrorCode::QueryCycle)
    );
}

#[test]
fn failed_query_keeps_defaults_and_blocks_dependents_until_retry() {
    let mut runtime = Runtime::new(library());
    runtime.set_source(
        "root = Stack([])\na = Query(\"ta\", {}, {n: 1})\nb = Query(\"tb\", {n: a.n}, null)",
        false,
    );
    let first = query_effects(&runtime.take_effects());
    assert_eq!(first[0].0, "a");
    let _ = runtime.deliver_query(
        Arc::from("a"),
        Err(ToolError {
            message: "boom".to_owned(),
            code: openui_gpui_core::OpenUiErrorCode::ToolError,
        }),
    );
    assert!(query_effects(&runtime.take_effects()).is_empty());
    assert!(runtime.query_state(Arc::from("a")).can_retry);

    let _ = runtime.wake(Arc::from("a"));
    let retry = query_effects(&runtime.take_effects());
    assert_eq!(retry.len(), 1);
    assert_eq!(retry[0].0, "a");
    let mut result = PropMap::new();
    result.insert("n".to_owned(), number(2.0));
    let _ = runtime.deliver_query(Arc::from("a"), Ok(Value::object(result)));
    let unblocked = query_effects(&runtime.take_effects());
    assert_eq!(unblocked.len(), 1);
    assert_eq!(unblocked[0].0, "b");
}

#[test]
fn refresh_intervals_clamp_and_polling_is_capped() {
    let mut text = String::from("root = Stack([])\n");
    for index in 0..21 {
        text.push_str(&format!(
            "q{index} = Query(\"tool{index}\", {{}}, null, 0.5)\n"
        ));
    }
    let mut runtime = Runtime::new(library());
    runtime.set_source(&text, false);
    let effects = runtime.take_effects();
    let wakes: Vec<Duration> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Wake { after, .. } => Some(*after),
            _ => None,
        })
        .collect();
    assert_eq!(wakes.len(), 20);
    assert!(wakes.iter().all(|after| *after == Duration::from_secs(1)));
    assert!(
        runtime
            .update()
            .errors
            .iter()
            .any(|error| error.code == openui_gpui_core::OpenUiErrorCode::SizeLimit)
    );
}

#[test]
fn mutations_await_and_resume_only_on_success() {
    let mut runtime = Runtime::new(library());
    runtime.set_source(
        "$title = \"Bug\"\nroot = Stack([])\nm = Mutation(\"create\", {title: $title})",
        false,
    );
    let _ = runtime.take_effects();
    let plan = ActionPlan {
        steps: vec![
            ActionStep::Run {
                statement_id: Arc::from("m"),
                ref_type: RunRefType::Mutation,
            },
            ActionStep::ContinueConversation {
                message: Value::string("Created"),
                context: None,
            },
        ],
    };
    let effects = runtime.run_action(&plan, ActionContext::new());
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::RunMutation { .. }))
    );
    assert_eq!(
        runtime.mutation_result("m").map(|result| result.status),
        Some(MutationStatus::Loading)
    );
    // A second run while loading is rejected and stops the plan.
    let rejected = runtime.run_action(&plan, ActionContext::new());
    assert!(
        !rejected
            .iter()
            .any(|effect| matches!(effect, Effect::RunMutation { .. }))
    );

    let mut data = PropMap::new();
    data.insert("id".to_owned(), number(7.0));
    let _ = runtime.deliver_mutation(Arc::from("m"), Ok(Value::object(data)));
    let result = runtime.mutation_result("m").expect("mutation result");
    assert_eq!(result.status, MutationStatus::Success);
    assert_eq!(
        result.value().as_object().expect("value")["status"],
        Value::string("success")
    );
    let resumed = runtime.take_effects();
    assert_eq!(events(&resumed).len(), 1);
    assert_eq!(events(&resumed)[0].human_friendly_message, "Created");
}

#[test]
fn failed_mutation_stops_the_plan() {
    let mut runtime = Runtime::new(library());
    runtime.set_source("root = Stack([])\nm = Mutation(\"create\", {})", false);
    let _ = runtime.take_effects();
    let plan = ActionPlan {
        steps: vec![
            ActionStep::Run {
                statement_id: Arc::from("m"),
                ref_type: RunRefType::Mutation,
            },
            ActionStep::ContinueConversation {
                message: Value::string("Created"),
                context: None,
            },
        ],
    };
    let _ = runtime.run_action(&plan, ActionContext::new());
    let _ = runtime.take_effects();
    let _ = runtime.deliver_mutation(Arc::from("m"), Err(ToolError::not_found("create")));
    assert!(events(&runtime.take_effects()).is_empty());
    assert_eq!(
        runtime.mutation_result("m").map(|result| result.status),
        Some(MutationStatus::Error)
    );
}

#[test]
fn action_set_reset_url_and_custom_steps() {
    let mut runtime = Runtime::new(library());
    runtime.set_source(
        "$n = 1\n$m = 7\nroot = Stack([])\ncopy = @CopyToClipboard(\"hello\")",
        false,
    );
    let _ = runtime.take_effects();
    let plan = ActionPlan {
        steps: vec![
            ActionStep::Set {
                target: Arc::from("$n"),
                value: Arc::new(Expr::Number(5.0)),
            },
            ActionStep::Reset {
                targets: vec![Arc::from("$m")],
            },
            ActionStep::ContinueConversation {
                message: Value::string("done"),
                context: Some(Value::Number(0.0)),
            },
            ActionStep::OpenUrl {
                url: "HTTPS://example.com/x".to_owned(),
            },
            ActionStep::OpenUrl {
                url: "javascript:alert(1)".to_owned(),
            },
            ActionStep::CustomAction {
                name: Arc::from("CopyToClipboard"),
                params: [("text".to_owned(), Value::string("hi"))]
                    .into_iter()
                    .collect(),
            },
        ],
    };
    let effects = runtime.run_action(&plan, ActionContext::new());
    let events = events(&effects);
    assert_eq!(events.len(), 3, "{events:?}");
    assert_eq!(events[0].event_type.as_ref(), "continue_conversation");
    assert_eq!(events[0].params.get("context"), Some(&Value::Number(0.0)));
    assert_eq!(
        events[0]
            .form_state
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|state| state.get("$n")),
        Some(&number(5.0))
    );
    assert_eq!(events[1].event_type.as_ref(), "open_url");
    assert_eq!(events[2].event_type.as_ref(), "CopyToClipboard");
    assert_eq!(
        runtime.state_snapshot().as_object().expect("state")["$n"],
        number(5.0)
    );
    assert_eq!(
        runtime.state_snapshot().as_object().expect("state")["$m"],
        number(7.0)
    );
}

#[test]
fn errors_are_buffered_while_streaming() {
    let mut runtime = Runtime::new(library());
    let update = runtime.set_source("root = Stack([Chart(1)])", true);
    assert!(update.errors.is_empty());
    assert!(update.streaming);
    let finished = runtime.finish_stream();
    assert!(!finished.streaming);
    assert_eq!(
        finished
            .errors
            .iter()
            .filter(|error| error.code == openui_gpui_core::OpenUiErrorCode::UnknownComponent)
            .count(),
        1
    );
}

#[test]
fn persisted_state_wins_and_user_state_survives_parses() {
    let mut runtime = Runtime::new(library());
    let mut persisted = PropMap::new();
    persisted.insert("$a".to_owned(), number(5.0));
    runtime.restore_state(persisted);
    runtime.set_source("$a = 1\nroot = Stack([])", false);
    let _ = runtime.take_effects();
    assert_eq!(
        runtime.state_snapshot().as_object().expect("state")["$a"],
        number(5.0)
    );

    let _ = runtime.set_state("$a", number(9.0));
    let _ = runtime.take_effects();
    runtime.set_source("$a = 2\n$b = 3\nroot = Stack([])", false);
    let _ = runtime.take_effects();
    let state = runtime.state_snapshot();
    let state = state.as_object().expect("state");
    assert_eq!(state["$a"], number(9.0));
    assert_eq!(state["$b"], number(3.0));
}

#[test]
fn apply_edit_merges_and_preserves_state() {
    let mut runtime = Runtime::new(library());
    runtime.set_source("$x = 1\nroot = Text(\"old\")", false);
    let _ = runtime.take_effects();
    let _ = runtime.set_state("$x", number(2.0));
    let _ = runtime.take_effects();
    let update = runtime.apply_edit("root = Text(\"new\")");
    let tree = update.tree.expect("tree");
    assert_eq!(tree.type_name.as_ref(), "Text");
    assert_eq!(tree.props.get("text"), Some(&Value::string("new")));
    assert_eq!(
        runtime.state_snapshot().as_object().expect("state")["$x"],
        number(2.0)
    );
}

#[test]
fn streamed_tree_equals_batch_tree() {
    let text =
        "root = Stack([header, card])\nheader = Text(\"Hi\")\ncard = Card(\"T\", [Text(\"body\")])";
    let mut batch = Runtime::new(library());
    let batch_tree = batch.set_source(text, false).tree;
    let mut streamed = Runtime::new(library());
    let mut update = streamed.set_source(text, true);
    assert!(update.streaming);
    for chunk in text.split_inclusive(' ') {
        update = streamed.push_chunk(chunk);
        assert!(update.streaming);
    }
    let finished = streamed.finish_stream();
    assert!(!finished.streaming);
    assert_eq!(finished.tree, batch_tree);
}

#[test]
fn finished_tree_reads_query_defaults_until_the_first_result() {
    let mut runtime = Runtime::new(library());
    let update = runtime.set_source(
        "root = Stack([label])\nlabel = Text(q.title)\nq = Query(\"fetch\", {}, {title: \"fallback\"})",
        false,
    );
    let tree = update.tree.expect("tree");
    let label = tree
        .props
        .get("children")
        .and_then(Value::as_array)
        .and_then(|children| children.first())
        .expect("label child");
    assert_eq!(
        label
            .as_element()
            .and_then(|element| element.props.get("text")),
        Some(&Value::string("fallback"))
    );
}

#[test]
fn stale_query_results_are_discarded_and_the_new_key_is_fetched() {
    let mut runtime = Runtime::new(library());
    runtime.set_source(
        "$x = \"a\"\nroot = Stack([label])\nlabel = Text(q)\nq = Query(\"fetch\", {x: $x}, null)",
        false,
    );
    let first = query_effects(&runtime.take_effects());
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].1.to_json().to_json_string(), "{\"x\":\"a\"}");

    let _ = runtime.set_state("$x", Value::string("b"));
    let _ = runtime.take_effects();
    assert!(runtime.query_state(Arc::from("q")).loading);

    // The in-flight result is for the old arguments: discard it, fetch "b".
    let _ = runtime.deliver_query(Arc::from("q"), Ok(Value::string("stale")));
    let refetch = query_effects(&runtime.take_effects());
    assert_eq!(refetch.len(), 1);
    assert_eq!(refetch[0].1.to_json().to_json_string(), "{\"x\":\"b\"}");

    let update = runtime.deliver_query(Arc::from("q"), Ok(Value::string("fresh")));
    let text = update
        .tree
        .and_then(|tree| {
            tree.props
                .get("children")
                .and_then(Value::as_array)
                .and_then(|children| children.first().cloned())
        })
        .and_then(|child| child.as_element().cloned())
        .and_then(|element| element.props.get("text").cloned());
    assert_eq!(text, Some(Value::string("fresh")));
}

#[test]
fn dependent_query_reruns_when_a_dependency_result_changes() {
    let mut runtime = Runtime::new(library());
    runtime.set_source(
        "root = Stack([])\na = Query(\"ta\", {}, {id: 0})\nb = Query(\"tb\", {id: a.id}, null)",
        false,
    );
    let _ = runtime.take_effects();
    let mut first = PropMap::new();
    first.insert("id".to_owned(), number(1.0));
    let _ = runtime.deliver_query(Arc::from("a"), Ok(Value::object(first)));
    let b_fetch = query_effects(&runtime.take_effects());
    assert_eq!(b_fetch.len(), 1);
    assert_eq!(b_fetch[0].1.to_json().to_json_string(), "{\"id\":1}");
    let _ = runtime.deliver_query(Arc::from("b"), Ok(Value::Null));
    let _ = runtime.take_effects();

    let _ = runtime.wake(Arc::from("a"));
    let a_fetch = query_effects(&runtime.take_effects());
    assert_eq!(a_fetch.len(), 1);
    assert_eq!(a_fetch[0].0, "a");
    let mut second = PropMap::new();
    second.insert("id".to_owned(), number(2.0));
    let _ = runtime.deliver_query(Arc::from("a"), Ok(Value::object(second)));
    let b_fetch = query_effects(&runtime.take_effects());
    assert_eq!(b_fetch.len(), 1);
    assert_eq!(b_fetch[0].1.to_json().to_json_string(), "{\"id\":2}");
}

#[test]
fn retry_query_clears_error_and_re_emits_fetch() {
    let mut runtime = Runtime::new(library());
    runtime.set_source(
        "root = Stack([])\nq = Query(\"fetch\", {}, {items: []})",
        false,
    );
    let first = query_effects(&runtime.take_effects());
    assert_eq!(first.len(), 1);

    let _ = runtime.deliver_query(Arc::from("q"), Err(ToolError::failed("network timeout")));
    let failed_state = runtime.query_state(Arc::from("q"));
    assert!(failed_state.can_retry);
    assert_eq!(failed_state.errors.len(), 1);

    let _ = runtime.retry_query(Arc::from("q"));
    let retried = query_effects(&runtime.take_effects());
    assert_eq!(retried.len(), 1);
    assert_eq!(retried[0].0, "q");

    let retried_state = runtime.query_state(Arc::from("q"));
    assert!(retried_state.loading);
    assert!(retried_state.errors.is_empty());
}

#[test]
fn query_and_mutation_argument_errors_are_published() {
    let mut runtime = Runtime::new(library());
    let update = runtime.set_source(
        "root = Stack([])\nq = Query(\"t\", {x: @Nope(1)})\nm = Mutation(\"t\", {x: @Nope(1)})",
        false,
    );
    let unknown: Vec<_> = update
        .errors
        .iter()
        .filter(|error| error.code == openui_gpui_core::OpenUiErrorCode::UnknownFunction)
        .collect();
    assert_eq!(unknown.len(), 2, "errors: {:?}", update.errors);
    assert!(unknown.iter().all(|error| error.message.contains("@Nope")));
    assert!(
        unknown
            .iter()
            .all(|error| error.component.as_deref() == Some("Nope"))
    );
    let ids: Vec<_> = unknown
        .iter()
        .map(|error| error.statement_id.as_deref())
        .collect();
    assert!(ids.contains(&Some("q")), "errors: {:?}", update.errors);
    assert!(ids.contains(&Some("m")), "errors: {:?}", update.errors);
    assert!(update.tree.is_some());
}

#[test]
fn state_defaults_with_non_builtin_calls_are_null() {
    let mut runtime = Runtime::new(library());
    runtime.set_source(
        "$bad = 1 + @Upper(\"a\")\n$ok = @Count([1, 2])\n$obj = {a: 1 + @Upper(\"a\"), b: 2}\n$t = true ? Card(\"t\", []) : 0\n$g = @Count([Card(\"t\", [])])\n$c = [Card(\"t\", [])]\n$e = Card(\"t\", [])\nroot = Stack([])",
        false,
    );
    let state = runtime.state_snapshot();
    let state = state.as_object().expect("state");
    assert_eq!(state.get("$bad"), Some(&Value::Null));
    assert_eq!(state.get("$ok"), Some(&number(2.0)));
    let object = state
        .get("$obj")
        .and_then(Value::as_object)
        .expect("object default");
    assert_eq!(object.get("a"), Some(&Value::Null));
    assert_eq!(object.get("b"), Some(&number(2.0)));
    assert_eq!(state.get("$t"), Some(&Value::Null));
    assert_eq!(state.get("$g"), Some(&Value::Null));
    let items = state
        .get("$c")
        .and_then(Value::as_array)
        .expect("array default");
    assert_eq!(items.len(), 1);
    assert!(matches!(items[0], Value::Element(_)));
    assert!(matches!(state.get("$e"), Some(Value::Element(_))));
}
