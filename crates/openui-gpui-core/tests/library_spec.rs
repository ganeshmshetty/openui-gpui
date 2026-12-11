//! LibrarySpec loading, validation, signatures, hints, and extension.
//!
//! The fixture library is the vendored OpenUI 1.0 one. Prompt byte-parity tests
//! live in `tests/prompt_parity.rs`.

use openui_gpui_core::OpenUiLibraryError;
use openui_gpui_core::library::{
    CallDefinition, ComponentAddition, ComponentDefinition, ComponentExtension, Library,
    LibraryExtension,
};
use openui_gpui_core::schema::{PropKind, ScalarType};
use openui_gpui_core::types::{ElementNode, Value};

const FIXTURE_LIBRARY: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/1.0/library.json"
));

fn fixture() -> Library {
    Library::from_json(FIXTURE_LIBRARY).expect("fixture library loads")
}

fn minimal_library(component: &str, root: Option<&str>, groups: Option<&str>) -> String {
    let root = root.map_or(String::new(), |root| format!("\"root\":\"{root}\","));
    let groups = groups.map_or(String::new(), |groups| {
        format!("\"componentGroups\":{groups},")
    });
    format!(
        r##"{{
  {root}{groups}
  "schema": {{
    "properties": {{ "{component}": {{ "$ref": "#/$defs/{component}" }} }},
    "$defs": {{
      "{component}": {{ "type": "object", "properties": {{}} }}
    }}
  }},
  "components": {{
    "{component}": {{ "signature": "{component}()" }}
  }}
}}"##
    )
}

#[test]
fn fixture_components_load_in_exact_order() {
    let library = fixture();
    assert_eq!(library.id(), Some("fixtures"));
    assert_eq!(library.version(), Some("1.0.0"));
    assert_eq!(library.root(), Some("Stack"));
    let names: Vec<&str> = library
        .components()
        .iter()
        .map(|component| component.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Stack",
            "Card",
            "Text",
            "Tag",
            "Metric",
            "Button",
            "Form",
            "Input",
            "Select",
            "SelectItem",
            "Table",
            "Col",
        ]
    );
}

#[test]
fn input_positional_order_and_bindable_props_come_from_the_signature() {
    let library = fixture();
    let input = library.component("Input").expect("Input");
    let names: Vec<&str> = input
        .params
        .iter()
        .map(|param| param.name.as_str())
        .collect();
    assert_eq!(names, ["name", "placeholder", "value", "rules"]);
    assert_eq!(input.param_index.get("name"), Some(&0));
    assert_eq!(input.param_index.get("value"), Some(&2));
    assert!(library.is_bindable("Input", "value"));
    assert!(library.is_bindable("Select", "value"));
    assert!(!library.is_bindable("Input", "name"));
    assert!(!library.is_bindable("Text", "text"));
    assert_eq!(library.prop_index("Input", "rules"), Some(3));
    assert_eq!(
        input.signature,
        "Input(name: string, placeholder?: string, value?: $binding<string>, rules?: {})"
    );
}

#[test]
fn button_action_slots_and_custom_calls_are_classified() {
    let library = fixture();
    let button = library.component("Button").expect("Button");
    let action = button.param("action").expect("action");
    let slot = library.action_slot(&action.schema).expect("action slot");
    assert!(slot.any);
    let share = button.param("share").expect("share");
    let restricted = library.action_slot(&share.schema).expect("restricted slot");
    assert!(!restricted.any);
    assert_eq!(restricted.names, ["CopyToClipboard", "OpenUrl"]);

    let upper = library.function("Upper").expect("Upper");
    assert_eq!(upper.signature, "Upper(text: string) → string");
    assert_eq!(
        upper
            .returns
            .as_ref()
            .and_then(|returns| returns.get("type"))
            .and_then(|value| value.as_str()),
        Some("string")
    );
    let copy = library.action("CopyToClipboard").expect("CopyToClipboard");
    assert_eq!(copy.signature, "CopyToClipboard(text: string)");
    assert!(copy.returns.is_none());
    assert!(library.component_groups().is_none());
}

#[test]
fn component_order_and_slot_classification_follow_schema() {
    let library = fixture();
    let stack = library.component("Stack").expect("Stack");
    let children = stack.param("children").expect("children");
    let items = children.schema.get("items").expect("items");
    let names = library
        .component_slot_names(items)
        .expect("children items is a component slot");
    assert_eq!(names.len(), 12);
    assert_eq!(names[0], "Stack");
    assert!(library.is_required("Stack", "children"));
    assert!(!library.is_required("Card", "children"));
    assert_eq!(
        library.prop_kind(
            &openui_gpui_core::ordered::OrderedJson::parse(
                r#"{"type":"array","items":{"type":"number"}}"#
            )
            .expect("json")
        ),
        PropKind::Array(Some(Box::new(PropKind::Scalar(vec![ScalarType::Number]))))
    );
}

#[test]
fn to_spec_uses_lang_core_field_order_and_omits_version_and_tools() {
    let library = fixture();
    let json = library.to_spec_json();
    assert!(json.starts_with(r#"{"root":"Stack","components":"#));
    let root = json.find("\"root\"").expect("root");
    let components = json.find("\"components\"").expect("components");
    let schema = json.find("\"schema\"").expect("schema");
    let id = json.find("\"id\"").expect("id");
    assert!(root < components && components < schema && schema < id);
    assert!(!json.contains("\"componentGroups\""));
    assert!(!json.contains("\"version\""));
    assert!(!json.contains("\"tools\""));
    assert!(json.ends_with(r#""id":"fixtures"}"#));

    let reloaded = Library::from_json(&json).expect("serialized spec loads");
    assert_eq!(reloaded.components().len(), 12);
    assert_eq!(
        reloaded.component("Input").expect("Input").signature,
        library.component("Input").expect("Input").signature
    );
}

#[test]
fn raw_schema_is_exposed_unchanged() {
    let library = fixture();
    let schema = library.to_json_schema();
    let original = openui_gpui_core::ordered::OrderedJson::parse(FIXTURE_LIBRARY)
        .expect("fixture")
        .get("schema")
        .cloned()
        .expect("schema");
    assert_eq!(schema, &original);
    let input = schema
        .get("$defs")
        .and_then(|defs| defs.get("Input"))
        .and_then(|def| def.get("properties"))
        .expect("Input properties");
    let keys: Vec<&str> = input.as_object().expect("object").keys().collect();
    assert_eq!(keys, ["name", "placeholder", "value", "rules"]);
}

#[test]
fn validation_rejects_duplicate_names() {
    let library = fixture();
    let mut spec = library.to_spec();
    let duplicate = spec.components[0].clone();
    spec.components.push(duplicate);
    assert!(matches!(
        Library::new(spec),
        Err(OpenUiLibraryError::DuplicateComponent { .. })
    ));
}

#[test]
fn validation_rejects_duplicate_functions_and_actions() {
    let library = fixture();
    let mut function_spec = library.to_spec();
    let function = function_spec.functions[0].clone();
    function_spec.functions.push(function);
    assert!(matches!(
        Library::new(function_spec),
        Err(OpenUiLibraryError::DuplicateFunction { .. })
    ));

    let mut action_spec = library.to_spec();
    let action = action_spec.actions[0].clone();
    action_spec.actions.push(action);
    assert!(matches!(
        Library::new(action_spec),
        Err(OpenUiLibraryError::DuplicateAction { .. })
    ));
}

#[test]
fn validation_rejects_required_after_optional() {
    let json = r##"{
      "schema": {
        "properties": { "Thing": { "$ref": "#/$defs/Thing" } },
        "$defs": {
          "Thing": {
            "type": "object",
            "properties": { "a": { "type": "string" }, "b": { "type": "string" } },
            "required": ["b"]
          }
        }
      },
      "components": { "Thing": { "signature": "Thing(a?: string, b: string)" } }
    }"##;
    assert!(matches!(
        Library::from_json(json),
        Err(OpenUiLibraryError::RequiredAfterOptional { ref component, ref prop })
            if component == "Thing" && prop == "b"
    ));
}

#[test]
fn validation_rejects_reserved_and_lowercase_names() {
    assert!(matches!(
        Library::from_json(&minimal_library("Action", None, None)),
        Err(OpenUiLibraryError::ReservedName { ref name }) if name == "Action"
    ));
    assert!(matches!(
        Library::from_json(&minimal_library("card", None, None)),
        Err(OpenUiLibraryError::InvalidName { ref name }) if name == "card"
    ));
    assert!(matches!(
        Library::from_json(&minimal_library("Query", None, None)),
        Err(OpenUiLibraryError::ReservedName { ref name }) if name == "Query"
    ));
}

#[test]
fn validation_rejects_unknown_root_and_group_member() {
    assert!(matches!(
        Library::from_json(&minimal_library("Card", Some("Missing"), None)),
        Err(OpenUiLibraryError::UnknownRoot { ref name }) if name == "Missing"
    ));
    let groups = r#"[{ "name": "Layout", "components": ["Nope"] }]"#;
    assert!(matches!(
        Library::from_json(&minimal_library("Card", None, Some(groups))),
        Err(OpenUiLibraryError::UnknownGroupComponent { ref group, ref component })
            if group == "Layout" && component == "Nope"
    ));
}

#[test]
fn rebuilt_signature_uses_the_schema_and_keeps_binding_markers() {
    let library = fixture();
    assert_eq!(
        library.rebuilt_signature("Input").as_deref(),
        Some("Input(name: string, placeholder?: string, value?: $binding<string>, rules?: {})")
    );
    let button = library.rebuilt_signature("Button").expect("Button");
    assert!(button.contains("action?: ActionExpression"));
    assert!(button.contains("share?: @CopyToClipboard | @OpenUrl"));
    let stack = library.rebuilt_signature("Stack").expect("Stack");
    assert!(stack.starts_with("Stack(children: ("));
    assert!(stack.ends_with("direction?: \"row\" | \"column\")"));
}

#[test]
fn component_only_slots_accept_any_registered_component() {
    let library = fixture();
    let table = library.component("Table").expect("Table");
    let columns = table.param("columns").expect("columns");
    let items = columns.schema.get("items").expect("items");
    let text = Value::Element(std::sync::Arc::new(ElementNode::new(
        "Text",
        Default::default(),
    )));
    assert!(library.accepts_value(items, &text));
    assert!(!library.accepts_value(items, &Value::string("not a component")));
    assert!(!library.accepts_value(
        items,
        &Value::Object(std::sync::Arc::new(Default::default()))
    ));
}

#[test]
fn error_hints_are_prop_names_with_required_stars() {
    let library = fixture();
    assert_eq!(
        library.short_signature("Button").as_deref(),
        Some("Button(label*, action, variant, share)")
    );
    assert_eq!(
        library.error_hint("Button").as_deref(),
        Some("Signature: Button(label*, action, variant, share) — * marks required")
    );
    assert_eq!(
        library.available_components_hint().as_deref(),
        Some(
            "Available components: Stack, Card, Text, Tag, Metric, Button, Form, Input, Select, SelectItem, Table, Col"
        )
    );
    assert_eq!(
        library.inline_reserved_hint("Card"),
        "Declare as a top-level statement: myVar = Card(...)"
    );
}

#[test]
fn accepts_value_matches_scalars_arrays_objects_and_slots() {
    let library = fixture();
    let button = library.component("Button").expect("Button");
    let action = button.param("action").expect("action");
    let text = library.component("Text").expect("Text");
    let text_schema = &text.param("text").expect("text").schema;
    assert!(library.accepts_value(text_schema, &Value::string("hi")));
    assert!(!library.accepts_value(text_schema, &Value::Number(1.0)));
    assert!(matches!(
        library.action_slot(&action.schema),
        Some(slot) if slot.any
    ));
    let stack = library.component("Stack").expect("Stack");
    let children = &stack.param("children").expect("children").schema;
    let items = children.get("items").expect("items");
    assert!(library.component_slot_names(items).is_some());
    assert!(!library.accepts_value(
        items,
        &Value::Array(std::sync::Arc::new(vec![Value::Number(1.0)]))
    ));
}

#[test]
fn extend_adds_components_to_slots_and_leaves_the_base_unchanged() {
    let base = fixture();
    let badge = ComponentDefinition::new(
        "Badge",
        openui_gpui_core::ordered::OrderedJson::parse(
            r#"{"type":"object","properties":{"label":{"type":"string"}},"required":["label"]}"#,
        )
        .expect("schema"),
    )
    .with_description("A small badge");
    let extension = LibraryExtension {
        components: ComponentExtension {
            add: vec![ComponentAddition::new(badge).in_slots(["Stack.children", "Card"])],
            ..ComponentExtension::default()
        },
        ..LibraryExtension::default()
    };
    let extended = base.extend(&extension).expect("extend");
    assert_eq!(base.components().len(), 12);
    assert_eq!(extended.components().len(), 13);
    assert_eq!(extended.id(), None);
    assert_eq!(extended.version(), None);
    assert_eq!(
        extended.component("Badge").expect("Badge").signature,
        "Badge(label: string)"
    );

    let stack = extended.component("Stack").expect("Stack");
    let children = stack.param("children").expect("children").schema.clone();
    let items = children.get("items").expect("items");
    let names = extended.component_slot_names(items).expect("slot");
    assert!(names.iter().any(|name| name == "Badge"));
    let card = extended.component("Card").expect("Card");
    let children = card.param("children").expect("children").schema.clone();
    let items = children.get("items").expect("items");
    let names = extended.component_slot_names(items).expect("slot");
    assert!(names.iter().any(|name| name == "Badge"));
}

#[test]
fn extend_override_keeps_position_and_remove_updates_unions_and_groups() {
    let base = fixture();
    let metric = ComponentDefinition::new(
        "Metric",
        openui_gpui_core::ordered::OrderedJson::parse(
            r#"{"type":"object","properties":{"label":{"type":"string"},"value":{"type":"number"},"trend":{"type":"string","enum":["up","down"]}},"required":["label","value"]}"#,
        )
        .expect("schema"),
    )
    .with_description("A labeled number with a trend");
    let extension = LibraryExtension {
        components: ComponentExtension {
            overrides: vec![metric],
            remove: vec!["Tag".to_owned()],
            ..ComponentExtension::default()
        },
        functions: vec![CallDefinition::new(
            "Lower",
            openui_gpui_core::ordered::OrderedJson::parse(
                r#"{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}"#,
            )
            .expect("schema"),
        )
        .with_returns(
            openui_gpui_core::ordered::OrderedJson::parse(r#"{"type":"string"}"#).expect("schema"),
        )],
        ..LibraryExtension::default()
    };
    let extended = base.extend(&extension).expect("extend");
    assert_eq!(extended.components().len(), 11);
    assert_eq!(
        extended
            .components()
            .iter()
            .position(|component| component.name == "Metric"),
        Some(3),
        "override keeps its position after the earlier removal"
    );
    assert_eq!(
        extended.component("Metric").expect("Metric").signature,
        r#"Metric(label: string, value: number, trend?: "up" | "down")"#
    );
    assert!(extended.component("Tag").is_none());
    assert_eq!(
        extended.function("Lower").expect("Lower").signature,
        "Lower(text: string) → string"
    );
    let stack = extended.component("Stack").expect("Stack");
    let items = stack
        .param("children")
        .expect("children")
        .schema
        .get("items")
        .expect("items");
    assert!(
        !extended
            .component_slot_names(items)
            .expect("slot")
            .iter()
            .any(|name| name == "Tag")
    );
}

#[test]
fn extend_rejects_unsafe_removals_and_duplicates() {
    let base = fixture();
    let remove_root = LibraryExtension {
        components: ComponentExtension {
            remove: vec!["Stack".to_owned()],
            ..ComponentExtension::default()
        },
        ..LibraryExtension::default()
    };
    assert!(matches!(
        base.extend(&remove_root),
        Err(OpenUiLibraryError::UnsafeRemoval { .. })
    ));

    let remove_only = LibraryExtension {
        components: ComponentExtension {
            remove: vec!["Col".to_owned()],
            ..ComponentExtension::default()
        },
        ..LibraryExtension::default()
    };
    assert!(matches!(
        base.extend(&remove_only),
        Err(OpenUiLibraryError::UnsafeRemoval { .. })
    ));

    let duplicate = LibraryExtension {
        components: ComponentExtension {
            add: vec![ComponentAddition::new(ComponentDefinition::new(
                "Text",
                openui_gpui_core::ordered::OrderedJson::parse(r#"{"type":"object"}"#)
                    .expect("schema"),
            ))],
            ..ComponentExtension::default()
        },
        ..LibraryExtension::default()
    };
    assert!(matches!(
        base.extend(&duplicate),
        Err(OpenUiLibraryError::DuplicateComponent { .. })
    ));
}

#[test]
fn component_groups_are_preserved_and_pruned_by_removal() {
    let json = r##"{
      "root": "Card",
      "componentGroups": [
        { "name": "Layout", "components": ["Card", "Text"] },
        { "name": "Text only", "components": ["Text"] }
      ],
      "schema": {
        "properties": {
          "Card": { "$ref": "#/$defs/Card" },
          "Text": { "$ref": "#/$defs/Text" }
        },
        "$defs": {
          "Card": { "type": "object", "properties": { "title": { "type": "string" } }, "required": ["title"] },
          "Text": { "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"] }
        }
      },
      "components": {
        "Card": { "signature": "Card(title: string)", "description": "A card" },
        "Text": { "signature": "Text(text: string)", "description": "Text" }
      }
    }"##;
    let library = Library::from_json(json).expect("library");
    let extended = library
        .extend(&LibraryExtension {
            components: ComponentExtension {
                remove: vec!["Text".to_owned()],
                ..ComponentExtension::default()
            },
            ..LibraryExtension::default()
        })
        .expect("remove Text");
    let groups = extended.component_groups().expect("groups");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].name, "Layout");
    assert_eq!(groups[0].components, ["Card"]);
}
