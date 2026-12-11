//! Serializable page state and form-field snapshots.
//!
//! [`OpenUiState`] captures the runtime's `$variables` and every registered
//! form field so a chat host can persist state per assistant message and
//! restore it when a thread is revisited:
//!
//! ```json
//! {
//!   "variables": { "$tab": "itinerary", "$count": 2 },
//!   "fields": {
//!     "$page": {
//!       "search": { "value": "tokyo", "componentType": "input" }
//!     },
//!     "Booking": {
//!       "name": { "value": "Ada", "componentType": "input" }
//!     }
//!   }
//! }
//! ```
//!
//! Page-level fields live under the reserved `$page` key (form names are
//! identifiers and cannot start with `$`). Field entries may also be bare
//! values, in which case the component type defaults to `"input"`.

use std::fmt;

use serde::{Deserialize, Serialize};

use openui_gpui_core::ordered::{OrderedJson, OrderedObject};
use openui_gpui_core::runtime::Runtime;
use openui_gpui_core::types::{PropMap, Value};

/// The reserved fields key for page-level (non-form) fields.
pub const PAGE_FIELDS_KEY: &str = "$page";

/// A serializable snapshot of page variables and form fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenUiState {
    /// `$name` page values, in first-set order.
    #[serde(default)]
    pub variables: OrderedJson,
    /// Form names (and [`PAGE_FIELDS_KEY`]) mapped to field entries.
    #[serde(default)]
    pub fields: OrderedJson,
}

impl Default for OpenUiState {
    fn default() -> Self {
        Self {
            variables: empty_object(),
            fields: empty_object(),
        }
    }
}

fn empty_object() -> OrderedJson {
    OrderedJson::Object(OrderedObject::new())
}

impl OpenUiState {
    /// An empty snapshot.
    pub fn new() -> Self {
        Self::default()
    }

    /// Serializes the snapshot as pretty JSON.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Parses a snapshot from JSON.
    ///
    /// Non-object `variables` or `fields` are normalized to empty objects so
    /// malformed host persistence cannot poison the runtime.
    pub fn from_json(text: &str) -> Result<Self, OpenUiStateError> {
        let state: Self = serde_json::from_str(text)
            .map_err(|error| OpenUiStateError::new(format!("invalid OpenUI state: {error}")))?;
        Ok(state.normalized())
    }

    /// Normalizes missing or non-object containers.
    pub fn normalized(mut self) -> Self {
        if !matches!(self.variables, OrderedJson::Object(_)) {
            self.variables = empty_object();
        }
        if !matches!(self.fields, OrderedJson::Object(_)) {
            self.fields = empty_object();
        }
        self
    }

    /// Captures the current state from a runtime.
    pub fn capture(runtime: &Runtime) -> Self {
        let variables = runtime.state_snapshot().to_json();
        let mut fields = OrderedObject::new();

        for form in runtime.forms().form_names() {
            let payload = runtime.form_payload(Some(form.as_ref()));
            if let Some(value) = payload.get(form.as_ref()) {
                fields.insert(form.to_string(), value.to_json());
            }
        }

        let mut page = OrderedObject::new();
        for (name, value) in runtime.form_payload(None) {
            if runtime.store().contains(name.as_str()) {
                continue;
            }
            page.insert(name, value.to_json());
        }
        if !page.is_empty() {
            fields.insert(PAGE_FIELDS_KEY, OrderedJson::Object(page));
        }

        Self {
            variables,
            fields: OrderedJson::Object(fields),
        }
    }

    /// Applies the snapshot to a runtime.
    ///
    /// Page variables are restored through [`Runtime::restore_state`] (user
    /// writes still win over restored values later), then form fields are
    /// re-registered with their component types.
    pub fn apply(&self, runtime: &mut Runtime) {
        let mut variables = PropMap::new();
        if let Some(object) = self.variables.as_object() {
            for (name, value) in object.iter() {
                variables.insert(name.to_owned(), Value::from_json(value));
            }
        }
        runtime.restore_state(variables);

        let Some(fields) = self.fields.as_object() else {
            return;
        };
        for (form_key, field_map) in fields.iter() {
            let Some(field_map) = field_map.as_object() else {
                continue;
            };
            let form = if form_key == PAGE_FIELDS_KEY {
                None
            } else {
                Some(form_key)
            };
            for (field, entry) in field_map.iter() {
                let (value, component_type) = decode_field_entry(entry);
                runtime.set_field(form, field, value, &component_type);
            }
        }
    }

    /// The `$variables` as an ordered property map.
    pub fn variable_map(&self) -> PropMap {
        let mut map = PropMap::new();
        if let Some(object) = self.variables.as_object() {
            for (name, value) in object.iter() {
                map.insert(name.to_owned(), Value::from_json(value));
            }
        }
        map
    }

    /// Whether the snapshot holds no variables and no fields.
    pub fn is_empty(&self) -> bool {
        self.variables
            .as_object()
            .is_none_or(|object| object.is_empty())
            && self
                .fields
                .as_object()
                .is_none_or(|object| object.is_empty())
    }
}

fn decode_field_entry(entry: &OrderedJson) -> (Value, String) {
    match entry.as_object() {
        Some(object) => {
            let value = object
                .get("value")
                .map(Value::from_json)
                .unwrap_or(Value::Null);
            let component_type = object
                .get("componentType")
                .and_then(OrderedJson::as_str)
                .unwrap_or("input")
                .to_owned();
            (value, component_type)
        }
        None => (Value::from_json(entry), "input".to_owned()),
    }
}

/// A malformed state snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenUiStateError {
    /// The human-readable failure.
    pub message: String,
}

impl OpenUiStateError {
    /// Creates a state error.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for OpenUiStateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for OpenUiStateError {}
