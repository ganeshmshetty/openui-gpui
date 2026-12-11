//! Registration, positional signature, action context, layout, and live
//! GPUI render tests for all 5 Card Block families (10 components).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext, div, point, px, size};
use openui_gpui::core::eval::Evaluator;
use openui_gpui::core::parse::{ParseOptions, parse_with_options};
use openui_gpui::{ActionPlan, ActionStep, ElementNode, OpenUiView, PropMap, Value};
use openui_gpui_ui::components::card_blocks::{row_configuration, with_item_context};
use openui_gpui_ui::{ThemeMode, default_library, init};

const ROOT_SELECTOR: &str = "openui-card-blocks-test-root";

fn signature(library: &openui_gpui::OpenUiLibrary, name: &str) -> String {
    library
        .library()
        .component(name)
        .map(|component| component.signature.clone())
        .unwrap_or_default()
}

fn evaluate_root(library: &Arc<openui_gpui::OpenUiLibrary>, source: &str) -> Arc<ElementNode> {
    let program = parse_with_options(
        source,
        &ParseOptions {
            root_component: None,
            streaming: false,
        },
    );
    assert!(
        program.meta.errors.is_empty(),
        "parse errors: {:#?}",
        program.meta.errors
    );
    let mut evaluator = Evaluator::new(library.library(), &program);
    let output = evaluator.evaluate_entry();
    assert!(
        output.errors.is_empty(),
        "evaluation errors: {:#?}",
        output.errors
    );
    output.root.expect("evaluated root")
}

#[test]
fn all_ten_card_block_components_are_registered_with_exact_signatures() {
    let library = default_library().expect("default library builds");
    let names = library.component_names();

    for expected in [
        "SnippetCardBlock",
        "SnippetCardItem",
        "OverviewCardBlock",
        "OverviewCardItem",
        "ContextCardBlock",
        "ContextCardItem",
        "CompositeCardBlock",
        "CompositeCardItem",
        "VisualCardBlock",
        "VisualCardItem",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "missing registered component: {expected}"
        );
        assert!(
            library.renderer(expected).is_some(),
            "missing renderer for: {expected}"
        );
    }

    assert_eq!(
        signature(&library, "SnippetCardItem"),
        "SnippetCardItem(id?: string, lhs: IconText | ImageText, rhs?: Text | BoldText)"
    );
    assert_eq!(
        signature(&library, "SnippetCardBlock"),
        "SnippetCardBlock(items: SnippetCardItem[], layout?: \"grid\", responsive?: boolean, action?: action, gap?: number | string)"
    );

    assert_eq!(
        signature(&library, "OverviewCardItem"),
        "OverviewCardItem(id?: string, top: IconText | ImageText | Text, bottom?: MetricIndicatorInline)"
    );
    assert_eq!(
        signature(&library, "OverviewCardBlock"),
        "OverviewCardBlock(items: OverviewCardItem[], layout?: \"grid\" | \"carousel\", responsive?: boolean, action?: action, gap?: number | string)"
    );

    assert_eq!(
        signature(&library, "ContextCardItem"),
        "ContextCardItem(id?: string, title: string | Tag, body?: string, bgColor?: \"gray\", bgImageSrc?: string, bgImageAlt?: string)"
    );
    assert_eq!(
        signature(&library, "ContextCardBlock"),
        "ContextCardBlock(items: ContextCardItem[], layout?: \"grid\" | \"carousel\", responsive?: boolean, action?: action, gap?: number | string)"
    );

    assert_eq!(
        signature(&library, "CompositeCardItem"),
        "CompositeCardItem(id?: string, header?: IconText | ImageText | ImageTextLarge | Text | Image, body?: (Text | BoldText | MetricIndicatorInline | IconText | Image | AreaChartCondensed | BarChartCondensed | LineChartCondensed | ListBlock | TagBlock | EntityList)[], footer?: {price?: BoldText | MetricIndicatorWithStrikethrough, button?: Button})"
    );
    assert_eq!(
        signature(&library, "CompositeCardBlock"),
        "CompositeCardBlock(items: CompositeCardItem[], layout?: \"grid\" | \"carousel\", responsive?: boolean, action?: action, gap?: number | string)"
    );

    assert_eq!(
        signature(&library, "VisualCardItem"),
        "VisualCardItem(body: BoldText, id?: string, bgImageSrc?: string, tag?: Tag, bgImageAlt?: string)"
    );
    assert_eq!(
        signature(&library, "VisualCardBlock"),
        "VisualCardBlock(items: VisualCardItem[], layout?: \"grid\" | \"carousel\", responsive?: boolean, action?: action, gap?: number | string)"
    );
}

#[test]
fn positional_evaluation_matches_upstream_order_and_defaults() {
    let library = default_library().expect("default library builds");

    let snippet = evaluate_root(
        &library,
        r#"
root = SnippetCardBlock([s1, s2])
s1 = SnippetCardItem("rev", Text("text", "Revenue"), Text("number", "$4.8M"))
s2 = SnippetCardItem(null, Text("text", "Users"))
"#,
    );
    assert_eq!(snippet.type_name.as_ref(), "SnippetCardBlock");
    assert_eq!(
        snippet.props.get("layout").and_then(Value::as_str),
        Some("grid")
    );
    assert_eq!(
        snippet.props.get("responsive").and_then(Value::as_bool),
        Some(true)
    );
    let items = snippet
        .props
        .get("items")
        .and_then(Value::as_array)
        .expect("snippet items");
    assert_eq!(items.len(), 2);
    let s1 = items[0].as_element().expect("s1");
    assert_eq!(s1.props.get("id").and_then(Value::as_str), Some("rev"));
    assert!(s1.props.get("lhs").and_then(Value::as_element).is_some());
    assert!(s1.props.get("rhs").and_then(Value::as_element).is_some());
    let s2 = items[1].as_element().expect("s2");
    assert_eq!(s2.props.get("id").and_then(Value::as_str), Some(""));
    assert!(s2.props.get("rhs").is_none());

    let context = evaluate_root(
        &library,
        r#"
root = ContextCardBlock([c1, c2], "carousel", false, @ToAssistant("Open"), 16)
c1 = ContextCardItem("c1", "Summary", "Up **14%** QoQ", "gray")
c2 = ContextCardItem("c2", Tag("Verified", null, "sm", "success"), "Approved", null, "https://example.com/bg.png", "Backdrop")
"#,
    );
    assert_eq!(
        context.props.get("layout").and_then(Value::as_str),
        Some("carousel")
    );
    assert_eq!(
        context.props.get("responsive").and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        context.props.get("gap").and_then(Value::as_number),
        Some(16.0)
    );
    assert!(
        context
            .props
            .get("action")
            .and_then(Value::as_plan)
            .is_some()
    );

    let composite = evaluate_root(
        &library,
        r#"
root = CompositeCardBlock([p1, p2], "grid")
p1 = CompositeCardItem("pro", Text("text", "Pro Plan"), [Text("text", "Unlimited seats")], { price: MetricIndicatorWithStrikethrough("$49", "per month", "$65", { direction: "down", value: 25 }), button: Button("Upgrade", @ToAssistant("Upgrade to Pro"), "primary") })
p2 = CompositeCardItem("free", Text("text", "Free"))
"#,
    );
    let comp_items = composite
        .props
        .get("items")
        .and_then(Value::as_array)
        .expect("composite items");
    let p2 = comp_items[1].as_element().expect("p2");
    assert_eq!(
        p2.props
            .get("body")
            .and_then(Value::as_array)
            .map(|a| a.len()),
        Some(0)
    );
}

#[test]
fn row_configuration_matches_react_layout_rules() {
    assert_eq!(row_configuration(0, 2), Vec::<usize>::new());
    assert_eq!(row_configuration(1, 2), vec![1]);
    assert_eq!(row_configuration(2, 2), vec![2]);
    assert_eq!(row_configuration(3, 2), vec![2, 1]);
    assert_eq!(row_configuration(4, 2), vec![2, 2]);

    assert_eq!(row_configuration(2, 3), vec![2]);
    assert_eq!(row_configuration(3, 3), vec![3]);
    assert_eq!(row_configuration(4, 3), vec![2, 2]);
    assert_eq!(row_configuration(5, 3), vec![3, 2]);
    assert_eq!(row_configuration(6, 3), vec![3, 3]);
    assert_eq!(row_configuration(7, 3), vec![3, 2, 2]);
    assert_eq!(row_configuration(8, 3), vec![3, 2, 3]);
}

#[test]
fn with_item_context_merges_into_action_plan_and_legacy_actions() {
    assert!(
        with_item_context(&Value::Null, "Label", &[("itemIndex", Value::Number(0.0))]).is_none()
    );

    let plan = Value::Plan(Arc::new(ActionPlan {
        steps: vec![ActionStep::ContinueConversation {
            message: Value::string("Pick"),
            context: Some(Value::string("Base context")),
        }],
    }));
    let merged = with_item_context(
        &plan,
        "Revenue",
        &[
            ("itemIndex", Value::Number(1.0)),
            ("itemId", Value::string("rev")),
            ("itemTitle", Value::string("Revenue")),
        ],
    )
    .expect("merged plan");
    match &merged.steps[0] {
        ActionStep::ContinueConversation { message, context } => {
            assert_eq!(message.as_str(), Some("Pick"));
            let ctx_str = context
                .as_ref()
                .and_then(Value::as_str)
                .expect("context str");
            assert!(ctx_str.starts_with("Base context\nSelected item: "));
            assert!(ctx_str.contains("\"itemIndex\":1"));
            assert!(ctx_str.contains("\"itemId\":\"rev\""));
            assert!(ctx_str.contains("\"itemTitle\":\"Revenue\""));
        }
        other => panic!("unexpected step: {other:?}"),
    }

    let legacy_url = Value::Object(Arc::new(
        [
            ("type".to_owned(), Value::string("open_url")),
            ("url".to_owned(), Value::string("https://openui.dev")),
        ]
        .into_iter()
        .collect::<PropMap>(),
    ));
    let url_plan = with_item_context(&legacy_url, "Docs", &[("itemIndex", Value::Number(0.0))])
        .expect("legacy url plan");
    assert!(matches!(
        url_plan.steps.as_slice(),
        [ActionStep::OpenUrl { url }] if url == "https://openui.dev"
    ));
}

fn draw_view(
    view: &gpui::Entity<OpenUiView>,
    cx: &mut VisualTestContext,
    width: f32,
    height: f32,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    let view = view.clone();
    let _ = cx.draw(
        point(px(0.0), px(0.0)),
        size(px(width), px(height)),
        move |_, _| {
            div()
                .size_full()
                .debug_selector(|| ROOT_SELECTOR.to_owned())
                .child(view.clone())
        },
    );
    cx.debug_bounds(ROOT_SELECTOR)
}

fn assert_clean_and_painted(
    view: &gpui::Entity<OpenUiView>,
    cx: &mut VisualTestContext,
    bounds: Option<gpui::Bounds<gpui::Pixels>>,
    label: &str,
) {
    view.read_with(cx, |view, _cx| {
        assert!(
            view.errors().is_empty(),
            "{label}: eval errors: {:#?}",
            view.errors()
        );
        assert!(
            view.render_errors().is_empty(),
            "{label}: render errors: {:#?}",
            view.render_errors()
        );
        assert!(view.runtime().update().tree.is_some(), "{label}: no tree");
    });
    let bounds = bounds.unwrap_or_else(|| panic!("{label}: missing bounds"));
    assert!(
        bounds.size.width > px(0.0) && bounds.size.height > px(0.0),
        "{label}: empty bounds: {bounds:?}"
    );
}

#[gpui::test]
fn all_five_card_block_families_render_cleanly_in_grid_and_carousel(cx: &mut TestAppContext) {
    cx.update(|cx| init(cx, ThemeMode::Light));
    let library = default_library().expect("default library builds");
    let (view, cx) = cx.add_window_view(move |_, cx| OpenUiView::new(library, cx));

    let source = r###"
root = Stack([snippets, overviewGrid, overviewCarousel, contextGrid, contextCarousel, compositeGrid, visualGrid, visualCarousel], "column", "l")

snippets = SnippetCardBlock([
  SnippetCardItem("rev", Text("text", "ARR", "Recurring", "text", "sm"), Text("number", "$4.8M", "+12%", "metric", "sm")),
  SnippetCardItem("users", Text("text", "Active Users"), null)
], "grid", true, @ToAssistant("Inspect snippet"), "s")

overviewGrid = OverviewCardBlock([
  OverviewCardItem("spend", Text("text", "Spend", "Q4 total", "text", "sm"), MetricIndicatorInline("$1,522", "this month", { direction: "up", value: 12 })),
  OverviewCardItem("margin", Text("text", "Margin"), MetricIndicatorInline("64%", "gross", { direction: "up", value: 4 })),
  OverviewCardItem("churn", Text("text", "Churn"), MetricIndicatorInline("1.8%", "monthly", { direction: "down", value: 0.4 }))
], "grid")

overviewCarousel = OverviewCardBlock([
  OverviewCardItem("c1", Text("text", "Latency"), MetricIndicatorInline("42ms", "p95", { direction: "down", value: 8 })),
  OverviewCardItem("c2", Text("text", "Uptime"), MetricIndicatorInline("99.98%", "30d", { direction: "up", value: 0.1 }))
], "carousel", true, @ToAssistant("Inspect metric"), 12)

contextGrid = ContextCardBlock([
  ContextCardItem("weather", "Weather", "Sunny, **24 °C** all week with `clear` skies", "gray"),
  ContextCardItem("visa", Tag("ESTA", null, "sm", "success"), "Approved until 2028", null, "https://example.com/passport.png", "Passport")
], "grid", true, @ToAssistant("Inspect context"))

contextCarousel = ContextCardBlock([
  ContextCardItem("cc1", "Dining", "Try local bistros"),
  ContextCardItem("cc2", Tag("Tip", null, "sm", "info"), "Book ahead for Friday")
], "carousel")

compositeGrid = CompositeCardBlock([
  CompositeCardItem(
    "pro",
    Text("text", "Pro Plan", "For growing teams", "text", "md"),
    [
      MetricIndicatorInline("$49", "per seat", { direction: "up", value: 5 }),
      TagBlock([], ["SSO", "Audit logs", "Priority"], "sm"),
      ListBlock([ListItem("Unlimited seats", "Add teammates anytime")], null, "default"),
      BarChart(["Q1", "Q2", "Q3"], [Series("Usage", [40, 65, 90])])
    ],
    {
      price: MetricIndicatorWithStrikethrough("$49", "per month", "$65", { direction: "down", value: 25 }),
      button: Button("Select Pro", @ToAssistant("Select Pro"), "primary")
    }
  ),
  CompositeCardItem(
    "enterprise",
    Image("https://example.com/team.png", "Enterprise", 320, 120),
    [Text("text", "Custom SLA and dedicated support.")],
    { button: Button("Contact sales", @ToAssistant("Contact sales"), "secondary") }
  )
], "grid", true, @ToAssistant("Inspect tier"))

visualGrid = VisualCardBlock([
  VisualCardItem(Text("text", "Central Park", "Picnic spots", "text", "sm"), "park", "https://example.com/park.png", Tag("Free", null, "sm", "info"), "Park lawn"),
  VisualCardItem(Text("text", "Brooklyn Bridge", "Sunset walk", "text", "sm"), "bridge", null, Tag("Iconic", null, "sm", "neutral"), "Bridge")
], "grid", true, @ToAssistant("Explore landmark"))

visualCarousel = VisualCardBlock([
  VisualCardItem(Text("text", "Louvre", "Museum pass", "text", "sm"), "louvre", null, Tag("Art")),
  VisualCardItem(Text("text", "Eiffel Tower", "Evening view", "text", "sm"), "eiffel")
], "carousel")
"###;

    view.update(cx, |view, cx| view.set_source(source, false, cx));
    cx.run_until_parked();

    for frame in 0..2 {
        let bounds = draw_view(&view, cx, 960.0, 1800.0);
        assert_clean_and_painted(&view, cx, bounds, &format!("wide frame {frame}"));
    }

    // Also test narrow responsive width (340px)
    let narrow_bounds = draw_view(&view, cx, 340.0, 1800.0);
    assert_clean_and_painted(&view, cx, narrow_bounds, "narrow responsive frame");
}

#[gpui::test]
fn clicking_card_dispatches_action_with_item_context(cx: &mut TestAppContext) {
    cx.update(|cx| init(cx, ThemeMode::Light));
    let library = default_library().expect("default library builds");
    let captured: Rc<RefCell<Vec<(String, String, PropMap)>>> = Rc::new(RefCell::new(Vec::new()));
    let captured_ref = Rc::clone(&captured);

    let (view, cx) = cx.add_window_view(move |_, cx| {
        let mut view = OpenUiView::new(library, cx);
        view.set_on_event(move |event, _cx| {
            captured_ref.borrow_mut().push((
                event.event_type.to_string(),
                event.human_friendly_message.clone(),
                event.params.clone(),
            ));
        });
        view
    });

    let source = r#"
root = SnippetCardBlock([
  SnippetCardItem("rev-card", Text("text", "Revenue"), Text("number", "$4.82M")),
  SnippetCardItem("usr-card", Text("text", "Users"), Text("number", "12,400"))
], "grid", true, @ToAssistant("Open card details"))
"#;

    view.update(cx, |view, cx| view.set_source(source, false, cx));
    cx.run_until_parked();
    let bounds = draw_view(&view, cx, 800.0, 400.0);
    assert_clean_and_painted(&view, cx, bounds, "clickable snippet block");

    let card_1_bounds = cx
        .debug_bounds("snippet-card-root.SnippetCardBlock/items.1.SnippetCardItem-1")
        .expect("clickable second snippet card bounds");
    cx.simulate_click(card_1_bounds.center(), Modifiers::default());
    cx.run_until_parked();

    let events = captured.borrow();
    assert_eq!(events.len(), 1, "expected 1 action event on card click");
    let (event_type, message, params) = &events[0];
    assert_eq!(event_type, "continue_conversation");
    assert_eq!(message, "Open card details");
    let context = params
        .get("context")
        .and_then(|val| val.as_str())
        .expect("context string");
    assert!(context.contains("\"itemIndex\":1"), "got: {context}");
    assert!(
        context.contains("\"itemId\":\"usr-card\""),
        "got: {context}"
    );
    assert!(
        context.contains("\"itemValue\":\"12,400\""),
        "got: {context}"
    );
}

#[gpui::test]
fn overview_context_composite_and_visual_clicks_forward_item_context(cx: &mut TestAppContext) {
    cx.update(|cx| init(cx, ThemeMode::Dark));
    let library = default_library().expect("default library builds");
    let captured: Rc<RefCell<Vec<(String, String, PropMap)>>> = Rc::new(RefCell::new(Vec::new()));
    let captured_ref = Rc::clone(&captured);

    let (view, cx) = cx.add_window_view(move |_, cx| {
        let mut view = OpenUiView::new(library, cx);
        view.set_on_event(move |event, _cx| {
            captured_ref.borrow_mut().push((
                event.event_type.to_string(),
                event.human_friendly_message.clone(),
                event.params.clone(),
            ));
        });
        view
    });

    let source = r#"
root = Stack([ov, ctx, cmp, vis], "column", "m")
ov = OverviewCardBlock([
  OverviewCardItem("m1", Text("text", "MRR"), MetricIndicatorInline("$92k"))
], "grid", true, @ToAssistant("Inspect MRR"), "16px")
ctx = ContextCardBlock([
  ContextCardItem("c1", "Status", "Healthy", "gray")
], "grid", true, @ToAssistant("Inspect Status"), "1rem")
cmp = CompositeCardBlock([
  CompositeCardItem("p1", Text("text", "Starter"), [Text("text", "Entry tier")], { price: Text("number", "$19"), button: Button("Buy", @ToAssistant("Buy Starter")) })
], "grid", true, @ToAssistant("Inspect Starter"), "l")
vis = VisualCardBlock([
  VisualCardItem(Text("text", "Kyoto", "Temples"), "v1", null, Tag("Spring"))
], "grid", true, @ToAssistant("Explore Kyoto"))
"#;

    view.update(cx, |view, cx| view.set_source(source, false, cx));
    cx.run_until_parked();
    let bounds = draw_view(&view, cx, 900.0, 1400.0);
    assert_clean_and_painted(&view, cx, bounds, "dark clickable blocks");

    let ov_bounds = cx
        .debug_bounds(
            "overview-card-root.Stack/children.0.OverviewCardBlock/items.0.OverviewCardItem-0",
        )
        .expect("overview card 0");
    cx.simulate_click(ov_bounds.center(), Modifiers::default());

    let ctx_bounds = cx
        .debug_bounds(
            "context-card-root.Stack/children.1.ContextCardBlock/items.0.ContextCardItem-0",
        )
        .expect("context card 0");
    cx.simulate_click(ctx_bounds.center(), Modifiers::default());

    let vis_bounds = cx
        .debug_bounds("visual-card-root.Stack/children.3.VisualCardBlock/items.0.VisualCardItem-0")
        .expect("visual card 0");
    cx.simulate_click(vis_bounds.center(), Modifiers::default());

    cx.run_until_parked();

    let events = captured.borrow();
    assert_eq!(events.len(), 3, "expected 3 click events");
    assert!(
        events[0]
            .2
            .get("context")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.contains("\"itemMetricValue\":\"$92k\"")),
        "overview context: {:?}",
        events[0].2
    );
    assert!(
        events[1]
            .2
            .get("context")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.contains("\"itemBody\":\"Healthy\"")),
        "context card context: {:?}",
        events[1].2
    );
    assert!(
        events[2]
            .2
            .get("context")
            .and_then(|v| v.as_str())
            .is_some_and(
                |s| s.contains("\"itemTag\":\"Spring\"") && s.contains("\"itemBody\":\"Kyoto\"")
            ),
        "visual card context: {:?}",
        events[2].2
    );
}

#[gpui::test]
fn streaming_mode_disables_card_clicks(cx: &mut TestAppContext) {
    cx.update(|cx| init(cx, ThemeMode::Light));
    let library = default_library().expect("default library builds");
    let (view, cx) = cx.add_window_view(move |_, cx| OpenUiView::new(library, cx));

    let source = r#"
root = SnippetCardBlock([
  SnippetCardItem("s1", Text("text", "One"), Text("number", "1")),
  SnippetCardItem("s2", Text("text", "Two"), Text("number", "2"))
], "grid", true, @ToAssistant("Clicked"))
"#;
    view.update(cx, |view, cx| view.set_source(source, true, cx));
    cx.run_until_parked();
    let bounds = draw_view(&view, cx, 800.0, 400.0);
    let bounds = bounds.expect("bounds during streaming");
    assert!(bounds.size.width > px(0.0));
    assert!(
        cx.debug_bounds("snippet-card-root.SnippetCardBlock/items.0.SnippetCardItem-0")
            .is_none(),
        "clickable selector must not be attached while streaming"
    );
}

#[gpui::test]
fn clickable_card_supports_keyboard_enter_and_space_activation(cx: &mut TestAppContext) {
    cx.update(|cx| init(cx, ThemeMode::Light));
    let library = default_library().expect("default library builds");
    let captured: Rc<RefCell<Vec<openui_gpui::OpenUiEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let captured_ref = Rc::clone(&captured);

    let (view, cx) = cx.add_window_view(move |_, cx| {
        let mut view = OpenUiView::new(library, cx);
        view.set_on_event(move |event, _cx| captured_ref.borrow_mut().push(event.clone()));
        view
    });

    let source = r#"
root = ContextCardBlock([
  ContextCardItem("ctx-1", Tag("Alert", "warning"), "Review **pending** items", "gray")
], "grid", true, @ToAssistant("Open context item"))
"#;

    view.update(cx, |view, cx| view.set_source(source, false, cx));
    cx.run_until_parked();
    let bounds = draw_view(&view, cx, 800.0, 400.0);
    assert_clean_and_painted(&view, cx, bounds, "keyboard card");

    let card_bounds = cx
        .debug_bounds("context-card-root.ContextCardBlock/items.0.ContextCardItem-0")
        .expect("context card bounds");
    cx.simulate_click(card_bounds.center(), Modifiers::default());
    cx.run_until_parked();
    let _ = draw_view(&view, cx, 800.0, 400.0);

    cx.simulate_keystrokes("enter space");
    cx.run_until_parked();

    let events = captured.borrow();
    assert_eq!(
        events.len(),
        3,
        "expected 1 pointer click + Enter + Space on focused card"
    );
    assert!(
        events
            .iter()
            .all(|e| e.human_friendly_message == "Open context item")
    );
}
