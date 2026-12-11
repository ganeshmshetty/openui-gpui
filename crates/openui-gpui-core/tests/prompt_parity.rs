//! Byte-level prompt parity tests.
//!
//! Goldens:
//! - `fixtures-library-prompt.txt` — generated from the vendored fixture
//!   library with default options.
//! - `compact-prompt.txt` — groups + custom function/action.
//! - `options-prompt.txt` — preamble/examples/edit+inline/rules.
//! - `shared-fixture-prompt.txt` — generated from `shared-fixture-spec.json`.

use openui_gpui_core::library::{
    ComponentAddition, ComponentDefinition, Library, LibraryExtension,
};
use openui_gpui_core::prompt::{PromptOptions, ToolDescriptor, ToolSpec, generate_system_prompt};

const FIXTURE_LIBRARY: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/1.0/library.json"
));
const FIXTURE_PROMPT: &str = include_str!("goldens/fixtures-library-prompt.txt");
const COMPACT_PROMPT: &str = include_str!("goldens/compact-prompt.txt");
const OPTIONS_PROMPT: &str = include_str!("goldens/options-prompt.txt");

const SHARED_SPEC: &str = include_str!("goldens/shared-fixture-spec.json");
const SHARED_PROMPT: &str = include_str!("goldens/shared-fixture-prompt.txt");

const COMPACT_LIBRARY: &str = r##"{
  "root": "App",
  "schema": {
    "properties": {
      "App": { "$ref": "#/$defs/App" },
      "Panel": { "$ref": "#/$defs/Panel" },
      "Stat": { "$ref": "#/$defs/Stat" },
      "Text": { "$ref": "#/$defs/Text" },
      "Input": { "$ref": "#/$defs/Input" }
    },
    "$defs": {
      "App": {
        "type": "object",
        "properties": {
          "title": { "type": "string" },
          "children": { "type": "array", "items": { "anyOf": [{ "$ref": "#/$defs/Panel" }, { "$ref": "#/$defs/Stat" }, { "$ref": "#/$defs/Text" }] } }
        },
        "required": ["title", "children"]
      },
      "Panel": {
        "type": "object",
        "properties": {
          "title": { "type": "string" },
          "children": { "type": "array", "items": { "anyOf": [{ "$ref": "#/$defs/Text" }, { "$ref": "#/$defs/Stat" }] } },
          "collapsed": { "type": "boolean" }
        },
        "required": ["title", "children"]
      },
      "Stat": {
        "type": "object",
        "properties": {
          "label": { "type": "string" },
          "value": { "type": "number" },
          "share": { "anyOf": [{ "$ref": "#/$defs/CopyToClipboard" }, { "$ref": "#/$defs/OpenUrl" }] }
        },
        "required": ["label", "value"]
      },
      "Text": {
        "type": "object",
        "properties": {
          "text": { "type": "string" },
          "tone": { "type": "string", "enum": ["muted", "normal"] }
        },
        "required": ["text"]
      },
      "Input": {
        "type": "object",
        "properties": {
          "name": { "type": "string" },
          "value": { "type": "string" }
        },
        "required": ["name"]
      },
      "ActionExpression": {
        "anyOf": [
          { "type": "object", "properties": { "type": { "type": "string", "const": "open_url" }, "url": { "type": "string" } }, "required": ["type", "url"] },
          { "type": "object", "properties": { "type": { "type": "string", "const": "continue_conversation" }, "context": { "type": "string" } }, "required": ["type"] },
          { "type": "object", "properties": { "type": { "type": "string" }, "params": { "type": "object" } }, "required": ["type"] }
        ]
      },
      "OpenUrl": {
        "type": "object",
        "properties": { "type": { "type": "string", "const": "open_url" }, "url": { "type": "string" } },
        "required": ["type", "url"]
      },
      "CopyToClipboard": {
        "type": "object",
        "properties": { "type": { "type": "string", "const": "CopyToClipboard" }, "params": { "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"] } },
        "required": ["type", "params"]
      }
    },
    "functions": {
      "Percent": {
        "description": "Format part / total as a percentage.",
        "params": {
          "type": "object",
          "properties": { "part": { "type": "number" }, "total": { "type": "number" } },
          "required": ["part", "total"]
        },
        "returns": { "type": "string" }
      }
    },
    "actions": {
      "CopyToClipboard": {
        "description": "Copy text to the clipboard.",
        "params": {
          "type": "object",
          "properties": { "text": { "type": "string" } },
          "required": ["text"]
        }
      }
    }
  },
  "components": {
    "App": {
      "signature": "App(title: string, children: (Panel | Stat | Text)[])",
      "description": "The dashboard shell."
    },
    "Panel": {
      "signature": "Panel(title: string, children: (Text | Stat)[], collapsed?: boolean)",
      "description": "A titled group of rows."
    },
    "Stat": {
      "signature": "Stat(label: string, value: number, share?: @CopyToClipboard | @OpenUrl)",
      "description": "A single KPI."
    },
    "Text": {
      "signature": "Text(text: string, tone?: \"muted\" | \"normal\")",
      "description": "A run of text."
    },
    "Input": {
      "signature": "Input(name: string, value?: $binding<string>)",
      "description": "A text field."
    }
  },
  "componentGroups": [
    {
      "name": "Overview",
      "components": ["Stat", "Panel"],
      "notes": ["- Keep the KPI row above the panels."]
    },
    { "name": "Content", "components": ["Text", "App"] },
    {
      "name": "Forms",
      "components": ["Input"],
      "notes": ["- Wrap fields in a form."]
    }
  ],
  "functions": {
    "Percent": {
      "signature": "Percent(part: number, total: number) → string",
      "description": "Format part / total as a percentage."
    }
  },
  "actions": {
    "CopyToClipboard": {
      "signature": "CopyToClipboard(text: string)",
      "description": "Copy text to the clipboard."
    }
  }
}"##;

const OPTIONS_LIBRARY: &str = r##"{
  "root": "Root",
  "schema": {
    "properties": {
      "Root": { "$ref": "#/$defs/Root" },
      "Text": { "$ref": "#/$defs/Text" }
    },
    "$defs": {
      "Root": {
        "type": "object",
        "properties": { "children": { "type": "array" } },
        "required": ["children"]
      },
      "Text": {
        "type": "object",
        "properties": { "text": { "type": "string" } },
        "required": ["text"]
      }
    }
  },
  "components": {
    "Root": {
      "signature": "Root(children: Component[])",
      "description": "Root component"
    },
    "Text": {
      "signature": "Text(text: string)",
      "description": "Some text"
    }
  }
}"##;

#[test]
fn fixture_library_default_prompt_matches_the_golden() {
    let library = Library::from_json(FIXTURE_LIBRARY).expect("fixture");
    let prompt = generate_system_prompt(&library, &PromptOptions::default());
    assert_eq!(prompt, FIXTURE_PROMPT);
    assert!(!prompt.ends_with('\n'));
    assert!(!prompt.contains('\r'));
}

#[test]
fn compact_custom_library_prompt_matches_the_golden() {
    let library = Library::from_json(COMPACT_LIBRARY).expect("compact");
    let prompt = library.prompt(&PromptOptions::default());
    assert_eq!(prompt, COMPACT_PROMPT);
}

#[test]
fn options_prompt_matches_the_golden() {
    let library = Library::from_json(OPTIONS_LIBRARY).expect("options");
    let options = PromptOptions {
        preamble: Some("You build Acme dashboards.".to_owned()),
        examples: vec!["Example A:\n```\nroot = Root([])\n```".to_owned()],
        tool_examples: vec!["Tool example:\n```\nroot = Root([])\n```".to_owned()],
        edit_mode: Some(true),
        inline_mode: Some(true),
        additional_rules: vec![
            "Never use tables.".to_owned(),
            "Always greet the user.".to_owned(),
        ],
        ..PromptOptions::default()
    };
    let prompt = library.prompt(&options);
    assert_eq!(prompt, OPTIONS_PROMPT);
}

#[test]
fn upstream_shared_fixture_prompt_matches_byte_for_byte() {
    let library = Library::from_json(SHARED_SPEC).expect("shared fixture");
    let prompt = library.prompt(&PromptOptions::default());
    assert_eq!(prompt, SHARED_PROMPT);
    assert_eq!(prompt.len(), SHARED_PROMPT.len());
}

#[test]
fn ungrouped_added_components_appear_under_other() {
    let library = Library::from_json(COMPACT_LIBRARY).expect("compact");
    let badge = ComponentDefinition::new(
        "Badge",
        openui_gpui_core::ordered::OrderedJson::parse(
            r#"{"type":"object","properties":{"label":{"type":"string"}},"required":["label"]}"#,
        )
        .expect("schema"),
    )
    .with_description("A small badge");
    let extended = library
        .extend(&LibraryExtension {
            components: openui_gpui_core::library::ComponentExtension {
                add: vec![ComponentAddition::new(badge)],
                ..Default::default()
            },
            ..Default::default()
        })
        .expect("extend");
    let prompt = extended.prompt(&PromptOptions::default());
    assert!(prompt.contains("\n\n### Other\nBadge(label: string) — A small badge"));
}

#[test]
fn generation_is_deterministic() {
    let library = Library::from_json(FIXTURE_LIBRARY).expect("fixture");
    let first = library.prompt(&PromptOptions::default());
    let second = library.prompt(&PromptOptions::default());
    assert_eq!(first, second);
}

#[test]
fn tools_default_tool_calls_and_bindings_on() {
    let library = Library::from_json(FIXTURE_LIBRARY).expect("fixture");
    let options =
        PromptOptions::default().with_tools([ToolDescriptor::Name("get_weather".to_owned())]);
    let prompt = library.prompt(&options);
    assert!(prompt.contains("## Query — Live Data Fetching"));
    assert!(prompt.contains("## Mutation — Write Operations"));
    assert!(prompt.contains("## Interactive Filters"));
    assert!(prompt.contains("## Data Workflow"));
    assert!(prompt.contains("## Available Tools\n\nUse these"));
    assert!(prompt.contains("- get_weather"));
    assert!(prompt.contains("8. Declare mutable state"));
    assert!(prompt.contains("- @Run(ref: Query | Mutation)"));
    assert!(prompt.contains("- @Set(variable: $variable, value: any)"));
    assert!(prompt.contains("3. Every Query result is referenced"));
    assert!(prompt.contains("5. Every visible filter $binding"));
}

#[test]
fn explicit_tool_calls_false_still_lists_tools() {
    let library = Library::from_json(FIXTURE_LIBRARY).expect("fixture");
    let options = PromptOptions {
        tool_calls: Some(false),
        tools: Some(vec![ToolDescriptor::Name("get_weather".to_owned())]),
        ..PromptOptions::default()
    };
    let prompt = library.prompt(&options);
    assert!(prompt.contains("## Available Tools"));
    assert!(!prompt.contains("## Query — Live Data Fetching"));
    assert!(!prompt.contains("## Mutation — Write Operations"));
    assert!(!prompt.contains("Every Query result"));
    assert!(!prompt.contains("- @Run("));
}

#[test]
fn builtin_functions_false_keeps_only_custom_lines() {
    let library = Library::from_json(FIXTURE_LIBRARY).expect("fixture");
    let options = PromptOptions {
        builtin_functions: Some(false),
        ..PromptOptions::default()
    };
    let prompt = library.prompt(&options);
    assert!(prompt.contains(
        "## Built-in Functions\n\n@Upper(text: string) → string — The text in upper case"
    ));
    assert!(!prompt.contains("Data functions prefixed with `@`"));
    assert!(!prompt.contains("@Count(array: any[])"));
}

#[test]
fn builtin_functions_true_forces_the_full_catalog_on_data() {
    let library = Library::from_json(FIXTURE_LIBRARY).expect("fixture");
    let options = PromptOptions {
        builtin_functions: Some(true),
        ..PromptOptions::default()
    };
    let prompt = library.prompt(&options);
    assert!(prompt.contains("Data functions prefixed with `@`"));
    assert!(prompt.contains("on data. Do NOT hardcode computed values."));
    assert!(prompt.contains("@Each(array: any[], varName: string, template: any)"));
}

#[test]
fn tools_section_matches_the_design_example() {
    let library = Library::from_json(COMPACT_LIBRARY).expect("compact");
    let options = PromptOptions::default().with_tools([
        ToolDescriptor::Name("get_weather".to_owned()),
        ToolDescriptor::Spec(Box::new(ToolSpec {
            name: "search_orders".to_owned(),
            description: Some("Search orders by customer.".to_owned()),
            input_schema: openui_gpui_core::ordered::OrderedJson::parse(
                r#"{"type":"object","properties":{"customer":{"type":"string"},"status":{"type":"string","enum":["open","closed"]},"limit":{"type":"number"}},"required":["customer"]}"#,
            )
            .expect("input"),
            output_schema: openui_gpui_core::ordered::OrderedJson::parse(
                r#"{"type":"object","properties":{"rows":{"type":"array","items":{"type":"object","properties":{"id":{"type":"string"},"total":{"type":"number"}},"required":["id","total"]}},"count":{"type":"number"}},"required":["rows","count"]}"#,
            )
            .expect("output"),
            annotations: None,
        })),
    ]);
    let prompt = library.prompt(&options);
    let expected = r#"## Available Tools

Use these with Query() for read operations or Mutation() for write operations. The LLM decides which is appropriate based on the tool's purpose.

- get_weather
- search_orders(customer: string, status?: "open" | "closed", limit?: number) → {rows: {id: string, total: number}[], count: number}
  Search orders by customer.

### Default values for Query results

Use these shapes as minimal Query defaults:
- search_orders: `{"rows":[],"count":0}`

CRITICAL: Use ONLY the tools listed above in Query() and Mutation() calls. Do NOT invent or guess tool names. If the user asks for functionality that doesn't match any available tool, use realistic mock data instead of fabricating a tool call."#;
    assert!(prompt.contains(expected));
}

#[test]
fn prompt_options_deserialize_from_camel_case_json() {
    let options: PromptOptions = serde_json::from_str(
        r#"{"toolCalls":false,"builtinFunctions":true,"toolExamples":["x"],"additionalRules":["y"],"tools":["get_weather",{"name":"search","inputSchema":{"type":"object"},"outputSchema":{"type":"object"}}]}"#,
    )
    .expect("options");
    assert_eq!(options.tool_calls, Some(false));
    assert_eq!(options.builtin_functions, Some(true));
    assert_eq!(options.tool_examples, ["x"]);
    assert_eq!(options.additional_rules, ["y"]);
    let tools = options.tools.expect("tools");
    assert_eq!(tools.len(), 2);
    assert!(matches!(&tools[0], ToolDescriptor::Name(name) if name == "get_weather"));
    assert!(matches!(&tools[1], ToolDescriptor::Spec(spec) if spec.name == "search"));
}

#[test]
fn prompt_options_accept_null_lists_and_keep_nested_tool_property_order() {
    let options: PromptOptions = serde_json::from_str(
        r#"{"examples":null,"toolExamples":null,"additionalRules":null,"tools":[{"name":"search","inputSchema":{"type":"object","properties":{"z":{"type":"string"},"a":{"type":"number"}}},"outputSchema":{"type":"object"}}]}"#,
    )
    .expect("options");
    assert!(options.examples.is_empty());
    assert!(options.tool_examples.is_empty());
    assert!(options.additional_rules.is_empty());
    let tools = options.tools.expect("tools");
    let ToolDescriptor::Spec(spec) = &tools[0] else {
        panic!("spec");
    };
    let properties = spec
        .input_schema
        .get("properties")
        .and_then(|properties| properties.as_object())
        .expect("properties");
    assert_eq!(properties.keys().collect::<Vec<_>>(), ["z", "a"]);
}
