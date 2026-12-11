//! LibrarySpec validation, serialization, and library extension.
//!
//! A [`Library`] is the immutable, validated form of a LibrarySpec: components,
//! functions, and actions in declaration order, with each prop's JSON Schema
//! fragment and positional index. The key order of a component's `properties`
//! is its positional argument order, so the model stores properties in an
//! [`OrderedObject`] and never sorts them.
//!
//! Validation follows `spec/prompt.md` §3. Serialization follows lang-core's
//! `toSpec()` field order (`root`, `components`, `componentGroups`, `functions`,
//! `actions`, `schema`, `id`). Extension follows §2.8 and returns a new library,
//! leaving the base untouched.

use indexmap::IndexMap;

use crate::builtins;
use crate::error::OpenUiLibraryError;
use crate::ordered::{OrderedJson, OrderedObject};
use crate::prompt::{ComponentGroup, PromptOptions, ToolDescriptor};
use crate::schema::{self, ParamDef};
use crate::signature::{self, SignatureContext};

/// One component in a LibrarySpec, with its schema and compiled props.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryComponent {
    /// The component name, for example `Card`.
    pub name: String,
    /// The prompt signature, stored verbatim when the spec supplied one.
    pub signature: String,
    /// The component description, when present.
    pub description: Option<String>,
    /// Props in positional order.
    pub params: Vec<ParamDef>,
    /// Prop name to positional index.
    pub param_index: IndexMap<String, usize>,
    /// The component's raw object schema (`$defs` entry).
    pub schema: OrderedJson,
}

impl LibraryComponent {
    /// Looks up a prop by name.
    pub fn param(&self, name: &str) -> Option<&ParamDef> {
        self.params.get(*self.param_index.get(name)?)
    }
}

/// One custom function or action in a LibrarySpec.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryCall {
    /// The call name, for example `Percent`.
    pub name: String,
    /// The prompt signature, stored verbatim when the spec supplied one.
    pub signature: String,
    /// The description, when present.
    pub description: Option<String>,
    /// Params in positional order.
    pub params: Vec<ParamDef>,
    /// Param name to positional index.
    pub param_index: IndexMap<String, usize>,
    /// The raw params object schema (`schema.functions[name].params`).
    pub params_schema: OrderedJson,
    /// The return schema, for functions only.
    pub returns: Option<OrderedJson>,
}

impl LibraryCall {
    /// Looks up a param by name.
    pub fn param(&self, name: &str) -> Option<&ParamDef> {
        self.params.get(*self.param_index.get(name)?)
    }
}

/// A validated LibrarySpec.
#[derive(Clone, Debug, PartialEq)]
pub struct LibrarySpec {
    /// Optional library id. `toSpec()` emits it last when present.
    pub id: Option<String>,
    /// Optional library version. `toSpec()` does not emit it.
    pub version: Option<String>,
    /// Optional root component name.
    pub root: Option<String>,
    /// Components in declaration order.
    pub components: Vec<LibraryComponent>,
    /// Named component groups, in declaration order.
    pub component_groups: Option<Vec<ComponentGroup>>,
    /// Custom functions in declaration order.
    pub functions: Vec<LibraryCall>,
    /// Custom actions in declaration order.
    pub actions: Vec<LibraryCall>,
    /// The raw JSON Schema document (`schema`).
    pub schema: OrderedJson,
    /// Host-owned tool descriptors, accepted from the shared fixtures.
    pub tools: Vec<ToolDescriptor>,
}

/// A validated library, indexed by name.
#[derive(Clone, Debug, PartialEq)]
pub struct Library {
    spec: LibrarySpec,
    component_index: IndexMap<String, usize>,
    function_index: IndexMap<String, usize>,
    action_index: IndexMap<String, usize>,
    component_names: Vec<String>,
    function_names: Vec<String>,
    action_names: Vec<String>,
}

fn invalid(message: impl Into<String>) -> OpenUiLibraryError {
    OpenUiLibraryError::InvalidSchema {
        message: message.into(),
    }
}

fn required_string(object: &OrderedObject, key: &str) -> Result<String, OpenUiLibraryError> {
    match object.get(key) {
        Some(OrderedJson::String(value)) => Ok(value.clone()),
        Some(_) => Err(invalid(format!("{key} must be a string"))),
        None => Err(invalid(format!("{key} is required"))),
    }
}

fn optional_string(
    object: &OrderedObject,
    key: &str,
) -> Result<Option<String>, OpenUiLibraryError> {
    match object.get(key) {
        None | Some(OrderedJson::Null) => Ok(None),
        Some(OrderedJson::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(invalid(format!("{key} must be a string"))),
    }
}

fn optional_description(
    value: Option<&OrderedJson>,
    what: &str,
) -> Result<Option<String>, OpenUiLibraryError> {
    match value {
        None | Some(OrderedJson::Null) => Ok(None),
        Some(OrderedJson::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(invalid(format!("{what} must be a string"))),
    }
}

fn object_at<'a>(
    value: &'a OrderedJson,
    what: &str,
) -> Result<&'a OrderedObject, OpenUiLibraryError> {
    value
        .as_object()
        .ok_or_else(|| invalid(format!("{what} must be an object")))
}

fn string_array(
    value: Option<&OrderedJson>,
    what: &str,
) -> Result<Vec<String>, OpenUiLibraryError> {
    match value {
        None | Some(OrderedJson::Null) => Ok(Vec::new()),
        Some(OrderedJson::Array(values)) => {
            let mut out = Vec::with_capacity(values.len());
            for value in values {
                let Some(text) = value.as_str() else {
                    return Err(invalid(format!("{what} must be an array of strings")));
                };
                out.push(text.to_owned());
            }
            Ok(out)
        }
        Some(_) => Err(invalid(format!("{what} must be an array of strings"))),
    }
}

/// The three action `$defs` every library may use.
fn is_builtin_action_def(name: &str) -> bool {
    matches!(name, "ActionExpression" | "OpenUrl" | "ToAssistant")
}

fn ref_definition_name(property: Option<&OrderedJson>, fallback: &str) -> String {
    property
        .and_then(OrderedJson::as_object)
        .and_then(|object| object.get("$ref"))
        .and_then(OrderedJson::as_str)
        .map(|reference| schema::ref_name(reference).to_owned())
        .unwrap_or_else(|| fallback.to_owned())
}

impl LibrarySpec {
    /// Parses and compiles a LibrarySpec from JSON text.
    pub fn from_json(text: &str) -> Result<Self, OpenUiLibraryError> {
        let value = OrderedJson::parse(text)
            .map_err(|error| invalid(format!("invalid library JSON: {error}")))?;
        Self::from_ordered_json(&value)
    }

    /// Parses and compiles a LibrarySpec from an ordered JSON value.
    pub fn from_ordered_json(value: &OrderedJson) -> Result<Self, OpenUiLibraryError> {
        let top = object_at(value, "library")?;
        let id = optional_string(top, "id")?;
        let version = optional_string(top, "version")?;
        let root = optional_string(top, "root")?;

        let schema = top
            .get("schema")
            .ok_or_else(|| invalid("library.schema must be an object"))?
            .clone();
        let schema_object = object_at(&schema, "library.schema")?;
        let defs = match schema_object.get("$defs") {
            Some(value) => object_at(value, "library.schema.$defs")?.clone(),
            None => OrderedObject::new(),
        };
        let properties = match schema_object.get("properties") {
            Some(value) => object_at(value, "library.schema.properties")?.clone(),
            None => OrderedObject::new(),
        };

        let components_object = match top.get("components") {
            Some(value) => Some(object_at(value, "library.components")?.clone()),
            None => None,
        };

        // The top-level `components` object carries the prompt order. Schema
        // `properties` names the same components; accept either source when
        // the other is absent.
        let mut component_order: Vec<String> = Vec::new();
        if let Some(components) = &components_object {
            for name in components.keys() {
                component_order.push(name.to_owned());
            }
        }
        for name in properties.keys() {
            if !component_order.iter().any(|entry| entry == name) {
                component_order.push(name.to_owned());
            }
        }
        if component_order.is_empty() {
            let mut action_names = Vec::new();
            if let Some(actions) = schema_object
                .get("actions")
                .and_then(OrderedJson::as_object)
            {
                for name in actions.keys() {
                    action_names.push(name.to_owned());
                }
            }
            for name in defs.keys() {
                let is_action =
                    is_builtin_action_def(name) || action_names.iter().any(|entry| entry == name);
                if !is_action {
                    component_order.push(name.to_owned());
                }
            }
        }

        // Every component in `components` must be named by schema.properties
        // when properties is present, and every component needs a `$defs`
        // entry.
        if !properties.is_empty() {
            for name in &component_order {
                if !properties.contains_key(name) {
                    return Err(invalid(format!(
                        "component {name:?} is not listed in schema.properties"
                    )));
                }
            }
        }

        let mut component_defs: Vec<(String, OrderedJson)> = Vec::new();
        for name in &component_order {
            let definition_name = ref_definition_name(properties.get(name), name);
            let Some(definition) = defs.get(&definition_name) else {
                return Err(invalid(format!(
                    "component {name:?} has no $defs entry {definition_name:?}"
                )));
            };
            object_at(definition, &format!("$defs.{definition_name}"))?;
            component_defs.push((name.clone(), definition.clone()));
        }

        let schema_functions = match schema_object.get("functions") {
            Some(value) => object_at(value, "schema.functions")?.clone(),
            None => OrderedObject::new(),
        };
        let schema_actions = match schema_object.get("actions") {
            Some(value) => object_at(value, "schema.actions")?.clone(),
            None => OrderedObject::new(),
        };
        let top_functions = match top.get("functions") {
            Some(value) => Some(object_at(value, "library.functions")?.clone()),
            None => None,
        };
        let top_actions = match top.get("actions") {
            Some(value) => Some(object_at(value, "library.actions")?.clone()),
            None => None,
        };

        let mut action_names: Vec<String> = Vec::new();
        for name in schema_actions.keys() {
            action_names.push(name.to_owned());
        }
        if let Some(actions) = &top_actions {
            for name in actions.keys() {
                if !action_names.iter().any(|entry| entry == name) {
                    action_names.push(name.to_owned());
                }
            }
        }

        let component_names: Vec<String> = component_order.clone();
        let context = SignatureContext::new(&component_names, &action_names, Some(&defs));

        let mut components = Vec::with_capacity(component_order.len());
        for (name, definition) in component_defs {
            let stored = components_object
                .as_ref()
                .and_then(|components| components.get(&name));
            let stored_signature = match stored.and_then(|entry| entry.get("signature")) {
                Some(OrderedJson::String(signature)) => Some(signature.clone()),
                Some(OrderedJson::Null) | None => None,
                Some(_) => {
                    return Err(invalid(format!(
                        "components.{name}.signature must be a string"
                    )));
                }
            };
            let mut description = match stored {
                Some(entry) => optional_description(
                    entry.get("description"),
                    &format!("components.{name}.description"),
                )?,
                None => None,
            };
            if description.is_none() {
                description = optional_description(
                    definition.get("description"),
                    &format!("$defs.{name}.description"),
                )?;
            }
            let bindable = stored_signature
                .as_deref()
                .map(signature::bindable_props)
                .unwrap_or_default();
            let params = params_for(&definition, &bindable)?;
            let signature = stored_signature.unwrap_or_else(|| {
                signature::derive_component_signature(&name, &definition, &bindable, context)
            });
            components.push(LibraryComponent {
                name,
                signature,
                description,
                param_index: schema::param_index(&params),
                params,
                schema: definition,
            });
        }

        let functions = compile_calls(
            &schema_functions,
            top_functions.as_ref(),
            &action_names,
            &component_names,
            &defs,
            false,
        )?;
        let actions = compile_calls(
            &schema_actions,
            top_actions.as_ref(),
            &action_names,
            &component_names,
            &defs,
            true,
        )?;

        let component_groups = match top.get("componentGroups") {
            Some(value) => Some(parse_groups(value)?),
            None => None,
        };

        let tools = match top.get("tools") {
            Some(OrderedJson::Array(values)) => {
                // Round-trip through text so nested schema objects keep their
                // property order (serde_json::Value may sort maps alphabetically).
                let json = OrderedJson::Array(values.clone()).to_json_string();
                serde_json::from_str::<Vec<ToolDescriptor>>(&json)
                    .map_err(|error| invalid(format!("invalid tools: {error}")))?
            }
            None | Some(OrderedJson::Null) => Vec::new(),
            Some(_) => return Err(invalid("tools must be an array")),
        };

        let spec = Self {
            id,
            version,
            root,
            components,
            component_groups,
            functions,
            actions,
            schema,
            tools,
        };
        spec.validate()?;
        Ok(spec)
    }

    /// The schema's top-level `properties` object, in declaration order.
    pub fn schema_properties(&self) -> Option<&OrderedObject> {
        self.schema
            .get("properties")
            .and_then(OrderedJson::as_object)
    }

    /// The schema's `$defs` object.
    pub fn schema_defs(&self) -> Option<&OrderedObject> {
        self.schema.get("$defs").and_then(OrderedJson::as_object)
    }

    /// The schema's `functions` object.
    pub fn schema_functions(&self) -> Option<&OrderedObject> {
        self.schema
            .get("functions")
            .and_then(OrderedJson::as_object)
    }

    /// The schema's `actions` object.
    pub fn schema_actions(&self) -> Option<&OrderedObject> {
        self.schema.get("actions").and_then(OrderedJson::as_object)
    }

    /// Validates names, ordering, the root, groups, and schema references.
    pub fn validate(&self) -> Result<(), OpenUiLibraryError> {
        let mut seen: IndexMap<String, NameKind> = IndexMap::new();
        for component in &self.components {
            validate_name(&component.name)?;
            if let Some(previous) = seen.get(&component.name) {
                return Err(match previous {
                    NameKind::Component => OpenUiLibraryError::DuplicateComponent {
                        name: component.name.clone(),
                    },
                    _ => OpenUiLibraryError::ReservedName {
                        name: component.name.clone(),
                    },
                });
            }
            seen.insert(component.name.clone(), NameKind::Component);
        }
        for function in &self.functions {
            validate_name(&function.name)?;
            if let Some(previous) = seen.get(&function.name) {
                return Err(match previous {
                    NameKind::Function => OpenUiLibraryError::DuplicateFunction {
                        name: function.name.clone(),
                    },
                    _ => OpenUiLibraryError::ReservedName {
                        name: function.name.clone(),
                    },
                });
            }
            seen.insert(function.name.clone(), NameKind::Function);
        }
        for action in &self.actions {
            validate_name(&action.name)?;
            if let Some(previous) = seen.get(&action.name) {
                return Err(match previous {
                    NameKind::Action => OpenUiLibraryError::DuplicateAction {
                        name: action.name.clone(),
                    },
                    _ => OpenUiLibraryError::ReservedName {
                        name: action.name.clone(),
                    },
                });
            }
            seen.insert(action.name.clone(), NameKind::Action);
        }

        for component in &self.components {
            validate_param_order(component)?;
        }
        for call in self.functions.iter().chain(self.actions.iter()) {
            validate_call_order(call)?;
        }

        if let Some(root) = &self.root {
            if !self
                .components
                .iter()
                .any(|component| component.name == *root)
            {
                return Err(OpenUiLibraryError::UnknownRoot { name: root.clone() });
            }
        }
        for group in self.component_groups.iter().flatten() {
            for name in &group.components {
                if !self
                    .components
                    .iter()
                    .any(|component| component.name == *name)
                {
                    return Err(OpenUiLibraryError::UnknownGroupComponent {
                        group: group.name.clone(),
                        component: name.clone(),
                    });
                }
            }
        }
        validate_schema_refs(&self.schema)?;
        Ok(())
    }

    /// Serializes the spec using lang-core `toSpec()` field order.
    ///
    /// `root`, `components`, optional `componentGroups`, optional `functions`,
    /// optional `actions`, `schema`, then optional `id`. `version` and `tools`
    /// are host-owned and are not emitted, matching the TypeScript exactly.
    pub fn to_ordered_json(&self) -> OrderedJson {
        let mut object = OrderedObject::new();
        if let Some(root) = &self.root {
            object.insert("root", OrderedJson::String(root.clone()));
        }
        let mut components = OrderedObject::with_capacity(self.components.len());
        for component in &self.components {
            let mut entry = OrderedObject::with_capacity(2);
            entry.insert(
                "signature",
                OrderedJson::String(component.signature.clone()),
            );
            if let Some(description) = &component.description {
                entry.insert("description", OrderedJson::String(description.clone()));
            }
            components.insert(component.name.clone(), OrderedJson::Object(entry));
        }
        object.insert("components", OrderedJson::Object(components));
        if let Some(groups) = &self.component_groups {
            object.insert(
                "componentGroups",
                OrderedJson::Array(groups.iter().map(ComponentGroup::to_ordered_json).collect()),
            );
        }
        if !self.functions.is_empty() {
            object.insert(
                "functions",
                OrderedJson::Object(call_entries(&self.functions)),
            );
        }
        if !self.actions.is_empty() {
            object.insert("actions", OrderedJson::Object(call_entries(&self.actions)));
        }
        object.insert("schema", self.schema.clone());
        if let Some(id) = &self.id {
            object.insert("id", OrderedJson::String(id.clone()));
        }
        OrderedJson::Object(object)
    }

    /// Serializes the spec to compact JSON with `toSpec()` field order.
    pub fn to_json(&self) -> String {
        self.to_ordered_json().to_json_string()
    }
}

fn call_entries(calls: &[LibraryCall]) -> OrderedObject {
    let mut entries = OrderedObject::with_capacity(calls.len());
    for call in calls {
        let mut entry = OrderedObject::with_capacity(2);
        entry.insert("signature", OrderedJson::String(call.signature.clone()));
        if let Some(description) = &call.description {
            entry.insert("description", OrderedJson::String(description.clone()));
        }
        entries.insert(call.name.clone(), OrderedJson::Object(entry));
    }
    entries
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameKind {
    Component,
    Function,
    Action,
}

/// Matches the language identifier rule `[A-Za-z_][A-Za-z0-9_]*`.
pub fn is_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Returns `true` for a component, function, or action name that is unavailable.
pub fn is_reserved_name(name: &str) -> bool {
    matches!(
        name,
        "true" | "false" | "null" | "Query" | "Mutation" | "Action"
    ) || builtins::is_builtin(name)
        || builtins::is_reserved_call(name)
}

fn validate_name(name: &str) -> Result<(), OpenUiLibraryError> {
    let uppercase = name
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_uppercase());
    if !is_identifier(name) || !uppercase {
        return Err(OpenUiLibraryError::InvalidName {
            name: name.to_owned(),
        });
    }
    if is_reserved_name(name) {
        return Err(OpenUiLibraryError::ReservedName {
            name: name.to_owned(),
        });
    }
    Ok(())
}

fn validate_param_order(component: &LibraryComponent) -> Result<(), OpenUiLibraryError> {
    let mut optional_seen = false;
    for param in &component.params {
        // Defaulted props may precede required ones, matching upstream zod
        // schemas such as `Text(variant = "text", value: string, …)`.
        let required = param.required && param.default.is_none();
        if required && optional_seen {
            return Err(OpenUiLibraryError::RequiredAfterOptional {
                component: component.name.clone(),
                prop: param.name.clone(),
            });
        }
        optional_seen |= !param.required;
    }
    Ok(())
}

fn validate_call_order(call: &LibraryCall) -> Result<(), OpenUiLibraryError> {
    let mut optional_seen = false;
    for param in &call.params {
        let required = param.required && param.default.is_none();
        if required && optional_seen {
            return Err(OpenUiLibraryError::RequiredAfterOptional {
                component: call.name.clone(),
                prop: param.name.clone(),
            });
        }
        optional_seen |= !param.required;
    }
    Ok(())
}

/// Recursively collects `$defs` names referenced from a schema fragment.
fn collect_refs(value: &OrderedJson, refs: &mut Vec<String>) {
    match value {
        OrderedJson::String(_)
        | OrderedJson::Number(_)
        | OrderedJson::Bool(_)
        | OrderedJson::Null => {}
        OrderedJson::Array(values) => {
            for value in values {
                collect_refs(value, refs);
            }
        }
        OrderedJson::Object(object) => {
            if let Some(reference) = object.get("$ref").and_then(OrderedJson::as_str) {
                refs.push(schema::ref_name(reference).to_owned());
            }
            for (key, value) in object.iter() {
                if key != "$ref" {
                    collect_refs(value, refs);
                }
            }
        }
    }
}

fn validate_schema_refs(schema: &OrderedJson) -> Result<(), OpenUiLibraryError> {
    let schema_object = object_at(schema, "schema")?;
    let defs = match schema_object.get("$defs") {
        Some(value) => object_at(value, "$defs")?,
        None => return Ok(()),
    };
    let mut refs = Vec::new();
    for (name, definition) in defs.iter() {
        collect_refs(definition, &mut refs);
        let _ = name;
    }
    for name in refs {
        if !defs.contains_key(&name) {
            return Err(invalid(format!("unresolvable $ref \"#/$defs/{name}\"")));
        }
    }
    Ok(())
}

fn parse_groups(value: &OrderedJson) -> Result<Vec<ComponentGroup>, OpenUiLibraryError> {
    let values = value
        .as_array()
        .ok_or_else(|| invalid("componentGroups must be an array"))?;
    let mut groups = Vec::with_capacity(values.len());
    for value in values {
        let object = object_at(value, "componentGroups entry")?;
        let name = required_string(object, "name")?;
        let components = string_array(
            object.get("components"),
            &format!("componentGroups.{name}.components"),
        )?;
        if object.get("components").is_none() {
            return Err(invalid(format!(
                "componentGroups.{name}.components is required"
            )));
        }
        let notes = match object.get("notes") {
            Some(value) => Some(string_array(
                Some(value),
                &format!("componentGroups.{name}.notes"),
            )?),
            None => None,
        };
        groups.push(ComponentGroup {
            name,
            components,
            notes,
        });
    }
    Ok(groups)
}

fn params_for(
    definition: &OrderedJson,
    bindable: &[String],
) -> Result<Vec<ParamDef>, OpenUiLibraryError> {
    let object = object_at(definition, "$defs entry")?;
    if let Some(properties) = object.get("properties") {
        object_at(properties, "$defs.properties")?;
    }
    if let Some(required) = object.get("required") {
        let values = required
            .as_array()
            .ok_or_else(|| invalid("$defs.required must be an array of strings"))?;
        let properties = object.get("properties").and_then(OrderedJson::as_object);
        for value in values {
            let Some(name) = value.as_str() else {
                return Err(invalid("$defs.required must be an array of strings"));
            };
            if properties.is_none_or(|properties| !properties.contains_key(name)) {
                return Err(invalid(format!(
                    "$defs.required names {name:?}, which is not in properties"
                )));
            }
        }
    }
    Ok(schema::params_from_schema(definition, bindable))
}

#[allow(clippy::too_many_arguments)]
fn compile_calls(
    schema_calls: &OrderedObject,
    stored_calls: Option<&OrderedObject>,
    action_names: &[String],
    component_names: &[String],
    defs: &OrderedObject,
    is_action: bool,
) -> Result<Vec<LibraryCall>, OpenUiLibraryError> {
    // The stored `functions`/`actions` object carries the prompt order; append
    // any schema-only entries after it.
    let mut names: Vec<String> = Vec::new();
    if let Some(stored) = stored_calls {
        for name in stored.keys() {
            names.push(name.to_owned());
        }
    }
    for name in schema_calls.keys() {
        if !names.iter().any(|entry| entry == name) {
            names.push(name.to_owned());
        }
    }
    let context = SignatureContext::new(component_names, action_names, Some(defs));
    let mut calls = Vec::with_capacity(names.len());
    for name in names {
        let schema_entry = schema_calls.get(&name);
        let stored_entry = stored_calls.and_then(|calls| calls.get(&name));
        if let Some(entry) = schema_entry {
            object_at(entry, &format!("schema call {name:?}"))?;
        }
        let params_schema = schema_entry
            .and_then(OrderedJson::as_object)
            .and_then(|entry| entry.get("params"))
            .cloned()
            .unwrap_or_else(|| {
                let mut params = OrderedObject::new();
                params.insert("type", OrderedJson::String("object".to_owned()));
                params.insert("properties", OrderedJson::Object(OrderedObject::new()));
                OrderedJson::Object(params)
            });
        let params_object = object_at(&params_schema, &format!("{name}.params"))?;
        if let Some(properties) = params_object.get("properties") {
            object_at(properties, &format!("{name}.params.properties"))?;
        }
        let returns = if is_action {
            None
        } else {
            schema_entry
                .and_then(OrderedJson::as_object)
                .and_then(|entry| entry.get("returns"))
                .cloned()
        };
        let stored_signature = match stored_entry.and_then(|entry| entry.get("signature")) {
            Some(OrderedJson::String(signature)) => Some(signature.clone()),
            Some(OrderedJson::Null) | None => None,
            Some(_) => {
                return Err(invalid(format!(
                    "library call {name:?} signature must be a string"
                )));
            }
        };
        let mut description = match stored_entry {
            Some(entry) => {
                optional_description(entry.get("description"), &format!("{name}.description"))?
            }
            None => None,
        };
        if description.is_none() {
            description = match schema_entry.and_then(OrderedJson::as_object) {
                Some(entry) => optional_description(
                    entry.get("description"),
                    &format!("schema {name}.description"),
                )?,
                None => None,
            };
        }
        let params = params_for(&params_schema, &[])?;
        let signature = stored_signature.unwrap_or_else(|| {
            signature::derive_call_signature(&name, &params_schema, returns.as_ref(), context)
        });
        calls.push(LibraryCall {
            name,
            signature,
            description,
            param_index: schema::param_index(&params),
            params,
            params_schema,
            returns,
        });
    }
    Ok(calls)
}

impl Library {
    /// Builds a library from a validated spec.
    pub fn new(spec: LibrarySpec) -> Result<Self, OpenUiLibraryError> {
        spec.validate()?;
        Ok(Self::from_validated_spec(spec))
    }

    fn from_validated_spec(spec: LibrarySpec) -> Self {
        let component_names = spec
            .components
            .iter()
            .map(|component| component.name.clone())
            .collect();
        let function_names = spec
            .functions
            .iter()
            .map(|function| function.name.clone())
            .collect();
        let action_names = spec
            .actions
            .iter()
            .map(|action| action.name.clone())
            .collect();
        let component_index = spec
            .components
            .iter()
            .enumerate()
            .map(|(index, component)| (component.name.clone(), index))
            .collect();
        let function_index = spec
            .functions
            .iter()
            .enumerate()
            .map(|(index, function)| (function.name.clone(), index))
            .collect();
        let action_index = spec
            .actions
            .iter()
            .enumerate()
            .map(|(index, action)| (action.name.clone(), index))
            .collect();
        Self {
            spec,
            component_index,
            function_index,
            action_index,
            component_names,
            function_names,
            action_names,
        }
    }

    /// Parses, validates, and indexes a library from JSON text.
    pub fn from_json(text: &str) -> Result<Self, OpenUiLibraryError> {
        Self::new(LibrarySpec::from_json(text)?)
    }

    /// Parses, validates, and indexes a library from an ordered JSON value.
    pub fn from_ordered_json(value: &OrderedJson) -> Result<Self, OpenUiLibraryError> {
        Self::new(LibrarySpec::from_ordered_json(value)?)
    }

    /// The underlying LibrarySpec.
    pub fn spec(&self) -> &LibrarySpec {
        &self.spec
    }

    /// The raw JSON Schema document.
    pub fn schema(&self) -> &OrderedJson {
        &self.spec.schema
    }

    /// The schema's top-level `properties` object, in declaration order.
    pub fn schema_properties(&self) -> Option<&OrderedObject> {
        self.spec.schema_properties()
    }

    /// The schema's `$defs` object.
    pub fn schema_defs(&self) -> Option<&OrderedObject> {
        self.spec.schema_defs()
    }

    /// The schema's `functions` object.
    pub fn schema_functions(&self) -> Option<&OrderedObject> {
        self.spec.schema_functions()
    }

    /// The schema's `actions` object.
    pub fn schema_actions(&self) -> Option<&OrderedObject> {
        self.spec.schema_actions()
    }

    /// The library id, when set.
    pub fn id(&self) -> Option<&str> {
        self.spec.id.as_deref()
    }

    /// The library version, when set.
    pub fn version(&self) -> Option<&str> {
        self.spec.version.as_deref()
    }

    /// The root component name, when set.
    pub fn root(&self) -> Option<&str> {
        self.spec.root.as_deref()
    }

    /// Components in declaration order.
    pub fn components(&self) -> &[LibraryComponent] {
        &self.spec.components
    }

    /// Component names in declaration order.
    pub fn component_names(&self) -> &[String] {
        &self.component_names
    }

    /// Custom functions in declaration order.
    pub fn functions(&self) -> &[LibraryCall] {
        &self.spec.functions
    }

    /// Custom actions in declaration order.
    pub fn actions(&self) -> &[LibraryCall] {
        &self.spec.actions
    }

    /// Component groups, when the spec has them.
    pub fn component_groups(&self) -> Option<&[ComponentGroup]> {
        self.spec.component_groups.as_deref()
    }

    /// Host-owned tools carried by the spec.
    pub fn tools(&self) -> &[ToolDescriptor] {
        &self.spec.tools
    }

    /// Looks up a component.
    pub fn component(&self, name: &str) -> Option<&LibraryComponent> {
        self.component_index
            .get(name)
            .and_then(|index| self.spec.components.get(*index))
    }

    /// Looks up a custom function.
    pub fn function(&self, name: &str) -> Option<&LibraryCall> {
        self.function_index
            .get(name)
            .and_then(|index| self.spec.functions.get(*index))
    }

    /// Looks up a custom action.
    pub fn action(&self, name: &str) -> Option<&LibraryCall> {
        self.action_index
            .get(name)
            .and_then(|index| self.spec.actions.get(*index))
    }

    /// Serializes the spec with lang-core `toSpec()` field order.
    pub fn to_spec(&self) -> LibrarySpec {
        self.spec.clone()
    }

    /// Serializes the spec to compact JSON with `toSpec()` field order.
    pub fn to_spec_json(&self) -> String {
        self.spec.to_json()
    }

    /// The raw schema document alone (`toJSONSchema()`).
    pub fn to_json_schema(&self) -> &OrderedJson {
        &self.spec.schema
    }

    /// Rebuilds a component signature from the schema.
    ///
    /// The stored signature stays authoritative in prompts; this helper shows
    /// what the schema alone says while preserving `$binding` props from the
    /// stored signature.
    pub fn rebuilt_signature(&self, component: &str) -> Option<String> {
        let component = self.component(component)?;
        let bindable = signature::bindable_props(&component.signature);
        let context = SignatureContext::new(
            &self.component_names,
            &self.action_names,
            Some(
                self.spec
                    .schema
                    .get("$defs")
                    .and_then(OrderedJson::as_object)?,
            ),
        );
        Some(signature::derive_component_signature(
            &component.name,
            &component.schema,
            &bindable,
            context,
        ))
    }

    /// The short error-hint signature: `Component(prop*, optional)`.
    ///
    /// Required props are starred and no types are printed (`prompt.md` §5.3).
    /// A component schema with no `properties` has no hint.
    pub fn short_signature(&self, component: &str) -> Option<String> {
        let component = self.component(component)?;
        component.schema.get("properties")?;
        let props: Vec<String> = component
            .params
            .iter()
            .map(|param| {
                if param.required {
                    format!("{}*", param.name)
                } else {
                    param.name.clone()
                }
            })
            .collect();
        Some(format!("{}({})", component.name, props.join(", ")))
    }

    /// The full `OpenUIError.hint` line for a component.
    pub fn error_hint(&self, component: &str) -> Option<String> {
        Some(format!(
            "Signature: {} — * marks required",
            self.short_signature(component)?
        ))
    }

    /// The `Available components:` hint, or `None` when the library is empty.
    pub fn available_components_hint(&self) -> Option<String> {
        if self.component_names.is_empty() {
            return None;
        }
        Some(format!(
            "Available components: {}",
            self.component_names.join(", ")
        ))
    }

    /// The `inline-reserved` hint for a component.
    pub fn inline_reserved_hint(&self, component: &str) -> String {
        format!("Declare as a top-level statement: myVar = {component}(...)")
    }

    /// Generates the deterministic system prompt for this library.
    pub fn prompt(&self, options: &PromptOptions) -> String {
        crate::prompt::generate_system_prompt(self, options)
    }

    /// Derives a new library from this one; the base is unchanged.
    ///
    /// `add` appends components (optionally joining content slots), `overrides`
    /// replaces components in place, and `remove` drops components from the
    /// library, every slot union, and the groups. The result does not inherit
    /// the base `id`.
    pub fn extend(&self, extension: &LibraryExtension) -> Result<Self, OpenUiLibraryError> {
        let mut definitions: IndexMap<String, ComponentDefinition> = IndexMap::new();
        for component in &self.spec.components {
            let definition = ComponentDefinition {
                name: component.name.clone(),
                schema: component.schema.clone(),
                description: component.description.clone(),
                signature: Some(component.signature.clone()),
            };
            definitions.insert(component.name.clone(), definition);
        }

        let mut removed: IndexMap<String, ()> = IndexMap::new();
        let mut touched: IndexMap<String, ()> = IndexMap::new();

        for addition in &extension.components.add {
            validate_component_definition(&addition.component)?;
            if definitions.contains_key(&addition.component.name) {
                return Err(OpenUiLibraryError::DuplicateComponent {
                    name: addition.component.name.clone(),
                });
            }
            if let Some(slots) = &addition.slots {
                if slots.is_empty() {
                    return Err(unsafe_removal(format!(
                        "\"slots\" for {:?} is empty. Omit it to only list it.",
                        addition.component.name
                    )));
                }
            }
            touched.insert(addition.component.name.clone(), ());
            definitions.insert(addition.component.name.clone(), addition.component.clone());
        }

        let mut overridden: IndexMap<String, ()> = IndexMap::new();
        for component in &extension.components.overrides {
            validate_component_definition(component)?;
            if !definitions.contains_key(&component.name) {
                return Err(unsafe_removal(format!(
                    "Cannot override {:?}: not in the library. Use add.",
                    component.name
                )));
            }
            if overridden.insert(component.name.clone(), ()).is_some() {
                return Err(unsafe_removal(format!(
                    "Component {:?} is overridden twice.",
                    component.name
                )));
            }
            touched.insert(component.name.clone(), ());
            // IndexMap::insert keeps the original position for an existing key.
            definitions.insert(component.name.clone(), component.clone());
        }

        for name in &extension.components.remove {
            if removed.contains_key(name) {
                continue;
            }
            if touched.contains_key(name) {
                return Err(unsafe_removal(format!(
                    "Cannot remove {name:?}: it is added or overridden in the same call."
                )));
            }
            if self.spec.root.as_deref() == Some(name.as_str()) {
                return Err(unsafe_removal(format!(
                    "Cannot remove {name:?}: it is the library root."
                )));
            }
            if definitions.shift_remove(name).is_none() {
                return Err(unsafe_removal(format!(
                    "Cannot remove {name:?}: not in the library."
                )));
            }
            removed.insert(name.clone(), ());
        }

        let slot_paths = content_slot_paths(&definitions);
        let mut placements: IndexMap<String, Vec<String>> = IndexMap::new();
        for addition in &extension.components.add {
            let Some(slots) = &addition.slots else {
                continue;
            };
            for requested in slots {
                let path = resolve_slot(
                    requested,
                    &addition.component.name,
                    &slot_paths,
                    &definitions,
                )?;
                let placed = placements.entry(path).or_default();
                if !placed.contains(&addition.component.name) {
                    placed.push(addition.component.name.clone());
                }
            }
        }

        let removed_names: Vec<String> = removed.keys().cloned().collect();
        let mut rewritten: IndexMap<String, OrderedJson> = IndexMap::new();
        for (name, definition) in &definitions {
            let mut schema = definition.schema.clone();
            let Some(object) = schema.as_object_mut() else {
                return Err(invalid(format!(
                    "component {name:?} schema must be an object"
                )));
            };
            let property_names: Vec<String> = object
                .get("properties")
                .and_then(OrderedJson::as_object)
                .map(|properties| properties.keys().map(str::to_owned).collect())
                .unwrap_or_default();
            if let Some(properties) = object
                .get_mut("properties")
                .and_then(OrderedJson::as_object_mut)
            {
                for property in &property_names {
                    let path = format!("{name}.{property}");
                    if let Some(fragment) = properties.get_mut(property) {
                        rewrite_removed(fragment, &removed_names, &path)?;
                        if let Some(added) = placements.get(&path) {
                            append_slot(fragment, added)?;
                        }
                    }
                }
            }
            rewritten.insert(name.clone(), schema);
        }

        // Rebuild `$defs`: keep data definitions and their order, replace
        // component defs in place, append new components at the end.
        let old_defs = self
            .spec
            .schema
            .get("$defs")
            .and_then(OrderedJson::as_object)
            .cloned()
            .unwrap_or_default();
        let mut new_defs = OrderedObject::new();
        for (name, definition) in old_defs.iter() {
            if removed.contains_key(name) {
                continue;
            }
            if let Some(component) = rewritten.get(name) {
                new_defs.insert(name, component.clone());
            } else {
                new_defs.insert(name, definition.clone());
            }
        }
        for (name, component) in &rewritten {
            if !new_defs.contains_key(name) {
                new_defs.insert(name, component.clone());
            }
        }

        let final_component_names: Vec<String> = definitions.keys().cloned().collect();
        let mut final_action_names: Vec<String> = self
            .spec
            .actions
            .iter()
            .map(|action| action.name.clone())
            .collect();
        for action in &extension.actions {
            final_action_names.push(action.name.clone());
        }
        let context =
            SignatureContext::new(&final_component_names, &final_action_names, Some(&new_defs));

        // Functions and actions: base order then additions.
        let mut function_names: Vec<String> = self
            .spec
            .functions
            .iter()
            .map(|function| function.name.clone())
            .collect();
        let mut action_names: Vec<String> = self
            .spec
            .actions
            .iter()
            .map(|action| action.name.clone())
            .collect();
        let mut names: IndexMap<String, NameKind> = IndexMap::new();
        for name in &final_component_names {
            names.insert(name.clone(), NameKind::Component);
        }
        for function in &self.spec.functions {
            names.insert(function.name.clone(), NameKind::Function);
        }
        for action in &self.spec.actions {
            names.insert(action.name.clone(), NameKind::Action);
        }

        let mut functions = self.spec.functions.clone();
        for call in &extension.functions {
            validate_call_definition(call)?;
            if names.contains_key(&call.name) {
                let kind = names.get(&call.name).copied();
                return Err(match kind {
                    Some(NameKind::Function) => OpenUiLibraryError::DuplicateFunction {
                        name: call.name.clone(),
                    },
                    _ => OpenUiLibraryError::ReservedName {
                        name: call.name.clone(),
                    },
                });
            }
            names.insert(call.name.clone(), NameKind::Function);
            function_names.push(call.name.clone());
            functions.push(compile_call_definition(call, context, false)?);
        }

        let mut actions = self.spec.actions.clone();
        for call in &extension.actions {
            validate_call_definition(call)?;
            if names.contains_key(&call.name) {
                let kind = names.get(&call.name).copied();
                return Err(match kind {
                    Some(NameKind::Action) => OpenUiLibraryError::DuplicateAction {
                        name: call.name.clone(),
                    },
                    _ => OpenUiLibraryError::ReservedName {
                        name: call.name.clone(),
                    },
                });
            }
            names.insert(call.name.clone(), NameKind::Action);
            action_names.push(call.name.clone());
            actions.push(compile_call_definition(call, context, true)?);
        }

        // Compile the final components. Untouched components keep their stored
        // signature; changed ones are rebuilt while keeping `$binding` props.
        let mut components = Vec::with_capacity(definitions.len());
        for (name, definition) in &definitions {
            let schema = rewritten
                .get(name)
                .cloned()
                .unwrap_or_else(|| definition.schema.clone());
            let old = self.component(name);
            let changed = touched.contains_key(name)
                || placements
                    .keys()
                    .any(|path| path.starts_with(&format!("{name}.")))
                || old.is_none_or(|old| old.schema != schema);
            let old_bindable = old
                .map(|old| signature::bindable_props(&old.signature))
                .unwrap_or_default();
            let bindable = definition
                .signature
                .as_deref()
                .map(signature::bindable_props)
                .unwrap_or_else(|| old_bindable.clone());
            let signature = match (&definition.signature, changed) {
                (Some(signature), _) => signature.clone(),
                (None, true) => {
                    signature::derive_component_signature(name, &schema, &bindable, context)
                }
                (None, false) => old.map(|old| old.signature.clone()).unwrap_or_else(|| {
                    signature::derive_component_signature(name, &schema, &bindable, context)
                }),
            };
            let params = schema::params_from_schema(&schema, &bindable);
            let description = definition
                .description
                .clone()
                .or_else(|| old.and_then(|old| old.description.clone()))
                .or_else(|| {
                    schema
                        .get("description")
                        .and_then(OrderedJson::as_str)
                        .map(str::to_owned)
                });
            components.push(LibraryComponent {
                name: name.clone(),
                signature,
                description,
                param_index: schema::param_index(&params),
                params,
                schema,
            });
        }

        let mut schema_object = self.spec.schema.as_object().cloned().unwrap_or_default();
        let mut properties = OrderedObject::with_capacity(components.len());
        for component in &components {
            let mut reference = OrderedObject::with_capacity(1);
            reference.insert(
                "$ref",
                OrderedJson::String(format!("#/$defs/{}", component.name)),
            );
            properties.insert(component.name.clone(), OrderedJson::Object(reference));
        }
        schema_object.insert("properties", OrderedJson::Object(properties));
        schema_object.insert("$defs", OrderedJson::Object(new_defs));
        if schema_object.contains_key("required") {
            schema_object.insert(
                "required",
                OrderedJson::Array(
                    components
                        .iter()
                        .map(|component| OrderedJson::String(component.name.clone()))
                        .collect(),
                ),
            );
        }
        if functions.is_empty() {
            schema_object.remove("functions");
        } else {
            schema_object.insert(
                "functions",
                OrderedJson::Object(call_schema_entries(&functions)),
            );
        }
        if actions.is_empty() {
            schema_object.remove("actions");
        } else {
            schema_object.insert(
                "actions",
                OrderedJson::Object(call_schema_entries(&actions)),
            );
        }

        let component_groups = self.spec.component_groups.as_ref().map(|groups| {
            groups
                .iter()
                .map(|group| ComponentGroup {
                    name: group.name.clone(),
                    components: group
                        .components
                        .iter()
                        .filter(|name| !removed.contains_key(*name))
                        .cloned()
                        .collect(),
                    notes: group.notes.clone(),
                })
                .filter(|group| !group.components.is_empty())
                .collect()
        });

        let spec = LibrarySpec {
            id: None,
            // A derived library is a new spec: neither the base id nor its
            // version describes it.
            version: None,
            root: self.spec.root.clone(),
            components,
            component_groups,
            functions,
            actions,
            schema: OrderedJson::Object(schema_object),
            tools: self.spec.tools.clone(),
        };
        Self::new(spec)
    }
}

/// One component passed to [`Library::extend`].
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentDefinition {
    /// The component name.
    pub name: String,
    /// The component's object schema (`$defs` entry).
    pub schema: OrderedJson,
    /// The description, when present.
    pub description: Option<String>,
    /// An authoritative signature; derived from `schema` when absent.
    pub signature: Option<String>,
}

impl ComponentDefinition {
    /// Creates a component definition with a schema.
    pub fn new(name: impl Into<String>, schema: OrderedJson) -> Self {
        Self {
            name: name.into(),
            schema,
            description: None,
            signature: None,
        }
    }

    /// Sets the description.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets an authoritative signature.
    pub fn with_signature(mut self, signature: impl Into<String>) -> Self {
        self.signature = Some(signature.into());
        self
    }
}

/// A component added by [`Library::extend`], optionally joining slots.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentAddition {
    /// The component to add.
    pub component: ComponentDefinition,
    /// Content slots to join: `"Parent.prop"`, or `"Parent"` when the parent
    /// has exactly one content slot.
    pub slots: Option<Vec<String>>,
}

impl ComponentAddition {
    /// Adds a component without joining any slot.
    pub fn new(component: ComponentDefinition) -> Self {
        Self {
            component,
            slots: None,
        }
    }

    /// Adds a component into the listed content slots.
    pub fn in_slots<I, S>(mut self, slots: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.slots = Some(slots.into_iter().map(Into::into).collect());
        self
    }
}

/// Component verbs for [`Library::extend`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComponentExtension {
    /// Components to append.
    pub add: Vec<ComponentAddition>,
    /// Components to replace in place (`override` in the spec).
    pub overrides: Vec<ComponentDefinition>,
    /// Component names to drop.
    pub remove: Vec<String>,
}

/// One custom function or action added by [`Library::extend`].
#[derive(Clone, Debug, PartialEq)]
pub struct CallDefinition {
    /// The call name.
    pub name: String,
    /// The description, when present.
    pub description: Option<String>,
    /// The params object schema; property order is positional order.
    pub params: OrderedJson,
    /// The return schema, for functions only.
    pub returns: Option<OrderedJson>,
}

impl CallDefinition {
    /// Creates a call definition from a params object schema.
    pub fn new(name: impl Into<String>, params: OrderedJson) -> Self {
        Self {
            name: name.into(),
            description: None,
            params,
            returns: None,
        }
    }

    /// Sets the description.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the return schema.
    pub fn with_returns(mut self, returns: OrderedJson) -> Self {
        self.returns = Some(returns);
        self
    }
}

/// Functions and actions for [`Library::extend`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryExtension {
    /// Component verbs.
    pub components: ComponentExtension,
    /// Functions to append.
    pub functions: Vec<CallDefinition>,
    /// Actions to append.
    pub actions: Vec<CallDefinition>,
}

fn unsafe_removal(message: impl Into<String>) -> OpenUiLibraryError {
    OpenUiLibraryError::UnsafeRemoval {
        message: message.into(),
    }
}

fn validate_component_definition(
    definition: &ComponentDefinition,
) -> Result<(), OpenUiLibraryError> {
    let uppercase = definition
        .name
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_uppercase());
    if !is_identifier(&definition.name) || !uppercase {
        return Err(OpenUiLibraryError::InvalidName {
            name: definition.name.clone(),
        });
    }
    if is_reserved_name(&definition.name) {
        return Err(OpenUiLibraryError::ReservedName {
            name: definition.name.clone(),
        });
    }
    let object = object_at(&definition.schema, "$defs entry")?;
    if let Some(properties) = object.get("properties") {
        object_at(properties, "$defs.properties")?;
    }
    Ok(())
}

fn validate_call_definition(definition: &CallDefinition) -> Result<(), OpenUiLibraryError> {
    let uppercase = definition
        .name
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_uppercase());
    if !is_identifier(&definition.name) || !uppercase {
        return Err(OpenUiLibraryError::InvalidName {
            name: definition.name.clone(),
        });
    }
    if is_reserved_name(&definition.name) {
        return Err(OpenUiLibraryError::ReservedName {
            name: definition.name.clone(),
        });
    }
    let object = object_at(&definition.params, "call params")?;
    if let Some(properties) = object.get("properties") {
        object_at(properties, "call params.properties")?;
    }
    Ok(())
}

fn compile_call_definition(
    definition: &CallDefinition,
    context: SignatureContext<'_>,
    is_action: bool,
) -> Result<LibraryCall, OpenUiLibraryError> {
    let params = params_for(&definition.params, &[])?;
    let returns = if is_action {
        None
    } else {
        definition
            .returns
            .clone()
            .filter(|returns| !returns.is_null())
    };
    let signature = signature::derive_call_signature(
        &definition.name,
        &definition.params,
        returns.as_ref(),
        context,
    );
    Ok(LibraryCall {
        name: definition.name.clone(),
        signature,
        description: definition.description.clone(),
        param_index: schema::param_index(&params),
        params,
        params_schema: definition.params.clone(),
        returns,
    })
}

fn call_schema_entries(calls: &[LibraryCall]) -> OrderedObject {
    let mut entries = OrderedObject::with_capacity(calls.len());
    for call in calls {
        let mut entry = OrderedObject::with_capacity(3);
        if let Some(description) = &call.description {
            entry.insert("description", OrderedJson::String(description.clone()));
        }
        entry.insert("params", call.params_schema.clone());
        if let Some(returns) = &call.returns {
            entry.insert("returns", returns.clone());
        }
        entries.insert(call.name.clone(), OrderedJson::Object(entry));
    }
    entries
}

fn is_component_ref(value: &OrderedJson, component_names: &[String]) -> bool {
    value
        .as_object()
        .and_then(|object| object.get("$ref"))
        .and_then(OrderedJson::as_str)
        .map(schema::ref_name)
        .is_some_and(|name| component_names.iter().any(|component| component == name))
}

fn content_union(fragment: &OrderedJson, component_names: &[String]) -> bool {
    let target = if fragment
        .as_object()
        .and_then(|object| object.get("type"))
        .and_then(OrderedJson::as_str)
        == Some("array")
    {
        fragment
            .as_object()
            .and_then(|object| object.get("items"))
            .unwrap_or(fragment)
    } else {
        fragment
    };
    let Some(object) = target.as_object() else {
        return false;
    };
    let options = object
        .get("anyOf")
        .and_then(OrderedJson::as_array)
        .or_else(|| object.get("oneOf").and_then(OrderedJson::as_array));
    options.is_some_and(|options| {
        options
            .iter()
            .any(|option| is_component_ref(option, component_names))
    })
}

fn content_slot_paths(components: &IndexMap<String, ComponentDefinition>) -> Vec<String> {
    let names: Vec<String> = components.keys().cloned().collect();
    let mut slots = Vec::new();
    for (name, component) in components {
        let Some(object) = component.schema.as_object() else {
            continue;
        };
        let Some(properties) = object.get("properties").and_then(OrderedJson::as_object) else {
            continue;
        };
        for (property, fragment) in properties.iter() {
            if content_union(fragment, &names) {
                slots.push(format!("{name}.{property}"));
            }
        }
    }
    slots
}

fn resolve_slot(
    requested: &str,
    component: &str,
    slots: &[String],
    definitions: &IndexMap<String, ComponentDefinition>,
) -> Result<String, OpenUiLibraryError> {
    if slots.iter().any(|slot| slot == requested) {
        return Ok(requested.to_owned());
    }
    let parent = requested.split('.').next().unwrap_or(requested);
    let prefix = format!("{parent}.");
    let candidates: Vec<&String> = slots
        .iter()
        .filter(|slot| slot.starts_with(&prefix))
        .collect();
    if !requested.contains('.') && candidates.len() == 1 {
        return Ok(candidates[0].clone());
    }
    let what = format!("Slot {requested:?} for {component:?}");
    if !definitions.contains_key(parent) {
        return Err(unsafe_removal(format!(
            "{what}: {parent:?} is not in the library."
        )));
    }
    if candidates.is_empty() {
        return Err(unsafe_removal(format!(
            "{what}: {parent:?} has no content slot. A content slot is a prop whose type is a union of components, or an array of such a union."
        )));
    }
    let candidates: Vec<&str> = candidates.into_iter().map(String::as_str).collect();
    Err(unsafe_removal(format!(
        "{what} must be one content slot. Candidates: {}.",
        candidates.join(", ")
    )))
}

fn rewrite_removed(
    value: &mut OrderedJson,
    removed: &[String],
    path: &str,
) -> Result<(), OpenUiLibraryError> {
    match value {
        OrderedJson::Null
        | OrderedJson::Bool(_)
        | OrderedJson::Number(_)
        | OrderedJson::String(_) => Ok(()),
        OrderedJson::Array(values) => {
            for value in values {
                rewrite_removed(value, removed, path)?;
            }
            Ok(())
        }
        OrderedJson::Object(object) => {
            if let Some(reference) = object.get("$ref").and_then(OrderedJson::as_str) {
                let name = schema::ref_name(reference);
                if removed.iter().any(|removed| removed == name) {
                    return Err(unsafe_removal(format!(
                        "Cannot remove {name:?}: it is the only type allowed in {path}."
                    )));
                }
            }
            for keyword in ["anyOf", "oneOf"] {
                let Some(OrderedJson::Array(options)) = object.get_mut(keyword) else {
                    continue;
                };
                let had_options = !options.is_empty();
                let mut removed_here: Vec<String> = Vec::new();
                options.retain(|option| {
                    let name = option
                        .as_object()
                        .and_then(|object| object.get("$ref"))
                        .and_then(OrderedJson::as_str)
                        .map(schema::ref_name);
                    match name {
                        Some(name) if removed.iter().any(|removed| removed == name) => {
                            removed_here.push(name.to_owned());
                            false
                        }
                        _ => true,
                    }
                });
                if had_options && options.is_empty() {
                    let name = removed_here.first().map_or("", String::as_str);
                    return Err(unsafe_removal(format!(
                        "Cannot remove {name:?}: it is the only type allowed in {path}."
                    )));
                }
            }
            let keys: Vec<String> = object.keys().map(str::to_owned).collect();
            for key in keys {
                if key == "$ref" {
                    continue;
                }
                if let Some(value) = object.get_mut(&key) {
                    rewrite_removed(value, removed, path)?;
                }
            }
            Ok(())
        }
    }
}

fn append_slot(value: &mut OrderedJson, added: &[String]) -> Result<(), OpenUiLibraryError> {
    if added.is_empty() {
        return Ok(());
    }
    let is_array = value
        .as_object()
        .and_then(|object| object.get("type"))
        .and_then(OrderedJson::as_str)
        == Some("array");
    let target = if is_array {
        let Some(items) = value
            .as_object_mut()
            .and_then(|object| object.get_mut("items"))
        else {
            return Err(unsafe_removal("Content slot array has no items schema."));
        };
        items
    } else {
        value
    };
    let Some(object) = target.as_object_mut() else {
        return Err(unsafe_removal("Content slot is not an object schema."));
    };
    let keyword = if object.contains_key("anyOf") {
        "anyOf"
    } else if object.contains_key("oneOf") {
        "oneOf"
    } else {
        return Err(unsafe_removal("Content slot is not a union."));
    };
    let Some(OrderedJson::Array(options)) = object.get_mut(keyword) else {
        return Err(unsafe_removal("Content slot union is not an array."));
    };
    for name in added {
        let present = options.iter().any(|option| {
            option
                .as_object()
                .and_then(|object| object.get("$ref"))
                .and_then(OrderedJson::as_str)
                .map(schema::ref_name)
                .is_some_and(|existing| existing == name)
        });
        if !present {
            let mut reference = OrderedObject::with_capacity(1);
            reference.insert("$ref", OrderedJson::String(format!("#/$defs/{name}")));
            options.push(OrderedJson::Object(reference));
        }
    }
    Ok(())
}
