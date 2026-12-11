//! Headless runtime state machine: store, forms, queries, mutations, actions.
//!
//! The [`Runtime`] owns everything the host renderer drives: parsing and
//! evaluation of one message, user-visible state (`Store`), page and form
//! fields ([`FormRegistry`]), query and mutation bookkeeping, and action-plan
//! execution. It never performs I/O. Work that needs the host is returned as
//! an [`Effect`] and resumed through `deliver_query` / `deliver_mutation` /
//! `wake`.
//!
//! # Integration model
//!
//! - Source: [`Runtime::set_source`], [`Runtime::push_chunk`],
//!   [`Runtime::finish_stream`], [`Runtime::apply_edit`]; read the latest
//!   [`Update`] with [`Runtime::update`]. Diagnostics are buffered while
//!   streaming and published by `finish_stream`.
//! - State and forms: [`Runtime::set_state`], [`Runtime::state_snapshot`],
//!   [`Runtime::set_field`], [`Runtime::register_field`],
//!   [`Runtime::validate_field`], [`Runtime::validate_form`].
//! - Functions: [`Runtime::register_function`] for synchronous custom
//!   `@Name(...)` calls. The core never runs async work.
//! - Actions: [`Runtime::run_action`] returns the effects of one plan.
//! - Host results: [`Runtime::deliver_query`], [`Runtime::deliver_mutation`],
//!   [`Runtime::wake`]; inspect with [`Runtime::query_state`].
//!
//! # Effects model
//!
//! Every mutating call queues effects in the runtime; [`Runtime::take_effects`]
//! drains the queue. [`Runtime::run_action`] additionally returns the effects
//! it produced (and leaves them queued) because a plan is host-initiated.
//! Consume effects with one mechanism or the other, not both. Queries and
//! mutations never run inside `finish_stream`; they are emitted as
//! [`Effect::Fetch`] / [`Effect::RunMutation`] for the host.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;

use crate::error::{OpenUiError, OpenUiErrorCode, OpenUiErrorSource};
use crate::eval::{self, Evaluator};
use crate::js;
use crate::library::Library;
use crate::materialize::Materializer;
use crate::parse::{ParseOptions, ParseResult};
use crate::rules::{self, ParsedRule};
use crate::stream::StreamParser;
use crate::types::{
    ActionPlan, ActionStep, Binding, ElementNode, Expr, PropMap, RunRefType, Statement,
    StatementKind, Value,
};

/// Maximum refresh interval in seconds (`[1, 2_147_483]`).
pub const MAX_REFRESH_SECONDS: f64 = 2_147_483.0;

/// Maximum number of simultaneously polling queries.
pub const MAX_POLLING_QUERIES: usize = 20;

/// A query id is its statement id.
pub type QueryId = Arc<str>;

/// A mutation id is its statement id.
pub type MutationId = Arc<str>;

/// A synchronous host function used by custom `@Name(...)` calls.
///
/// The first argument is the function name; the second is the evaluated
/// argument map in the library's declared parameter order.
pub type HostFunction =
    Arc<dyn Fn(&str, &IndexMap<String, Value>) -> Result<Value, String> + Send + Sync>;

/// Registered custom functions, keyed by name.
#[derive(Clone, Default)]
pub struct FunctionRegistry {
    functions: HashMap<Arc<str>, HostFunction>,
}

impl std::fmt::Debug for FunctionRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FunctionRegistry")
            .field("names", &self.functions.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl FunctionRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces a custom function.
    pub fn register(&mut self, name: impl Into<Arc<str>>, function: HostFunction) {
        self.functions.insert(name.into(), function);
    }

    /// Looks up a custom function.
    pub fn get(&self, name: &str) -> Option<&HostFunction> {
        self.functions.get(name)
    }

    /// Whether a function is registered.
    pub fn contains(&self, name: &str) -> bool {
        self.functions.contains_key(name)
    }
}

/// One materialized message update.
#[derive(Clone, Debug, Default)]
pub struct Update {
    /// The rendered tree, when the message has a usable entry.
    pub tree: Option<Arc<ElementNode>>,
    /// Published diagnostics. Buffered while streaming; published at stream end.
    pub errors: Arc<[OpenUiError]>,
    /// Whether more chunks are expected.
    pub streaming: bool,
    /// True when the published tree or errors changed in this call.
    pub changed: bool,
}

/// A host effect produced by the runtime.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Execute the query's tool with `args` and deliver the result.
    Fetch {
        /// Statement id of the query.
        query: QueryId,
        /// The tool to call.
        tool: Arc<str>,
        /// Evaluated arguments.
        args: Value,
    },
    /// Execute the mutation's tool with `args` and deliver the result.
    RunMutation {
        /// Statement id of the mutation.
        mutation: MutationId,
        /// The tool to call.
        tool: Arc<str>,
        /// Evaluated arguments.
        args: Value,
    },
    /// Wake the query after `after` and call [`Runtime::wake`].
    Wake {
        /// Statement id of the polling query.
        query: QueryId,
        /// Delay before the next refresh.
        after: Duration,
    },
    /// Forward an event to the host.
    Event(OpenUiEvent),
    /// Repaint; the tree or state changed.
    Redraw,
}

/// An action event, in the shape of `spec/language.md` §6.3.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenUiEvent {
    /// `continue_conversation`, `open_url`, or a custom action name.
    pub event_type: Arc<str>,
    /// Event parameters (`context`, `url`, or custom action params).
    pub params: IndexMap<String, Value>,
    /// The human-facing message (`""` for url/custom events).
    pub human_friendly_message: String,
    /// The nearest enclosing form, when inside one.
    pub form_name: Option<Arc<str>>,
    /// Form payload read when the step ran, when non-empty.
    pub form_state: Option<Value>,
}

/// An error reported by a host tool.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolError {
    /// The human-readable failure.
    pub message: String,
    /// The diagnostic code: `tool-not-found`, `mcp-error`, or `tool-error`.
    pub code: OpenUiErrorCode,
}

impl ToolError {
    /// A generic tool failure.
    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: OpenUiErrorCode::ToolError,
        }
    }

    /// A missing tool.
    pub fn not_found(tool: &str) -> Self {
        Self {
            message: format!("tool \"{tool}\" not found"),
            code: OpenUiErrorCode::ToolNotFound,
        }
    }

    /// An MCP tool failure.
    pub fn mcp_error(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: OpenUiErrorCode::McpError,
        }
    }
}

/// The observable state of one query.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryStateView {
    /// The first fetch is in flight.
    pub loading: bool,
    /// A refetch is in flight after an earlier result.
    pub refetching: bool,
    /// Query errors, in statement order.
    pub errors: Vec<OpenUiError>,
    /// Whether the host may retry a failed fetch.
    pub can_retry: bool,
}

/// The state of one form field.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldValue {
    /// The field value.
    pub value: Value,
    /// The component that owns the field, for example `input`.
    pub component_type: Arc<str>,
}

/// A form scope: the page (`None`) or one named form.
#[derive(Clone, Debug, Default)]
pub struct FormState {
    /// The form name; `None` for page-level scope.
    pub form_name: Option<Arc<str>>,
    /// Registered fields.
    pub fields: IndexMap<Arc<str>, FieldValue>,
}

/// Page-level and named form fields plus validation rules.
#[derive(Clone, Debug, Default)]
pub struct FormRegistry {
    page: FormState,
    forms: IndexMap<Arc<str>, FormState>,
    page_rules: IndexMap<Arc<str>, Vec<ParsedRule>>,
    form_rules: IndexMap<Arc<str>, IndexMap<Arc<str>, Vec<ParsedRule>>>,
}

impl FormRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self, form: Option<&str>) -> Option<&FormState> {
        match form {
            Some(name) => self.forms.get(name),
            None => Some(&self.page),
        }
    }

    fn state_mut(&mut self, form: Option<&str>) -> &mut FormState {
        match form {
            Some(name) => self.forms.entry(name.into()).or_insert_with(|| FormState {
                form_name: Some(name.into()),
                fields: IndexMap::new(),
            }),
            None => &mut self.page,
        }
    }

    fn rules_for(&self, form: Option<&str>, field: &str) -> Option<&[ParsedRule]> {
        match form {
            Some(name) => self
                .form_rules
                .get(name)
                .and_then(|fields| fields.get(field))
                .map(Vec::as_slice),
            None => self.page_rules.get(field).map(Vec::as_slice),
        }
    }

    /// Reads one field.
    pub fn field(&self, form: Option<&str>, name: &str) -> Option<&FieldValue> {
        self.state(form)?.fields.get(name)
    }

    /// Sets or replaces one field and its component type.
    pub fn set_field(&mut self, form: Option<&str>, name: impl Into<Arc<str>>, value: FieldValue) {
        self.state_mut(form).fields.insert(name.into(), value);
    }

    /// Removes one field; validation rules stay registered.
    pub fn clear_field(&mut self, form: Option<&str>, name: &str) {
        if let Some(state) = self.state_mut_opt(form) {
            state.fields.shift_remove(name);
        }
    }

    fn state_mut_opt(&mut self, form: Option<&str>) -> Option<&mut FormState> {
        match form {
            Some(name) => self.forms.get_mut(name),
            None => Some(&mut self.page),
        }
    }

    /// Removes every field in one scope.
    pub fn clear_form(&mut self, form: Option<&str>) {
        if let Some(state) = self.state_mut_opt(form) {
            state.fields.clear();
        }
    }

    /// Registers validation rules for a field. An empty or non-object rules
    /// value clears them.
    pub fn register_rules(&mut self, form: Option<&str>, field: &str, rules: &Value) {
        let parsed = rules::parse_structured_rules(rules);
        if parsed.is_empty() {
            self.unregister_rules(form, field);
            return;
        }
        match form {
            Some(name) => {
                self.form_rules
                    .entry(name.into())
                    .or_default()
                    .insert(field.into(), parsed);
            }
            None => {
                self.page_rules.insert(field.into(), parsed);
            }
        }
    }

    /// Removes validation rules for a field.
    pub fn unregister_rules(&mut self, form: Option<&str>, field: &str) {
        match form {
            Some(name) => {
                if let Some(fields) = self.form_rules.get_mut(name) {
                    fields.shift_remove(field);
                    if fields.is_empty() {
                        self.form_rules.shift_remove(name);
                    }
                }
            }
            None => {
                self.page_rules.shift_remove(field);
            }
        }
    }

    /// Validates one field, returning the first failing rule's message.
    pub fn validate_field(&self, form: Option<&str>, field: &str) -> Option<String> {
        let value = self.field(form, field)?;
        let parsed = self.rules_for(form, field)?;
        rules::validate(&value.value, parsed)
    }

    /// Validates every field in one scope, returning `(field, message)` pairs.
    pub fn validate_form(&self, form: Option<&str>) -> Vec<(String, String)> {
        let Some(state) = self.state(form) else {
            return Vec::new();
        };
        let mut errors = Vec::new();
        for (name, value) in &state.fields {
            if let Some(parsed) = self.rules_for(form, name) {
                if let Some(message) = rules::validate(&value.value, parsed) {
                    errors.push((name.to_string(), message));
                }
            }
        }
        errors
    }

    /// Builds the event form state.
    ///
    /// Inside a form this is `{ formName: { field: {value, componentType} } }`.
    /// Outside, page `$variables` are plain values followed by page fields as
    /// `{value, componentType}`. An empty payload yields an empty map.
    pub fn payload(&self, form: Option<&str>, store: &Store) -> PropMap {
        let mut payload = PropMap::new();
        match form {
            Some(name) => {
                let fields = self
                    .forms
                    .get(name)
                    .map(|state| field_map(&state.fields))
                    .unwrap_or_default();
                if !fields.is_empty() {
                    payload.insert(name.to_owned(), Value::object(fields));
                }
            }
            None => {
                for (key, value) in store.snapshot() {
                    payload.insert(key.clone(), value.clone());
                }
                for (name, value) in &self.page.fields {
                    payload.insert(name.to_string(), json_field(value));
                }
            }
        }
        payload
    }

    /// Whether any form has a registered field.
    pub fn has_fields(&self) -> bool {
        !self.page.fields.is_empty() || self.forms.values().any(|form| !form.fields.is_empty())
    }

    /// The names of forms that currently have fields, in first-set order.
    pub fn form_names(&self) -> Vec<Arc<str>> {
        self.forms.keys().cloned().collect()
    }
}

fn field_map(fields: &IndexMap<Arc<str>, FieldValue>) -> PropMap {
    fields
        .iter()
        .map(|(name, field)| (name.to_string(), json_field(field)))
        .collect()
}

fn json_field(field: &FieldValue) -> Value {
    let mut object = PropMap::new();
    object.insert("value".to_owned(), field.value.clone());
    object.insert(
        "componentType".to_owned(),
        Value::string(field.component_type.clone()),
    );
    Value::object(object)
}

/// `$name` values with pristine tracking.
///
/// A *pristine* key still holds a declared default and may be replaced by a
/// later parse. A user-written or persisted value is never pristine. Keys are
/// never deleted (a declaration can briefly disappear while streaming).
#[derive(Clone, Debug, Default)]
pub struct Store {
    values: IndexMap<Arc<str>, Value>,
    pristine: BTreeSet<Arc<str>>,
    snapshot: PropMap,
}

impl Store {
    /// Creates an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads a value; `None` when the name was never set.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    /// Whether the store holds the name (even with a null value).
    pub fn contains(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    /// The ordered snapshot of every value, in first-set order.
    pub fn snapshot(&self) -> &PropMap {
        &self.snapshot
    }

    /// The ordered values, keyed by the `$name` statement id.
    pub fn values(&self) -> &IndexMap<Arc<str>, Value> {
        &self.values
    }

    /// Whether the name still holds a declared default.
    pub fn is_pristine(&self, name: &str) -> bool {
        self.pristine.contains(name)
    }

    /// Sets a value (a user write); returns whether anything changed.
    pub fn set(&mut self, name: impl Into<Arc<str>>, value: Value) -> bool {
        self.set_with_pristine(name, value, false)
    }

    /// Sets a value and its pristine flag; returns whether anything changed.
    ///
    /// Writing the same value (or a plain object with the same own values)
    /// changes nothing, matching `Object.is` plus the shallow form-data rule.
    pub fn set_with_pristine(
        &mut self,
        name: impl Into<Arc<str>>,
        value: Value,
        pristine: bool,
    ) -> bool {
        let name = name.into();
        if pristine {
            self.pristine.insert(name.clone());
        } else {
            self.pristine.remove(&name);
        }
        if let Some(existing) = self.values.get(&name) {
            if same_value(existing, &value) {
                return false;
            }
            if shallow_objects_equal(existing, &value) {
                return false;
            }
        }
        self.values.insert(name, value);
        self.rebuild_snapshot();
        true
    }

    /// Applies persisted values then declared defaults.
    ///
    /// Persisted values win and stop being pristine. A default fills a missing
    /// key or replaces a pristine one. Keys are never deleted. Returns whether
    /// anything changed.
    pub fn initialize(&mut self, defaults: &PropMap, persisted: &PropMap) -> bool {
        let mut changed = false;
        for (key, value) in persisted {
            self.pristine.remove(key.as_str());
            let differs = self
                .values
                .get(key.as_str())
                .is_none_or(|existing| !same_value(existing, value));
            if differs {
                self.values.insert(key.as_str().into(), value.clone());
                changed = true;
            }
        }
        for (key, value) in defaults {
            match self.values.get(key.as_str()) {
                None => {
                    self.values.insert(key.as_str().into(), value.clone());
                    self.pristine.insert(key.as_str().into());
                    changed = true;
                }
                Some(existing) => {
                    if self.pristine.contains(key.as_str()) && !same_value(existing, value) {
                        self.values.insert(key.as_str().into(), value.clone());
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.rebuild_snapshot();
        }
        changed
    }

    /// Restores a declared default with pristine tracking (`@Reset`).
    pub fn reset(&mut self, name: &str, default: Option<&Value>) -> bool {
        let value = default.cloned().unwrap_or(Value::Null);
        self.set_with_pristine(name, value, true)
    }

    fn rebuild_snapshot(&mut self) {
        self.snapshot = self
            .values
            .iter()
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect();
    }
}

/// `Object.is`: scalars compare exactly, containers by reference identity.
fn same_value(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Undefined, Value::Undefined) | (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => {
            (a.to_bits() == b.to_bits()) || (a.is_nan() && b.is_nan())
        }
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Array(a), Value::Array(b)) => Arc::ptr_eq(a, b),
        (Value::Object(a), Value::Object(b)) => Arc::ptr_eq(a, b),
        (Value::Element(a), Value::Element(b)) => Arc::ptr_eq(a, b),
        (Value::Plan(a), Value::Plan(b)) => a == b,
        (Value::Binding(a), Value::Binding(b)) => Arc::ptr_eq(a, b),
        (Value::Expression(a), Value::Expression(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// The shallow plain-object comparison used for form data in the store.
fn shallow_objects_equal(left: &Value, right: &Value) -> bool {
    let (Some(a), Some(b)) = (left.as_object(), right.as_object()) else {
        return false;
    };
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|((ak, av), (bk, bv))| ak == bk && same_value(av, bv))
}

/// A refetch entry shared by every query with the same cache key.
#[derive(Clone, Debug, Default)]
struct CacheEntry {
    data: Option<Value>,
    in_flight: bool,
    failed: bool,
}

/// One registered query.
#[derive(Clone, Debug)]
struct QueryEntry {
    tool_name: Arc<str>,
    args: Value,
    defaults: Value,
    cache_key: Arc<str>,
    prev_cache_key: Option<Arc<str>>,
    loading: bool,
    ever_fetched: bool,
    refresh_interval: f64,
    needs_refetch: bool,
    waiting: bool,
    wait_for: Option<Vec<Arc<str>>>,
    error: Option<OpenUiError>,
    cycle: bool,
    pending: bool,
    fetch_key: Option<Arc<str>>,
    armed: bool,
}

/// One registered mutation.
#[derive(Clone, Debug)]
struct MutationEntry {
    tool_name: Arc<str>,
    result: MutationResult,
    error: Option<OpenUiError>,
}

/// The lifecycle state of a mutation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MutationStatus {
    /// Never run.
    #[default]
    Idle,
    /// A tool call is in flight.
    Loading,
    /// The last call succeeded.
    Success,
    /// The last call failed.
    Error,
}

/// The result of a `Mutation` statement, exposed as `{status,data,error}`.
#[derive(Clone, Debug, PartialEq)]
pub struct MutationResult {
    /// `idle`, `loading`, `success`, or `error`.
    pub status: MutationStatus,
    /// The tool result on success; null otherwise.
    pub data: Value,
    /// The error message on failure; null otherwise.
    pub error: Value,
}

impl Default for MutationResult {
    fn default() -> Self {
        Self::idle()
    }
}

impl MutationResult {
    /// The idle result: `{status:"idle",data:null,error:null}`.
    pub fn idle() -> Self {
        Self {
            status: MutationStatus::Idle,
            data: Value::Null,
            error: Value::Null,
        }
    }

    /// The value a reference to the mutation reads.
    pub fn value(&self) -> Value {
        let mut object = PropMap::new();
        object.insert(
            "status".to_owned(),
            Value::string(mutation_status_name(self.status)),
        );
        object.insert("data".to_owned(), self.data.clone());
        object.insert("error".to_owned(), self.error.clone());
        Value::object(object)
    }
}

fn mutation_status_name(status: MutationStatus) -> &'static str {
    match status {
        MutationStatus::Idle => "idle",
        MutationStatus::Loading => "loading",
        MutationStatus::Success => "success",
        MutationStatus::Error => "error",
    }
}

/// A query declaration evaluated against the current state and results.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryNode {
    /// Statement id.
    pub statement_id: Arc<str>,
    /// The tool name, evaluated to a string (`""` when nullish).
    pub tool_name: Arc<str>,
    /// Evaluated arguments.
    pub args: Value,
    /// Evaluated defaults shown before the first result.
    pub defaults: Value,
    /// The `$state` values the query reads.
    pub deps: Option<PropMap>,
    /// Refresh interval in seconds when declared.
    pub refresh_interval: Option<f64>,
    /// Whether the declaration finished streaming.
    pub complete: bool,
    /// Query ids this query reads; it waits for their results.
    pub wait_for: Option<Vec<Arc<str>>>,
    /// The cache key: tool plus canonical arguments.
    pub cache_key: Arc<str>,
}

/// Where an action plan came from: the nearest form name and component type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionContext {
    /// The nearest enclosing form, when inside one.
    pub form_name: Option<Arc<str>>,
    /// The component that triggered the action (for example `button`).
    pub component_type: Option<Arc<str>>,
}

impl ActionContext {
    /// Creates an empty context (outside any form).
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a context inside a form.
    pub fn in_form(name: impl Into<Arc<str>>) -> Self {
        Self {
            form_name: Some(name.into()),
            component_type: None,
        }
    }
}

/// A mutation plan waiting for its tool result before the rest runs.
#[derive(Clone, Debug)]
struct AwaitingMutation {
    mutation: MutationId,
    remaining: Vec<ActionStep>,
    generation: u64,
    form_name: Option<Arc<str>>,
}

/// The headless OpenUI runtime for one message.
pub struct Runtime {
    library: Arc<Library>,
    parser: StreamParser,
    program: Option<ParseResult>,
    store: Store,
    defaults: PropMap,
    persisted: PropMap,
    forms: FormRegistry,
    functions: FunctionRegistry,
    tree: Option<Arc<ElementNode>>,
    published_errors: Arc<[OpenUiError]>,
    pending_errors: Vec<OpenUiError>,
    defaults_errors: Vec<OpenUiError>,
    update: Update,
    streaming: bool,
    queries: IndexMap<Arc<str>, QueryEntry>,
    mutations: IndexMap<Arc<str>, MutationEntry>,
    cache: HashMap<Arc<str>, CacheEntry>,
    nodes: IndexMap<Arc<str>, QueryNode>,
    awaiting: Option<AwaitingMutation>,
    effects: Vec<Effect>,
    generation: u64,
    invalid_intervals: Vec<OpenUiError>,
    poll_limit_reported: bool,
    cycle_queries: HashSet<Arc<str>>,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Runtime")
            .field("tree", &self.tree)
            .field("streaming", &self.streaming)
            .field("queries", &self.queries.keys().collect::<Vec<_>>())
            .field("mutations", &self.mutations.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Runtime {
    /// Creates a runtime for a library. No message is loaded yet.
    pub fn new(library: Arc<Library>) -> Self {
        let mut parser = StreamParser::with_options(ParseOptions {
            root_component: library.root().map(str::to_owned),
            streaming: true,
        });
        parser.reset();
        Self {
            library,
            parser,
            program: None,
            store: Store::new(),
            defaults: PropMap::new(),
            persisted: PropMap::new(),
            forms: FormRegistry::new(),
            functions: FunctionRegistry::new(),
            tree: None,
            published_errors: Arc::from(Vec::<OpenUiError>::new()),
            pending_errors: Vec::new(),
            defaults_errors: Vec::new(),
            update: Update::default(),
            streaming: false,
            queries: IndexMap::new(),
            mutations: IndexMap::new(),
            cache: HashMap::new(),
            nodes: IndexMap::new(),
            awaiting: None,
            effects: Vec::new(),
            generation: 0,
            invalid_intervals: Vec::new(),
            poll_limit_reported: false,
            cycle_queries: HashSet::new(),
        }
    }

    // ── Library and functions ───────────────────────────────────────────────

    /// The library this runtime renders.
    pub fn library(&self) -> &Arc<Library> {
        &self.library
    }

    /// Registers a synchronous custom function.
    pub fn register_function(&mut self, name: impl Into<Arc<str>>, function: HostFunction) {
        self.functions.register(name, function);
    }

    /// The registered custom functions.
    pub fn functions(&self) -> &FunctionRegistry {
        &self.functions
    }

    // ── Source lifecycle ────────────────────────────────────────────────────

    /// Replaces the source. With `streaming` the message is provisional and
    /// errors are held back; otherwise the message is finished immediately.
    pub fn set_source(&mut self, text: &str, streaming: bool) -> Update {
        self.reset_message();
        self.update.changed = false;
        self.streaming = streaming;
        self.parser.reset();
        self.parser.push(text);
        if streaming {
            self.streaming_update()
        } else {
            self.finish_stream()
        }
    }

    /// Appends one streamed chunk.
    pub fn push_chunk(&mut self, chunk: &str) -> Update {
        self.update.changed = false;
        if !self.streaming {
            self.reset_message();
            self.streaming = true;
        }
        self.parser.push(chunk);
        self.streaming_update()
    }

    /// Ends the stream, initializes state, and schedules queries.
    pub fn finish_stream(&mut self) -> Update {
        self.update.changed = false;
        self.streaming = false;
        let result = self.parser.finish().clone();
        self.commit(&result);
        self.update.streaming = false;
        self.finish_update()
    }

    /// Applies an edit patch to the current source and finishes the stream.
    pub fn apply_edit(&mut self, patch: &str) -> Update {
        let existing = self.parser.text().to_owned();
        let merged = crate::merge::merge_statements(&existing, patch);
        self.set_source(&merged.text, false)
    }

    /// The latest update.
    pub fn update(&self) -> &Update {
        &self.update
    }

    /// The current parse result, once a finished message exists.
    pub fn program(&self) -> Option<&ParseResult> {
        self.program.as_ref()
    }

    fn reset_message(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.program = None;
        self.tree = None;
        self.pending_errors.clear();
        self.defaults_errors.clear();
        self.published_errors = Arc::from(Vec::<OpenUiError>::new());
        self.update.errors = self.published_errors.clone();
        self.update.tree = None;
        self.queries.clear();
        self.mutations.clear();
        self.cache.clear();
        self.nodes.clear();
        self.awaiting = None;
        self.invalid_intervals.clear();
        self.poll_limit_reported = false;
        self.effects.clear();
    }

    fn commit(&mut self, result: &ParseResult) {
        self.program = Some(result.clone());
        self.defaults = self.evaluate_state_defaults(result);
        let state = self.evaluate_state(result);
        let _ = self.store.initialize(&state, &self.persisted);
        self.pending_errors.clear();
        self.pending_errors.append(&mut self.defaults_errors);
        self.register_queries(result);
        self.register_mutations(result);
        // Register entries before evaluating the tree so query references read
        // their defaults (not null) on the first finished render.
        self.apply_query_nodes();
        self.refresh_tree();
        self.publish_errors();
        self.update.changed = true;
    }

    fn publish_errors(&mut self) {
        let mut all = std::mem::take(&mut self.pending_errors);
        all.extend(self.invalid_intervals.iter().cloned());
        let errors: Arc<[OpenUiError]> = all.into();
        let changed = !errors_equal(&self.published_errors, &errors);
        if changed {
            self.published_errors = errors;
        }
        self.update.errors = self.published_errors.clone();
        self.update.changed |= changed;
    }

    fn streaming_update(&mut self) -> Update {
        if !self.streaming {
            return self.update.clone();
        }
        self.update.errors = self.published_errors.clone();
        self.update.streaming = true;
        let result = self.parser.result().clone();
        self.program = Some(result.clone());
        self.pending_errors.clear();
        self.refresh_tree();
        self.update.changed = true;
        self.update.clone()
    }

    fn refresh_tree(&mut self) {
        let Some(program) = self.program.clone() else {
            self.tree = None;
            return;
        };
        let (tree, errors) = evaluate_program(self, &program);
        self.pending_errors.extend(errors);
        self.tree = tree;
        self.update.tree = self.tree.clone();
    }

    fn set_changed(&mut self, changed: bool) {
        if changed {
            self.update.changed = true;
            self.effects.push(Effect::Redraw);
        }
    }

    // ── State ───────────────────────────────────────────────────────────────

    /// Sets a `$name` value. Returns the update; query reruns are queued.
    pub fn set_state(&mut self, name: &str, value: Value) -> Update {
        self.update.changed = false;
        // A user write wins over restored state on every later parse.
        self.persisted.shift_remove(name);
        let changed = self.store.set(name.to_owned(), value);
        if changed {
            self.after_state_change();
        }
        self.finish_update()
    }

    /// Restores persisted `$name` values.
    ///
    /// Persisted keys win over declared defaults on this and every later parse,
    /// until a user write touches the key. Applies immediately, like
    /// `OpenUiState` restore.
    pub fn restore_state(&mut self, persisted: PropMap) -> Update {
        self.update.changed = false;
        self.persisted = persisted;
        let defaults = self.defaults.clone();
        if self.store.initialize(&defaults, &self.persisted) {
            self.rebuild_query_nodes();
            self.apply_query_nodes();
            self.refresh_tree();
            self.set_changed(true);
        }
        self.finish_update()
    }

    /// The current page state as a JSON object value.
    pub fn state_snapshot(&self) -> Value {
        Value::object(self.store.snapshot().clone())
    }

    /// The store.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Mutable store access, for hosts that batch writes.
    pub fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }

    // ── Forms ───────────────────────────────────────────────────────────────

    /// The form registry.
    pub fn forms(&self) -> &FormRegistry {
        &self.forms
    }

    /// Mutable form registry access.
    pub fn forms_mut(&mut self) -> &mut FormRegistry {
        &mut self.forms
    }

    /// Sets a page (`None`) or form field value.
    pub fn set_field(
        &mut self,
        form: Option<&str>,
        field: &str,
        value: Value,
        component_type: &str,
    ) -> Update {
        self.update.changed = false;
        self.forms.set_field(
            form,
            field,
            FieldValue {
                value,
                component_type: component_type.into(),
            },
        );
        self.finish_update()
    }

    /// Removes a page or form field.
    pub fn clear_field(&mut self, form: Option<&str>, field: &str) {
        self.forms.clear_field(form, field);
    }

    /// Registers validation rules for a field.
    pub fn register_field(&mut self, form: Option<&str>, field: &str, rules: Value) {
        self.forms.register_rules(form, field, &rules);
    }

    /// Removes a field registration and its rules.
    pub fn unregister_field(&mut self, form: Option<&str>, field: &str) {
        self.forms.clear_field(form, field);
        self.forms.unregister_rules(form, field);
    }

    /// Validates one field.
    pub fn validate_field(&self, form: Option<&str>, field: &str) -> Option<String> {
        self.forms.validate_field(form, field)
    }

    /// Validates one form scope.
    pub fn validate_form(&self, form: Option<&str>) -> Vec<(String, String)> {
        self.forms.validate_form(form)
    }

    /// The event form-state payload for a scope.
    pub fn form_payload(&self, form: Option<&str>) -> PropMap {
        self.forms.payload(form, &self.store)
    }

    // ── Effects ─────────────────────────────────────────────────────────────

    /// Drains queued effects.
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// The number of queued effects.
    pub fn effect_count(&self) -> usize {
        self.effects.len()
    }

    fn finish_update(&mut self) -> Update {
        self.update.streaming = self.streaming;
        self.update.tree = self.tree.clone();
        self.update.clone()
    }
}

/// Evaluates the entry into a rendered tree with the current state, query
/// results, and mutation results.
///
/// This is the one place the runtime hands control to the evaluator. The
/// materializer and evaluator own lowering, schema recovery, and prop
/// evaluation; the runtime supplies the live store and result maps.
fn evaluate_program(
    runtime: &Runtime,
    program: &ParseResult,
) -> (Option<Arc<ElementNode>>, Vec<OpenUiError>) {
    runtime.with_evaluator(program, runtime.streaming, |evaluator| {
        let output = evaluator.evaluate_entry();
        (output.root, output.errors)
    })
}

fn errors_equal(left: &[OpenUiError], right: &[OpenUiError]) -> bool {
    left.len() == right.len() && left.iter().zip(right).all(|(a, b)| a == b)
}

/// Canonical JSON text for a cache key: object keys are sorted at every
/// level (UTF-16 code-unit order), arrays keep order, and non-JSON numbers
/// are spelled out so they cannot collide.
pub fn canonical_args_json(value: &Value) -> String {
    let mut output = String::new();
    write_canonical(value, &mut output, 0, 1_000_000);
    output
}

fn write_canonical(value: &Value, output: &mut String, depth: usize, budget: usize) {
    if output.len() >= budget || depth > 128 {
        output.push_str("null");
        return;
    }
    match value {
        Value::Undefined => output.push_str("\"__undefined__\""),
        Value::Null => output.push_str("null"),
        Value::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
        Value::Number(number) if number.is_nan() => output.push_str("\"__NaN__\""),
        Value::Number(number) if *number == f64::INFINITY => output.push_str("\"__Inf__\""),
        Value::Number(number) if *number == f64::NEG_INFINITY => output.push_str("\"__-Inf__\""),
        Value::Number(number) => output.push_str(&js::number_to_string(*number)),
        Value::String(text) => {
            output.push_str(&crate::ordered::OrderedJson::String(text.to_string()).to_json_string())
        }
        Value::Array(items) => {
            output.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_canonical(item, output, depth + 1, budget);
            }
            output.push(']');
        }
        Value::Object(object) => {
            let mut entries: Vec<_> = object.iter().collect();
            entries.sort_by(|(left, _), (right, _)| utf16_cmp(left, right));
            output.push('{');
            for (index, (key, item)) in entries.into_iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                output.push_str(&crate::ordered::OrderedJson::String(key.clone()).to_json_string());
                output.push(':');
                write_canonical(item, output, depth + 1, budget);
            }
            output.push('}');
        }
        Value::Element(element) => {
            let mut object = PropMap::new();
            object.insert("type".to_owned(), Value::string(element.type_name.clone()));
            object.insert("props".to_owned(), Value::object(element.props.clone()));
            write_canonical(&Value::object(object), output, depth + 1, budget);
        }
        Value::Plan(plan) => {
            let mut steps = Vec::new();
            for step in &plan.steps {
                let mut object = PropMap::new();
                match step {
                    ActionStep::Run {
                        statement_id,
                        ref_type,
                    } => {
                        object.insert("type".to_owned(), Value::string("run"));
                        object.insert(
                            "statementId".to_owned(),
                            Value::string(statement_id.clone()),
                        );
                        object.insert("refType".to_owned(), Value::string(ref_type.as_str()));
                    }
                    ActionStep::ContinueConversation { message, context } => {
                        object.insert("type".to_owned(), Value::string("continue_conversation"));
                        object.insert("message".to_owned(), message.clone());
                        if let Some(context) = context {
                            object.insert("context".to_owned(), context.clone());
                        }
                    }
                    ActionStep::OpenUrl { url } => {
                        object.insert("type".to_owned(), Value::string("open_url"));
                        object.insert("url".to_owned(), Value::string(url.clone()));
                    }
                    ActionStep::Set { target, .. } => {
                        object.insert("type".to_owned(), Value::string("set"));
                        object.insert("target".to_owned(), Value::string(target.clone()));
                    }
                    ActionStep::Reset { targets } => {
                        object.insert("type".to_owned(), Value::string("reset"));
                        object.insert(
                            "targets".to_owned(),
                            Value::array(
                                targets
                                    .iter()
                                    .map(|target| Value::string(target.clone()))
                                    .collect(),
                            ),
                        );
                    }
                    ActionStep::CustomAction { name, params } => {
                        object.insert("type".to_owned(), Value::string("custom_action"));
                        object.insert("name".to_owned(), Value::string(name.clone()));
                        object.insert("params".to_owned(), Value::object(params.clone()));
                    }
                }
                steps.push(Value::object(object));
            }
            write_canonical(&Value::array(steps), output, depth + 1, budget);
        }
        Value::Binding(binding) => {
            output.push_str("{\"$binding\":");
            output.push_str(
                &crate::ordered::OrderedJson::String(binding.target.to_string()).to_json_string(),
            );
            output.push('}');
        }
        Value::Expression(_) => output.push_str("null"),
    }
}

fn utf16_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    let mut left = left.encode_utf16();
    let mut right = right.encode_utf16();
    loop {
        match (left.next(), right.next()) {
            (Some(a), Some(b)) => match a.cmp(&b) {
                std::cmp::Ordering::Equal => continue,
                other => return other,
            },
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
        }
    }
}

impl Runtime {
    // ── State defaults ──────────────────────────────────────────────────────

    /// Evaluates declared state defaults with a restricted context.
    fn evaluate_state_defaults(&mut self, result: &ParseResult) -> PropMap {
        let mut evaluator = Evaluator::new(&self.library, result);
        let defaults = evaluator.evaluate_state_defaults();
        self.defaults_errors
            .extend(evaluator.errors().iter().cloned());
        defaults.into_iter().collect()
    }

    fn query_results_map(&self) -> IndexMap<String, Value> {
        let mut results = IndexMap::new();
        if let Some(program) = &self.program {
            for statement in &program.statements {
                if statement.kind != StatementKind::Query {
                    continue;
                }
                let value = self
                    .queries
                    .get(statement.id.as_ref())
                    .map_or(Value::Null, |entry| self.get_result(entry));
                results.insert(statement.id.to_string(), value);
            }
        }
        results
    }

    fn mutation_results_map(&self) -> IndexMap<String, Value> {
        self.mutations
            .iter()
            .map(|(id, entry)| (id.to_string(), entry.result.value()))
            .collect()
    }

    fn with_evaluator<R>(
        &self,
        program: &ParseResult,
        partial: bool,
        callback: impl FnOnce(&mut Evaluator<'_>) -> R,
    ) -> R {
        let state = self.store.snapshot().clone();
        let queries = self.query_results_map();
        let mutations = self.mutation_results_map();
        let host: &eval::HostFunction<'_> = &|name, args| match self.functions.get(name) {
            Some(function) => function(name, args),
            None => Err(format!("unknown function \"{name}\"")),
        };
        let mut evaluator = Evaluator::new(&self.library, program)
            .with_state(&state)
            .with_query_results(&queries)
            .with_mutation_results(&mutations)
            .with_host_function(host)
            .with_partial(partial);
        callback(&mut evaluator)
    }

    /// The state values applied by `initialize`: defaults plus persisted wins.
    fn evaluate_state(&self, _result: &ParseResult) -> PropMap {
        self.defaults.clone()
    }

    /// Re-evaluates the tree and query inputs after a state write.
    fn after_state_change(&mut self) {
        self.rebuild_query_nodes();
        self.apply_query_nodes();
        self.refresh_tree();
        self.set_changed(true);
    }

    // ── Queries ─────────────────────────────────────────────────────────────

    fn build_query_node(&self, statement: &Statement) -> Option<(QueryNode, Vec<OpenUiError>)> {
        let Expr::Call {
            name,
            args,
            prefixed: false,
            ..
        } = statement.expr.as_ref()
        else {
            return None;
        };
        if name != "Query" {
            return None;
        }
        let program = self.program.clone()?;
        let (evaluated, errors) = self.with_evaluator(&program, false, |evaluator| {
            let evaluated = evaluator.evaluate_query_call(statement.id.as_ref());
            (evaluated, evaluator.errors().to_vec())
        });
        let evaluated = evaluated?;
        let mut errors = errors;
        for error in &mut errors {
            if error.statement_id.is_none() {
                error.statement_id = Some(statement.id.to_string());
            }
        }
        let tool_name: Arc<str> = Arc::from(evaluated.tool);
        let evaluated_args = evaluated.args;
        let defaults = evaluated.defaults;
        let refresh_interval = evaluated.refresh;
        // Aliases can hide state and query reads: collect from the lowered
        // argument ASTs, not the raw statement. Upstream materializes the
        // query's arguments and scans only the tool and args (parser.ts:196).
        let mut materializer = Materializer::new(&self.library, &program, false);
        let lowered_args: Vec<Expr> = args
            .iter()
            .map(|argument| materializer.materialize_expression(argument))
            .collect();
        let mut deps = PropMap::new();
        let mut dep_exprs: Vec<&Expr> = Vec::new();
        if let Some(argument) = lowered_args.get(1) {
            collect_state_refs_in(argument, &mut dep_exprs);
        }
        for expression in dep_exprs {
            if let Expr::StateRef(name) = expression {
                deps.insert(
                    name.clone(),
                    self.store.get(name).cloned().unwrap_or(Value::Null),
                );
            }
        }
        let mut wait_for: Vec<Arc<str>> = Vec::new();
        for expression in lowered_args.iter().take(2) {
            collect_query_refs(self, expression, &mut wait_for);
        }
        wait_for.retain(|id| id.as_ref() != statement.id.as_ref());
        wait_for.sort();
        wait_for.dedup();
        let deps = if deps.is_empty() { None } else { Some(deps) };
        let cache_key: Arc<str> = Arc::from(format!(
            "{tool_name}::{}",
            canonical_args_json(&evaluated_args)
        ));
        Some((
            QueryNode {
                statement_id: statement.id.clone(),
                tool_name,
                args: evaluated_args,
                defaults,
                deps,
                refresh_interval,
                complete: true,
                wait_for: if wait_for.is_empty() {
                    None
                } else {
                    Some(wait_for)
                },
                cache_key,
            },
            errors,
        ))
    }

    fn eval_runtime_expr(&self, expression: &Expr) -> Value {
        let Some(program) = self.program.clone() else {
            return Value::Null;
        };
        self.with_evaluator(&program, false, |evaluator| {
            evaluator.evaluate_expr(expression)
        })
    }

    fn register_queries(&mut self, result: &ParseResult) {
        let mut nodes = IndexMap::new();
        for statement in &result.statements {
            if statement.kind != StatementKind::Query {
                continue;
            }
            if let Some((node, errors)) = self.build_query_node(statement) {
                self.pending_errors.extend(errors);
                nodes.insert(node.statement_id.clone(), node);
            }
        }
        let cycles = find_query_cycles(&nodes);
        for id in &cycles {
            if let Some(node) = nodes.get(id) {
                self.pending_errors.push(
                    OpenUiError::runtime(
                        OpenUiErrorCode::QueryCycle,
                        format!(
                            "Query \"{}\" reads its own result; it does not run",
                            node.statement_id
                        ),
                    )
                    .with_statement_id(node.statement_id.to_string()),
                );
            }
        }
        self.cycle_queries = cycles;
        self.nodes = nodes;
    }

    fn rebuild_query_nodes(&mut self) {
        let Some(program) = self.program.clone() else {
            return;
        };
        let mut nodes = IndexMap::new();
        for statement in &program.statements {
            if statement.kind != StatementKind::Query {
                continue;
            }
            if let Some((node, _errors)) = self.build_query_node(statement) {
                nodes.insert(node.statement_id.clone(), node);
            }
        }
        self.nodes = nodes;
    }

    fn register_mutations(&mut self, result: &ParseResult) {
        let mut mutations = IndexMap::new();
        for statement in &result.statements {
            if statement.kind != StatementKind::Mutation {
                continue;
            }
            let Some((tool_name, _args, errors)) = self.mutation_parts_with_errors(statement)
            else {
                continue;
            };
            self.pending_errors.extend(errors);
            mutations.insert(
                statement.id.clone(),
                MutationEntry {
                    tool_name,
                    result: MutationResult::idle(),
                    error: None,
                },
            );
        }
        self.mutations = mutations;
    }

    fn mutation_parts(&self, statement: &Statement) -> Option<(Arc<str>, Value)> {
        self.mutation_parts_with_errors(statement)
            .map(|(tool_name, args, _errors)| (tool_name, args))
    }

    fn mutation_parts_with_errors(
        &self,
        statement: &Statement,
    ) -> Option<(Arc<str>, Value, Vec<OpenUiError>)> {
        let Expr::Call {
            name,
            prefixed: false,
            ..
        } = statement.expr.as_ref()
        else {
            return None;
        };
        if name != "Mutation" {
            return None;
        }
        let program = self.program.clone()?;
        let (evaluated, errors) = self.with_evaluator(&program, false, |evaluator| {
            let evaluated = evaluator.evaluate_mutation_call(statement.id.as_ref());
            (evaluated, evaluator.errors().to_vec())
        });
        let evaluated = evaluated?;
        let mut errors = errors;
        for error in &mut errors {
            if error.statement_id.is_none() {
                error.statement_id = Some(statement.id.to_string());
            }
        }
        Some((Arc::from(evaluated.tool), evaluated.args, errors))
    }

    fn apply_query_nodes(&mut self) {
        let active: HashSet<Arc<str>> = self.nodes.keys().cloned().collect();
        let removed: Vec<Arc<str>> = self
            .queries
            .keys()
            .filter(|id| !active.contains(*id))
            .cloned()
            .collect();
        for id in removed {
            if let Some(entry) = self.queries.shift_remove(&id) {
                self.cleanup_cache_entry(&entry.cache_key);
                if let Some(prev) = &entry.prev_cache_key {
                    self.cleanup_cache_entry(prev);
                }
            }
        }

        let mut polling = 0_usize;
        let nodes = self.nodes.clone();
        for (id, node) in &nodes {
            if !node.complete {
                continue;
            }
            let is_cycle = self.cycle_queries.contains(id);
            let existing = self.queries.contains_key(id);
            if existing {
                if let Some(entry) = self.queries.get_mut(id) {
                    if entry.cache_key != node.cache_key {
                        entry.prev_cache_key = Some(entry.cache_key.clone());
                    }
                    entry.tool_name = node.tool_name.clone();
                    entry.args = node.args.clone();
                    entry.defaults = node.defaults.clone();
                    entry.cache_key = node.cache_key.clone();
                }
            } else {
                self.queries.insert(
                    id.clone(),
                    QueryEntry {
                        tool_name: node.tool_name.clone(),
                        args: node.args.clone(),
                        defaults: node.defaults.clone(),
                        cache_key: node.cache_key.clone(),
                        prev_cache_key: None,
                        loading: false,
                        ever_fetched: false,
                        refresh_interval: 0.0,
                        needs_refetch: false,
                        waiting: false,
                        wait_for: node.wait_for.clone(),
                        error: None,
                        cycle: is_cycle,
                        pending: false,
                        fetch_key: None,
                        armed: false,
                    },
                );
            }

            let waiting = node
                .wait_for
                .as_ref()
                .is_some_and(|deps| deps.iter().any(|dep| self.get_data_by_id(dep).is_none()));
            let Some(entry) = self.queries.get_mut(id) else {
                continue;
            };
            entry.wait_for = node.wait_for.clone();
            entry.cycle = is_cycle;
            entry.waiting = waiting;
            if entry.waiting || entry.cycle {
                continue;
            }
            let settled = self
                .cache
                .get(node.cache_key.as_ref())
                .is_some_and(|cache| cache.data.is_some() || cache.failed);
            let in_flight = self
                .cache
                .get(node.cache_key.as_ref())
                .is_some_and(|cache| cache.in_flight);
            if !settled && !entry.pending && !in_flight {
                self.start_fetch(id);
            }

            let (seconds, invalid) = poll_interval(node.refresh_interval);
            if invalid
                && !self
                    .invalid_intervals
                    .iter()
                    .any(|error| error.statement_id.as_deref() == Some(id.as_ref()))
            {
                self.invalid_intervals.push(
                    OpenUiError::runtime(
                        OpenUiErrorCode::RuntimeError,
                        format!(
                            "Query \"{id}\" refresh interval must be a positive number of seconds"
                        ),
                    )
                    .with_statement_id(id.to_string()),
                );
            }
            let Some(entry) = self.queries.get_mut(id) else {
                continue;
            };
            if seconds != entry.refresh_interval {
                entry.refresh_interval = seconds;
                let already_armed = entry.armed;
                if seconds > 0.0 {
                    if polling >= MAX_POLLING_QUERIES {
                        if !self.poll_limit_reported {
                            self.poll_limit_reported = true;
                            self.invalid_intervals.push(
                                OpenUiError::runtime(
                                    OpenUiErrorCode::SizeLimit,
                                    format!(
                                        "At most {MAX_POLLING_QUERIES} queries may poll; \"{id}\" fetches once without polling"
                                    ),
                                )
                                .with_statement_id(id.to_string()),
                            );
                        }
                        if let Some(entry) = self.queries.get_mut(id) {
                            entry.refresh_interval = 0.0;
                            entry.armed = false;
                        }
                    } else {
                        polling += 1;
                        // A live host timer already covers this query; arming
                        // again would create a second, independent timer.
                        if !already_armed {
                            self.effects.push(Effect::Wake {
                                query: id.clone(),
                                after: Duration::from_secs_f64(seconds),
                            });
                            if let Some(entry) = self.queries.get_mut(id) {
                                entry.armed = true;
                            }
                        }
                    }
                }
            } else if seconds > 0.0 {
                polling += 1;
            }
        }
    }

    fn start_fetch(&mut self, id: &Arc<str>) {
        let Some(entry) = self.queries.get(id) else {
            return;
        };
        if entry.loading || entry.pending {
            if let Some(entry) = self.queries.get_mut(id) {
                entry.needs_refetch = true;
            }
            return;
        }
        let cache_key = entry.cache_key.clone();
        let tool = entry.tool_name.clone();
        let args = entry.args.clone();
        if let Some(cache) = self.cache.get_mut(cache_key.as_ref()) {
            cache.in_flight = true;
        } else {
            self.cache.insert(
                cache_key.clone(),
                CacheEntry {
                    data: None,
                    in_flight: true,
                    failed: false,
                },
            );
        }
        if let Some(entry) = self.queries.get_mut(id) {
            entry.loading = true;
            entry.pending = true;
            entry.fetch_key = Some(cache_key);
            entry.cycle = false;
        }
        self.effects.push(Effect::Fetch {
            query: id.clone(),
            tool,
            args,
        });
    }

    fn cleanup_cache_entry(&mut self, key: &str) {
        let in_use = self.queries.values().any(|entry| {
            entry.cache_key.as_ref() == key || entry.prev_cache_key.as_deref() == Some(key)
        });
        if !in_use {
            self.cache.remove(key);
        }
    }

    fn get_data_by_id(&self, id: &str) -> Option<Value> {
        let entry = self.queries.get(id)?;
        self.get_data(entry)
    }

    fn get_data(&self, entry: &QueryEntry) -> Option<Value> {
        let data = self
            .cache
            .get(entry.cache_key.as_ref())
            .and_then(|cache| cache.data.clone());
        if data.is_some() {
            return data;
        }
        entry
            .prev_cache_key
            .as_ref()
            .and_then(|key| self.cache.get(key.as_ref()))
            .and_then(|cache| cache.data.clone())
    }

    fn get_result(&self, entry: &QueryEntry) -> Value {
        self.get_data(entry)
            .unwrap_or_else(|| entry.defaults.clone())
    }

    fn is_pending(&self, id: &str, seen: &mut HashSet<String>) -> bool {
        let Some(entry) = self.queries.get(id) else {
            return false;
        };
        if !seen.insert(id.to_owned()) {
            return false;
        }
        entry.loading
            || (entry.waiting
                && entry
                    .wait_for
                    .as_ref()
                    .is_some_and(|deps| deps.iter().any(|dep| self.is_pending(dep, seen))))
    }

    /// Delivers a query tool result. Stale results are discarded.
    pub fn deliver_query(&mut self, id: QueryId, result: Result<Value, ToolError>) -> Update {
        self.update.changed = false;
        let Some(entry) = self.queries.get(&id).cloned() else {
            return self.finish_update();
        };
        let Some(fetch_key) = entry.fetch_key.clone() else {
            return self.finish_update();
        };
        if !entry.pending {
            return self.finish_update();
        }
        if entry.cache_key != fetch_key {
            // The inputs changed while this fetch was in flight: the result is
            // stale. Do not store it under the new key; fetch the new key.
            if let Some(cache) = self.cache.get_mut(fetch_key.as_ref()) {
                cache.in_flight = false;
            }
            if let Some(current) = self.queries.get_mut(&id) {
                current.loading = false;
                current.pending = false;
                current.fetch_key = None;
            }
            self.apply_query_nodes();
            self.rearm_polling(&id);
            return self.finish_update();
        }
        if let Some(cache) = self.cache.get_mut(fetch_key.as_ref()) {
            cache.in_flight = false;
        }
        let mut tree_changed = false;
        match result {
            Ok(value) => {
                let value = if value.is_undefined() {
                    Value::Null
                } else {
                    value
                };
                if let Some(cache) = self.cache.get_mut(fetch_key.as_ref()) {
                    cache.data = Some(value);
                    cache.failed = false;
                }
                if let Some(entry) = self.queries.get_mut(&id) {
                    entry.loading = false;
                    entry.pending = false;
                    entry.ever_fetched = true;
                    entry.needs_refetch = false;
                }
                let shared: Vec<Arc<str>> = self
                    .queries
                    .iter()
                    .filter(|(_, other)| other.cache_key == entry.cache_key)
                    .map(|(sid, _)| sid.clone())
                    .collect();
                for sid in shared {
                    if let Some(other) = self.queries.get_mut(&sid) {
                        other.error = None;
                    }
                }
                if let Some(entry) = self.queries.get_mut(&id) {
                    if let Some(prev) = entry.prev_cache_key.take() {
                        if prev != entry.cache_key {
                            self.cleanup_cache_entry(&prev);
                        }
                    }
                }
                tree_changed = true;
            }
            Err(error) => {
                if let Some(cache) = self.cache.get_mut(fetch_key.as_ref()) {
                    cache.failed = true;
                }
                let message = match error.code {
                    OpenUiErrorCode::ToolNotFound => {
                        format!("Query tool \"{}\" not found", entry.tool_name)
                    }
                    OpenUiErrorCode::McpError => format!(
                        "Query \"{}\" returned an error: {}",
                        entry.tool_name, error.message
                    ),
                    _ => format!("Query \"{}\" failed: {}", entry.tool_name, error.message),
                };
                let diagnostic =
                    OpenUiError::new(OpenUiErrorSource::Query, error.code, message.clone())
                        .with_statement_id(id.to_string())
                        .with_component("Query")
                        .with_tool_name(entry.tool_name.to_string());
                let shared: Vec<Arc<str>> = self
                    .queries
                    .iter()
                    .filter(|(_, other)| other.cache_key == entry.cache_key)
                    .map(|(sid, _)| sid.clone())
                    .collect();
                for sid in shared {
                    if let Some(other) = self.queries.get_mut(&sid) {
                        other.error = Some(diagnostic.clone());
                        other.loading = false;
                        other.pending = false;
                    }
                }
            }
        }
        if tree_changed {
            self.rebuild_query_nodes();
            self.apply_query_nodes();
            self.refresh_tree();
        }
        self.rearm_polling(&id);
        self.set_changed(true);
        self.maybe_refetch(&id);
        self.finish_update()
    }

    /// Re-arms a polling query's timer after a fetch settles.
    ///
    /// Upstream uses a recurring `setInterval`; the headless runtime models
    /// one timer at a time, so each settled fetch queues the next `Wake`.
    fn rearm_polling(&mut self, id: &Arc<str>) {
        let Some(entry) = self.queries.get(id) else {
            return;
        };
        if entry.refresh_interval <= 0.0 || entry.waiting || entry.cycle || entry.armed {
            return;
        }
        let after = Duration::from_secs_f64(entry.refresh_interval);
        self.effects.push(Effect::Wake {
            query: id.clone(),
            after,
        });
        if let Some(entry) = self.queries.get_mut(id) {
            entry.armed = true;
        }
    }

    fn maybe_refetch(&mut self, id: &Arc<str>) {
        let refetch = self
            .queries
            .get(id)
            .is_some_and(|entry| entry.needs_refetch && !entry.waiting && !entry.cycle);
        if refetch {
            if let Some(entry) = self.queries.get_mut(id) {
                entry.needs_refetch = false;
            }
            self.start_fetch(id);
        }
    }

    /// Delivers a mutation tool result and resumes a waiting action plan on success.
    pub fn deliver_mutation(&mut self, id: MutationId, result: Result<Value, ToolError>) -> Update {
        self.update.changed = false;
        let Some(entry) = self.mutations.get_mut(&id) else {
            return self.finish_update();
        };
        if entry.result.status != MutationStatus::Loading {
            return self.finish_update();
        }
        let mut success = false;
        match result {
            Ok(value) => {
                let value = if value.is_undefined() {
                    Value::Null
                } else {
                    value
                };
                entry.result = MutationResult {
                    status: MutationStatus::Success,
                    data: value,
                    error: Value::Null,
                };
                entry.error = None;
                success = true;
            }
            Err(error) => {
                entry.result = MutationResult {
                    status: MutationStatus::Error,
                    data: Value::Null,
                    error: Value::string(error.message.clone()),
                };
                let message = match error.code {
                    OpenUiErrorCode::ToolNotFound => {
                        format!("Mutation tool \"{}\" not found", entry.tool_name)
                    }
                    OpenUiErrorCode::McpError => format!(
                        "Mutation \"{}\" returned an error: {}",
                        entry.tool_name, error.message
                    ),
                    _ => format!("Mutation \"{}\" failed: {}", entry.tool_name, error.message),
                };
                entry.error = Some(
                    OpenUiError::new(OpenUiErrorSource::Mutation, error.code, message)
                        .with_statement_id(id.to_string())
                        .with_component("Mutation")
                        .with_tool_name(entry.tool_name.to_string()),
                );
            }
        }

        let continuation = self
            .awaiting
            .take()
            .filter(|awaiting| awaiting.mutation == id && awaiting.generation == self.generation);
        self.refresh_tree();
        self.set_changed(true);
        if success {
            if let Some(awaiting) = continuation {
                let mut effects = Vec::new();
                let outcome = self.run_steps(
                    &awaiting.remaining,
                    awaiting.form_name.as_ref(),
                    &mut effects,
                );
                self.awaiting = match outcome {
                    RunOutcome::Continue => None,
                    RunOutcome::Await(awaiting) => Some(awaiting),
                };
                if effects
                    .iter()
                    .any(|effect| matches!(effect, Effect::Redraw))
                {
                    self.refresh_queries_after_action();
                    self.refresh_tree();
                }
                self.effects.extend(effects);
            }
        }
        self.finish_update()
    }

    /// Wakes a polling query and queues its next fetch.
    pub fn wake(&mut self, id: QueryId) -> Update {
        self.update.changed = false;
        if let Some(entry) = self.queries.get_mut(&id) {
            entry.armed = false;
        }
        if self.queries.contains_key(&id) {
            self.start_fetch(&id);
        }
        self.finish_update()
    }

    /// Retries a failed query, clearing its error and queueing a fresh fetch.
    ///
    /// Queries that are currently in flight, waiting on dependencies, or part
    /// of a cycle are left untouched.
    pub fn retry_query(&mut self, id: QueryId) -> Update {
        self.update.changed = false;
        let Some(entry) = self.queries.get(&id).cloned() else {
            return self.finish_update();
        };
        if entry.pending || entry.waiting || entry.cycle {
            return self.finish_update();
        }
        if let Some(cache) = self.cache.get_mut(entry.cache_key.as_ref()) {
            cache.failed = false;
        }
        let shared: Vec<Arc<str>> = self
            .queries
            .iter()
            .filter(|(_, other)| other.cache_key == entry.cache_key)
            .map(|(sid, _)| sid.clone())
            .collect();
        for sid in shared {
            if let Some(other) = self.queries.get_mut(&sid) {
                other.error = None;
            }
        }
        self.start_fetch(&id);
        self.set_changed(true);
        self.finish_update()
    }

    /// The observable state of one query.
    pub fn query_state(&self, id: QueryId) -> QueryStateView {
        let Some(entry) = self.queries.get(&id) else {
            return QueryStateView::default();
        };
        let mut seen = HashSet::new();
        let pending = self.is_pending(&id, &mut seen);
        let errors = entry.error.iter().cloned().collect();
        QueryStateView {
            loading: pending && !entry.ever_fetched,
            refetching: pending && entry.ever_fetched,
            errors,
            can_retry: entry.error.as_ref().is_some_and(|_| !entry.pending),
        }
    }

    /// The current mutation result, when the statement is registered.
    pub fn mutation_result(&self, id: &str) -> Option<MutationResult> {
        self.mutations.get(id).map(|entry| entry.result.clone())
    }

    /// Whether any query is loading.
    pub fn any_query_loading(&self) -> bool {
        self.queries.keys().any(|id| {
            let mut seen = HashSet::new();
            self.is_pending(id, &mut seen)
        })
    }

    /// Rebuilds query inputs after an action changed state and queues refetches.
    fn refresh_queries_after_action(&mut self) {
        self.rebuild_query_nodes();
        self.apply_query_nodes();
    }

    // ── Actions ─────────────────────────────────────────────────────────────

    /// Runs an action plan synchronously.
    ///
    /// `@Set`/`@Reset` write the store immediately so later steps see the new
    /// value. The first `@Run(mutation)` stores a continuation and returns;
    /// `deliver_mutation` resumes it. `@Run(query)` emits a fetch and never
    /// stops the plan. Events are returned as [`Effect::Event`] and are also
    /// queued for [`Runtime::take_effects`].
    pub fn run_action(&mut self, plan: &ActionPlan, context: ActionContext) -> Vec<Effect> {
        self.update.changed = false;
        let mut effects = Vec::new();
        let outcome = self.run_steps(&plan.steps, context.form_name.as_ref(), &mut effects);
        if let RunOutcome::Await(awaiting) = outcome {
            self.awaiting = Some(awaiting);
        }
        if effects
            .iter()
            .any(|effect| matches!(effect, Effect::Redraw))
        {
            self.update.changed = true;
            self.refresh_queries_after_action();
            self.refresh_tree();
        }
        self.effects.extend(effects.iter().cloned());
        effects
    }

    fn run_steps(
        &mut self,
        steps: &[ActionStep],
        form_name: Option<&Arc<str>>,
        effects: &mut Vec<Effect>,
    ) -> RunOutcome {
        let mut state_changed = false;
        for (index, step) in steps.iter().enumerate() {
            match step {
                ActionStep::Run {
                    statement_id,
                    ref_type,
                } => match ref_type {
                    RunRefType::Query => {
                        let runnable = self
                            .queries
                            .get(statement_id)
                            .is_some_and(|entry| !entry.waiting && !entry.cycle);
                        if runnable {
                            self.start_fetch(&statement_id.clone());
                        }
                    }
                    RunRefType::Mutation => {
                        let Some(statement) = self.find_statement(statement_id) else {
                            return RunOutcome::Continue;
                        };
                        let Some((tool, args)) = self.mutation_parts(statement) else {
                            return RunOutcome::Continue;
                        };
                        let loading = self
                            .mutations
                            .get(statement_id)
                            .is_some_and(|entry| entry.result.status == MutationStatus::Loading);
                        if loading {
                            // A second run while loading is rejected and stops the plan.
                            return RunOutcome::Continue;
                        }
                        if let Some(entry) = self.mutations.get_mut(statement_id) {
                            entry.result = MutationResult {
                                status: MutationStatus::Loading,
                                data: Value::Null,
                                error: Value::Null,
                            };
                            entry.error = None;
                        } else {
                            self.mutations.insert(
                                statement_id.clone(),
                                MutationEntry {
                                    tool_name: tool.clone(),
                                    result: MutationResult {
                                        status: MutationStatus::Loading,
                                        data: Value::Null,
                                        error: Value::Null,
                                    },
                                    error: None,
                                },
                            );
                        }
                        effects.push(Effect::RunMutation {
                            mutation: statement_id.clone(),
                            tool,
                            args,
                        });
                        self.refresh_tree();
                        effects.push(Effect::Redraw);
                        return RunOutcome::Await(AwaitingMutation {
                            mutation: statement_id.clone(),
                            remaining: steps[index + 1..].to_vec(),
                            generation: self.generation,
                            form_name: form_name.cloned(),
                        });
                    }
                },
                ActionStep::ContinueConversation { message, context } => {
                    let mut params = IndexMap::new();
                    if let Some(context) = context {
                        params.insert("context".to_owned(), context.clone());
                    }
                    effects.push(Effect::Event(self.make_event(
                        "continue_conversation",
                        params,
                        js::to_js_string(message),
                        form_name,
                    )));
                }
                ActionStep::OpenUrl { url } => {
                    if is_http_url(url) {
                        let mut params = IndexMap::new();
                        params.insert("url".to_owned(), Value::string(url.clone()));
                        effects.push(Effect::Event(self.make_event(
                            "open_url",
                            params,
                            String::new(),
                            form_name,
                        )));
                    }
                }
                ActionStep::Set { target, value } => {
                    let evaluated = self.eval_runtime_expr(value);
                    self.persisted.shift_remove(target.as_ref());
                    if self.store.set(target.clone(), evaluated) {
                        state_changed = true;
                    }
                }
                ActionStep::Reset { targets } => {
                    for target in targets {
                        let default = self.defaults.get(target.as_ref()).cloned();
                        self.persisted.shift_remove(target.as_ref());
                        if self.store.reset(target, default.as_ref()) {
                            state_changed = true;
                        }
                    }
                }
                ActionStep::CustomAction { name, params } => {
                    effects.push(Effect::Event(self.make_event(
                        name.as_ref(),
                        params.clone(),
                        String::new(),
                        form_name,
                    )));
                }
            }
        }
        if state_changed {
            effects.push(Effect::Redraw);
        }
        RunOutcome::Continue
    }

    fn find_statement(&self, id: &str) -> Option<&Statement> {
        let program = self.program.as_ref()?;
        let index = program.statement_index.get(id)?;
        program.statements.get(*index)
    }

    fn make_event(
        &self,
        event_type: &str,
        params: IndexMap<String, Value>,
        human_friendly_message: String,
        form_name: Option<&Arc<str>>,
    ) -> OpenUiEvent {
        let payload = self
            .forms
            .payload(form_name.map(AsRef::as_ref), &self.store);
        OpenUiEvent {
            event_type: Arc::from(event_type),
            params,
            human_friendly_message,
            form_name: form_name.cloned(),
            form_state: if payload.is_empty() {
                None
            } else {
                Some(Value::object(payload))
            },
        }
    }

    /// The first Button action plan found in the published tree.
    ///
    /// Hosts normally read plans from the rendered element; this helper keeps
    /// headless drivers and tests independent of tree shape.
    pub fn action_plan_for(&self, statement_id: &str) -> Option<Arc<ActionPlan>> {
        let tree = self.tree.as_ref()?;
        find_plan_in_element(tree, statement_id)
    }

    /// The rendered element for a statement, from the published tree.
    pub fn element_for(&self, statement_id: &str) -> Option<Arc<ElementNode>> {
        let tree = self.tree.as_ref()?;
        find_element_in_element(tree, statement_id)
    }

    /// The nearest enclosing form name for a statement, when inside one.
    pub fn form_name_for(&self, statement_id: &str) -> Option<Arc<str>> {
        let tree = self.tree.as_ref()?;
        find_form_in_element(tree, statement_id, None)
    }

    /// The action context for a rendered statement.
    pub fn context_for(&self, statement_id: &str) -> ActionContext {
        ActionContext {
            form_name: self.form_name_for(statement_id),
            component_type: self
                .element_for(statement_id)
                .map(|element| element.type_name.clone()),
        }
    }

    /// Writes a user edit through a two-way binding.
    ///
    /// The binding's expression is evaluated with `$value` set to the edit,
    /// and the result is written to the bound store key. A null write through
    /// the plain `$value` binding stores `undefined`.
    pub fn apply_binding(&mut self, binding: &Binding, value: Value) -> Update {
        let Some(program) = self.program.clone() else {
            return self.finish_update();
        };
        let evaluated = self.with_evaluator(&program, false, |evaluator| {
            evaluator.evaluate_binding_write(binding, value)
        });
        self.set_state(binding.target.as_ref(), evaluated)
    }
}

enum RunOutcome {
    Continue,
    Await(AwaitingMutation),
}

fn is_http_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn poll_interval(refresh: Option<f64>) -> (f64, bool) {
    match refresh {
        None => (0.0, false),
        Some(0.0) => (0.0, false),
        Some(value) if value.is_nan() || value < 0.0 => (0.0, true),
        Some(value) => (value.clamp(1.0, MAX_REFRESH_SECONDS), false),
    }
}

fn find_element_in_element(
    element: &Arc<ElementNode>,
    statement_id: &str,
) -> Option<Arc<ElementNode>> {
    if element.statement_id.as_deref() == Some(statement_id) {
        return Some(element.clone());
    }
    for value in element.props.values() {
        if let Some(found) = find_element_in_value(value, statement_id) {
            return Some(found);
        }
    }
    None
}

fn find_element_in_value(value: &Value, statement_id: &str) -> Option<Arc<ElementNode>> {
    match value {
        Value::Element(element) => find_element_in_element(element, statement_id),
        Value::Array(items) => items
            .iter()
            .find_map(|item| find_element_in_value(item, statement_id)),
        Value::Object(object) => object
            .values()
            .find_map(|item| find_element_in_value(item, statement_id)),
        _ => None,
    }
}

fn find_form_in_element(
    element: &Arc<ElementNode>,
    statement_id: &str,
    form: Option<Arc<str>>,
) -> Option<Arc<str>> {
    let inner = if element.type_name.as_ref() == "Form" {
        element
            .props
            .get("name")
            .and_then(Value::as_str)
            .map(Arc::from)
            .or(form.clone())
    } else {
        form.clone()
    };
    if element.statement_id.as_deref() == Some(statement_id) {
        return form;
    }
    for value in element.props.values() {
        if let Some(found) = find_form_in_value(value, statement_id, &inner) {
            return Some(found);
        }
    }
    None
}

fn find_form_in_value(
    value: &Value,
    statement_id: &str,
    form: &Option<Arc<str>>,
) -> Option<Arc<str>> {
    match value {
        Value::Element(element) => find_form_in_element(element, statement_id, form.clone()),
        Value::Array(items) => items
            .iter()
            .find_map(|item| find_form_in_value(item, statement_id, form)),
        Value::Object(object) => object
            .values()
            .find_map(|item| find_form_in_value(item, statement_id, form)),
        _ => None,
    }
}

fn find_plan_in_element(element: &Arc<ElementNode>, statement_id: &str) -> Option<Arc<ActionPlan>> {
    if element.statement_id.as_deref() == Some(statement_id) {
        for value in element.props.values() {
            if let Some(plan) = plan_in_value(value) {
                return Some(plan);
            }
        }
    }
    for value in element.props.values() {
        if let Some(found) = find_plan_in_value(value, statement_id) {
            return Some(found);
        }
    }
    None
}

fn find_plan_in_value(value: &Value, statement_id: &str) -> Option<Arc<ActionPlan>> {
    match value {
        Value::Element(element) => find_plan_in_element(element, statement_id),
        Value::Array(items) => items
            .iter()
            .find_map(|item| find_plan_in_value(item, statement_id)),
        Value::Object(object) => object
            .values()
            .find_map(|item| find_plan_in_value(item, statement_id)),
        _ => None,
    }
}

fn plan_in_value(value: &Value) -> Option<Arc<ActionPlan>> {
    match value {
        Value::Plan(plan) => Some(plan.clone()),
        Value::Array(items) => items.iter().find_map(plan_in_value),
        _ => None,
    }
}

fn collect_state_refs_in<'a>(expression: &'a Expr, refs: &mut Vec<&'a Expr>) {
    match expression {
        Expr::StateRef(_) => refs.push(expression),
        Expr::Array(values) => {
            for value in values {
                collect_state_refs_in(value, refs);
            }
        }
        Expr::Object(entries) => {
            for value in entries.values() {
                collect_state_refs_in(value, refs);
            }
        }
        Expr::Call { args, .. } => {
            for argument in args {
                collect_state_refs_in(argument, refs);
            }
        }
        Expr::Binary { left, right, .. } => {
            collect_state_refs_in(left, refs);
            collect_state_refs_in(right, refs);
        }
        Expr::Unary { operand, .. } => collect_state_refs_in(operand, refs),
        Expr::Ternary {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_state_refs_in(condition, refs);
            collect_state_refs_in(then_branch, refs);
            collect_state_refs_in(else_branch, refs);
        }
        Expr::Member { object, .. } => collect_state_refs_in(object, refs),
        Expr::Index { object, index } => {
            collect_state_refs_in(object, refs);
            collect_state_refs_in(index, refs);
        }
        Expr::Assign { value, .. } => collect_state_refs_in(value, refs),
        Expr::Cached(_) => {}
        _ => {}
    }
}

fn collect_query_refs(runtime: &Runtime, expression: &Expr, refs: &mut Vec<Arc<str>>) {
    match expression {
        Expr::Reference(name) => {
            let is_query = runtime.program.as_ref().is_some_and(|program| {
                program
                    .statement_index
                    .get(name)
                    .and_then(|index| program.statements.get(*index))
                    .is_some_and(|statement| statement.kind == StatementKind::Query)
            });
            if is_query {
                refs.push(Arc::from(name.as_str()));
            }
        }
        Expr::Array(values) => {
            for value in values {
                collect_query_refs(runtime, value, refs);
            }
        }
        Expr::Object(entries) => {
            for value in entries.values() {
                collect_query_refs(runtime, value, refs);
            }
        }
        Expr::Call { args, .. } => {
            for argument in args {
                collect_query_refs(runtime, argument, refs);
            }
        }
        Expr::Binary { left, right, .. } => {
            collect_query_refs(runtime, left, refs);
            collect_query_refs(runtime, right, refs);
        }
        Expr::Unary { operand, .. } => collect_query_refs(runtime, operand, refs),
        Expr::Ternary {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_query_refs(runtime, condition, refs);
            collect_query_refs(runtime, then_branch, refs);
            collect_query_refs(runtime, else_branch, refs);
        }
        Expr::Member { object, .. } => collect_query_refs(runtime, object, refs),
        Expr::Index { object, index } => {
            collect_query_refs(runtime, object, refs);
            collect_query_refs(runtime, index, refs);
        }
        Expr::Assign { value, .. } => collect_query_refs(runtime, value, refs),
        Expr::Cached(_) => {}
        _ => {}
    }
}

fn find_query_cycles(nodes: &IndexMap<Arc<str>, QueryNode>) -> HashSet<Arc<str>> {
    let mut cycles = HashSet::new();
    let wait: HashMap<&str, &[Arc<str>]> = nodes
        .iter()
        .filter_map(|(id, node)| {
            node.wait_for
                .as_ref()
                .map(|deps| (id.as_ref(), deps.as_slice()))
        })
        .collect();
    for id in nodes.keys() {
        let mut seen = HashSet::new();
        let mut stack: Vec<&str> = wait
            .get(id.as_ref())
            .map(|deps| deps.iter().map(AsRef::as_ref).collect())
            .unwrap_or_default();
        let mut cyclic = false;
        while let Some(next) = stack.pop() {
            if next == id.as_ref() {
                cyclic = true;
                break;
            }
            if !seen.insert(next) {
                continue;
            }
            if let Some(deps) = wait.get(next) {
                stack.extend(deps.iter().map(AsRef::as_ref));
            }
        }
        if cyclic {
            cycles.insert(id.clone());
        }
    }
    cycles
}
