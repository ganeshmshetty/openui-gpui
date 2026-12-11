# openui-gpui fuzz targets

Separate workspace (`[workspace]` in `Cargo.toml`) so the root build never
compiles libFuzzer. CI only runs `cargo check --manifest-path fuzz/Cargo.toml
--bins`; fuzz targets are never executed in CI.

## Requirements

- Nightly Rust and [`cargo-fuzz`](https://github.com/rust-fuzz/cargo-fuzz):

  ```sh
  rustup toolchain install nightly
  cargo install cargo-fuzz
  ```

## Run

From the repository root:

```sh
cargo +nightly fuzz run lexer
cargo +nightly fuzz run parser
cargo +nightly fuzz run streaming
cargo +nightly fuzz run validator
cargo +nightly fuzz run prompt
```

Useful options:

```sh
cargo +nightly fuzz run parser -- -max_total_time=60
cargo +nightly fuzz run streaming -- -runs=100000
```

Corpora and crashes land in `fuzz/corpus/<target>` and `fuzz/artifacts/<target>`.
`fuzz/target/` is covered by the repository's `target/` ignore rule; do not
commit generated corpora or artifacts.

## Targets

- `lexer` — lexes arbitrary lossy-UTF-8 input; verifies token offsets stay in
  range and that deterministic chunk splits lex without panics. Core has no
  resumable lexer, so concatenated chunks are compared with the batch stream.
- `parser` — batch vs `StreamParser` equality under random char-boundary
  chunkings, plus serialize → parse → serialize stability for pure value trees.
- `streaming` — streamed result equals batch for deterministic chunkings,
  including parser reuse and `reset`.
- `validator` — evaluates arbitrary programs and asserts root, node count, and
  diagnostics are stable under reversing all non-root statements, never
  exceeding `MAX_RENDERED_NODES`.
- `prompt` — `generate_system_prompt` is byte-identical across calls, contains
  no `\r`, and has no trailing newline.

Core currently exposes no configurable `SyntaxLimits`/validator budget struct;
the parser targets randomize `ParseOptions`, chunk boundaries, and statement
order instead. Add limit randomization here if core grows such a type.
