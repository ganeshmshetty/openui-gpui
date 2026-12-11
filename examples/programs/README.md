# Example programs

Four small OpenUI Lang programs that exercise the standard component set and
the language features the renderer supports.

| File | Shows |
| --- | --- |
| `01-cards-and-buttons.oui` | `Card`, `CardHeader`, `Stat`, `Stack`, `TextContent` (markdown), `ListBlock`, `Buttons`, `Button`, `Action` with `@Set` and `@ToAssistant` |
| `02-tabs-and-lists.oui` | `Tabs`, `TabItem`, tab content arrays, lists, conditional-free layout |
| `03-form.oui` | `Form`, `FormControl`, `Input`, `Select`, `SelectItem`, validation rules, `$bindings`, submit actions |
| `04-dashboard.oui` | `Stat`, `Table`, `Col`, `BarChart`, `Series`, state via `$range`, `@Set`, `@ToAssistant` |

They are ordinary OpenUI Lang: the same text can be sent as a model answer or
pasted into a host that accepts source. `crates/openui-gpui-ui/tests/example_programs.rs`
parses and evaluates every file against the default library on each test run.
