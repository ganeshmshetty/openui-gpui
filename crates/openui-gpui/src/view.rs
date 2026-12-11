//! `OpenUiView`: the GPUI entity that owns one OpenUI message.
//!
//! The view wraps the headless [`Runtime`], materializes its tree through the
//! [`OpenUiLibrary`] renderer map inside a vertically scrollable container, and
//! maps runtime [`Effect`]s onto GPUI's executor:
//!
//! - `Fetch` / `RunMutation` call the host [`ToolProvider`] on `cx.spawn` and
//!   deliver results back into the runtime.
//! - `Wake` schedules a `background_executor().timer` before calling
//!   [`Runtime::wake`]. Polling queries are host-driven and intentionally keep
//!   the executor busy; do not `run_until_parked` in tests that poll.
//! - `Event` invokes the host callback; `Redraw` notifies the view.
//!
//! All state-changing entry points route through one update path, so effects
//! are pumped exactly once per turn and no re-entrancy loop can form.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Context, FocusHandle, Focusable, Render,
    ScrollHandle, SharedString, Task, WeakEntity, Window, div, px,
};

use openui_gpui_core::error::OpenUiError;
use openui_gpui_core::parse::ParseResult;
use openui_gpui_core::runtime::{
    ActionContext, Effect, MutationId, OpenUiEvent, QueryId, Runtime, ToolError, Update,
};
use openui_gpui_core::types::{ActionPlan, Binding, ElementNode, PropMap, Value};

use crate::library::OpenUiLibrary;
use crate::motion::{EnterTracker, MotionPreference, ease_in_out_cubic, motion_preference};
use crate::render::{NodePath, PendingFormOp, RenderError, RenderScope, WidgetStore};
use crate::state::OpenUiState;

/// Host callback for runtime events (`continue_conversation`, `open_url`, and
/// custom actions). The callback runs on the main thread and may schedule work
/// through [`App::spawn`](gpui::App::spawn).
pub type OpenUiEventCallback = Arc<dyn Fn(&OpenUiEvent, &mut App) + 'static>;

/// Host callback for the view's published diagnostics.
///
/// The callback receives the full current error list after a runtime update:
/// once when errors appear, and once with an empty slice when they resolve.
/// Consecutive identical lists are not re-emitted. It runs on the main thread
/// and may schedule work through [`App::spawn`](gpui::App::spawn).
pub type OpenUiErrorCallback = Arc<dyn Fn(&[OpenUiError], &mut App) + 'static>;

/// Host callback for the raw (unevaluated) parse result.
///
/// The callback receives `None` before a message is loaded and the current
/// [`ParseResult`] after each source or parse change. It runs on the main
/// thread and may schedule work through [`App::spawn`](gpui::App::spawn).
pub type OpenUiParseResultCallback = Arc<dyn Fn(Option<&ParseResult>, &mut App) + 'static>;

/// Host tool registry used for `Query` fetches and `Mutation` runs.
///
/// Implementations must be `Send + Sync` because the returned future may be
/// awaited off the UI thread; the future itself must be `Send + 'static`.
///
/// The blanket implementation accepts closures:
///
/// ```no_run
/// use std::pin::Pin;
/// use openui_gpui::{ToolProvider, Value, ToolError};
///
/// fn provider() -> impl ToolProvider {
///     |tool: &str, args: Value| {
///         let tool = tool.to_owned();
///         Box::pin(async move {
///             let _ = (tool, args);
///             Ok(Value::Null)
///         }) as Pin<Box<dyn std::future::Future<Output = Result<Value, ToolError>> + Send>>
///     }
/// }
/// ```
pub trait ToolProvider: Send + Sync + 'static {
    /// Calls `tool` with evaluated OpenUI arguments.
    fn call(
        &self,
        tool: &str,
        args: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, ToolError>> + Send + 'static>>;
}

impl<F> ToolProvider for F
where
    F: Fn(&str, Value) -> Pin<Box<dyn Future<Output = Result<Value, ToolError>> + Send + 'static>>
        + Send
        + Sync
        + 'static,
{
    fn call(
        &self,
        tool: &str,
        args: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, ToolError>> + Send + 'static>> {
        self(tool, args)
    }
}

/// The maximum number of effect batches drained synchronously in one turn.
///
/// Bounds pathological effect loops; normal turns drain in one or two passes.
const MAX_EFFECT_BATCHES: usize = 64;

/// A GPUI entity rendering one OpenUI message.
pub struct OpenUiView {
    library: Arc<OpenUiLibrary>,
    runtime: Runtime,
    widgets: WidgetStore,
    self_handle: WeakEntity<OpenUiView>,
    on_event: Option<OpenUiEventCallback>,
    on_error: Option<OpenUiErrorCallback>,
    on_parse_result: Option<OpenUiParseResultCallback>,
    tool_provider: Option<Arc<dyn ToolProvider>>,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
    render_errors: Rc<RefCell<Vec<RenderError>>>,
    pending_fields: Rc<RefCell<Vec<PendingFormOp>>>,
    last_good_tree: Option<Arc<ElementNode>>,
    last_error_emission: Option<Arc<[OpenUiError]>>,
    parse_revision: u64,
    last_parse_emission: Option<u64>,
    /// Increments whenever a new message starts. In-flight tool results and
    /// wakes capture it and are dropped when the message they belong to is
    /// superseded: runtime ids are plain statement ids, so a stale `"q"`
    /// result would otherwise land in the new message's `q`.
    message_generation: u64,
    pumping: bool,
    motion: MotionPreference,
    enter: Rc<RefCell<EnterTracker>>,
    show_streaming_caret: bool,
}

impl OpenUiView {
    /// Creates a view for a library. The message starts empty.
    pub fn new(library: Arc<OpenUiLibrary>, cx: &mut Context<'_, Self>) -> Self {
        let runtime = Runtime::new(Arc::clone(library.library()));
        Self {
            library,
            runtime,
            widgets: WidgetStore::new(),
            self_handle: cx.weak_entity(),
            on_event: None,
            on_error: None,
            on_parse_result: None,
            tool_provider: None,
            scroll_handle: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            render_errors: Rc::new(RefCell::new(Vec::new())),
            pending_fields: Rc::new(RefCell::new(Vec::new())),
            last_good_tree: None,
            last_error_emission: None,
            parse_revision: 0,
            last_parse_emission: None,
            message_generation: 0,
            pumping: false,
            motion: motion_preference(cx),
            enter: Rc::new(RefCell::new(EnterTracker::default())),
            show_streaming_caret: true,
        }
    }

    // ── Wiring ──────────────────────────────────────────────────────────────

    /// Sets the host event callback.
    pub fn set_on_event(&mut self, callback: impl Fn(&OpenUiEvent, &mut App) + 'static) {
        self.on_event = Some(Arc::new(callback));
    }

    /// Removes the host event callback.
    pub fn clear_on_event(&mut self) {
        self.on_event = None;
    }

    /// Sets the host error callback.
    ///
    /// The callback receives the full current diagnostic list after a runtime
    /// update. It fires when the list changes, including one final emission
    /// with an empty slice when prior errors resolve; consecutive identical
    /// lists are not re-emitted. Registering a callback makes the next update
    /// emit the current list even when that list is unchanged.
    ///
    /// Diagnostics are withheld while a message streams and published at
    /// [`OpenUiView::finish_stream`], matching [`OpenUiView::errors`].
    /// Component render failures are reported separately by
    /// [`OpenUiView::render_errors`].
    pub fn set_on_error(&mut self, callback: impl Fn(&[OpenUiError], &mut App) + 'static) {
        self.on_error = Some(Arc::new(callback));
        self.last_error_emission = None;
    }

    /// Removes the host error callback.
    pub fn clear_on_error(&mut self) {
        self.on_error = None;
        self.last_error_emission = None;
    }

    /// Sets the host parse-result callback.
    ///
    /// The callback receives the raw (unevaluated) parse result after each
    /// source or parse change, or `None` before a message is loaded.
    /// Registering a callback makes the next update emit the current result.
    pub fn set_on_parse_result(
        &mut self,
        callback: impl Fn(Option<&ParseResult>, &mut App) + 'static,
    ) {
        self.on_parse_result = Some(Arc::new(callback));
        self.last_parse_emission = None;
    }

    /// Removes the host parse-result callback.
    pub fn clear_on_parse_result(&mut self) {
        self.on_parse_result = None;
        self.last_parse_emission = None;
    }

    /// The most recent tree that rendered successfully, when one exists.
    ///
    /// When a later update has no usable root (a failed edit, regeneration, or
    /// evaluation), the view renders this tree instead of blanking the
    /// message.
    pub fn last_good_tree(&self) -> Option<&Arc<ElementNode>> {
        self.last_good_tree.as_ref()
    }

    /// Drops the retained last-good tree.
    ///
    /// Call this when reusing a view for a different message so a failed parse
    /// cannot render the previous message's tree.
    pub fn clear_last_good(&mut self) {
        self.last_good_tree = None;
    }

    /// Sets the tool provider used for queries and mutations.
    pub fn set_tool_provider(&mut self, provider: impl ToolProvider) {
        self.tool_provider = Some(Arc::new(provider));
    }

    /// Sets an already shared tool provider.
    pub fn set_tool_provider_arc(&mut self, provider: Arc<dyn ToolProvider>) {
        self.tool_provider = Some(provider);
    }

    /// Removes the tool provider. Later fetches fail with `tool-not-found`.
    pub fn clear_tool_provider(&mut self) {
        self.tool_provider = None;
    }

    /// The library this view renders.
    pub fn library(&self) -> &Arc<OpenUiLibrary> {
        &self.library
    }

    /// The underlying headless runtime.
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// Mutable access to the runtime for advanced host integrations.
    ///
    /// Call [`OpenUiView::refresh`] after mutating the runtime directly.
    pub fn runtime_mut(&mut self) -> &mut Runtime {
        &mut self.runtime
    }

    /// The retained child-widget store.
    pub fn widgets(&self) -> &WidgetStore {
        &self.widgets
    }

    /// Drops every retained child entity. A new message calls this
    /// automatically.
    pub fn clear_widgets(&mut self) {
        self.widgets.clear();
    }

    /// The vertical scroll handle for the message container.
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll_handle
    }

    /// The view focus handle.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    /// The motion preference this view renders with.
    pub fn motion(&self) -> MotionPreference {
        self.motion
    }

    /// Sets the motion preference and re-renders if it changed.
    pub fn set_motion_preference(
        &mut self,
        preference: MotionPreference,
        cx: &mut Context<'_, Self>,
    ) {
        if self.motion != preference {
            self.motion = preference;
            cx.notify();
        }
    }

    /// Shows or hides the small streaming caret under streamed content.
    ///
    /// Hosts that draw their own loading affordance can turn it off.
    pub fn set_streaming_caret(&mut self, show: bool, cx: &mut Context<'_, Self>) {
        if self.show_streaming_caret != show {
            self.show_streaming_caret = show;
            cx.notify();
        }
    }

    /// Whether the streaming caret is enabled.
    pub fn streaming_caret_enabled(&self) -> bool {
        self.show_streaming_caret
    }

    /// Scrolls the message container to the bottom.
    pub fn scroll_to_bottom(&self) {
        self.scroll_handle.scroll_to_bottom();
    }

    // ── Source lifecycle ────────────────────────────────────────────────────

    /// Replaces the source text. With `streaming` the message stays provisional
    /// and diagnostics are withheld until [`OpenUiView::finish_stream`].
    ///
    /// A new source starts a new message, so retained widgets and enter state
    /// are dropped even when the previous message was still streaming. Use
    /// [`OpenUiView::push_chunk`] to continue a message. The last-good tree is
    /// retained so a failed generation keeps prior content; call
    /// [`OpenUiView::clear_last_good`] when the view must not show it.
    pub fn set_source(&mut self, text: &str, streaming: bool, cx: &mut Context<'_, Self>) {
        self.begin_message();
        self.parse_revision = self.parse_revision.wrapping_add(1);
        let update = self.runtime.set_source(text, streaming);
        self.apply_update(&update, cx);
    }

    /// Starts a new message: bump the generation and drop per-message render
    /// state. In-flight tool results from the previous message become stale.
    fn begin_message(&mut self) {
        self.message_generation = self.message_generation.wrapping_add(1);
        self.widgets.clear();
        self.enter.borrow_mut().clear();
    }

    /// Appends one streamed chunk.
    pub fn push_chunk(&mut self, chunk: &str, cx: &mut Context<'_, Self>) {
        if !self.runtime.update().streaming {
            // A finished message followed by new chunks is a new message.
            self.begin_message();
        }
        self.parse_revision = self.parse_revision.wrapping_add(1);
        let update = self.runtime.push_chunk(chunk);
        self.apply_update(&update, cx);
    }

    /// Ends the stream: publishes diagnostics, initializes state defaults, and
    /// schedules queries.
    pub fn finish_stream(&mut self, cx: &mut Context<'_, Self>) {
        self.parse_revision = self.parse_revision.wrapping_add(1);
        let update = self.runtime.finish_stream();
        self.apply_update(&update, cx);
    }

    /// Applies an edit patch (`merge_statements`) and finishes the stream.
    pub fn apply_edit(&mut self, patch: &str, cx: &mut Context<'_, Self>) {
        self.message_generation = self.message_generation.wrapping_add(1);
        self.enter.borrow_mut().clear();
        self.parse_revision = self.parse_revision.wrapping_add(1);
        let update = self.runtime.apply_edit(patch);
        self.apply_update(&update, cx);
    }

    /// Re-pumps effects after direct runtime mutation.
    pub fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        let update = self.runtime.update().clone();
        self.apply_update(&update, cx);
    }

    // ── State and forms ─────────────────────────────────────────────────────

    /// Whether the message is still streaming.
    pub fn is_streaming(&self) -> bool {
        self.runtime.update().streaming
    }

    /// The published core diagnostics (empty while streaming).
    pub fn errors(&self) -> &[OpenUiError] {
        &self.runtime.update().errors
    }

    /// The component render failures recorded during the last frame.
    pub fn render_errors(&self) -> Vec<RenderError> {
        self.render_errors.borrow().clone()
    }

    /// Reads a `$name` page value. Accepts the name with or without `$`.
    pub fn state_value(&self, name: &str) -> Option<Value> {
        if let Some(value) = self.runtime.store().get(name) {
            return Some(value.clone());
        }
        let alternative = name
            .strip_prefix('$')
            .map_or_else(|| format!("${name}"), |stripped| stripped.to_owned());
        self.runtime.store().get(&alternative).cloned()
    }

    /// The full page state snapshot as JSON.
    pub fn state_snapshot(&self) -> Value {
        self.runtime.state_snapshot()
    }

    /// A serializable snapshot of page variables and form fields.
    pub fn snapshot_state(&self) -> OpenUiState {
        OpenUiState::capture(&self.runtime)
    }

    /// Serializes [`OpenUiView::snapshot_state`].
    pub fn state_json(&self) -> String {
        self.snapshot_state().to_json()
    }

    /// Restores page variables and form fields from a snapshot.
    pub fn restore_state(&mut self, state: &OpenUiState, cx: &mut Context<'_, Self>) {
        state.apply(&mut self.runtime);
        let update = self.runtime.update().clone();
        self.apply_update(&update, cx);
        cx.notify();
    }

    /// Restores a snapshot from JSON. Invalid JSON is returned as an error and
    /// leaves the current state untouched.
    pub fn restore_state_json(
        &mut self,
        json: &str,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), crate::state::OpenUiStateError> {
        let state = OpenUiState::from_json(json)?;
        self.restore_state(&state, cx);
        Ok(())
    }

    /// Sets a `$name` page value and re-renders.
    pub fn set_state(&mut self, name: &str, value: Value, cx: &mut Context<'_, Self>) {
        let update = self.runtime.set_state(name, value);
        self.apply_update(&update, cx);
    }

    /// Sets a page (`None`) or form field value.
    pub fn set_field(
        &mut self,
        form: Option<&str>,
        field: &str,
        value: Value,
        component_type: &str,
        cx: &mut Context<'_, Self>,
    ) {
        let update = self.runtime.set_field(form, field, value, component_type);
        self.apply_update(&update, cx);
        cx.notify();
    }

    /// Reads a page or form field value.
    pub fn field_value(&self, form: Option<&str>, field: &str) -> Option<Value> {
        self.runtime
            .forms()
            .field(form, field)
            .map(|entry| entry.value.clone())
    }

    /// Reads a field's component type (`input`, `select`, ...).
    pub fn field_component_type(&self, form: Option<&str>, field: &str) -> Option<Arc<str>> {
        self.runtime
            .forms()
            .field(form, field)
            .map(|entry| entry.component_type.clone())
    }

    /// Registers field validation rules.
    pub fn register_field(
        &mut self,
        form: Option<&str>,
        field: &str,
        rules: Value,
        cx: &mut Context<'_, Self>,
    ) {
        self.runtime.register_field(form, field, rules);
        cx.notify();
    }

    /// Removes a field registration and its rules.
    pub fn unregister_field(&mut self, form: Option<&str>, field: &str) {
        self.runtime.unregister_field(form, field);
    }

    /// Writes a user edit through a two-way binding.
    pub fn apply_binding(&mut self, binding: &Binding, value: Value, cx: &mut Context<'_, Self>) {
        let update = self.runtime.apply_binding(binding, value);
        self.apply_update(&update, cx);
    }

    /// Applies the `$value` binding carried by a prop, when present.
    pub fn apply_binding_value(
        &mut self,
        binding_value: &Value,
        value: Value,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if let Some(binding) = binding_value.as_binding() {
            let binding = binding.clone();
            self.apply_binding(binding.as_ref(), value, cx);
            true
        } else {
            false
        }
    }

    /// Validates one field, returning the first failing rule's message.
    pub fn validate_field(&self, form: Option<&str>, field: &str) -> Option<String> {
        self.runtime.validate_field(form, field)
    }

    /// Validates a form scope (or the page), returning `(field, message)` rows.
    pub fn validate_form(&self, form: Option<&str>) -> Vec<(String, String)> {
        self.runtime.validate_form(form)
    }

    /// Every current form error for a scope, for inline rendering.
    pub fn form_errors(&self, form: Option<&str>) -> Vec<(String, String)> {
        self.runtime.validate_form(form)
    }

    /// The event form payload for a scope.
    pub fn form_payload(&self, form: Option<&str>) -> openui_gpui_core::types::PropMap {
        self.runtime.form_payload(form)
    }

    // ── Actions ─────────────────────────────────────────────────────────────

    /// Runs an action plan synchronously, then pumps its effects.
    ///
    /// `@Set` / `@Reset` write the store before later steps run; the first
    /// `@Run(mutation)` stores a continuation that resumes on
    /// [`Runtime::deliver_mutation`].
    pub fn dispatch_action(
        &mut self,
        plan: &ActionPlan,
        context: ActionContext,
        cx: &mut Context<'_, Self>,
    ) {
        let _ = self.runtime.run_action(plan, context);
        if self.runtime.update().changed {
            cx.notify();
        }
        self.pump_effects(cx);
        self.sync_errors(cx);
    }

    /// Runs an action plan stored in a prop value, when it is a plan.
    pub fn dispatch_action_value(
        &mut self,
        value: &Value,
        context: ActionContext,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if let Some(plan) = value.as_plan() {
            let plan = plan.clone();
            self.dispatch_action(plan.as_ref(), context, cx);
            true
        } else {
            false
        }
    }

    /// The stable node key for an element, for inspector and test lookups.
    pub fn node_key(element: &ElementNode) -> String {
        NodePath::root(element).key()
    }

    /// The stable node key for a statement's rendered element, when present.
    pub fn node_key_for(&self, statement_id: &str) -> Option<String> {
        self.runtime
            .element_for(statement_id)
            .map(|element| Self::node_key(element.as_ref()))
    }

    /// The query state view for a query id.
    pub fn query_state(&self, query: QueryId) -> openui_gpui_core::runtime::QueryStateView {
        self.runtime.query_state(query)
    }

    /// Retries a failed query and pumps the resulting fetch effect.
    pub fn retry_query(&mut self, query: QueryId, cx: &mut Context<'_, Self>) {
        let update = self.runtime.retry_query(query);
        self.apply_update(&update, cx);
    }

    // ── Effects ─────────────────────────────────────────────────────────────

    fn apply_update(&mut self, update: &Update, cx: &mut Context<'_, Self>) {
        if update.changed {
            cx.notify();
        }
        self.pump_effects(cx);
        if let Some(tree) = self.runtime.update().tree.clone() {
            self.last_good_tree = Some(tree);
        }
        self.emit_parse_result(cx);
        self.sync_errors(cx);
    }

    fn emit_parse_result(&mut self, cx: &mut Context<'_, Self>) {
        let Some(callback) = self.on_parse_result.clone() else {
            return;
        };
        if self.last_parse_emission == Some(self.parse_revision) {
            return;
        }
        self.last_parse_emission = Some(self.parse_revision);
        let result = self.runtime.program();
        let app: &mut App = cx;
        callback(result, app);
    }

    fn sync_errors(&mut self, cx: &mut Context<'_, Self>) {
        let Some(callback) = self.on_error.clone() else {
            return;
        };
        let errors = self.runtime.update().errors.clone();
        if self.last_error_emission.as_deref() == Some(&errors[..]) {
            return;
        }
        self.last_error_emission = Some(Arc::clone(&errors));
        let app: &mut App = cx;
        callback(&errors, app);
    }

    fn pump_effects(&mut self, cx: &mut Context<'_, Self>) {
        if self.pumping {
            return;
        }
        self.pumping = true;
        for _ in 0..MAX_EFFECT_BATCHES {
            let effects = self.runtime.take_effects();
            if effects.is_empty() {
                break;
            }
            for effect in effects {
                match effect {
                    Effect::Fetch { query, tool, args } => {
                        self.spawn_fetch(query, tool, args, cx);
                    }
                    Effect::RunMutation {
                        mutation,
                        tool,
                        args,
                    } => {
                        self.spawn_mutation(mutation, tool, args, cx);
                    }
                    Effect::Wake { query, after } => {
                        self.schedule_wake(query, after, cx);
                    }
                    Effect::Event(event) => {
                        if let Some(callback) = self.on_event.clone() {
                            let app: &mut App = cx;
                            callback(&event, app);
                        }
                    }
                    Effect::Redraw => cx.notify(),
                }
            }
        }
        self.pumping = false;
    }

    fn spawn_fetch(
        &mut self,
        query: QueryId,
        tool: Arc<str>,
        args: Value,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(provider) = self.tool_provider.clone() else {
            let update = self
                .runtime
                .deliver_query(query, Err(ToolError::not_found(&tool)));
            self.apply_update(&update, cx);
            return;
        };
        let generation = self.message_generation;
        let task: Task<()> = cx.spawn(async move |this, cx| {
            let result = provider.call(tool.as_ref(), args).await;
            this.update(cx, |view, cx| {
                if view.message_generation != generation {
                    return;
                }
                let update = view.runtime.deliver_query(query, result);
                view.apply_update(&update, cx);
            })
            .ok();
        });
        task.detach();
    }

    fn spawn_mutation(
        &mut self,
        mutation: MutationId,
        tool: Arc<str>,
        args: Value,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(provider) = self.tool_provider.clone() else {
            let update = self
                .runtime
                .deliver_mutation(mutation, Err(ToolError::not_found(&tool)));
            self.apply_update(&update, cx);
            return;
        };
        let generation = self.message_generation;
        let task: Task<()> = cx.spawn(async move |this, cx| {
            let result = provider.call(tool.as_ref(), args).await;
            this.update(cx, |view, cx| {
                if view.message_generation != generation {
                    return;
                }
                let update = view.runtime.deliver_mutation(mutation, result);
                view.apply_update(&update, cx);
            })
            .ok();
        });
        task.detach();
    }

    fn schedule_wake(&mut self, query: QueryId, after: Duration, cx: &mut Context<'_, Self>) {
        let generation = self.message_generation;
        let task: Task<()> = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            this.update(cx, |view, cx| {
                if view.message_generation != generation {
                    return;
                }
                let update = view.runtime.wake(query);
                view.apply_update(&update, cx);
            })
            .ok();
        });
        task.detach();
    }

    // ── Rendering ───────────────────────────────────────────────────────────

    /// Renders the current tree. This is the body of [`Render::render`]; tests
    /// may call it directly with a window to exercise widget retention.
    ///
    /// When the runtime has no usable root, the last successfully rendered
    /// tree is drawn instead of blanking the message. A quiet muted status
    /// line marks the retained tree until a new valid tree arrives.
    pub fn render_current(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let update = self.runtime.update();
        let streaming = update.streaming;
        let tree = update.tree.clone();
        let errors = update.errors.clone();

        if let Some(tree) = tree {
            self.last_good_tree = Some(Arc::clone(&tree));
            return self.render_tree(&tree, streaming, window, cx);
        }

        if let Some(tree) = self.last_good_tree.clone() {
            let content = self.render_tree(&tree, streaming, window, cx);
            if streaming {
                // A partial stream without a root yet is not an error; keep
                // showing the previous content quietly.
                return content;
            }
            return div()
                .flex()
                .flex_col()
                .gap_1()
                .child(placeholder(
                    "Unable to update this message; showing the last good version",
                ))
                .child(content)
                .into_any_element();
        }

        if streaming {
            return placeholder("Generating…");
        }
        if !errors.is_empty() {
            return placeholder("Unable to render this message");
        }
        div().into_any_element()
    }

    fn render_tree(
        &mut self,
        tree: &Arc<ElementNode>,
        streaming: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let state = self.runtime.store().snapshot().clone();
        self.render_errors.borrow_mut().clear();
        self.pending_fields.borrow_mut().clear();
        self.widgets.begin_frame();
        let mut output = self.render_pass(tree, streaming, &state, window, cx);
        if self.apply_pending_fields() {
            // Renderers queue `Ensure` for the fields they read, so the first
            // pass above saw empty values. Fields now exist: render once more so
            // the output that reaches the window shows initial values and
            // validation instead of needing a repaint that was never scheduled.
            self.pending_fields.borrow_mut().clear();
            self.render_errors.borrow_mut().clear();
            self.widgets.begin_frame();
            output = self.render_pass(tree, streaming, &state, window, cx);
            self.apply_pending_fields();
        }
        self.widgets.end_frame();
        output
    }

    fn render_pass(
        &mut self,
        tree: &Arc<ElementNode>,
        streaming: bool,
        state: &PropMap,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let library = Arc::clone(&self.library);
        let view = self.self_handle.clone();
        let render_errors = Rc::clone(&self.render_errors);
        let pending_fields = Rc::clone(&self.pending_fields);
        let motion = self.motion;
        let enter = Rc::clone(&self.enter);
        let mut scope = RenderScope::root(
            library.as_ref(),
            &mut self.widgets,
            &self.runtime,
            NodePath::root(tree.as_ref()),
            view,
            streaming,
            motion,
            enter,
            state,
            render_errors,
            pending_fields,
        );
        library.render_root(tree, &mut scope, window, cx)
    }

    /// Applies form operations queued during render. Returns `true` when a
    /// field was created, which means the rendered output was built from stale
    /// field state.
    fn apply_pending_fields(&mut self) -> bool {
        let pending = std::mem::take(&mut *self.pending_fields.borrow_mut());
        let mut changed = false;
        for entry in pending {
            match entry {
                PendingFormOp::Register { form, field, rules } => {
                    self.runtime.register_field(form.as_deref(), &field, rules);
                }
                PendingFormOp::Ensure {
                    form,
                    field,
                    value,
                    component_type,
                } => {
                    if self
                        .runtime
                        .forms()
                        .field(form.as_deref(), &field)
                        .is_none()
                    {
                        self.runtime
                            .set_field(form.as_deref(), &field, value, &component_type);
                        changed = true;
                    }
                }
            }
        }
        changed
    }
}

impl Focusable for OpenUiView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for OpenUiView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let entity_id = cx.entity_id();
        let content = self.render_current(window, cx);
        let streaming = self.runtime.update().streaming;
        let caret = if self.show_streaming_caret {
            streaming_caret_with_id(
                streaming,
                self.motion.is_reduced(),
                SharedString::from(format!("openui-streaming-caret-{entity_id:?}")),
            )
        } else {
            None
        };
        let scroll = self.scroll_handle.clone();
        let mut root = div()
            .id(SharedString::from(format!("openui-message-{entity_id:?}")))
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .p_3()
            .child(content);
        if let Some(caret) = caret {
            root = root.child(caret);
        }
        root
    }
}

/// A small caret shown under streamed content.
///
/// It exists only while streaming, so idle messages have no animation frames.
/// Reduced motion keeps a static dot instead of the pulse.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn streaming_caret(streaming: bool, reduced: bool) -> Option<AnyElement> {
    streaming_caret_with_id(
        streaming,
        reduced,
        SharedString::from("openui-streaming-caret"),
    )
}

fn streaming_caret_with_id(
    streaming: bool,
    reduced: bool,
    animation_id: SharedString,
) -> Option<AnyElement> {
    if !streaming {
        return None;
    }
    let dot = div()
        .w(px(3.0))
        .h(px(14.0))
        .rounded_full()
        .bg(gpui::rgb(0x9a9a9a));
    let dot = if reduced {
        dot.opacity(0.4).into_any_element()
    } else {
        dot.with_animation(
            animation_id,
            Animation::new(Duration::from_millis(1_200))
                .repeat()
                .with_easing(|t| {
                    let wave = if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 };
                    ease_in_out_cubic(wave)
                }),
            |element, opacity| element.opacity(0.25 + 0.65 * opacity),
        )
        .into_any_element()
    };
    Some(
        div()
            .flex()
            .flex_row()
            .items_center()
            .pt(px(4.0))
            .child(dot)
            .into_any_element(),
    )
}

fn placeholder(message: &str) -> AnyElement {
    div()
        .py_2()
        .text_sm()
        .text_color(gpui::rgb(0x9a9a9a))
        .child(message.to_owned())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use gpui::TestAppContext;
    use gpui::prelude::*;

    use super::streaming_caret;
    use crate::{OpenUiLibrary, OpenUiView};

    #[test]
    fn caret_exists_only_while_streaming() {
        assert!(streaming_caret(false, false).is_none());
        assert!(streaming_caret(false, true).is_none());
        assert!(streaming_caret(true, false).is_some());
        assert!(streaming_caret(true, true).is_some());
    }

    #[gpui::test]
    fn set_source_clears_enter_state_and_chunks_keep_it(cx: &mut TestAppContext) {
        let library = OpenUiLibrary::builder()
            .id("unit")
            .version("1")
            .build()
            .expect("unit library builds");
        let view = cx.new(|cx| OpenUiView::new(library, cx));

        view.update(cx, |view, cx| {
            view.enter.borrow_mut().delay_for("node", 0, Instant::now());
            assert!(!view.enter.borrow().is_empty());

            view.set_source("root = Missing()", true, cx);
            assert!(
                view.enter.borrow().is_empty(),
                "a new source starts a new message and clears enter state"
            );

            view.enter.borrow_mut().delay_for("node", 0, Instant::now());
            view.push_chunk("\nmore = Missing()", cx);
            assert!(
                !view.enter.borrow().is_empty(),
                "a chunk continues the message and keeps enter state"
            );
        });
    }
}
