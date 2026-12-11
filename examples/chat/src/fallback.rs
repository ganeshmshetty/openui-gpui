//! A schema-complete fallback component set.
//!
//! The shared `openui-gpui-ui` crate owns the real visual components. While
//! that crate is being filled in (or when an app wants to bring only a subset),
//! the chat example still needs a validated library so the scripted programs
//! evaluate and remain clickable. This module declares the same component
//! surface with deliberately plain renderers: no colour hard-coding, no extra
//! dependencies, and no attempt to replace the component kit.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, App, MouseButton, Window, div, px};

use openui_gpui::library::OpenUiLibrary;
use openui_gpui::typed::{ComponentSpec, TypedProp, typed_schema};
use openui_gpui::{ElementNode, RenderScope, Value};
use openui_gpui_ui::ActiveTheme;

/// Every component name the chat scenarios use.
pub const REQUIRED_COMPONENTS: &[&str] = &[
    "Card",
    "CardHeader",
    "TextContent",
    "Stack",
    "Separator",
    "Callout",
    "Tag",
    "MetricIndicatorInline",
    "CodeBlock",
    "Button",
    "Buttons",
    "Tabs",
    "TabItem",
    "Accordion",
    "AccordionItem",
    "ListBlock",
    "ListItem",
    "FollowUpBlock",
    "FollowUpItem",
    "Form",
    "FormControl",
    "Label",
    "Input",
    "TextArea",
    "Select",
    "SelectItem",
    "Slider",
    "CheckBoxGroup",
    "CheckBoxItem",
    "Table",
    "Col",
    "BarChart",
    "LineChart",
    "PieChart",
    "Series",
];

/// Builds the fallback library (specs plus plain renderers).
pub fn library() -> Arc<OpenUiLibrary> {
    let mut builder = OpenUiLibrary::builder().id("openui-chat-fallback");
    for spec in specs() {
        builder = builder.component_spec(spec, render);
    }
    match builder.build() {
        Ok(library) => library,
        Err(error) => {
            eprintln!("openui-gpui-chat: fallback library failed to build: {error}");
            OpenUiLibrary::builder()
                .id("openui-chat-empty")
                .build()
                .unwrap_or_else(|_| unreachable!("empty library is valid"))
        }
    }
}

fn specs() -> Vec<ComponentSpec> {
    fn any_prop(name: &str, required: bool) -> TypedProp {
        let mut prop = TypedProp::new(name, empty_schema(), "any");
        prop.required = required;
        prop
    }
    fn text(name: &str, required: bool) -> TypedProp {
        let mut prop = TypedProp::new(name, typed_schema("string"), "string");
        prop.required = required;
        prop
    }
    fn number(name: &str, required: bool) -> TypedProp {
        let mut prop = TypedProp::new(name, typed_schema("number"), "number");
        prop.required = required;
        prop
    }
    fn flag(name: &str, required: bool) -> TypedProp {
        let mut prop = TypedProp::new(name, typed_schema("boolean"), "boolean");
        prop.required = required;
        prop
    }
    fn strings(name: &str) -> TypedProp {
        TypedProp::new(name, array_schema("string"), "string[]")
    }
    fn numbers(name: &str) -> TypedProp {
        TypedProp::new(name, array_schema("number"), "number[]")
    }
    fn any_array(name: &str) -> TypedProp {
        TypedProp::new(name, typed_schema("array"), "any[]")
    }
    fn optional(mut prop: TypedProp) -> TypedProp {
        prop.required = false;
        prop
    }
    fn defaulted(mut prop: TypedProp, value: &str) -> TypedProp {
        prop.default = Some(openui_gpui::OrderedJson::String(value.to_owned()));
        prop
    }
    fn spec(name: &str, description: &str, props: Vec<TypedProp>) -> ComponentSpec {
        ComponentSpec::new(name, Some(description.to_owned()), props)
    }

    vec![
        spec(
            "Card",
            "Vertical container for the response.",
            vec![any_array("children"), optional(any_array("sources"))],
        ),
        spec(
            "CardHeader",
            "Heading and subtitle.",
            vec![text("title", false), text("subtitle", false)],
        ),
        spec(
            "TextContent",
            "A paragraph of text.",
            vec![text("text", true), text("size", false)],
        ),
        spec(
            "Stack",
            "A flex row or column.",
            vec![
                any_array("children"),
                text("direction", false),
                text("gap", false),
                text("align", false),
                text("justify", false),
                flag("wrap", false),
            ],
        ),
        spec("Separator", "A hairline divider.", Vec::new()),
        spec(
            "Callout",
            "A short note.",
            vec![
                text("variant", true),
                text("title", true),
                text("description", true),
                flag("visible", false),
            ],
        ),
        spec(
            "Tag",
            "A small label.",
            vec![
                text("label", true),
                any_prop("icon", false),
                text("size", false),
                text("variant", false),
            ],
        ),
        spec(
            "MetricIndicatorInline",
            "A headline value with optional subtext and trend.",
            vec![
                text("value", true),
                text("subtext", false),
                any_prop("trend", false),
            ],
        ),
        spec(
            "MetricIndicatorWithStrikethrough",
            "A headline value with an optional previous value and trend.",
            vec![
                text("value", true),
                text("subtext", false),
                text("previousValue", false),
                any_prop("trend", false),
            ],
        ),
        spec(
            "CodeBlock",
            "A fenced code sample with copy support in the full kit.",
            vec![
                text("code", true),
                text("language", false),
                text("codeString", false),
            ],
        ),
        spec(
            "Button",
            "A button that runs an action.",
            vec![
                text("label", true),
                any_prop("action", false),
                text("variant", false),
                text("type", false),
                text("size", false),
            ],
        ),
        spec(
            "Buttons",
            "A group of buttons.",
            vec![any_array("buttons"), text("direction", false)],
        ),
        spec(
            "Tabs",
            "A tabbed container.",
            vec![any_array("items"), text("variant", false)],
        ),
        spec(
            "TabItem",
            "One tab.",
            vec![
                text("value", true),
                text("trigger", true),
                any_array("content"),
            ],
        ),
        spec(
            "Accordion",
            "Collapsible sections.",
            vec![any_array("items")],
        ),
        spec(
            "AccordionItem",
            "One collapsible section.",
            vec![
                text("value", true),
                text("trigger", true),
                any_array("content"),
            ],
        ),
        spec(
            "ListBlock",
            "A list of items.",
            vec![
                optional(any_array("children")),
                optional(any_array("items")),
                text("variant", false),
                text("size", false),
            ],
        ),
        spec(
            "ListItem",
            "One list item.",
            vec![
                text("label", true),
                text("description", false),
                any_prop("action", false),
                text("actionLabel", false),
                text("title", false),
                text("subtitle", false),
                any_prop("image", false),
            ],
        ),
        spec(
            "FollowUpBlock",
            "Clickable follow-up suggestions.",
            vec![
                optional(any_array("children")),
                optional(any_array("items")),
            ],
        ),
        spec(
            "FollowUpItem",
            "One suggestion.",
            vec![
                text("label", true),
                any_prop("action", false),
                text("text", false),
            ],
        ),
        spec(
            "Form",
            "A named form.",
            vec![
                text("name", true),
                any_prop("buttons", false),
                optional(any_array("fields")),
            ],
        ),
        spec(
            "FormControl",
            "A labelled field.",
            vec![
                text("label", true),
                any_prop("input", true),
                text("hint", false),
            ],
        ),
        spec("Label", "A plain text label.", vec![text("text", true)]),
        spec(
            "Input",
            "A one-line text field.",
            vec![
                text("name", true),
                text("placeholder", false),
                text("type", false),
                any_prop("rules", false),
                any_prop("value", false),
            ],
        ),
        spec(
            "TextArea",
            "A multi-line text field.",
            vec![
                text("name", true),
                text("placeholder", false),
                number("rows", false),
                any_prop("rules", false),
                any_prop("value", false),
            ],
        ),
        spec(
            "Select",
            "A dropdown.",
            vec![
                text("name", true),
                any_array("items"),
                text("placeholder", false),
                any_prop("rules", false),
                any_prop("value", false),
                text("size", false),
            ],
        ),
        spec(
            "SelectItem",
            "One dropdown option.",
            vec![text("value", true), text("label", true)],
        ),
        spec(
            "Slider",
            "A numeric slider.",
            vec![
                text("name", true),
                text("variant", true),
                number("min", true),
                number("max", true),
                number("step", false),
                any_prop("defaultValue", false),
                text("label", false),
                any_prop("rules", false),
                any_prop("value", false),
            ],
        ),
        spec(
            "CheckBoxGroup",
            "A group of checkboxes.",
            vec![
                text("name", true),
                optional(any_array("items")),
                optional(any_array("children")),
                any_prop("rules", false),
                any_prop("value", false),
            ],
        ),
        spec(
            "CheckBoxItem",
            "One checkbox.",
            vec![
                text("label", true),
                text("description", true),
                text("name", true),
                flag("defaultChecked", false),
            ],
        ),
        spec(
            "Table",
            "A column table.",
            vec![
                any_array("columns"),
                any_prop("rows", false),
                flag("striped", false),
                flag("hover", false),
                flag("sortable", false),
            ],
        ),
        spec(
            "Col",
            "One table column.",
            vec![
                text("label", true),
                any_prop("data", false),
                text("type", false),
            ],
        ),
        spec(
            "BarChart",
            "A native bar chart.",
            vec![
                strings("labels"),
                any_array("series"),
                text("variant", false),
                text("xLabel", false),
                text("yLabel", false),
                number("height", false),
            ],
        ),
        spec(
            "LineChart",
            "A native line chart.",
            vec![
                strings("labels"),
                any_array("series"),
                text("variant", false),
                text("xLabel", false),
                text("yLabel", false),
                number("height", false),
            ],
        ),
        spec(
            "PieChart",
            "A native pie or donut chart.",
            vec![
                strings("labels"),
                numbers("values"),
                text("variant", false),
                text("appearance", false),
            ],
        ),
        spec(
            "Series",
            "One chart series.",
            vec![text("name", true), numbers("values")],
        ),
        spec(
            "AreaChart",
            "A native area chart.",
            vec![
                strings("labels"),
                any_array("series"),
                text("variant", false),
                text("xLabel", false),
                text("yLabel", false),
                number("height", false),
            ],
        ),
        spec(
            "HorizontalBarChart",
            "A native horizontal bar chart.",
            vec![
                strings("labels"),
                any_array("series"),
                text("variant", false),
                text("xLabel", false),
                text("yLabel", false),
            ],
        ),
        spec(
            "RadarChart",
            "A native radar chart.",
            vec![strings("labels"), any_array("series")],
        ),
        spec(
            "RadialChart",
            "A native radial chart.",
            vec![strings("labels"), numbers("values")],
        ),
        spec(
            "SingleStackedBarChart",
            "A native single stacked bar chart.",
            vec![strings("labels"), numbers("values")],
        ),
        spec(
            "ScatterChart",
            "A native scatter chart.",
            vec![any_array("datasets"), text("xLabel", false), text("yLabel", false)],
        ),
        spec(
            "ScatterSeries",
            "One scatter dataset.",
            vec![text("name", true), any_array("points")],
        ),
        spec(
            "Point",
            "One scatter point.",
            vec![number("x", true), number("y", true), number("z", false)],
        ),
        spec(
            "TextCallout",
            "Compact semantic callout.",
            vec![
                text("variant", false),
                text("title", false),
                text("description", false),
                text("text", false),
            ],
        ),
        spec(
            "InlineHeader",
            "Compact heading and description.",
            vec![text("heading", true), text("description", false)],
        ),
        spec(
            "Icon",
            "A lucide icon.",
            vec![text("name", true), text("category", false)],
        ),
        spec(
            "IconButton",
            "An icon button.",
            vec![
                text("name", true),
                any_prop("icon", true),
                any_prop("action", false),
                text("variant", false),
                text("size", false),
                text("shape", false),
            ],
        ),
        spec(
            "BoldText",
            "Styled bold text.",
            vec![
                defaulted(text("variant", true), "text"),
                text("value", true),
                text("subtext", false),
                text("subtextVariant", false),
                text("size", false),
            ],
        ),
        spec(
            "IconText",
            "Icon paired with text.",
            vec![
                any_prop("icon", true),
                defaulted(text("iconVariant", true), "neutral"),
                defaulted(text("iconSize", true), "m"),
                text("title", true),
                text("subtitle", false),
                flag("bold", false),
                text("layout", false),
            ],
        ),
        spec(
            "TagBlock",
            "Row of tags.",
            vec![any_array("children")],
        ),
        spec(
            "SnippetCardBlock",
            "Grid of snippet cards.",
            vec![
                any_array("items"),
                text("layout", false),
                flag("responsive", false),
                any_prop("action", false),
                any_prop("gap", false),
            ],
        ),
        spec(
            "SnippetCardItem",
            "One snippet card.",
            vec![text("id", false), any_prop("lhs", false), any_prop("rhs", false)],
        ),
        spec(
            "OverviewCardBlock",
            "Grid or carousel of overview cards.",
            vec![
                any_array("items"),
                text("layout", false),
                flag("responsive", false),
                any_prop("action", false),
                any_prop("gap", false),
            ],
        ),
        spec(
            "OverviewCardItem",
            "One overview card.",
            vec![text("id", false), any_prop("top", false), any_prop("bottom", false)],
        ),
        spec(
            "ContextCardBlock",
            "Grid or carousel of context cards.",
            vec![
                any_array("items"),
                text("layout", false),
                flag("responsive", false),
                any_prop("action", false),
                any_prop("gap", false),
            ],
        ),
        spec(
            "ContextCardItem",
            "One context card.",
            vec![
                text("id", false),
                any_prop("title", false),
                text("body", false),
                text("bgColor", false),
                text("bgImageSrc", false),
                text("bgImageAlt", false),
            ],
        ),
        spec(
            "CompositeCardBlock",
            "Grid or carousel of composite cards.",
            vec![
                any_array("items"),
                text("layout", false),
                flag("responsive", false),
                any_prop("action", false),
                any_prop("gap", false),
            ],
        ),
        spec(
            "CompositeCardItem",
            "One composite card.",
            vec![
                text("id", false),
                any_prop("header", false),
                any_prop("body", false),
                any_prop("footer", false),
            ],
        ),
        spec(
            "VisualCardBlock",
            "Grid or carousel of visual cards.",
            vec![
                any_array("items"),
                text("layout", false),
                flag("responsive", false),
                any_prop("action", false),
                any_prop("gap", false),
            ],
        ),
        spec(
            "VisualCardItem",
            "One visual card.",
            vec![
                any_prop("body", true),
                text("id", false),
                text("bgImageSrc", false),
                any_prop("tag", false),
                text("bgImageAlt", false),
            ],
        ),
        spec(
            "Carousel",
            "Horizontal slide carousel.",
            vec![any_array("children"), text("variant", false)],
        ),
        spec(
            "EntityList",
            "Compact two-column entity list.",
            vec![
                any_prop("rows", false),
                text("size", false),
                any_prop("header", false),
                any_prop("footer", false),
            ],
        ),
        spec(
            "EditableTable",
            "Inline editable table.",
            vec![
                text("name", false),
                any_prop("columns", false),
                any_prop("data", false),
            ],
        ),
        spec(
            "DatePicker",
            "Single or range date picker.",
            vec![
                text("name", true),
                text("mode", false),
                any_prop("rules", false),
                any_prop("value", false),
            ],
        ),
        spec(
            "Chips",
            "Selectable chip pills.",
            vec![
                text("name", true),
                any_prop("items", false),
                any_prop("children", false),
                text("type", false),
                any_prop("rules", false),
                any_prop("value", false),
            ],
        ),
        spec(
            "ChipItem",
            "One chip item.",
            vec![
                text("value", true),
                text("label", true),
                any_prop("icon", false),
                flag("disabled", false),
            ],
        ),
        spec(
            "OptionCards",
            "Selectable option cards.",
            vec![
                text("name", true),
                text("type", false),
                any_prop("items", false),
                any_prop("rules", false),
                any_prop("defaultValue", false),
                any_prop("children", false),
                any_prop("value", false),
            ],
        ),
        spec(
            "OptionCard",
            "One option card.",
            vec![
                text("value", true),
                text("title", true),
                text("subtitle", false),
                any_prop("topContent", false),
                flag("disabled", false),
            ],
        ),
    ]
}

fn empty_schema() -> openui_gpui::OrderedJson {
    openui_gpui::OrderedJson::Object(openui_gpui::OrderedObject::new())
}

fn array_schema(item_type: &str) -> openui_gpui::OrderedJson {
    let mut items = openui_gpui::OrderedObject::new();
    items.insert(
        "type",
        openui_gpui::OrderedJson::String(item_type.to_owned()),
    );
    let mut object = openui_gpui::OrderedObject::new();
    object.insert("type", openui_gpui::OrderedJson::String("array".to_owned()));
    object.insert("items", openui_gpui::OrderedJson::Object(items));
    openui_gpui::OrderedJson::Object(object)
}

fn text(element: &ElementNode, name: &str) -> String {
    element
        .props
        .get(name)
        .map(string_value)
        .unwrap_or_default()
}

fn string_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.to_string(),
        Value::Number(number) => {
            if number.fract() == 0.0 {
                format!("{number:.0}")
            } else {
                format!("{number}")
            }
        }
        Value::Bool(value) => value.to_string(),
        Value::Null | Value::Undefined => String::new(),
        _ => value.to_json().to_json_string(),
    }
}

fn render(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let name = element.type_name.as_ref();
    let mut children = |scope: &mut RenderScope<'_>, cx: &mut App| -> Vec<AnyElement> {
        element
            .props
            .get("children")
            .and_then(Value::as_array)
            .map(|values| scope.render_children("children", values, window, cx))
            .unwrap_or_default()
    };
    match name {
        "Card" => div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .p(px(18.))
            .rounded(px(14.))
            .border_1()
            .border_color(theme.border.default)
            .bg(theme.surface.foreground)
            .children(children(scope, cx))
            .into_any_element(),
        "CardHeader" => div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .text_size(px(19.))
                    .font_weight(theme.typography.weight_bold)
                    .text_color(theme.text.neutral_primary)
                    .child(text(element, "title")),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(theme.text.neutral_secondary)
                    .child(text(element, "subtitle")),
            )
            .into_any_element(),
        "TextContent" => div()
            .text_size(px(14.))
            .line_height(px(22.))
            .text_color(theme.text.neutral_primary)
            .child(text(element, "text"))
            .into_any_element(),
        "Stack" => {
            let horizontal = text(element, "direction") == "row";
            let gap = match text(element, "gap").as_str() {
                "xs" => px(4.),
                "s" => px(8.),
                "l" => px(18.),
                "xl" => px(24.),
                "2xl" => px(36.),
                _ => px(12.),
            };
            let mut stack = div().flex().gap(gap).w_full();
            stack = if horizontal {
                stack.flex_row()
            } else {
                stack.flex_col()
            };
            stack.children(children(scope, cx)).into_any_element()
        }
        "Separator" => div()
            .h(px(1.))
            .w_full()
            .bg(theme.border.default)
            .into_any_element(),
        "Callout" => div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .w_full()
            .px(px(14.))
            .py(px(10.))
            .rounded(px(10.))
            .bg(theme.surface.info_background)
            .border_l_2()
            .border_color(theme.border.info_emphasis)
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(theme.typography.weight_bold)
                    .text_color(theme.text.neutral_primary)
                    .child(text(element, "title")),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(theme.text.neutral_secondary)
                    .child(text(element, "description")),
            )
            .into_any_element(),
        "Tag" => div()
            .px(px(8.))
            .py(px(2.))
            .rounded_full()
            .bg(theme.surface.highlight)
            .text_size(px(11.))
            .text_color(theme.text.neutral_secondary)
            .child(text(element, "label"))
            .into_any_element(),
        "MetricIndicatorInline" | "MetricIndicatorWithStrikethrough" => div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme.text.neutral_secondary)
                    .child(if text(element, "subtext").is_empty() {
                        text(element, "label")
                    } else {
                        text(element, "subtext")
                    }),
            )
            .child(
                div()
                    .text_size(px(24.))
                    .font_weight(theme.typography.weight_bold)
                    .text_color(theme.text.neutral_primary)
                    .child(text(element, "value")),
            )
            .children(
                element
                    .props
                    .get("delta")
                    .filter(|value| !value.is_nullish())
                    .map(|value| {
                        div()
                            .text_size(px(12.))
                            .text_color(theme.text.success_primary)
                            .child(string_value(value))
                    }),
            )
            .into_any_element(),
        "CodeBlock" => div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(12.))
            .rounded(px(10.))
            .bg(theme.surface.sunk)
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.text.neutral_tertiary)
                    .child(text(element, "language")),
            )
            .child(
                div()
                    .font_family(theme.typography.font_code.clone())
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(theme.text.neutral_primary)
                    .child(text(element, "code")),
            )
            .into_any_element(),
        "Button" => {
            let label = text(element, "label");
            let interactive = scope.is_interactive();
            let plan = element
                .props
                .get("action")
                .and_then(Value::as_plan)
                .cloned();
            let weak = scope.weak_view();
            let context = scope.action_context("Button");
            div()
                .id(gpui::SharedString::from(format!(
                    "fallback-button-{}",
                    scope.node_key()
                )))
                .px(px(12.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(theme.interactive.accent_default)
                .text_size(px(13.))
                .text_color(theme.text.white)
                .when(interactive, |this| {
                    this.cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, app| {
                            if let Some(plan) = plan.as_ref() {
                                weak.update(app, |view, cx| {
                                    view.dispatch_action(plan.as_ref(), context.clone(), cx);
                                })
                                .ok();
                            }
                        })
                })
                .child(label)
                .into_any_element()
        }
        "Buttons" => {
            let horizontal = text(element, "direction") != "column";
            let items = element
                .props
                .get("buttons")
                .and_then(Value::as_array)
                .map(|values| scope.render_children("buttons", values, window, cx))
                .unwrap_or_default();
            let mut row = div().flex().gap(px(8.)).w_full();
            row = if horizontal {
                row.flex_row()
            } else {
                row.flex_col()
            };
            row.children(items).into_any_element()
        }
        "Tabs" | "Accordion" => {
            let items = element
                .props
                .get("items")
                .or_else(|| element.props.get("children"))
                .and_then(Value::as_array)
                .map(|values| scope.render_children("items", values, window, cx))
                .unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(items)
                .into_any_element()
        }
        "TabItem" | "AccordionItem" => {
            let content = element
                .props
                .get("content")
                .or_else(|| element.props.get("children"))
                .and_then(Value::as_array)
                .map(|values| scope.render_children("content", values, window, cx))
                .unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(theme.typography.weight_bold)
                        .text_color(theme.text.neutral_secondary)
                        .child({
                            let label = text(element, "label");
                            let trigger = text(element, "trigger");
                            if !label.is_empty() {
                                label
                            } else if !trigger.is_empty() {
                                trigger
                            } else {
                                text(element, "title")
                            }
                        }),
                )
                .children(content)
                .into_any_element()
        }
        "ListBlock" => {
            let items = element
                .props
                .get("items")
                .or_else(|| element.props.get("children"))
                .and_then(Value::as_array)
                .map(|values| scope.render_children("items", values, window, cx))
                .unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(items)
                .into_any_element()
        }
        "ListItem" => div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .py(px(4.))
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(theme.text.neutral_primary)
                    .child(if text(element, "title").is_empty() {
                        text(element, "label")
                    } else {
                        text(element, "title")
                    }),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme.text.neutral_secondary)
                    .child(if text(element, "subtitle").is_empty() {
                        text(element, "description")
                    } else {
                        text(element, "subtitle")
                    }),
            )
            .into_any_element(),
        "FollowUpBlock" => {
            let items = element
                .props
                .get("items")
                .or_else(|| element.props.get("children"))
                .and_then(Value::as_array)
                .map(|values| scope.render_children("items", values, window, cx))
                .unwrap_or_default();
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.))
                .children(items)
                .into_any_element()
        }
        "FollowUpItem" => div()
            .px(px(10.))
            .py(px(5.))
            .rounded_full()
            .border_1()
            .border_color(theme.border.interactive)
            .text_size(px(12.))
            .text_color(theme.text.neutral_secondary)
            .child(if text(element, "label").is_empty() {
                text(element, "text")
            } else {
                text(element, "label")
            })
            .into_any_element(),
        "Form" => {
            let fields = element
                .props
                .get("fields")
                .and_then(Value::as_array)
                .map(|values| scope.render_children("fields", values, window, cx))
                .unwrap_or_default();
            let buttons = element
                .props
                .get("buttons")
                .map(|value| scope.render_value("buttons", value, window, cx));
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .w_full()
                .children(fields)
                .children(buttons)
                .into_any_element()
        }
        "Label" => div()
            .text_size(px(12.))
            .font_weight(theme.typography.weight_medium)
            .text_color(theme.text.neutral_primary)
            .child(text(element, "text"))
            .into_any_element(),
        "FormControl" => {
            let input = element
                .props
                .get("input")
                .map(|value| scope.render_value("input", value, window, cx));
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .w_full()
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.text.neutral_secondary)
                        .child(text(element, "label")),
                )
                .children(input)
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.text.neutral_tertiary)
                        .child(if text(element, "hint").is_empty() {
                            text(element, "helper")
                        } else {
                            text(element, "hint")
                        }),
                )
                .into_any_element()
        }
        "Input" | "TextArea" => div()
            .w_full()
            .px(px(10.))
            .py(px(7.))
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border.interactive)
            .text_size(px(13.))
            .text_color(theme.text.neutral_tertiary)
            .child(text(element, "placeholder"))
            .into_any_element(),
        "Select" => div()
            .w_full()
            .px(px(10.))
            .py(px(7.))
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border.interactive)
            .text_size(px(13.))
            .text_color(theme.text.neutral_tertiary)
            .child(text(element, "placeholder"))
            .into_any_element(),
        "SelectItem" => div()
            .text_size(px(13.))
            .child(text(element, "label"))
            .into_any_element(),
        "Slider" => div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme.text.neutral_secondary)
                    .child(text(element, "label")),
            )
            .child(
                div()
                    .h(px(4.))
                    .w_full()
                    .rounded_full()
                    .bg(theme.surface.sunk_deep),
            )
            .into_any_element(),
        "CheckBoxGroup" => {
            let items = element
                .props
                .get("items")
                .and_then(Value::as_array)
                .map(|values| scope.render_children("items", values, window, cx))
                .unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .children(items)
                .into_any_element()
        }
        "CheckBoxItem" => div()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(13.))
                    .child(if text(element, "label").is_empty() {
                        text(element, "name")
                    } else {
                        text(element, "label")
                    }),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.text.neutral_tertiary)
                    .child(text(element, "description")),
            )
            .into_any_element(),
        "Table" => render_table(element, scope, window, cx, &theme),
        "BarChart" => render_bars(element, window, cx, &theme),
        "LineChart" => render_series_summary(element, &theme, "Line chart"),
        "PieChart" => render_series_summary(element, &theme, "Pie chart"),
        "Series" => div()
            .text_size(px(12.))
            .text_color(theme.text.neutral_secondary)
            .child(format!(
                "{} · {}",
                text(element, "name"),
                element
                    .props
                    .get("values")
                    .and_then(Value::as_array)
                    .map(|values| values
                        .iter()
                        .map(string_value)
                        .collect::<Vec<_>>()
                        .join(" / "))
                    .unwrap_or_default()
            ))
            .into_any_element(),
        _ => div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.text.neutral_tertiary)
                    .child(name.to_owned()),
            )
            .children(children(scope, cx))
            .into_any_element(),
    }
}

fn render_table(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
    theme: &openui_gpui_ui::OpenUiTheme,
) -> AnyElement {
    let Some(columns) = element.props.get("columns").and_then(Value::as_array) else {
        return div().into_any_element();
    };
    let mut labels = Vec::new();
    let mut rows: Vec<Vec<String>> = Vec::new();
    for column in columns {
        let Value::Element(column) = column else {
            continue;
        };
        labels.push(text(column, "label"));
        if let Some(data) = column.props.get("data").and_then(Value::as_array) {
            for (index, value) in data.iter().enumerate() {
                if rows.len() <= index {
                    rows.push(Vec::new());
                }
                rows[index].push(string_value(value));
            }
        }
    }
    let _ = (scope, window, cx);
    let header = labels.iter().fold(
        div().flex().w_full().py(px(6.)).border_b_1(),
        |row, label| {
            row.child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .font_weight(theme.typography.weight_bold)
                    .text_color(theme.text.neutral_secondary)
                    .child(label.clone()),
            )
        },
    );
    let body = rows
        .iter()
        .fold(div().flex().flex_col().w_full(), |table, row| {
            let cells = row
                .iter()
                .fold(div().flex().w_full().py(px(5.)), |cells, cell| {
                    cells.child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(theme.text.neutral_primary)
                            .child(cell.clone()),
                    )
                });
            table.child(cells)
        });
    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(10.))
        .border_1()
        .border_color(theme.border.default)
        .px(px(10.))
        .child(header)
        .child(body)
        .into_any_element()
}

fn render_bars(
    element: &ElementNode,
    _window: &mut Window,
    _cx: &mut App,
    theme: &openui_gpui_ui::OpenUiTheme,
) -> AnyElement {
    let labels = element
        .props
        .get("labels")
        .and_then(Value::as_array)
        .map(|values| values.iter().map(string_value).collect::<Vec<_>>())
        .unwrap_or_default();
    let totals = labels
        .iter()
        .enumerate()
        .map(|(index, _)| {
            element
                .props
                .get("series")
                .and_then(Value::as_array)
                .map(|series| {
                    series
                        .iter()
                        .filter_map(|entry| match entry {
                            Value::Element(series) => series
                                .props
                                .get("values")
                                .and_then(Value::as_array)
                                .and_then(|values| values.get(index))
                                .and_then(|value| match value {
                                    Value::Number(number) => Some(*number),
                                    _ => None,
                                }),
                            _ => None,
                        })
                        .sum::<f64>()
                })
                .unwrap_or(0.0)
        })
        .collect::<Vec<_>>();
    let max = totals.iter().copied().fold(1.0_f64, f64::max);
    let bars = labels.iter().zip(totals.iter()).fold(
        div()
            .flex()
            .flex_row()
            .items_end()
            .gap(px(10.))
            .h(px(120.))
            .w_full(),
        |row, (label, total)| {
            let height = (total / max * 100.0).max(4.0);
            row.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .flex_1()
                    .child(
                        div()
                            .w_full()
                            .h(px(height as f32))
                            .rounded_t(px(4.))
                            .bg(theme.chart.cobalt),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(theme.text.neutral_tertiary)
                            .child(label.clone()),
                    ),
            )
        },
    );
    div().w_full().pt(px(6.)).child(bars).into_any_element()
}

fn render_series_summary(
    element: &ElementNode,
    theme: &openui_gpui_ui::OpenUiTheme,
    heading: &str,
) -> AnyElement {
    let series = element
        .props
        .get("series")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_element)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut block = div().flex().flex_col().gap(px(4.)).w_full().child(
        div()
            .text_size(px(11.))
            .text_color(theme.text.neutral_tertiary)
            .child(heading.to_owned()),
    );
    for entry in series {
        block = block.child(
            div()
                .text_size(px(12.))
                .text_color(theme.text.neutral_secondary)
                .child(format!(
                    "{} · {}",
                    text(entry, "name"),
                    entry
                        .props
                        .get("values")
                        .and_then(Value::as_array)
                        .map(|values| values
                            .iter()
                            .map(string_value)
                            .collect::<Vec<_>>()
                            .join(" / "))
                        .unwrap_or_default()
                )),
        );
    }
    if let Some(labels) = element.props.get("labels").and_then(Value::as_array) {
        block = block.child(
            div()
                .text_size(px(11.))
                .text_color(theme.text.neutral_tertiary)
                .child(
                    labels
                        .iter()
                        .map(string_value)
                        .collect::<Vec<_>>()
                        .join(" · "),
                ),
        );
    }
    block.into_any_element()
}
