# openui-gpui

Native Rust + [GPUI](https://crates.io/crates/gpui) renderer and component kit
for [OpenUI](https://github.com/thesysdev/openui) Lang 1.0/1.1/1.3.

`openui-gpui` lets a native desktop application stream OpenUI Lang from a model
and render it with native widgets, with full level-1 fixture conformance, stable
document identity across streamed chunks, and an optional OpenUI-styled
component library.

**Install:** [INSTALL.md](INSTALL.md) covers macOS and Linux prerequisites, a
clean-clone verification pass, the offline demo, and troubleshooting.

## Features

- **Native rendering.** `OpenUiView` materializes OpenUI Lang into GPUI elements;
  `openui-gpui-ui` supplies 82 OpenUI-styled components and native canvas charts.
- **Streaming.** `OpenUiView::push_chunk` feeds model deltas into a document that
  stays mounted while it updates. Streaming equality is covered by the vendored
  conformance fixture suite; see [Conformance](#conformance).
- **Conformance.** Verified against the OpenUI Lang 1.0 fixture suite, interaction
  replays, and prompt parity checks.

## Crates

| Crate | Purpose |
| --- | --- |
| `openui-gpui-core` | Pure Rust lexer, streaming parser, evaluator, state, LibrarySpec, and system-prompt generator. No UI toolkit, no async runtime. |
| `openui-gpui-macros` | Derive macros for typed component libraries. |
| `openui-gpui` | GPUI runtime: `OpenUiView`, sessions, forms, actions, async queries, and `check_spec`. |
| `openui-gpui-ui` | Optional OpenUI-styled GPUI components and native canvas charts. |
| `openui-gpui-chat` | Native desktop chat reference application. |

## Quick start

```sh
# Works offline with zero API key: click one of the six examples.
cargo run --example chat

# Live streaming against an OpenAI-compatible endpoint:
OPENUI_API_KEY=sk-... cargo run --example chat
```

The status pill flips from **Demo** to **Live** when a key is configured (via
the environment or the in-app Settings sheet). Supported providers include
OpenAI, OpenRouter, OpenUI Gateway, and local Ollama through a configurable
base URL and model.

## Example programs

[`examples/programs/`](examples/programs/) contains four standalone,
copy-pasteable OpenUI Lang programs:

| Program | Shows |
| --- | --- |
| [`01-cards-and-buttons.oui`](examples/programs/01-cards-and-buttons.oui) | Cards, stats, text, lists, buttons, actions |
| [`02-tabs-and-lists.oui`](examples/programs/02-tabs-and-lists.oui) | Tabs, tab content, lists |
| [`03-form.oui`](examples/programs/03-form.oui) | Forms, inputs, selects, validation, bindings |
| [`04-dashboard.oui`](examples/programs/04-dashboard.oui) | Stats, table, bar chart, state |

`crates/openui-gpui-ui/tests/example_programs.rs` parses and evaluates every
file against the default library on each test run. The six built-in demos that
ship with the chat app live in
[`examples/chat/src/demo.rs`](examples/chat/src/demo.rs).

## Conformance

The engine is tested against the complete upstream fixture suite vendored under
`tests/fixtures/1.0/`:

| Suite | Result |
| --- | --- |
| Level 1 program cases | 59/59 (58 trees + validation rules) |
| Streaming equality (chunked and char-by-char) | 4/4 |
| Edit merging | 5/5 |
| Level 2 interaction replay | 12/12 |
| Prompt byte parity with `@openuidev/lang-core` 1.3.0 | 13/13 |
| LibrarySpec field order/serialization and extensions | covered |

## Defining a component

```rust
use openui_gpui::{OpenUIComponent, OpenUIChoice};

#[derive(OpenUIChoice)]
enum Severity {
    #[openui(rename = "info")]
    Info,
    #[openui(rename = "warning")]
    Warning,
}

#[derive(OpenUIComponent)]
/// A compact status card
struct StatusCard {
    /// Short status label
    title: String,
    #[openui(default = 0.0)]
    score: f64,
    severity: Option<Severity>,
}
```

The derive emits the ordered JSON Schema, prompt signature, and a typed decoder.
Field declaration order is positional argument order; `///` comments become
descriptions.

## Repository layout

```text
crates/openui-gpui-core/   # engine (no UI, no async runtime)
crates/openui-gpui-macros/ # derives
crates/openui-gpui/        # GPUI runtime
crates/openui-gpui-ui/     # OpenUI-styled components + charts
examples/chat/             # reference desktop chat app
tests/fixtures/1.0/        # vendored upstream conformance suite
```

## Development

```sh
cargo test -p openui-gpui-core -p openui-gpui-macros
cargo test -p openui-gpui -p openui-gpui-ui
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

## License

MIT. See [LICENSE](LICENSE) and [LICENSE-openui](LICENSE-openui).
