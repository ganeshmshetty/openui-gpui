#![allow(dead_code)]

//! Headless GPUI integration tests for the OpenUI runtime.
//!
//! The test library is assembled dynamically (schema-only components) so the
//! tests exercise the public builder, `RenderScope`, widget retention, forms,
//! actions, and query effects without depending on `openui-gpui-ui`.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, App, Entity, TestAppContext, VisualTestContext, Window, div};

use openui_gpui::core::error::{OpenUiError, OpenUiErrorCode};
use openui_gpui::motion::MotionPreference;
use openui_gpui::typed::{ComponentSpec, OpenUiChildren, OpenUiPropType, TypedProp};
use openui_gpui::{
    ActionContext, ActionPlan, ActionStep, ElementNode, OpenUIComponent, OpenUiLibrary, OpenUiView,
    OrderedJson, OrderedObject, PropMap, RenderScope, ToolError, ToolProvider, Value, check_spec,
};

#[derive(OpenUIComponent, Debug)]
/// A typed label.
struct TypedLabel {
    /// The label text.
    text: String,
}

#[derive(Default)]
struct Probe {
    draws: usize,
}

#[derive(Clone, Default)]
struct Probes {
    retained: Rc<RefCell<Option<Entity<Probe>>>>,
    greeting: Rc<RefCell<Option<String>>>,
    form_names: Rc<RefCell<Vec<String>>>,
    typed_label: Rc<RefCell<Option<String>>>,
    button_dispatched: Rc<Cell<bool>>,
    last_input_value: Rc<RefCell<Option<String>>>,
}

fn any_schema() -> OrderedJson {
    OrderedJson::Object(OrderedObject::new())
}

fn prop(name: &str, schema: OrderedJson, signature: &str) -> TypedProp {
    TypedProp::new(name, schema, signature)
}

fn optional(mut prop: TypedProp) -> TypedProp {
    prop.required = false;
    prop
}

fn bindable(mut prop: TypedProp) -> TypedProp {
    prop.bindable = true;
    prop
}

fn spec(name: &str, props: Vec<TypedProp>) -> ComponentSpec {
    ComponentSpec::new(name, Some(format!("test {name}")), props)
}

fn spec_children() -> TypedProp {
    prop("children", OpenUiChildren::openui_schema(), "any[]")
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.to_string(),
        Some(Value::Number(number)) => openui_gpui::core::js::number_to_string(*number),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn resolved_text(scope: &RenderScope<'_>, value: Option<&Value>) -> String {
    match value {
        Some(Value::Binding(binding)) => scope
            .state(binding.target.as_ref())
            .map(|value| text_of(Some(&value)))
            .unwrap_or_default(),
        other => text_of(other),
    }
}

fn test_library(probes: Probes) -> Arc<OpenUiLibrary> {
    let greeting_probes = probes.clone();
    let form_probes = probes.clone();
    let input_probes = probes.clone();
    let retained_probes = probes.clone();
    let typed_probes = probes.clone();
    let button_probes = probes.clone();

    OpenUiLibrary::builder()
        .id("tests")
        .version("1")
        .root::<TypedLabel, _>(move |label, _scope, _window, _cx| {
            *typed_probes.typed_label.borrow_mut() = Some(label.text.clone());
            div().child(label.text.clone()).into_any_element()
        })
        .component_spec(
            spec("Stack", vec![spec_children()]),
            |element, scope, window, cx| {
                let values = element
                    .props
                    .get("children")
                    .and_then(Value::as_array)
                    .unwrap_or(&[]);
                let children = scope.render_children("children", values, window, cx);
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(children)
                    .into_any_element()
            },
        )
        .component_spec(
            spec("Text", vec![prop("text", any_schema(), "any")]),
            |element, scope, _window, _cx| {
                div()
                    .child(resolved_text(scope, element.props.get("text")))
                    .into_any_element()
            },
        )
        .component_spec(
            spec(
                "Greeting",
                vec![bindable(prop("name", any_schema(), "string"))],
            ),
            move |element, scope, _window, _cx| {
                let name = resolved_text(scope, element.props.get("name"));
                *greeting_probes.greeting.borrow_mut() = Some(name.clone());
                div().child(format!("Hello, {name}")).into_any_element()
            },
        )
        .component_spec(
            spec(
                "Button",
                vec![
                    prop("label", any_schema(), "string"),
                    prop("action", any_schema(), "ActionExpression"),
                ],
            ),
            move |element, scope, _window, cx| {
                if let Some(plan) = element.props.get("action").and_then(Value::as_plan)
                    && !scope.streaming()
                    && !button_probes.button_dispatched.replace(true)
                {
                    let context = scope.action_context("Button");
                    scope.dispatch(plan, context, cx);
                }
                div()
                    .child(text_of(element.props.get("label")))
                    .into_any_element()
            },
        )
        .component_spec(
            spec(
                "Form",
                vec![
                    prop("name", any_schema(), "string"),
                    prop("fields", OpenUiChildren::openui_schema(), "any[]"),
                ],
            ),
            move |element, scope, window, cx| {
                if let Some(name) = scope.form_name() {
                    form_probes.form_names.borrow_mut().push(name.to_string());
                }
                let values = element
                    .props
                    .get("fields")
                    .and_then(Value::as_array)
                    .unwrap_or(&[]);
                let children = scope.render_children("fields", values, window, cx);
                div()
                    .flex()
                    .flex_col()
                    .children(children)
                    .into_any_element()
            },
        )
        .component_spec(
            spec(
                "Input",
                vec![
                    prop("name", any_schema(), "string"),
                    prop("value", any_schema(), "string"),
                    optional(prop("rules", any_schema(), "any")),
                ],
            ),
            move |element, scope, _window, _cx| {
                if let Some(name) = scope.form_name() {
                    input_probes.form_names.borrow_mut().push(name.to_string());
                }
                let field = text_of(element.props.get("name"));
                let initial = element.props.get("value").cloned().unwrap_or(Value::Null);
                scope.ensure_field(&field, initial, "input");
                if let Some(rules) = element.props.get("rules")
                    && !rules.is_nullish()
                {
                    scope.register_field(&field, rules.clone());
                }
                let value = scope
                    .field_value(&field)
                    .map(|value| text_of(Some(&value)))
                    .unwrap_or_default();
                *input_probes.last_input_value.borrow_mut() = Some(value.clone());
                div().child(format!("{field}: {value}")).into_any_element()
            },
        )
        .component_spec(
            spec("Retained", vec![prop("label", any_schema(), "any")]),
            move |element, scope, _window, cx| {
                let probe = scope.widget::<Probe>(cx, |_| Probe::default());
                probe.update(cx, |probe, _cx| probe.draws += 1);
                *retained_probes.retained.borrow_mut() = Some(probe);
                div()
                    .child(resolved_text(scope, element.props.get("label")))
                    .into_any_element()
            },
        )
        .build()
        .expect("test library builds")
}

fn draw(view: &Entity<OpenUiView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let _ = view.render_current(window, cx);
        });
    });
}

#[gpui::test]
fn streaming_chunks_update_without_panic_and_errors_are_withheld(cx: &mut TestAppContext) {
    let library = test_library(Probes::default());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));

    view.update(cx, |view, cx| {
        view.push_chunk("root = Stack([", cx);
    });
    draw(&view, cx);
    assert!(view.read_with(cx, |view, _cx| view.is_streaming()));
    assert!(view.read_with(cx, |view, _cx| view.errors().is_empty()));

    for chunk in [
        "text, bogus])",
        "\ntext = Text(\"hello\")",
        "\nbogus = Missing(\"x\")",
    ] {
        view.update(cx, |view, cx| view.push_chunk(chunk, cx));
        draw(&view, cx);
        assert!(
            view.read_with(cx, |view, _cx| view.errors().is_empty()),
            "errors withheld"
        );
    }

    view.update(cx, |view, cx| view.finish_stream(cx));
    draw(&view, cx);
    assert!(!view.read_with(cx, |view, _cx| view.is_streaming()));
    assert!(!view.read_with(cx, |view, _cx| view.errors().is_empty()));
}

#[gpui::test]
fn motion_preference_propagates_to_new_views(cx: &mut TestAppContext) {
    let library = test_library(Probes::default());
    cx.update(|cx| openui_gpui::motion::init_motion(cx, MotionPreference::Reduced));
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));
    assert_eq!(
        view.read_with(cx, |view, _cx| view.motion()),
        MotionPreference::Reduced
    );

    view.update(cx, |view, cx| {
        view.set_motion_preference(MotionPreference::Full, cx);
    });
    assert_eq!(
        view.read_with(cx, |view, _cx| view.motion()),
        MotionPreference::Full
    );
}

#[gpui::test]
fn state_binding_updates_the_rendered_tree(cx: &mut TestAppContext) {
    let probes = Probes::default();
    let library = test_library(probes.clone());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));

    view.update(cx, |view, cx| {
        view.set_source(
            "$name = \"Ada\"\nroot = Stack([greeting])\ngreeting = Greeting($name)",
            false,
            cx,
        );
    });
    draw(&view, cx);
    assert_eq!(probes.greeting.borrow().as_deref(), Some("Ada"));

    view.update(cx, |view, cx| {
        view.set_state("$name", Value::string("Grace"), cx);
    });
    draw(&view, cx);
    assert_eq!(probes.greeting.borrow().as_deref(), Some("Grace"));
    assert_eq!(
        view.read_with(cx, |view, _cx| view.state_value("$name")),
        Some(Value::string("Grace"))
    );
}

#[gpui::test]
fn scope_dispatch_runs_actions_on_the_view(cx: &mut TestAppContext) {
    let probes = Probes::default();
    let library = test_library(probes.clone());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));

    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    view.update(cx, |view, cx| {
        view.set_on_event(move |event, _cx| captured.borrow_mut().push(event.clone()));
        view.set_source(
            "root = Stack([submit])\nsubmit = Button(\"Go\", @ToAssistant(\"go\"))",
            false,
            cx,
        );
    });
    draw(&view, cx);
    cx.run_until_parked();

    let events = events.borrow();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type.as_ref(), "continue_conversation");
    assert_eq!(events[0].human_friendly_message, "go");
}

#[gpui::test]
fn form_field_validation_and_submit_carry_form_state(cx: &mut TestAppContext) {
    let library = test_library(Probes::default());
    let view = cx.new(|cx| OpenUiView::new(library, cx));

    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    view.update(cx, |view, cx| {
        view.set_on_event(move |event, _cx| captured.borrow_mut().push(event.clone()));
        view.set_source(
            "$email = \"\"\nroot = Stack([form])\nform = Form(\"Booking\", [email, submit])\nemail = Input(\"email\", \"\", {required: true, email: true})\nsubmit = Button(\"Send\", @ToAssistant(\"Book now\"))",
            false,
            cx,
        );
    });
    cx.run_until_parked();

    let mut rules = PropMap::new();
    rules.insert("required".to_owned(), Value::Bool(true));
    rules.insert("email".to_owned(), Value::Bool(true));
    let rules = Value::object(rules);

    view.update(cx, |view, cx| {
        view.register_field(Some("Booking"), "email", rules, cx);
        view.set_field(
            Some("Booking"),
            "email",
            Value::string("not-an-email"),
            "input",
            cx,
        );
    });
    assert!(view.read_with(cx, |view, _cx| {
        view.validate_field(Some("Booking"), "email").is_some()
    }));
    assert!(events.borrow().is_empty(), "invalid form does not submit");

    view.update(cx, |view, cx| {
        view.set_field(
            Some("Booking"),
            "email",
            Value::string("ada@example.com"),
            "input",
            cx,
        );
    });
    assert!(view.read_with(cx, |view, _cx| {
        view.validate_field(Some("Booking"), "email").is_none()
    }));

    let (plan, context) = view.read_with(cx, |view, _cx| {
        let element = view
            .runtime()
            .element_for("submit")
            .expect("submit element");
        let plan = element
            .props
            .get("action")
            .and_then(Value::as_plan)
            .cloned()
            .expect("button action plan");
        (plan, view.runtime().context_for("submit"))
    });
    view.update(cx, |view, cx| {
        view.dispatch_action(plan.as_ref(), context, cx)
    });
    cx.run_until_parked();

    let events = events.borrow();
    assert_eq!(events.len(), 1, "one event emitted");
    let event = &events[0];
    assert_eq!(event.event_type.as_ref(), "continue_conversation");
    assert_eq!(event.form_name.as_deref(), Some("Booking"));
    let form_state = event.form_state.as_ref().expect("form state");
    let booking = form_state
        .as_object()
        .and_then(|object| object.get("Booking"))
        .and_then(Value::as_object)
        .expect("Booking payload");
    let email = booking
        .get("email")
        .and_then(Value::as_object)
        .expect("email field");
    assert_eq!(
        email.get("value").and_then(Value::as_str),
        Some("ada@example.com")
    );
    assert_eq!(
        email.get("componentType").and_then(Value::as_str),
        Some("input")
    );
}

#[gpui::test]
fn query_fetch_is_delivered_through_the_tool_provider(cx: &mut TestAppContext) {
    let library = test_library(Probes::default());
    let view = cx.new(|cx| OpenUiView::new(library, cx));

    let provider: Arc<dyn ToolProvider> = Arc::new(
        |tool: &str,
         _args: Value|
         -> Pin<Box<dyn Future<Output = Result<Value, ToolError>> + Send + 'static>> {
            let tool = tool.to_owned();
            Box::pin(async move {
                if tool != "fetch" {
                    return Err(ToolError::not_found(&tool));
                }
                let mut data = PropMap::new();
                data.insert("title".to_owned(), Value::string("loaded"));
                Ok(Value::object(data))
            })
        },
    );
    view.update(cx, |view, cx| {
        view.set_tool_provider_arc(provider);
        view.set_source(
            "root = Stack([heading])\nheading = Text(q.title)\nq = Query(\"fetch\", {}, {title: \"fallback\"})",
            false,
            cx,
        );
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _cx| {
        let heading = view
            .runtime()
            .element_for("heading")
            .expect("heading element");
        assert_eq!(
            heading.props.get("text").and_then(Value::as_str),
            Some("loaded")
        );
    });
}

#[gpui::test]
fn widget_entities_are_retained_across_state_updates(cx: &mut TestAppContext) {
    let probes = Probes::default();
    let library = test_library(probes.clone());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));

    view.update(cx, |view, cx| {
        view.set_source(
            "$label = \"one\"\nroot = Stack([retained])\nretained = Retained($label)",
            false,
            cx,
        );
    });
    draw(&view, cx);
    let first = probes
        .retained
        .borrow()
        .clone()
        .expect("retained widget created");

    view.update(cx, |view, cx| {
        view.set_state("$label", Value::string("two"), cx);
    });
    draw(&view, cx);
    let second = probes
        .retained
        .borrow()
        .clone()
        .expect("retained widget reused");

    assert_eq!(first.entity_id(), second.entity_id());
    let draws = first.update(cx, |probe, _cx| probe.draws);
    assert!(draws >= 2, "the retained widget rendered again");
    assert!(probes.form_names.borrow().is_empty());
    assert!(view.read_with(cx, |view, _cx| { view.runtime().update().tree.is_some() }));
}

#[gpui::test]
fn failed_edit_keeps_the_last_good_tree(cx: &mut TestAppContext) {
    let probes = Probes::default();
    let library = test_library(probes.clone());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));

    view.update(cx, |view, cx| {
        view.set_source(
            "root = Stack([greeting])\ngreeting = Greeting(\"Ada\")",
            false,
            cx,
        );
    });
    draw(&view, cx);
    assert_eq!(probes.greeting.borrow().as_deref(), Some("Ada"));
    let first = view.read_with(cx, |view, _cx| {
        view.last_good_tree().cloned().expect("last good tree")
    });

    view.update(cx, |view, cx| view.apply_edit("root = null", cx));
    draw(&view, cx);

    view.read_with(cx, |view, _cx| {
        assert!(
            view.runtime().update().tree.is_none(),
            "the edit removed the root"
        );
        assert!(!view.errors().is_empty(), "the failure is published");
        let retained = view.last_good_tree().expect("last good tree retained");
        assert!(Arc::ptr_eq(retained, &first), "the prior tree is retained");
    });
    assert_eq!(
        probes.greeting.borrow().as_deref(),
        Some("Ada"),
        "the last good tree renders instead of blanking"
    );
}

#[gpui::test]
fn error_callback_emits_once_and_clears_exactly_once(cx: &mut TestAppContext) {
    let library = test_library(Probes::default());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));
    let emissions: Rc<RefCell<Vec<Vec<OpenUiError>>>> = Rc::new(RefCell::new(Vec::new()));
    let captured = emissions.clone();

    view.update(cx, |view, cx| {
        view.set_on_error(move |errors, _cx| captured.borrow_mut().push(errors.to_vec()));
        view.set_source("root = Stack([bogus])\nbogus = Missing(\"x\")", false, cx);
    });

    let recorded = emissions.borrow().clone();
    assert_eq!(recorded.len(), 1, "one emission for the new error list");
    assert!(
        recorded[0]
            .iter()
            .any(|error| error.code == OpenUiErrorCode::UnknownComponent),
        "the diagnostic is emitted: {:?}",
        recorded[0]
    );

    view.update(cx, |view, cx| {
        view.refresh(cx);
        view.refresh(cx);
    });
    assert_eq!(
        emissions.borrow().len(),
        1,
        "an unchanged list is not re-emitted"
    );

    view.update(cx, |view, cx| {
        view.set_source("root = Stack([bogus])\nbogus = Text(\"fixed\")", false, cx);
    });
    let recorded = emissions.borrow().clone();
    assert_eq!(recorded.len(), 2, "resolution emits once");
    assert!(recorded[1].is_empty(), "resolution emits an empty list");

    view.update(cx, |view, cx| view.refresh(cx));
    assert_eq!(
        emissions.borrow().len(),
        2,
        "the empty list is not repeated"
    );
}

#[gpui::test]
fn parse_result_callback_reports_source_changes(cx: &mut TestAppContext) {
    let library = test_library(Probes::default());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));
    let sources: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let captured = sources.clone();

    view.update(cx, |view, cx| {
        view.set_on_parse_result(move |result, _cx| {
            captured
                .borrow_mut()
                .push(result.map(|result| result.source.clone()));
        });
        view.set_source("root = Text(\"a\")", true, cx);
        view.push_chunk("\nmore = Text(\"b\")", cx);
        view.set_state("$ignored", Value::Bool(true), cx);
    });

    let recorded = sources.borrow().clone();
    assert_eq!(recorded.len(), 2, "one emission per parse change");
    assert!(recorded.iter().all(Option::is_some));
    assert!(
        recorded[1]
            .as_deref()
            .is_some_and(|source| source.contains("more")),
        "the latest raw parse result is emitted"
    );
}

#[gpui::test]
fn refresh_does_not_reemit_a_parse_result(cx: &mut TestAppContext) {
    let library = test_library(Probes::default());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));
    let sources: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let captured = sources.clone();

    view.update(cx, |view, cx| {
        view.set_on_parse_result(move |result, _cx| {
            captured
                .borrow_mut()
                .push(result.map(|result| result.source.clone()));
        });
        view.set_source("root = Text(\"a\")", false, cx);
        view.refresh(cx);
        view.refresh(cx);
    });

    assert_eq!(
        sources.borrow().len(),
        1,
        "refresh re-pumps effects without re-emitting an unchanged parse"
    );
}

#[gpui::test]
fn typed_components_decode_and_form_scope_is_inherited(cx: &mut TestAppContext) {
    let probes = Probes::default();
    let library = test_library(probes.clone());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));

    view.update(cx, |view, cx| {
        view.set_source(
            "root = Stack([label, form])\nlabel = TypedLabel(\"decoded\")\nform = Form(\"Booking\", [input])\ninput = Input(\"email\", \"\", {required: true})",
            false,
            cx,
        );
    });
    draw(&view, cx);

    assert_eq!(probes.typed_label.borrow().as_deref(), Some("decoded"));
    let form_names = probes.form_names.borrow();
    assert!(
        form_names.len() >= 2 && form_names.len() % 2 == 0,
        "each frame renders the form and its input"
    );
    assert!(form_names.iter().all(|name| name == "Booking"));
    drop(form_names);
    assert!(
        view.read_with(cx, |view, _cx| view
            .validate_field(Some("Booking"), "email")
            .is_some()),
        "renderers queued their field rules for validation"
    );
}

#[gpui::test]
fn set_source_replaces_retained_widgets_while_streaming(cx: &mut TestAppContext) {
    let probes = Probes::default();
    let library = test_library(probes.clone());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));

    view.update(cx, |view, cx| {
        view.set_source(
            "root = Stack([retained])\nretained = Retained(\"first\")",
            true,
            cx,
        );
    });
    draw(&view, cx);
    let first = probes
        .retained
        .borrow()
        .clone()
        .expect("first message widget");
    assert!(
        view.read_with(cx, |view, _cx| view.is_streaming()),
        "the first message is still streaming"
    );

    view.update(cx, |view, cx| {
        view.set_source(
            "root = Stack([retained])\nretained = Retained(\"second\")",
            true,
            cx,
        );
    });
    draw(&view, cx);
    let second = probes
        .retained
        .borrow()
        .clone()
        .expect("second message widget");

    assert!(
        first.entity_id() != second.entity_id(),
        "a new streaming message must not reuse the previous message's widget"
    );
}

#[gpui::test]
fn first_frame_renders_ensured_field_initial_values(cx: &mut TestAppContext) {
    let probes = Probes::default();
    let library = test_library(probes.clone());
    let (view, cx) = cx.add_window_view(|_, cx| OpenUiView::new(library, cx));

    view.update(cx, |view, cx| {
        view.set_source(
            "root = Stack([email])\nemail = Input(\"email\", \"not-an-email\", {required: true, email: true})",
            false,
            cx,
        );
    });
    draw(&view, cx);

    assert_eq!(
        probes.last_input_value.borrow().as_deref(),
        Some("not-an-email"),
        "the frame that reaches the window shows the ensured initial value"
    );
    assert!(
        view.read_with(cx, |view, _cx| view.validate_field(None, "email").is_some()),
        "the queued validation rule is registered"
    );
}

fn titled(title: &str) -> Value {
    let mut map = PropMap::new();
    map.insert("title".to_owned(), Value::string(title));
    Value::object(map)
}

/// A one-shot async gate the tests open explicitly, so completion never
/// depends on real time or the test clock.
#[derive(Clone, Default)]
struct Gate(Arc<GateState>);

#[derive(Default)]
struct GateState {
    open: std::sync::atomic::AtomicBool,
    waker: std::sync::Mutex<Option<std::task::Waker>>,
}

impl Gate {
    fn release(&self) {
        self.0.open.store(true, Ordering::SeqCst);
        if let Some(waker) = self.0.waker.lock().expect("gate waker").take() {
            waker.wake();
        }
    }
}

impl Future for Gate {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        if self.0.open.load(Ordering::SeqCst) {
            return std::task::Poll::Ready(());
        }
        *self.0.waker.lock().expect("gate waker") = Some(cx.waker().clone());
        if self.0.open.load(Ordering::SeqCst) {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    }
}

fn gated_provider(gate: Gate) -> (Arc<dyn ToolProvider>, Arc<AtomicUsize>) {
    let resolved = Arc::new(AtomicUsize::new(0));
    let captured = resolved.clone();
    let provider: Arc<dyn ToolProvider> = Arc::new(
        move |tool: &str,
              _args: Value|
              -> Pin<Box<dyn Future<Output = Result<Value, ToolError>> + Send + 'static>> {
            let tool = tool.to_owned();
            let captured = captured.clone();
            let gate = gate.clone();
            Box::pin(async move {
                match tool.as_str() {
                    "slow_a" => {
                        gate.await;
                        captured.fetch_add(1, Ordering::SeqCst);
                        Ok(titled("A"))
                    }
                    // The superseded message's result must not be needed for the
                    // new message to settle.
                    "stuck_b" => std::future::pending::<Result<Value, ToolError>>().await,
                    _ => Err(ToolError::not_found(&tool)),
                }
            })
        },
    );
    (provider, resolved)
}

fn heading_title(view: &Entity<OpenUiView>, cx: &mut TestAppContext) -> Option<String> {
    view.read_with(cx, |view, _cx| {
        let element = view.runtime().element_for("heading")?;
        element
            .props
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_owned)
    })
}

#[gpui::test]
fn stale_fetch_after_set_source_does_not_change_the_new_tree(cx: &mut TestAppContext) {
    let library = test_library(Probes::default());
    let view = cx.new(|cx| OpenUiView::new(library, cx));
    let gate = Gate::default();
    let (provider, resolved) = gated_provider(gate.clone());

    view.update(cx, |view, cx| {
        view.set_tool_provider_arc(provider);
        view.set_source(
            "root = Stack([heading])\nheading = Text(q.title)\nq = Query(\"slow_a\", {}, {title: \"fallback\"})",
            false,
            cx,
        );
        view.set_source(
            "root = Stack([heading])\nheading = Text(q.title)\nq = Query(\"stuck_b\", {}, {title: \"fallback\"})",
            false,
            cx,
        );
    });
    gate.release();
    cx.run_until_parked();

    assert_eq!(
        resolved.load(Ordering::SeqCst),
        1,
        "the old fetch completed"
    );
    assert_eq!(
        heading_title(&view, cx).as_deref(),
        Some("fallback"),
        "the superseded message's fetch result must be discarded"
    );
}

#[gpui::test]
fn stale_fetch_after_apply_edit_does_not_change_the_new_tree(cx: &mut TestAppContext) {
    let library = test_library(Probes::default());
    let view = cx.new(|cx| OpenUiView::new(library, cx));
    let gate = Gate::default();
    let (provider, resolved) = gated_provider(gate.clone());

    view.update(cx, |view, cx| {
        view.set_tool_provider_arc(provider);
        view.set_source(
            "root = Stack([heading])\nheading = Text(q.title)\nq = Query(\"slow_a\", {}, {title: \"fallback\"})",
            false,
            cx,
        );
        view.apply_edit("q = Query(\"stuck_b\", {}, {title: \"fallback\"})", cx);
    });
    gate.release();
    cx.run_until_parked();

    assert_eq!(
        resolved.load(Ordering::SeqCst),
        1,
        "the old fetch completed"
    );
    assert_eq!(
        heading_title(&view, cx).as_deref(),
        Some("fallback"),
        "the pre-edit fetch result must be discarded"
    );
}

#[gpui::test]
fn push_chunk_continuation_keeps_an_in_flight_mutation_alive(cx: &mut TestAppContext) {
    use openui_gpui::core::runtime::MutationStatus;
    use openui_gpui::core::types::RunRefType;

    let library = test_library(Probes::default());
    let view = cx.new(|cx| OpenUiView::new(library, cx));
    let gate = Gate::default();
    let (provider, resolved) = gated_provider(gate.clone());

    view.update(cx, |view, cx| {
        view.set_tool_provider_arc(provider);
        view.set_source("root = Stack([])\nm = Mutation(\"slow_a\", {})", true, cx);
        let plan = ActionPlan {
            steps: vec![ActionStep::Run {
                statement_id: Arc::from("m"),
                ref_type: RunRefType::Mutation,
            }],
        };
        let context = ActionContext {
            form_name: None,
            component_type: Some(Arc::from("Test")),
        };
        view.dispatch_action(&plan, context, cx);
    });
    // A continuation chunk must not invalidate the in-flight tool call.
    view.update(cx, |view, cx| {
        view.push_chunk("\nnote = Text(\"more\")", cx);
    });
    gate.release();
    cx.run_until_parked();

    assert_eq!(
        resolved.load(Ordering::SeqCst),
        1,
        "the tool call completed"
    );
    let result = view.read_with(cx, |view, _cx| {
        view.runtime().mutation_result("m").expect("mutation entry")
    });
    assert_eq!(
        result.status,
        MutationStatus::Success,
        "a continuation keeps the result for the same message"
    );
    assert_eq!(
        result.data.as_object().and_then(|map| map.get("title")),
        Some(&Value::string("A"))
    );
}

#[gpui::test]
fn stale_wake_does_not_refetch_in_the_new_message(cx: &mut TestAppContext) {
    let library = test_library(Probes::default());
    let view = cx.new(|cx| OpenUiView::new(library, cx));
    let calls = Arc::new(AtomicUsize::new(0));
    let captured = calls.clone();
    let provider: Arc<dyn ToolProvider> = Arc::new(
        move |tool: &str,
              _args: Value|
              -> Pin<Box<dyn Future<Output = Result<Value, ToolError>> + Send + 'static>> {
            let tool = tool.to_owned();
            let captured = captured.clone();
            Box::pin(async move {
                if tool != "fetch_b" {
                    return Err(ToolError::not_found(&tool));
                }
                captured.fetch_add(1, Ordering::SeqCst);
                Ok(titled("B"))
            })
        },
    );

    view.update(cx, |view, cx| {
        view.set_tool_provider_arc(provider);
        // A polling query schedules a one-second wake.
        view.set_source(
            "root = Stack([])\nq = Query(\"poll_a\", {}, null, 1)",
            false,
            cx,
        );
    });
    cx.run_until_parked();

    view.update(cx, |view, cx| {
        view.set_source(
            "root = Stack([])\nq = Query(\"fetch_b\", {}, null)",
            false,
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the new message fetches once"
    );

    // Fire the previous message's one-second poll wake.
    cx.executor().advance_clock(Duration::from_secs(2));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the stale wake must not start a second fetch in the new message"
    );
}

#[test]
fn named_renderer_functions_match_the_public_signature() {
    fn render_note(
        element: &ElementNode,
        scope: &mut RenderScope<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> AnyElement {
        let _ = scope.path();
        div()
            .child(text_of(element.props.get("text")))
            .into_any_element()
    }

    fn render_typed(
        label: &TypedLabel,
        _scope: &mut RenderScope<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> AnyElement {
        div().child(label.text.clone()).into_any_element()
    }

    let library = OpenUiLibrary::builder()
        .root::<TypedLabel, _>(render_typed)
        .component_spec(
            spec("Note", vec![prop("text", any_schema(), "string")]),
            render_note,
        )
        .build()
        .expect("named renderers build");
    assert!(library.renderer("Note").is_some());
}

#[test]
fn check_spec_writes_then_matches() {
    let directory = std::env::temp_dir().join(format!(
        "openui-gpui-spec-{}-{}",
        std::process::id(),
        line!()
    ));
    let file = directory.join("openui-spec.json");
    let _ = std::fs::remove_dir_all(&directory);

    let library = test_library(Probes::default());
    check_spec(&library, &file).expect("writes a missing spec");
    assert!(file.is_file());
    check_spec(&library, &file).expect("matches an up-to-date spec");

    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn check_spec_compares_the_exact_file_contents() {
    let directory = std::env::temp_dir().join(format!(
        "openui-gpui-spec-exact-{}-{}",
        std::process::id(),
        line!()
    ));
    let file = directory.join("openui-spec.json");
    let _ = std::fs::remove_dir_all(&directory);

    let library = test_library(Probes::default());
    check_spec(&library, &file).expect("writes a missing spec");
    let exact = std::fs::read_to_string(&file).expect("spec contents");

    std::fs::write(&file, format!("{exact}\n")).expect("extra trailing newline");
    assert!(
        check_spec(&library, &file).is_err(),
        "an extra trailing newline is a difference"
    );

    std::fs::write(&file, exact.trim_end()).expect("missing trailing newline");
    assert!(
        check_spec(&library, &file).is_err(),
        "a missing trailing newline is a difference"
    );

    std::fs::write(&file, &exact).expect("restore spec");
    check_spec(&library, &file).expect("restored spec matches");

    let _ = std::fs::remove_dir_all(&directory);
}
