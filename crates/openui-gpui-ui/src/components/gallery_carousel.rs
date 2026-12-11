//! Media gallery and carousel components (`ImageGallery`, `Carousel`).

use gpui::prelude::*;
use gpui::{
    AnyElement, App, BoxShadow, Entity, FocusHandle, Hsla, MouseButton, ObjectFit, PathBuilder,
    Pixels, ScrollHandle, SharedString, Window, canvas, div, img, point, px,
};
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion;
use openui_gpui::typed::{ComponentSpec, typed_schema};
use openui_gpui::{ElementNode, OrderedJson, OrderedObject, PathSegment, RenderScope, Value};

use crate::components::layout::{
    any_array_schema, array_schema, enum_schema, enum_signature, optional, prop, text_preset,
};
use crate::props;
use crate::theme::{ActiveTheme, OpenUiTheme};

const MAX_GRID_IMAGES: usize = 5;

/// Registers `ImageGallery` and `Carousel`.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(image_gallery_spec(), |element, scope, window, cx| {
            render_image_gallery(element, scope, window, cx)
        })
        .component_spec(carousel_spec(), |element, scope, window, cx| {
            render_carousel(element, scope, window, cx)
        })
}

// ---------------------------------------------------------------------------
// Component specs
// ---------------------------------------------------------------------------

fn image_gallery_spec() -> ComponentSpec {
    let mut item_properties = OrderedObject::with_capacity(3);
    item_properties.insert("src", typed_schema("string"));
    item_properties.insert("alt", typed_schema("string"));
    item_properties.insert("details", typed_schema("string"));

    let mut item_schema = OrderedObject::with_capacity(3);
    item_schema.insert("type", OrderedJson::String("object".to_owned()));
    item_schema.insert("properties", OrderedJson::Object(item_properties));
    item_schema.insert(
        "required",
        OrderedJson::Array(vec![OrderedJson::String("src".to_owned())]),
    );

    let mut images = prop(
        "images",
        array_schema(OrderedJson::Object(item_schema)),
        "{src: string, alt?: string, details?: string}[]",
    );
    images.description = Some("List of gallery image objects with src, optional alt, and optional details".to_owned());

    ComponentSpec::new(
        "ImageGallery",
        Some("Gallery grid of images with modal preview".to_owned()),
        vec![images],
    )
}

fn carousel_spec() -> ComponentSpec {
    let mut children = prop(
        "children",
        array_schema(any_array_schema()),
        "any[][]",
    );
    children.description = Some("Array of slides, each an array of child components".to_owned());

    let mut variant = optional(prop(
        "variant",
        enum_schema(&["card", "sunk"]),
        &enum_signature(&["card", "sunk"]),
    ));
    variant.description = Some("Surface style for each carousel slide: card or sunk".to_owned());

    ComponentSpec::new(
        "Carousel",
        Some("Horizontal scrollable carousel".to_owned()),
        vec![children, variant],
    )
}

// ---------------------------------------------------------------------------
// ImageGallery
// ---------------------------------------------------------------------------

/// Normalized image entry extracted from `ImageGallery`'s `images` prop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GalleryImage {
    pub src: String,
    pub alt: Option<String>,
    pub details: Option<String>,
}

impl GalleryImage {
    fn display_alt(&self, index: usize) -> String {
        self.alt
            .as_deref()
            .map(str::trim)
            .filter(|alt| !alt.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Gallery image {}", index + 1))
    }
}

/// Retained modal and selection state for one `ImageGallery` instance.
struct GalleryState {
    modal_open: bool,
    selected_index: usize,
    focus_handle: FocusHandle,
}

impl GalleryState {
    fn open_at(&mut self, index: usize, total: usize) {
        if total == 0 {
            self.modal_open = false;
            self.selected_index = 0;
            return;
        }
        self.selected_index = index.min(total - 1);
        self.modal_open = true;
    }

    fn close(&mut self) {
        self.modal_open = false;
    }

    fn step_prev(&mut self) {
        self.selected_index = self.selected_index.saturating_sub(1);
    }

    fn step_next(&mut self, total: usize) {
        if total > 0 {
            self.selected_index = (self.selected_index + 1).min(total - 1);
        }
    }
}

/// Parses `images` from an `ImageGallery` element without panicking on
/// untrusted or malformed prop entries.
pub fn parse_gallery_images(element: &ElementNode) -> Vec<GalleryImage> {
    let Some(items) = props::array(&element.props, "images") else {
        return Vec::new();
    };
    let mut images = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::Object(object) => {
                let src = object
                    .get("src")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let alt = non_empty_str(object.get("alt").and_then(Value::as_str));
                let details = non_empty_str(object.get("details").and_then(Value::as_str));
                images.push(GalleryImage { src, alt, details });
            }
            Value::Element(child) => {
                let src = props::text(&child.props, "src").unwrap_or_default();
                let alt = non_empty_str(props::text(&child.props, "alt").as_deref());
                let details = non_empty_str(props::text(&child.props, "details").as_deref());
                images.push(GalleryImage { src, alt, details });
            }
            Value::String(src) => {
                images.push(GalleryImage {
                    src: src.to_string(),
                    alt: None,
                    details: None,
                });
            }
            _ => {}
        }
    }
    images
}

fn non_empty_str(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

struct GalleryRenderCtx<'a> {
    node_key: &'a str,
    selector_key: &'a str,
    interactive: bool,
    reduced_motion: bool,
    max_modal_height: Pixels,
    state: &'a Entity<GalleryState>,
    weak_view: &'a gpui::WeakEntity<openui_gpui::OpenUiView>,
    focus_handle: &'a FocusHandle,
    theme: &'a OpenUiTheme,
}

fn render_image_gallery(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let images = parse_gallery_images(element);
    if images.is_empty() {
        return div().into_any_element();
    }

    let theme = cx.openui_theme().clone();
    let node_key = scope.node_key();
    let selector_key = element
        .statement_id
        .as_deref()
        .unwrap_or(&node_key)
        .to_owned();
    let weak_view = scope.weak_view();
    let interactive = !scope.streaming();

    let state = scope.widget::<GalleryState>(cx, |cx| GalleryState {
        modal_open: false,
        selected_index: 0,
        focus_handle: cx.focus_handle(),
    });
    let (modal_open, selected_index, focus_handle) = {
        let stored = state.read(cx);
        (
            stored.modal_open,
            stored.selected_index.min(images.len().saturating_sub(1)),
            stored.focus_handle.clone(),
        )
    };

    let max_modal_height = (window.viewport_size().height - px(48.0)).max(px(320.0));
    let ctx = GalleryRenderCtx {
        node_key: &node_key,
        selector_key: &selector_key,
        interactive,
        reduced_motion: scope.motion_reduced(),
        max_modal_height,
        state: &state,
        weak_view: &weak_view,
        focus_handle: &focus_handle,
        theme: &theme,
    };

    let visible_count = images.len().min(MAX_GRID_IMAGES);
    let mut tiles: Vec<AnyElement> = Vec::with_capacity(visible_count);
    for (index, image) in images.iter().take(visible_count).enumerate() {
        tiles.push(render_grid_tile(image, index, images.len(), &ctx));
    }

    let grid_body = build_gallery_grid(tiles, images.len(), &theme);
    let mut grid_wrapper = div()
        .relative()
        .w_full()
        .rounded(theme.radius.m)
        .overflow_hidden()
        .child(grid_body);

    if images.len() > MAX_GRID_IMAGES {
        let show_all_state = state.clone();
        let show_all_view = weak_view.clone();
        let show_all_focus = focus_handle.clone();
        let total = images.len();
        let mut button = div()
            .id(SharedString::from(format!(
                "openui-gallery-show-all-{node_key}"
            )))
            .debug_selector({
                let key = selector_key.clone();
                move || format!("openui-gallery-show-all-{key}")
            })
            .flex()
            .items_center()
            .justify_center()
            .px(px(10.0))
            .py(px(6.25))
            .rounded(px(7.0))
            .border_1()
            .border_color(theme.border.accent)
            .bg(theme.interactive.accent_default)
            .shadow(theme.shadow.m.clone())
            .text_size(theme.typography.size_sm)
            .font_family(theme.typography.font_label.clone())
            .font_weight(theme.typography.weight_medium)
            .text_color(theme.text.accent_primary)
            .child("Show All");
        if interactive {
            button = button
                .cursor_pointer()
                .hover(|style| style.bg(theme.interactive.accent_hover))
                .on_click(move |_event, window, cx| {
                    show_all_focus.focus(window);
                    show_all_state.update(cx, |state, cx| {
                        let current = state.selected_index;
                        if state.modal_open {
                            state.close();
                        } else {
                            state.open_at(current, total);
                        }
                        cx.notify();
                    });
                    let _ = show_all_view.update(cx, |_view, cx| cx.notify());
                });
        } else {
            button = button.opacity(0.6);
        }
        grid_wrapper = grid_wrapper.child(
            div()
                .absolute()
                .bottom(px(8.0))
                .right(px(8.0))
                .child(button),
        );
    }

    let mut root = div()
        .id(SharedString::from(format!("openui-gallery-root-{node_key}")))
        .debug_selector({
            let key = selector_key.clone();
            move || format!("openui-gallery-root-{key}")
        })
        .flex()
        .flex_col()
        .gap(theme.spacing.m)
        .w_full()
        .child(grid_wrapper);

    if modal_open {
        root = root.child(render_gallery_modal(&images, selected_index, &ctx));
    }

    motion::enter_any(root.into_any_element(), scope)
}

fn render_grid_tile(
    image: &GalleryImage,
    index: usize,
    total: usize,
    ctx: &GalleryRenderCtx<'_>,
) -> AnyElement {
    let mut tile = div()
        .id(SharedString::from(format!(
            "openui-gallery-tile-{}-{index}",
            ctx.node_key
        )))
        .debug_selector({
            let key = ctx.selector_key.to_owned();
            move || format!("openui-gallery-tile-{key}-{index}")
        })
        .size_full()
        .relative()
        .overflow_hidden()
        .rounded(ctx.theme.radius.s)
        .border_1()
        .border_color(ctx.theme.border.default)
        .bg(ctx.theme.surface.sunk)
        .child(render_gallery_image(
            image,
            index,
            ObjectFit::Cover,
            format!("{}-tile-{index}", ctx.node_key),
            ctx.reduced_motion,
            ctx.theme,
        ));

    if ctx.interactive {
        let state = ctx.state.clone();
        let weak_view = ctx.weak_view.clone();
        let focus = ctx.focus_handle.clone();
        let hover_border = ctx.theme.border.interactive_emphasis;
        tile = tile
            .cursor_pointer()
            .hover(move |style| style.border_color(hover_border).opacity(0.92))
            .on_click(move |_event, window, cx| {
                focus.focus(window);
                state.update(cx, |state, cx| {
                    state.open_at(index, total);
                    cx.notify();
                });
                let _ = weak_view.update(cx, |_view, cx| cx.notify());
            });
    }

    tile.into_any_element()
}

fn build_gallery_grid(mut tiles: Vec<AnyElement>, count: usize, theme: &OpenUiTheme) -> AnyElement {
    let gap = theme.spacing.s;
    let empty = || div().into_any_element();
    match count {
        0 => empty(),
        1 => div()
            .flex()
            .w_full()
            .h(px(280.0))
            .child(tiles.drain(..1).next().unwrap_or_else(empty))
            .into_any_element(),
        2 => {
            let mut iter = tiles.drain(..);
            let first = iter.next().unwrap_or_else(empty);
            let second = iter.next().unwrap_or_else(empty);
            div()
                .flex()
                .flex_row()
                .gap(gap)
                .w_full()
                .h(px(240.0))
                .child(div().flex_1().h_full().child(first))
                .child(div().flex_1().h_full().child(second))
                .into_any_element()
        }
        3 => {
            let mut iter = tiles.drain(..);
            let first = iter.next().unwrap_or_else(empty);
            let second = iter.next().unwrap_or_else(empty);
            let third = iter.next().unwrap_or_else(empty);
            div()
                .flex()
                .flex_row()
                .gap(gap)
                .w_full()
                .h(px(300.0))
                .child(div().flex_1().h_full().child(first))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(gap)
                        .flex_1()
                        .h_full()
                        .child(div().flex_1().w_full().child(second))
                        .child(div().flex_1().w_full().child(third)),
                )
                .into_any_element()
        }
        4 => {
            let mut iter = tiles.drain(..);
            let first = iter.next().unwrap_or_else(empty);
            let second = iter.next().unwrap_or_else(empty);
            let third = iter.next().unwrap_or_else(empty);
            let fourth = iter.next().unwrap_or_else(empty);
            div()
                .flex()
                .flex_row()
                .gap(gap)
                .w_full()
                .h(px(320.0))
                .child(div().flex_1().h_full().child(first))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(gap)
                        .flex_1()
                        .h_full()
                        .child(div().flex_1().w_full().child(second))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(gap)
                                .flex_1()
                                .w_full()
                                .child(div().flex_1().h_full().child(third))
                                .child(div().flex_1().h_full().child(fourth)),
                        ),
                )
                .into_any_element()
        }
        _ => {
            let mut iter = tiles.drain(..);
            let first = iter.next().unwrap_or_else(empty);
            let second = iter.next().unwrap_or_else(empty);
            let third = iter.next().unwrap_or_else(empty);
            let fourth = iter.next().unwrap_or_else(empty);
            let fifth = iter.next().unwrap_or_else(empty);
            div()
                .flex()
                .flex_row()
                .gap(gap)
                .w_full()
                .h(px(320.0))
                .child(div().flex_1().h_full().child(first))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(gap)
                        .flex_1()
                        .h_full()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(gap)
                                .flex_1()
                                .w_full()
                                .child(div().flex_1().h_full().child(second))
                                .child(div().flex_1().h_full().child(third)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(gap)
                                .flex_1()
                                .w_full()
                                .child(div().flex_1().h_full().child(fourth))
                                .child(div().flex_1().h_full().child(fifth)),
                        ),
                )
                .into_any_element()
        }
    }
}

fn render_gallery_modal(
    images: &[GalleryImage],
    selected_index: usize,
    ctx: &GalleryRenderCtx<'_>,
) -> AnyElement {
    let node_key = ctx.node_key;
    let selector_key = ctx.selector_key;
    let state = ctx.state;
    let weak_view = ctx.weak_view;
    let focus_handle = ctx.focus_handle;
    let theme = ctx.theme;
    let total = images.len();
    let current = &images[selected_index];
    let can_prev = selected_index > 0;
    let can_next = selected_index + 1 < total;

    // Header
    let close_state = state.clone();
    let close_view = weak_view.clone();
    let close_button = icon_action_button(
        format!("openui-gallery-modal-close-{node_key}"),
        format!("openui-gallery-modal-close-{selector_key}"),
        render_close_icon(theme.text.neutral_primary),
        true,
        theme,
        move |_event, _window, cx| {
            close_state.update(cx, |state, cx| {
                state.close();
                cx.notify();
            });
            let _ = close_view.update(cx, |_view, cx| cx.notify());
        },
    );

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(theme.spacing.xl)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s)
                .child(
                    text_preset(div(), &theme.typography.heading_xs())
                        .text_color(theme.text.neutral_primary)
                        .child("All Photos"),
                )
                .child(
                    text_preset(div(), &theme.typography.body_sm())
                        .text_color(theme.text.neutral_secondary)
                        .child(SharedString::from(format!(
                            "{} / {}",
                            selected_index + 1,
                            total
                        ))),
                ),
        )
        .child(close_button);

    // Main preview with Prev / Next buttons
    let prev_state = state.clone();
    let prev_view = weak_view.clone();
    let prev_button = icon_action_button(
        format!("openui-gallery-modal-prev-{node_key}"),
        format!("openui-gallery-modal-prev-{selector_key}"),
        render_arrow_chevron(theme.text.neutral_primary, false),
        can_prev,
        theme,
        move |_event, _window, cx| {
            prev_state.update(cx, |state, cx| {
                state.step_prev();
                cx.notify();
            });
            let _ = prev_view.update(cx, |_view, cx| cx.notify());
        },
    );

    let next_state = state.clone();
    let next_view = weak_view.clone();
    let next_button = icon_action_button(
        format!("openui-gallery-modal-next-{node_key}"),
        format!("openui-gallery-modal-next-{selector_key}"),
        render_arrow_chevron(theme.text.neutral_primary, true),
        can_next,
        theme,
        move |_event, _window, cx| {
            next_state.update(cx, |state, cx| {
                state.step_next(total);
                cx.notify();
            });
            let _ = next_view.update(cx, |_view, cx| cx.notify());
        },
    );

    let main_preview = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.m)
        .px(theme.spacing.xl)
        .child(prev_button)
        .child(
            div()
                .id(SharedString::from(format!(
                    "openui-gallery-modal-main-{node_key}-{selected_index}"
                )))
                .debug_selector({
                    let key = selector_key.to_owned();
                    move || format!("openui-gallery-modal-main-{key}-{selected_index}")
                })
                .flex_1()
                .h(px(300.0))
                .rounded(theme.radius.s)
                .overflow_hidden()
                .border_1()
                .border_color(theme.border.default)
                .bg(theme.surface.sunk)
                .child(render_gallery_image(
                    current,
                    selected_index,
                    ObjectFit::Contain,
                    format!("{node_key}-modal-main-{selected_index}"),
                    ctx.reduced_motion,
                    theme,
                )),
        )
        .child(next_button);

    // Alt / details caption
    let caption = if current.alt.is_some() || current.details.is_some() {
        let mut caption_box = div()
            .flex()
            .flex_col()
            .gap(theme.spacing.two_xs)
            .px(theme.spacing.xl);
        if let Some(alt) = current.alt.as_ref() {
            caption_box = caption_box.child(
                text_preset(div(), &theme.typography.body_default_heavy())
                    .text_color(theme.text.neutral_primary)
                    .child(SharedString::from(alt.clone())),
            );
        }
        if let Some(details) = current.details.as_ref() {
            caption_box = caption_box.child(
                text_preset(div(), &theme.typography.body_sm())
                    .text_color(theme.text.neutral_secondary)
                    .child(SharedString::from(details.clone())),
            );
        }
        Some(caption_box)
    } else {
        None
    };

    // Thumbnail strip
    let mut strip = div()
        .id(SharedString::from(format!(
            "openui-gallery-modal-strip-{node_key}"
        )))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s)
        .px(theme.spacing.xl)
        .w_full()
        .min_w(px(0.0))
        .overflow_x_scroll();

    for (index, image) in images.iter().enumerate() {
        let active = index == selected_index;
        let thumb_state = state.clone();
        let thumb_view = weak_view.clone();
        let mut thumb = div()
            .id(SharedString::from(format!(
                "openui-gallery-modal-thumb-{node_key}-{index}"
            )))
            .debug_selector({
                let key = selector_key.to_owned();
                move || format!("openui-gallery-modal-thumb-{key}-{index}")
            })
            .w(px(108.0))
            .h(px(72.0))
            .flex_shrink_0()
            .rounded(theme.radius.s)
            .overflow_hidden()
            .border_1()
            .bg(theme.surface.sunk)
            .cursor_pointer()
            .on_click(move |_event, _window, cx| {
                thumb_state.update(cx, |state, cx| {
                    state.open_at(index, total);
                    cx.notify();
                });
                let _ = thumb_view.update(cx, |_view, cx| cx.notify());
            })
            .child(render_gallery_image(
                image,
                index,
                ObjectFit::Cover,
                format!("{node_key}-modal-thumb-{index}"),
                ctx.reduced_motion,
                theme,
            ));

        thumb = if active {
            thumb
                .border_color(theme.border.interactive_selected)
                .opacity(1.0)
        } else {
            thumb
                .border_color(theme.border.default)
                .opacity(0.6)
                .hover(|style| style.opacity(0.85))
        };
        strip = strip.child(thumb);
    }

    let mut dialog = div()
        .id(SharedString::from(format!(
            "openui-gallery-modal-dialog-{node_key}"
        )))
        .debug_selector({
            let key = selector_key.to_owned();
            move || format!("openui-gallery-modal-dialog-{key}")
        })
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .flex()
        .flex_col()
        .gap(theme.spacing.l)
        .w_full()
        .max_w(px(720.0))
        .max_h(ctx.max_modal_height)
        .overflow_y_scroll()
        .py(theme.spacing.xl)
        .rounded(theme.radius.xl)
        .border_1()
        .border_color(theme.border.default)
        .bg(theme.surface.foreground)
        .shadow(vec![BoxShadow {
            color: gpui::hsla(0.0, 0.0, 0.0, 0.2),
            offset: point(px(0.0), px(16.0)),
            blur_radius: px(48.0),
            spread_radius: px(0.0),
        }])
        .child(header)
        .child(main_preview);

    if let Some(caption) = caption {
        dialog = dialog.child(caption);
    }
    dialog = dialog.child(strip);

    let key_state = state.clone();
    let key_view = weak_view.clone();
    let backdrop_state = state.clone();
    let backdrop_view = weak_view.clone();
    div()
        .id(SharedString::from(format!(
            "openui-gallery-modal-overlay-{node_key}"
        )))
        .debug_selector({
            let key = selector_key.to_owned();
            move || format!("openui-gallery-modal-overlay-{key}")
        })
        .track_focus(&focus_handle.clone().tab_stop(true))
        .on_click(move |_event, _window, cx| {
            backdrop_state.update(cx, |state, cx| {
                state.close();
                cx.notify();
            });
            let _ = backdrop_view.update(cx, |_view, cx| cx.notify());
        })
        .on_key_down(move |event, _window, cx| {
            let handled = match event.keystroke.key.as_str() {
                "escape" => {
                    key_state.update(cx, |state, cx| {
                        state.close();
                        cx.notify();
                    });
                    true
                }
                "left" => {
                    key_state.update(cx, |state, cx| {
                        state.step_prev();
                        cx.notify();
                    });
                    true
                }
                "right" => {
                    key_state.update(cx, |state, cx| {
                        state.step_next(total);
                        cx.notify();
                    });
                    true
                }
                "home" => {
                    key_state.update(cx, |state, cx| {
                        state.open_at(0, total);
                        cx.notify();
                    });
                    true
                }
                "end" => {
                    key_state.update(cx, |state, cx| {
                        state.open_at(total.saturating_sub(1), total);
                        cx.notify();
                    });
                    true
                }
                _ => false,
            };
            if handled {
                let _ = key_view.update(cx, |_view, cx| cx.notify());
            }
        })
        .flex()
        .flex_col()
        .items_center()
        .w_full()
        .p(theme.spacing.xl)
        .rounded(theme.radius.three_xl)
        .bg(theme.surface.overlay)
        .child(dialog)
        .into_any_element()
}

fn render_gallery_image(
    image: &GalleryImage,
    index: usize,
    fit: ObjectFit,
    image_key: String,
    reduced_motion: bool,
    theme: &OpenUiTheme,
) -> AnyElement {
    let alt_text = SharedString::from(image.display_alt(index));
    let primary = theme.text.neutral_primary;
    let secondary = theme.text.neutral_secondary;
    let elevated = theme.surface.elevated;
    let loading_size = theme.typography.size_xs;

    let placeholder_alt = alt_text.clone();
    let fallback_alt = alt_text.clone();
    let placeholder = move || {
        image_fallback_box(
            placeholder_alt.clone(),
            format!("Could not load {fallback_alt}"),
            primary,
            secondary,
        )
    };

    if image.src.trim().is_empty() {
        return placeholder();
    }

    let loading_id = SharedString::from(format!("openui-gallery-loading-{image_key}"));
    let loading_alt = alt_text;
    let loading = move || {
        crate::components::media::image_loading_box(
            loading_id.clone(),
            loading_alt.clone(),
            elevated,
            primary,
            secondary,
            loading_size,
            reduced_motion,
        )
    };

    img(crate::components::media::image_source_from_str(&image.src))
        .id(SharedString::from(format!("openui-gallery-img-{image_key}")))
        .size_full()
        .object_fit(fit)
        .with_loading(loading)
        .with_fallback(placeholder)
        .into_any_element()
}

fn image_fallback_box(
    label: SharedString,
    detail: String,
    primary: Hsla,
    secondary: Hsla,
) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .px(px(12.0))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight(560.0))
                .text_color(secondary)
                .child("IMAGE"),
        )
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(px(13.0))
                .text_color(primary)
                .child(label),
        )
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(px(11.0))
                .text_color(secondary)
                .child(detail),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Carousel
// ---------------------------------------------------------------------------

/// Retained slide index, focus handle, and horizontal scroll handle for one `Carousel`.
struct CarouselState {
    current_index: usize,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
    focus_ring_suppressed: bool,
}

impl CarouselState {
    fn slide_left(&self, index: usize, stride: f32) -> f32 {
        match (
            self.scroll_handle.bounds_for_item(0),
            self.scroll_handle.bounds_for_item(index),
        ) {
            (Some(first), Some(item)) => f32::from(item.left() - first.left()).max(0.0),
            _ => stride * index as f32,
        }
    }

    fn step_to(&mut self, index: usize, total: usize, stride: f32) {
        if total == 0 {
            self.current_index = 0;
            return;
        }
        let target = index.min(total - 1);
        self.current_index = target;
        let raw_x = self.slide_left(target, stride);
        let max_x = f32::from(self.scroll_handle.max_offset().width).max(0.0);
        let clamped_x = if max_x > 0.0 {
            raw_x.min(max_x)
        } else {
            raw_x
        };
        self.scroll_handle.set_offset(point(px(-clamped_x), px(0.0)));
    }

    fn step_prev(&mut self, total: usize, stride: f32) {
        if total == 0 {
            self.current_index = 0;
            return;
        }
        let max_x = f32::from(self.scroll_handle.max_offset().width).max(0.0);
        let scrolled_x = (-f32::from(self.scroll_handle.offset().x)).max(0.0);
        let target = if max_x > 0.0 {
            (0..total)
                .rev()
                .find(|&idx| self.slide_left(idx, stride) < scrolled_x - 2.0)
                .unwrap_or(0)
        } else {
            self.current_index.saturating_sub(1)
        };
        self.step_to(target, total, stride);
    }

    fn step_next(&mut self, total: usize, stride: f32) {
        if total == 0 {
            self.current_index = 0;
            return;
        }
        let max_x = f32::from(self.scroll_handle.max_offset().width).max(0.0);
        let scrolled_x = (-f32::from(self.scroll_handle.offset().x)).max(0.0);
        let target = if max_x > 0.0 {
            (0..total)
                .find(|&idx| self.slide_left(idx, stride) > scrolled_x + 2.0)
                .unwrap_or(total - 1)
        } else {
            (self.current_index + 1).min(total - 1)
        };
        self.step_to(target, total, stride);
    }
}

fn render_carousel(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let slides_raw = props::array(&element.props, "children").unwrap_or(&[]);
    if slides_raw.is_empty() {
        return div().into_any_element();
    }

    let theme = cx.openui_theme().clone();
    let variant = props::enum_or(&element.props, "variant", &["card", "sunk"], "card");
    let card_bg = if variant == "sunk" {
        theme.surface.sunk
    } else {
        theme.surface.foreground
    };

    let node_key = scope.node_key();
    let selector_key = element
        .statement_id
        .as_deref()
        .unwrap_or(&node_key)
        .to_owned();
    let weak_view = scope.weak_view();
    let interactive = !scope.streaming();
    let slide_count = slides_raw.len();

    let state = scope.widget::<CarouselState>(cx, |cx| CarouselState {
        current_index: 0,
        scroll_handle: ScrollHandle::new(),
        focus_handle: cx.focus_handle(),
        focus_ring_suppressed: false,
    });
    let gap = theme.spacing.m;
    let stride = 280.0 + f32::from(gap);
    let (current_index, scroll_handle, focus_handle, ring_suppressed) = {
        let stored = state.read(cx);
        (
            stored.current_index.min(slide_count.saturating_sub(1)),
            stored.scroll_handle.clone(),
            stored.focus_handle.clone(),
            stored.focus_ring_suppressed,
        )
    };
    let is_focused = focus_handle.is_focused(window);
    let focus_visible = is_focused && !ring_suppressed;
    let scrolled_x = (-f32::from(scroll_handle.offset().x)).max(0.0);
    let max_x = f32::from(scroll_handle.max_offset().width).max(0.0);
    let effective_index = if max_x > 0.0 {
        if scrolled_x >= max_x - 2.0 {
            slide_count.saturating_sub(1)
        } else if let Some(first) = scroll_handle.bounds_for_item(0) {
            (0..slide_count)
                .filter_map(|idx| {
                    scroll_handle.bounds_for_item(idx).map(|b| {
                        let ox = f32::from(b.left() - first.left()).max(0.0);
                        (idx, (ox - scrolled_x).abs())
                    })
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(idx, _)| idx)
                .unwrap_or(current_index)
        } else {
            ((scrolled_x / stride).round() as usize).min(slide_count.saturating_sub(1))
        }
    } else {
        current_index
    };

    let mut slide_cards: Vec<AnyElement> = Vec::with_capacity(slide_count);
    for (index, slide_value) in slides_raw.iter().enumerate() {
        let slide_children = match slide_value {
            Value::Array(items) => {
                let mut slide_scope =
                    scope.child(PathSegment::new("children", Some(index), "slide"));
                slide_scope.render_children("items", items, window, cx)
            }
            other => vec![scope.render_child("children", index, other, window, cx)],
        };

        let card = div()
            .id(SharedString::from(format!(
                "openui-carousel-slide-{node_key}-{index}"
            )))
            .debug_selector({
                let key = selector_key.clone();
                move || format!("openui-carousel-slide-{key}-{index}")
            })
            .flex()
            .flex_col()
            .gap(theme.spacing.m)
            .w(px(280.0))
            .max_w_full()
            .flex_shrink_0()
            .p(theme.spacing.m)
            .rounded(theme.radius.two_xl)
            .border_1()
            .border_color(theme.border.default)
            .bg(card_bg)
            .children(slide_children);
        slide_cards.push(card.into_any_element());
    }

    let mut track = div()
        .id(SharedString::from(format!(
            "openui-carousel-track-{node_key}"
        )))
        .track_scroll(&scroll_handle)
        .flex()
        .flex_row()
        .gap(gap)
        .w_full()
        .min_w(px(0.0))
        .overflow_x_scroll()
        .children(slide_cards);
    // Keep vertical wheel events scrolling the outer timeline instead of hijacking X.
    track.style().restrict_scroll_to_axis = Some(true);

    let key_state = state.clone();
    let key_view = weak_view.clone();
    let mouse_state = state.clone();
    let mut viewport = div()
        .id(SharedString::from(format!(
            "openui-carousel-viewport-{node_key}"
        )))
        .debug_selector({
            let key = selector_key.clone();
            move || format!("openui-carousel-viewport-{key}")
        })
        .relative()
        .w_full()
        .min_w(px(0.0))
        .rounded(theme.radius.two_xl)
        .overflow_hidden()
        .track_focus(&focus_handle.clone().tab_stop(true))
        .when(focus_visible, |this| {
            this.border_2().border_color(theme.border.interactive_selected)
        })
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            mouse_state.update(cx, |state, _| state.focus_ring_suppressed = true);
        })
        .on_key_down(move |event, _window, cx| {
            let handled = match event.keystroke.key.as_str() {
                "left" => {
                    key_state.update(cx, |state, cx| {
                        state.focus_ring_suppressed = false;
                        state.step_prev(slide_count, stride);
                        cx.notify();
                    });
                    true
                }
                "right" => {
                    key_state.update(cx, |state, cx| {
                        state.focus_ring_suppressed = false;
                        state.step_next(slide_count, stride);
                        cx.notify();
                    });
                    true
                }
                "home" => {
                    key_state.update(cx, |state, cx| {
                        state.focus_ring_suppressed = false;
                        state.step_to(0, slide_count, stride);
                        cx.notify();
                    });
                    true
                }
                "end" => {
                    key_state.update(cx, |state, cx| {
                        state.focus_ring_suppressed = false;
                        state.step_to(slide_count.saturating_sub(1), slide_count, stride);
                        cx.notify();
                    });
                    true
                }
                _ => false,
            };
            if handled {
                let _ = key_view.update(cx, |_view, cx| cx.notify());
            }
        })
        .child(track);

    if slide_count > 1 {
        let can_prev = interactive && (effective_index > 0 || scrolled_x > 1.0);
        let can_next = interactive
            && effective_index + 1 < slide_count
            && (max_x <= 0.0 || scrolled_x + 1.0 < max_x);

        let prev_state = state.clone();
        let prev_view = weak_view.clone();
        let prev_btn = icon_action_button(
            format!("openui-carousel-prev-{node_key}"),
            format!("openui-carousel-prev-{selector_key}"),
            render_arrow_chevron(theme.text.neutral_primary, false),
            can_prev,
            &theme,
            move |_event, _window, cx| {
                prev_state.update(cx, |state, cx| {
                    state.step_prev(slide_count, stride);
                    cx.notify();
                });
                let _ = prev_view.update(cx, |_view, cx| cx.notify());
            },
        );

        let next_state = state.clone();
        let next_view = weak_view.clone();
        let next_btn = icon_action_button(
            format!("openui-carousel-next-{node_key}"),
            format!("openui-carousel-next-{selector_key}"),
            render_arrow_chevron(theme.text.neutral_primary, true),
            can_next,
            &theme,
            move |_event, _window, cx| {
                next_state.update(cx, |state, cx| {
                    state.step_next(slide_count, stride);
                    cx.notify();
                });
                let _ = next_view.update(cx, |_view, cx| cx.notify());
            },
        );

        viewport = viewport
            .child(
                div()
                    .absolute()
                    .top(gpui::relative(0.5))
                    .mt(px(-14.0))
                    .left(px(6.0))
                    .child(prev_btn),
            )
            .child(
                div()
                    .absolute()
                    .top(gpui::relative(0.5))
                    .mt(px(-14.0))
                    .right(px(6.0))
                    .child(next_btn),
            );
    }

    let mut container = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s)
        .w_full()
        .min_w(px(0.0))
        .child(viewport);

    if slide_count > 1 {
        let mut dots = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(theme.spacing.xs);

        for index in 0..slide_count {
            let active = index == effective_index;
            let dot_state = state.clone();
            let dot_view = weak_view.clone();
            let mut dot = div()
                .id(SharedString::from(format!(
                    "openui-carousel-dot-{node_key}-{index}"
                )))
                .debug_selector({
                    let key = selector_key.clone();
                    move || format!("openui-carousel-dot-{key}-{index}")
                })
                .h(px(6.0))
                .w(if active { px(18.0) } else { px(6.0) })
                .rounded(theme.radius.full)
                .bg(if active {
                    theme.text.neutral_primary
                } else {
                    theme.border.interactive
                });
            if interactive {
                dot = dot
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.text.neutral_secondary))
                    .on_click(move |_event, _window, cx| {
                        dot_state.update(cx, |state, cx| {
                            state.step_to(index, slide_count, stride);
                            cx.notify();
                        });
                        let _ = dot_view.update(cx, |_view, cx| cx.notify());
                    });
            }
            dots = dots.child(dot);
        }

        let counter = text_preset(div(), &theme.typography.body_xs())
            .text_color(theme.text.neutral_secondary)
            .child(SharedString::from(format!(
                "{} / {}",
                effective_index + 1,
                slide_count
            )));

        container = container.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(theme.spacing.s)
                .child(dots)
                .child(counter),
        );
    }

    motion::enter(container, scope)
}

// ---------------------------------------------------------------------------
// Shared button & vector icon helpers
// ---------------------------------------------------------------------------

fn icon_action_button(
    id: String,
    selector: String,
    icon: AnyElement,
    enabled: bool,
    theme: &OpenUiTheme,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut button = div()
        .id(SharedString::from(id))
        .debug_selector(move || selector.clone())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(28.0))
        .h(px(28.0))
        .rounded(theme.radius.s)
        .border_1()
        .border_color(theme.border.interactive)
        .bg(theme.surface.foreground)
        .shadow(theme.shadow.s.clone())
        .child(icon);

    if enabled {
        button = button
            .cursor_pointer()
            .hover(|style| style.bg(theme.surface.highlight))
            .on_click(on_click);
    } else {
        button = button.opacity(0.4);
    }

    button.into_any_element()
}

fn render_arrow_chevron(color: Hsla, right: bool) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(14.0))
        .h(px(14.0))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _cx| {
                    let cx = bounds.origin.x + bounds.size.width / 2.0;
                    let cy = bounds.origin.y + bounds.size.height / 2.0;
                    let dx = bounds.size.width * 0.16;
                    let dy = bounds.size.height * 0.28;
                    let (start_x, tip_x) = if right {
                        (cx - dx, cx + dx)
                    } else {
                        (cx + dx, cx - dx)
                    };
                    let mut path = PathBuilder::stroke(px(1.75));
                    path.move_to(point(start_x, cy - dy));
                    path.line_to(point(tip_x, cy));
                    path.line_to(point(start_x, cy + dy));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

fn render_close_icon(color: Hsla) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(14.0))
        .h(px(14.0))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _cx| {
                    let cx = bounds.origin.x + bounds.size.width / 2.0;
                    let cy = bounds.origin.y + bounds.size.height / 2.0;
                    let r = bounds.size.width.min(bounds.size.height) * 0.26;
                    let mut path = PathBuilder::stroke(px(1.75));
                    path.move_to(point(cx - r, cy - r));
                    path.line_to(point(cx + r, cy + r));
                    path.move_to(point(cx + r, cy - r));
                    path.line_to(point(cx - r, cy + r));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}
