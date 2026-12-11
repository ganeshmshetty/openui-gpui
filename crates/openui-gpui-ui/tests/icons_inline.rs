//! Tests for icons catalog, SVG path parsing, and inline card primitives:
//! `Icon`, `IconButton`, `InlineHeader`, `BoldText`, `IconText`, `ImageText`, `ImageTextLarge`.

use std::sync::{Arc, Mutex};

use gpui::prelude::*;
use gpui::{Entity, MouseButton, TestAppContext, VisualTestContext, div, point, px, size};
use openui_gpui::OpenUiView;
use openui_gpui_ui::components::icons::{
    SvgPathCommand, SvgShape, catalog_entries, get_fallback_icon_name, lookup_icon_svg,
    lucide_icon_count, parse_svg_path, parse_svg_shapes, to_kebab_icon_candidates,
};
use openui_gpui_ui::{ThemeMode, default_library, init};

const ROOT_SELECTOR: &str = "openui-icons-inline-root";

fn signature(library: &openui_gpui::OpenUiLibrary, name: &str) -> String {
    library
        .library()
        .component(name)
        .map(|component| component.signature.clone())
        .unwrap_or_default()
}

#[test]
fn registers_all_seven_components_with_reference_signatures() {
    let library = default_library().expect("default library builds cleanly");

    assert_eq!(
        signature(&library, "Icon"),
        "Icon(name: string, category?: string)"
    );
    assert_eq!(
        signature(&library, "IconButton"),
        "IconButton(name: string, icon: Icon, action?: action, variant?: \"primary\" | \"secondary\" | \"tertiary\", size?: \"extra-small\" | \"small\" | \"medium\" | \"large\", shape?: \"square\" | \"circle\")"
    );
    assert_eq!(
        signature(&library, "InlineHeader"),
        "InlineHeader(heading: string, description?: string)"
    );
    assert_eq!(
        signature(&library, "BoldText"),
        "BoldText(variant?: \"text\" | \"number\", value: string, subtext?: string, subtextVariant?: \"text\" | \"number\" | \"metric\", size?: \"xs\" | \"sm\" | \"md\" | \"lg\")"
    );
    assert_eq!(
        signature(&library, "IconText"),
        "IconText(icon: Icon, iconVariant?: \"neutral\" | \"info\" | \"success\" | \"warning\" | \"danger\" | \"inverted\" | \"filled\" | \"soft\", iconSize?: \"xs\" | \"s\" | \"m\" | \"l\" | \"xl\" | \"sm\" | \"md\" | \"lg\", title: string, subtitle?: string, bold?: boolean, layout?: \"horizontal\" | \"vertical\")"
    );
    assert_eq!(
        signature(&library, "ImageText"),
        "ImageText(src: string, alt?: string, title: string, subtitle?: string, bold?: boolean, layout?: \"horizontal\" | \"vertical\", imageSize?: number)"
    );
    assert_eq!(
        signature(&library, "ImageTextLarge"),
        "ImageTextLarge(src: string, alt?: string, title: string, subtitle?: string, bold?: boolean)"
    );
}

#[test]
fn kebab_icon_candidates_match_react_normalization() {
    assert_eq!(
        to_kebab_icon_candidates("CircleCheck"),
        vec!["circle-check"]
    );
    assert_eq!(
        to_kebab_icon_candidates("ArrowUp10"),
        vec!["arrow-up-10", "arrow-up-1-0"]
    );
    assert_eq!(to_kebab_icon_candidates("Axis3d"), vec!["axis-3d"]);
    assert_eq!(
        to_kebab_icon_candidates("Grid2x2"),
        vec!["grid-2x-2", "grid-2x2", "grid-2-x-2"]
    );
    assert_eq!(to_kebab_icon_candidates("HTMLParser"), vec!["html-parser"]);
    assert_eq!(
        to_kebab_icon_candidates("  circle_check  "),
        vec!["circle-check"]
    );
}

#[test]
fn icon_lookup_handles_exact_permutations_prefixes_and_category_fallbacks() {
    assert_eq!(lucide_icon_count(), 1825);

    // Exact matches
    let (name, svg) = lookup_icon_svg("circle-check", None);
    assert_eq!(name, "circle-check");
    assert!(!svg.is_empty());

    // PascalCase / digit split
    let (name, _) = lookup_icon_svg("ArrowUp10", None);
    assert_eq!(name, "arrow-up-1-0");

    let (name, _) = lookup_icon_svg("Grid2x2", None);
    assert_eq!(name, "grid-2x2");

    // Word permutation preserves exact priority for real keys
    let (exact_name, _) = lookup_icon_svg("arrow-down-up", None);
    assert_eq!(exact_name, "arrow-down-up");
    let (perm_name, _) = lookup_icon_svg("check-circle", None);
    assert_eq!(perm_name, "circle-check");

    // Prefix fallback (longest prefix first)
    let (prefix_name, _) = lookup_icon_svg("circle-check-custom-variant", None);
    assert_eq!(prefix_name, "circle-check");
    let (prefix_name2, _) = lookup_icon_svg("rocket-ship-deluxe", None);
    assert_eq!(prefix_name2, "rocket");

    // Category fallbacks
    assert_eq!(get_fallback_icon_name(Some("finance")), "dollar-sign");
    assert_eq!(get_fallback_icon_name(Some("  CHARTS  ")), "chart-line");
    assert_eq!(get_fallback_icon_name(Some("unknown")), "circle-dot");
    assert_eq!(get_fallback_icon_name(None), "circle-dot");

    let (cat_name, cat_svg) = lookup_icon_svg("totally-nonexistent-icon", Some("finance"));
    assert_eq!(cat_name, "dollar-sign");
    assert!(!cat_svg.is_empty());

    let (emoji_name, emoji_svg) = lookup_icon_svg("totally-nonexistent-icon", Some("emoji"));
    assert_eq!(emoji_name, "face-slightly-smiling");
    assert!(!emoji_svg.is_empty());

    let (layout_name, layout_svg) = lookup_icon_svg("totally-nonexistent-icon", Some("layout"));
    assert_eq!(layout_name, "layout-grid");
    assert!(!layout_svg.is_empty());

    // Default fallback
    let (default_name, default_svg) = lookup_icon_svg("totally-nonexistent-icon", None);
    assert_eq!(default_name, "circle-dot");
    assert!(!default_svg.is_empty());
}

#[test]
fn svg_path_parser_supports_all_commands_and_edge_cases() {
    let d = "M1 2 3 4 m5-6 7 8 H9 h1 V2 v-3 C1 2 3 4 5 6 c1 2 3 4 5 6 S7 8 9 10 s1 2 3 4 Q1 2 3 4 q1 2 3 4 T5 6 t1 2 A4 5 15 016 7 a2.5 2.5 0 00-1.5 1.5 Z z";
    let cmds = parse_svg_path(d);
    assert_eq!(
        cmds,
        vec![
            SvgPathCommand::MoveTo {
                abs: true,
                x: 1.0,
                y: 2.0
            },
            SvgPathCommand::LineTo {
                abs: true,
                x: 3.0,
                y: 4.0
            },
            SvgPathCommand::MoveTo {
                abs: false,
                x: 5.0,
                y: -6.0
            },
            SvgPathCommand::LineTo {
                abs: false,
                x: 7.0,
                y: 8.0
            },
            SvgPathCommand::HorizontalLineTo { abs: true, v: 9.0 },
            SvgPathCommand::HorizontalLineTo { abs: false, v: 1.0 },
            SvgPathCommand::VerticalLineTo { abs: true, v: 2.0 },
            SvgPathCommand::VerticalLineTo {
                abs: false,
                v: -3.0
            },
            SvgPathCommand::CurveTo {
                abs: true,
                x1: 1.0,
                y1: 2.0,
                x2: 3.0,
                y2: 4.0,
                x: 5.0,
                y: 6.0
            },
            SvgPathCommand::CurveTo {
                abs: false,
                x1: 1.0,
                y1: 2.0,
                x2: 3.0,
                y2: 4.0,
                x: 5.0,
                y: 6.0
            },
            SvgPathCommand::SmoothCurveTo {
                abs: true,
                x2: 7.0,
                y2: 8.0,
                x: 9.0,
                y: 10.0
            },
            SvgPathCommand::SmoothCurveTo {
                abs: false,
                x2: 1.0,
                y2: 2.0,
                x: 3.0,
                y: 4.0
            },
            SvgPathCommand::QuadTo {
                abs: true,
                x1: 1.0,
                y1: 2.0,
                x: 3.0,
                y: 4.0
            },
            SvgPathCommand::QuadTo {
                abs: false,
                x1: 1.0,
                y1: 2.0,
                x: 3.0,
                y: 4.0
            },
            SvgPathCommand::SmoothQuadTo {
                abs: true,
                x: 5.0,
                y: 6.0
            },
            SvgPathCommand::SmoothQuadTo {
                abs: false,
                x: 1.0,
                y: 2.0
            },
            SvgPathCommand::ArcTo {
                abs: true,
                rx: 4.0,
                ry: 5.0,
                x_rot: 15.0,
                large_arc: false,
                sweep: true,
                x: 6.0,
                y: 7.0
            },
            SvgPathCommand::ArcTo {
                abs: false,
                rx: 2.5,
                ry: 2.5,
                x_rot: 0.0,
                large_arc: false,
                sweep: false,
                x: -1.5,
                y: 1.5
            },
            SvgPathCommand::Close,
            SvgPathCommand::Close,
        ]
    );

    // Adjacent decimals & scientific notation
    let decimals = parse_svg_path("M.5.25 L1e1-2.5");
    assert_eq!(
        decimals,
        vec![
            SvgPathCommand::MoveTo {
                abs: true,
                x: 0.5,
                y: 0.25
            },
            SvgPathCommand::LineTo {
                abs: true,
                x: 10.0,
                y: -2.5
            },
        ]
    );

    // Malformed inputs never panic
    assert!(parse_svg_path("").is_empty());
    assert!(parse_svg_path("123 ??? M NaN Infinity").is_empty());
}

#[test]
fn svg_shape_parser_supports_all_lucide_geometry_tags() {
    let markup = concat!(
        r#"<path d="M2 12h20" opacity="0.2"/>"#,
        r#"<circle cx="7.5" cy="7.5" r=".5" fill="currentColor"/>"#,
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/>"#,
        r#"<line x1="1" y1="2" x2="23" y2="22"/>"#,
        r#"<polyline points="4 12 10 18 20 6"/>"#,
        r#"<polygon points="12,2 22,20 2,20"/>"#,
        r#"<ellipse cx="12" cy="12" rx="8" ry="4"/>"#,
    );
    let shapes = parse_svg_shapes(markup);
    assert_eq!(shapes.len(), 7);
    assert!(matches!(shapes[0], SvgShape::Path { opacity, .. } if (opacity - 0.2).abs() < 1e-5));
    assert!(matches!(shapes[1], SvgShape::Circle { filled: true, .. }));
    assert!(matches!(shapes[2], SvgShape::Rect { rx, ry, .. } if rx == 2.0 && ry == 2.0));
    assert!(matches!(shapes[3], SvgShape::Line { .. }));
    assert!(matches!(
        shapes[4],
        SvgShape::Polyline { closed: false, .. }
    ));
    assert!(matches!(shapes[5], SvgShape::Polyline { closed: true, .. }));
    assert!(matches!(shapes[6], SvgShape::Ellipse { .. }));

    // Parse all 1,825 icons in the catalog cleanly without panics or empty shapes
    let mut prev_name = "";
    for &(icon_name, inner) in catalog_entries() {
        assert!(
            prev_name < icon_name,
            "catalog must be strictly sorted: {prev_name} vs {icon_name}"
        );
        prev_name = icon_name;
        assert!(
            !parse_svg_shapes(inner).is_empty(),
            "{icon_name} should produce parsed SVG shapes"
        );
    }

    // All 43 React categoryFallbacks resolve to valid non-empty icons
    for category in [
        "accessibility",
        "account",
        "animals",
        "arrows",
        "brands",
        "buildings",
        "charts",
        "communication",
        "connectivity",
        "cursors",
        "design",
        "development",
        "devices",
        "emoji",
        "files",
        "finance",
        "food-beverage",
        "gaming",
        "home",
        "layout",
        "mail",
        "math",
        "medical",
        "multimedia",
        "nature",
        "navigation",
        "notifications",
        "people",
        "photography",
        "science",
        "seasons",
        "security",
        "shapes",
        "shopping",
        "social",
        "sports",
        "sustainability",
        "text",
        "time",
        "tools",
        "transportation",
        "travel",
        "weather",
    ] {
        let (resolved, svg) = lookup_icon_svg("definitely-missing-icon-xyz", Some(category));
        assert!(
            !parse_svg_shapes(svg).is_empty(),
            "category {category} resolved to {resolved} with empty shapes"
        );
    }
}

const ICONS_INLINE_PROGRAM: &str = r#"
root = Stack([
  hdr,
  hdrNoDesc,
  iconRow,
  btnRow,
  boldRow,
  iconTextRow,
  imgTextRow,
  imgLarge
], "column", "m")

hdr = InlineHeader("Overview", "Key metrics and quick actions")
hdrNoDesc = InlineHeader("Compact Header")

iconRow = Stack([iCheck, iFallback, iEmoji, iScatter], "row", "s")
iCheck = Icon("circle-check")
iFallback = Icon("unknown-widget-icon", "finance")
iEmoji = Icon("unknown-emoji", "emoji")
iScatter = Icon("chart-scatter")

btnRow = Stack([bPrimary, bSecondary, bTertiary, bCircle], "row", "s")
bPrimary = IconButton("Approve", iCheck, @Run(approveItem), "primary", "medium", "square")
bSecondary = IconButton("Rocket", iRocket, @ToAssistant("Launch"), "secondary", "small", "square")
bTertiary = IconButton("Alert", iAlert, null, "tertiary", "extra-small", "square")
bCircle = IconButton("Search", iSearch, null, "secondary", "large", "circle")
iRocket = Icon("rocket", "travel")
iAlert = Icon("triangle-alert", "security")
iSearch = Icon("search")

boldRow = Stack([bt1, bt2, bt3, bt4], "row", "m")
bt1 = BoldText("text", "Revenue", "Month to date", "text", "sm")
bt2 = BoldText("number", "$48,920", "+12.4%", "metric", "lg")
bt3 = BoldText("number", "1.8%", "-0.4%", "metric", "xs")
bt4 = BoldText("text", "Plain Bold")

iconTextRow = Stack([it1, it2, it3, it4], "row", "m")
it1 = IconText(iCheck, "success", "l", "Verified", "All checks passed", true, "horizontal")
it2 = IconText(iAlert, "warning", "m", "Attention", "2 pending reviews", false, "horizontal")
it3 = IconText(iFallback, "filled", "s", "Revenue", "Q4 total", true, "vertical")
it4 = IconText(iRocket, "inverted", "xl", "Launch Ready")

imgTextRow = Stack([im1, im2], "row", "m")
im1 = ImageText("", null, "Widget Pro", "In stock", true, "horizontal", 44)
im2 = ImageText("", "Thumbnail alt", "Widget Mini", "Backordered", false, "vertical")

imgLarge = ImageTextLarge("", null, "Featured Release", "Full-width banner card header", true)
"#;

fn mount(cx: &mut TestAppContext, mode: ThemeMode) -> (Entity<OpenUiView>, &mut VisualTestContext) {
    cx.update(|cx| init(cx, mode));
    let library = default_library().expect("default library builds");
    cx.add_window_view(move |_, cx| OpenUiView::new(library, cx))
}

fn paint(
    view: &Entity<OpenUiView>,
    cx: &mut VisualTestContext,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    let view = view.clone();
    let _ = cx.draw(
        point(px(0.0), px(0.0)),
        size(px(960.0), px(1200.0)),
        move |_, _| {
            div()
                .size_full()
                .debug_selector(|| ROOT_SELECTOR.to_owned())
                .child(view.clone())
        },
    );
    cx.debug_bounds(ROOT_SELECTOR)
}

#[gpui::test]
fn icons_and_inline_components_render_cleanly_in_light_and_dark_themes(cx: &mut TestAppContext) {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let (view, cx) = mount(cx, mode);
        view.update(cx, |view, cx| {
            view.set_source(ICONS_INLINE_PROGRAM, false, cx)
        });
        cx.run_until_parked();

        for frame in 0..2 {
            let bounds = paint(&view, cx);
            view.read_with(cx, |view, _cx| {
                assert!(
                    view.errors().is_empty(),
                    "{mode:?} frame {frame}: eval errors: {:#?}",
                    view.errors()
                );
                assert!(
                    view.render_errors().is_empty(),
                    "{mode:?} frame {frame}: render errors: {:#?}",
                    view.render_errors()
                );
                assert!(view.runtime().update().tree.is_some());
            });
            let bounds = bounds.expect("root should be painted");
            assert!(bounds.size.width > px(0.0) && bounds.size.height > px(0.0));
        }
    }
}

#[gpui::test]
fn icon_button_click_dispatches_action(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx, ThemeMode::Light);
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = Arc::clone(&events);

    view.update(cx, |view, cx| {
        view.set_on_event(move |event, _cx| {
            events_sink.lock().unwrap().push(format!("{event:?}"));
        });
        view.set_source(
            r#"
root = Stack([btn], "row", "s")
btn = IconButton("Approve", icon, @ToAssistant("Approved item"), "primary", "medium", "square")
icon = Icon("circle-check")
"#,
            false,
            cx,
        );
    });
    cx.run_until_parked();

    let _ = paint(&view, cx);
    let btn_bounds = cx
        .debug_bounds("openui-icon-button-Approve")
        .expect("IconButton should have painted bounds");

    cx.simulate_mouse_move(btn_bounds.center(), None, gpui::Modifiers::none());
    cx.simulate_mouse_down(
        btn_bounds.center(),
        MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        btn_bounds.center(),
        MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();

    let recorded = events.lock().unwrap();
    assert_eq!(
        recorded.len(),
        1,
        "expected 1 action event, got {recorded:?}"
    );
    assert!(
        recorded[0].contains("Approved item"),
        "expected ToAssistant/ContinueConversation payload, got {:?}",
        recorded[0]
    );
}

#[gpui::test]
fn icon_button_supports_keyboard_enter_space_and_is_inert_while_streaming(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx, ThemeMode::Light);
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = Arc::clone(&events);

    let program = r#"
root = Stack([btn, code, tag, follow], "column", "s")
btn = IconButton("Approve", icon, @ToAssistant("Keyboard approved"), "primary", "medium", "square")
icon = Icon("circle-check")
code = CodeBlock("rust", "let x = 42;")
tag = Tag("Very long tag label that should truncate cleanly without clipping its icon", "info", "sm")
follow = FollowUpBlock([FollowUpItem("Next step", @ToAssistant("Follow up"))])
"#;

    // 1. Streaming mode disables IconButton & FollowUpBlock actions.
    view.update(cx, |view, cx| {
        view.set_on_event(move |event, _cx| {
            events_sink.lock().unwrap().push(format!("{event:?}"));
        });
        view.set_source(program, true, cx);
    });
    cx.run_until_parked();

    let _ = paint(&view, cx);
    let btn_bounds = cx
        .debug_bounds("openui-icon-button-Approve")
        .expect("IconButton bounds while streaming");
    cx.simulate_click(btn_bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(
        events.lock().unwrap().is_empty(),
        "disabled streaming IconButton must not fire actions"
    );

    // 2. Non-streaming mode focuses via click and activates on Enter and Space.
    view.update(cx, |view, cx| view.set_source(program, false, cx));
    cx.run_until_parked();
    let _ = paint(&view, cx);
    let btn_bounds = cx
        .debug_bounds("openui-icon-button-Approve")
        .expect("IconButton bounds when interactive");

    cx.simulate_mouse_down(
        btn_bounds.center(),
        MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        btn_bounds.center(),
        MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    let _ = paint(&view, cx);

    cx.simulate_keystrokes("enter space");
    cx.run_until_parked();

    let recorded = events.lock().unwrap();
    assert_eq!(
        recorded.len(),
        3,
        "expected 1 click + Enter + Space activations, got {recorded:?}"
    );
    assert!(recorded.iter().all(|e| e.contains("Keyboard approved")));
}

#[gpui::test]
fn long_text_and_code_block_copy_render_cleanly_in_narrow_container(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx, ThemeMode::Light);
    let program = r#"
root = Stack([hdr, bold, it, img, imgl, tc, code, tags], "column", "s")
hdr = InlineHeader("A very long inline header title that must wrap inside narrow widths", "Detailed description with https://example.com/some/very/long/path/that/should/wrap")
bold = BoldText("number", "$1,234,567.89", "+18.5% year-over-year comparison", "metric", "md")
it = IconText(Icon("shield", "security"), "success", "m", "Long security status title inside narrow column", "Supporting subtitle text", true, "horizontal")
img = ImageText("", null, "Long image thumbnail title inside narrow card", "Supporting details", false, "horizontal", 36)
imgl = ImageTextLarge("", "Banner fallback", "Long banner title that wraps cleanly", "Supporting banner subtitle", true)
tc = TextContent("Paragraph with [a long citation link](https://example.com/docs/reference) and `inline_code_token`.", "sm", null, [{title: "Primary Documentation Source", url: "https://example.com"}])
code = CodeBlock("rust", "fn example() -> usize { 42 }")
tags = TagBlock([Tag("Long badge label inside narrow card", "success", "sm")], "sm")
"#;

    view.update(cx, |view, cx| view.set_source(program, false, cx));
    cx.run_until_parked();

    let render_view = view.clone();
    let _ = cx.draw(
        point(px(0.0), px(0.0)),
        size(px(280.0), px(900.0)),
        move |_, _| {
            div()
                .size_full()
                .debug_selector(|| ROOT_SELECTOR.to_owned())
                .child(render_view.clone())
        },
    );
    view.read_with(cx, |view, _cx| {
        assert!(view.errors().is_empty(), "errors: {:#?}", view.errors());
        assert!(
            view.render_errors().is_empty(),
            "render errors: {:#?}",
            view.render_errors()
        );
    });
    let bounds = cx.debug_bounds(ROOT_SELECTOR).expect("narrow root bounds");
    assert!(bounds.size.width > px(0.0) && bounds.size.height > px(0.0));
}
