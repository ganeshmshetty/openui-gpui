//! Layout and structure components.
//!
//! `Stack`, `Card`, `CardHeader`, `SectionBlock`, `Separator`, and `Modal`.
//! Everything reads evaluated props from
//! the [`ElementNode`] and renders through the active [`OpenUiTheme`].
//!
//! The small schema/signature helpers at the bottom of this module are
//! `pub(crate)` so the sibling component modules can share them.

use std::collections::BTreeSet;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, BoxShadow, Div, FocusHandle, Hsla, MouseButton,
    PathBuilder, Pixels, SharedString, TextStyle, Window, canvas, div, point, px,
};
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion::{self, ease_out_quint};
use openui_gpui::ordered::OrderedJson;
use openui_gpui::typed::{ComponentSpec, TypedProp, ref_schema, typed_schema};
use openui_gpui::{ElementNode, PathSegment, PropMap, Value};

use crate::primitives::MotionReveal;
use crate::props;
use crate::theme::{ActiveTheme, OpenUiTheme};

// ---------------------------------------------------------------------------
// Helpers shared by the component modules
// ---------------------------------------------------------------------------

/// Builds a required prop.
pub(crate) fn prop(name: &str, schema: OrderedJson, signature: &str) -> TypedProp {
    TypedProp::new(name, schema, signature)
}

/// Builds an optional prop.
pub(crate) fn optional(mut prop: TypedProp) -> TypedProp {
    prop.required = false;
    prop
}

/// Marks a prop as accepting a `$binding<T>` value.
pub(crate) fn bindable(mut prop: TypedProp) -> TypedProp {
    prop.bindable = true;
    prop
}

/// `{ "type": "array", "items": <item> }`.
pub(crate) fn array_schema(item: OrderedJson) -> OrderedJson {
    OrderedJson::object([
        ("type", OrderedJson::String("array".to_owned())),
        ("items", item),
    ])
}

/// An array of arbitrary values.
pub(crate) fn any_array_schema() -> OrderedJson {
    array_schema(OrderedJson::Object(Default::default()))
}

/// A schema accepting any JSON value.
pub(crate) fn any_schema() -> OrderedJson {
    OrderedJson::Object(Default::default())
}

/// A `{ "type": "string", "enum": [...] }` schema.
pub(crate) fn enum_schema(values: &[&str]) -> OrderedJson {
    OrderedJson::object([
        ("type", OrderedJson::String("string".to_owned())),
        (
            "enum",
            OrderedJson::Array(
                values
                    .iter()
                    .map(|value| OrderedJson::String((*value).to_owned()))
                    .collect(),
            ),
        ),
    ])
}

/// A `"a" | "b"` signature fragment.
pub(crate) fn enum_signature(values: &[&str]) -> String {
    values
        .iter()
        .map(|value| format!("\"{value}\""))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// An `any[]` children prop.
pub(crate) fn children_prop() -> TypedProp {
    prop("children", any_array_schema(), "any[]")
}

/// Optional `children`.
pub(crate) fn optional_children_prop() -> TypedProp {
    optional(children_prop())
}

/// An optional array prop.
pub(crate) fn optional_array_prop(name: &str, item: OrderedJson, signature: &str) -> TypedProp {
    optional(prop(name, array_schema(item), signature))
}

/// Renders the element's `children` array (when any) under stable paths.
pub(crate) fn render_children(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let children = props::children(element);
    scope.render_children("children", children, window, cx)
}

/// Applies a theme text preset to a `Div`.
pub(crate) fn text_preset(mut element: Div, style: &TextStyle) -> Div {
    element = element
        .font(style.font())
        .text_size(style.font_size)
        .line_height(style.line_height);
    element
}

/// Formats a scalar [`Value`] for display; containers yield `None`.
pub(crate) fn value_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.to_string()),
        Value::Number(number) => Some(openui_gpui::core::js::number_to_string(*number)),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// Reads a string prop, accepting numbers and booleans as text.
pub(crate) fn text_value(props: &PropMap, key: &str) -> Option<String> {
    props.get(key).and_then(value_text)
}

/// Maps an OpenUI spacing token to the theme scale.
pub(crate) fn spacing(theme: &OpenUiTheme, token: Option<&str>, fallback: Pixels) -> Pixels {
    match token.unwrap_or("m") {
        "none" | "0" => theme.spacing.zero,
        "3xs" => theme.spacing.three_xs,
        "2xs" => theme.spacing.two_xs,
        "xs" => theme.spacing.xs,
        "s" => theme.spacing.s,
        "s-m" => theme.spacing.s_m,
        "m" => theme.spacing.m,
        "m-l" => theme.spacing.m_l,
        "l" => theme.spacing.l,
        "xl" => theme.spacing.xl,
        "2xl" => theme.spacing.two_xl,
        "3xl" => theme.spacing.three_xl,
        other => other.parse::<f32>().ok().map(px).unwrap_or(fallback),
    }
}

fn align_class(element: Div, value: Option<&str>) -> Div {
    match value {
        Some("start") => element.items_start(),
        Some("center") => element.items_center(),
        Some("end") => element.items_end(),
        Some("baseline") => element.items_baseline(),
        // `stretch` is the flex default; no style override is needed.
        _ => element,
    }
}

fn justify_class(element: Div, value: Option<&str>) -> Div {
    match value {
        Some("center") => element.justify_center(),
        Some("end") => element.justify_end(),
        Some("between") => element.justify_between(),
        Some("around") | Some("evenly") => element.justify_around(),
        _ => element.justify_start(),
    }
}

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

/// Registers layout components.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(
            ComponentSpec::new(
                "Stack",
                Some(
                    "Flex container. direction is row or column (default column), gap is the theme spacing scale, align/justify use flex values."
                        .to_owned(),
                ),
                vec![
                    children_prop(),
                    optional(prop(
                        "direction",
                        enum_schema(&["row", "column"]),
                        &enum_signature(&["row", "column"]),
                    )),
                    optional(prop(
                        "gap",
                        enum_schema(&["none", "xs", "s", "m", "l", "xl", "2xl"]),
                        &enum_signature(&["none", "xs", "s", "m", "l", "xl", "2xl"]),
                    )),
                    optional(prop(
                        "align",
                        enum_schema(&["start", "center", "end", "stretch", "baseline"]),
                        &enum_signature(&["start", "center", "end", "stretch", "baseline"]),
                    )),
                    optional(prop(
                        "justify",
                        enum_schema(&["start", "center", "end", "between", "around", "evenly"]),
                        &enum_signature(&["start", "center", "end", "between", "around", "evenly"]),
                    )),
                    optional(prop("wrap", typed_schema("boolean"), "boolean")),
                ],
            ),
            render_stack,
        )
        .component_spec(
            ComponentSpec::new(
                "Card",
                Some(
                    "Surface container with a hairline border, radius, padding and small shadow. Call Card([children]) (defaults: variant=\"card\", direction=\"column\", gap=\"m\"). Arg 2 is variant (card | sunk | clear), NOT direction."
                        .to_owned(),
                ),
                vec![
                    children_prop(),
                    optional(prop(
                        "variant",
                        enum_schema(&["card", "sunk", "clear"]),
                        &enum_signature(&["card", "sunk", "clear"]),
                    )),
                    optional(prop(
                        "direction",
                        enum_schema(&["row", "column"]),
                        &enum_signature(&["row", "column"]),
                    )),
                    optional(prop(
                        "gap",
                        enum_schema(&["none", "xs", "s", "m", "l", "xl", "2xl"]),
                        &enum_signature(&["none", "xs", "s", "m", "l", "xl", "2xl"]),
                    )),
                    optional(prop(
                        "align",
                        enum_schema(&["start", "center", "end", "stretch", "baseline"]),
                        &enum_signature(&["start", "center", "end", "stretch", "baseline"]),
                    )),
                    optional(prop(
                        "justify",
                        enum_schema(&["start", "center", "end", "between", "around", "evenly"]),
                        &enum_signature(&["start", "center", "end", "between", "around", "evenly"]),
                    )),
                    optional(prop("wrap", typed_schema("boolean"), "boolean")),
                ],
            ),
            render_card,
        )
        .component_spec(
            ComponentSpec::new(
                "CardHeader",
                Some("Heading and optional subtitle for a card section.".to_owned()),
                vec![
                    optional(prop("title", typed_schema("string"), "string")),
                    optional(prop("subtitle", typed_schema("string"), "string")),
                    optional(prop(
                        "variant",
                        enum_schema(&["default", "small"]),
                        &enum_signature(&["default", "small"]),
                    )),
                ],
            ),
            render_card_header,
        )
        .component_spec(
            ComponentSpec::new(
                "SectionBlock",
                Some(
                    "Collapsible sections. `sections` is a SectionItem list; `isFoldable: false` renders plain sections.".to_owned(),
                ),
                vec![
                    prop(
                        "sections",
                        array_schema(ref_schema("SectionItem")),
                        "SectionItem[]",
                    ),
                    optional(prop("isFoldable", typed_schema("boolean"), "boolean")),
                ],
            ),
            render_section,
        )
        .component_spec(
            ComponentSpec::new(
                "SectionItem",
                Some("One SectionBlock section: value, trigger label and content.".to_owned()),
                vec![
                    prop("value", typed_schema("string"), "string"),
                    prop("trigger", typed_schema("string"), "string"),
                    prop("content", any_array_schema(), "any[]"),
                ],
            ),
            render_section_item,
        )
        .component_spec(
            ComponentSpec::new(
                "Separator",
                Some("Hairline divider, horizontal by default.".to_owned()),
                vec![optional(prop(
                    "orientation",
                    enum_schema(&["horizontal", "vertical"]),
                    &enum_signature(&["horizontal", "vertical"]),
                ))],
            ),
            render_separator,
        )
        .component_spec(
            ComponentSpec::new(
                "Modal",
                Some(
                    "Elevated dialog panel. open=false hides it; title and children render inside a bordered surface with a tinted backdrop."
                        .to_owned(),
                ),
                vec![
                    prop("title", typed_schema("string"), "string"),
                    prop("children", any_array_schema(), "any[]"),
                    optional(bindable(prop("open", typed_schema("boolean"), "boolean"))),
                    optional(prop(
                        "size",
                        enum_schema(&["sm", "md", "lg"]),
                        &enum_signature(&["sm", "md", "lg"]),
                    )),
                ],
            ),
            render_modal,
        )
}

// ---------------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------------

fn render_stack(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let direction = text_value(&element.props, "direction");
    let is_row = direction.as_deref() == Some("row");
    let gap = spacing(
        &theme,
        text_value(&element.props, "gap").as_deref(),
        theme.spacing.m,
    );
    let align = text_value(&element.props, "align");
    let wrap = props::boolean(&element.props, "wrap").unwrap_or(false);
    // Upstream Stack: a wrapping row falls back to `justify: start` when
    // `between` is requested, because space-between is meaningless per line.
    let justify = match text_value(&element.props, "justify") {
        Some(value) if wrap && value == "between" => Some("start".to_owned()),
        other => other,
    };
    let children = render_children(element, scope, window, cx);

    let mut container = div().flex().gap(gap);
    container = if is_row {
        container.flex_row()
    } else {
        container.flex_col()
    };
    container = align_class(container, align.as_deref());
    container = justify_class(container, justify.as_deref());
    if wrap {
        container = container.flex_wrap();
    }
    motion::enter(container.children(children), scope)
}

fn card_header_block(
    theme: &OpenUiTheme,
    title: Option<&str>,
    subtitle: Option<&str>,
    small: bool,
) -> Div {
    let mut header = div()
        .flex()
        .flex_col()
        .gap(if small {
            theme.spacing.two_xs
        } else {
            theme.spacing.xs
        })
        .w_full();
    let title_style = if small {
        theme.typography.body_default_heavy()
    } else {
        theme.typography.heading_sm()
    };
    let subtitle_style = if small {
        theme.typography.body_sm()
    } else {
        theme.typography.body_default()
    };
    if let Some(title) = title.filter(|title| !title.is_empty()) {
        header = header.child(
            text_preset(div(), &title_style)
                .text_color(theme.text.neutral_primary)
                .child(SharedString::from(title.to_owned())),
        );
    }
    if let Some(subtitle) = subtitle.filter(|subtitle| !subtitle.is_empty()) {
        header = header.child(
            text_preset(div(), &subtitle_style)
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(subtitle.to_owned())),
        );
    }
    header
}

fn render_card(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let raw_variant = text_value(&element.props, "variant");
    let raw_direction = text_value(&element.props, "direction");
    let raw_gap = text_value(&element.props, "gap");
    // Tolerate models that accidentally pass Stack's `(direction, gap)` into Card's `(variant, direction)`.
    let (variant, direction, gap_token) = if matches!(raw_variant.as_deref(), Some("row" | "column"))
    {
        let shifted_gap = if raw_gap.is_none()
            && matches!(
                raw_direction.as_deref(),
                Some("none" | "0" | "xs" | "s" | "m" | "l" | "xl" | "2xl")
            ) {
            raw_direction
        } else {
            raw_gap
        };
        ("card".to_owned(), raw_variant, shifted_gap)
    } else {
        (
            raw_variant.unwrap_or_else(|| "card".to_owned()),
            raw_direction,
            raw_gap,
        )
    };
    let is_row = direction.as_deref() == Some("row");
    let gap = spacing(&theme, gap_token.as_deref(), theme.spacing.m);
    let align = text_value(&element.props, "align");
    let justify = text_value(&element.props, "justify");
    let wrap = props::boolean(&element.props, "wrap").unwrap_or(false);
    let children = render_children(element, scope, window, cx);

    let mut card = div().flex().gap(gap).w_full();
    card = if is_row {
        card.flex_row()
    } else {
        card.flex_col()
    };
    card = align_class(card, align.as_deref());
    card = justify_class(card, justify.as_deref());
    if wrap {
        card = card.flex_wrap();
    }

    card = match variant.as_str() {
        "sunk" => card
            .p(theme.spacing.l)
            .rounded(theme.radius.three_xl)
            .bg(theme.surface.foreground)
            .border_1()
            .border_color(theme.border.default)
            .shadow(theme.shadow.s.clone()),
        "clear" => card
            .px(theme.spacing.l)
            .rounded(theme.radius.three_xl)
            .bg(theme.surface.foreground.opacity(0.0)),
        // The generated UI blends into the chat surface by default; callers
        // opt into a visible surface with `variant: "sunk"`.
        _ => card.p(theme.spacing.l),
    };

    motion::enter(card.children(children), scope)
}

fn render_card_header(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let title = text_value(&element.props, "title");
    let subtitle = text_value(&element.props, "subtitle");
    let small = text_value(&element.props, "variant").as_deref() == Some("small");
    motion::enter(
        card_header_block(&theme, title.as_deref(), subtitle.as_deref(), small),
        scope,
    )
}

#[derive(Default)]
struct SectionBlockState {
    open_values: BTreeSet<String>,
    interacted: bool,
    open_gen: u64,
    focus_handles: Vec<FocusHandle>,
    focus_ring_suppressed: bool,
}

impl SectionBlockState {
    fn toggle(&mut self, value: &str) {
        self.interacted = true;
        if !self.open_values.remove(value) {
            self.open_values.insert(value.to_owned());
            self.open_gen = self.open_gen.wrapping_add(1);
        }
    }
}

fn section_chevron(color: Hsla, open: bool) -> AnyElement {
    div()
        .flex()
        .flex_none()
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
                    let half = bounds.size.width * 0.28;
                    let dy = bounds.size.height * 0.16;
                    let (first_y, tip_y) = if open {
                        (cy + dy, cy - dy)
                    } else {
                        (cy - dy, cy + dy)
                    };
                    let mut path = PathBuilder::stroke(px(1.75));
                    path.move_to(point(cx - half, first_y));
                    path.line_to(point(cx, tip_y));
                    path.line_to(point(cx + half, first_y));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

fn render_section(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();

    // Upstream `SectionBlock(sections: SectionItem[], isFoldable?)`.
    let sections = props::array(&element.props, "sections").unwrap_or(&[]);
    let items: Vec<&std::sync::Arc<ElementNode>> =
        sections.iter().filter_map(Value::as_element).collect();
    if items.is_empty() {
        return div().into_any_element();
    }
    let foldable = props::boolean(&element.props, "isFoldable").unwrap_or(true);
    let node_key = scope.node_key();
    let selector_key = element
        .statement_id
        .as_deref()
        .unwrap_or(&node_key)
        .to_owned();

    if !foldable {
        let mut column = div().flex().flex_col().gap(theme.spacing.l).w_full();
        for (index, item) in items.iter().enumerate() {
            let trigger = text_value(&item.props, "trigger")
                .or_else(|| text_value(&item.props, "value"))
                .unwrap_or_default();
            let content = props::array(&item.props, "content")
                .or_else(|| item.props.get("children").and_then(Value::as_array))
                .unwrap_or(&[]);
            let mut section = div().flex().flex_col().gap(theme.spacing.s).w_full();
            if !trigger.is_empty() {
                section = section.child(
                    text_preset(div(), &theme.typography.body_default_heavy())
                        .text_color(theme.text.neutral_primary)
                        .child(SharedString::from(trigger)),
                );
            }
            let mut child = scope.child(PathSegment::new(
                "sections",
                Some(index),
                item.type_name.clone(),
            ));
            let children = child.render_children("content", content, window, cx);
            column = column.child(
                section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme.spacing.m)
                        .w_full()
                        .children(children),
                ),
            );
        }
        return motion::enter(column, scope);
    }

    let item_count = items.len();
    let keys: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            text_value(&item.props, "value")
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| index.to_string())
        })
        .collect();
    let state = scope.widget::<SectionBlockState>(cx, |_| SectionBlockState::default());
    let streaming = scope.streaming();
    state.update(cx, |state, cx| {
        while state.focus_handles.len() < item_count {
            state.focus_handles.push(cx.focus_handle());
        }
        if !state.interacted {
            if streaming {
                for key in &keys {
                    state.open_values.insert(key.clone());
                }
            } else if state.open_values.is_empty() {
                if let Some(first) = keys.first() {
                    state.open_values.insert(first.clone());
                }
            }
        }
    });
    let (open_values, interacted, open_gen, focus_handles, ring_suppressed) = {
        let stored = state.read(cx);
        (
            stored.open_values.clone(),
            stored.interacted,
            stored.open_gen,
            stored.focus_handles.clone(),
            stored.focus_ring_suppressed,
        )
    };
    let weak_view = scope.weak_view();
    let reduced = scope.motion_reduced();

    let mut column = div().flex().flex_col().gap(theme.spacing.l).w_full();
    for (index, item) in items.iter().enumerate() {
        let key = keys[index].clone();
        let is_open = open_values.contains(&key);
        let trigger_label = text_value(&item.props, "trigger")
            .or_else(|| text_value(&item.props, "value"))
            .unwrap_or_else(|| format!("Section {}", index + 1));
        let content = props::array(&item.props, "content")
            .or_else(|| item.props.get("children").and_then(Value::as_array))
            .unwrap_or(&[]);

        let trigger_focus = focus_handles[index].clone();
        let is_focused = trigger_focus.is_focused(window);
        let focus_visible = is_focused && !ring_suppressed;

        let click_state = state.clone();
        let click_view = weak_view.clone();
        let click_key = key.clone();
        let click_focus = trigger_focus.clone();

        let key_state = state.clone();
        let key_view = weak_view.clone();
        let key_handles = focus_handles.clone();

        let trigger_row = div()
            .id(SharedString::from(format!("section-trigger-{node_key}-{index}")))
            .debug_selector({
                let selector = selector_key.clone();
                move || format!("openui-section-trigger-{selector}-{index}")
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(theme.spacing.s)
            .w_full()
            .p(theme.spacing.m)
            .rounded(theme.radius.l)
            .cursor_pointer()
            .border_1()
            .border_color(if focus_visible {
                theme.border.interactive_selected
            } else {
                theme.border.default.opacity(0.0)
            })
            .track_focus(&trigger_focus.tab_stop(true))
            .hover(|style| style.bg(theme.surface.highlight_subtle))
            .on_mouse_down(MouseButton::Left, {
                let mouse_state = state.clone();
                move |_, _, cx| {
                    mouse_state.update(cx, |s, _| s.focus_ring_suppressed = true);
                }
            })
            .on_click(move |_event, window, cx| {
                click_focus.focus(window);
                click_state.update(cx, |state, cx| {
                    state.toggle(&click_key);
                    cx.notify();
                });
                let _ = click_view.update(cx, |_view, cx| cx.notify());
            })
            .on_key_down(move |event, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" | "space" => {
                        key_state.update(cx, |state, cx| {
                            state.focus_ring_suppressed = false;
                            state.toggle(&key);
                            cx.notify();
                        });
                        let _ = key_view.update(cx, |_view, cx| cx.notify());
                    }
                    "up" => {
                        let prev = if index == 0 { item_count - 1 } else { index - 1 };
                        key_state.update(cx, |s, cx| {
                            s.focus_ring_suppressed = false;
                            cx.notify();
                        });
                        key_handles[prev].focus(window);
                    }
                    "down" => {
                        let next = (index + 1) % item_count;
                        key_state.update(cx, |s, cx| {
                            s.focus_ring_suppressed = false;
                            cx.notify();
                        });
                        key_handles[next].focus(window);
                    }
                    "home" => {
                        key_state.update(cx, |s, cx| {
                            s.focus_ring_suppressed = false;
                            cx.notify();
                        });
                        key_handles[0].focus(window);
                    }
                    "end" => {
                        key_state.update(cx, |s, cx| {
                            s.focus_ring_suppressed = false;
                            cx.notify();
                        });
                        key_handles[item_count - 1].focus(window);
                    }
                    _ => {}
                }
            })
            .child(
                text_preset(div(), &theme.typography.body_default_heavy())
                    .flex_1()
                    .min_w(px(0.0))
                    .text_color(theme.text.neutral_primary)
                    .child(SharedString::from(trigger_label)),
            )
            .child(section_chevron(theme.text.neutral_secondary, is_open));

        let mut section = div()
            .flex()
            .flex_col()
            .w_full()
            .rounded(theme.radius.l)
            .border_1()
            .border_color(theme.border.default)
            .bg(theme.surface.sunk)
            .overflow_hidden()
            .child(trigger_row);

        if is_open {
            let mut child = scope.child(PathSegment::new(
                "sections",
                Some(index),
                item.type_name.clone(),
            ));
            let children = child.render_children("content", content, window, cx);
            let body = div()
                .flex()
                .flex_col()
                .gap(theme.spacing.m)
                .w_full()
                .px(theme.spacing.m)
                .pb(theme.spacing.m)
                .children(children)
                .into_any_element();
            if reduced || !interacted {
                section = section.child(body);
            } else {
                let reveal_id =
                    SharedString::from(format!("section-reveal-{node_key}-{index}-{open_gen}"));
                let anim_id =
                    SharedString::from(format!("section-anim-{node_key}-{index}-{open_gen}"));
                section = section.child(MotionReveal::new(reveal_id, 0.0, body).with_animation(
                    anim_id,
                    Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                    |mut reveal, progress| {
                        reveal.set_progress(progress);
                        reveal
                    },
                ));
            }
        }
        column = column.child(section);
    }
    motion::enter(column, scope)
}

fn render_section_item(
    _element: &ElementNode,
    _scope: &mut openui_gpui::RenderScope<'_>,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    // SectionItem is passive; SectionBlock renders its `content`.
    div().into_any_element()
}

fn render_separator(
    element: &ElementNode,
    _scope: &mut openui_gpui::RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let vertical = text_value(&element.props, "orientation").as_deref() == Some("vertical");
    if vertical {
        div()
            .w(px(1.0))
            .h_full()
            .min_h(px(16.0))
            .bg(theme.border.default)
            .flex_none()
            .into_any_element()
    } else {
        div()
            .h(px(1.0))
            .w_full()
            .bg(theme.border.default)
            .flex_none()
            .into_any_element()
    }
}

struct ModalState {
    focus_handle: FocusHandle,
    was_open: bool,
}

fn render_modal(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let open_binding = element
        .props
        .get("open")
        .and_then(Value::as_binding)
        .cloned();
    let open = props::boolean(&element.props, "open")
        .or_else(|| text_value(&element.props, "open").map(|value| value == "true"))
        .or_else(|| {
            open_binding
                .as_ref()
                .and_then(|binding| scope.state(&binding.target))
                .and_then(|value| value.as_bool())
        });
    let state = scope.widget::<ModalState>(cx, |cx| ModalState {
        focus_handle: cx.focus_handle(),
        was_open: false,
    });
    // Treats `true` or `"true"` as open; a missing `open` (or `false`) keeps
    // the modal hidden.
    if open != Some(true) {
        if state.read(cx).was_open {
            state.update(cx, |s, _| s.was_open = false);
        }
        return div().into_any_element();
    }

    let focus_handle = state.read(cx).focus_handle.clone();
    if !state.read(cx).was_open {
        state.update(cx, |s, _| s.was_open = true);
        focus_handle.focus(window);
    }

    let title = text_value(&element.props, "title").filter(|title| !title.is_empty());
    let children = render_children(element, scope, window, cx);
    let width = match text_value(&element.props, "size").as_deref() {
        Some("sm") => px(400.0),
        Some("lg") => px(720.0),
        _ => px(560.0),
    };
    let max_height = (window.viewport_size().height - px(48.0)).max(px(240.0));
    let node_key = scope.node_key();
    let selector_key = element
        .statement_id
        .as_deref()
        .unwrap_or(&node_key)
        .to_owned();
    let weak_view = scope.weak_view();
    let dismiss_target = open_binding.map(|binding| binding.target.clone());

    let mut panel = div()
        .id(SharedString::from(format!("modal-panel-{node_key}")))
        .debug_selector({
            let key = selector_key.clone();
            move || format!("openui-modal-panel-{key}")
        })
        .occlude()
        .track_focus(&focus_handle.tab_stop(true))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(|_, _, cx| {
            cx.stop_propagation();
        })
        .flex()
        .flex_col()
        .w_full()
        .max_w(width)
        .max_h(max_height)
        .overflow_hidden()
        .rounded(theme.radius.xl)
        .bg(theme.surface.foreground)
        .border_1()
        .border_color(theme.border.default)
        .shadow(vec![BoxShadow {
            color: gpui::hsla(0.0, 0.0, 0.0, 0.2),
            offset: point(px(0.0), px(16.0)),
            blur_radius: px(48.0),
            spread_radius: px(0.0),
        }]);

    if let Some(target) = dismiss_target.clone() {
        let view = weak_view.clone();
        panel = panel.on_key_down(move |event, _window, cx| {
            if event.keystroke.key.as_str() == "escape" {
                let target = target.clone();
                let _ = view.update(cx, |view, cx| {
                    view.set_state(&target, Value::Bool(false), cx);
                });
            }
        });
    }

    if title.is_some() || dismiss_target.is_some() {
        let mut header = div()
            .flex()
            .flex_none()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(theme.spacing.s)
            .px(theme.spacing.m)
            .py(theme.spacing.m)
            .border_b_1()
            .border_color(theme.border.default);
        header = header.child(if let Some(title) = title {
            text_preset(div(), &theme.typography.body_default_heavy())
                .text_color(theme.text.neutral_primary)
                .child(SharedString::from(title))
        } else {
            div()
        });
        if let Some(target) = dismiss_target.clone() {
            let view = weak_view.clone();
            let close_selector = format!("openui-modal-close-{selector_key}");
            header = header.child(
                div()
                    .id(SharedString::from(format!("modal-close-{node_key}")))
                    .debug_selector(move || close_selector.clone())
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(24.0))
                    .h(px(24.0))
                    .rounded(theme.radius.s)
                    .cursor_pointer()
                    .text_size(theme.typography.size_md)
                    .text_color(theme.text.neutral_secondary)
                    .hover(|style| {
                        style
                            .bg(theme.surface.highlight)
                            .text_color(theme.text.neutral_primary)
                    })
                    .on_click(move |_event, _window, cx| {
                        let target = target.clone();
                        let _ = view.update(cx, |view, cx| {
                            view.set_state(&target, Value::Bool(false), cx);
                        });
                    })
                    .child(SharedString::from("×")),
            );
        }
        panel = panel.child(header);
    }

    panel = panel.child(
        div()
            .id(SharedString::from(format!("modal-body-{node_key}")))
            .debug_selector({
                let key = selector_key.clone();
                move || format!("openui-modal-body-{key}")
            })
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .gap(theme.spacing.m)
            .p(theme.spacing.m)
            .children(children),
    );

    // The runtime renders inside a scrolling message column, so a true
    // viewport overlay is not available here. Use a tinted, padded backdrop
    // around the elevated panel instead, dismissing on backdrop click.
    let mut backdrop = div()
        .id(SharedString::from(format!("modal-backdrop-{node_key}")))
        .debug_selector(move || format!("openui-modal-backdrop-{selector_key}"))
        .flex()
        .flex_col()
        .items_center()
        .w_full()
        .p(theme.spacing.xl)
        .rounded(theme.radius.three_xl)
        .bg(theme.surface.overlay)
        .child(panel);

    if let Some(target) = dismiss_target {
        let view = weak_view;
        backdrop = backdrop.on_click(move |_event, _window, cx| {
            let target = target.clone();
            let _ = view.update(cx, |view, cx| {
                view.set_state(&target, Value::Bool(false), cx);
            });
        });
    }

    motion::enter_any(backdrop.into_any_element(), scope)
}
