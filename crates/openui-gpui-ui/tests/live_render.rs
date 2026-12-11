//! Live headless render tests for the default OpenUI component library.
//!
//! These tests build the real `openui` library, mount an [`OpenUiView`] in a
//! GPUI test window and actually lay out and paint the catalog across several
//! frames. They are intentionally assertion-light about appearance: fonts and
//! antialiasing differ per platform, so the checks are that every registered
//! component survives layout/paint without panicking, that the view produces a
//! non-empty tree, and that the root has non-zero painted bounds.

use gpui::prelude::*;
use gpui::{Entity, TestAppContext, VisualTestContext, div, point, px, size};
use openui_gpui::OpenUiView;
use openui_gpui_ui::{ThemeMode, default_library, init};

const ROOT_SELECTOR: &str = "openui-live-root";

macro_rules! mount {
    ($cx:ident) => {{
        $cx.update(|cx| init(cx, ThemeMode::Light));
        let library = default_library().expect("default library builds");
        $cx.add_window_view(move |_, cx| OpenUiView::new(library, cx))
    }};
}

/// Lays out and paints the view at a fixed size, returning the painted root
/// bounds. The wrapper carries a debug selector so the test can prove the tree
/// reached layout with a non-zero size.
fn paint(
    view: &Entity<OpenUiView>,
    cx: &mut VisualTestContext,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    let view = view.clone();
    let _ = cx.draw(
        point(px(0.0), px(0.0)),
        size(px(960.0), px(1600.0)),
        move |_, _| {
            div()
                .size_full()
                .debug_selector(|| ROOT_SELECTOR.to_owned())
                .child(view.clone())
        },
    );
    cx.debug_bounds(ROOT_SELECTOR)
}

fn assert_clean(view: &Entity<OpenUiView>, cx: &mut VisualTestContext, context: &str) {
    view.read_with(cx, |view, _cx| {
        assert!(
            view.errors().is_empty(),
            "{context}: evaluation errors: {:#?}",
            view.errors()
        );
        assert!(
            view.render_errors().is_empty(),
            "{context}: render errors: {:#?}",
            view.render_errors()
        );
        assert!(
            view.runtime().update().tree.is_some(),
            "{context}: the runtime has no tree"
        );
    });
}

fn assert_painted(bounds: Option<gpui::Bounds<gpui::Pixels>>, context: &str) {
    let bounds = bounds.unwrap_or_else(|| panic!("{context}: root was not laid out"));
    assert!(
        bounds.size.width > px(0.0) && bounds.size.height > px(0.0),
        "{context}: root bounds are empty: {bounds:?}"
    );
}

/// One program that reaches every catalog group: layout, content, navigation,
/// forms, media, tables and all four chart types (including a donut).
const CATALOG: &str = r###"
$open = false
$name = ""
root = Stack([layout, content, forms, media, data, charts], "column", "l")

layout = Card([layoutHeader, section, tabs, accordion, list, separator, hiddenModal, openModal])
layoutHeader = CardHeader("Layout", "Stack, Card, SectionBlock, Tabs, Accordion, Modal")
section = SectionBlock([secOne, secTwo], false)
secOne = SectionItem("one", "Section one", [secOneText])
secOneText = TextContent("Sections render body content.")
secTwo = SectionItem("two", "Section two", [secTwoText])
secTwoText = TextContent("Foldable sections render too.")
tabs = Tabs([tabA, tabB], "pill")
tabA = TabItem("a", "Alpha", [tabAText])
tabAText = TextContent("The first tab panel.")
tabB = TabItem("b", "Beta", [tabBText])
tabBText = TextContent("The second tab panel.")
accordion = Accordion([accA, accB])
accA = AccordionItem("a", "Accordion one", [accAText])
accAText = TextContent("First accordion body.")
accB = AccordionItem("b", "Accordion two", [accBText])
accBText = TextContent("Second accordion body.")
hiddenModal = Modal("Hidden", [hiddenBody], $open)
list = ListBlock([listOne, listTwo])
listOne = ListItem("First row", "With a supporting line")
listTwo = ListItem("Second row", "And another")
separator = Separator()
hiddenBody = TextContent("This modal starts closed.")
openModal = Modal("Open", [openBody], true, "sm")
openBody = TextContent("This modal is open.")

content = Card([contentHeader, textContent, markdown, text, code, callout, textCallout, tags, tag, metrics, followUps])
contentHeader = CardHeader("Content", "Rich text, badges, metrics and follow-ups")
textContent = TextContent("# Heading\n\nBody with **bold**, *italic* and `code`.")
markdown = MarkDownRenderer("## Markdown\n\n- one\n- two")
text = Text("text", "Hello world", "Subtext", "metric", "lg", "Legacy")
code = CodeBlock("rust", "fn main() { println!(\"hi\"); }")
callout = Callout("warning", "Heads up", "A warning body.")
textCallout = TextCallout("success", "Done", "The task completed.")
tags = TagBlock([], ["alpha", "beta", "gamma"], "md")
tag = Tag("stable", "green", "sm", "success")
metrics = Stack([metric, struck], "row", "m")
metric = MetricIndicatorInline("42", "units", { direction: "up", value: 5 })
struck = MetricIndicatorWithStrikethrough("42", "units", "38", { direction: "up", value: 10 })
followUps = FollowUpBlock([], [followOne, followTwo])
followOne = FollowUpItem("Tell me more")
followTwo = FollowUpItem("Compare options")

forms = Card([formsHeader, label, form])
formsHeader = CardHeader("Forms", "Every control in the catalog")
label = Label("A plain field label")
form = Form("demo", buttons, [nameControl, bioControl, selectControl, radioControl, checkControl, switchControl, chipsControl, cardsControl, sliderControl])
nameControl = FormControl("Name", nameInput, "Your full name")
nameInput = Input("name", "Ada", "text", { required: true }, $name)
bioControl = FormControl("Bio", bioInput)
bioInput = TextArea("bio", "Tell us", 3, {}, "Short")
selectControl = FormControl("Month", monthSelect)
monthOptions = [SelectItem("may", "May"), SelectItem("jun", "June")]
monthSelect = Select("month", monthOptions, "Pick", {}, "jun", "medium")
radioControl = FormControl("Plan", radioGroup)
radioGroup = RadioGroup("plan", [radioA, radioB], [], {}, "a")
radioA = RadioItem("Plan A", "The first plan", "a")
radioB = RadioItem("Plan B", "The second plan", "b")
checkControl = FormControl("Features", checkGroup)
checkGroup = CheckBoxGroup("features", [checkA, checkB])
checkA = CheckBoxItem("Fast", "Fast mode", "fast", true)
checkB = CheckBoxItem("Safe", "Safe mode", "safe")
switchControl = FormControl("Preferences", switchGroup)
switchGroup = SwitchGroup("prefs", [switchA])
switchA = SwitchItem("email", "Email", "Weekly digest", true)
chipsControl = FormControl("Size", chips)
chips = Chips("size", [chipA, chipB], [], "single", {}, "s")
chipA = ChipItem("s", "Small")
chipB = ChipItem("l", "Large")
cardsControl = FormControl("Tier", optionCards)
optionCards = OptionCards("tier", "single", [cardA, cardB], {}, "pro")
cardA = OptionCard("free", "Free", "For one person")
cardB = OptionCard("pro", "Pro", "For teams")
sliderControl = FormControl("Budget", slider)
slider = Slider("budget", "continuous", 0, 100, 5, [40], "Budget")
buttons = Buttons([submit])
submit = Button("Submit", @ToAssistant("submit the form"), "primary")

media = Card([mediaHeader, image, imageBlock, steps])
mediaHeader = CardHeader("Media", "Images and steps")
image = Image("A gradient placeholder")
imageBlock = ImageBlock("https://example.com/missing.png", "Remote image", 320, 160)
steps = Steps([stepOne, stepTwo])
stepOne = StepsItem("Sign up", "Create an account")
stepTwo = StepsItem("Invite", "Add teammates")

data = Card([dataHeader, table])
dataHeader = CardHeader("Table", "Column-first data")
table = Table([channelCol, revenueCol, shareCol])
channelCol = Col("Channel", ["Direct", "Partner", "Services"])
revenueCol = Col("Revenue", ["2.10", "1.42", "1.30"], "number")
shareCol = Col("Share", ["44", "29", "27"], "number")

charts = Card([chartsHeader, chartModels, bar, line, area, pie, donut])
chartsHeader = CardHeader("Charts", "Bar, line, area and both pie variants")
chartModels = Stack([point, slice], "row", "m")
point = Point(1, 2, 3)
slice = Slice("A", 10)
bar = BarChart(["A", "B", "C"], [seriesOne, seriesTwo], "stacked", "Category", "Value", 220, 2)
line = LineChart(["A", "B", "C"], [seriesOne], "natural", "Category", "Value", 200)
area = AreaChart(["A", "B", "C"], [seriesTwo], "step", "Category", "Value", 200)
pie = PieChart(["A", "B"], [60, 40], "pie")
donut = PieChart(["A", "B"], [55, 45], "donut", "semiCircular")
seriesOne = Series("Alpha", [1, 2, 3])
seriesTwo = Series("Beta", [3, 2, 1])
"###;

#[gpui::test]
fn the_whole_catalog_lays_out_and_paints_without_panicking(cx: &mut TestAppContext) {
    let (view, cx) = mount!(cx);

    view.update(cx, |view, cx| view.set_source(CATALOG, false, cx));
    cx.run_until_parked();

    // Paint several frames so retained widgets, hover state and deferred
    // effects all run at least once.
    let mut bounds = None;
    for frame in 0..3 {
        bounds = paint(&view, cx);
        assert_clean(&view, cx, &format!("frame {frame}"));
    }
    assert_painted(bounds, "catalog");
}

#[gpui::test]
fn long_pill_tabs_lay_out_in_a_narrow_card(cx: &mut TestAppContext) {
    let (view, cx) = mount!(cx);
    let source = r#"
root = Card([tabs])
tabs = Tabs([one, two, three], "pill")
one = TabItem("one", "Tranquil Stays", [oneText])
two = TabItem("two", "Mountain Hideaways", [twoText])
three = TabItem("three", "Seaside Cottages", [threeText])
oneText = TextContent("One")
twoText = TextContent("Two")
threeText = TextContent("Three")
"#;
    view.update(cx, |view, cx| view.set_source(source, false, cx));
    cx.run_until_parked();

    // A narrow card forces the tab bar into its overflow path.
    for _ in 0..3 {
        let render_view = view.clone();
        let _ = cx.draw(
            point(px(0.0), px(0.0)),
            size(px(320.0), px(480.0)),
            move |_, _| {
                div()
                    .size_full()
                    .debug_selector(|| ROOT_SELECTOR.to_owned())
                    .child(render_view.clone())
            },
        );
        assert_clean(&view, cx, "narrow tabs");
        assert_painted(cx.debug_bounds(ROOT_SELECTOR), "narrow tabs");
    }
}

/// The same program streamed in mid-token pieces, then edited. Streaming uses
/// the partial parser, so this exercises incomplete trees reaching layout.
#[gpui::test]
fn streaming_then_editing_repaints_without_panicking(cx: &mut TestAppContext) {
    let (view, cx) = mount!(cx);

    view.update(cx, |view, cx| view.set_source("root = Stack([", true, cx));
    for chunk in [
        "card])",
        r#"
card = Card([heading, body"#,
        ", chart])",
        r#"
heading = CardHeader("Live")"#,
        r#"
body = TextContent("Streaming **works**.")"#,
        r#"
chart = BarChart(["A", "B"], [series])"#,
        r#"
series = Series("S", [1, 2])"#,
    ] {
        view.update(cx, |view, cx| view.push_chunk(chunk, cx));
        let bounds = paint(&view, cx);
        assert!(
            view.read_with(cx, |view, _cx| view.is_streaming()),
            "the view stays in streaming mode"
        );
        assert_painted(bounds, "streaming frame");
    }
    view.update(cx, |view, cx| view.finish_stream(cx));
    let bounds = paint(&view, cx);
    assert_clean(&view, cx, "after stream");
    assert_painted(bounds, "after stream");

    view.update(cx, |view, cx| {
        view.apply_edit(r#"heading = CardHeader("Edited")"#, cx);
    });
    let bounds = paint(&view, cx);
    assert_clean(&view, cx, "after edit");
    assert_painted(bounds, "after edit");
    view.read_with(cx, |view, _cx| {
        let heading = view
            .runtime()
            .element_for("heading")
            .expect("heading after edit");
        assert!(
            heading
                .props
                .get("title")
                .and_then(|value: &openui_gpui::Value| value.as_str())
                == Some("Edited"),
            "the edit reached the rendered tree"
        );
    });
}

#[gpui::test]
fn callout_markdown_and_card_direction_fallback_render_cleanly(cx: &mut TestAppContext) {
    let (view, cx) = mount!(cx);
    view.update(cx, |view, cx| {
        view.set_source(
            r#"root = Card([tc, c], "column", "l")
tc = TextCallout("info", "Chart Insights Summary", "The **Area Chart** highlights Tauri and the **Donut Chart** shows share.")
c = Callout("success", "Note with *emphasis*", "Use `BarChart` or [docs](https://openui.com).")
"#,
            false,
            cx,
        );
    });
    let bounds = paint(&view, cx);
    assert_painted(bounds, "callout markdown and card fallback");
    view.read_with(cx, |view, _cx| {
        assert!(
            view.render_errors().is_empty(),
            "unexpected render errors: {:#?}",
            view.render_errors()
        );
        assert!(
            view.runtime().update().tree.is_some(),
            "runtime should still build a rendered tree"
        );
    });
}

#[gpui::test]
fn donut_chart_inner_hover_paints_cleanly_without_center_total(cx: &mut TestAppContext) {
    let (view, cx) = mount!(cx);
    view.update(cx, |view, cx| {
        view.set_source(
            r#"root = Card([donut])
donut = PieChart(["Product", "Services", "Partners"], [61, 27, 12], "donut")
"#,
            false,
            cx,
        );
    });
    let bounds = paint(&view, cx).expect("donut chart bounds");
    assert_clean(&view, cx, "donut initial");

    // Hover in the inner track ring of the donut (between hole_radius and inner_radius).
    // Plot width is roughly 62% of the card; center is near left + 31% width, mid-height.
    let inner_hover_pos = point(
        bounds.left() + bounds.size.width * 0.30,
        bounds.top() + bounds.size.height * 0.36,
    );
    cx.simulate_mouse_move(inner_hover_pos, None, gpui::Modifiers::default());
    let bounds_after = paint(&view, cx);
    assert_painted(bounds_after, "donut inner hover");
    assert_clean(&view, cx, "donut inner hover");
}

#[gpui::test]
fn tag_block_accepts_upstream_and_legacy_argument_orders(cx: &mut TestAppContext) {
    let (view, cx) = mount!(cx);
    view.update(cx, |view, cx| {
        view.set_source(
            r#"root = Card([tbUpstream, tbTagsWithSize, tbLegacy, tbExtraString])
tbUpstream = TagBlock(["Rust", "GPUI"], "sm")
tbTagsWithSize = TagBlock([Tag("Native", null, "sm", "success"), Tag("Fast")], "lg")
tbLegacy = TagBlock([], ["alpha", "beta", "gamma"], "md")
tbExtraString = TagBlock(["primary"], "secondary")
"#,
            false,
            cx,
        );
    });
    assert_painted(paint(&view, cx), "tag block variants");
    assert_clean(&view, cx, "tag block variants");
}

#[gpui::test]
fn duplicate_option_values_and_list_images_paint_cleanly(cx: &mut TestAppContext) {
    let (view, cx) = mount!(cx);
    view.update(cx, |view, cx| {
        view.set_source(
            r#"root = Card([form, list])
form = Form("dup-form", btns, [chipsCtrl, cardsCtrl])
chipsCtrl = FormControl("Chips", Chips("c", [ChipItem("", "First"), ChipItem("", "Second")], null, "multiple"))
cardsCtrl = FormControl("Cards", OptionCards("o", "single", [OptionCard("", "A", "First"), OptionCard("", "B", "Second")]))
btns = Buttons([Button("Done", @ToAssistant("done"), "primary")])
list = ListBlock([ListItem("Row 1", "Sub", { src: "https://example.com/a.png", alt: "A" }), ListItem("Row 2", "Sub", { src: "https://example.com/b.png", alt: "B" })], "image")
"#,
            false,
            cx,
        );
    });
    assert_painted(paint(&view, cx), "duplicate option values and list images");
    assert_clean(&view, cx, "duplicate option values and list images");
}
