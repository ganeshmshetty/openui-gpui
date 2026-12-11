//! Feedback components.
//!
//! `Callout` lives with the content family; this
//! module adds the compact `TextCallout` variant that shares the callout
//! semantics without a children array.

use gpui::{AnyElement, App, Window};
use openui_gpui::ElementNode;
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion;
use openui_gpui::typed::{ComponentSpec, TypedProp, typed_schema};

use crate::components::content::render_callout_content;
use crate::components::layout::{enum_schema, enum_signature, optional, prop, text_value};
use crate::theme::ActiveTheme;

fn optional_text(name: &str) -> TypedProp {
    optional(prop(name, typed_schema("string"), "string"))
}

/// Registers feedback components.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(
            ComponentSpec::new(
                "TextCallout",
                Some(
                    "Compact semantic note: a left bar, a heavy title and an optional description. variant: neutral, info, warning, success or danger."
                        .to_owned(),
                ),
                vec![
                    optional(prop(
                        "variant",
                        enum_schema(&["neutral", "info", "warning", "success", "danger", "error"]),
                        &enum_signature(&[
                            "neutral", "info", "warning", "success", "danger", "error",
                        ]),
                    )),
                    optional_text("title"),
                    optional_text("description"),
                    optional_text("text"),
                ],
            ),
            render_text_callout,
        )
}

fn render_text_callout(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let variant = text_value(&element.props, "variant").unwrap_or_else(|| "neutral".to_owned());
    let title = text_value(&element.props, "title");
    let description =
        text_value(&element.props, "description").or_else(|| text_value(&element.props, "text"));
    let weak_view = scope.weak_view();
    motion::enter_any(
        render_callout_content(
            &theme,
            &variant,
            title,
            description,
            Vec::new(),
            &weak_view,
        ),
        scope,
    )
}
