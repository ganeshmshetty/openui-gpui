//! Card block families (`SnippetCardBlock/Item`, `OverviewCardBlock/Item`,
//! `ContextCardBlock/Item`, `CompositeCardBlock/Item`, `VisualCardBlock/Item`).

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ColorSpace, Div, FocusHandle, Hsla, MouseButton, ObjectFit, PathBuilder,
    Pixels, SharedString, Window, canvas, div, hsla, img, linear_color_stop, linear_gradient,
    point, px,
};
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion;
use openui_gpui::ordered::{OrderedJson, OrderedObject};
use openui_gpui::typed::{
    ComponentSpec, TypedProp, any_of, object_schema, ref_schema, typed_schema,
};
use openui_gpui::{
    ActionContext, ActionPlan, ActionStep, ElementNode, PathSegment, PropMap, RenderScope, Value,
};

use crate::components::layout::{
    any_array_schema, any_schema, array_schema, enum_schema, enum_signature, optional, prop,
    spacing, text_preset, text_value, value_text,
};
use crate::props;
use crate::theme::{ActiveTheme, OpenUiTheme};

const COMPOSITE_CARD_CHART_HEIGHT: f64 = 180.0;

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

fn defaulted_str(mut prop: TypedProp, value: &str) -> TypedProp {
    prop.default = Some(OrderedJson::String(value.to_owned()));
    prop
}

fn defaulted_bool(mut prop: TypedProp, value: bool) -> TypedProp {
    prop.default = Some(OrderedJson::Bool(value));
    prop
}

fn defaulted_empty_array(mut prop: TypedProp) -> TypedProp {
    prop.default = Some(OrderedJson::Array(Vec::new()));
    prop
}

fn block_common_props(item_name: &str, layouts: &[&str]) -> Vec<TypedProp> {
    vec![
        prop(
            "items",
            array_schema(ref_schema(item_name)),
            &format!("{item_name}[]"),
        ),
        defaulted_str(
            prop("layout", enum_schema(layouts), &enum_signature(layouts)),
            "grid",
        ),
        defaulted_bool(prop("responsive", typed_schema("boolean"), "boolean"), true),
        optional(prop("action", any_schema(), "action")),
        optional(prop(
            "gap",
            any_of(vec![typed_schema("number"), typed_schema("string")]),
            "number | string",
        )),
    ]
}

/// Registers the five card block families and their item schemas.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    let footer_price_prop = optional(prop(
        "price",
        any_schema(),
        "BoldText | MetricIndicatorWithStrikethrough",
    ));
    let footer_button_prop = optional(prop("button", any_schema(), "Button"));
    let composite_footer_props = vec![footer_price_prop, footer_button_prop];
    let composite_footer_schema = object_schema(&composite_footer_props, true, false);
    let composite_footer_sig = openui_gpui::typed::object_signature(&composite_footer_props);

    builder
        // 1. SnippetCardBlock & SnippetCardItem
        .component_spec(
            ComponentSpec::new(
                "SnippetCardItem",
                Some("One row-style snippet card: a label on the left (IconText or ImageText) and an optional value on the right (Text or BoldText).".to_owned()),
                vec![
                    defaulted_str(prop("id", typed_schema("string"), "string"), ""),
                    prop("lhs", any_schema(), "IconText | ImageText"),
                    optional(prop("rhs", any_schema(), "Text | BoldText")),
                ],
            ),
            render_standalone_snippet_item,
        )
        .component_spec(
            ComponentSpec::new(
                "SnippetCardBlock",
                Some("A responsive grid of compact label/value cards (2 per row) for showing several short facts side by side; optionally clickable with a shared action.".to_owned()),
                block_common_props("SnippetCardItem", &["grid"]),
            ),
            render_snippet_card_block,
        )
        // 2. OverviewCardBlock & OverviewCardItem
        .component_spec(
            ComponentSpec::new(
                "OverviewCardItem",
                Some("One overview card: a heading slot at the top (IconText, ImageText or Text) and an optional MetricIndicatorInline at the bottom.".to_owned()),
                vec![
                    defaulted_str(prop("id", typed_schema("string"), "string"), ""),
                    prop("top", any_schema(), "IconText | ImageText | Text"),
                    optional(prop("bottom", any_schema(), "MetricIndicatorInline")),
                ],
            ),
            render_standalone_overview_item,
        )
        .component_spec(
            ComponentSpec::new(
                "OverviewCardBlock",
                Some("A grid or horizontal carousel of compact overview cards, each with a heading (icon/image/text) on top and an inline metric below; optionally clickable with a shared action.".to_owned()),
                block_common_props("OverviewCardItem", &["grid", "carousel"]),
            ),
            render_overview_card_block,
        )
        // 3. ContextCardBlock & ContextCardItem
        .component_spec(
            ComponentSpec::new(
                "ContextCardItem",
                Some("A single card inside a ContextCardBlock: a title (plain string or Tag), an optional markdown body, and an optional gray tint or background image.".to_owned()),
                vec![
                    defaulted_str(prop("id", typed_schema("string"), "string"), ""),
                    prop("title", any_schema(), "string | Tag"),
                    optional(prop("body", typed_schema("string"), "string")),
                    optional(prop("bgColor", enum_schema(&["gray"]), &enum_signature(&["gray"]))),
                    optional(prop("bgImageSrc", typed_schema("string"), "string")),
                    optional(prop("bgImageAlt", typed_schema("string"), "string")),
                ],
            ),
            render_standalone_context_item,
        )
        .component_spec(
            ComponentSpec::new(
                "ContextCardBlock",
                Some("A grid or carousel of compact tinted context cards (title or tag plus a short bold body); an optional action makes every card clickable.".to_owned()),
                block_common_props("ContextCardItem", &["grid", "carousel"]),
            ),
            render_context_card_block,
        )
        // 4. CompositeCardBlock & CompositeCardItem
        .component_spec(
            ComponentSpec::new(
                "CompositeCardItem",
                Some("A single card inside a CompositeCardBlock: an optional header (icon/image/text), a stack of body elements (text, metrics, charts, lists, tags), and an optional price/button footer.".to_owned()),
                vec![
                    optional(prop("id", typed_schema("string"), "string")),
                    optional(prop(
                        "header",
                        any_schema(),
                        "IconText | ImageText | ImageTextLarge | Text | Image",
                    )),
                    defaulted_empty_array(prop(
                        "body",
                        any_array_schema(),
                        "(Text | BoldText | MetricIndicatorInline | IconText | Image | AreaChartCondensed | BarChartCondensed | LineChartCondensed | ListBlock | TagBlock | EntityList)[]",
                    )),
                    optional(prop("footer", composite_footer_schema, &composite_footer_sig)),
                ],
            ),
            render_standalone_composite_item,
        )
        .component_spec(
            ComponentSpec::new(
                "CompositeCardBlock",
                Some("A two-per-row grid or carousel of rich cards, each with an optional header, stacked body content (text, metrics, charts, lists, tags) and a price/button footer; an optional action makes every card clickable.".to_owned()),
                block_common_props("CompositeCardItem", &["grid", "carousel"]),
            ),
            render_composite_card_block,
        )
        // 5. VisualCardBlock & VisualCardItem
        .component_spec(
            ComponentSpec::new(
                "VisualCardItem",
                Some("A single photo-first card inside a VisualCardBlock: a BoldText body panel, an optional Tag, and a background image (bgImageSrc must be a real URL; bgImageAlt is its alt text).".to_owned()),
                vec![
                    prop("body", any_schema(), "BoldText"),
                    optional(prop("id", typed_schema("string"), "string")),
                    optional(prop("bgImageSrc", typed_schema("string"), "string")),
                    optional(prop("tag", any_schema(), "Tag")),
                    optional(prop("bgImageAlt", typed_schema("string"), "string")),
                ],
            ),
            render_standalone_visual_item,
        )
        .component_spec(
            ComponentSpec::new(
                "VisualCardBlock",
                Some("A grid or carousel of photo-first cards: a full-bleed background image with a tag on top and a bold text panel at the bottom; an optional action makes every card clickable.".to_owned()),
                block_common_props("VisualCardItem", &["grid", "carousel"]),
            ),
            render_visual_card_block,
        )
}

// ---------------------------------------------------------------------------
// Shared layout & gap helpers (matching CardBlockLayout / smallCardBlockUtils)
// ---------------------------------------------------------------------------

/// Splits `count` items into rows of at most `max_per_row` (2 or 3) so a 3-col
/// grid avoids ending with a lonely single card when possible.
pub fn row_configuration(count: usize, max_per_row: usize) -> Vec<usize> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![1];
    }
    if max_per_row <= 2 {
        let mut rows = vec![2; count / 2];
        if count % 2 == 1 {
            rows.push(1);
        }
        return rows;
    }

    match count % 3 {
        0 => vec![3; count / 3],
        2 => {
            let mut rows = vec![3; count / 3];
            let mid = rows.len().div_ceil(2);
            rows.insert(mid, 2);
            rows
        }
        _ => {
            let threes = (count.saturating_sub(4)) / 3;
            let mut rows = vec![3; threes];
            rows.push(2);
            rows.push(2);
            rows
        }
    }
}

fn parse_gap(theme: &OpenUiTheme, props: &PropMap) -> Pixels {
    let Some(value) = props.get("gap") else {
        return theme.spacing.m;
    };
    match value {
        Value::Number(num) if num.is_finite() && *num >= 0.0 => px((*num as f32).clamp(0.0, 200.0)),
        Value::String(raw) => {
            let trimmed = raw.trim();
            if let Some(stripped) = trimmed.strip_suffix("px") {
                if let Ok(parsed) = stripped.trim().parse::<f32>() {
                    if parsed.is_finite() && parsed >= 0.0 {
                        return px(parsed.clamp(0.0, 200.0));
                    }
                }
            }
            if let Some(stripped) = trimmed.strip_suffix("rem") {
                if let Ok(parsed) = stripped.trim().parse::<f32>() {
                    if parsed.is_finite() && parsed >= 0.0 {
                        return px((parsed * 16.0).clamp(0.0, 200.0));
                    }
                }
            }
            spacing(theme, Some(trimmed), theme.spacing.m)
        }
        _ => theme.spacing.m,
    }
}

struct BlockLayoutConfig {
    layout: String,
    responsive: bool,
    max_per_row: usize,
    gap: Pixels,
    carousel_card_width: Pixels,
    min_responsive_width: Pixels,
}

fn render_card_block_container(
    theme: &OpenUiTheme,
    config: &BlockLayoutConfig,
    node_key: &str,
    cards: Vec<AnyElement>,
) -> AnyElement {
    if cards.is_empty() {
        return div().w_full().into_any_element();
    }

    if config.layout == "carousel" {
        let track = div()
            .flex()
            .flex_row()
            .gap(config.gap)
            .py(theme.spacing.two_xs)
            .children(cards.into_iter().map(|card| {
                div()
                    .w(config.carousel_card_width)
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .child(card)
            }));
        let mut scroller = div()
            .id(SharedString::from(format!("card-carousel-{node_key}")))
            .w_full()
            .min_w(px(0.0))
            .overflow_x_scroll()
            .child(track);
        // Prevent vertical mouse wheel scrolling from hijacking the horizontal carousel.
        scroller.style().restrict_scroll_to_axis = Some(true);
        return scroller.into_any_element();
    }

    let row_sizes = row_configuration(cards.len(), config.max_per_row);
    let mut iter = cards.into_iter();
    let mut column = div().flex().flex_col().gap(config.gap).w_full();

    for row_size in row_sizes {
        let mut row = div().flex().flex_row().gap(config.gap).w_full();
        if config.responsive {
            row = row.flex_wrap();
        }
        for _ in 0..row_size {
            if let Some(card) = iter.next() {
                let mut cell = div().flex_1().flex().flex_col();
                cell = if config.responsive {
                    cell.min_w(config.min_responsive_width)
                } else {
                    cell.min_w_0()
                };
                row = row.child(cell.child(card));
            }
        }
        column = column.child(row);
    }
    column.into_any_element()
}

// ---------------------------------------------------------------------------
// Shared action context & clickable card helpers (matching cardActionUtils.ts)
// ---------------------------------------------------------------------------

fn non_empty_id(props: &PropMap) -> Option<String> {
    text_value(props, "id").filter(|id| !id.trim().is_empty())
}

fn value_to_ordered_json(value: &Value) -> Option<OrderedJson> {
    match value {
        Value::Undefined | Value::Null => None,
        _ => Some(value.to_json()),
    }
}

fn format_item_context(entries: &[(&str, Value)]) -> Option<String> {
    let mut map = OrderedObject::new();
    for (key, value) in entries {
        if let Some(json) = value_to_ordered_json(value) {
            map.insert(*key, json);
        }
    }
    if map.is_empty() {
        return None;
    }
    let json_text = OrderedJson::Object(map).to_json_string();
    Some(format!("Selected item: {json_text}"))
}

fn append_context_value(existing: Option<&Value>, suffix: &str) -> Value {
    match existing {
        None | Some(Value::Null | Value::Undefined) => Value::string(suffix),
        Some(Value::String(text)) => {
            if text.is_empty() {
                Value::string(suffix)
            } else {
                Value::string(format!("{text}\n{suffix}"))
            }
        }
        Some(other) => {
            let serialized = other.to_json().to_json_string();
            Value::string(format!("{serialized}\n{suffix}"))
        }
    }
}

/// Merges per-item click context into a block's `action` prop, mirroring
/// `withItemContext` in `cardActionUtils.ts`.
pub fn with_item_context(
    action: &Value,
    label: &str,
    item_context: &[(&str, Value)],
) -> Option<Arc<ActionPlan>> {
    if matches!(action, Value::Null | Value::Undefined) {
        return None;
    }

    let suffix = format_item_context(item_context);

    if let Some(plan) = action.as_plan() {
        if plan.steps.is_empty() {
            return Some(Arc::new(ActionPlan {
                steps: vec![ActionStep::ContinueConversation {
                    message: Value::string(label),
                    context: suffix.map(Value::string),
                }],
            }));
        }
        let steps = plan
            .steps
            .iter()
            .map(|step| match step {
                ActionStep::ContinueConversation { message, context } => {
                    let next_message = if message.is_nullish()
                        || message.as_str().is_some_and(|text| text.trim().is_empty())
                    {
                        Value::string(label)
                    } else {
                        message.clone()
                    };
                    let next_context = match &suffix {
                        Some(suffix) => Some(append_context_value(context.as_ref(), suffix)),
                        None => context.clone(),
                    };
                    ActionStep::ContinueConversation {
                        message: next_message,
                        context: next_context,
                    }
                }
                other => other.clone(),
            })
            .collect();
        return Some(Arc::new(ActionPlan { steps }));
    }

    if let Some(obj) = action.as_object() {
        let action_type = obj.get("type").and_then(value_text);
        if action_type.as_deref() == Some("open_url") {
            if let Some(url) = obj.get("url").and_then(value_text).or_else(|| {
                obj.get("params")
                    .and_then(Value::as_object)
                    .and_then(|params| params.get("url"))
                    .and_then(value_text)
            }) {
                return Some(Arc::new(ActionPlan {
                    steps: vec![ActionStep::OpenUrl { url }],
                }));
            }
        }
        let existing_context = obj.get("context");
        let next_context = match &suffix {
            Some(suffix) => Some(append_context_value(existing_context, suffix)),
            None => existing_context.cloned(),
        };
        return Some(Arc::new(ActionPlan {
            steps: vec![ActionStep::ContinueConversation {
                message: Value::string(label),
                context: next_context,
            }],
        }));
    }

    Some(Arc::new(ActionPlan {
        steps: vec![ActionStep::ContinueConversation {
            message: Value::string(label),
            context: suffix.map(Value::string),
        }],
    }))
}

struct CardFocusState {
    handle: FocusHandle,
}

struct CardClickConfig {
    id: String,
    plan: Option<Arc<ActionPlan>>,
    interactive: bool,
    weak: gpui::WeakEntity<openui_gpui::OpenUiView>,
    context: ActionContext,
    hover_bg: Hsla,
    active_bg: Hsla,
    hover_border: Option<Hsla>,
    focus_border: Hsla,
    focus_handle: FocusHandle,
    is_focused: bool,
}

fn attach_card_click(card: Div, config: CardClickConfig) -> AnyElement {
    let Some(plan) = config.plan else {
        return card.into_any_element();
    };
    let selector = config.id.clone();
    let mut card = card.id(SharedString::from(config.id));

    if config.interactive {
        let hover_bg = config.hover_bg;
        let active_bg = config.active_bg;
        let hover_border = config.hover_border;
        let focus_border = config.focus_border;
        let weak_click = config.weak.clone();
        let context_click = config.context.clone();
        let plan_click = Arc::clone(&plan);
        let focus_down = config.focus_handle.clone();

        if config.is_focused {
            card = card.border_color(focus_border);
        }

        card.debug_selector(move || selector.clone())
            .track_focus(&config.focus_handle.tab_index(0).tab_stop(true))
            .cursor_pointer()
            .hover(move |mut style| {
                style = style.bg(hover_bg);
                if let Some(border) = hover_border {
                    style = style.border_color(border);
                }
                style
            })
            .active(move |mut style| {
                style = style.bg(active_bg);
                if let Some(border) = hover_border {
                    style = style.border_color(border);
                }
                style
            })
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                focus_down.focus(window);
            })
            .on_click(move |_event, _window, cx| {
                let _ = weak_click.update(cx, |view, cx| {
                    view.dispatch_action(plan_click.as_ref(), context_click.clone(), cx);
                });
            })
            .on_key_down(move |event, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space")
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.alt
                {
                    cx.stop_propagation();
                    let _ = config.weak.update(cx, |view, cx| {
                        view.dispatch_action(plan.as_ref(), config.context.clone(), cx);
                    });
                }
            })
            .into_any_element()
    } else {
        if config.is_focused {
            card = card.track_focus(&config.focus_handle.tab_index(0).tab_stop(false));
        }
        card.cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .into_any_element()
    }
}

fn render_chevron_right(color: Hsla, size_px: f32) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(size_px))
        .h(px(size_px))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _cx| {
                    let cx = bounds.origin.x + bounds.size.width / 2.0;
                    let cy = bounds.origin.y + bounds.size.height / 2.0;
                    let dx = bounds.size.width * 0.16;
                    let dy = bounds.size.height * 0.28;
                    let mut path = PathBuilder::stroke(px(1.6));
                    path.move_to(point(cx - dx, cy - dy));
                    path.line_to(point(cx + dx, cy));
                    path.line_to(point(cx - dx, cy + dy));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Child delegation & prop override helpers
// ---------------------------------------------------------------------------

fn clone_element_with(
    element: &Arc<ElementNode>,
    new_type_name: Option<&str>,
    overrides: &[(&str, Option<Value>)],
) -> Arc<ElementNode> {
    let mut props = element.props.clone();
    for (key, value) in overrides {
        match value {
            Some(val) => {
                props.insert((*key).to_owned(), val.clone());
            }
            None => {
                props.shift_remove(*key);
            }
        }
    }
    Arc::new(ElementNode {
        statement_id: element.statement_id.clone(),
        component_id: element.component_id.clone(),
        type_name: new_type_name
            .map(Arc::from)
            .unwrap_or_else(|| element.type_name.clone()),
        props,
        partial: element.partial,
        has_dynamic_props: element.has_dynamic_props,
    })
}

fn element_prop_str(value: Option<&Value>, key: &str) -> Option<String> {
    value
        .and_then(Value::as_element)
        .and_then(|element| text_value(&element.props, key))
}

fn condensed_chart_alias(name: &str) -> Option<&'static str> {
    match name {
        "AreaChartCondensed" => Some("AreaChart"),
        "BarChartCondensed" => Some("BarChart"),
        "LineChartCondensed" => Some("LineChart"),
        _ => None,
    }
}

/// Renders a child value inside a card slot. Delegates to the registered
/// renderer in `scope.library()` whenever present, maps condensed chart names
/// when only the base chart is registered, and falls back gracefully if a
/// sibling module has not been registered in a partial test library.
fn render_card_slot(
    scope: &mut RenderScope<'_>,
    prop_name: &str,
    index: Option<usize>,
    value: &Value,
    overrides: &[(&str, Option<Value>)],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Value::Element(element) = value else {
        return match index {
            Some(idx) => scope.render_child(prop_name, idx, value, window, cx),
            None => scope.render_value(prop_name, value, window, cx),
        };
    };

    let type_name = element.type_name.as_ref();
    if scope.library().renderer(type_name).is_some() {
        let target = if overrides.is_empty() {
            Arc::clone(element)
        } else {
            clone_element_with(element, None, overrides)
        };
        return scope.render_element(prop_name, index, &target, window, cx);
    }

    if let Some(alias) = condensed_chart_alias(type_name) {
        if scope.library().renderer(alias).is_some() {
            let target = clone_element_with(element, Some(alias), overrides);
            return scope.render_element(prop_name, index, &target, window, cx);
        }
    }

    render_unregistered_fallback(element, cx)
}

fn render_unregistered_fallback(element: &ElementNode, cx: &App) -> AnyElement {
    let theme = cx.openui_theme();
    match element.type_name.as_ref() {
        "BoldText" => {
            let value = text_value(&element.props, "value")
                .or_else(|| text_value(&element.props, "text"))
                .unwrap_or_default();
            let subtext = text_value(&element.props, "subtext");
            let size = text_value(&element.props, "size");
            let is_number = text_value(&element.props, "variant").as_deref() == Some("number");
            let style = match (is_number, size.as_deref()) {
                (true, Some("xs")) => theme.typography.numbers_xs_heavy(),
                (true, Some("md")) => theme.typography.numbers_default_heavy(),
                (true, Some("lg")) => theme.typography.numbers_lg_heavy(),
                (true, _) => theme.typography.numbers_sm_heavy(),
                (false, Some("xs")) => theme.typography.body_xs_heavy(),
                (false, Some("md")) => theme.typography.body_default_heavy(),
                (false, Some("lg")) => theme.typography.body_lg_heavy(),
                (false, _) => theme.typography.body_sm_heavy(),
            };
            let mut col = div()
                .flex()
                .flex_col()
                .gap(theme.spacing.three_xs)
                .min_w_0();
            col = col.child(
                text_preset(div(), &style)
                    .text_color(theme.text.neutral_primary)
                    .child(SharedString::from(value)),
            );
            if let Some(sub) = subtext.filter(|s| !s.is_empty()) {
                col = col.child(
                    text_preset(div(), &theme.typography.body_xs())
                        .text_color(theme.text.neutral_secondary)
                        .child(SharedString::from(sub)),
                );
            }
            col.into_any_element()
        }
        "IconText" | "ImageText" | "ImageTextLarge" => {
            let title = text_value(&element.props, "title").unwrap_or_default();
            let subtitle = text_value(&element.props, "subtitle");
            let bold = props::boolean(&element.props, "bold").unwrap_or(false);
            let title_style = if bold {
                theme.typography.body_sm_heavy()
            } else {
                theme.typography.body_sm()
            };
            let mut col = div()
                .flex()
                .flex_col()
                .gap(theme.spacing.three_xs)
                .min_w_0();
            col = col.child(
                text_preset(div(), &title_style)
                    .text_color(theme.text.neutral_primary)
                    .child(SharedString::from(title)),
            );
            if let Some(sub) = subtitle.filter(|s| !s.is_empty()) {
                col = col.child(
                    text_preset(div(), &theme.typography.body_xs())
                        .text_color(theme.text.neutral_secondary)
                        .child(SharedString::from(sub)),
                );
            }
            col.into_any_element()
        }
        "EntityList" => {
            let rows = props::array(&element.props, "rows").unwrap_or(&[]);
            let mut list = div().flex().flex_col().gap(theme.spacing.xs).w_full();
            for row in rows {
                if let Some(obj) = row.as_object() {
                    let left = obj.get("left").and_then(value_text).unwrap_or_default();
                    let right = obj.get("right").and_then(value_text).unwrap_or_default();
                    list = list.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(theme.spacing.s)
                            .w_full()
                            .child(
                                text_preset(div(), &theme.typography.body_sm())
                                    .text_color(theme.text.neutral_secondary)
                                    .child(SharedString::from(left)),
                            )
                            .child(
                                text_preset(div(), &theme.typography.body_sm_heavy())
                                    .text_color(theme.text.neutral_primary)
                                    .child(SharedString::from(right)),
                            ),
                    );
                }
            }
            list.into_any_element()
        }
        _ => div().into_any_element(),
    }
}

fn items_from_block(element: &ElementNode) -> Vec<&Arc<ElementNode>> {
    props::array(&element.props, "items")
        .unwrap_or(&[])
        .iter()
        .filter_map(Value::as_element)
        .collect()
}

// ---------------------------------------------------------------------------
// 1. SnippetCardBlock & SnippetCardItem
// ---------------------------------------------------------------------------

fn render_snippet_card_item(
    item: &ElementNode,
    index: usize,
    action: Option<&Value>,
    interactive: bool,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let item_id = non_empty_id(&item.props);
    let lhs_val = item.props.get("lhs");
    let rhs_val = item.props.get("rhs");

    let lhs_title = element_prop_str(lhs_val, "title");
    let lhs_subtitle = element_prop_str(lhs_val, "subtitle");
    let rhs_value = element_prop_str(rhs_val, "value");

    let label = lhs_title
        .clone()
        .or_else(|| item_id.clone())
        .unwrap_or_else(|| format!("Snippet card {}", index + 1));

    let plan = action.and_then(|act| {
        with_item_context(
            act,
            &label,
            &[
                ("itemIndex", Value::Number(index as f64)),
                (
                    "itemId",
                    item_id
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemTitle",
                    lhs_title.map(Value::string).unwrap_or(Value::Undefined),
                ),
                (
                    "itemSubtitle",
                    lhs_subtitle.map(Value::string).unwrap_or(Value::Undefined),
                ),
                (
                    "itemValue",
                    rhs_value.map(Value::string).unwrap_or(Value::Undefined),
                ),
            ],
        )
    });
    let is_clickable = plan.is_some() && interactive;

    let mut item_scope = scope.child(PathSegment::new("items", Some(index), "SnippetCardItem"));

    let lhs_element = lhs_val
        .map(|val| render_card_slot(&mut item_scope, "lhs", None, val, &[], window, cx))
        .unwrap_or_else(|| div().into_any_element());

    let rhs_element = if let Some(rhs) = rhs_val.filter(|v| !v.is_nullish()) {
        render_card_slot(
            &mut item_scope,
            "rhs",
            None,
            rhs,
            &[("size", Some(Value::string("xs")))],
            window,
            cx,
        )
    } else if is_clickable {
        render_chevron_right(theme.text.neutral_secondary, 14.0)
    } else {
        div().into_any_element()
    };

    let mut card = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(theme.spacing.m)
        .w_full()
        .h_full()
        .min_w_0()
        .p(theme.spacing.s_m)
        .rounded(theme.radius.two_xl)
        .border_1()
        .overflow_hidden();

    if plan.is_some() {
        card = card
            .bg(theme.surface.foreground)
            .border_color(theme.border.interactive)
            .shadow(theme.shadow.s.clone());
    } else {
        card = card
            .bg(theme.surface.sunk_light)
            .border_color(theme.border.default);
    }

    card = card
        .child(
            div()
                .flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .child(lhs_element),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .flex_shrink_0()
                .min_w_0()
                .ml(theme.spacing.m)
                .child(rhs_element),
        );

    let key = item_scope.node_key();
    let weak = item_scope.weak_view();
    let context = item_scope.action_context("SnippetCardBlock");
    let focus_handle = item_scope
        .widget::<CardFocusState>(cx, |cx| CardFocusState {
            handle: cx.focus_handle(),
        })
        .read(cx)
        .handle
        .clone();
    let is_focused = focus_handle.is_focused(window);
    attach_card_click(
        card,
        CardClickConfig {
            id: format!("snippet-card-{key}-{index}"),
            plan,
            interactive,
            weak,
            context,
            hover_bg: theme.surface.highlight_subtle,
            active_bg: theme.surface.highlight,
            hover_border: Some(theme.border.interactive_emphasis),
            focus_border: theme.border.info_emphasis,
            focus_handle,
            is_focused,
        },
    )
}

fn render_standalone_snippet_item(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let card = render_snippet_card_item(element, 0, None, false, scope, window, cx);
    motion::enter_any(card, scope)
}

fn render_snippet_card_block(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let responsive = props::boolean(&element.props, "responsive").unwrap_or(true);
    let gap = parse_gap(&theme, &element.props);
    let action = element.props.get("action");
    let interactive = scope.is_interactive();

    let cards = items_from_block(element)
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            render_snippet_card_item(item.as_ref(), index, action, interactive, scope, window, cx)
        })
        .collect();

    let config = BlockLayoutConfig {
        layout: "grid".to_owned(),
        responsive,
        max_per_row: 2,
        gap,
        carousel_card_width: px(280.0),
        min_responsive_width: px(220.0),
    };
    let node_key = scope.node_key();
    motion::enter_any(
        render_card_block_container(&theme, &config, &node_key, cards),
        scope,
    )
}

// ---------------------------------------------------------------------------
// 2. OverviewCardBlock & OverviewCardItem
// ---------------------------------------------------------------------------

fn render_overview_card_item(
    item: &ElementNode,
    index: usize,
    action: Option<&Value>,
    interactive: bool,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let item_id = non_empty_id(&item.props);
    let top_val = item.props.get("top");
    let bottom_val = item.props.get("bottom");

    let top_title =
        element_prop_str(top_val, "title").or_else(|| element_prop_str(top_val, "value"));
    let top_subtitle =
        element_prop_str(top_val, "subtitle").or_else(|| element_prop_str(top_val, "subtext"));
    let metric_val = element_prop_str(bottom_val, "value");

    let label = top_title
        .clone()
        .or_else(|| item_id.clone())
        .unwrap_or_else(|| format!("Overview card {}", index + 1));

    let plan = action.and_then(|act| {
        with_item_context(
            act,
            &label,
            &[
                ("itemIndex", Value::Number(index as f64)),
                (
                    "itemId",
                    item_id
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemTitle",
                    top_title.map(Value::string).unwrap_or(Value::Undefined),
                ),
                (
                    "itemSubtitle",
                    top_subtitle.map(Value::string).unwrap_or(Value::Undefined),
                ),
                (
                    "itemMetricValue",
                    metric_val.map(Value::string).unwrap_or(Value::Undefined),
                ),
            ],
        )
    });
    let is_clickable = plan.is_some() && interactive;

    let mut item_scope = scope.child(PathSegment::new("items", Some(index), "OverviewCardItem"));

    let top_element = top_val
        .map(|val| render_card_slot(&mut item_scope, "top", None, val, &[], window, cx))
        .unwrap_or_else(|| div().into_any_element());

    let mut top_row = div()
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap(theme.spacing.s)
        .w_full()
        .min_w_0()
        .min_h(theme.spacing.xl)
        .child(div().flex_1().min_w_0().child(top_element));
    if is_clickable {
        top_row = top_row.child(render_chevron_right(theme.text.neutral_secondary, 14.0));
    }

    let mut vertical = div()
        .flex()
        .flex_1()
        .flex_col()
        .justify_between()
        .gap(theme.spacing.l)
        .min_w_0()
        .child(top_row);

    if let Some(bottom) = bottom_val.filter(|v| !v.is_nullish()) {
        let bottom_el = render_card_slot(&mut item_scope, "bottom", None, bottom, &[], window, cx);
        vertical = vertical.child(div().w_full().min_w_0().child(bottom_el));
    }

    let mut card = div()
        .flex()
        .flex_col()
        .w_full()
        .h_full()
        .min_w(px(158.0))
        .p(theme.spacing.s_m)
        .rounded(theme.radius.two_xl)
        .border_1()
        .child(vertical);

    if plan.is_some() {
        card = card
            .bg(theme.surface.foreground)
            .border_color(theme.border.interactive)
            .shadow(theme.shadow.m.clone());
    } else {
        card = card
            .bg(theme.surface.sunk_light)
            .border_color(theme.border.default);
    }

    let key = item_scope.node_key();
    let weak = item_scope.weak_view();
    let context = item_scope.action_context("OverviewCardBlock");
    let focus_handle = item_scope
        .widget::<CardFocusState>(cx, |cx| CardFocusState {
            handle: cx.focus_handle(),
        })
        .read(cx)
        .handle
        .clone();
    let is_focused = focus_handle.is_focused(window);
    attach_card_click(
        card,
        CardClickConfig {
            id: format!("overview-card-{key}-{index}"),
            plan,
            interactive,
            weak,
            context,
            hover_bg: theme.surface.highlight_subtle,
            active_bg: theme.surface.highlight,
            hover_border: Some(theme.border.interactive_emphasis),
            focus_border: theme.border.info_emphasis,
            focus_handle,
            is_focused,
        },
    )
}

fn render_standalone_overview_item(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let card = render_overview_card_item(element, 0, None, false, scope, window, cx);
    motion::enter_any(card, scope)
}

fn render_overview_card_block(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let layout = props::enum_or(&element.props, "layout", &["grid", "carousel"], "grid");
    let responsive = props::boolean(&element.props, "responsive").unwrap_or(true);
    let gap = parse_gap(&theme, &element.props);
    let action = element.props.get("action");
    let interactive = scope.is_interactive();

    let cards = items_from_block(element)
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            render_overview_card_item(item.as_ref(), index, action, interactive, scope, window, cx)
        })
        .collect();

    let config = BlockLayoutConfig {
        layout,
        responsive,
        max_per_row: 3,
        gap,
        carousel_card_width: px(240.0), // 15rem per overviewCard / smallCardBlock.scss
        min_responsive_width: px(164.0),
    };
    let node_key = scope.node_key();
    motion::enter_any(
        render_card_block_container(&theme, &config, &node_key, cards),
        scope,
    )
}

// ---------------------------------------------------------------------------
// 3. ContextCardBlock & ContextCardItem
// ---------------------------------------------------------------------------

struct ContextPalette {
    bg: Hsla,
    hover_bg: Hsla,
    title_color: Hsla,
    body_color: Hsla,
    is_image: bool,
}

fn context_palette(
    theme: &OpenUiTheme,
    bg_color: Option<&str>,
    has_image: bool,
    has_action: bool,
) -> ContextPalette {
    if has_image {
        return ContextPalette {
            bg: theme.surface.sunk,
            hover_bg: theme.surface.sunk_deep,
            title_color: theme.text.white.opacity(0.7),
            body_color: theme.text.white,
            is_image: true,
        };
    }
    match bg_color {
        Some("gray") => ContextPalette {
            bg: theme.surface.highlight,
            hover_bg: theme.surface.highlight_strong,
            title_color: theme.text.neutral_secondary,
            body_color: theme.text.neutral_primary,
            is_image: false,
        },
        Some("info") => ContextPalette {
            bg: theme.surface.info_background,
            hover_bg: theme.surface.info_background,
            title_color: theme.text.info_primary.opacity(0.8),
            body_color: theme.text.info_primary,
            is_image: false,
        },
        Some("success") => ContextPalette {
            bg: theme.surface.success_background,
            hover_bg: theme.surface.success_background,
            title_color: theme.text.success_primary.opacity(0.8),
            body_color: theme.text.success_primary,
            is_image: false,
        },
        Some("warning") => ContextPalette {
            bg: theme.surface.alert_background,
            hover_bg: theme.surface.alert_background,
            title_color: theme.text.alert_primary.opacity(0.8),
            body_color: theme.text.alert_primary,
            is_image: false,
        },
        Some("danger") => ContextPalette {
            bg: theme.surface.danger_background,
            hover_bg: theme.surface.danger_background,
            title_color: theme.text.danger_primary.opacity(0.8),
            body_color: theme.text.danger_primary,
            is_image: false,
        },
        _ => ContextPalette {
            bg: if has_action {
                theme.surface.highlight
            } else {
                theme.surface.highlight_subtle
            },
            hover_bg: theme.surface.highlight_strong,
            title_color: theme.text.neutral_secondary,
            body_color: theme.text.neutral_primary,
            is_image: false,
        },
    }
}

fn render_frosted_tag(theme: &OpenUiTheme, text: &str) -> AnyElement {
    text_preset(div(), &theme.typography.label_sm())
        .flex()
        .items_center()
        .gap(theme.spacing.two_xs)
        .max_w_full()
        .px(theme.spacing.xs)
        .py(px(4.0))
        .rounded(theme.radius.s)
        .bg(hsla(0.0, 0.0, 0.0, 0.4))
        .text_color(theme.text.white)
        .truncate()
        .child(SharedString::from(text.to_owned()))
        .into_any_element()
}

fn render_inline_body(theme: &OpenUiTheme, body: &str, color: Hsla) -> AnyElement {
    // Strip common inline markdown markers (**bold**, *italic*, `code`) into
    // clean spans while keeping body-default-heavy typography matching SCSS.
    let mut runs: Vec<(String, bool, bool)> = Vec::new();
    let chars: Vec<char> = body.chars().collect();
    let mut idx = 0;
    let mut plain = String::new();

    while idx < chars.len() {
        if idx + 1 < chars.len() && chars[idx] == '*' && chars[idx + 1] == '*' {
            if let Some(end) = chars[idx + 2..].windows(2).position(|w| w == ['*', '*']) {
                if !plain.is_empty() {
                    runs.push((std::mem::take(&mut plain), false, false));
                }
                let segment: String = chars[idx + 2..idx + 2 + end].iter().collect();
                runs.push((segment, true, false));
                idx += 2 + end + 2;
                continue;
            }
        }
        if chars[idx] == '`' {
            if let Some(end) = chars[idx + 1..].iter().position(|c| *c == '`') {
                if !plain.is_empty() {
                    runs.push((std::mem::take(&mut plain), false, false));
                }
                let segment: String = chars[idx + 1..idx + 1 + end].iter().collect();
                runs.push((segment, false, true));
                idx += 1 + end + 1;
                continue;
            }
        }
        plain.push(chars[idx]);
        idx += 1;
    }
    if !plain.is_empty() {
        runs.push((plain, false, false));
    }

    if runs.len() <= 1 && !runs.iter().any(|(_, _, is_code)| *is_code) {
        return text_preset(div(), &theme.typography.body_default_heavy())
            .text_color(color)
            .w_full()
            .child(SharedString::from(body.to_owned()))
            .into_any_element();
    }

    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_baseline()
        .min_w_0()
        .w_full();
    for (segment, is_bold, is_code) in runs {
        if is_code {
            row = row.child(
                text_preset(div(), &theme.typography.code_sm())
                    .px(theme.spacing.two_xs)
                    .rounded(theme.radius.xs)
                    .bg(theme.surface.sunk)
                    .text_color(color)
                    .child(SharedString::from(segment)),
            );
        } else {
            for chunk in crate::components::content::split_inline_words(&segment) {
                let mut span =
                    text_preset(div(), &theme.typography.body_default_heavy()).text_color(color);
                if is_bold {
                    span = span.font_weight(theme.typography.weight_bold);
                }
                row = row.child(span.child(SharedString::from(chunk)));
            }
        }
    }
    row.into_any_element()
}

fn render_context_card_item(
    item: &ElementNode,
    index: usize,
    action: Option<&Value>,
    interactive: bool,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let item_id = non_empty_id(&item.props);
    let title_val = item.props.get("title");
    let body = text_value(&item.props, "body").filter(|b| !b.is_empty());
    let bg_color = text_value(&item.props, "bgColor");
    let bg_image_src = text_value(&item.props, "bgImageSrc").filter(|s| !s.trim().is_empty());
    let bg_image_alt = text_value(&item.props, "bgImageAlt");

    let title_text = match title_val {
        Some(Value::String(s)) => Some(s.to_string()),
        Some(Value::Element(el)) => text_value(&el.props, "text"),
        Some(other) => value_text(other),
        None => None,
    };

    let label = title_text
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| item_id.clone())
        .unwrap_or_else(|| format!("Context card {}", index + 1));

    let plan = action.and_then(|act| {
        with_item_context(
            act,
            &label,
            &[
                ("itemIndex", Value::Number(index as f64)),
                (
                    "itemId",
                    item_id
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemTitle",
                    title_text
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemBody",
                    body.clone().map(Value::string).unwrap_or(Value::Undefined),
                ),
                (
                    "itemBgColor",
                    bg_color
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemBgImageSrc",
                    bg_image_src
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemBgImageAlt",
                    bg_image_alt
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
            ],
        )
    });
    let is_clickable = plan.is_some() && interactive;

    let palette = context_palette(
        &theme,
        bg_color.as_deref(),
        bg_image_src.is_some(),
        plan.is_some(),
    );

    let mut item_scope = scope.child(PathSegment::new("items", Some(index), "ContextCardItem"));
    let node_key = item_scope.node_key();

    let title_element: Option<AnyElement> = match title_val {
        None | Some(Value::Null | Value::Undefined) => None,
        Some(Value::Element(tag_elem)) => {
            if palette.is_image {
                let tag_text = text_value(&tag_elem.props, "text").unwrap_or_default();
                Some(render_frosted_tag(&theme, &tag_text))
            } else {
                let mut overrides: Vec<(&str, Option<Value>)> =
                    vec![("size", Some(Value::string("sm")))];
                if text_value(&tag_elem.props, "variant").is_none()
                    && text_value(&tag_elem.props, "color").is_none()
                {
                    overrides.push(("variant", Some(Value::string("neutral"))));
                }
                let cloned = clone_element_with(tag_elem, None, &overrides);
                Some(item_scope.render_element("title", None, &cloned, window, cx))
            }
        }
        Some(other) => value_text(other).filter(|s| !s.is_empty()).map(|text| {
            text_preset(div(), &theme.typography.body_sm())
                .text_color(palette.title_color)
                .child(SharedString::from(text))
                .into_any_element()
        }),
    };

    let mut top_row = div()
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap(theme.spacing.s)
        .w_full()
        .min_h(theme.spacing.xl);
    if let Some(title_el) = title_element {
        top_row = top_row.child(div().flex_1().min_w_0().child(title_el));
    } else {
        top_row = top_row.child(div().flex_1());
    }
    if is_clickable {
        top_row = top_row.child(render_chevron_right(palette.title_color, 16.0));
    }

    let mut vertical = div()
        .relative()
        .flex()
        .flex_1()
        .flex_col()
        .justify_between()
        .gap(theme.spacing.l)
        .min_w_0()
        .w_full()
        .child(top_row);

    if let Some(body_text) = body {
        vertical = vertical.child(render_inline_body(&theme, &body_text, palette.body_color));
    }

    let mut card = div()
        .relative()
        .flex()
        .flex_col()
        .w_full()
        .h_full()
        .min_w(px(196.0))
        .p(theme.spacing.m)
        .rounded(theme.radius.xl)
        .border_1()
        .border_color(if plan.is_some() {
            theme.border.interactive
        } else {
            theme.border.default
        })
        .overflow_hidden()
        .bg(palette.bg);
    if plan.is_some() {
        card = card.shadow(theme.shadow.s.clone());
    }

    if let Some(src) = bg_image_src {
        card = card
            .child(
                div().absolute().top_0().left_0().size_full().child(
                    img(crate::components::media::image_source_from_str(&src))
                        .id(SharedString::from(format!("context-bg-{node_key}-{index}")))
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .with_loading(|| div().size_full().into_any_element())
                        .with_fallback(|| div().size_full().into_any_element()),
                ),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(theme.surface.overlay),
            );
    }

    card = card.child(vertical);

    let weak = item_scope.weak_view();
    let context = item_scope.action_context("ContextCardBlock");
    let focus_handle = item_scope
        .widget::<CardFocusState>(cx, |cx| CardFocusState {
            handle: cx.focus_handle(),
        })
        .read(cx)
        .handle
        .clone();
    let is_focused = focus_handle.is_focused(window);
    attach_card_click(
        card,
        CardClickConfig {
            id: format!("context-card-{node_key}-{index}"),
            plan,
            interactive,
            weak,
            context,
            hover_bg: palette.hover_bg,
            active_bg: theme.surface.highlight_strong,
            hover_border: Some(theme.border.interactive_emphasis),
            focus_border: theme.border.info_emphasis,
            focus_handle,
            is_focused,
        },
    )
}

fn render_standalone_context_item(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let card = render_context_card_item(element, 0, None, false, scope, window, cx);
    motion::enter_any(card, scope)
}

fn render_context_card_block(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let layout = props::enum_or(&element.props, "layout", &["grid", "carousel"], "grid");
    let responsive = props::boolean(&element.props, "responsive").unwrap_or(true);
    let gap = parse_gap(&theme, &element.props);
    let action = element.props.get("action");
    let interactive = scope.is_interactive();

    let cards = items_from_block(element)
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            render_context_card_item(item.as_ref(), index, action, interactive, scope, window, cx)
        })
        .collect();

    let config = BlockLayoutConfig {
        layout,
        responsive,
        max_per_row: 3,
        gap,
        carousel_card_width: px(280.0), // 17.5rem per smallCardBlock.scss
        min_responsive_width: px(196.0),
    };
    let node_key = scope.node_key();
    motion::enter_any(
        render_card_block_container(&theme, &config, &node_key, cards),
        scope,
    )
}

// ---------------------------------------------------------------------------
// 4. CompositeCardBlock & CompositeCardItem
// ---------------------------------------------------------------------------

fn composite_node_overrides(node: &Value, location: &str) -> Vec<(&'static str, Option<Value>)> {
    let Some(elem) = node.as_element() else {
        return Vec::new();
    };
    match elem.type_name.as_ref() {
        "Text" | "BoldText" if location == "body" => {
            vec![("size", Some(Value::string("xs")))]
        }
        "AreaChartCondensed" | "BarChartCondensed" | "LineChartCondensed" | "AreaChart"
        | "BarChart" | "LineChart" => {
            vec![("height", Some(Value::Number(COMPOSITE_CARD_CHART_HEIGHT)))]
        }
        "ListBlock" => vec![("size", Some(Value::string("small")))],
        "EntityList" => vec![
            ("size", Some(Value::string("small"))),
            ("header", None),
            ("footer", None),
        ],
        "TagBlock" => vec![("size", Some(Value::string("sm")))],
        "Button" => vec![("size", Some(Value::string("small")))],
        _ => Vec::new(),
    }
}

fn render_composite_card_item(
    item: &ElementNode,
    index: usize,
    action: Option<&Value>,
    interactive: bool,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let item_id = non_empty_id(&item.props);
    let header_val = item.props.get("header");
    let body_vals = props::array(&item.props, "body").unwrap_or(&[]);
    let footer_obj = props::object(&item.props, "footer");

    let header_title =
        element_prop_str(header_val, "title").or_else(|| element_prop_str(header_val, "value"));
    let header_subtitle = element_prop_str(header_val, "subtitle")
        .or_else(|| element_prop_str(header_val, "subtext"));
    let header_alt = element_prop_str(header_val, "alt");

    let price_val = footer_obj.and_then(|f| f.get("price"));
    let button_val = footer_obj.and_then(|f| f.get("button"));
    let footer_price = element_prop_str(price_val, "value");
    let footer_button_label = element_prop_str(button_val, "label");

    let label = header_title
        .clone()
        .or_else(|| header_alt.clone())
        .or_else(|| item_id.clone())
        .unwrap_or_else(|| format!("Composite card {}", index + 1));

    let plan = action.and_then(|act| {
        with_item_context(
            act,
            &label,
            &[
                ("itemIndex", Value::Number(index as f64)),
                (
                    "itemId",
                    item_id
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemHeaderTitle",
                    header_title.map(Value::string).unwrap_or(Value::Undefined),
                ),
                (
                    "itemHeaderSubtitle",
                    header_subtitle
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemHeaderAlt",
                    header_alt.map(Value::string).unwrap_or(Value::Undefined),
                ),
                ("itemBodyCount", Value::Number(body_vals.len() as f64)),
                (
                    "itemFooterPrice",
                    footer_price.map(Value::string).unwrap_or(Value::Undefined),
                ),
                (
                    "itemFooterButtonLabel",
                    footer_button_label
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
            ],
        )
    });

    let mut item_scope = scope.child(PathSegment::new("items", Some(index), "CompositeCardItem"));

    let mut card = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.m)
        .w_full()
        .h_full()
        .min_w(px(240.0))
        .p(theme.spacing.m)
        .rounded(theme.radius.three_xl)
        .border_1();

    if plan.is_some() {
        card = card
            .bg(theme.surface.foreground)
            .border_color(theme.border.interactive)
            .shadow(theme.shadow.m.clone());
    } else {
        card = card
            .bg(theme.surface.sunk_light)
            .border_color(theme.border.default);
    }

    if let Some(header) = header_val.filter(|v| !v.is_nullish()) {
        let header_el = render_card_slot(&mut item_scope, "header", None, header, &[], window, cx);
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(theme.spacing.m)
                .flex_shrink_0()
                .w_full()
                .child(header_el),
        );
    }

    if !body_vals.is_empty() {
        let mut body_col = div()
            .flex()
            .flex_1()
            .flex_col()
            .gap(theme.spacing.m)
            .min_w_0()
            .min_h(px(0.0))
            .w_full();
        for (body_idx, node) in body_vals.iter().enumerate() {
            let overrides = composite_node_overrides(node, "body");
            let el = render_card_slot(
                &mut item_scope,
                "body",
                Some(body_idx),
                node,
                &overrides,
                window,
                cx,
            );
            body_col = body_col.child(el);
        }
        card = card.child(body_col);
    }

    let has_price = price_val.is_some_and(|v| !v.is_nullish());
    let has_button = button_val.is_some_and(|v| !v.is_nullish());
    if has_price || has_button {
        let mut footer_col = div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s)
            .flex_shrink_0()
            .min_w_0()
            .mt_auto()
            .w_full();
        if let Some(price) = price_val.filter(|v| !v.is_nullish()) {
            let overrides = composite_node_overrides(price, "footer");
            let el = render_card_slot(
                &mut item_scope,
                "footer.price",
                None,
                price,
                &overrides,
                window,
                cx,
            );
            footer_col = footer_col.child(el);
        }
        if let Some(button) = button_val.filter(|v| !v.is_nullish()) {
            let overrides = composite_node_overrides(button, "footer");
            let el = render_card_slot(
                &mut item_scope,
                "footer.button",
                None,
                button,
                &overrides,
                window,
                cx,
            );
            footer_col = footer_col.child(el);
        }
        card = card.child(footer_col);
    }

    let key = item_scope.node_key();
    let weak = item_scope.weak_view();
    let context = item_scope.action_context("CompositeCardBlock");
    let focus_handle = item_scope
        .widget::<CardFocusState>(cx, |cx| CardFocusState {
            handle: cx.focus_handle(),
        })
        .read(cx)
        .handle
        .clone();
    let is_focused = focus_handle.is_focused(window);
    attach_card_click(
        card,
        CardClickConfig {
            id: format!("composite-card-{key}-{index}"),
            plan,
            interactive,
            weak,
            context,
            hover_bg: theme.surface.highlight_subtle,
            active_bg: theme.surface.highlight,
            hover_border: Some(theme.border.interactive_emphasis),
            focus_border: theme.border.info_emphasis,
            focus_handle,
            is_focused,
        },
    )
}

fn render_standalone_composite_item(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let card = render_composite_card_item(element, 0, None, false, scope, window, cx);
    motion::enter_any(card, scope)
}

fn render_composite_card_block(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let layout = props::enum_or(&element.props, "layout", &["grid", "carousel"], "grid");
    let responsive = props::boolean(&element.props, "responsive").unwrap_or(true);
    let gap = parse_gap(&theme, &element.props);
    let action = element.props.get("action");
    let interactive = scope.is_interactive();

    let cards = items_from_block(element)
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            render_composite_card_item(item.as_ref(), index, action, interactive, scope, window, cx)
        })
        .collect();

    let config = BlockLayoutConfig {
        layout,
        responsive,
        max_per_row: 2,
        gap,
        carousel_card_width: px(320.0), // 20rem per mediumCardBlock.scss
        min_responsive_width: px(240.0),
    };
    let node_key = scope.node_key();
    motion::enter_any(
        render_card_block_container(&theme, &config, &node_key, cards),
        scope,
    )
}

// ---------------------------------------------------------------------------
// 5. VisualCardBlock & VisualCardItem
// ---------------------------------------------------------------------------

fn render_visual_card_item(
    item: &ElementNode,
    index: usize,
    action: Option<&Value>,
    interactive: bool,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let item_id = non_empty_id(&item.props);
    let body_val = item.props.get("body");
    let tag_val = item.props.get("tag");
    let bg_image_src = text_value(&item.props, "bgImageSrc").filter(|s| !s.trim().is_empty());
    let bg_image_alt = text_value(&item.props, "bgImageAlt");

    let body_value = element_prop_str(body_val, "value");
    let body_subtext = element_prop_str(body_val, "subtext");
    let tag_text = match tag_val {
        Some(Value::Element(el)) => text_value(&el.props, "text"),
        Some(Value::String(s)) => Some(s.to_string()),
        _ => None,
    };

    let label = body_value
        .clone()
        .or_else(|| tag_text.clone())
        .or_else(|| item_id.clone())
        .unwrap_or_else(|| format!("Visual card {}", index + 1));

    let plan = action.and_then(|act| {
        with_item_context(
            act,
            &label,
            &[
                ("itemIndex", Value::Number(index as f64)),
                (
                    "itemId",
                    item_id
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemTag",
                    tag_text
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemBody",
                    body_value.map(Value::string).unwrap_or(Value::Undefined),
                ),
                (
                    "itemBodySubtext",
                    body_subtext.map(Value::string).unwrap_or(Value::Undefined),
                ),
                (
                    "itemBgImageSrc",
                    bg_image_src
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
                (
                    "itemBgImageAlt",
                    bg_image_alt
                        .clone()
                        .map(Value::string)
                        .unwrap_or(Value::Undefined),
                ),
            ],
        )
    });
    let is_clickable = plan.is_some() && interactive;

    let mut item_scope = scope.child(PathSegment::new("items", Some(index), "VisualCardItem"));
    let node_key = item_scope.node_key();

    let tag_element = tag_text
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(|text| render_frosted_tag(&theme, text));

    let mut top_row = div()
        .relative()
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap(theme.spacing.s)
        .min_h(px(24.0))
        .p(theme.spacing.m)
        .w_full();
    if let Some(tag_el) = tag_element {
        top_row = top_row.child(div().min_w_0().child(tag_el));
    } else {
        top_row = top_row.child(div());
    }
    if is_clickable {
        top_row = top_row.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .bg(hsla(0.0, 0.0, 0.0, 0.4))
                .rounded(theme.radius.s)
                .p(theme.spacing.two_xs)
                .child(render_chevron_right(theme.text.white, 16.0)),
        );
    }

    let mut card = div()
        .relative()
        .flex()
        .flex_col()
        .justify_between()
        .w_full()
        .h_full()
        .min_w(px(180.0))
        .min_h(px(280.0))
        .rounded(theme.radius.three_xl)
        .overflow_hidden()
        .bg(theme.surface.highlight_subtle)
        .border_1();

    if plan.is_some() {
        card = card
            .border_color(theme.border.interactive)
            .shadow(theme.shadow.s.clone());
    } else {
        card = card.border_color(theme.border.default);
    }

    if let Some(src) = bg_image_src {
        card = card.child(
            div().absolute().top_0().left_0().size_full().child(
                img(crate::components::media::image_source_from_str(&src))
                    .id(SharedString::from(format!("visual-bg-{node_key}-{index}")))
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .with_loading(|| div().size_full().into_any_element())
                    .with_fallback(|| div().size_full().into_any_element()),
            ),
        );
    }

    // Photo gradient scrim (linear-gradient 180deg, rgba(0,0,0,0.12) -> rgba(0,0,0,0.56))
    card = card.child(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(linear_gradient(
                180.0,
                linear_color_stop(hsla(0.0, 0.0, 0.0, 0.12), 0.0),
                linear_color_stop(hsla(0.0, 0.0, 0.0, 0.56), 1.0),
            )
            .color_space(ColorSpace::Oklab)),
    );

    card = card.child(top_row);

    if let Some(body) = body_val.filter(|v| !v.is_nullish()) {
        let body_el = render_card_slot(&mut item_scope, "body", None, body, &[], window, cx);
        card = card.child(
            div()
                .relative()
                .mt_auto()
                .m(theme.spacing.m)
                .min_w_0()
                .px(theme.spacing.s_m)
                .py(theme.spacing.s)
                .bg(theme.surface.foreground)
                .border_1()
                .border_color(theme.border.default)
                .rounded(theme.radius.l)
                .child(body_el),
        );
    }

    let weak = item_scope.weak_view();
    let context = item_scope.action_context("VisualCardBlock");
    let focus_handle = item_scope
        .widget::<CardFocusState>(cx, |cx| CardFocusState {
            handle: cx.focus_handle(),
        })
        .read(cx)
        .handle
        .clone();
    let is_focused = focus_handle.is_focused(window);
    attach_card_click(
        card,
        CardClickConfig {
            id: format!("visual-card-{node_key}-{index}"),
            plan,
            interactive,
            weak,
            context,
            hover_bg: theme.surface.highlight_subtle,
            active_bg: theme.surface.highlight,
            hover_border: Some(theme.border.interactive_emphasis),
            focus_border: theme.border.info_emphasis,
            focus_handle,
            is_focused,
        },
    )
}

fn render_standalone_visual_item(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let card = render_visual_card_item(element, 0, None, false, scope, window, cx);
    motion::enter_any(card, scope)
}

fn render_visual_card_block(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let layout = props::enum_or(&element.props, "layout", &["grid", "carousel"], "grid");
    let responsive = props::boolean(&element.props, "responsive").unwrap_or(true);
    let gap = parse_gap(&theme, &element.props);
    let action = element.props.get("action");
    let interactive = scope.is_interactive();

    let cards = items_from_block(element)
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            render_visual_card_item(item.as_ref(), index, action, interactive, scope, window, cx)
        })
        .collect();

    let config = BlockLayoutConfig {
        layout,
        responsive,
        max_per_row: 3,
        gap,
        carousel_card_width: px(320.0), // 20rem per mediumCardBlock.scss
        min_responsive_width: px(180.0),
    };
    let node_key = scope.node_key();
    motion::enter_any(
        render_card_block_container(&theme, &config, &node_key, cards),
        scope,
    )
}
