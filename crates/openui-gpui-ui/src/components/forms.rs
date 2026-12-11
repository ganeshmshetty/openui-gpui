//! Interactive navigation and validated form controls.
//!
//! Buttons, tabs, accordions, lists, forms, and the full field set. Text
//! inputs own a retained `TextField` entity (focus, selection, IME, clipboard)
//! and a small custom element for painting. Every field writes through
//! `OpenUiView::set_field` and the optional `$binding`, and validates through
//! the core form registry.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, ClipboardItem, Context, CursorStyle,
    DispatchPhase, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    FocusHandle, GlobalElementId, Hsla, InspectorElementId, KeyDownEvent, LayoutId, MouseButton,
    MouseMoveEvent, MouseUpEvent, ObjectFit, PathBuilder, Pixels, Point, ShapedLine, SharedString,
    StatefulInteractiveElement, Style, TextRun, UTF16Selection, WeakEntity, Window, canvas,
    deferred, div, fill, img, point, px, size,
};
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion::{self, ease_out_quint};
use openui_gpui::typed::{ComponentSpec, TypedProp, ref_schema, typed_schema};
use openui_gpui::{
    ActionContext, ActionPlan, ActionStep, Binding, ElementNode, OpenUiView, PathSegment, PropMap,
    RenderScope, Value,
};

use crate::components::layout::{
    any_array_schema, any_schema, array_schema, bindable, enum_schema, enum_signature, optional,
    optional_array_prop, optional_children_prop, prop, text_preset, text_value, value_text,
};
use crate::primitives::{MotionReveal, PopupPositioner, PopupSide};
use crate::props;
use crate::theme::{ActiveTheme, OpenUiTheme};

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

fn optional_child_array(name: &str) -> TypedProp {
    optional(prop(name, any_array_schema(), "any[]"))
}

/// Registers interactive and form components.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(
            ComponentSpec::new(
                "Button",
                Some(
                    "Action button. variant: primary, secondary, tertiary/ghost or destructive; disabled while streaming."
                        .to_owned(),
                ),
                vec![
                    prop("label", typed_schema("string"), "string"),
                    optional(prop("action", any_schema(), "action")),
                    optional(prop(
                        "variant",
                        enum_schema(&[
                            "primary",
                            "secondary",
                            "tertiary",
                            "ghost",
                            "destructive",
                        ]),
                        &enum_signature(&[
                            "primary",
                            "secondary",
                            "tertiary",
                            "ghost",
                            "destructive",
                        ]),
                    )),
                    optional(prop(
                        "type",
                        enum_schema(&["normal", "destructive"]),
                        &enum_signature(&["normal", "destructive"]),
                    )),
                    optional(prop(
                        "size",
                        enum_schema(&["extra-small", "small", "medium", "large"]),
                        &enum_signature(&["extra-small", "small", "medium", "large"]),
                    )),
                    optional(prop("disabled", typed_schema("boolean"), "boolean")),
                ],
            ),
            render_button,
        )
        .component_spec(
            ComponentSpec::new(
                "Buttons",
                Some("Horizontal or vertical action bar.".to_owned()),
                vec![
                    prop("buttons", any_array_schema(), "any[]"),
                    optional(prop(
                        "direction",
                        enum_schema(&["row", "column"]),
                        &enum_signature(&["row", "column"]),
                    )),
                ],
            ),
            render_buttons,
        )
        .component_spec(
            ComponentSpec::new(
                "Tabs",
                Some("Tabbed container; the active panel renders while all field registrations stay alive.".to_owned()),
                vec![
                    prop("items", any_array_schema(), "any[]"),
                    optional(prop(
                        "variant",
                        enum_schema(&["clear", "pill"]),
                        &enum_signature(&["clear", "pill"]),
                    )),
                ],
            ),
            render_tabs,
        )
        .component_spec(
            ComponentSpec::new(
                "TabItem",
                Some("One tab: value, trigger label plus content.".to_owned()),
                vec![
                    prop("value", typed_schema("string"), "string"),
                    prop("trigger", typed_schema("string"), "string"),
                    prop("content", any_array_schema(), "any[]"),
                ],
            ),
            render_passive_item,
        )
        .component_spec(
            ComponentSpec::new(
                "Accordion",
                Some("Collapsible single-open section list.".to_owned()),
                vec![
                    prop(
                        "items",
                        array_schema(ref_schema("AccordionItem")),
                        "AccordionItem[]",
                    ),
                    optional_children_prop(),
                ],
            ),
            render_accordion,
        )
        .component_spec(
            ComponentSpec::new(
                "AccordionItem",
                Some("One collapsible section: value, trigger label and content.".to_owned()),
                vec![
                    prop("value", typed_schema("string"), "string"),
                    prop("trigger", typed_schema("string"), "string"),
                    prop("content", any_array_schema(), "any[]"),
                    optional(prop("title", typed_schema("string"), "string")),
                    optional_children_prop(),
                ],
            ),
            render_passive_item,
        )
        .component_spec(
            ComponentSpec::new(
                "ListBlock",
                Some("List of rows with optional actions.".to_owned()),
                vec![
                    prop("items", any_array_schema(), "any[]"),
                    optional(prop(
                        "variant",
                        enum_schema(&["number", "image"]),
                        &enum_signature(&["number", "image"]),
                    )),
                    optional(prop(
                        "size",
                        enum_schema(&["default", "small"]),
                        &enum_signature(&["default", "small"]),
                    )),
                ],
            ),
            render_list_block,
        )
        .component_spec(
            ComponentSpec::new(
                "ListItem",
                Some("Row inside a ListBlock.".to_owned()),
                vec![
                    prop("title", typed_schema("string"), "string"),
                    optional(prop("subtitle", typed_schema("string"), "string")),
                    optional(prop("image", any_schema(), "object")),
                    optional(prop("actionLabel", typed_schema("string"), "string")),
                    optional(prop("action", any_schema(), "action")),
                    // Legacy aliases; kept after the upstream positional fields.
                    optional(prop("label", typed_schema("string"), "string")),
                    optional(prop("description", typed_schema("string"), "string")),
                ],
            ),
            render_list_item,
        )
        .component_spec(
            ComponentSpec::new(
                "Form",
                Some("Named validation scope. Renders its action buttons before its fields.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    prop("buttons", any_schema(), "Buttons"),
                    optional_array_prop("fields", ref_schema("FormControl"), "FormControl[]"),
                ],
            ),
            render_form,
        )
        .component_spec(
            ComponentSpec::new(
                "FormControl",
                Some("Label, field and helper text wrapper.".to_owned()),
                vec![
                    prop("label", typed_schema("string"), "string"),
                    prop("input", any_schema(), "any"),
                    optional(prop("hint", typed_schema("string"), "string")),
                ],
            ),
            render_form_control,
        )
        .component_spec(
            ComponentSpec::new(
                "Label",
                Some("Plain text label for a field or block.".to_owned()),
                vec![prop("text", typed_schema("string"), "string")],
            ),
            render_label,
        )
        .component_spec(
            ComponentSpec::new(
                "Input",
                Some("Single-line text field with focus ring, selection and validation.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    optional(prop("placeholder", typed_schema("string"), "string")),
                    optional(prop(
                        "type",
                        enum_schema(&["text", "email", "password", "number", "url"]),
                        &enum_signature(&["text", "email", "password", "number", "url"]),
                    )),
                    optional(prop("rules", any_schema(), "object")),
                    optional(bindable(prop("value", typed_schema("string"), "string"))),
                    optional(prop("disabled", typed_schema("boolean"), "boolean")),
                ],
            ),
            render_input,
        )
        .component_spec(
            ComponentSpec::new(
                "TextArea",
                Some("Multiline text field.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    optional(prop("placeholder", typed_schema("string"), "string")),
                    optional(prop("rows", typed_schema("number"), "number")),
                    optional(prop("rules", any_schema(), "object")),
                    optional(bindable(prop("value", typed_schema("string"), "string"))),
                    optional(prop("disabled", typed_schema("boolean"), "boolean")),
                ],
            ),
            render_text_area,
        )
        .component_spec(
            ComponentSpec::new(
                "Select",
                Some("Anchored dropdown with keyboard and click selection.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    prop(
                        "items",
                        array_schema(ref_schema("SelectItem")),
                        "SelectItem[]",
                    ),
                    optional(prop("placeholder", typed_schema("string"), "string")),
                    optional(prop("rules", any_schema(), "object")),
                    optional(bindable(prop("value", typed_schema("string"), "string"))),
                    optional(prop(
                        "size",
                        enum_schema(&["small", "medium", "large"]),
                        &enum_signature(&["small", "medium", "large"]),
                    )),
                ],
            ),
            render_select,
        )
        .component_spec(
            ComponentSpec::new(
                "SelectItem",
                Some("Option inside a Select.".to_owned()),
                vec![
                    prop("value", typed_schema("string"), "string"),
                    prop("label", typed_schema("string"), "string"),
                ],
            ),
            render_passive_item,
        )
        .component_spec(
            ComponentSpec::new(
                "CheckBoxGroup",
                Some("Multi-select checkbox group.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    optional_child_array("items"),
                    optional_children_prop(),
                    optional(prop("rules", any_schema(), "object")),
                    optional(bindable(prop("value", any_schema(), "value"))),
                ],
            ),
            render_checkbox_group,
        )
        .component_spec(
            ComponentSpec::new(
                "CheckBoxItem",
                Some("Checkbox option.".to_owned()),
                vec![
                    prop("label", typed_schema("string"), "string"),
                    prop("description", typed_schema("string"), "string"),
                    prop("name", typed_schema("string"), "string"),
                    optional(prop("defaultChecked", typed_schema("boolean"), "boolean")),
                    // Legacy alias for the pre-upstream `value` field.
                    optional(prop("value", typed_schema("string"), "string")),
                ],
            ),
            render_passive_item,
        )
        .component_spec(
            ComponentSpec::new(
                "RadioGroup",
                Some("Single-select radio group.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    optional_child_array("items"),
                    optional_children_prop(),
                    optional(prop("rules", any_schema(), "object")),
                    optional(bindable(prop("value", any_schema(), "value"))),
                ],
            ),
            render_radio_group,
        )
        .component_spec(
            ComponentSpec::new(
                "RadioItem",
                Some("Radio option.".to_owned()),
                vec![
                    prop("label", typed_schema("string"), "string"),
                    optional(prop("description", typed_schema("string"), "string")),
                    optional(prop("value", typed_schema("string"), "string")),
                ],
            ),
            render_passive_item,
        )
        .component_spec(
            ComponentSpec::new(
                "SwitchGroup",
                Some("Multi-select switch group.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    optional_child_array("items"),
                    optional(prop(
                        "variant",
                        enum_schema(&["clear", "card", "sunk"]),
                        &enum_signature(&["clear", "card", "sunk"]),
                    )),
                    optional(bindable(prop("value", any_schema(), "value"))),
                    // Local extras kept after the upstream positional fields.
                    optional(prop("rules", any_schema(), "object")),
                    optional_children_prop(),
                ],
            ),
            render_switch_group,
        )
        .component_spec(
            ComponentSpec::new(
                "SwitchItem",
                Some("Switch option.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    optional(prop("label", typed_schema("string"), "string")),
                    optional(prop("description", typed_schema("string"), "string")),
                    optional(prop("defaultChecked", typed_schema("boolean"), "boolean")),
                ],
            ),
            render_passive_item,
        )
        .component_spec(
            ComponentSpec::new(
                "Slider",
                Some("Draggable numeric slider with a live readout.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    prop(
                        "variant",
                        enum_schema(&["continuous", "discrete"]),
                        &enum_signature(&["continuous", "discrete"]),
                    ),
                    prop("min", typed_schema("number"), "number"),
                    prop("max", typed_schema("number"), "number"),
                    optional(prop("step", typed_schema("number"), "number")),
                    optional(prop(
                        "defaultValue",
                        array_schema(typed_schema("number")),
                        "number[]",
                    )),
                    optional(prop("label", typed_schema("string"), "string")),
                    optional(prop("rules", any_schema(), "object")),
                    optional(bindable(prop(
                        "value",
                        array_schema(typed_schema("number")),
                        "number[]",
                    ))),
                ],
            ),
            render_slider,
        )
        .component_spec(
            ComponentSpec::new(
                "Chips",
                Some("Compact single or multiple selection pills.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    optional_child_array("items"),
                    optional_children_prop(),
                    optional(prop(
                        "type",
                        enum_schema(&["single", "multiple"]),
                        &enum_signature(&["single", "multiple"]),
                    )),
                    optional(prop("rules", any_schema(), "object")),
                    optional(bindable(prop("value", any_schema(), "value"))),
                ],
            ),
            render_chips,
        )
        .component_spec(
            ComponentSpec::new(
                "ChipItem",
                Some("Selectable chip.".to_owned()),
                vec![
                    prop("value", typed_schema("string"), "string"),
                    prop("label", typed_schema("string"), "string"),
                    optional(prop("icon", any_schema(), "Icon")),
                    optional(prop("disabled", typed_schema("boolean"), "boolean")),
                ],
            ),
            render_passive_item,
        )
        .component_spec(
            ComponentSpec::new(
                "OptionCards",
                Some("Single or multiple selectable option cards.".to_owned()),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    optional(prop(
                        "type",
                        enum_schema(&["single", "multiple"]),
                        &enum_signature(&["single", "multiple"]),
                    )),
                    optional_child_array("items"),
                    optional(prop("rules", any_schema(), "object")),
                    optional(prop(
                        "defaultValue",
                        any_schema(),
                        "string | string[]",
                    )),
                    // Local extras kept after the upstream positional fields.
                    optional_children_prop(),
                    optional(bindable(prop("value", any_schema(), "value"))),
                ],
            ),
            render_option_cards,
        )
        .component_spec(
            ComponentSpec::new(
                "OptionCard",
                Some("Selectable card option.".to_owned()),
                vec![
                    prop("value", typed_schema("string"), "string"),
                    prop("title", typed_schema("string"), "string"),
                    optional(prop("subtitle", typed_schema("string"), "string")),
                    optional(prop("topContent", any_schema(), "Icon | Image")),
                    optional(prop("disabled", typed_schema("boolean"), "boolean")),
                ],
            ),
            render_passive_item,
        )
}

// ---------------------------------------------------------------------------
// Form registry and field plumbing
// ---------------------------------------------------------------------------

/// One registered field definition collected from a form subtree.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FieldDef {
    /// Field name.
    pub name: String,
    /// Component type stored in the form registry.
    pub component_type: Arc<str>,
    /// Validation rules as an evaluated object.
    pub rules: Value,
    /// Initial value used to seed an untouched field on submit.
    pub initial: Value,
    /// Two-way binding target, when the field declares one.
    pub binding_target: Option<Arc<str>>,
}

/// Retained form state: collected definitions and submit-time errors.
#[derive(Default)]
pub(crate) struct FormWidgetState {
    pub defs: Vec<FieldDef>,
    pub errors: Vec<(String, String)>,
    registered_fingerprint: Option<String>,
}

/// Per-field inline validation error.
#[derive(Default)]
pub(crate) struct FieldStatus {
    pub error: Option<String>,
}

type FormKey = (WeakEntity<OpenUiView>, Arc<str>);

thread_local! {
    static FORM_STATES: RefCell<HashMap<FormKey, WeakEntity<FormWidgetState>>> =
        RefCell::new(HashMap::new());
}

fn register_form_state(
    view: &WeakEntity<OpenUiView>,
    name: &Arc<str>,
    state: WeakEntity<FormWidgetState>,
) {
    FORM_STATES.with(|states| {
        let mut states = states.borrow_mut();
        states.retain(|_, state| state.upgrade().is_some());
        states.insert((view.clone(), Arc::clone(name)), state);
    });
}

pub(crate) fn form_state_entity(view: &WeakEntity<OpenUiView>, name: &str) -> Option<Entity<FormWidgetState>> {
    let key = (view.clone(), Arc::<str>::from(name));
    FORM_STATES.with(|states| states.borrow().get(&key).and_then(WeakEntity::upgrade))
}

fn collect_defs(values: &[Value], output: &mut Vec<FieldDef>) {
    for value in values {
        collect_value(value, output);
    }
}

fn collect_value(value: &Value, output: &mut Vec<FieldDef>) {
    match value {
        Value::Element(element) => collect_element(element, output),
        Value::Array(values) => collect_defs(values, output),
        Value::Object(object) => {
            for value in object.values() {
                collect_value(value, output);
            }
        }
        _ => {}
    }
}

fn collect_element(element: &ElementNode, output: &mut Vec<FieldDef>) {
    match element.type_name.as_ref() {
        "Form" => {}
        "FormControl" => {
            if let Some(input) = element.props.get("input") {
                collect_value(input, output);
            }
            if let Some(children) = element.props.get("children") {
                collect_value(children, output);
            }
        }
        "Input" | "TextArea" | "Select" | "Slider" | "DatePicker" | "CheckBoxGroup"
        | "RadioGroup" | "SwitchGroup" | "Chips" | "OptionCards" => {
            add_field_def(element, output);
        }
        _ => {
            for (key, value) in &element.props {
                if matches!(key.as_str(), "name" | "label" | "title" | "hint" | "helper") {
                    continue;
                }
                collect_value(value, output);
            }
        }
    }
}

fn add_field_def(element: &ElementNode, output: &mut Vec<FieldDef>) {
    let Some(name) = text_value(&element.props, "name") else {
        return;
    };
    let literal = element
        .props
        .get("value")
        .filter(|value| value.as_binding().is_none())
        .cloned();
    let (component_type, initial) = match element.type_name.as_ref() {
        "TextArea" => ("textarea", literal.or_else(|| Some(Value::string("")))),
        "Select" | "DatePicker" => ("select", literal.or_else(|| Some(Value::string("")))),
        "Slider" => {
            let min = props::number(&element.props, "min").unwrap_or(0.0);
            let initial = literal
                .as_ref()
                .and_then(first_number)
                .or_else(|| element.props.get("defaultValue").and_then(first_number))
                .unwrap_or(min);
            ("slider", Some(Value::array(vec![Value::Number(initial)])))
        }
        "CheckBoxGroup" => (
            "checkbox-group",
            literal.or_else(|| Some(Value::empty_object())),
        ),
        "SwitchGroup" => (
            "switch-group",
            literal.or_else(|| Some(Value::empty_object())),
        ),
        "RadioGroup" => ("radio-group", literal.or_else(|| Some(Value::string("")))),
        "Chips" => {
            let multiple = text_value(&element.props, "type").as_deref() == Some("multiple");
            (
                "chips",
                literal.or_else(|| {
                    Some(if multiple {
                        Value::array(Vec::new())
                    } else {
                        Value::string("")
                    })
                }),
            )
        }
        "OptionCards" => {
            let multiple = text_value(&element.props, "type").as_deref() == Some("multiple");
            let default = literal.or_else(|| element.props.get("defaultValue").cloned());
            (
                "option-cards",
                default.or_else(|| {
                    Some(if multiple {
                        Value::array(Vec::new())
                    } else {
                        Value::string("")
                    })
                }),
            )
        }
        _ => ("input", literal.or_else(|| Some(Value::string("")))),
    };
    let rules = element
        .props
        .get("rules")
        .cloned()
        .unwrap_or_else(Value::empty_object);
    let binding_target = element
        .props
        .get("value")
        .and_then(Value::as_binding)
        .map(|binding| Arc::clone(&binding.target));
    let def = FieldDef {
        name,
        component_type: component_type.into(),
        rules,
        initial: initial.unwrap_or(Value::Null),
        binding_target,
    };
    if let Some(existing) = output.iter_mut().find(|entry| entry.name == def.name) {
        *existing = def;
    } else {
        output.push(def);
    }
}

fn first_number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => Some(*number),
        Value::Array(values) => values.first().and_then(first_number),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

pub(crate) type FieldWriter = Arc<dyn Fn(Value, &mut App)>;

pub(crate) fn field_name_arc(name: Option<String>) -> Option<Arc<str>> {
    name.filter(|name| !name.is_empty()).map(Arc::from)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn make_field_writer(
    view: WeakEntity<OpenUiView>,
    form: Option<Arc<str>>,
    field: Option<Arc<str>>,
    binding: Option<Arc<Binding>>,
    rules: Value,
    component_type: &'static str,
    status: Entity<FieldStatus>,
    form_state: Option<Entity<FormWidgetState>>,
    validate: bool,
) -> FieldWriter {
    Arc::new(move |value: Value, cx: &mut App| {
        let mut error = None;
        if let Some(field_name) = field.as_deref() {
            let rules = rules.clone();
            let value_for_field = value.clone();
            let _ = view.update(cx, |view, cx| {
                if !rules.is_nullish() {
                    view.register_field(form.as_deref(), field_name, rules, cx);
                }
                view.set_field(
                    form.as_deref(),
                    field_name,
                    value_for_field,
                    component_type,
                    cx,
                );
                if validate {
                    error = view.validate_field(form.as_deref(), field_name);
                }
            });
        }
        if let Some(binding) = &binding {
            let binding_value = Value::Binding(Arc::clone(binding));
            let value_for_binding = value;
            let _ = view.update(cx, |view, cx| {
                view.apply_binding_value(&binding_value, value_for_binding, cx);
            });
        }
        if validate {
            status.update(cx, |status, cx| {
                status.error = error.clone();
                cx.notify();
            });
            if let Some(state) = &form_state {
                let field = field.clone();
                state.update(cx, |state, cx| {
                    state
                        .errors
                        .retain(|(name, _)| Some(name.as_str()) != field.as_deref());
                    cx.notify();
                });
            }
        }
        let _ = view.update(cx, |_view, cx| cx.notify());
    })
}

pub(crate) fn field_error(
    cx: &App,
    view: &WeakEntity<OpenUiView>,
    form: Option<&Arc<str>>,
    field: &str,
    status: &Entity<FieldStatus>,
) -> Option<String> {
    let form_error = form
        .and_then(|name| form_state_entity(view, name))
        .and_then(|state| {
            state
                .read(cx)
                .errors
                .iter()
                .find(|(name, _)| name == field)
                .map(|(_, message)| message.clone())
        });
    form_error.or_else(|| status.read(cx).error.clone())
}

pub(crate) fn error_row(theme: &OpenUiTheme, message: &str) -> AnyElement {
    text_preset(div(), &theme.typography.label_sm())
        .text_color(theme.text.danger_primary)
        .child(SharedString::from(message.to_owned()))
        .into_any_element()
}

fn continue_plan(message: impl Into<String>) -> ActionPlan {
    ActionPlan {
        steps: vec![ActionStep::ContinueConversation {
            message: Value::string(message.into()),
            context: None,
        }],
    }
}

fn is_non_empty_plan(plan: &ActionPlan) -> bool {
    !plan.steps.is_empty()
}

fn find_plan(props: &PropMap) -> Option<Arc<ActionPlan>> {
    if let Some(plan) = props::plan(props, "action")
        && is_non_empty_plan(plan)
    {
        return Some(Arc::clone(plan));
    }
    for value in props.values() {
        if let Some(plan) = value.as_plan()
            && is_non_empty_plan(plan)
        {
            return Some(Arc::clone(plan));
        }
    }
    None
}

fn plan_or_continue(plan: Option<Arc<ActionPlan>>, label: &str) -> Arc<ActionPlan> {
    match plan {
        Some(plan) if is_non_empty_plan(&plan) => {
            let needs_label = plan.steps.iter().any(|step| {
                matches!(
                    step,
                    ActionStep::ContinueConversation { message, context: None }
                        if message.as_str().is_none_or(|text| text.trim().is_empty())
                )
            });
            if needs_label && !label.trim().is_empty() {
                let steps = plan
                    .steps
                    .iter()
                    .map(|step| match step {
                        ActionStep::ContinueConversation {
                            message,
                            context: None,
                        } if message.as_str().is_none_or(|text| text.trim().is_empty()) => {
                            ActionStep::ContinueConversation {
                                message: Value::string(label.to_owned()),
                                context: None,
                            }
                        }
                        other => other.clone(),
                    })
                    .collect();
                Arc::new(ActionPlan { steps })
            } else {
                plan
            }
        }
        _ => Arc::new(continue_plan(label.to_owned())),
    }
}

fn dispatch_with_validation(
    view: &WeakEntity<OpenUiView>,
    form: Option<Arc<str>>,
    plan: Arc<ActionPlan>,
    context: ActionContext,
    cx: &mut App,
) {
    let defs = form
        .as_deref()
        .and_then(|name| form_state_entity(view, name))
        .map(|state| state.read(cx).defs.clone())
        .unwrap_or_default();

    let mut errors = Vec::new();
    let _ = view.update(cx, |view, cx| {
        if let Some(name) = form.as_deref() {
            for def in &defs {
                view.register_field(Some(name), &def.name, def.rules.clone(), cx);
                if view.field_value(Some(name), &def.name).is_none() {
                    let initial = def
                        .binding_target
                        .as_deref()
                        .and_then(|target| view.state_value(target))
                        .unwrap_or_else(|| def.initial.clone());
                    view.set_field(Some(name), &def.name, initial, &def.component_type, cx);
                }
            }
            errors = view.validate_form(Some(name));
            if !errors.is_empty() {
                return;
            }
        }
        view.dispatch_action(plan.as_ref(), context, cx);
    });

    if let Some(name) = form.as_deref() {
        if let Some(state) = form_state_entity(view, name) {
            state.update(cx, |state, cx| {
                state.errors = errors.clone();
                cx.notify();
            });
        }
    }
    if !errors.is_empty() {
        let _ = view.update(cx, |_view, cx| cx.notify());
    }
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ButtonFeedback {
    presses: u64,
}

fn render_button(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let label = text_value(&element.props, "label").unwrap_or_default();
    let action = find_plan(&element.props);
    let mut variant = text_value(&element.props, "variant").unwrap_or_else(|| "primary".to_owned());
    let mut button_type = text_value(&element.props, "type");
    let mut size = text_value(&element.props, "size").unwrap_or_else(|| "medium".to_owned());

    // Tolerate `Button(label, action, variant, type, size)` style calls.
    if !matches!(size.as_str(), "extra-small" | "small" | "medium" | "large") {
        if matches!(size.as_str(), "normal" | "destructive") {
            button_type = Some(size);
        }
        size = "medium".to_owned();
    }
    if variant == "ghost" {
        variant = "tertiary".to_owned();
    }
    let destructive = button_type.as_deref() == Some("destructive") || variant == "destructive";

    let (pad_x, pad_y, radius) = match size.as_str() {
        "extra-small" => (px(8.0), px(4.25), theme.radius.s),
        "small" => (px(10.0), px(6.25), px(7.0)),
        "large" => (px(12.0), px(9.0), theme.radius.l),
        _ => (px(10.0), px(7.0), theme.radius.m),
    };

    let disabled = scope.streaming() || props::boolean(&element.props, "disabled") == Some(true);
    let node_key = scope.node_key();
    let reduced = scope.motion_reduced();

    let (background, text_color, border) = match (destructive, variant.as_str()) {
        (true, "tertiary") => (
            theme.surface.foreground.opacity(0.0),
            theme.text.danger_primary,
            theme.surface.foreground.opacity(0.0),
        ),
        (true, _) => (
            theme.interactive.destructive_accent_default,
            theme.text.danger_inverted_primary,
            theme.border.accent,
        ),
        (false, "secondary") => (
            theme.surface.foreground.opacity(0.0),
            theme.text.neutral_primary,
            theme.border.interactive,
        ),
        (false, "tertiary") => (
            theme.surface.foreground.opacity(0.0),
            theme.text.neutral_primary,
            theme.surface.foreground.opacity(0.0),
        ),
        _ => (
            theme.interactive.accent_default,
            theme.text.accent_primary,
            theme.border.accent,
        ),
    };

    // GPUI paints the shadow behind a transparent fill, unlike CSS, so a
    // secondary/tertiary button would read as a grey-filled button.
    let shadow = if matches!(variant.as_str(), "secondary" | "tertiary") {
        theme.shadow.none.clone()
    } else {
        theme.shadow.m.clone()
    };

    let mut button = div()
        .id(SharedString::from(format!("button-{node_key}")))
        .debug_selector({
            let id = element
                .statement_id
                .as_deref()
                .map_or_else(|| label.clone(), str::to_owned);
            move || format!("openui-button-{id}")
        })
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(theme.spacing.xs)
        .px(pad_x)
        .py(pad_y)
        .rounded(radius)
        .border_1()
        .border_color(border)
        .bg(background)
        .text_size(theme.typography.size_md)
        .font_weight(theme.typography.weight_medium)
        .text_color(text_color)
        .shadow(shadow)
        .child(SharedString::from(label.clone()));

    let mut presses = 0u64;
    if disabled {
        button = button
            .opacity(0.5)
            .shadow(theme.shadow.none.clone())
            .cursor_default();
    } else {
        let subtle = matches!(variant.as_str(), "secondary" | "tertiary");
        let hover_bg = if destructive {
            if variant == "tertiary" {
                theme.interactive.destructive_hover
            } else {
                theme.interactive.destructive_accent_hover
            }
        } else if subtle {
            theme.surface.highlight
        } else {
            theme.interactive.accent_hover
        };
        let pressed_bg = if destructive {
            if variant == "tertiary" {
                theme.interactive.destructive_pressed
            } else {
                theme.interactive.destructive_accent_pressed
            }
        } else if subtle {
            theme.surface.highlight
        } else {
            theme.interactive.accent_pressed
        };
        let context = scope.action_context("Button");
        let form = scope.form_name();
        let view = scope.weak_view();
        let feedback = scope.widget::<ButtonFeedback>(cx, |_| ButtonFeedback::default());
        presses = feedback.read(cx).presses;
        button = button
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(pressed_bg))
            .on_click(move |_event, _window, cx| {
                // Press feedback re-renders the button, which changes its
                // element subtree (plain div -> animation wrapper). Doing that
                // on mouse-down swaps the element between down and up, so the
                // mouse-up click never reaches this handler. Play the settle
                // after the click is delivered instead.
                feedback.update(cx, |feedback, cx| {
                    feedback.presses = feedback.presses.wrapping_add(1);
                    cx.notify();
                });
                let plan = plan_or_continue(action.clone(), &label);
                dispatch_with_validation(&view, form.clone(), plan, context.clone(), cx);
            });
    }

    // A flex-row wrapper keeps a button content-sized inside a column Card;
    // without it the column's default stretch would make every direct-child
    // button full width (upstream buttons are always content-sized).
    let button = if presses == 0 {
        button.into_any_element()
    } else {
        motion::settle(
            button,
            SharedString::from(format!("button-press-{node_key}-{presses}")),
            reduced,
        )
    };
    motion::enter(div().flex().flex_row().child(button), scope)
}

fn render_buttons(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let column = text_value(&element.props, "direction").as_deref() == Some("column");
    let mut children = props::array(&element.props, "buttons")
        .map(<[Value]>::to_vec)
        .unwrap_or_default();
    if children.is_empty() {
        children = props::children(element).to_vec();
    }
    let children = scope.render_children("children", &children, window, cx);
    let mut bar = div().flex().flex_wrap().gap(theme.spacing.m);
    bar = if column {
        bar.flex_col()
    } else {
        bar.flex_row()
    };
    motion::enter(bar.children(children), scope)
}

// ---------------------------------------------------------------------------
// Tabs and accordion
// ---------------------------------------------------------------------------

struct TabsState {
    focus_handle: FocusHandle,
    selected: Option<String>,
}

#[derive(Default)]
struct AccordionState {
    focus_handles: Vec<FocusHandle>,
    open: Option<String>,
    interacted: bool,
    open_gen: u64,
}

fn item_values<'a>(element: &'a ElementNode, name: &str) -> Vec<&'a Arc<ElementNode>> {
    let values = props::array(&element.props, name)
        .or_else(|| element.props.get("children").and_then(Value::as_array))
        .unwrap_or(&[]);
    values.iter().filter_map(Value::as_element).collect()
}

fn item_label(item: &ElementNode) -> String {
    text_value(&item.props, "label")
        .or_else(|| text_value(&item.props, "trigger"))
        .or_else(|| text_value(&item.props, "title"))
        .unwrap_or_default()
}

fn item_value(item: &ElementNode) -> String {
    text_value(&item.props, "value")
        .or_else(|| text_value(&item.props, "name"))
        .unwrap_or_else(|| item_label(item))
}

fn render_item_content(
    scope: &mut RenderScope<'_>,
    index: usize,
    type_name: &str,
    item: &ElementNode,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let mut values = props::array(&item.props, "content")
        .or_else(|| item.props.get("children").and_then(Value::as_array))
        .unwrap_or(&[]);
    if values.is_empty() {
        if let Some(Value::Array(children)) = item.props.get("children") {
            values = children;
        }
    }
    if values.is_empty() {
        return Vec::new();
    }
    let mut child = scope.child(PathSegment::new("items", Some(index), type_name));
    child.render_children("content", values, window, cx)
}

fn render_tabs(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let mut items = item_values(element, "items");
    if items.is_empty() {
        items = props::children(element)
            .iter()
            .filter_map(Value::as_element)
            .collect();
    }
    if items.is_empty() {
        return div().into_any_element();
    }
    let pill = text_value(&element.props, "variant").as_deref() == Some("pill");
    let values: Vec<String> = items.iter().map(|item| item_value(item)).collect();
    let state = scope.widget::<TabsState>(cx, |cx| TabsState {
        focus_handle: cx.focus_handle(),
        selected: None,
    });
    let focus_handle = state.read(cx).focus_handle.clone();
    let selected = state.read(cx).selected.clone();
    let active = selected
        .filter(|selected| values.iter().any(|value| value == selected))
        .unwrap_or_else(|| values[0].clone());
    let active_index = values
        .iter()
        .position(|value| *value == active)
        .unwrap_or(0);
    let weak = scope.weak_view();
    let values_for_keys = values.clone();
    let state_for_keys = state.clone();
    let weak_for_keys = weak.clone();
    let mut bar = if pill {
        div()
            .id(SharedString::from(format!("tabs-bar-{}", scope.node_key())))
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.two_xs)
            .p(px(3.0))
            .rounded(theme.radius.l)
            .bg(theme.surface.sunk)
            .w_full()
            .min_w(px(0.0))
            .overflow_x_scroll()
    } else {
        div()
            .id(SharedString::from(format!("tabs-bar-{}", scope.node_key())))
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.xl)
            .w_full()
            .min_w(px(0.0))
            .border_b_1()
            .border_color(theme.border.default)
            .overflow_x_scroll()
    };
    bar = bar
        .track_focus(&focus_handle)
        .on_key_down(move |event, _window, cx| {
            if values_for_keys.is_empty() {
                return;
            }
            let len = values_for_keys.len();
            let next_index = match event.keystroke.key.as_str() {
                "left" => Some((active_index + len - 1) % len),
                "right" => Some((active_index + 1) % len),
                "home" => Some(0),
                "end" => Some(len - 1),
                _ => None,
            };
            if let Some(next_index) = next_index {
                let next_value = values_for_keys[next_index].clone();
                state_for_keys.update(cx, |state, cx| {
                    state.selected = Some(next_value);
                    cx.notify();
                });
                let _ = weak_for_keys.update(cx, |_view, cx| cx.notify());
            }
        });

    for (index, item) in items.iter().enumerate() {
        let is_active = index == active_index;
        let value = values[index].clone();
        let label = item_label(item);
        let state = state.clone();
        let weak = weak.clone();
        let focus_for_click = focus_handle.clone();
        let mut tab = div()
            .id(SharedString::from(format!(
                "tab-{}-{index}",
                scope.node_key()
            )))
            .flex_shrink_0()
            .whitespace_nowrap()
            .cursor_pointer()
            .text_size(theme.typography.size_md)
            .font_weight(if is_active {
                theme.typography.weight_medium
            } else {
                theme.typography.regular_weight()
            })
            .text_color(if is_active {
                theme.text.neutral_primary
            } else {
                theme.text.neutral_secondary
            })
            .hover(|style| style.text_color(theme.text.neutral_primary))
            .on_click(move |_event, window, cx| {
                focus_for_click.focus(window);
                state.update(cx, |state, cx| {
                    state.selected = Some(value.clone());
                    cx.notify();
                });
                let _ = weak.update(cx, |_view, cx| cx.notify());
            })
            .child(SharedString::from(label));
        tab = if pill {
            tab.px(theme.spacing.m)
                .py(theme.spacing.xs)
                .rounded(theme.radius.m)
                .bg(if is_active {
                    theme.surface.foreground
                } else {
                    theme.surface.foreground.opacity(0.0)
                })
                .shadow(if is_active {
                    theme.shadow.s.clone()
                } else {
                    theme.shadow.none.clone()
                })
        } else {
            tab.py(theme.spacing.s)
                .border_b_2()
                .border_color(if is_active {
                    theme.border.interactive_selected
                } else {
                    theme.surface.foreground.opacity(0.0)
                })
        };
        bar = bar.child(tab);
    }

    let mut content = div().flex().flex_col().gap(theme.spacing.l).w_full();
    if let Some(item) = items.get(active_index) {
        let children = render_item_content(scope, active_index, "TabItem", item, window, cx);
        content = content.children(children);
    }

    motion::enter(
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.l)
            .w_full()
            .child(bar)
            .child(content),
        scope,
    )
}

fn render_accordion(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let mut items = item_values(element, "items");
    if items.is_empty() {
        items = props::children(element)
            .iter()
            .filter_map(Value::as_element)
            .collect();
    }
    if items.is_empty() {
        return div().into_any_element();
    }
    let item_count = items.len();
    let values: Vec<String> = items.iter().map(|item| item_value(item)).collect();
    let state = scope.widget::<AccordionState>(cx, |_| AccordionState::default());
    state.update(cx, |state, cx| {
        while state.focus_handles.len() < item_count {
            state.focus_handles.push(cx.focus_handle());
        }
    });
    let (open, interacted, open_gen, focus_handles) = {
        let stored = state.read(cx);
        let open = if !stored.interacted {
            Some(values[0].clone())
        } else {
            stored.open.clone()
        };
        (
            open,
            stored.interacted,
            stored.open_gen,
            stored.focus_handles.clone(),
        )
    };
    let weak = scope.weak_view();
    let reduced = scope.motion_reduced();
    let node_key = scope.node_key();

    let mut container = div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(theme.radius.two_xl)
        .border_1()
        .border_color(theme.border.default)
        .overflow_hidden();

    for (index, item) in items.iter().enumerate() {
        let value = values[index].clone();
        let is_open = open.as_deref() == Some(value.as_str());
        let is_last = index + 1 == item_count;
        let label = item_label(item);
        let state_for_click = state.clone();
        let weak_for_click = weak.clone();
        let value_for_click = value.clone();
        let state_for_keys = state.clone();
        let weak_for_keys = weak.clone();
        let value_for_keys = value.clone();
        let trigger_focus = focus_handles[index].clone();
        let focus_for_click = trigger_focus.clone();

        let trigger = div()
            .id(SharedString::from(format!("accordion-{node_key}-{index}")))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .px(theme.spacing.l)
            .py(theme.spacing.l)
            .cursor_pointer()
            .text_size(theme.typography.size_md)
            .text_color(theme.text.neutral_primary)
            .track_focus(&trigger_focus)
            .hover(|style| style.bg(theme.surface.highlight_subtle))
            .on_click(move |_event, window, cx| {
                focus_for_click.focus(window);
                state_for_click.update(cx, |state, cx| {
                    state.interacted = true;
                    if state.open.as_deref() == Some(value_for_click.as_str()) {
                        state.open = None;
                    } else {
                        state.open = Some(value_for_click.clone());
                        state.open_gen = state.open_gen.wrapping_add(1);
                    }
                    cx.notify();
                });
                let _ = weak_for_click.update(cx, |_view, cx| cx.notify());
            })
            .on_key_down(move |event, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    state_for_keys.update(cx, |state, cx| {
                        state.interacted = true;
                        if state.open.as_deref() == Some(value_for_keys.as_str()) {
                            state.open = None;
                        } else {
                            state.open = Some(value_for_keys.clone());
                            state.open_gen = state.open_gen.wrapping_add(1);
                        }
                        cx.notify();
                    });
                    let _ = weak_for_keys.update(cx, |_view, cx| cx.notify());
                }
            })
            .child(SharedString::from(label))
            .child(render_chevron(theme.text.neutral_secondary, is_open));

        let mut section = div()
            .flex()
            .flex_col()
            .w_full()
            .when(!is_last, |section| {
                section.border_b_1().border_color(theme.border.default)
            })
            .child(trigger);
        if is_open {
            let children = render_item_content(scope, index, "AccordionItem", item, window, cx);
            let body = div()
                .flex()
                .flex_col()
                .gap(theme.spacing.m)
                .px(theme.spacing.l)
                .pb(theme.spacing.l)
                .children(children)
                .into_any_element();
            if reduced || !interacted {
                section = section.child(body);
            } else {
                let reveal_id =
                    SharedString::from(format!("accordion-reveal-{node_key}-{index}-{open_gen}"));
                let anim_id =
                    SharedString::from(format!("accordion-anim-{node_key}-{index}-{open_gen}"));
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
        container = container.child(section);
    }

    motion::enter(container, scope)
}

// ---------------------------------------------------------------------------
// Lists
// ---------------------------------------------------------------------------

/// The leading marker for a list row: a number for the default variant or an
/// image when `ListBlock` uses `variant: "image"`.
enum ListMarker {
    Number(usize),
    Image { src: String, alt: String },
}

fn render_list_image(
    theme: &OpenUiTheme,
    key: &str,
    src: &str,
    alt: &str,
    reduced_motion: bool,
) -> AnyElement {
    let label = SharedString::from(if alt.trim().is_empty() {
        "IMG".to_owned()
    } else {
        alt.chars().take(3).collect::<String>().to_uppercase()
    });
    let elevated = theme.surface.elevated;
    let secondary = theme.text.neutral_secondary;
    let primary = theme.text.neutral_primary;
    let text_size = theme.typography.size_xs;
    let fallback = move || {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(text_size)
            .text_color(secondary)
            .child(label.clone())
            .into_any_element()
    };

    let mut container = div()
        .flex_shrink_0()
        .w(px(40.0))
        .h(px(40.0))
        .rounded(theme.radius.m)
        .overflow_hidden()
        .border_1()
        .border_color(theme.border.default)
        .bg(theme.surface.sunk);
    if src.trim().is_empty() {
        container = container.child(fallback());
    } else {
        let loading_id = SharedString::from(format!("openui-list-img-{key}-loading"));
        container = container.child(
            img(crate::components::media::image_source_from_str(src))
                .id(SharedString::from(format!("openui-list-img-{key}")))
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_loading(move || {
                    crate::components::media::image_loading_box(
                        loading_id.clone(),
                        SharedString::from(""),
                        elevated,
                        primary,
                        secondary,
                        text_size,
                        reduced_motion,
                    )
                })
                .with_fallback(fallback),
        );
    }
    container.into_any_element()
}

fn render_list_item(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let label = text_value(&element.props, "title")
        .or_else(|| text_value(&element.props, "label"))
        .unwrap_or_default();
    let description = text_value(&element.props, "subtitle")
        .or_else(|| text_value(&element.props, "description"));
    let action_label = text_value(&element.props, "actionLabel");
    let plan = find_plan(&element.props);
    let interactive = plan.is_some() && !scope.streaming();
    let context = scope.action_context("ListBlock.ListItem");
    let form = scope.form_name();
    let view = scope.weak_view();
    let reduced_motion = scope.motion_reduced();
    render_list_row(
        &theme,
        &label,
        description.as_deref(),
        action_label.as_deref(),
        plan,
        interactive,
        None,
        &context,
        form,
        &view,
        &scope.node_key(),
        reduced_motion,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_list_row(
    theme: &OpenUiTheme,
    label: &str,
    description: Option<&str>,
    action_label: Option<&str>,
    plan: Option<Arc<ActionPlan>>,
    interactive: bool,
    marker: Option<ListMarker>,
    context: &ActionContext,
    form: Option<Arc<str>>,
    view: &WeakEntity<OpenUiView>,
    key: &str,
    reduced_motion: bool,
) -> AnyElement {
    let mut row = div()
        .id(SharedString::from(format!("list-item-{key}-{label}")))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.m)
        .w_full()
        .px(theme.spacing.m)
        .py(theme.spacing.s)
        .rounded(theme.radius.m);

    match marker {
        Some(ListMarker::Number(number)) => {
            row = row.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .w(px(32.0))
                    .h(px(32.0))
                    .rounded(theme.radius.m)
                    .bg(theme.surface.sunk)
                    .text_size(theme.typography.size_sm)
                    .font_weight(theme.typography.weight_medium)
                    .text_color(theme.text.neutral_secondary)
                    .child(SharedString::from(number.to_string())),
            );
        }
        Some(ListMarker::Image { src, alt }) => {
            row = row.child(render_list_image(theme, key, &src, &alt, reduced_motion));
        }
        None => {}
    }

    row = row.child(
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.three_xs)
            .flex_1()
            .min_w(px(0.0))
            .child(
                text_preset(div(), &theme.typography.body_default())
                    .text_color(theme.text.neutral_primary)
                    .child(SharedString::from(label.to_owned())),
            )
            .when_some(description, |row, description| {
                row.child(
                    text_preset(div(), &theme.typography.body_sm())
                        .text_color(theme.text.neutral_secondary)
                        .child(SharedString::from(description.to_owned())),
                )
            }),
    );

    if let Some(action_label) = action_label {
        row = row.child(
            text_preset(div(), &theme.typography.label_sm())
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(action_label.to_owned())),
        );
    }

    if interactive {
        let context = context.clone();
        let view = view.clone();
        row = row
            .cursor_pointer()
            .hover(|style| style.bg(theme.surface.highlight_strong))
            .on_click(move |_event, _window, cx| {
                if let Some(plan) = &plan {
                    dispatch_with_validation(
                        &view,
                        form.clone(),
                        plan.clone(),
                        context.clone(),
                        cx,
                    );
                }
            });
    }
    row.into_any_element()
}

fn render_list_block(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let mut items = item_values(element, "items");
    if items.is_empty() {
        items = props::children(element)
            .iter()
            .filter_map(Value::as_element)
            .collect();
    }
    let compact = text_value(&element.props, "size").as_deref() == Some("small");
    // Upstream's ListBlock defaults to the numbered variant; `image` is the
    // only variant that suppresses the marker.
    let numbered = text_value(&element.props, "variant").as_deref() != Some("image");
    let context = scope.action_context("ListBlock.ListItem");
    let form = scope.form_name();
    let view = scope.weak_view();
    let key = scope.node_key();

    let mut column = div().flex().flex_col().gap(if compact {
        theme.spacing.three_xs
    } else {
        theme.spacing.two_xs
    });

    for (index, item) in items.into_iter().enumerate() {
        let label = text_value(&item.props, "title")
            .or_else(|| text_value(&item.props, "label"))
            .unwrap_or_default();
        let description =
            text_value(&item.props, "subtitle").or_else(|| text_value(&item.props, "description"));
        let action_label = text_value(&item.props, "actionLabel");
        let plan = find_plan(&item.props);
        let interactive = plan.is_some() && !scope.streaming();
        let row_key = format!("{key}-{index}");
        let marker = if numbered {
            Some(ListMarker::Number(index + 1))
        } else {
            props::object(&item.props, "image").map(|image| ListMarker::Image {
                src: image
                    .get("src")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                alt: image
                    .get("alt")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            })
        };
        column = column.child(render_list_row(
            &theme,
            &label,
            description.as_deref(),
            action_label.as_deref(),
            plan,
            interactive,
            marker,
            &context,
            form.clone(),
            &view,
            &row_key,
            scope.motion_reduced(),
        ));
    }

    motion::enter(column, scope)
}

// ---------------------------------------------------------------------------
// Form and FormControl
// ---------------------------------------------------------------------------

fn rules_fingerprint(defs: &[FieldDef]) -> String {
    defs.iter()
        .map(|def| {
            format!(
                "{}:{}:{}",
                def.name,
                def.component_type,
                def.rules.to_json().to_json_string()
            )
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn render_form(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let name_string = text_value(&element.props, "name");
    let name: Option<Arc<str>> = name_string.as_deref().map(Arc::from);
    let state = scope.widget::<FormWidgetState>(cx, |_| FormWidgetState::default());
    let weak = scope.weak_view();
    if let Some(name) = &name {
        register_form_state(&weak, name, state.downgrade());
        let mut defs = Vec::new();
        if let Some(fields) = props::array(&element.props, "fields") {
            collect_defs(fields, &mut defs);
        }
        if let Some(children) = element.props.get("children") {
            collect_value(children, &mut defs);
        }
        let fingerprint = rules_fingerprint(&defs);
        let mut needs_register = false;
        state.update(cx, |state, _cx| {
            if state.registered_fingerprint.as_deref() != Some(fingerprint.as_str()) {
                state.registered_fingerprint = Some(fingerprint);
                needs_register = true;
            }
            state.defs = defs.clone();
        });

        // Register rules and seed untouched defaults off the render turn, so
        // host-side validation sees the whole form even before interaction.
        if needs_register {
            let view = weak.clone();
            let form_name = Arc::clone(name);
            let defs = defs.clone();
            cx.spawn(async move |cx| {
                let _ = view.update(cx, |view, cx| {
                    for def in &defs {
                        view.register_field(Some(&form_name), &def.name, def.rules.clone(), cx);
                        if view.field_value(Some(&form_name), &def.name).is_none() {
                            let initial = def
                                .binding_target
                                .as_deref()
                                .and_then(|target| view.state_value(target))
                                .unwrap_or_else(|| def.initial.clone());
                            view.set_field(
                                Some(&form_name),
                                &def.name,
                                initial,
                                &def.component_type,
                                cx,
                            );
                        }
                    }
                });
            })
            .detach();
        }
    }

    let mut column = div().flex().flex_col().gap(theme.spacing.l).w_full();
    let fields = props::array(&element.props, "fields").unwrap_or(&[]);
    let field_elements = scope.render_children("fields", fields, window, cx);
    column = column.children(field_elements);

    if fields.is_empty() {
        if let Some(children) = element.props.get("children") {
            column = column.child(scope.render_value("children", children, window, cx));
        }
    }

    if let Some(buttons) = element.props.get("buttons") {
        column = column.child(scope.render_value("buttons", buttons, window, cx));
    }

    motion::enter(column, scope)
}

fn render_label(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let text = text_value(&element.props, "text").unwrap_or_default();
    motion::enter(
        text_preset(div(), &theme.typography.body_default())
            .text_color(theme.text.neutral_primary)
            .child(SharedString::from(text)),
        scope,
    )
}

fn render_form_control(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let label = text_value(&element.props, "label").unwrap_or_default();
    let hint = text_value(&element.props, "hint").or_else(|| text_value(&element.props, "helper"));
    let input = element.props.get("input");

    let required = props::boolean(&element.props, "required").unwrap_or(false)
        || input
            .and_then(Value::as_element)
            .and_then(|input| input.props.get("rules"))
            .and_then(Value::as_object)
            .and_then(|rules| rules.get("required"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

    let mut column = div().flex().flex_col().gap(theme.spacing.xs).w_full();
    if !label.is_empty() {
        let mut label_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.two_xs);
        label_row = label_row.child(
            text_preset(div(), &theme.typography.body_default())
                .text_color(theme.text.neutral_primary)
                .child(SharedString::from(label)),
        );
        if required {
            label_row = label_row.child(
                text_preset(div(), &theme.typography.label_sm())
                    .text_color(theme.text.danger_primary)
                    .child(SharedString::from("*")),
            );
        }
        column = column.child(label_row);
    }

    if let Some(input) = input {
        column = column.child(scope.render_value("input", input, window, cx));
    }
    if let Some(children) = element.props.get("children") {
        column = column.child(scope.render_value("children", children, window, cx));
    }

    if let Some(hint) = hint.filter(|hint| !hint.is_empty()) {
        column = column.child(
            text_preset(div(), &theme.typography.label_sm())
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(hint)),
        );
    }

    motion::enter(column, scope)
}

// ---------------------------------------------------------------------------
// Text fields
// ---------------------------------------------------------------------------

fn previous_boundary(content: &str, offset: usize) -> usize {
    if offset == 0 {
        return 0;
    }
    content[..offset]
        .char_indices()
        .next_back()
        .map(|(index, _)| index)
        .unwrap_or(0)
}

fn next_boundary(content: &str, offset: usize) -> usize {
    if offset >= content.len() {
        return content.len();
    }
    content[offset..]
        .char_indices()
        .nth(1)
        .map(|(index, _)| offset + index)
        .unwrap_or(content.len())
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn previous_word_boundary(content: &str, offset: usize) -> usize {
    let mut idx = offset.min(content.len());
    while idx > 0 {
        let prev = previous_boundary(content, idx);
        let ch = content[prev..idx].chars().next().unwrap_or(' ');
        if is_word_char(ch) {
            break;
        }
        idx = prev;
    }
    while idx > 0 {
        let prev = previous_boundary(content, idx);
        let ch = content[prev..idx].chars().next().unwrap_or(' ');
        if !is_word_char(ch) {
            break;
        }
        idx = prev;
    }
    idx
}

fn next_word_boundary(content: &str, offset: usize) -> usize {
    let len = content.len();
    let mut idx = offset.min(len);
    while idx < len {
        let next = next_boundary(content, idx);
        let ch = content[idx..next].chars().next().unwrap_or(' ');
        if is_word_char(ch) {
            break;
        }
        idx = next;
    }
    while idx < len {
        let next = next_boundary(content, idx);
        let ch = content[idx..next].chars().next().unwrap_or(' ');
        if !is_word_char(ch) {
            break;
        }
        idx = next;
    }
    idx
}

fn line_start_for_offset(content: &str, offset: usize) -> usize {
    let offset = offset.min(content.len());
    content[..offset].rfind('\n').map_or(0, |index| index + 1)
}

fn line_end_for_offset(content: &str, offset: usize) -> usize {
    let offset = offset.min(content.len());
    content[offset..]
        .find('\n')
        .map_or(content.len(), |rel| offset + rel)
}

fn vertical_offset(content: &str, offset: usize, delta: isize) -> usize {
    let current_line = line_index_for_offset(content, offset);
    let total_lines = line_count(content);
    let target_line = if delta < 0 {
        if current_line == 0 {
            return 0;
        }
        current_line.saturating_sub(delta.unsigned_abs())
    } else {
        let next = current_line + delta as usize;
        if next >= total_lines {
            return content.len();
        }
        next
    };
    let cur_start = line_start_offset(content, current_line);
    let col_chars = content[cur_start..offset.min(content.len())]
        .chars()
        .count();
    let target_start = line_start_offset(content, target_line);
    let target_text = content.split('\n').nth(target_line).unwrap_or_default();
    let byte_in_line = target_text
        .char_indices()
        .nth(col_chars)
        .map_or(target_text.len(), |(index, _)| index);
    target_start + byte_in_line
}

fn masked(content: &str) -> String {
    content
        .chars()
        .flat_map(|character| std::iter::repeat_n('*', character.len_utf8()))
        .collect()
}

fn word_range_at(content: &str, offset: usize) -> Range<usize> {
    if content.is_empty() {
        return 0..0;
    }
    let mut idx = offset.min(content.len());
    if idx == content.len() {
        idx = previous_boundary(content, idx);
    }
    let ch = content[idx..].chars().next().unwrap_or(' ');
    let target_word = is_word_char(ch);
    let mut start = idx;
    while start > 0 {
        let prev = previous_boundary(content, start);
        let prev_ch = content[prev..start].chars().next().unwrap_or(' ');
        if is_word_char(prev_ch) != target_word {
            break;
        }
        start = prev;
    }
    let mut end = next_boundary(content, idx);
    while end < content.len() {
        let next_ch = content[end..].chars().next().unwrap_or(' ');
        if is_word_char(next_ch) != target_word {
            break;
        }
        end = next_boundary(content, end);
    }
    start..end
}

fn horizontal_scroll(current: Pixels, cursor_x: Pixels, viewport_width: Pixels) -> Pixels {
    if viewport_width <= px(0.0) {
        return px(0.0);
    }
    let margin = px(4.0);
    let mut next = current;
    if cursor_x < next {
        next = cursor_x;
    } else if cursor_x + margin > next + viewport_width {
        next = cursor_x + margin - viewport_width;
    }
    next.max(px(0.0))
}

pub(crate) struct TextField {
    focus_handle: FocusHandle,
    content: String,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layouts: Vec<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    last_line_height: Pixels,
    scroll_x: Pixels,
    is_selecting: bool,
    multiline: bool,
    rows: usize,
    enabled: bool,
    password: bool,
    initialized: bool,
    text_color: Hsla,
    placeholder_color: Hsla,
    selection_color: Hsla,
    cursor_color: Hsla,
    on_change: Option<FieldWriter>,
    last_emitted: Option<String>,
}

impl TextField {
    fn new(cx: &mut Context<'_, Self>, multiline: bool) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            placeholder: SharedString::default(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layouts: Vec::new(),
            last_bounds: None,
            last_line_height: px(22.0),
            scroll_x: px(0.0),
            is_selecting: false,
            multiline,
            rows: if multiline { 3 } else { 1 },
            enabled: true,
            password: false,
            initialized: false,
            text_color: gpui::black(),
            placeholder_color: gpui::black(),
            selection_color: gpui::black(),
            cursor_color: gpui::black(),
            on_change: None,
            last_emitted: None,
        }
    }

    fn reset_selection(&mut self) {
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
    }

    fn set_external(&mut self, text: String) {
        if self.content != text {
            self.content = text;
            self.reset_selection();
        }
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<'_, Self>) {
        let offset = offset.min(self.content.len());
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<'_, Self>) {
        let offset = offset.min(self.content.len());
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify();
    }

    fn select_all(&mut self, cx: &mut Context<'_, Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn notify_change(&mut self, cx: &mut Context<'_, Self>) {
        self.last_emitted = Some(self.content.clone());
        if let Some(handler) = self.on_change.clone() {
            handler(Value::string(self.content.clone()), cx);
        }
        cx.notify();
    }

    fn replace_range(&mut self, range: Range<usize>, new_text: &str) {
        let start = range.start.min(self.content.len());
        let end = range.end.min(self.content.len());
        if !self.content.is_char_boundary(start) || !self.content.is_char_boundary(end) {
            return;
        }
        self.content = format!(
            "{}{}{}",
            &self.content[..start],
            new_text,
            &self.content[end..]
        );
        let cursor = start + new_text.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
    }

    fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.replace_text_in_range(None, "", window, cx);
    }

    fn copy(&mut self, cx: &mut Context<'_, Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_owned(),
            ));
        }
    }

    fn cut(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.selected_range.is_empty() {
            let text = self.content[self.selected_range.clone()].to_owned();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.delete_selection(window, cx);
        }
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = if self.multiline {
                text
            } else {
                text.replace(['\n', '\r'], " ")
            };
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.enabled {
            return;
        }
        let keystroke = &event.keystroke;
        let shift = keystroke.modifiers.shift;
        let alt = keystroke.modifiers.alt;
        if keystroke.modifiers.secondary() {
            match keystroke.key.as_str() {
                "a" => self.select_all(cx),
                "c" => self.copy(cx),
                "x" => self.cut(window, cx),
                "v" => self.paste(window, cx),
                "left" => {
                    let target = line_start_for_offset(&self.content, self.cursor_offset());
                    if shift {
                        self.select_to(target, cx);
                    } else {
                        self.move_to(target, cx);
                    }
                }
                "right" => {
                    let target = line_end_for_offset(&self.content, self.cursor_offset());
                    if shift {
                        self.select_to(target, cx);
                    } else {
                        self.move_to(target, cx);
                    }
                }
                _ => {}
            }
            return;
        }

        match keystroke.key.as_str() {
            "backspace" => {
                if self.selected_range.is_empty() {
                    let offset = self.cursor_offset();
                    let boundary = if alt {
                        previous_word_boundary(&self.content, offset)
                    } else {
                        previous_boundary(&self.content, offset)
                    };
                    self.select_to(boundary, cx);
                }
                self.delete_selection(window, cx);
            }
            "delete" => {
                if self.selected_range.is_empty() {
                    let offset = self.cursor_offset();
                    let boundary = if alt {
                        next_word_boundary(&self.content, offset)
                    } else {
                        next_boundary(&self.content, offset)
                    };
                    self.select_to(boundary, cx);
                }
                self.delete_selection(window, cx);
            }
            "left" => {
                let target = if alt {
                    previous_word_boundary(&self.content, self.cursor_offset())
                } else {
                    previous_boundary(&self.content, self.cursor_offset())
                };
                if shift {
                    self.select_to(target, cx);
                } else if self.selected_range.is_empty() || alt {
                    self.move_to(target, cx);
                } else {
                    self.move_to(self.selected_range.start, cx);
                }
            }
            "right" => {
                let target = if alt {
                    next_word_boundary(&self.content, self.cursor_offset())
                } else {
                    next_boundary(&self.content, self.cursor_offset())
                };
                if shift {
                    self.select_to(target, cx);
                } else if self.selected_range.is_empty() || alt {
                    self.move_to(target, cx);
                } else {
                    self.move_to(self.selected_range.end, cx);
                }
            }
            "up" if self.multiline => {
                let target = vertical_offset(&self.content, self.cursor_offset(), -1);
                if shift {
                    self.select_to(target, cx);
                } else {
                    self.move_to(target, cx);
                }
            }
            "down" if self.multiline => {
                let target = vertical_offset(&self.content, self.cursor_offset(), 1);
                if shift {
                    self.select_to(target, cx);
                } else {
                    self.move_to(target, cx);
                }
            }
            "home" => {
                let target = if self.multiline {
                    line_start_for_offset(&self.content, self.cursor_offset())
                } else {
                    0
                };
                if shift {
                    self.select_to(target, cx);
                } else {
                    self.move_to(target, cx);
                }
            }
            "end" => {
                let target = if self.multiline {
                    line_end_for_offset(&self.content, self.cursor_offset())
                } else {
                    self.content.len()
                };
                if shift {
                    self.select_to(target, cx);
                } else {
                    self.move_to(target, cx);
                }
            }
            "enter" if self.multiline => {
                self.replace_text_in_range(None, "\n", window, cx);
            }
            _ => {}
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for character in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += character.len_utf16();
            utf8_offset += character.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for character in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += character.len_utf8();
            utf16_offset += character.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn index_for_position(&self, position: Point<Pixels>) -> usize {
        let Some(bounds) = self.last_bounds else {
            return self.content.len();
        };
        if self.last_layouts.is_empty() {
            return self.content.len();
        }
        let line_height = self.line_height();
        let line = if self.multiline {
            (((position.y - bounds.top()) / line_height).floor() as usize)
                .min(self.last_layouts.len().saturating_sub(1))
        } else {
            0
        };
        let line_start = line_start_offset(&self.content, line);
        let local_y = bounds.top() + line_height * line as f32;
        if position.y < local_y - line_height {
            return 0;
        }
        let scroll_x = if self.multiline {
            px(0.0)
        } else {
            self.scroll_x
        };
        let local_x = position.x - bounds.left() + scroll_x;
        let local = self.last_layouts[line]
            .closest_index_for_x(local_x)
            .min(self.content.len().saturating_sub(line_start));
        line_start + local
    }

    fn line_height(&self) -> Pixels {
        self.last_line_height
    }
}

fn line_start_offset(content: &str, line: usize) -> usize {
    let mut start = 0;
    for (index, part) in content.split('\n').enumerate() {
        if index == line {
            return start;
        }
        start += part.len() + 1;
    }
    content.len()
}

fn line_count(content: &str) -> usize {
    content.split('\n').count().max(1)
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        self.replace_range(range, new_text);
        self.notify_change(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        self.replace_range(range.clone(), new_text);
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        }
        if let Some(selected) = new_selected_range_utf16 {
            let relative = self.range_from_utf16(&selected);
            let start = (range.start + relative.start).min(self.content.len());
            let end = (range.start + relative.end).min(self.content.len());
            self.selected_range = start.min(end)..start.max(end);
            self.selection_reversed = end < start;
        }
        let _ = window;
        self.notify_change(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let line = line_index_for_offset(&self.content, range.start);
        let layout = self.last_layouts.get(line)?;
        let line_start = line_start_offset(&self.content, line);
        let line_len = self
            .content
            .split('\n')
            .nth(line)
            .map(str::len)
            .unwrap_or_default();
        let start = range.start.saturating_sub(line_start).min(line_len);
        let end = range.end.saturating_sub(line_start).min(line_len);
        let scroll_x = if self.multiline {
            px(0.0)
        } else {
            self.scroll_x
        };
        Some(Bounds::from_corners(
            point(
                bounds.left() + layout.x_for_index(start) - scroll_x,
                bounds.top(),
            ),
            point(
                bounds.left() + layout.x_for_index(end) - scroll_x,
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let index = self.index_for_position(point);
        Some(self.offset_to_utf16(index))
    }
}

fn line_index_for_offset(content: &str, offset: usize) -> usize {
    let mut start = 0;
    for (index, part) in content.split('\n').enumerate() {
        let end = start + part.len();
        if offset <= end {
            return index;
        }
        start = end + 1;
    }
    content.split('\n').count().saturating_sub(1)
}

struct TextFieldElement {
    input: Entity<TextField>,
}

struct TextFieldPrepaint {
    lines: Vec<ShapedLine>,
    selection: Vec<gpui::PaintQuad>,
    cursor: Option<gpui::PaintQuad>,
    scroll_x: Pixels,
}

impl IntoElement for TextFieldElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextFieldElement {
    type RequestLayoutState = ();
    type PrepaintState = TextFieldPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let rows = {
            let input = self.input.read(cx);
            if input.multiline {
                line_count(&input.content).max(input.rows)
            } else {
                1
            }
        };
        let line_height = window.line_height().max(px(16.0));
        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();
        style.size.height = (line_height * rows as f32).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let focused = input.focus_handle.is_focused(window);
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height().max(px(16.0));
        let empty = input.content.is_empty();
        let display = if empty {
            input.placeholder.to_string()
        } else if input.password {
            masked(&input.content)
        } else {
            input.content.clone()
        };
        let text_color = if empty {
            input.placeholder_color
        } else {
            input.text_color
        };

        let mut lines = Vec::new();
        for text in display.split('\n') {
            let text: SharedString = if text.is_empty() {
                " ".into()
            } else {
                text.to_owned().into()
            };
            let run = TextRun {
                len: text.len(),
                font: style.font(),
                color: text_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            lines.push(
                window
                    .text_system()
                    .shape_line(text, font_size, &[run], None),
            );
        }

        let scroll_x = if input.multiline || empty {
            px(0.0)
        } else {
            let cursor_x = lines
                .first()
                .map(|layout| layout.x_for_index(input.cursor_offset()))
                .unwrap_or(px(0.0));
            horizontal_scroll(input.scroll_x, cursor_x, bounds.size.width)
        };

        let mut selection = Vec::new();
        let mut cursor = None;
        if !empty {
            let selected = input.selected_range.clone();
            let mut start = 0;
            for (index, part) in input.content.split('\n').enumerate() {
                let end = start + part.len();
                let local_start = selected.start.max(start).saturating_sub(start);
                let local_end = selected.end.min(end).saturating_sub(start);
                if selected.end > selected.start && local_end > local_start {
                    let layout = &lines[index];
                    selection.push(fill(
                        Bounds::from_corners(
                            point(
                                bounds.left() + layout.x_for_index(local_start) - scroll_x,
                                bounds.top() + line_height * index as f32,
                            ),
                            point(
                                bounds.left() + layout.x_for_index(local_end) - scroll_x,
                                bounds.top() + line_height * (index + 1) as f32,
                            ),
                        ),
                        input.selection_color,
                    ));
                }
                start = end + 1;
            }
        }
        if focused && (empty || input.selected_range.is_empty()) {
            let offset = input.cursor_offset();
            let line = line_index_for_offset(&input.content, offset);
            let line_start = line_start_offset(&input.content, line);
            if let Some(layout) = lines.get(line) {
                let x = layout.x_for_index(offset.saturating_sub(line_start)) - scroll_x;
                cursor = Some(fill(
                    Bounds::new(
                        point(bounds.left() + x, bounds.top() + line_height * line as f32),
                        size(px(1.5), line_height),
                    ),
                    input.cursor_color,
                ));
            }
        }

        TextFieldPrepaint {
            lines,
            selection,
            cursor,
            scroll_x,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus_handle, enabled, line_height) = {
            let input = self.input.read(cx);
            (
                input.focus_handle.clone(),
                input.enabled,
                window.line_height().max(px(16.0)),
            )
        };
        if enabled {
            window.handle_input(
                &focus_handle,
                ElementInputHandler::new(bounds, self.input.clone()),
                cx,
            );
        }
        for quad in prepaint.selection.drain(..) {
            window.paint_quad(quad);
        }
        for (index, line) in prepaint.lines.iter().enumerate() {
            line.paint(
                point(
                    bounds.left() - prepaint.scroll_x,
                    bounds.top() + line_height * index as f32,
                ),
                line_height,
                window,
                cx,
            )
            .ok();
        }
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
        let layouts = std::mem::take(&mut prepaint.lines);
        let scroll_x = prepaint.scroll_x;
        self.input.update(cx, |input, _cx| {
            input.last_layouts = layouts;
            input.last_bounds = Some(bounds);
            input.last_line_height = line_height;
            input.scroll_x = scroll_x;
        });
    }
}

fn render_text_field(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
    multiline: bool,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let name = field_name_arc(text_value(&element.props, "name"));
    let placeholder = text_value(&element.props, "placeholder").unwrap_or_default();
    let password = text_value(&element.props, "type").as_deref() == Some("password");
    let rows = props::number(&element.props, "rows")
        .unwrap_or(3.0)
        .clamp(1.0, 24.0) as usize;
    let value_prop = element.props.get("value");
    let binding = value_prop.and_then(Value::as_binding).cloned();
    let literal = value_prop
        .filter(|value| value.as_binding().is_none())
        .and_then(value_text);
    let rules = element
        .props
        .get("rules")
        .cloned()
        .unwrap_or_else(Value::empty_object);
    let form = scope.form_name();
    let view = scope.weak_view();
    let enabled = !scope.streaming() && props::boolean(&element.props, "disabled") != Some(true);
    let status = scope.widget::<FieldStatus>(cx, |_| FieldStatus::default());
    let form_state = form
        .as_deref()
        .and_then(|name| form_state_entity(&view, name));
    let writer = make_field_writer(
        view.clone(),
        form.clone(),
        name.clone(),
        binding.clone(),
        rules.clone(),
        if multiline { "textarea" } else { "input" },
        status.clone(),
        form_state.clone(),
        true,
    );
    let writer_for_blur = make_field_writer(
        view.clone(),
        form.clone(),
        name.clone(),
        binding.clone(),
        rules,
        if multiline { "textarea" } else { "input" },
        status.clone(),
        form_state,
        false,
    );
    let entity = scope.widget::<TextField>(cx, |cx| TextField::new(cx, multiline));

    let external = binding
        .as_ref()
        .and_then(|binding| scope.state(&binding.target))
        .and_then(|value| value_text(&value))
        .or(literal);

    entity.update(cx, |state, _cx| {
        state.enabled = enabled;
        state.password = password;
        state.multiline = multiline;
        state.rows = rows;
        state.placeholder = SharedString::from(placeholder.clone());
        state.text_color = theme.text.neutral_primary;
        state.placeholder_color = theme.text.neutral_secondary;
        state.selection_color = theme.interactive.accent_default.opacity(0.22);
        state.cursor_color = theme.text.neutral_primary;
        state.on_change = Some(writer);
        if !state.initialized {
            if let Some(text) = &external {
                state.set_external(text.clone());
            }
            state.initialized = true;
        } else if binding.is_some() {
            // External writes (for example a form reset after submit) win even
            // while focused, but a value the user just produced must not
            // clobber their cursor or in-progress edit.
            if let Some(text) = &external {
                if state.content != *text && state.last_emitted.as_deref() != Some(text.as_str()) {
                    state.set_external(text.clone());
                }
            }
        }
    });

    let error = name
        .as_deref()
        .and_then(|name| field_error(cx, &view, form.as_ref(), name, &status));
    let has_error = error.is_some();
    let focus_handle = entity.read(cx).focus_handle.clone();
    let element_id = SharedString::from(format!("openui-field-{}", scope.node_key()));
    let node_key_for_debug = scope.node_key();
    let entity_for_mouse = entity.clone();
    let entity_for_key = entity.clone();
    let focus_color = theme.border.interactive_emphasis;
    let danger_color = theme.border.danger_emphasis;
    let ring_color = theme.border.default;

    let mut control = div()
        .id(element_id)
        .debug_selector({
            let id = element
                .statement_id
                .as_deref()
                .map_or_else(|| node_key_for_debug.clone(), str::to_owned);
            move || format!("openui-field-{id}")
        })
        .flex()
        .flex_row()
        .items_start()
        .gap(theme.spacing.xs)
        .w_full()
        .px(px(11.0))
        .py(px(5.0))
        .rounded(theme.radius.l)
        .border_1()
        .border_color(if has_error {
            danger_color
        } else {
            theme.border.interactive
        })
        .bg(if enabled {
            theme.surface.highlight_subtle
        } else {
            theme.surface.sunk
        })
        .font_family(theme.typography.font_body.clone())
        .text_size(theme.typography.size_md)
        .line_height(gpui::relative(theme.typography.line_height_body))
        .overflow_hidden()
        .track_focus(&focus_handle)
        .child(TextFieldElement {
            input: entity.clone(),
        });

    control = control.focus(move |style| {
        style
            .border_color(if has_error { danger_color } else { focus_color })
            .shadow(focus_ring_shadow(if has_error {
                theme.border.danger
            } else {
                ring_color
            }))
    });

    if enabled {
        control = control
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let handle = entity_for_mouse.read(cx).focus_handle.clone();
                handle.focus(window);
                let offset = entity_for_mouse.read(cx).index_for_position(event.position);
                entity_for_mouse.update(cx, |state, cx| {
                    if event.click_count >= 3 {
                        state.is_selecting = false;
                        state.select_all(cx);
                    } else if event.click_count == 2 {
                        state.is_selecting = false;
                        state.selected_range = word_range_at(&state.content, offset);
                        state.selection_reversed = false;
                        cx.notify();
                    } else if event.modifiers.shift {
                        state.select_to(offset, cx);
                    } else {
                        state.is_selecting = true;
                        state.move_to(offset, cx);
                    }
                });
            })
            .on_mouse_move({
                let entity = entity.clone();
                move |event, _window, cx| {
                    entity.update(cx, |state, cx| {
                        if state.is_selecting {
                            let offset = state.index_for_position(event.position);
                            state.select_to(offset, cx);
                        }
                    });
                }
            })
            .on_mouse_up(MouseButton::Left, {
                let entity = entity.clone();
                move |_event, _window, cx| {
                    entity.update(cx, |state, _cx| {
                        state.is_selecting = false;
                    });
                }
            })
            .on_mouse_down_out({
                let entity = entity.clone();
                move |_event, window, cx| {
                    if entity.read(cx).focus_handle.is_focused(window) {
                        let content = entity.read(cx).content.clone();
                        writer_for_blur(Value::string(content), cx);
                    }
                }
            })
            .on_key_down(move |event, window, cx| {
                entity_for_key.update(cx, |state, cx| state.handle_key(event, window, cx));
            });
    } else {
        control = control.opacity(0.6);
    }

    let mut column = div().flex().flex_col().gap(theme.spacing.two_xs).w_full();
    column = column.child(control);
    if let Some(message) = error {
        column = column.child(error_row(&theme, &message));
    }
    motion::enter(column, scope)
}

fn render_input(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_text_field(element, scope, window, cx, false)
}

fn render_text_area(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_text_field(element, scope, window, cx, true)
}

// ---------------------------------------------------------------------------
// Select
// ---------------------------------------------------------------------------

pub(crate) fn focus_ring_shadow(color: Hsla) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color,
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(2.5),
    }]
}

#[derive(Default)]
struct SelectState {
    focus_handle: Option<FocusHandle>,
    open: bool,
    selected: String,
    highlighted: usize,
    trigger_bounds: Option<Bounds<Pixels>>,
}

fn point_in_bounds(bounds: Bounds<Pixels>, position: Point<Pixels>) -> bool {
    position.x >= bounds.left()
        && position.x <= bounds.left() + bounds.size.width
        && position.y >= bounds.top()
        && position.y <= bounds.top() + bounds.size.height
}

fn select_items(element: &ElementNode) -> Vec<(String, String)> {
    let mut items = Vec::new();
    let option_values = props::array(&element.props, "items")
        .or_else(|| props::array(&element.props, "placeholder"));
    if let Some(values) = option_values {
        for value in values {
            if let Some(item) = value.as_element() {
                let label = text_value(&item.props, "label")
                    .or_else(|| text_value(&item.props, "title"))
                    .unwrap_or_default();
                let value = text_value(&item.props, "value").unwrap_or_else(|| label.clone());
                items.push((value, label));
            }
        }
    }
    if items.is_empty() {
        for value in props::children(element) {
            if let Some(item) = value.as_element() {
                let label = text_value(&item.props, "label")
                    .or_else(|| text_value(&item.props, "title"))
                    .unwrap_or_default();
                let value = text_value(&item.props, "value").unwrap_or_else(|| label.clone());
                items.push((value, label));
            }
        }
    }
    items
}

fn render_chevron(color: Hsla, up: bool) -> AnyElement {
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
                    let width = bounds.size.width;
                    let height = bounds.size.height;
                    let center_x = bounds.origin.x + width / 2.0;
                    let center_y = bounds.origin.y + height / 2.0;
                    let half = width * 0.28;
                    let dy = height * 0.16;
                    let (first_y, tip_y) = if up {
                        (center_y + dy, center_y - dy)
                    } else {
                        (center_y - dy, center_y + dy)
                    };
                    let mut path = PathBuilder::stroke(px(1.75));
                    path.move_to(point(center_x - half, first_y));
                    path.line_to(point(center_x, tip_y));
                    path.line_to(point(center_x + half, first_y));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

fn render_select(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let name = field_name_arc(text_value(&element.props, "name"));
    let items = select_items(element);
    let value_prop = element.props.get("value");
    let binding = value_prop.and_then(Value::as_binding).cloned();
    let literal = value_prop
        .filter(|value| value.as_binding().is_none())
        .and_then(value_text);
    let external = binding
        .as_ref()
        .and_then(|binding| scope.state(&binding.target))
        .and_then(|value| value_text(&value))
        .or(literal);
    let placeholder =
        text_value(&element.props, "placeholder").unwrap_or_else(|| "Select…".to_owned());
    let rules = element
        .props
        .get("rules")
        .cloned()
        .unwrap_or_else(Value::empty_object);
    let form = scope.form_name();
    let view = scope.weak_view();
    let enabled = !scope.streaming() && props::boolean(&element.props, "disabled") != Some(true);
    let status = scope.widget::<FieldStatus>(cx, |_| FieldStatus::default());
    let form_state = form
        .as_deref()
        .and_then(|name| form_state_entity(&view, name));
    let writer = make_field_writer(
        view.clone(),
        form.clone(),
        name.clone(),
        binding.clone(),
        rules,
        "select",
        status.clone(),
        form_state,
        true,
    );
    let state = scope.widget::<SelectState>(cx, |cx| SelectState {
        focus_handle: Some(cx.focus_handle()),
        open: false,
        selected: String::new(),
        highlighted: 0,
        trigger_bounds: None,
    });
    state.update(cx, |state, _cx| {
        if state.selected.is_empty() {
            if let Some(external) = &external {
                state.selected = external.clone();
            }
        } else if let Some(external) = &external {
            // Keep an external `$binding` edit in sync when it changes.
            if binding.is_some() && state.selected != *external && !state.open {
                state.selected = external.clone();
            }
        }
    });
    let current = state.read(cx).selected.clone();
    let open = state.read(cx).open;
    let highlighted = state.read(cx).highlighted;
    let selected_index = items
        .iter()
        .position(|(value, _)| value == &current)
        .unwrap_or(0);
    let item_count = items.len();
    let focus_handle = state
        .read(cx)
        .focus_handle
        .clone()
        .unwrap_or_else(|| cx.focus_handle());
    let label = items
        .iter()
        .find(|(value, _)| value == &current)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| placeholder.clone());
    let has_value = items.iter().any(|(value, _)| value == &current);

    let error = name
        .as_deref()
        .and_then(|name| field_error(cx, &view, form.as_ref(), name, &status));
    let weak = scope.weak_view();
    let state_for_trigger = state.clone();
    let state_for_keys = state.clone();
    let items_for_keys = items.clone();
    let weak_for_trigger = weak.clone();
    let weak_for_keys = weak.clone();
    let writer_for_keys = writer.clone();
    let focus_for_trigger = focus_handle.clone();
    let focus_for_keys = focus_handle.clone();
    let focus_for_menu = focus_handle.clone();

    let select_size = text_value(&element.props, "size").unwrap_or_else(|| "medium".to_owned());
    let (pad_x, pad_y, radius, menu_top) = match select_size.as_str() {
        "small" => (px(10.0), px(3.0), theme.radius.s, px(32.0)),
        "large" => (px(12.0), px(8.0), theme.radius.l, px(46.0)),
        _ => (px(11.0), px(5.0), theme.radius.m, px(40.0)),
    };
    let focus_border = if error.is_some() {
        theme.border.danger_emphasis
    } else {
        theme.border.interactive_emphasis
    };
    let focus_ring = if error.is_some() {
        theme.border.danger
    } else {
        theme.border.interactive
    };
    let track_trigger_focus = enabled || focus_handle.is_focused(window);

    let mut trigger = div()
        .id(SharedString::from(format!(
            "select-trigger-{}",
            scope.node_key()
        )))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(theme.spacing.s)
        .w_full()
        .px(pad_x)
        .py(pad_y)
        .rounded(radius)
        .border_1()
        .border_color(if error.is_some() {
            theme.border.danger_emphasis
        } else if open {
            theme.border.interactive
        } else {
            theme.border.default
        })
        .bg(if open {
            theme.surface.highlight
        } else {
            theme.surface.highlight_subtle
        })
        .text_size(theme.typography.size_md)
        .text_color(if has_value {
            theme.text.neutral_primary
        } else {
            theme.text.neutral_secondary
        })
        .when(!enabled, |trigger| trigger.opacity(0.55).cursor_default())
        .when(track_trigger_focus, |trigger| {
            trigger.track_focus(&focus_handle.clone().tab_stop(enabled))
        })
        .child(SharedString::from(label))
        .child(render_chevron(theme.text.neutral_secondary, open));

    if enabled {
        trigger = trigger
            .cursor_pointer()
            .focus(move |style| {
                style
                    .border_color(focus_border)
                    .shadow(focus_ring_shadow(focus_ring))
            })
            .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                focus_for_trigger.focus(window);
                state_for_trigger.update(cx, |state, cx| {
                    state.open = !state.open;
                    if state.open {
                        state.highlighted = selected_index;
                    }
                    cx.notify();
                });
                let _ = weak_for_trigger.update(cx, |_view, cx| cx.notify());
            })
            .on_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                let mut select_value = None;
                let mut handled = false;
                let mut refocus_trigger = false;
                state_for_keys.update(cx, |state, cx| match key {
                    "escape" if state.open => {
                        state.open = false;
                        handled = true;
                        refocus_trigger = true;
                        cx.notify();
                    }
                    "enter" | "space" if item_count > 0 => {
                        if state.open {
                            select_value = Some(state.highlighted.min(item_count - 1));
                            state.open = false;
                            refocus_trigger = true;
                        } else {
                            state.open = true;
                            state.highlighted = selected_index;
                        }
                        handled = true;
                        cx.notify();
                    }
                    "down" => {
                        if state.open {
                            state.highlighted =
                                (state.highlighted + 1).min(item_count.saturating_sub(1));
                        } else {
                            state.open = true;
                            state.highlighted = selected_index;
                        }
                        handled = true;
                        cx.notify();
                    }
                    "up" => {
                        if state.open {
                            state.highlighted = state.highlighted.saturating_sub(1);
                        } else {
                            state.open = true;
                            state.highlighted = selected_index;
                        }
                        handled = true;
                        cx.notify();
                    }
                    "home" if state.open && item_count > 0 => {
                        state.highlighted = 0;
                        handled = true;
                        cx.notify();
                    }
                    "end" if state.open && item_count > 0 => {
                        state.highlighted = item_count - 1;
                        handled = true;
                        cx.notify();
                    }
                    _ => {}
                });
                if handled {
                    cx.stop_propagation();
                }
                if refocus_trigger {
                    focus_for_keys.focus(window);
                }
                if let Some(index) = select_value {
                    if let Some((value, _)) = items_for_keys.get(index) {
                        let value = Value::string(value.clone());
                        writer_for_keys(value, cx);
                    }
                }
                if handled {
                    let _ = weak_for_keys.update(cx, |_view, cx| cx.notify());
                }
            });
    }

    let state_for_bounds = state.clone();
    let mut field = div()
        .relative()
        .w_full()
        .on_children_prepainted(move |bounds, _window, cx| {
            let first = bounds.first().copied();
            state_for_bounds.update(cx, |state, _cx| {
                state.trigger_bounds = first;
            });
        })
        .child(trigger);

    if open && enabled {
        let state_for_out = state.clone();
        let weak_for_out = weak.clone();
        let mut menu = div()
            .id(SharedString::from(format!(
                "select-menu-{}",
                scope.node_key()
            )))
            .flex()
            .flex_col()
            .w_full()
            .rounded(theme.radius.two_xl)
            .bg(theme.surface.menu)
            .border_1()
            .border_color(theme.border.default)
            .shadow(theme.shadow.xl.clone())
            .p(px(4.0))
            .max_h(px(280.0))
            .overflow_y_scroll()
            .on_mouse_down_out(move |event, _window, cx| {
                let inside_trigger = state_for_out
                    .read(cx)
                    .trigger_bounds
                    .is_some_and(|bounds| point_in_bounds(bounds, event.position));
                if !inside_trigger {
                    state_for_out.update(cx, |state, cx| {
                        state.open = false;
                        cx.notify();
                    });
                    let _ = weak_for_out.update(cx, |_view, cx| cx.notify());
                }
            });
        for (index, (value, label)) in items.iter().enumerate() {
            let is_selected = value == &current;
            let is_highlighted = index == highlighted;
            let state = state.clone();
            let weak = weak.clone();
            let writer = writer.clone();
            let value = value.clone();
            let focus_for_item = focus_for_menu.clone();
            menu = menu.child(
                div()
                    .id(SharedString::from(format!(
                        "select-option-{}-{index}",
                        scope.node_key()
                    )))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(px(32.0))
                    .px(theme.spacing.m_l)
                    .rounded(theme.radius.l)
                    .cursor_pointer()
                    .text_size(theme.typography.size_md)
                    .text_color(theme.text.neutral_primary)
                    .when(is_highlighted || is_selected, |row| {
                        row.bg(theme.surface.highlight)
                    })
                    .hover(|style| style.bg(theme.surface.highlight))
                    .on_click(move |_event, window, cx| {
                        state.update(cx, |state, cx| {
                            state.selected = value.clone();
                            state.open = false;
                            cx.notify();
                        });
                        focus_for_item.focus(window);
                        writer(Value::string(value.clone()), cx);
                        let _ = weak.update(cx, |_view, cx| cx.notify());
                    })
                    .child(SharedString::from(label.clone()))
                    .when(is_selected, |row| row.child(SharedString::from("✓"))),
            );
        }
        // Viewport-aware anchored popup: flips Bottom <-> Top near window edges
        // and blocks mouse hits behind the menu.
        let trigger_bounds = state.read(cx).trigger_bounds;
        let overlay: AnyElement = if let Some(bounds) = trigger_bounds {
            PopupPositioner::new(bounds)
                .preferred(PopupSide::Bottom)
                .offset(px(4.0))
                .margin(px(8.0))
                .match_trigger_width()
                .occlude()
                .child(menu)
                .into_any_element()
        } else {
            div()
                .absolute()
                .top(menu_top)
                .left_0()
                .w_full()
                .child(menu)
                .into_any_element()
        };
        field = field.child(deferred(overlay).with_priority(10));
    }

    let mut column = div().flex().flex_col().gap(theme.spacing.two_xs).w_full();
    column = column.child(field);

    if let Some(message) = error {
        column = column.child(error_row(&theme, &message));
    }
    motion::enter(column, scope)
}

// ---------------------------------------------------------------------------
// Selection groups
// ---------------------------------------------------------------------------

#[derive(Default)]
struct GroupState {
    selected: Vec<String>,
    initialized: bool,
    /// The last toggled item, used for a 120ms selection settle.
    flash_value: Option<String>,
    /// Increments on each toggle so a repeat click replays the settle.
    flash_seq: u64,
    /// Per-item focus handles for keyboard navigation and focus rings.
    focus_handles: Vec<FocusHandle>,
}

fn apply_group_selection(
    state: &Entity<GroupState>,
    writer: &(impl Fn(Value, &mut App) + ?Sized),
    weak: &WeakEntity<OpenUiView>,
    value: &str,
    single: bool,
    cx: &mut App,
) {
    let mut next = state.read(cx).selected.clone();
    if single {
        next = vec![value.to_owned()];
    } else if let Some(position) = next.iter().position(|entry| entry == value) {
        next.remove(position);
    } else {
        next.push(value.to_owned());
    }
    state.update(cx, |state, cx| {
        state.selected = next.clone();
        state.flash_value = Some(value.to_owned());
        state.flash_seq = state.flash_seq.wrapping_add(1);
        cx.notify();
    });
    writer(selection_output(&next, single), cx);
    let _ = weak.update(cx, |_view, cx| cx.notify());
}

fn step_enabled_group_index(enabled_flags: &[bool], current: usize, forward: bool) -> Option<usize> {
    if enabled_flags.is_empty() {
        return None;
    }
    if forward {
        (current + 1..enabled_flags.len())
            .chain(0..=current)
            .find(|&ix| enabled_flags[ix])
    } else {
        (0..current)
            .rev()
            .chain((current..enabled_flags.len()).rev())
            .find(|&ix| enabled_flags[ix])
    }
}

fn group_items(element: &ElementNode) -> Vec<&Arc<ElementNode>> {
    let mut items: Vec<&Arc<ElementNode>> = props::array(&element.props, "items")
        .map(|values| values.iter().filter_map(Value::as_element).collect())
        .unwrap_or_default();
    if items.is_empty() {
        // `CheckBoxGroup([items])` style calls put the array in the first
        // positional slot, which is the field name here.
        if let Some(values) = props::array(&element.props, "name") {
            items = values.iter().filter_map(Value::as_element).collect();
        }
    }
    if items.is_empty() {
        items = props::children(element)
            .iter()
            .filter_map(Value::as_element)
            .collect();
    }
    items
}

fn item_selection_value(item: &ElementNode) -> String {
    text_value(&item.props, "value")
        .or_else(|| text_value(&item.props, "name"))
        .unwrap_or_else(|| {
            text_value(&item.props, "label")
                .or_else(|| text_value(&item.props, "title"))
                .unwrap_or_default()
        })
}

fn item_display_label(item: &ElementNode) -> String {
    text_value(&item.props, "label")
        .or_else(|| text_value(&item.props, "title"))
        .or_else(|| text_value(&item.props, "name"))
        .unwrap_or_default()
}

fn selected_from_value(value: &Value) -> Vec<String> {
    match value {
        Value::Array(values) => values.iter().filter_map(value_text).collect(),
        Value::Object(object) => object
            .iter()
            .filter(|(_, value)| value.as_bool() == Some(true))
            .map(|(key, _)| key.clone())
            .collect(),
        Value::String(text) if !text.is_empty() => vec![text.to_string()],
        _ => Vec::new(),
    }
}

fn initial_selection(element: &ElementNode, initial: Option<String>) -> Vec<String> {
    let value = element.props.get("value");
    if let Some(value) = value {
        match value {
            Value::Array(values) => {
                return values.iter().filter_map(value_text).collect();
            }
            Value::Object(object) => {
                return object
                    .iter()
                    .filter(|(_, value)| value.as_bool() == Some(true))
                    .map(|(key, _)| key.clone())
                    .collect();
            }
            Value::String(text) if !text.is_empty() => return vec![text.to_string()],
            _ => {}
        }
    }
    if let Some(initial) = initial.filter(|initial| !initial.is_empty()) {
        return vec![initial];
    }
    group_items(element)
        .into_iter()
        .filter(|item| {
            props::boolean(&item.props, "defaultChecked").unwrap_or(false)
                || props::boolean(&item.props, "default_checked").unwrap_or(false)
        })
        .map(|item| item_selection_value(item))
        .collect()
}

fn selection_output(selected: &[String], single: bool) -> Value {
    if single {
        Value::string(selected.first().cloned().unwrap_or_default())
    } else {
        Value::array(selected.iter().cloned().map(Value::string).collect())
    }
}

fn render_group(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
    kind: GroupKind,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let name = field_name_arc(text_value(&element.props, "name"));
    let items = group_items(element);
    let single = kind == GroupKind::Radio;
    let value_prop = element.props.get("value");
    let binding = value_prop.and_then(Value::as_binding).cloned();
    let initial = value_prop
        .filter(|value| value.as_binding().is_none())
        .and_then(value_text);
    let rules = element
        .props
        .get("rules")
        .cloned()
        .unwrap_or_else(Value::empty_object);
    let form = scope.form_name();
    let view = scope.weak_view();
    let enabled = !scope.streaming();
    let status = scope.widget::<FieldStatus>(cx, |_| FieldStatus::default());
    let form_state = form
        .as_deref()
        .and_then(|name| form_state_entity(&view, name));
    let writer = make_field_writer(
        view.clone(),
        form.clone(),
        name.clone(),
        binding.clone(),
        rules,
        kind.component_type(),
        status.clone(),
        form_state,
        true,
    );
    let state = scope.widget::<GroupState>(cx, |_| GroupState::default());
    let item_count = items.len();
    state.update(cx, |state, cx| {
        while state.focus_handles.len() < item_count {
            state.focus_handles.push(cx.focus_handle());
        }
        if !state.initialized {
            state.selected = initial_selection(element, initial.clone());
            if let Some(value) = binding
                .as_ref()
                .and_then(|binding| scope.state(&binding.target))
            {
                state.selected = selected_from_value(&value);
            }
            state.initialized = true;
        } else if binding.is_some() {
            if let Some(value) = binding
                .as_ref()
                .and_then(|binding| scope.state(&binding.target))
            {
                state.selected = selected_from_value(&value);
            }
        }
    });
    let selected = state.read(cx).selected.clone();
    let (flash_value, flash_seq, focus_handles) = {
        let state = state.read(cx);
        (
            state.flash_value.clone(),
            state.flash_seq,
            state
                .focus_handles
                .iter()
                .take(item_count)
                .cloned()
                .collect::<Vec<_>>(),
        )
    };
    let reduced = scope.motion_reduced();
    let node_key = scope.node_key();
    let weak = scope.weak_view();
    let error = name
        .as_deref()
        .and_then(|name| field_error(cx, &view, form.as_ref(), name, &status));

    let item_values: Vec<String> = items.iter().map(|item| item_selection_value(item)).collect();
    let enabled_flags: Vec<bool> = items
        .iter()
        .map(|item| !props::boolean(&item.props, "disabled").unwrap_or(false) && enabled)
        .collect();
    let active_tab_index = if single {
        item_values
            .iter()
            .enumerate()
            .find(|(ix, value)| enabled_flags[*ix] && selected.iter().any(|entry| entry == *value))
            .map(|(ix, _)| ix)
            .or_else(|| enabled_flags.iter().position(|&flag| flag))
    } else {
        None
    };

    let mut column = div().flex().flex_col().gap(theme.spacing.s).w_full();

    for (index, item) in items.into_iter().enumerate() {
        let value = item_values[index].clone();
        let label = item_display_label(item);
        let description = text_value(&item.props, "description");
        let checked = selected.iter().any(|entry| entry == &value);
        let disabled = !enabled_flags[index];
        let row_focus = focus_handles[index].clone();
        let row_focused = row_focus.is_focused(window);
        let tab_stop = if single {
            active_tab_index == Some(index)
        } else {
            !disabled
        };
        let state_for_click = state.clone();
        let weak_for_click = weak.clone();
        let writer_for_click = writer.clone();
        let value_for_click = value.clone();
        let focus_for_click = row_focus.clone();

        let state_for_keys = state.clone();
        let weak_for_keys = weak.clone();
        let writer_for_keys = writer.clone();
        let value_for_keys = value.clone();
        let values_for_keys = item_values.clone();
        let enabled_for_keys = enabled_flags.clone();
        let handles_for_keys = focus_handles.clone();
        let focus_bg = theme.surface.highlight_subtle;
        let ring_color = theme.border.interactive;

        let mut row = div()
            .id(SharedString::from(format!(
                "group-{node_key}-{index}-{value}"
            )))
            .flex()
            .flex_row()
            .items_start()
            .gap(theme.spacing.s)
            .w_full()
            .px(theme.spacing.two_xs)
            .py(theme.spacing.two_xs)
            .rounded(theme.radius.m)
            .when(!disabled || row_focused, |row| {
                row.track_focus(&row_focus.clone().tab_stop(tab_stop && !disabled))
            })
            .child(kind.control(&theme, checked, disabled, row_focused))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.three_xs)
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        text_preset(div(), &theme.typography.body_default())
                            .text_color(if disabled {
                                theme.text.neutral_tertiary
                            } else {
                                theme.text.neutral_primary
                            })
                            .child(SharedString::from(label)),
                    )
                    .when_some(description, |column, description| {
                        column.child(
                            text_preset(div(), &theme.typography.body_sm())
                                .text_color(if disabled {
                                    theme.text.neutral_tertiary
                                } else {
                                    theme.text.neutral_secondary
                                })
                                .child(SharedString::from(description)),
                        )
                    }),
            );
        if disabled {
            row = row.cursor_default();
        } else {
            row = row
                .cursor_pointer()
                .focus(move |style| style.bg(focus_bg).shadow(focus_ring_shadow(ring_color)))
                .on_click(move |_event, window, cx| {
                    focus_for_click.focus(window);
                    apply_group_selection(
                        &state_for_click,
                        &*writer_for_click,
                        &weak_for_click,
                        &value_for_click,
                        single,
                        cx,
                    );
                })
                .on_key_down(move |event, window, cx| {
                    match event.keystroke.key.as_str() {
                        "space" | "enter" => {
                            cx.stop_propagation();
                            apply_group_selection(
                                &state_for_keys,
                                &*writer_for_keys,
                                &weak_for_keys,
                                &value_for_keys,
                                single,
                                cx,
                            );
                        }
                        key @ ("down" | "right" | "up" | "left") if single => {
                            let forward = matches!(key, "down" | "right");
                            if let Some(target_ix) =
                                step_enabled_group_index(&enabled_for_keys, index, forward)
                            {
                                cx.stop_propagation();
                                if let Some(target_handle) = handles_for_keys.get(target_ix) {
                                    target_handle.focus(window);
                                }
                                if let Some(target_value) = values_for_keys.get(target_ix) {
                                    apply_group_selection(
                                        &state_for_keys,
                                        &*writer_for_keys,
                                        &weak_for_keys,
                                        target_value,
                                        true,
                                        cx,
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                });
        }
        let flashed = flash_seq > 0 && flash_value.as_deref() == Some(value.as_str());
        column = column.child(if flashed {
            motion::settle(
                row,
                SharedString::from(format!("group-flash-{node_key}-{flash_seq}")),
                reduced,
            )
        } else {
            row.into_any_element()
        });
    }

    if let Some(message) = error {
        column = column.child(error_row(&theme, &message));
    }
    motion::enter(column, scope)
}

#[derive(Clone, Copy, PartialEq)]
enum GroupKind {
    CheckBox,
    Radio,
    Switch,
}

impl GroupKind {
    fn component_type(self) -> &'static str {
        match self {
            Self::CheckBox => "checkbox-group",
            Self::Radio => "radio-group",
            Self::Switch => "switch-group",
        }
    }

    fn control(
        self,
        theme: &OpenUiTheme,
        checked: bool,
        disabled: bool,
        focused: bool,
    ) -> AnyElement {
        let focus_shadow = if focused && !disabled {
            focus_ring_shadow(theme.border.interactive)
        } else {
            Vec::new()
        };
        match self {
            Self::CheckBox => div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(16.0))
                .h(px(16.0))
                .mt(px(2.0))
                .rounded(theme.radius.xs)
                .border_1()
                .border_color(if focused && !disabled {
                    theme.border.interactive_emphasis
                } else if checked {
                    theme.interactive.accent_default
                } else {
                    theme.border.interactive
                })
                .bg(if checked {
                    theme.interactive.accent_default
                } else {
                    theme.surface.foreground.opacity(0.0)
                })
                .shadow(focus_shadow)
                .when(disabled, |control| control.opacity(0.5))
                .when(checked, |control| {
                    control.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text.accent_primary)
                            .child(SharedString::from("✓")),
                    )
                })
                .into_any_element(),
            Self::Radio => div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(16.0))
                .h(px(16.0))
                .mt(px(2.0))
                .rounded_full()
                .border_1()
                .border_color(if focused && !disabled {
                    theme.border.interactive_emphasis
                } else if checked {
                    theme.interactive.accent_default
                } else {
                    theme.border.interactive
                })
                .shadow(focus_shadow)
                .when(disabled, |radio| radio.opacity(0.5))
                .when(checked, |radio| {
                    radio.child(
                        div()
                            .w(px(8.0))
                            .h(px(8.0))
                            .rounded_full()
                            .bg(theme.interactive.accent_default),
                    )
                })
                .into_any_element(),
            Self::Switch => {
                let mut track_bg = if checked {
                    theme.interactive.accent_default
                } else {
                    theme.surface.sunk
                };
                let mut track_border = if focused && !disabled {
                    theme.border.interactive_emphasis
                } else if checked {
                    theme.interactive.accent_default
                } else {
                    theme.border.interactive
                };
                if disabled {
                    track_bg = track_bg.opacity(0.45);
                    track_border = track_border.opacity(0.45);
                }
                div()
                    .flex()
                    .items_center()
                    .w(px(36.0))
                    .h(px(20.0))
                    .mt(px(1.0))
                    .px(px(2.0))
                    .rounded_full()
                    .bg(track_bg)
                    .border_1()
                    .border_color(track_border)
                    .shadow(focus_shadow)
                    .child(
                        div()
                            .w(px(14.0))
                            .h(px(14.0))
                            .rounded_full()
                            .bg(theme.surface.foreground)
                            .shadow(theme.shadow.s.clone())
                            .ml(if checked { px(16.0) } else { px(0.0) }),
                    )
                    .into_any_element()
            }
        }
    }
}

fn render_checkbox_group(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_group(element, scope, window, cx, GroupKind::CheckBox)
}

fn render_radio_group(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_group(element, scope, window, cx, GroupKind::Radio)
}

fn render_switch_group(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_group(element, scope, window, cx, GroupKind::Switch)
}

// ---------------------------------------------------------------------------
// Chips and option cards
// ---------------------------------------------------------------------------

fn render_chips(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let name = field_name_arc(text_value(&element.props, "name"));
    let items = group_items(element);
    let multiple = text_value(&element.props, "type").as_deref() != Some("single");
    let value_prop = element.props.get("value");
    let binding = value_prop.and_then(Value::as_binding).cloned();
    let rules = element
        .props
        .get("rules")
        .cloned()
        .unwrap_or_else(Value::empty_object);
    let form = scope.form_name();
    let view = scope.weak_view();
    let enabled = !scope.streaming();
    let status = scope.widget::<FieldStatus>(cx, |_| FieldStatus::default());
    let form_state = form
        .as_deref()
        .and_then(|name| form_state_entity(&view, name));
    let writer = make_field_writer(
        view.clone(),
        form.clone(),
        name.clone(),
        binding.clone(),
        rules,
        "chips",
        status.clone(),
        form_state,
        true,
    );
    let state = scope.widget::<GroupState>(cx, |_| GroupState::default());
    let initial = value_prop
        .filter(|value| value.as_binding().is_none())
        .and_then(value_text);
    state.update(cx, |state, _cx| {
        if !state.initialized {
            state.selected = initial_selection(element, initial.clone());
            if let Some(value) = binding
                .as_ref()
                .and_then(|binding| scope.state(&binding.target))
            {
                state.selected = selected_from_value(&value);
            }
            state.initialized = true;
        } else if binding.is_some() {
            if let Some(value) = binding
                .as_ref()
                .and_then(|binding| scope.state(&binding.target))
            {
                state.selected = selected_from_value(&value);
            }
        }
    });
    let selected = state.read(cx).selected.clone();
    let (flash_value, flash_seq) = {
        let state = state.read(cx);
        (state.flash_value.clone(), state.flash_seq)
    };
    let reduced = scope.motion_reduced();
    let node_key = scope.node_key();
    let weak = scope.weak_view();
    let error = name
        .as_deref()
        .and_then(|name| field_error(cx, &view, form.as_ref(), name, &status));

    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(theme.spacing.s)
        .w_full();
    for (idx, item) in items.iter().enumerate() {
        let value = item_selection_value(item);
        let label = item_display_label(item);
        let checked = selected.iter().any(|entry| entry == &value);
        let item_disabled = props::boolean(&item.props, "disabled") == Some(true);
        let icon_color = if item_disabled {
            theme.text.neutral_tertiary
        } else {
            theme.text.neutral_primary
        };
        let icon = item
            .props
            .get("icon")
            .and_then(|value| crate::components::icons::render_icon_value(value, px(14.0), icon_color));
        let state = state.clone();
        let weak = weak.clone();
        let writer = writer.clone();
        let value_for_click = value.clone();
        let mut chip = div()
            .id(SharedString::from(format!("chip-{node_key}-{idx}-{value}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.xs)
            .px(theme.spacing.s)
            .py(theme.spacing.xs)
            .rounded(theme.radius.m)
            .border_1()
            .border_color(if checked {
                theme.border.interactive_selected
            } else {
                theme.border.interactive
            })
            .bg(if checked {
                theme.surface.highlight_strong
            } else {
                theme.surface.foreground.opacity(0.0)
            })
            .text_size(theme.typography.size_md)
            .text_color(if item_disabled {
                theme.text.neutral_tertiary
            } else {
                theme.text.neutral_primary
            })
            .when_some(icon, |chip, icon| chip.child(icon))
            .child(SharedString::from(label));
        if enabled && !item_disabled {
            chip = chip.cursor_pointer().on_click(move |_event, _window, cx| {
                let mut next = state.read(cx).selected.clone();
                if multiple {
                    if let Some(position) = next.iter().position(|entry| entry == &value_for_click)
                    {
                        next.remove(position);
                    } else {
                        next.push(value_for_click.clone());
                    }
                } else {
                    next = vec![value_for_click.clone()];
                }
                state.update(cx, |state, cx| {
                    state.selected = next.clone();
                    state.flash_value = Some(value_for_click.clone());
                    state.flash_seq = state.flash_seq.wrapping_add(1);
                    cx.notify();
                });
                writer(selection_output(&next, !multiple), cx);
                let _ = weak.update(cx, |_view, cx| cx.notify());
            });
        }
        let flashed = flash_seq > 0 && flash_value.as_deref() == Some(value.as_str());
        row = row.child(if flashed {
            motion::settle(
                chip,
                SharedString::from(format!("chip-flash-{node_key}-{flash_seq}")),
                reduced,
            )
        } else {
            chip.into_any_element()
        });
    }
    let _ = window;

    let mut column = div().flex().flex_col().gap(theme.spacing.two_xs).w_full();
    column = column.child(row);
    if let Some(message) = error {
        column = column.child(error_row(&theme, &message));
    }
    motion::enter(column, scope)
}

fn render_option_cards(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let name = field_name_arc(text_value(&element.props, "name"));
    let items = group_items(element);
    let multiple = text_value(&element.props, "type").as_deref() == Some("multiple");
    let value_prop = element.props.get("value");
    let binding = value_prop.and_then(Value::as_binding).cloned();
    let rules = element
        .props
        .get("rules")
        .cloned()
        .unwrap_or_else(Value::empty_object);
    let form = scope.form_name();
    let view = scope.weak_view();
    let enabled = !scope.streaming();
    let status = scope.widget::<FieldStatus>(cx, |_| FieldStatus::default());
    let form_state = form
        .as_deref()
        .and_then(|name| form_state_entity(&view, name));
    let writer = make_field_writer(
        view.clone(),
        form.clone(),
        name.clone(),
        binding.clone(),
        rules,
        "option-cards",
        status.clone(),
        form_state,
        true,
    );
    let state = scope.widget::<GroupState>(cx, |_| GroupState::default());
    let initial = value_prop
        .filter(|value| value.as_binding().is_none())
        .and_then(value_text);
    state.update(cx, |state, _cx| {
        if !state.initialized {
            state.selected = initial_selection(element, initial.clone());
            if state.selected.is_empty() {
                if let Some(default) = element.props.get("defaultValue") {
                    state.selected = selected_from_value(default);
                }
            }
            if let Some(value) = binding
                .as_ref()
                .and_then(|binding| scope.state(&binding.target))
            {
                state.selected = selected_from_value(&value);
            }
            state.initialized = true;
        } else if binding.is_some() {
            if let Some(value) = binding
                .as_ref()
                .and_then(|binding| scope.state(&binding.target))
            {
                state.selected = selected_from_value(&value);
            }
        }
    });
    let selected = state.read(cx).selected.clone();
    let (flash_value, flash_seq) = {
        let state = state.read(cx);
        (state.flash_value.clone(), state.flash_seq)
    };
    let reduced = scope.motion_reduced();
    let node_key = scope.node_key();
    let weak = scope.weak_view();
    let error = name
        .as_deref()
        .and_then(|name| field_error(cx, &view, form.as_ref(), name, &status));

    let mut grid = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(theme.spacing.m)
        .w_full();
    for (idx, item) in items.into_iter().enumerate() {
        let value = item_selection_value(item);
        let title = text_value(&item.props, "title")
            .or_else(|| text_value(&item.props, "label"))
            .unwrap_or_default();
        let subtitle = text_value(&item.props, "subtitle");
        let checked = selected.iter().any(|entry| entry == &value);
        let item_disabled = props::boolean(&item.props, "disabled") == Some(true);
        let top_color = if item_disabled {
            theme.text.neutral_tertiary
        } else {
            theme.text.neutral_primary
        };
        let top_content = item.props.get("topContent").and_then(|top| {
            crate::components::icons::render_icon_value(top, px(20.0), top_color).or_else(|| {
                matches!(top, Value::Element(_))
                    .then(|| scope.render_child("option-top", idx, top, window, cx))
            })
        });
        let state = state.clone();
        let weak = weak.clone();
        let writer = writer.clone();
        let value_for_click = value.clone();
        let mut card = div()
            .id(SharedString::from(format!(
                "option-card-{node_key}-{idx}-{value}"
            )))
            .flex()
            .flex_col()
            .gap(theme.spacing.two_xs)
            .flex_1()
            .min_w(px(140.0))
            .p(theme.spacing.m)
            .rounded(theme.radius.l)
            .border_1()
            .border_color(if checked {
                theme.border.interactive_selected
            } else {
                theme.border.default
            })
            .bg(if checked {
                theme.surface.highlight_subtle
            } else {
                theme.surface.foreground
            })
            .when(item_disabled, |card| card.opacity(0.5))
            .when_some(top_content, |card, top| card.child(top))
            .child(
                text_preset(div(), &theme.typography.body_default_heavy())
                    .text_color(if item_disabled {
                        theme.text.neutral_tertiary
                    } else {
                        theme.text.neutral_primary
                    })
                    .child(SharedString::from(title)),
            )
            .when_some(subtitle, |card, subtitle| {
                card.child(
                    text_preset(div(), &theme.typography.body_sm())
                        .text_color(theme.text.neutral_secondary)
                        .child(SharedString::from(subtitle)),
                )
            });
        if enabled && !item_disabled {
            card = card.cursor_pointer().on_click(move |_event, _window, cx| {
                let mut next = state.read(cx).selected.clone();
                if multiple {
                    if let Some(position) = next.iter().position(|entry| entry == &value_for_click)
                    {
                        next.remove(position);
                    } else {
                        next.push(value_for_click.clone());
                    }
                } else {
                    next = vec![value_for_click.clone()];
                }
                state.update(cx, |state, cx| {
                    state.selected = next.clone();
                    state.flash_value = Some(value_for_click.clone());
                    state.flash_seq = state.flash_seq.wrapping_add(1);
                    cx.notify();
                });
                writer(selection_output(&next, !multiple), cx);
                let _ = weak.update(cx, |_view, cx| cx.notify());
            });
        }
        let flashed = flash_seq > 0 && flash_value.as_deref() == Some(value.as_str());
        grid = grid.child(if flashed {
            motion::settle(
                card,
                SharedString::from(format!("option-flash-{node_key}-{flash_seq}")),
                reduced,
            )
        } else {
            card.into_any_element()
        });
    }

    let mut column = div().flex().flex_col().gap(theme.spacing.two_xs).w_full();
    column = column.child(grid);
    if let Some(message) = error {
        column = column.child(error_row(&theme, &message));
    }
    motion::enter(column, scope)
}

// ---------------------------------------------------------------------------
// Slider
// ---------------------------------------------------------------------------

struct SliderState {
    focus_handle: FocusHandle,
    value: f64,
    dragging: bool,
    hovered: bool,
    bounds: Option<Bounds<Pixels>>,
    initialized: bool,
}

fn snap_slider_value(raw: f64, min: f64, max: f64, step: f64) -> f64 {
    let clamped = if raw.is_finite() {
        raw.clamp(min, max)
    } else {
        min
    };
    if !step.is_finite() || step <= 0.0 {
        return clamped;
    }
    let steps = ((clamped - min) / step).round();
    let snapped = min + steps * step;
    let rounded = (snapped * 1_000_000.0).round() / 1_000_000.0;
    rounded.clamp(min, max)
}

/// Upstream Slider exposes a `number[]` value; a single-thumb slider writes a
/// one-element array.
fn slider_binding_value(value: f64) -> Value {
    Value::array(vec![Value::Number(value)])
}

fn render_slider(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let name = field_name_arc(text_value(&element.props, "name"));
    let min = props::number(&element.props, "min").unwrap_or(0.0);
    let max = props::number(&element.props, "max").unwrap_or(100.0);
    let max = if max <= min { min + 1.0 } else { max };
    let step = props::number(&element.props, "step")
        .filter(|step| step.is_finite() && *step > 0.0)
        .unwrap_or(1.0);
    let discrete = text_value(&element.props, "variant").as_deref() == Some("discrete");
    let value_prop = element.props.get("value");
    let binding = value_prop.and_then(Value::as_binding).cloned();
    let initial = value_prop
        .filter(|value| value.as_binding().is_none())
        .and_then(first_number)
        .or_else(|| element.props.get("defaultValue").and_then(first_number));
    let rules = element
        .props
        .get("rules")
        .cloned()
        .unwrap_or_else(Value::empty_object);
    let form = scope.form_name();
    let view = scope.weak_view();
    let enabled = !scope.streaming() && props::boolean(&element.props, "disabled") != Some(true);
    let status = scope.widget::<FieldStatus>(cx, |_| FieldStatus::default());
    let form_state = form
        .as_deref()
        .and_then(|name| form_state_entity(&view, name));
    let writer = make_field_writer(
        view.clone(),
        form.clone(),
        name.clone(),
        binding.clone(),
        rules,
        "slider",
        status.clone(),
        form_state,
        true,
    );
    let state = scope.widget::<SliderState>(cx, |cx| SliderState {
        focus_handle: cx.focus_handle(),
        value: min,
        dragging: false,
        hovered: false,
        bounds: None,
        initialized: false,
    });
    state.update(cx, |state, _cx| {
        if !state.initialized {
            let from_binding = binding
                .as_ref()
                .and_then(|binding| scope.state(&binding.target))
                .and_then(|value| first_number(&value));
            let raw = from_binding.or(initial).unwrap_or(min).clamp(min, max);
            state.value = if discrete {
                snap_slider_value(raw, min, max, step)
            } else {
                raw
            };
            state.initialized = true;
        } else if binding.is_some() {
            let external = binding
                .as_ref()
                .and_then(|binding| scope.state(&binding.target))
                .and_then(|value| first_number(&value));
            if let Some(value) = external {
                state.value = if discrete {
                    snap_slider_value(value, min, max, step)
                } else {
                    value.clamp(min, max)
                };
            }
        }
    });

    let (value, dragging, hovered, focus_handle) = {
        let stored = state.read(cx);
        (
            stored.value,
            stored.dragging,
            stored.hovered,
            stored.focus_handle.clone(),
        )
    };
    let focused = focus_handle.is_focused(window);
    let error = name
        .as_deref()
        .and_then(|name| field_error(cx, &view, form.as_ref(), name, &status));
    let fraction = ((value - min) / (max - min)).clamp(0.0, 1.0) as f32;
    let weak = scope.weak_view();
    let label = text_value(&element.props, "label");
    let compact = text_value(&element.props, "variant").as_deref() == Some("compact");
    let track_height = if compact { px(16.0) } else { px(20.0) };
    let rail_height = if compact { px(6.0) } else { px(10.0) };
    let rail_top = px(5.0);
    let thumb_size = if compact { px(16.0) } else { px(20.0) };
    let thumb_half = if compact { px(-8.0) } else { px(-10.0) };

    let state_for_bounds = state.clone();
    let state_for_hover = state.clone();
    let state_for_down = state.clone();
    let state_for_keys = state.clone();
    let weak_for_hover = weak.clone();
    let weak_for_down = weak.clone();
    let weak_for_keys = weak.clone();
    let writer_for_down = writer.clone();
    let writer_for_keys = writer.clone();
    let focus_for_down = focus_handle.clone();

    let thumb_active = enabled && (dragging || hovered || focused);
    let thumb_shadow = if thumb_active {
        focus_ring_shadow(theme.interactive.accent_default.opacity(0.28))
    } else {
        theme.shadow.s.clone()
    };

    let mut track = div()
        .relative()
        .flex_1()
        .h(track_height)
        .min_w(px(80.0))
        .when(!enabled, |track| track.opacity(0.5))
        .on_children_prepainted(move |bounds, _window, cx| {
            let first = bounds.first().copied();
            state_for_bounds.update(cx, |state, _cx| {
                state.bounds = first;
            });
        })
        .id(SharedString::from(format!(
            "slider-track-{}",
            scope.node_key()
        )))
        .when(enabled || focused, |track| {
            track.track_focus(&focus_handle.clone().tab_stop(enabled))
        })
        .child(div().w_full().h(track_height))
        .child(
            div()
                .absolute()
                .left(px(0.0))
                .right(px(0.0))
                .top(rail_top)
                .h(rail_height)
                .rounded_full()
                .bg(theme.surface.sunk)
                .border_1()
                .border_color(theme.border.default),
        )
        .child(
            div()
                .absolute()
                .left(px(0.0))
                .top(rail_top)
                .w(gpui::relative(fraction))
                .h(rail_height)
                .rounded_full()
                .bg(if thumb_active {
                    theme.interactive.accent_hover
                } else {
                    theme.interactive.accent_default
                }),
        );

    if discrete && step.is_finite() && step > 0.0 {
        let tick_steps = ((max - min) / step).round() as usize;
        if (1..=20).contains(&tick_steps) {
            for ix in 0..=tick_steps {
                let tick_fraction = (ix as f32) / (tick_steps as f32);
                track = track.child(
                    div()
                        .absolute()
                        .left(gpui::relative(tick_fraction))
                        .top(rail_top + (rail_height - px(4.0)) * 0.5)
                        .ml(px(-2.0))
                        .w(px(4.0))
                        .h(px(4.0))
                        .rounded_full()
                        .bg(if tick_fraction <= fraction {
                            theme.text.accent_primary.opacity(0.7)
                        } else {
                            theme.text.neutral_tertiary.opacity(0.55)
                        }),
                );
            }
        }
    }

    track = track.child(
        div()
            .absolute()
            .left(gpui::relative(fraction))
            .top(px(0.0))
            .ml(thumb_half)
            .w(thumb_size)
            .h(thumb_size)
            .rounded_full()
            .bg(theme.surface.foreground)
            .border_1()
            .border_color(if thumb_active {
                theme.interactive.accent_default
            } else {
                theme.border.interactive
            })
            .shadow(thumb_shadow),
    );

    if enabled {
        let ring_color = theme.interactive.accent_default.opacity(0.28);
        track = track
            .cursor_pointer()
            .focus(move |style| style.rounded_full().shadow(focus_ring_shadow(ring_color)))
            .on_hover(move |is_hovered, _window, cx| {
                let changed = state_for_hover.update(cx, |state, cx| {
                    if state.hovered != *is_hovered {
                        state.hovered = *is_hovered;
                        cx.notify();
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    let _ = weak_for_hover.update(cx, |_view, cx| cx.notify());
                }
            })
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                focus_for_down.focus(window);
                let value = state_for_down.update(cx, |state, cx| {
                    state.dragging = true;
                    if let Some(bounds) = state.bounds {
                        let fraction = ((event.position.x - bounds.left()) / bounds.size.width)
                            .clamp(0.0, 1.0);
                        let raw = min + (max - min) * f64::from(fraction);
                        state.value = snap_slider_value(raw, min, max, step);
                    }
                    cx.notify();
                    state.value
                });
                writer_for_down(slider_binding_value(value), cx);
                let _ = weak_for_down.update(cx, |_view, cx| cx.notify());
            })
            .on_key_down(move |event, _window, cx| {
                let delta_step = if event.keystroke.modifiers.shift {
                    step * 10.0
                } else {
                    step
                };
                let current = state_for_keys.read(cx).value;
                let next = match event.keystroke.key.as_str() {
                    "left" | "down" => Some(snap_slider_value(current - delta_step, min, max, step)),
                    "right" | "up" => Some(snap_slider_value(current + delta_step, min, max, step)),
                    "pagedown" => Some(snap_slider_value(current - step * 10.0, min, max, step)),
                    "pageup" => Some(snap_slider_value(current + step * 10.0, min, max, step)),
                    "home" => Some(min),
                    "end" => Some(max),
                    _ => None,
                };
                if let Some(next) = next {
                    cx.stop_propagation();
                    state_for_keys.update(cx, |state, cx| {
                        state.value = next;
                        cx.notify();
                    });
                    writer_for_keys(slider_binding_value(next), cx);
                    let _ = weak_for_keys.update(cx, |_view, cx| cx.notify());
                }
            });

        if dragging {
            let state_for_global_move = state.clone();
            let state_for_global_up = state.clone();
            let weak_for_global_move = weak.clone();
            let weak_for_global_up = weak.clone();
            let writer_for_global_up = writer.clone();
            track = track.child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _cx| {
                        let state_move = state_for_global_move.clone();
                        let weak_move = weak_for_global_move.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            if !state_move.read(cx).dragging {
                                return;
                            }
                            state_move.update(cx, |state, cx| {
                                if let Some(bounds) = state.bounds {
                                    let fraction = ((event.position.x - bounds.left())
                                        / bounds.size.width)
                                        .clamp(0.0, 1.0);
                                    let raw = min + (max - min) * f64::from(fraction);
                                    state.value = snap_slider_value(raw, min, max, step);
                                    cx.notify();
                                }
                            });
                            let _ = weak_move.update(cx, |_view, cx| cx.notify());
                        });

                        let state_up = state_for_global_up.clone();
                        let weak_up = weak_for_global_up.clone();
                        let writer_up = writer_for_global_up.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
                            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                                return;
                            }
                            if !state_up.read(cx).dragging {
                                return;
                            }
                            let value = state_up.update(cx, |state, cx| {
                                state.dragging = false;
                                cx.notify();
                                state.value
                            });
                            writer_up(slider_binding_value(value), cx);
                            let _ = weak_up.update(cx, |_view, cx| cx.notify());
                        });
                    },
                )
                .absolute()
                .size(px(0.0)),
            );
        }
    }

    let mut readout = text_preset(div(), &theme.typography.numbers_sm())
        .text_color(theme.text.neutral_primary)
        .child(SharedString::from(openui_gpui::core::js::number_to_string(
            value,
        )));
    readout = readout.min_w(px(32.0));

    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.m)
        .w_full();
    if let Some(label) = label.filter(|label| !label.is_empty()) {
        row = row.child(
            text_preset(div(), &theme.typography.label_sm())
                .text_color(theme.text.neutral_secondary)
                .min_w(px(64.0))
                .child(SharedString::from(label)),
        );
    }
    row = row.child(track).child(readout);

    let mut column = div().flex().flex_col().gap(theme.spacing.two_xs).w_full();
    column = column.child(row);
    if let Some(message) = error {
        column = column.child(error_row(&theme, &message));
    }
    motion::enter(column, scope)
}

// ---------------------------------------------------------------------------
// Passive item renderers
// ---------------------------------------------------------------------------

fn render_passive_item(
    _element: &ElementNode,
    _scope: &mut RenderScope<'_>,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    div().into_any_element()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use openui_gpui::{ActionStep, ElementNode, PropMap, Value};

    use super::{
        FieldDef, collect_defs, continue_plan, next_boundary, previous_boundary,
        selected_from_value, slider_binding_value,
    };

    fn props(entries: Vec<(&str, Value)>) -> PropMap {
        entries
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect()
    }

    fn element(type_name: &str, entries: Vec<(&str, Value)>) -> Value {
        Value::Element(Arc::new(ElementNode::new(type_name, props(entries))))
    }

    #[test]
    fn continue_plan_is_one_step_to_assistant() {
        let plan = continue_plan("Show details");
        assert_eq!(plan.steps.len(), 1);
        match &plan.steps[0] {
            ActionStep::ContinueConversation { message, context } => {
                assert_eq!(message.as_str(), Some("Show details"));
                assert!(context.is_none());
            }
            other => panic!("unexpected step: {other:?}"),
        }
    }

    #[test]
    fn empty_or_blank_action_plan_falls_back_to_button_label() {
        let empty = Arc::new(openui_gpui::ActionPlan { steps: Vec::new() });
        let resolved = super::plan_or_continue(Some(empty), "View Tasks");
        assert_eq!(resolved.steps.len(), 1);
        assert!(matches!(
            &resolved.steps[0],
            ActionStep::ContinueConversation { message, .. } if message.as_str() == Some("View Tasks")
        ));

        let blank = Arc::new(openui_gpui::ActionPlan {
            steps: vec![ActionStep::ContinueConversation {
                message: Value::string("   "),
                context: None,
            }],
        });
        let resolved_blank = super::plan_or_continue(Some(blank), "Check Info");
        assert!(matches!(
            &resolved_blank.steps[0],
            ActionStep::ContinueConversation { message, .. } if message.as_str() == Some("Check Info")
        ));
    }

    #[test]
    fn form_fields_are_collected_with_rules_and_initial_values() {
        let rules = Value::object(
            [("required".to_owned(), Value::Bool(true))]
                .into_iter()
                .collect(),
        );
        let input = element(
            "Input",
            vec![
                ("name", Value::string("email")),
                ("placeholder", Value::string("you@example.com")),
                ("rules", rules.clone()),
                ("value", Value::string("a@b.co")),
            ],
        );
        let select = element(
            "Select",
            vec![
                ("name", Value::string("plan")),
                ("rules", rules),
                ("value", Value::string("pro")),
            ],
        );
        let field1 = element(
            "FormControl",
            vec![("label", Value::string("Email")), ("input", input)],
        );
        let field2 = element(
            "FormControl",
            vec![("label", Value::string("Plan")), ("input", select)],
        );

        let mut defs = Vec::<FieldDef>::new();
        collect_defs(&[field1, field2], &mut defs);
        assert_eq!(defs.len(), 2);
        assert_eq!(defs[0].name, "email");
        assert_eq!(defs[0].component_type.as_ref(), "input");
        assert_eq!(defs[0].initial.as_str(), Some("a@b.co"));
        assert_eq!(defs[1].name, "plan");
        assert_eq!(defs[1].component_type.as_ref(), "select");
        assert_eq!(defs[1].initial.as_str(), Some("pro"));
        assert!(defs[0].rules.as_object().is_some());
    }

    #[test]
    fn slider_seeds_default_value_and_writes_a_number_array() {
        let slider = element(
            "Slider",
            vec![
                ("name", Value::string("budget")),
                ("variant", Value::string("continuous")),
                ("min", Value::Number(0.0)),
                ("max", Value::Number(100.0)),
                ("defaultValue", Value::array(vec![Value::Number(40.0)])),
            ],
        );

        let mut defs = Vec::<FieldDef>::new();
        collect_defs(&[slider], &mut defs);
        assert_eq!(defs.len(), 1);
        assert_eq!(
            defs[0].initial,
            Value::array(vec![Value::Number(40.0)]),
            "the form seeds Slider from defaultValue as number[]"
        );
        assert_eq!(
            slider_binding_value(41.0),
            Value::array(vec![Value::Number(41.0)]),
            "the binding receives number[]"
        );
    }

    #[test]
    fn text_measurement_boundaries_are_char_safe() {
        assert_eq!(previous_boundary("abc", 0), 0);
        assert_eq!(previous_boundary("abc", 2), 1);
        assert_eq!(next_boundary("abc", 0), 1);
        assert_eq!(next_boundary("abc", 3), 3);
        assert_eq!(previous_boundary("éx", 2), 0);
        assert_eq!(next_boundary("éx", 0), 2);
    }

    #[test]
    fn form_registry_blocks_empty_required_and_builds_the_event_payload() {
        use openui_gpui::core::runtime::Runtime;

        let library = crate::library::default_library().expect("library");
        let mut runtime = Runtime::new(std::sync::Arc::clone(library.library()));
        let rules = Value::object(
            [("required".to_owned(), Value::Bool(true))]
                .into_iter()
                .collect(),
        );
        runtime.register_field(Some("checkout"), "email", rules);
        runtime.set_field(Some("checkout"), "email", Value::string(""), "input");
        assert!(
            !runtime.validate_form(Some("checkout")).is_empty(),
            "empty required field must block submit"
        );

        runtime.set_field(
            Some("checkout"),
            "email",
            Value::string("ada@example.com"),
            "input",
        );
        assert!(runtime.validate_form(Some("checkout")).is_empty());

        let payload = runtime.form_payload(Some("checkout"));
        let form = payload
            .get("checkout")
            .and_then(Value::as_object)
            .expect("form payload object");
        let field = form
            .get("email")
            .and_then(Value::as_object)
            .expect("field payload object");
        assert_eq!(
            field.get("value").and_then(Value::as_str),
            Some("ada@example.com")
        );
        assert_eq!(
            field.get("componentType").and_then(Value::as_str),
            Some("input")
        );
    }

    #[test]
    fn selection_values_accept_strings_arrays_and_boolean_maps() {
        assert_eq!(
            selected_from_value(&Value::string("a")),
            vec!["a".to_owned()]
        );
        assert_eq!(
            selected_from_value(&Value::array(vec![Value::string("a"), Value::string("b")])),
            vec!["a".to_owned(), "b".to_owned()]
        );
        let map = Value::object(
            [
                ("a".to_owned(), Value::Bool(true)),
                ("b".to_owned(), Value::Bool(false)),
            ]
            .into_iter()
            .collect(),
        );
        assert_eq!(selected_from_value(&map), vec!["a".to_owned()]);
    }

    #[test]
    fn nested_form_fields_do_not_leak_into_outer_form() {
        let outer_input = element("Input", vec![("name", Value::string("outer_email"))]);
        let inner_input = element("Input", vec![("name", Value::string("inner_note"))]);
        let inner_form = element(
            "Form",
            vec![
                ("name", Value::string("inner")),
                ("fields", Value::array(vec![inner_input])),
            ],
        );
        let mut defs = Vec::<FieldDef>::new();
        collect_defs(&[outer_input, inner_form], &mut defs);
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "outer_email");
    }

    #[test]
    fn word_line_and_vertical_navigation_helpers_are_char_safe() {
        let text = "hello world\nfoo bar\nbaz";
        assert_eq!(super::previous_word_boundary(text, 11), 6);
        assert_eq!(super::previous_word_boundary(text, 6), 0);
        assert_eq!(super::next_word_boundary(text, 0), 5);
        assert_eq!(super::next_word_boundary(text, 5), 11);
        assert_eq!(super::line_start_for_offset(text, 15), 12);
        assert_eq!(super::line_end_for_offset(text, 15), 19);
        // From column 2 of line 1 ("foo bar", offset 14 -> 'o'), move up to line 0 col 2 ('l')
        assert_eq!(super::vertical_offset(text, 14, -1), 2);
        // Move down to line 2 col 2 ('z', offset 22)
        assert_eq!(super::vertical_offset(text, 14, 1), 22);
    }

    #[test]
    fn word_range_horizontal_scroll_and_slider_snap_work() {
        assert_eq!(super::word_range_at("hello world", 2), 0..5);
        assert_eq!(super::word_range_at("hello world", 6), 6..11);
        assert_eq!(super::word_range_at("hello world", 5), 5..6);
        assert_eq!(super::word_range_at("", 0), 0..0);

        assert_eq!(
            super::horizontal_scroll(gpui::px(0.0), gpui::px(120.0), gpui::px(100.0)),
            gpui::px(24.0)
        );
        assert_eq!(
            super::horizontal_scroll(gpui::px(40.0), gpui::px(10.0), gpui::px(100.0)),
            gpui::px(10.0)
        );

        assert_eq!(super::snap_slider_value(13.0, 0.0, 100.0, 5.0), 15.0);
        assert_eq!(super::snap_slider_value(150.0, 0.0, 100.0, 5.0), 100.0);
        assert_eq!(super::snap_slider_value(-10.0, 0.0, 100.0, 5.0), 0.0);
    }
}
