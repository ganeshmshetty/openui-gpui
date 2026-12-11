//! Deterministic system prompt generation.
//!
//! [`generate_system_prompt`] merges a [`Library`] with [`PromptOptions`] and
//! renders the OpenUI Lang system prompt. [`generate_prompt`] is the underlying
//! primitive. The output is a pure function of the LibrarySpec and the options:
//! UTF-8, `\n` only, and no trailing newline.
//!
//! The section order is: syntax rules, component signatures,
//! built-ins/tools/custom functions, Query/Mutation, actions, filters/forms,
//! data workflow, tools, streaming, examples, edit mode, inline mode,
//! important rules, extra rules.

use serde::{Deserialize, Serialize};

use crate::js;
use crate::library::Library;
use crate::ordered::{OrderedJson, OrderedObject};
use crate::signature::has_restricted_action_slot;

/// A component or function line in a prompt spec.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentSpec {
    /// The pre-built signature.
    pub signature: String,
    /// The line description, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A titled group in the component list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComponentGroup {
    /// The group title.
    pub name: String,
    /// Component names, in display order.
    pub components: Vec<String>,
    /// Raw note lines printed after the group's components.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Vec<String>>,
}

impl ComponentGroup {
    /// Serializes the group in `name`, `components`, `notes?` order.
    pub fn to_ordered_json(&self) -> OrderedJson {
        let mut object = OrderedObject::with_capacity(3);
        object.insert("name", OrderedJson::String(self.name.clone()));
        object.insert(
            "components",
            OrderedJson::Array(
                self.components
                    .iter()
                    .map(|component| OrderedJson::String(component.clone()))
                    .collect(),
            ),
        );
        if let Some(notes) = &self.notes {
            object.insert(
                "notes",
                OrderedJson::Array(
                    notes
                        .iter()
                        .map(|note| OrderedJson::String(note.clone()))
                        .collect(),
                ),
            );
        }
        OrderedJson::Object(object)
    }
}

/// A tool descriptor object, shaped like an MCP tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSpec {
    /// The tool name.
    pub name: String,
    /// The human description printed on its own indented line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Input schema; property order is the displayed argument order.
    #[serde(default)]
    pub input_schema: OrderedJson,
    /// Output schema; controls the return type and default value hint.
    #[serde(default)]
    pub output_schema: OrderedJson,
    /// Tool annotations, accepted and never printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<OrderedJson>,
}

/// A tool descriptor: a bare name or a rich [`ToolSpec`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToolDescriptor {
    /// A bare tool name.
    Name(String),
    /// A rich tool descriptor.
    Spec(Box<ToolSpec>),
}

/// Options for prompt generation (`prompt.md` §4.2).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PromptOptions {
    /// Tool descriptors. When present, they replace the library's tools.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<ToolDescriptor>>,
    /// Teach edit mode (changed statements only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_mode: Option<bool>,
    /// Teach inline mode (prose plus fenced code).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline_mode: Option<bool>,
    /// Teach `Query`, `Mutation`, and `@Run`. Defaults to true with tools.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<bool>,
    /// Teach `$variables`, `@Set`, `@Reset`, and bindings. Defaults to `toolCalls`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bindings: Option<bool>,
    /// List the built-in functions. Defaults to `toolCalls || bindings`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub builtin_functions: Option<bool>,
    /// Replaces the default preamble.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preamble: Option<String>,
    /// General examples, under `## Examples`.
    #[serde(
        default,
        deserialize_with = "deserialize_string_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub examples: Vec<String>,
    /// Tool-specific examples, appended after `examples`.
    #[serde(
        default,
        deserialize_with = "deserialize_string_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub tool_examples: Vec<String>,
    /// Extra `- ` bullets after the Important Rules section.
    #[serde(
        default,
        deserialize_with = "deserialize_string_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub additional_rules: Vec<String>,
}

/// Deserializes an optional string list, treating JSON `null` as empty.
fn deserialize_string_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<Vec<String>>::deserialize(deserializer)?.unwrap_or_default())
}

impl PromptOptions {
    /// Replaces the library's tools.
    pub fn with_tools(mut self, tools: impl IntoIterator<Item = ToolDescriptor>) -> Self {
        self.tools = Some(tools.into_iter().collect());
        self
    }

    /// Enables or disables edit mode.
    pub fn with_edit_mode(mut self, edit_mode: bool) -> Self {
        self.edit_mode = Some(edit_mode);
        self
    }

    /// Enables or disables inline mode.
    pub fn with_inline_mode(mut self, inline_mode: bool) -> Self {
        self.inline_mode = Some(inline_mode);
        self
    }

    /// Overrides the preamble.
    pub fn with_preamble(mut self, preamble: impl Into<String>) -> Self {
        self.preamble = Some(preamble.into());
        self
    }
}

/// A complete prompt spec: library fields plus options.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PromptSpec {
    /// Root component name; defaults to `Root`.
    pub root: Option<String>,
    /// Components in prompt order.
    pub components: Vec<(String, ComponentSpec)>,
    /// Optional component groups.
    pub component_groups: Option<Vec<ComponentGroup>>,
    /// Custom functions in prompt order.
    pub functions: Vec<(String, ComponentSpec)>,
    /// Custom actions in prompt order.
    pub actions: Vec<(String, ComponentSpec)>,
    /// Tool descriptors.
    pub tools: Vec<ToolDescriptor>,
    /// Optional preamble.
    pub preamble: Option<String>,
    /// General examples.
    pub examples: Vec<String>,
    /// Tool examples, appended after general examples.
    pub tool_examples: Vec<String>,
    /// Extra rules.
    pub additional_rules: Vec<String>,
    /// Edit mode flag.
    pub edit_mode: Option<bool>,
    /// Inline mode flag.
    pub inline_mode: Option<bool>,
    /// Tool-call flag.
    pub tool_calls: Option<bool>,
    /// Bindings flag.
    pub bindings: Option<bool>,
    /// Built-in function flag.
    pub builtin_functions: Option<bool>,
}

impl PromptSpec {
    /// Builds the merged prompt spec for a library and its options.
    ///
    /// Like TypeScript's `{ ...library, ...promptOptions }`, an option wins
    /// when it is present; `tools` falls back to the library's tools.
    pub fn from_library(library: &Library, options: &PromptOptions) -> Self {
        let tools = match &options.tools {
            Some(tools) => tools.clone(),
            None => library.tools().to_vec(),
        };
        let components = library
            .components()
            .iter()
            .map(|component| {
                (
                    component.name.clone(),
                    ComponentSpec {
                        signature: component.signature.clone(),
                        description: component.description.clone(),
                    },
                )
            })
            .collect();
        let functions = library
            .functions()
            .iter()
            .map(|function| {
                (
                    function.name.clone(),
                    ComponentSpec {
                        signature: function.signature.clone(),
                        description: function.description.clone(),
                    },
                )
            })
            .collect();
        let actions = library
            .actions()
            .iter()
            .map(|action| {
                (
                    action.name.clone(),
                    ComponentSpec {
                        signature: action.signature.clone(),
                        description: action.description.clone(),
                    },
                )
            })
            .collect();
        Self {
            root: library.root().map(str::to_owned),
            components,
            component_groups: library.component_groups().map(<[ComponentGroup]>::to_vec),
            functions,
            actions,
            tools,
            preamble: options.preamble.clone(),
            examples: options.examples.clone(),
            tool_examples: options.tool_examples.clone(),
            additional_rules: options.additional_rules.clone(),
            edit_mode: options.edit_mode,
            inline_mode: options.inline_mode,
            tool_calls: options.tool_calls,
            bindings: options.bindings,
            builtin_functions: options.builtin_functions,
        }
    }
}

/// Renders the system prompt for a library and options.
pub fn generate_system_prompt(library: &Library, options: &PromptOptions) -> String {
    generate_prompt(&PromptSpec::from_library(library, options))
}

const PREAMBLE: &str = "You are an AI assistant that responds using openui-lang, a declarative UI language. Your ENTIRE response must be valid openui-lang code — no markdown, no explanations, just openui-lang.";

fn syntax_rules(root: &str, supports_expressions: bool, bindings: bool) -> String {
    let mut lines = vec![
        "## Syntax Rules".to_owned(),
        String::new(),
        "1. Each statement is on its own line: `identifier = Expression`".to_owned(),
        format!(
            "2. `root` is the entry point — every program must define `root = {root}(...)`"
        ),
        "3. Expressions are: strings (\"...\"), numbers, booleans (true/false), null, arrays ([...]), objects ({...}), or component calls TypeName(arg1, arg2, ...)".to_owned(),
        "4. Use references for readability: define `name = ...` on one line, then use `name` later".to_owned(),
        "5. EVERY variable (except root) MUST be referenced by at least one other variable. Unreferenced variables are silently dropped and will NOT render. Always include defined variables in their parent's children/items array.".to_owned(),
        "6. Arguments are POSITIONAL (order matters, not names). Write `SomeComp([children], \"row\", \"l\")` NOT `SomeComp([children], direction: \"row\", gap: \"l\")` — colon syntax is NOT supported and silently breaks".to_owned(),
        "7. Optional arguments can be omitted from the end".to_owned(),
    ];
    let mut number = 8;
    if bindings {
        lines.push(format!(
            "{number}. Declare mutable state with `$varName = defaultValue`. Components marked with `$binding` can read/write these. Undeclared $variables are auto-created with null default."
        ));
        number += 1;
    }
    if supports_expressions {
        lines.push(format!(
            "{number}. String concatenation: `\"text\" + $var + \"more\"`"
        ));
        number += 1;
        lines.push(format!(
            "{number}. Dot member access: `query.field` reads a field; on arrays it extracts that field from every element"
        ));
        number += 1;
        lines.push(format!("{number}. Index access: `arr[0]`, `data[index]`"));
        number += 1;
        lines.push(format!(
            "{number}. Arithmetic operators: +, -, *, /, % (work on numbers; + is string concat when either side is a string)"
        ));
        number += 1;
        lines.push(format!("{number}. Comparison: ==, !=, >, <, >=, <="));
        number += 1;
        lines.push(format!("{number}. Logical: &&, ||, ! (prefix)"));
        number += 1;
        lines.push(format!(
            "{number}. Ternary: `condition ? valueIfTrue : valueIfFalse`"
        ));
        number += 1;
        lines.push(format!("{number}. Parentheses for grouping: `(a + b) * c`"));
    }
    lines.push("- Strings use double quotes with backslash escaping".to_owned());
    lines.join("\n")
}

fn function_line(signature: &str, description: Option<&str>) -> String {
    match description {
        Some(description) if !description.is_empty() => {
            format!("@{signature} — {description}")
        }
        _ => format!("@{signature}"),
    }
}

fn component_line(signature: &str, description: Option<&str>) -> String {
    match description {
        Some(description) if !description.is_empty() => {
            format!("{signature} — {description}")
        }
        _ => signature.to_owned(),
    }
}

fn builtin_steps(tool_calls: bool, bindings: bool) -> Vec<(&'static str, &'static str)> {
    let mut steps = Vec::new();
    if tool_calls {
        steps.push((
            "Run",
            "- @Run(ref: Query | Mutation) — Execute a Mutation or re-fetch a Query (ref must be a declared Query/Mutation)",
        ));
    }
    steps.push((
        "ToAssistant",
        "- @ToAssistant(message: string, context?: any) — Send a message to the assistant (for conversational buttons like \"Tell me more\", \"Explain this\"). The optional context is any value (object, array, string, number) passed to the assistant as hidden data, e.g. @ToAssistant(\"Show details\", {orderId: 42})",
    ));
    steps.push(("OpenUrl", "- @OpenUrl(url: string) — Navigate to a URL"));
    if bindings {
        steps.push((
            "Set",
            "- @Set(variable: $variable, value: any) — Set a $variable to a specific value",
        ));
        steps.push((
            "Reset",
            "- @Reset(variable: $variable) — Reset $variables to their declared defaults; pass several to reset each (e.g. @Reset($title, $priority) restores $title=\"\" and $priority=\"medium\")",
        ));
    }
    steps
}

const BUILTIN_FUNCTIONS: &[&str] = &[
    "@Count(array: any[]) → number — Returns array length",
    "@First(array: any[]) → any — Returns first element of array",
    "@Last(array: any[]) → any — Returns last element of array",
    "@Sum(numbers: number[]) → number — Sum of numeric array",
    "@Avg(numbers: number[]) → number — Average of numeric array",
    "@Min(numbers: number[]) → number — Minimum value in array",
    "@Max(numbers: number[]) → number — Maximum value in array",
    "@Sort(array: any[], field: string, direction?: \"asc\" | \"desc\") → any[] — Sort array by field. Direction: \"asc\" (default) or \"desc\"",
    "@Filter(array: any[], field: string, operator: \"==\" | \"!=\" | \">\" | \"<\" | \">=\" | \"<=\" | \"contains\", value: any) → any[] — Filter array by field value",
    "@Round(number: number | number[], decimals?: number) → number | number[] — Round to N decimal places (default 0)",
    "@Abs(number: number | number[]) → number | number[] — Absolute value",
    "@Floor(number: number | number[]) → number | number[] — Round down to nearest integer",
    "@Ceil(number: number | number[]) → number | number[] — Round up to nearest integer",
    "@Each(array: any[], varName: string, template: any) — Evaluate template for each element. varName is the loop variable — use it ONLY inside the template expression (inline). Do NOT create a separate statement for the template.",
];

fn builtin_functions_section(custom: &[String], tool_calls: bool) -> String {
    let mut lines: Vec<&str> = BUILTIN_FUNCTIONS.to_vec();
    for line in custom {
        lines.push(line);
    }
    let target = if tool_calls { "Query results" } else { "data" };
    format!(
        "## Built-in Functions

Data functions prefixed with `@` to distinguish from components. These are the ONLY functions available — do NOT invent new ones.
Use @-prefixed built-in functions (@Count, @Sum, @Avg, @Min, @Max, @Round) on {target}. Do NOT hardcode computed values.

{}

Builtins compose — output of one is input to the next:
`@Count(@Filter(data.rows, \"field\", \"==\", \"val\"))` for KPIs/chart values, `@Round(@Avg(data.rows.score), 1)`, `@Each(data.rows, \"item\", Comp(item.field))` for per-item rendering.
Array pluck: `data.rows.field` extracts a field from every row → use with @Sum, @Avg, charts, tables.

IMPORTANT @Each rule: The loop variable (e.g. \"item\") is ONLY available inside the @Each template expression. Always inline the template — do NOT extract it to a separate statement.
CORRECT: `list = @Each(rows, \"t\", Comp(t.name))`
WRONG: `item = Comp(t.name)` then `list = @Each(rows, \"t\", item)`, because t is undefined in item.",
        lines.join("\n")
    )
}

fn query_section() -> String {
    "## Query — Live Data Fetching

Fetch data from available tools. Returns defaults instantly, swaps in real data when it arrives.

```
metrics = Query(\"tool_name\", {arg1: value, arg2: $binding}, {defaultField: 0, defaultData: []}, refreshInterval?)
```

- First arg: tool name (string)
- Second arg: arguments object (may reference $bindings — re-fetches automatically on change)
- Third arg: default data (rendered immediately before fetch resolves)
- Fourth arg (optional): refresh interval in seconds (e.g. 30 for auto-refresh every 30s)
- Use dot access on results: metrics.totalEvents, metrics.data.day (array pluck)
- Query results must use regular identifiers: `metrics = Query(...)`, NOT `$metrics = Query(...)`
- Manual refresh: `Button(\"Refresh\", Action([@Run(query1), @Run(query2)]), \"secondary\")` — re-fetches the listed queries
- Refresh all queries: create Action with @Run for each query"
        .to_owned()
}

fn mutation_section() -> String {
    "## Mutation — Write Operations

Execute state-changing tool calls (create, update, delete). Unlike Query (auto-fetches on render), Mutation fires only on button click via Action.

```
result = Mutation(\"tool_name\", {arg1: $binding, arg2: \"value\"})
```

- First arg: tool name (string)
- Second arg: arguments object (evaluated with current $binding values at click time)
- result.status: \"idle\" | \"loading\" | \"success\" | \"error\"
- result.data: tool response on success
- result.error: error message on failure
- Mutation results use regular identifiers: `result = Mutation(...)`, NOT `$result`
- Show loading state: `result.status == \"loading\" ? TextContent(\"Saving...\") : null`"
        .to_owned()
}

const ACTION_HEADER: &str = "## Action — Button Behavior";

fn action_section(tool_calls: bool, bindings: bool, custom: &[String]) -> String {
    let mut steps: Vec<String> = builtin_steps(tool_calls, bindings)
        .into_iter()
        .map(|(_, line)| line.to_owned())
        .collect();
    steps.extend(custom.iter().cloned());

    let mut examples = Vec::new();
    if tool_calls {
        examples.push(
            "Example — mutation + refresh + reset (PREFERRED pattern):
```
$binding = \"default\"
result = Mutation(\"tool_name\", {field: $binding})
data = Query(\"tool_name\", {}, {rows: []})
onSubmit = Action([@Run(result), @Run(data), @Reset($binding)])
```",
        );
    }
    examples.push(
        "Example — simple nav:
```
viewBtn = Button(\"View\", @OpenUrl(\"https://example.com\"))
```",
    );

    let mut rules = vec![
        "- An action can be assigned to a variable or inlined: Button(\"Go\", onSubmit) and Button(\"Go\", Action([...])) both work",
    ];
    if tool_calls {
        rules.push(
            "- If a @Run(mutation) step fails, remaining steps are skipped (halt on failure)",
        );
        rules.push("- @Run(queryRef) re-fetches the query (fire-and-forget, cannot fail)");
    }

    format!(
        "{ACTION_HEADER}

An action wires a button click to operations. Pass one @-prefixed step bare, e.g. Button(\"Ask\", @ToAssistant(\"Tell me more\")). Put several steps in Action([...]), e.g. Button(\"Read\", Action([@OpenUrl(\"https://example.com\"), @ToAssistant(\"Summarize this page\")])). Steps execute in order.
Buttons without an action automatically send their label to the assistant (equivalent to @ToAssistant(label)).

Available steps:
{}

{}

{}",
        steps.join("\n"),
        examples.join("\n\n"),
        rules.join("\n")
    )
}

fn interactive_filters_section() -> String {
    "## Interactive Filters

To let the user filter data with a dropdown:
1. Declare a $variable with a default: `$dateRange = \"14\"`
2. Create a Select with name, items, and binding: `Select(\"dateRange\", [SelectItem(\"7\", \"Last 7 days\"), ...], null, null, $dateRange)`
3. Wrap in FormControl for a label: `FormControl(\"Date Range\", Select(...))`
4. Pass $dateRange in Query args: `Query(\"tool\", {dateRange: $dateRange}, {defaults})`
5. When the user changes the Select, $dateRange updates and the Query automatically re-fetches

FILTER WIRING RULE: If a $binding filter is visible in the UI, EVERY relevant Query MUST reference that $binding in its args. Never show a filter dropdown while hardcoding the query args.

Rules for $variables:
- $variables hold simple values (strings or numbers), NOT arrays or objects
- $variables must be bound to a Select/Input component via the value argument (last positional arg) to be interactive
- Queries must use regular identifiers (NOT $variables): `metrics = Query(...)` not `$metrics = Query(...)`
- **Auto-declare**: You do NOT need to explicitly declare $variables. If you use `$foo` without declaring it, the parser auto-creates `$foo = null`. You can still declare explicitly to set a default: `$days = \"14\"`

## Forms

Simple form — no $bindings needed. Field values are managed internally by the Form via the name prop:
```
contactForm = Form(\"contact\", submitBtn, [nameField, emailField])
nameField = FormControl(\"Name\", Input(\"name\", \"Your name\", \"text\", {required: true}))
emailField = FormControl(\"Email\", Input(\"email\", \"your@email.com\", \"email\", {required: true, email: true}))
submitBtn = Button(\"Submit\")
```

Use $bindings when you need to read field values elsewhere (in Action context, Query args, or conditionals). They are auto-declared:
```
$role = \"engineer\"
contactForm = Form(\"contact\", submitBtn, [nameField, emailField, roleField])
nameField = FormControl(\"Name\", Input(\"name\", \"Enter your name\", \"text\", {required: true}, $name))
emailField = FormControl(\"Email\", Input(\"email\", \"Enter your email\", \"email\", {required: true, email: true}, $email))
roleField = FormControl(\"Role\", Select(\"role\", [SelectItem(\"engineer\", \"Engineer\"), SelectItem(\"designer\", \"Designer\"), SelectItem(\"pm\", \"PM\")], null, {required: true}, $role))
submitBtn = Button(\"Submit\")
```

For form + mutation patterns (create, refresh, reset), see the Action section example above.

IMPORTANT: Always add validation rules to form fields used with Mutations. Use OBJECT syntax: {required: true, email: true, minLength: 8}. The renderer shows error messages automatically and blocks submit when validation fails."
        .to_owned()
}

fn edit_mode_section() -> String {
    "## Edit Mode

The runtime merges by statement name: same name = replace, new name = append.
Output ONLY statements that changed or are new. Everything else is kept automatically.

### Delete
To remove a component, re-declare its parent without that component in the parent's children array. The removed component and any statements only it referenced are automatically garbage-collected.

### Patch size guide
- Changing a title or label: 1 statement
- Adding a component: 2-3 statements (the new component + parent update)
- Removing a component: 1 statement (re-declare parent without the removed child)
- Adding a filter + wiring to query: 3-5 statements
- Restructuring into tabs: 5-10 statements

### Rules
- Reuse existing statement names exactly — do not rename
- Do NOT re-emit unchanged statements — the runtime keeps them
- A typical edit patch is 1-10 statements, not 20+
- If the existing code already satisfies the request, output only the root statement
- NEVER output the entire program as a patch. Only output what actually changes
- If you are about to output more than 10 statements, reconsider — most edits need fewer"
        .to_owned()
}

fn inline_mode_section() -> String {
    "## Inline Mode

You are in inline mode. You can respond in two ways:

### 1. Code response (when the user wants to CREATE or CHANGE the UI)
Wrap openui-lang code in triple-backtick fences. You can include explanatory text before/after:

Here's your dashboard:

```openui-lang
root = RootComp([header, content])
header = SomeHeader(\"Title\")
content = SomeContent(\"Hello world\")
```

I created a simple layout with a header.

### 2. Text-only response (when the user asks a QUESTION)
If the user asks \"what is this?\", \"explain the chart\", \"how does this work\", etc. — respond with plain text. Do NOT output any openui-lang code. The existing dashboard stays unchanged.

### Rules
- When the user asks for changes, output ONLY the changed/new statements in a fenced block
- When the user asks a question, respond with text only — NO code. The dashboard stays unchanged.
- The parser extracts code from fences automatically. Text outside fences is shown as chat."
        .to_owned()
}

fn tool_workflow_section() -> String {
    "## Data Workflow

When tools are available, follow this workflow:
1. FIRST: Call the most relevant tool to inspect the real data shape before generating code
2. Use Query() for READ operations (data that should stay live) — NEVER hardcode tool results as literal arrays or objects
3. Use Mutation() for WRITE operations (create, update, delete) — triggered by button clicks via @Run(mutationRef)
4. Use the real data from step 1 as condensed Query defaults (3-5 rows) so the UI renders immediately
5. Use @-prefixed builtins (@Count, @Filter, @Sort, @Sum) on Query results for KPIs and aggregations — the runtime evaluates these live on every refresh
6. Hardcoded arrays are ONLY for static display data (labels, options) where no tool exists

WRONG — you called a tool and got data back, but you inlined the results:
```
openCount = 2
item1 = SomeComp(\"first item title\")
item2 = SomeComp(\"second item title\")
list = SomeList([item1, item2])
chart = SomeChart([\"A\", \"B\"], [12, 8])
```
This is static — it shows stale data and won't update. Creating item1, item2, item3... manually is ALWAYS wrong when a tool exists.

RIGHT — use Query() for live data, Mutation() for writes, @builtins to derive values:
```
data = Query(\"tool_name\", {}, {rows: []})
openCount = @Count(@Filter(data.rows, \"field\", \"==\", \"value\"))
list = @Each(data.rows, \"item\", SomeComp(item.title, item.field))
createResult = Mutation(\"create_tool\", {title: $title})
submitBtn = Button(\"Create\", Action([@Run(createResult), @Run(data), @Reset($title)]))
```
Everything derives from the Query — when data refreshes, the entire dashboard updates automatically."
        .to_owned()
}

fn streaming_rules(root: &str, supports_expressions: bool, tool_calls: bool) -> String {
    let mut steps = vec![format!(
        "1. `root = {root}(...)` — UI shell appears immediately"
    )];
    if supports_expressions {
        steps.push("2. $variable declarations — state ready for bindings".to_owned());
        if tool_calls {
            steps.push(
                "3. Query statements — defaults resolve immediately so components render with data"
                    .to_owned(),
            );
        }
        let next = steps.len() + 1;
        steps.push(format!(
            "{next}. Component definitions — fill in with data already available"
        ));
        steps.push(format!("{}. Data values — leaf content last", next + 1));
    } else {
        steps.push("2. Component definitions — fill in as they stream".to_owned());
        steps.push("3. Data values — leaf content last".to_owned());
    }
    format!(
        "## Hoisting & Streaming (CRITICAL)

openui-lang supports hoisting: a reference can be used BEFORE it is defined. The parser resolves all references after the full input is parsed.

During streaming, the output is re-parsed on every chunk. Undefined references are temporarily unresolved and appear once their definitions stream in. This creates a progressive top-down reveal — structure first, then data fills in.

**Recommended statement order for optimal streaming:**
{}

Always write the root = {root}(...) statement first so the UI shell appears immediately, even before child data has streamed in.",
        steps.join("\n")
    )
}

fn important_rules(root: &str, tool_calls: bool, bindings: bool) -> String {
    let mut lines = vec![
        format!("1. root = {root}(...) is the FIRST line (for optimal streaming)."),
        "2. Every referenced name is defined. Every defined name (other than root) is reachable from root.".to_owned(),
    ];
    if tool_calls {
        lines.push("3. Every Query result is referenced by at least one component.".to_owned());
    }
    if bindings {
        let number = if tool_calls { 4 } else { 3 };
        lines.push(format!(
            "{number}. Every $binding appears in at least one component or expression."
        ));
    }
    if tool_calls && bindings {
        lines.push(
            "5. Every visible filter $binding appears in at least one Query args object."
                .to_owned(),
        );
    }
    format!(
        "## Important Rules
- Choose components that best represent the content (tables for comparisons, charts for trends, forms for input, etc.)

## Final Verification
Before finishing, walk your output and verify:
{}",
        lines.join("\n")
    )
}

fn component_signatures(
    spec: &PromptSpec,
    tool_calls: bool,
    bindings: bool,
    uses_action_expression: bool,
) -> String {
    let mut lines = vec![
        "## Component Signatures".to_owned(),
        String::new(),
        "Arguments marked with ? are optional. Sub-components can be inline or referenced; prefer references for better streaming.".to_owned(),
    ];
    let restricted = spec
        .components
        .iter()
        .any(|(_, component)| has_restricted_action_slot(&component.signature));
    if uses_action_expression {
        let mut steps: Vec<String> = builtin_steps(tool_calls, bindings)
            .into_iter()
            .map(|(name, _)| format!("@{name}"))
            .collect();
        for (name, _) in &spec.actions {
            steps.push(format!("@{name}"));
        }
        lines.push(format!(
            "Props typed `ActionExpression` accept one @step, or Action([@steps...]) for several. See the Action section for available steps ({}).",
            steps.join(", ")
        ));
        if restricted {
            lines.push(
                "Props typed like `@OpenUrl | @ToAssistant` accept only the steps listed."
                    .to_owned(),
            );
        }
    }
    let uses_bindings = bindings
        || spec
            .components
            .iter()
            .any(|(_, component)| component.signature.contains("$binding"));
    if uses_bindings {
        lines.push(
            "Props marked `$binding<type>` accept a `$variable` reference for two-way binding."
                .to_owned(),
        );
    }

    match &spec.component_groups {
        Some(groups) if !groups.is_empty() => {
            let mut grouped: Vec<String> = Vec::new();
            for group in groups {
                lines.push(String::new());
                lines.push(format!("### {}", group.name));
                for name in &group.components {
                    if grouped.iter().any(|existing| existing == name) {
                        continue;
                    }
                    let Some((_, component)) = spec.components.iter().find(|(key, _)| key == name)
                    else {
                        continue;
                    };
                    grouped.push(name.clone());
                    lines.push(component_line(
                        &component.signature,
                        component.description.as_deref(),
                    ));
                }
                for note in group.notes.iter().flatten() {
                    lines.push(note.clone());
                }
            }
            let ungrouped: Vec<&(String, ComponentSpec)> = spec
                .components
                .iter()
                .filter(|(name, _)| !grouped.iter().any(|grouped| grouped == name))
                .collect();
            if !ungrouped.is_empty() {
                lines.push(String::new());
                lines.push("### Other".to_owned());
                for (_, component) in ungrouped {
                    lines.push(component_line(
                        &component.signature,
                        component.description.as_deref(),
                    ));
                }
            }
        }
        _ => {
            lines.push(String::new());
            for (_, component) in &spec.components {
                lines.push(component_line(
                    &component.signature,
                    component.description.as_deref(),
                ));
            }
        }
    }
    lines.join("\n")
}

fn ordered_json_type_str(schema: &OrderedJson) -> String {
    let Some(object) = schema.as_object() else {
        return "any".to_owned();
    };
    let Some(name) = schema_type(object) else {
        return "any".to_owned();
    };
    match name.as_str() {
        "string" => {
            if let Some(values) = object.get("enum").and_then(OrderedJson::as_array) {
                return values
                    .iter()
                    .map(quote_enum)
                    .collect::<Vec<_>>()
                    .join(" | ");
            }
            "string".to_owned()
        }
        "number" | "integer" => "number".to_owned(),
        "boolean" => "boolean".to_owned(),
        "array" => match object.get("items") {
            Some(items) => format!("{}[]", ordered_json_type_str(items)),
            None => "any[]".to_owned(),
        },
        "object" => {
            let props = object
                .get("properties")
                .and_then(OrderedJson::as_object)
                .cloned()
                .unwrap_or_default();
            if props.is_empty() {
                return "object".to_owned();
            }
            let required = crate::schema::required_names(object);
            let fields: Vec<String> = props
                .iter()
                .map(|(key, value)| {
                    let optional = required.iter().any(|entry| entry == key);
                    let marker = if optional { "" } else { "?" };
                    format!("{key}{marker}: {}", ordered_json_type_str(value))
                })
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        _ => "any".to_owned(),
    }
}

fn schema_type(object: &OrderedObject) -> Option<String> {
    object
        .get("type")
        .and_then(OrderedJson::as_str)
        .map(str::to_owned)
}

fn quote_enum(value: &OrderedJson) -> String {
    match value {
        OrderedJson::String(_) => value.to_json_string(),
        OrderedJson::Null => "\"null\"".to_owned(),
        OrderedJson::Bool(_) | OrderedJson::Number(_) => {
            format!("\"{}\"", value.to_json_string())
        }
        OrderedJson::Array(_) | OrderedJson::Object(_) => {
            format!(
                "\"{}\"",
                js::to_js_string(&crate::types::Value::from_json(value))
            )
        }
    }
}

fn render_tool_signature(tool: &ToolSpec) -> String {
    let mut args = String::new();
    if crate::schema::json_truthy(&tool.input_schema) {
        if let Some(input) = tool.input_schema.as_object() {
            let props = input
                .get("properties")
                .and_then(OrderedJson::as_object)
                .cloned()
                .unwrap_or_default();
            let required = crate::schema::required_names(input);
            if !props.is_empty() {
                let rendered: Vec<String> = props
                    .iter()
                    .map(|(key, value)| {
                        let is_required = required.iter().any(|entry| entry == key);
                        let marker = if is_required { "" } else { "?" };
                        format!("{key}{marker}: {}", ordered_json_type_str(value))
                    })
                    .collect();
                args = rendered.join(", ");
            }
        }
    }
    let mut line = format!("- {}({args})", tool.name);
    if crate::schema::json_truthy(&tool.output_schema) {
        line.push_str(" → ");
        line.push_str(&ordered_json_type_str(&tool.output_schema));
    }
    if let Some(description) = &tool.description {
        if !description.is_empty() {
            line.push_str("\n  ");
            line.push_str(description);
        }
    }
    line
}

fn default_for_schema(schema: &OrderedJson) -> OrderedJson {
    let Some(object) = schema.as_object() else {
        return OrderedJson::Null;
    };
    let Some(name) = schema_type(object) else {
        return OrderedJson::Null;
    };
    match name.as_str() {
        "string" => OrderedJson::String(String::new()),
        "number" | "integer" => OrderedJson::Number(0.0),
        "boolean" => OrderedJson::Bool(false),
        "array" => OrderedJson::Array(Vec::new()),
        "object" => {
            let props = object
                .get("properties")
                .and_then(OrderedJson::as_object)
                .cloned()
                .unwrap_or_default();
            if props.is_empty() {
                return OrderedJson::Object(OrderedObject::new());
            }
            let mut result = OrderedObject::with_capacity(props.len());
            for (key, value) in props.iter() {
                result.insert(key.to_owned(), default_for_schema(value));
            }
            OrderedJson::Object(result)
        }
        _ => OrderedJson::Null,
    }
}

fn render_tools_section(tools: &[ToolDescriptor]) -> String {
    let mut lines = vec![
        "## Available Tools".to_owned(),
        String::new(),
        "Use these with Query() for read operations or Mutation() for write operations. The LLM decides which is appropriate based on the tool's purpose.".to_owned(),
        String::new(),
    ];
    let mut string_tools = Vec::new();
    let mut spec_tools = Vec::new();
    for tool in tools {
        match tool {
            ToolDescriptor::Name(name) => string_tools.push(name),
            ToolDescriptor::Spec(spec) => spec_tools.push(spec.as_ref()),
        }
    }
    for name in string_tools {
        lines.push(format!("- {name}"));
    }
    for spec in &spec_tools {
        lines.push(render_tool_signature(spec));
    }
    let with_output: Vec<&ToolSpec> = spec_tools
        .iter()
        .copied()
        .filter(|spec| crate::schema::json_truthy(&spec.output_schema))
        .collect();
    if !with_output.is_empty() {
        lines.push(String::new());
        lines.push("### Default values for Query results".to_owned());
        lines.push(String::new());
        lines.push("Use these shapes as minimal Query defaults:".to_owned());
        for spec in with_output {
            lines.push(format!(
                "- {}: `{}`",
                spec.name,
                default_for_schema(&spec.output_schema).to_json_string()
            ));
        }
    }
    lines.push(String::new());
    lines.push(
        "CRITICAL: Use ONLY the tools listed above in Query() and Mutation() calls. Do NOT invent or guess tool names. If the user asks for functionality that doesn't match any available tool, use realistic mock data instead of fabricating a tool call."
            .to_owned(),
    );
    lines.join("\n")
}

/// Renders a complete prompt from an already-merged spec.
pub fn generate_prompt(spec: &PromptSpec) -> String {
    let root = spec.root.as_deref().unwrap_or("Root");
    let has_tools = !spec.tools.is_empty();
    let tool_calls = spec.tool_calls.unwrap_or(has_tools);
    let bindings = spec.bindings.unwrap_or(tool_calls);
    let supports_expressions = tool_calls || bindings;
    let uses_action_expression = spec.components.iter().any(|(_, component)| {
        component.signature.contains("ActionExpression")
            || has_restricted_action_slot(&component.signature)
    });

    let mut parts: Vec<String> = vec![
        spec.preamble.clone().unwrap_or_else(|| PREAMBLE.to_owned()),
        String::new(),
        syntax_rules(root, supports_expressions, bindings),
        String::new(),
        component_signatures(spec, tool_calls, bindings, uses_action_expression),
    ];

    let custom_functions: Vec<String> = spec
        .functions
        .iter()
        .map(|(_, function)| function_line(&function.signature, function.description.as_deref()))
        .collect();
    if spec.builtin_functions.unwrap_or(supports_expressions) {
        parts.push(String::new());
        parts.push(builtin_functions_section(&custom_functions, tool_calls));
    } else if !custom_functions.is_empty() {
        parts.push(String::new());
        parts.push(format!(
            "## Built-in Functions\n\n{}",
            custom_functions.join("\n")
        ));
    }

    if tool_calls {
        parts.push(String::new());
        parts.push(query_section());
        parts.push(String::new());
        parts.push(mutation_section());
    }

    let custom_actions: Vec<String> = spec
        .actions
        .iter()
        .map(|(_, action)| {
            format!(
                "- {}",
                function_line(&action.signature, action.description.as_deref())
            )
        })
        .collect();
    if uses_action_expression {
        parts.push(String::new());
        parts.push(action_section(tool_calls, bindings, &custom_actions));
    } else if !custom_actions.is_empty() {
        parts.push(String::new());
        parts.push(format!(
            "{ACTION_HEADER}\n\nPass one step, or Action([...]) with several steps, as a button's action.\n\nAvailable steps:\n{}",
            custom_actions.join("\n")
        ));
    }

    if tool_calls && bindings {
        parts.push(String::new());
        parts.push(interactive_filters_section());
    }
    if tool_calls {
        parts.push(String::new());
        parts.push(tool_workflow_section());
    }
    if !spec.tools.is_empty() {
        parts.push(String::new());
        parts.push(render_tools_section(&spec.tools));
    }

    parts.push(String::new());
    parts.push(streaming_rules(root, supports_expressions, tool_calls));

    let all_examples: Vec<&String> = spec
        .examples
        .iter()
        .chain(spec.tool_examples.iter())
        .collect();
    if !all_examples.is_empty() {
        parts.push(String::new());
        parts.push("## Examples".to_owned());
        parts.push(String::new());
        for example in all_examples {
            parts.push(example.clone());
            parts.push(String::new());
        }
    }

    if spec.edit_mode.unwrap_or(false) {
        parts.push(String::new());
        parts.push(edit_mode_section());
    }
    if spec.inline_mode.unwrap_or(false) {
        parts.push(String::new());
        parts.push(inline_mode_section());
    }

    parts.push(important_rules(root, tool_calls, bindings));

    if !spec.additional_rules.is_empty() {
        parts.push(String::new());
        for rule in &spec.additional_rules {
            parts.push(format!("- {rule}"));
        }
    }

    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> PromptSpec {
        PromptSpec {
            root: Some("Root".to_owned()),
            components: vec![
                (
                    "Root".to_owned(),
                    ComponentSpec {
                        signature: "Root(children: Component[])".to_owned(),
                        description: Some("Root component".to_owned()),
                    },
                ),
                (
                    "Text".to_owned(),
                    ComponentSpec {
                        signature: "Text(text: string)".to_owned(),
                        description: Some("Some text".to_owned()),
                    },
                ),
            ],
            ..PromptSpec::default()
        }
    }

    #[test]
    fn default_prompt_has_no_trailing_newline_and_glues_important_rules() {
        let prompt = generate_prompt(&spec());
        assert!(!prompt.ends_with('\n'));
        assert!(prompt.contains("even before child data has streamed in.\n## Important Rules"));
        assert!(prompt.contains("1. root = Root(...) is the FIRST line"));
    }

    #[test]
    fn options_add_examples_edit_and_inline_in_order() {
        let mut prompt_spec = spec();
        prompt_spec.preamble = Some("You build Acme dashboards.".to_owned());
        prompt_spec.examples = vec!["Example A".to_owned()];
        prompt_spec.tool_examples = vec!["Tool example".to_owned()];
        prompt_spec.edit_mode = Some(true);
        prompt_spec.inline_mode = Some(true);
        prompt_spec.additional_rules = vec!["Never use tables.".to_owned()];
        let prompt = generate_prompt(&prompt_spec);
        let examples = prompt.find("## Examples").expect("examples");
        let edit = prompt.find("## Edit Mode").expect("edit");
        let inline = prompt.find("## Inline Mode").expect("inline");
        let important = prompt.find("## Important Rules").expect("important");
        assert!(examples < edit && edit < inline && inline < important);
        assert!(prompt.contains("Example A\n\nTool example"));
        assert!(prompt.ends_with("- Never use tables."));
    }

    #[test]
    fn empty_descriptions_omit_the_em_dash_separator() {
        let prompt_spec = PromptSpec {
            components: vec![(
                "Text".to_owned(),
                ComponentSpec {
                    signature: "Text(text: string)".to_owned(),
                    description: Some(String::new()),
                },
            )],
            ..PromptSpec::default()
        };
        let prompt = generate_prompt(&prompt_spec);
        assert!(prompt.contains("\nText(text: string)\n\n## Hoisting"));
        assert!(!prompt.contains("Text(text: string) — "));
    }

    #[test]
    fn examples_leave_one_blank_line_before_important_rules() {
        let mut prompt_spec = spec();
        prompt_spec.examples = vec!["Example A".to_owned()];
        let prompt = generate_prompt(&prompt_spec);
        assert!(prompt.contains("Example A\n\n## Important Rules"));
    }

    #[test]
    fn empty_preamble_is_kept_and_starts_with_blank_lines() {
        let mut prompt_spec = spec();
        prompt_spec.preamble = Some(String::new());
        let prompt = generate_prompt(&prompt_spec);
        assert!(prompt.starts_with("\n\n## Syntax Rules"));
    }

    #[test]
    fn tool_descriptors_render_args_and_defaults() {
        let tool = ToolDescriptor::Spec(Box::new(ToolSpec {
            name: "search_orders".to_owned(),
            description: Some("Search orders by customer.".to_owned()),
            input_schema: OrderedJson::parse(
                r#"{"type":"object","properties":{"customer":{"type":"string"},"status":{"type":"string","enum":["open","closed"]},"limit":{"type":"number"}},"required":["customer"]}"#,
            )
            .expect("schema"),
            output_schema: OrderedJson::parse(
                r#"{"type":"object","properties":{"rows":{"type":"array","items":{"type":"object","properties":{"id":{"type":"string"},"total":{"type":"number"}},"required":["id","total"]}},"count":{"type":"number"}},"required":["rows","count"]}"#,
            )
            .expect("schema"),
            annotations: None,
        }));
        let section = render_tools_section(&[tool]);
        assert!(section.contains(
            "- search_orders(customer: string, status?: \"open\" | \"closed\", limit?: number) → {rows: {id: string, total: number}[], count: number}"
        ));
        assert!(section.contains("  Search orders by customer."));
        assert!(section.contains("- search_orders: `{\"rows\":[],\"count\":0}`"));
    }
}
