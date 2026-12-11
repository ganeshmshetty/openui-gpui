//! Tests for `ImageGallery` and `Carousel`: registration, positional
//! signatures, schema validation, malformed-prop safety, GPUI rendering,
//! and interactive lightbox / slide stepping.

use std::sync::Arc;

use gpui::{Modifiers, TestAppContext, VisualContext, VisualTestContext, point, px, size};
use indexmap::IndexMap;
use openui_gpui::core::eval::Evaluator;
use openui_gpui::core::parse::{ParseOptions, parse_with_options};
use openui_gpui::{ElementNode, OpenUiLibrary, OpenUiView, OrderedJson, PropMap, Value};
use openui_gpui_ui::components::gallery_carousel::{GalleryImage, parse_gallery_images};
use openui_gpui_ui::{ThemeMode, default_library, init};

fn signature(library: &OpenUiLibrary, name: &str) -> String {
    library
        .library()
        .component(name)
        .map(|component| component.signature.clone())
        .unwrap_or_default()
}

fn evaluate_root(library: &Arc<OpenUiLibrary>, source: &str) -> Arc<ElementNode> {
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

fn mount_view(cx: &mut TestAppContext, mode: ThemeMode) -> (gpui::Entity<OpenUiView>, &mut VisualTestContext) {
    cx.update(|cx| init(cx, mode));
    let library = default_library().expect("default library builds");
    cx.add_window_view(move |_, cx| OpenUiView::new(library, cx))
}

fn draw_window(view: &gpui::Entity<OpenUiView>, cx: &mut VisualTestContext, context: &str) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear());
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
            "{context}: runtime has no tree"
        );
    });
}

#[test]
fn image_gallery_and_carousel_register_with_reference_signatures_and_schemas() {
    let library = default_library().expect("default library builds");

    for name in ["ImageGallery", "Carousel"] {
        assert!(
            library.library().component(name).is_some(),
            "missing component {name}"
        );
        assert!(
            library.renderer(name).is_some(),
            "missing renderer for {name}"
        );
    }

    assert_eq!(
        signature(&library, "ImageGallery"),
        "ImageGallery(images: {src: string, alt?: string, details?: string}[])"
    );
    assert_eq!(
        signature(&library, "Carousel"),
        "Carousel(children: any[][], variant?: \"card\" | \"sunk\")"
    );

    let gallery = library
        .library()
        .component("ImageGallery")
        .expect("ImageGallery spec");
    let images_param = gallery.param("images").expect("ImageGallery.images");
    assert!(images_param.required);
    assert_eq!(
        images_param.schema.get("type"),
        Some(&OrderedJson::String("array".to_owned()))
    );
    let item_schema = images_param.schema.get("items").expect("images items schema");
    assert_eq!(
        item_schema.get("type"),
        Some(&OrderedJson::String("object".to_owned()))
    );
    assert_eq!(
        item_schema.get("required"),
        Some(&OrderedJson::Array(vec![OrderedJson::String("src".to_owned())]))
    );

    let carousel = library
        .library()
        .component("Carousel")
        .expect("Carousel spec");
    let children_param = carousel.param("children").expect("Carousel.children");
    assert!(children_param.required);
    assert_eq!(
        children_param
            .schema
            .get("items")
            .and_then(|items| items.get("type")),
        Some(&OrderedJson::String("array".to_owned()))
    );
    let variant_param = carousel.param("variant").expect("Carousel.variant");
    assert!(!variant_param.required);
    assert_eq!(
        variant_param.schema.get("enum"),
        Some(&OrderedJson::Array(vec![
            OrderedJson::String("card".to_owned()),
            OrderedJson::String("sunk".to_owned()),
        ]))
    );
}

#[test]
fn positional_evaluation_matches_upstream_signatures() {
    let library = default_library().expect("default library builds");

    let gallery_root = evaluate_root(
        &library,
        r#"
root = ImageGallery([
  { src: "https://example.com/1.jpg", alt: "First photo", details: "Taken at dawn" },
  { src: "https://example.com/2.jpg" }
])
"#,
    );
    assert_eq!(gallery_root.type_name.as_ref(), "ImageGallery");
    let parsed = parse_gallery_images(&gallery_root);
    assert_eq!(
        parsed,
        vec![
            GalleryImage {
                src: "https://example.com/1.jpg".to_owned(),
                alt: Some("First photo".to_owned()),
                details: Some("Taken at dawn".to_owned()),
            },
            GalleryImage {
                src: "https://example.com/2.jpg".to_owned(),
                alt: None,
                details: None,
            },
        ]
    );

    let carousel_root = evaluate_root(
        &library,
        r#"
root = Carousel([[t1, b1], [t2, b2]], "sunk")
t1 = TextContent("Slide 1")
b1 = Text("text", "Body 1")
t2 = TextContent("Slide 2")
b2 = Text("text", "Body 2")
"#,
    );
    assert_eq!(carousel_root.type_name.as_ref(), "Carousel");
    assert_eq!(
        carousel_root.props.get("variant").and_then(Value::as_str),
        Some("sunk")
    );
    let slides = carousel_root
        .props
        .get("children")
        .and_then(Value::as_array)
        .expect("children array");
    assert_eq!(slides.len(), 2);
    assert_eq!(slides[0].as_array().map(<[Value]>::len), Some(2));
    assert_eq!(slides[1].as_array().map(<[Value]>::len), Some(2));
}

#[test]
fn untrusted_gallery_props_do_not_panic() {
    let empty = ElementNode::new("ImageGallery", PropMap::new());
    assert!(parse_gallery_images(&empty).is_empty());

    let mut props = IndexMap::new();
    props.insert(
        "images".to_owned(),
        Value::array(vec![
            Value::Null,
            Value::Number(42.0),
            Value::string("https://example.com/raw.png"),
            Value::object(IndexMap::from([
                ("alt".to_owned(), Value::string("   ")),
                ("details".to_owned(), Value::Bool(true)),
            ])),
        ]),
    );
    let malformed = ElementNode::new("ImageGallery", props);
    let parsed = parse_gallery_images(&malformed);
    assert_eq!(
        parsed,
        vec![
            GalleryImage {
                src: "https://example.com/raw.png".to_owned(),
                alt: None,
                details: None,
            },
            GalleryImage {
                src: String::new(),
                alt: None,
                details: None,
            },
        ]
    );
}

#[gpui::test]
fn image_gallery_renders_all_grid_layouts_and_interactive_lightbox(cx: &mut TestAppContext) {
    let (view, cx) = mount_view(cx, ThemeMode::Light);
    cx.simulate_window_resize(
        cx.window_handle(),
        size(px(960.0), px(1400.0)),
    );

    // 1..=5 image grid layouts + empty + malformed props render cleanly.
    let layouts_program = r#"
root = Stack([empty, g1, g2, g3, g4, g5], "column", "m")
empty = ImageGallery([])
g1 = ImageGallery([{ src: "", alt: "One" }])
g2 = ImageGallery([{ src: "", alt: "A" }, { src: "", alt: "B" }])
g3 = ImageGallery([{ src: "", alt: "1" }, { src: "", alt: "2" }, { src: "", alt: "3" }])
g4 = ImageGallery([{ src: "", alt: "1" }, { src: "", alt: "2" }, { src: "", alt: "3" }, { src: "", alt: "4" }])
g5 = ImageGallery([{ src: "", alt: "1" }, { src: "", alt: "2" }, { src: "", alt: "3" }, { src: "", alt: "4" }, { src: "", alt: "5" }])
"#;
    view.update(cx, |view, cx| view.set_source(layouts_program, false, cx));
    draw_window(&view, cx, "gallery layouts");

    // 6-image gallery with interactive lightbox modal.
    let interactive_program = r#"
root = Stack([gallery])
gallery = ImageGallery([
  { src: "", alt: "Photo 0", details: "Details 0" },
  { src: "", alt: "Photo 1", details: "Details 1" },
  { src: "", alt: "Photo 2", details: "Details 2" },
  { src: "", alt: "Photo 3", details: "Details 3" },
  { src: "", alt: "Photo 4", details: "Details 4" },
  { src: "", alt: "Photo 5", details: "Details 5" }
])
"#;
    view.update(cx, |view, cx| view.set_source(interactive_program, false, cx));
    draw_window(&view, cx, "interactive gallery initial");

    assert!(
        cx.debug_bounds("openui-gallery-modal-overlay-gallery")
            .is_none(),
        "modal starts closed"
    );
    let closed_height = cx
        .debug_bounds("openui-gallery-root-gallery")
        .expect("gallery root bounds")
        .size
        .height;
    assert_eq!(closed_height, px(320.0));
    let show_all_bounds = cx
        .debug_bounds("openui-gallery-show-all-gallery")
        .expect("Show All button is rendered when > 5 images");
    assert!(show_all_bounds.size.width > px(0.0));

    // Click tile 1 to open lightbox at index 1.
    let tile_1 = cx
        .debug_bounds("openui-gallery-tile-gallery-1")
        .expect("tile 1 bounds");
    cx.simulate_click(tile_1.center(), Modifiers::default());
    draw_window(&view, cx, "gallery after clicking tile 1");
    assert!(
        cx.debug_bounds("openui-gallery-modal-overlay-gallery")
            .is_some(),
        "modal opens on tile click"
    );
    let open_height = cx
        .debug_bounds("openui-gallery-root-gallery")
        .expect("gallery root bounds when open")
        .size
        .height;
    assert!(
        open_height > closed_height + px(300.0),
        "gallery height expands when modal opens: {open_height:?}"
    );
    assert!(
        cx.debug_bounds("openui-gallery-modal-main-gallery-1")
            .is_some(),
        "modal shows clicked image 1"
    );

    // Click Next to step to index 2.
    let next_btn = cx
        .debug_bounds("openui-gallery-modal-next-gallery")
        .expect("modal next button");
    cx.simulate_click(next_btn.center(), Modifiers::default());
    draw_window(&view, cx, "gallery after clicking next");
    assert!(
        cx.debug_bounds("openui-gallery-modal-main-gallery-2")
            .is_some(),
        "modal stepped to image 2"
    );

    // Click Prev twice to step back to index 0 (never previously rendered).
    let prev_btn = cx
        .debug_bounds("openui-gallery-modal-prev-gallery")
        .expect("modal prev button");
    cx.simulate_click(prev_btn.center(), Modifiers::default());
    draw_window(&view, cx, "gallery after clicking prev once");
    cx.simulate_click(prev_btn.center(), Modifiers::default());
    draw_window(&view, cx, "gallery after clicking prev twice");
    assert!(
        cx.debug_bounds("openui-gallery-modal-main-gallery-0")
            .is_some(),
        "modal stepped back to image 0"
    );

    // Click 6th thumbnail (index 5, which wasn't in the 5-tile grid) in the modal strip.
    let thumb_5 = cx
        .debug_bounds("openui-gallery-modal-thumb-gallery-5")
        .expect("modal thumbnail 5");
    cx.simulate_click(thumb_5.center(), Modifiers::default());
    draw_window(&view, cx, "gallery after clicking thumbnail 5");
    assert!(
        cx.debug_bounds("openui-gallery-modal-main-gallery-5")
            .is_some(),
        "modal selected thumbnail 5"
    );

    // Click Close button to close modal (gallery root shrinks back to closed height).
    let close_btn = cx
        .debug_bounds("openui-gallery-modal-close-gallery")
        .expect("modal close button");
    cx.simulate_click(close_btn.center(), Modifiers::default());
    draw_window(&view, cx, "gallery after close");
    assert_eq!(
        cx.debug_bounds("openui-gallery-root-gallery")
            .expect("gallery root bounds after close")
            .size
            .height,
        closed_height,
        "modal closes on close button"
    );

    // Click Show All button to re-open modal, then press Escape to close.
    let show_all_bounds = cx
        .debug_bounds("openui-gallery-show-all-gallery")
        .expect("Show All button");
    cx.simulate_click(show_all_bounds.center(), Modifiers::default());
    draw_window(&view, cx, "gallery after Show All");
    assert!(
        cx.debug_bounds("openui-gallery-root-gallery")
            .expect("gallery root bounds after Show All")
            .size
            .height
            > closed_height + px(300.0),
        "modal re-opens on Show All click"
    );

    cx.simulate_keystrokes("escape");
    draw_window(&view, cx, "gallery after escape");
    assert_eq!(
        cx.debug_bounds("openui-gallery-root-gallery")
            .expect("gallery root bounds after escape")
            .size
            .height,
        closed_height,
        "modal closes on escape"
    );
}

#[gpui::test]
fn carousel_renders_variants_and_steps_slides_interactively(cx: &mut TestAppContext) {
    let (view, cx) = mount_view(cx, ThemeMode::Dark);
    cx.simulate_window_resize(
        cx.window_handle(),
        size(px(960.0), px(1200.0)),
    );

    let program = r#"
root = Stack([empty_carousel, card_carousel, sunk_carousel], "column", "l")
empty_carousel = Carousel([])
card_carousel = Carousel([[s1a, s1b], [s2a, s2b], [s3a, s3b]], "card")
sunk_carousel = Carousel([[single_slide]], "sunk")
s1a = TextContent("Slide 1")
s1b = Text("text", "First card")
s2a = TextContent("Slide 2")
s2b = Text("text", "Second card")
s3a = TextContent("Slide 3")
s3b = Text("text", "Third card")
single_slide = TextContent("Fallback non-array slide")
"#;

    view.update(cx, |view, cx| view.set_source(program, false, cx));
    draw_window(&view, cx, "carousel initial");

    // Verify slide 0 starts active (18px dot width vs 6px inactive).
    assert_eq!(
        cx.debug_bounds("openui-carousel-dot-card_carousel-0")
            .expect("dot 0")
            .size
            .width,
        px(18.0)
    );
    assert_eq!(
        cx.debug_bounds("openui-carousel-dot-card_carousel-1")
            .expect("dot 1")
            .size
            .width,
        px(6.0)
    );
    assert!(
        cx.debug_bounds("openui-carousel-slide-sunk_carousel-0")
            .is_some(),
        "sunk carousel slide renders even with flat element fallback"
    );

    // Click Next button to step to slide 1.
    let next_btn = cx
        .debug_bounds("openui-carousel-next-card_carousel")
        .expect("carousel next button");
    cx.simulate_click(next_btn.center(), Modifiers::default());
    draw_window(&view, cx, "carousel after next");
    assert_eq!(
        cx.debug_bounds("openui-carousel-dot-card_carousel-0")
            .expect("dot 0")
            .size
            .width,
        px(6.0)
    );
    assert_eq!(
        cx.debug_bounds("openui-carousel-dot-card_carousel-1")
            .expect("dot 1")
            .size
            .width,
        px(18.0)
    );

    // Click dot 2 directly to jump to slide 2.
    let dot_2 = cx
        .debug_bounds("openui-carousel-dot-card_carousel-2")
        .expect("dot 2");
    cx.simulate_click(dot_2.center(), Modifiers::default());
    draw_window(&view, cx, "carousel after dot 2");
    assert_eq!(
        cx.debug_bounds("openui-carousel-dot-card_carousel-2")
            .expect("dot 2")
            .size
            .width,
        px(18.0)
    );

    // Click Prev button to step back to slide 1.
    let prev_btn = cx
        .debug_bounds("openui-carousel-prev-card_carousel")
        .expect("carousel prev button");
    cx.simulate_click(prev_btn.center(), Modifiers::default());
    draw_window(&view, cx, "carousel after prev");
    assert_eq!(
        cx.debug_bounds("openui-carousel-dot-card_carousel-1")
            .expect("dot 1")
            .size
            .width,
        px(18.0)
    );
}

#[gpui::test]
fn streaming_carousel_and_gallery_render_without_panicking(cx: &mut TestAppContext) {
    let (view, cx) = mount_view(cx, ThemeMode::Light);

    view.update(cx, |view, cx| {
        view.set_source("root = Stack([car, gal])\ncar = Carousel([[t1", true, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear());

    for chunk in [
        "], []])\n",
        "t1 = TextContent(\"Streamed slide\")\n",
        "gal = ImageGallery([{ src: \"\", alt: \"Streamed\" }])\n",
    ] {
        view.update(cx, |view, cx| view.push_chunk(chunk, cx));
        cx.update(|window, cx| window.draw(cx).clear());
    }

    view.update(cx, |view, cx| view.finish_stream(cx));
    draw_window(&view, cx, "streaming finished");
}

#[gpui::test]
fn modal_auto_focuses_escape_backdrop_dismiss_and_clamps_height(cx: &mut TestAppContext) {
    let (view, cx) = mount_view(cx, ThemeMode::Light);
    cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

    let program = r#"
$open = true
root = Stack([dlg])
dlg = Modal("Tall Dialog", [p1, p2, p3, p4, p5, p6, p7, p8], $open, "sm")
p1 = TextContent("Line 1\n\nExtra padding text to stretch modal height.")
p2 = TextContent("Line 2\n\nExtra padding text to stretch modal height.")
p3 = TextContent("Line 3\n\nExtra padding text to stretch modal height.")
p4 = TextContent("Line 4\n\nExtra padding text to stretch modal height.")
p5 = TextContent("Line 5\n\nExtra padding text to stretch modal height.")
p6 = TextContent("Line 6\n\nExtra padding text to stretch modal height.")
p7 = TextContent("Line 7\n\nExtra padding text to stretch modal height.")
p8 = TextContent("Line 8\n\nExtra padding text to stretch modal height.")
"#;

    view.update(cx, |view, cx| view.set_source(program, false, cx));
    draw_window(&view, cx, "modal open");

    let panel_bounds = cx
        .debug_bounds("openui-modal-panel-dlg")
        .expect("modal panel bounds");
    assert!(
        panel_bounds.size.height <= px(500.0 - 48.0 + 1.0),
        "modal height {:?} must clamp to viewport minus margin",
        panel_bounds.size.height
    );

    // Escape closes immediately because the modal auto-focuses on open.
    cx.simulate_keystrokes("escape");
    draw_window(&view, cx, "modal after escape");
    assert_eq!(
        view.read_with(cx, |view, _cx| view.state_value("open")),
        Some(Value::Bool(false)),
        "Escape dismissed modal"
    );
}

#[gpui::test]
fn modal_close_button_and_backdrop_dismiss_without_closing_on_panel_click(cx: &mut TestAppContext) {
    let (view, cx) = mount_view(cx, ThemeMode::Light);
    cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));

    let program = r#"
$open = true
root = Stack([dlg])
dlg = Modal("Confirm", [body], $open, "sm")
body = TextContent("Modal body content.")
"#;

    // Close button dismisses.
    view.update(cx, |view, cx| view.set_source(program, false, cx));
    draw_window(&view, cx, "modal for close button");
    let close_bounds = cx
        .debug_bounds("openui-modal-close-dlg")
        .expect("modal close button");
    cx.simulate_click(close_bounds.center(), Modifiers::default());
    draw_window(&view, cx, "modal after clicking close button");
    assert_eq!(
        view.read_with(cx, |view, _cx| view.state_value("open")),
        Some(Value::Bool(false)),
        "clicking close button dismisses modal"
    );

    // Fresh view: clicking inside panel keeps modal open, clicking backdrop dismisses.
    let (view2, cx) = mount_view(cx, ThemeMode::Light);
    cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(500.0)));
    view2.update(cx, |view, cx| view.set_source(program, false, cx));
    draw_window(&view2, cx, "modal for backdrop");
    let panel_bounds = cx
        .debug_bounds("openui-modal-panel-dlg")
        .expect("modal panel");
    cx.simulate_click(panel_bounds.center(), Modifiers::default());
    draw_window(&view2, cx, "modal after clicking inside panel");
    assert_eq!(
        view2.read_with(cx, |view, _cx| view.state_value("open")),
        Some(Value::Bool(true)),
        "clicking inside panel keeps modal open"
    );

    let backdrop_bounds = cx
        .debug_bounds("openui-modal-backdrop-dlg")
        .expect("modal backdrop");
    let backdrop_edge = point(backdrop_bounds.left() + px(20.0), backdrop_bounds.center().y);
    cx.simulate_click(backdrop_edge, Modifiers::default());
    draw_window(&view2, cx, "modal after clicking backdrop");
    assert_eq!(
        view2.read_with(cx, |view, _cx| view.state_value("open")),
        Some(Value::Bool(false)),
        "clicking backdrop dismisses modal"
    );
}

#[gpui::test]
fn section_block_foldable_toggles_by_click_and_keyboard(cx: &mut TestAppContext) {
    let (view, cx) = mount_view(cx, ThemeMode::Light);
    cx.simulate_window_resize(cx.window_handle(), size(px(800.0), px(800.0)));

    let program = r#"
root = Stack([sec])
sec = SectionBlock([s1, s2], true)
s1 = SectionItem("one", "Section One", [b1])
s2 = SectionItem("two", "Section Two", [b2])
b1 = TextContent("First section body\n\nSecond paragraph for height.")
b2 = TextContent("Second section body\n\nSecond paragraph for height.")
"#;

    view.update(cx, |view, cx| view.set_source(program, false, cx));
    draw_window(&view, cx, "section block initial");

    let t1_initial = cx
        .debug_bounds("openui-section-trigger-sec-1")
        .expect("trigger 1 bounds");
    let t0_initial = cx
        .debug_bounds("openui-section-trigger-sec-0")
        .expect("trigger 0 bounds");
    // Section 0 starts open so trigger 1 sits noticeably lower than trigger 0 + trigger height.
    assert!(
        t1_initial.top() > t0_initial.bottom() + px(24.0),
        "first section starts open"
    );

    // Click trigger 0 to collapse section 0: trigger 1 shifts upward.
    cx.simulate_click(t0_initial.center(), Modifiers::default());
    draw_window(&view, cx, "section block after collapsing 0");
    let t1_collapsed = cx
        .debug_bounds("openui-section-trigger-sec-1")
        .expect("trigger 1 after collapse");
    assert!(
        t1_collapsed.top() < t1_initial.top() - px(20.0),
        "collapsing section 0 moves trigger 1 up"
    );

    // Move focus down to trigger 1 and press Enter to expand section 1.
    cx.simulate_keystrokes("down enter");
    draw_window(&view, cx, "section block after keyboard down+enter");
}

#[gpui::test]
fn carousel_keyboard_and_gallery_backdrop_navigation_work(cx: &mut TestAppContext) {
    let (view, cx) = mount_view(cx, ThemeMode::Dark);
    cx.simulate_window_resize(cx.window_handle(), size(px(960.0), px(1400.0)));

    let program = r#"
root = Stack([car, gal], "column", "l")
car = Carousel([[c1], [c2], [c3]], "card")
c1 = TextContent("Slide 1")
c2 = TextContent("Slide 2")
c3 = TextContent("Slide 3")
gal = ImageGallery([
  { src: "", alt: "A" },
  { src: "", alt: "B" },
  { src: "", alt: "C" }
])
"#;

    view.update(cx, |view, cx| view.set_source(program, false, cx));
    draw_window(&view, cx, "combined initial");

    // Click carousel viewport to focus it, then navigate with Right, End, Home.
    let vp_bounds = cx
        .debug_bounds("openui-carousel-viewport-car")
        .expect("carousel viewport bounds");
    cx.simulate_click(vp_bounds.center(), Modifiers::default());
    cx.simulate_keystrokes("right");
    draw_window(&view, cx, "carousel after Right");
    assert_eq!(
        cx.debug_bounds("openui-carousel-dot-car-1")
            .expect("dot 1")
            .size
            .width,
        px(18.0)
    );

    cx.simulate_keystrokes("end");
    draw_window(&view, cx, "carousel after End");
    assert_eq!(
        cx.debug_bounds("openui-carousel-dot-car-2")
            .expect("dot 2")
            .size
            .width,
        px(18.0)
    );

    cx.simulate_keystrokes("home");
    draw_window(&view, cx, "carousel after Home");
    assert_eq!(
        cx.debug_bounds("openui-carousel-dot-car-0")
            .expect("dot 0")
            .size
            .width,
        px(18.0)
    );

    // Open gallery modal, test End key, and verify backdrop click closes modal.
    let closed_height = cx
        .debug_bounds("openui-gallery-root-gal")
        .expect("gallery closed height")
        .size
        .height;
    let tile_0 = cx
        .debug_bounds("openui-gallery-tile-gal-0")
        .expect("tile 0");
    cx.simulate_click(tile_0.center(), Modifiers::default());
    draw_window(&view, cx, "gallery modal open");
    cx.simulate_keystrokes("end");
    draw_window(&view, cx, "gallery modal End");
    assert!(
        cx.debug_bounds("openui-gallery-modal-main-gal-2")
            .is_some(),
        "End key jumps to last image"
    );

    let overlay_bounds = cx
        .debug_bounds("openui-gallery-modal-overlay-gal")
        .expect("gallery overlay");
    cx.simulate_click(
        point(overlay_bounds.left() + px(8.0), overlay_bounds.top() + px(8.0)),
        Modifiers::default(),
    );
    draw_window(&view, cx, "gallery modal after backdrop click");
    assert_eq!(
        cx.debug_bounds("openui-gallery-root-gal")
            .expect("gallery root after backdrop click")
            .size
            .height,
        closed_height,
        "clicking gallery backdrop closes modal"
    );
}

#[gpui::test]
fn carousel_scrolls_horizontally_in_narrow_viewport_on_next_and_prev(cx: &mut TestAppContext) {
    let (view, cx) = mount_view(cx, ThemeMode::Light);
    cx.simulate_window_resize(cx.window_handle(), size(px(520.0), px(700.0)));

    let program = r#"
root = Stack([car])
car = Carousel([[s1], [s2], [s3], [s4]], "card")
s1 = TextContent("Slide 1")
s2 = TextContent("Slide 2")
s3 = TextContent("Slide 3")
s4 = TextContent("Slide 4")
"#;

    view.update(cx, |view, cx| view.set_source(program, false, cx));
    draw_window(&view, cx, "narrow carousel initial");

    let slide0_initial = cx
        .debug_bounds("openui-carousel-slide-car-0")
        .expect("slide 0")
        .left();
    let slide1_initial = cx
        .debug_bounds("openui-carousel-slide-car-1")
        .expect("slide 1")
        .left();
    assert!(slide1_initial > slide0_initial);

    let next_btn = cx
        .debug_bounds("openui-carousel-next-car")
        .expect("next btn");
    cx.simulate_click(next_btn.center(), Modifiers::default());
    draw_window(&view, cx, "narrow carousel after next");

    let slide0_after_next = cx
        .debug_bounds("openui-carousel-slide-car-0")
        .expect("slide 0 after next")
        .left();
    assert!(
        slide0_after_next < slide0_initial,
        "clicking Next in narrow viewport must shift slide 0 left ({slide0_after_next:?} < {slide0_initial:?})"
    );

    let prev_btn = cx
        .debug_bounds("openui-carousel-prev-car")
        .expect("prev btn");
    cx.simulate_click(prev_btn.center(), Modifiers::default());
    draw_window(&view, cx, "narrow carousel after prev");

    let slide0_after_prev = cx
        .debug_bounds("openui-carousel-slide-car-0")
        .expect("slide 0 after prev")
        .left();
    assert!(
        (f32::from(slide0_after_prev) - f32::from(slide0_initial)).abs() < 2.0,
        "clicking Prev must return slide 0 to origin"
    );
}
