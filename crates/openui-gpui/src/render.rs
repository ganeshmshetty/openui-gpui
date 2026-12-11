//! Path-keyed render scopes and retained child widgets.
//!
//! Streaming produces a fresh [`ElementNode`] tree on every chunk. Recreating
//! stateful GPUI entities (text inputs, tabs, scroll handles) on each chunk
//! would drop focus, cursor position, and local scroll offset. The runtime
//! therefore assigns every rendered node a deterministic [`NodePath`] keyed by
//! `(component id or type, prop name, index, type name)` and keeps child
//! entities in a [`WidgetStore`] keyed by that path.
//!
//! [`RenderScope`] is handed to every component renderer. It exposes the
//! current path, the nearest `Form` name, the page state, retained widgets, and
//! helpers that render nested values through the library with correctly keyed
//! child scopes.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, WeakEntity, Window, div};

use openui_gpui_core::error::{OpenUiError, OpenUiErrorCode, OpenUiErrorSource};
use openui_gpui_core::js;
use openui_gpui_core::runtime::{ActionContext, FieldValue, FormRegistry, QueryStateView, Runtime};
use openui_gpui_core::types::{ActionPlan, ElementNode, PropMap, Value};

use crate::library::OpenUiLibrary;
use crate::motion::{EnterTracker, MotionPreference};
use crate::view::OpenUiView;

/// A diagnostic recorded while rendering a component.
///
/// Decode failures and renderer panics never escape into the UI: the runtime
/// records a render error, draws an empty (or fallback) element, and carries
/// on. Host apps can surface these from
/// [`OpenUiView::render_errors`](crate::OpenUiView::render_errors).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderError {
    /// The component that failed to render.
    pub component: String,
    /// The stable node key, useful for highlighting the node in an inspector.
    pub path: String,
    /// The decoded failure message.
    pub message: String,
}

impl RenderError {
    /// Creates a render error.
    pub fn new(
        component: impl Into<String>,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            component: component.into(),
            path: path.into(),
            message: message.into(),
        }
    }

    /// Converts the error to the core diagnostic shape (`render-error`).
    pub fn to_diagnostic(&self) -> OpenUiError {
        OpenUiError::new(
            OpenUiErrorSource::Runtime,
            OpenUiErrorCode::RenderError,
            self.message.clone(),
        )
        .with_component(self.component.clone())
        .with_path(self.path.clone())
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} ({}): {}",
            self.component, self.path, self.message
        )
    }
}

/// One segment of a stable node path.
///
/// `prop` is the prop name that owns the child (a dotted path for components
/// nested in plain objects), `index` is the array index when the child came
/// from an array, and `type_name` is the component name (or value type).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PathSegment {
    /// The prop name (or the component id for the root segment).
    pub prop: Arc<str>,
    /// The array index, when the child came from an array.
    pub index: Option<usize>,
    /// The component or value type name.
    pub type_name: Arc<str>,
}

impl PathSegment {
    /// Creates a segment.
    pub fn new(
        prop: impl Into<Arc<str>>,
        index: Option<usize>,
        type_name: impl Into<Arc<str>>,
    ) -> Self {
        Self {
            prop: prop.into(),
            index,
            type_name: type_name.into(),
        }
    }

    /// The stable text form of this segment.
    pub fn key_fragment(&self) -> String {
        match self.index {
            Some(index) => format!("{}.{}.{}", self.prop, index, self.type_name),
            None => format!("{}.{}", self.prop, self.type_name),
        }
    }
}

/// A deterministic key for one rendered node.
///
/// The root segment is keyed by the element's `component_id` (falling back to
/// its type name). Children append `(prop, index, type)` segments, so the path
/// is stable across re-parses that keep the same structure.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodePath {
    segments: Arc<[PathSegment]>,
}

impl NodePath {
    /// The path for a materialized root element.
    pub fn root(element: &ElementNode) -> Self {
        let prop = element
            .component_id
            .clone()
            .unwrap_or_else(|| element.type_name.clone());
        Self {
            segments: Arc::from([PathSegment::new(prop, None, element.type_name.clone())]),
        }
    }

    /// A path containing one segment.
    pub fn from_segment(segment: PathSegment) -> Self {
        Self {
            segments: Arc::from([segment]),
        }
    }

    /// Appends a child segment.
    pub fn child(&self, segment: PathSegment) -> Self {
        let mut segments = Vec::with_capacity(self.segments.len() + 1);
        segments.extend(self.segments.iter().cloned());
        segments.push(segment);
        Self {
            segments: Arc::from(segments),
        }
    }

    /// The path segments, outermost first.
    pub fn segments(&self) -> &[PathSegment] {
        &self.segments
    }

    /// The stable string key. Slash-separated segments, for example
    /// `root.Stack/children.0.Card/children.1.Text`.
    pub fn key(&self) -> String {
        let mut output = String::new();
        for (index, segment) in self.segments.iter().enumerate() {
            if index > 0 {
                output.push('/');
            }
            output.push_str(&segment.key_fragment());
        }
        output
    }
}

impl fmt::Display for NodePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.key())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct WidgetSlot {
    path: NodePath,
    type_id: TypeId,
}

/// Retained child entities, keyed by [`NodePath`] and concrete entity type.
///
/// Stateful UI components (text inputs, tabs, accordions) call
/// [`RenderScope::widget`] each frame. The first call builds the entity; every
/// later call with the same path and type reuses it, preserving focus, cursor,
/// selection, and local UI state across streamed chunks and `$state` edits.
#[derive(Default)]
pub struct WidgetStore {
    slots: HashMap<WidgetSlot, Box<dyn Any>>,
    visited: HashSet<WidgetSlot>,
    tracking_frame: bool,
}

impl WidgetStore {
    /// Creates an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks the start of a render pass for unvisited-slot pruning.
    pub fn begin_frame(&mut self) {
        self.visited.clear();
        self.tracking_frame = true;
    }

    /// Drops any retained entities that were not accessed during the current
    /// render pass.
    pub fn end_frame(&mut self) {
        if self.tracking_frame {
            let visited = &self.visited;
            self.slots.retain(|slot, _| visited.contains(slot));
            self.visited.clear();
            self.tracking_frame = false;
        }
    }

    /// Returns the retained entity for `path`, creating it on first use.
    pub fn widget<T: 'static>(
        &mut self,
        path: NodePath,
        cx: &mut App,
        init: impl FnOnce(&mut Context<'_, T>) -> T,
    ) -> Entity<T> {
        let slot = WidgetSlot {
            path: path.clone(),
            type_id: TypeId::of::<T>(),
        };
        if self.tracking_frame {
            self.visited.insert(slot.clone());
        }
        if let Some(entity) = self
            .slots
            .get(&slot)
            .and_then(|any| any.downcast_ref::<Entity<T>>())
        {
            return entity.clone();
        }
        let entity = cx.new(init);
        self.slots.insert(slot, Box::new(entity.clone()));
        entity
    }

    /// Returns a retained entity when one exists for `path`.
    pub fn get<T: 'static>(&self, path: &NodePath) -> Option<Entity<T>> {
        let slot = WidgetSlot {
            path: path.clone(),
            type_id: TypeId::of::<T>(),
        };
        self.slots
            .get(&slot)
            .and_then(|any| any.downcast_ref::<Entity<T>>())
            .cloned()
    }

    /// Whether an entity of type `T` exists for `path`.
    pub fn contains<T: 'static>(&self, path: &NodePath) -> bool {
        self.get::<T>(path).is_some()
    }

    /// Removes and returns a retained entity.
    pub fn remove<T: 'static>(&mut self, path: &NodePath) -> Option<Entity<T>> {
        let slot = WidgetSlot {
            path: path.clone(),
            type_id: TypeId::of::<T>(),
        };
        self.visited.remove(&slot);
        let any = self.slots.remove(&slot)?;
        any.downcast::<Entity<T>>().ok().map(|entity| *entity)
    }

    /// Drops every retained entity. Call this when a new message replaces the
    /// old one; a re-parse of the same message keeps its widgets.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.visited.clear();
        self.tracking_frame = false;
    }

    /// The number of retained entities.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

/// A form operation queued while rendering.
///
/// Inputs and pickers call [`RenderScope::ensure_field`] and
/// [`RenderScope::register_field`] each frame. The view drains the queue after
/// the render pass and applies it to the core [`FormRegistry`], so fields on
/// inactive tabs still exist and validate on submit even if they never received
/// a focus or edit event.
#[derive(Clone, Debug)]
pub(crate) enum PendingFormOp {
    Register {
        form: Option<Arc<str>>,
        field: Arc<str>,
        rules: Value,
    },
    Ensure {
        form: Option<Arc<str>>,
        field: Arc<str>,
        value: Value,
        component_type: Arc<str>,
    },
}

/// The per-node context passed to component renderers.
///
/// A renderer may read [`RenderScope::path`], [`RenderScope::form_name`],
/// [`RenderScope::state`], inspect form fields with [`RenderScope::field`],
/// retain entities with [`RenderScope::widget`], and render nested values with
/// [`RenderScope::render_value`], [`RenderScope::render_child`], and
/// [`RenderScope::render_children`]. All nested rendering goes back through the
/// library, so children get their own stable key segments.
pub struct RenderScope<'a> {
    library: &'a OpenUiLibrary,
    store: &'a mut WidgetStore,
    runtime: &'a Runtime,
    forms: &'a FormRegistry,
    path: NodePath,
    pub(crate) form_name: Option<Arc<str>>,
    streaming: bool,
    motion: MotionPreference,
    enter: Rc<RefCell<EnterTracker>>,
    state: &'a PropMap,
    view: WeakEntity<OpenUiView>,
    errors: Rc<RefCell<Vec<RenderError>>>,
    pending_fields: Rc<RefCell<Vec<PendingFormOp>>>,
}

impl<'a> RenderScope<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn root(
        library: &'a OpenUiLibrary,
        store: &'a mut WidgetStore,
        runtime: &'a Runtime,
        path: NodePath,
        view: WeakEntity<OpenUiView>,
        streaming: bool,
        motion: MotionPreference,
        enter: Rc<RefCell<EnterTracker>>,
        state: &'a PropMap,
        errors: Rc<RefCell<Vec<RenderError>>>,
        pending_fields: Rc<RefCell<Vec<PendingFormOp>>>,
    ) -> Self {
        Self {
            library,
            store,
            runtime,
            forms: runtime.forms(),
            path,
            form_name: None,
            streaming,
            motion,
            enter,
            state,
            view,
            errors,
            pending_fields,
        }
    }

    /// The stable path of the node currently being rendered.
    pub fn path(&self) -> &NodePath {
        &self.path
    }

    /// The stable string key of the node currently being rendered.
    pub fn node_key(&self) -> String {
        self.path.key()
    }

    /// The nearest enclosing `Form` name, when inside a form.
    pub fn form_name(&self) -> Option<Arc<str>> {
        self.form_name.clone()
    }

    /// Whether the message is still streaming. Interactive controls should
    /// render disabled while this is `true`.
    pub fn streaming(&self) -> bool {
        self.streaming
    }

    /// Whether interactive controls should accept input (`!streaming`).
    pub fn is_interactive(&self) -> bool {
        !self.streaming
    }

    /// The host's motion preference for this message.
    pub fn motion(&self) -> MotionPreference {
        self.motion
    }

    /// Whether decorative motion should be suppressed.
    pub fn motion_reduced(&self) -> bool {
        self.motion.is_reduced()
    }

    /// Records/continues a statement enter, returning its stagger delay.
    ///
    /// Used by [`crate::motion::enter`]; component renderers should call that
    /// helper instead of reading this directly.
    pub(crate) fn begin_enter(&self, key: &str, index: usize) -> Option<std::time::Duration> {
        self.enter
            .borrow_mut()
            .delay_for(key, index, std::time::Instant::now())
    }

    /// The library rendering this tree.
    pub fn library(&self) -> &'a OpenUiLibrary {
        self.library
    }

    /// The view that owns this render, for event handlers.
    pub fn weak_view(&self) -> WeakEntity<OpenUiView> {
        self.view.clone()
    }

    /// The ordered page state snapshot (`$name` values keyed with `$`).
    pub fn state_map(&self) -> &'a PropMap {
        self.state
    }

    /// Reads a `$name` page value. Accepts the name with or without `$`.
    pub fn state(&self, name: &str) -> Option<Value> {
        if let Some(value) = self.state.get(name) {
            return Some(value.clone());
        }
        let alternative = name
            .strip_prefix('$')
            .map_or_else(|| format!("${name}"), |stripped| stripped.to_owned());
        self.state.get(alternative.as_str()).cloned()
    }

    /// The observable state of a query statement (`loading`, `refetching`, `errors`, `can_retry`).
    pub fn query_state(&self, query_id: &str) -> QueryStateView {
        self.runtime.query_state(Arc::from(query_id))
    }

    /// Whether any query in this message is currently loading or refetching.
    pub fn any_query_loading(&self) -> bool {
        self.runtime.any_query_loading()
    }

    /// Builds an [`ActionContext`] for a component inside this scope, carrying
    /// the nearest form name.
    pub fn action_context(&self, component_type: impl Into<Arc<str>>) -> ActionContext {
        ActionContext {
            form_name: self.form_name.clone(),
            component_type: Some(component_type.into()),
        }
    }

    /// Reads a registered field in an explicit form scope (or the page).
    pub fn field(&self, form: Option<&str>, field: &str) -> Option<FieldValue> {
        self.forms.field(form, field).cloned()
    }

    /// Reads a field in the nearest form scope.
    pub fn current_field(&self, field: &str) -> Option<FieldValue> {
        self.forms.field(self.form_name.as_deref(), field).cloned()
    }

    /// The current value of a field in the nearest form scope.
    pub fn field_value(&self, field: &str) -> Option<Value> {
        self.current_field(field).map(|entry| entry.value)
    }

    /// The first validation error for a field in the nearest form scope.
    pub fn field_error(&self, field: &str) -> Option<String> {
        self.forms.validate_field(self.form_name.as_deref(), field)
    }

    /// Validates a field in the nearest form scope.
    pub fn validate_field(&self, field: &str) -> Option<String> {
        self.field_error(field)
    }

    /// Every validation error in the nearest form scope.
    pub fn form_errors(&self) -> Vec<(String, String)> {
        self.forms.validate_form(self.form_name.as_deref())
    }

    /// Queues validation rules for a field in the nearest form scope.
    ///
    /// The view applies queued registrations after the render pass, so fields
    /// on inactive tabs still validate on submit.
    pub fn register_field(&self, field: &str, rules: Value) {
        self.register_field_for(self.form_name.clone(), field, rules);
    }

    /// Queues validation rules for a field in an explicit form scope.
    pub fn register_field_for(&self, form: Option<Arc<str>>, field: &str, rules: Value) {
        self.pending_fields
            .borrow_mut()
            .push(PendingFormOp::Register {
                form,
                field: field.into(),
                rules,
            });
    }

    /// Ensures a field exists in the nearest form scope with an initial value.
    ///
    /// Existing values (including restored and user-edited ones) are never
    /// overwritten, so this is safe to call on every frame.
    pub fn ensure_field(&self, field: &str, value: Value, component_type: &str) {
        self.ensure_field_for(self.form_name.clone(), field, value, component_type);
    }

    /// Ensures a field exists in an explicit form scope.
    pub fn ensure_field_for(
        &self,
        form: Option<Arc<str>>,
        field: &str,
        value: Value,
        component_type: &str,
    ) {
        self.pending_fields
            .borrow_mut()
            .push(PendingFormOp::Ensure {
                form,
                field: field.into(),
                value,
                component_type: component_type.into(),
            });
    }

    /// Returns the retained entity for this node, creating it on first use.
    ///
    /// The key is `(path, T)`, so a component that needs two entities of the
    /// same type should give one of them its own child path.
    pub fn widget<T: 'static>(
        &mut self,
        cx: &mut App,
        init: impl FnOnce(&mut Context<'_, T>) -> T,
    ) -> Entity<T> {
        self.store.widget(self.path.clone(), cx, init)
    }

    /// Dispatches an action plan on the owning view.
    ///
    /// The plan runs on the next foreground turn, never inside the current
    /// render or event handler, which keeps entity leases safe.
    pub fn dispatch(&self, plan: &ActionPlan, context: ActionContext, cx: &mut App) {
        let weak = self.view.clone();
        let plan = plan.clone();
        cx.spawn(async move |cx| {
            weak.update(cx, |view, cx| view.dispatch_action(&plan, context, cx))
                .ok();
        })
        .detach();
    }

    /// Dispatches a shared action plan (as stored in a prop value).
    pub fn dispatch_plan(&self, plan: &Arc<ActionPlan>, context: ActionContext, cx: &mut App) {
        self.dispatch(plan.as_ref(), context, cx);
    }

    /// Creates a child scope for a segment.
    pub fn child(&mut self, segment: PathSegment) -> RenderScope<'_> {
        RenderScope {
            library: self.library,
            store: &mut *self.store,
            runtime: self.runtime,
            forms: self.forms,
            path: self.path.child(segment),
            form_name: self.form_name.clone(),
            streaming: self.streaming,
            motion: self.motion,
            enter: Rc::clone(&self.enter),
            state: self.state,
            view: self.view.clone(),
            errors: Rc::clone(&self.errors),
            pending_fields: Rc::clone(&self.pending_fields),
        }
    }

    /// Renders a value that lives under `prop`.
    ///
    /// Elements render through the library with a fresh child segment; arrays
    /// render as a vertical column of indexed children; strings, numbers, and
    /// booleans render as plain text; `null` and `undefined` render nothing.
    pub fn render_value(
        &mut self,
        prop: &str,
        value: &Value,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if let Value::Array(items) = value {
            let mut children = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                children.push(self.render_child(prop, index, item, window, cx));
            }
            return div()
                .flex()
                .flex_col()
                .gap_1()
                .children(children)
                .into_any_element();
        }
        let segment = PathSegment::new(prop, None, value_type_name(value));
        let mut child = self.child(segment);
        child.render_here(value, window, cx)
    }

    /// Renders one array item under `prop` at `index`.
    pub fn render_child(
        &mut self,
        prop: &str,
        index: usize,
        value: &Value,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let segment = PathSegment::new(prop, Some(index), value_type_name(value));
        let mut child = self.child(segment);
        child.render_here(value, window, cx)
    }

    /// Renders every item of an array prop under indexed child scopes.
    pub fn render_children(
        &mut self,
        prop: &str,
        values: &[Value],
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let mut children = Vec::with_capacity(values.len());
        for (index, value) in values.iter().enumerate() {
            children.push(self.render_child(prop, index, value, window, cx));
        }
        children
    }

    /// Renders an element under a prop path. Use a dotted path (for example
    /// `"footer.button"`) for components nested inside plain object props.
    pub fn render_element(
        &mut self,
        prop: &str,
        index: Option<usize>,
        element: &Arc<ElementNode>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let segment = PathSegment::new(prop, index, element.type_name.clone());
        let mut child = self.child(segment);
        let library = child.library;
        library.render(element.as_ref(), &mut child, window, cx)
    }

    /// Alias for [`RenderScope::render_value`] with a dotted prop path, for
    /// components nested inside plain object or `any` props.
    pub fn render_nested(
        &mut self,
        prop_path: &str,
        value: &Value,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.render_value(prop_path, value, window, cx)
    }

    /// Records a component render failure. The runtime renders an empty element
    /// in its place and exposes the error from the owning view.
    pub fn record_render_error(&self, component: &str, message: impl Into<String>) {
        self.errors
            .borrow_mut()
            .push(RenderError::new(component, self.path.key(), message));
    }

    /// The render errors recorded so far this frame (for diagnostics views).
    pub fn render_errors(&self) -> Vec<RenderError> {
        self.errors.borrow().clone()
    }

    fn render_here(&mut self, value: &Value, window: &mut Window, cx: &mut App) -> AnyElement {
        match value {
            Value::Element(element) => {
                let library = self.library;
                library.render(element.as_ref(), self, window, cx)
            }
            Value::Array(items) => {
                let mut children = Vec::with_capacity(items.len());
                for (index, item) in items.iter().enumerate() {
                    children.push(self.render_child("items", index, item, window, cx));
                }
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(children)
                    .into_any_element()
            }
            Value::Null | Value::Undefined => div().into_any_element(),
            Value::Object(_) => div().into_any_element(),
            Value::Plan(plan) => div()
                .text_xs()
                .text_color(gpui::rgb(0x8a8a8a))
                .child(format!("action ({} steps)", plan.steps.len()))
                .into_any_element(),
            Value::Binding(binding) => div()
                .text_xs()
                .text_color(gpui::rgb(0x8a8a8a))
                .child(binding.target.to_string())
                .into_any_element(),
            Value::Expression(_) => div().into_any_element(),
            other => text_element(other),
        }
    }
}

fn value_type_name(value: &Value) -> Arc<str> {
    match value {
        Value::Element(element) => element.type_name.clone(),
        Value::Undefined => Arc::from("undefined"),
        Value::Null => Arc::from("null"),
        Value::Bool(_) => Arc::from("bool"),
        Value::Number(_) => Arc::from("number"),
        Value::String(_) => Arc::from("string"),
        Value::Array(_) => Arc::from("array"),
        Value::Object(_) => Arc::from("object"),
        Value::Plan(_) => Arc::from("plan"),
        Value::Binding(_) => Arc::from("binding"),
        Value::Expression(_) => Arc::from("expression"),
    }
}

fn text_element(value: &Value) -> AnyElement {
    match value {
        Value::String(text) => div().child(text.to_string()).into_any_element(),
        Value::Number(number) => div()
            .child(js::number_to_string(*number))
            .into_any_element(),
        Value::Bool(flag) => div().child(flag.to_string()).into_any_element(),
        other => {
            let json = other.to_json().to_json_string();
            let text: String = if json.len() > 2_000 {
                json.chars().take(2_000).collect()
            } else {
                json
            };
            div()
                .text_xs()
                .text_color(gpui::rgb(0x8a8a8a))
                .child(text)
                .into_any_element()
        }
    }
}
