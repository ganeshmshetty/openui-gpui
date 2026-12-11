#![no_main]

//! Validation/evaluation stability. Core has no standalone validator; the
//! `Evaluator` is the validation walk. We assert that evaluating a program is
//! independent of the order of its non-root statements and that the rendered
//! node budget is never exceeded.
//!
//! Core exposes only the fixed `MAX_RENDERED_NODES` budget (no configurable
//! validator limits), so the fuzzer randomizes parse options and statement
//! order instead.

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use openui_gpui_core::eval::{EvalOutput, Evaluator, MAX_RENDERED_NODES};
use openui_gpui_core::library::Library;
use openui_gpui_core::parse::{ParseOptions, ParseResult, parse_with_options};

const FIXTURE_LIBRARY: &str = include_str!("../../tests/fixtures/1.0/library.json");

fn library() -> &'static Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    LIBRARY.get_or_init(|| Library::from_json(FIXTURE_LIBRARY).expect("fixture library"))
}

fn evaluate(program: &ParseResult) -> EvalOutput {
    Evaluator::new(library(), program).evaluate_entry()
}

/// Reverses every statement except the entry, which must stay in place.
fn permute(mut program: ParseResult) -> ParseResult {
    let mut indices: Vec<usize> = program
        .statements
        .iter()
        .enumerate()
        .filter(|(_, statement)| statement.id.as_ref() != "root")
        .map(|(index, _)| index)
        .collect();
    let mut reversed: Vec<_> = indices
        .iter()
        .map(|index| program.statements[*index].clone())
        .collect();
    reversed.reverse();
    for (index, statement) in indices.drain(..).zip(reversed) {
        program.statements[index] = statement;
    }
    program
}

fn diagnostics(output: &EvalOutput) -> Vec<(String, String)> {
    let mut entries: Vec<(String, String)> = output
        .errors
        .iter()
        .map(|error| (error.code.as_str().to_owned(), error.message.clone()))
        .collect();
    entries.sort_unstable();
    entries
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let options = ParseOptions {
        root_component: (data.first().copied().unwrap_or(0) % 5 != 0).then(|| "Stack".to_owned()),
        streaming: false,
    };
    let program = parse_with_options(&text, &options);
    let expected = evaluate(&program);
    assert!(
        expected.rendered_nodes <= MAX_RENDERED_NODES,
        "rendered {} nodes, budget {}",
        expected.rendered_nodes,
        MAX_RENDERED_NODES
    );

    let permuted = permute(program);
    let actual = evaluate(&permuted);
    assert_eq!(expected.root, actual.root, "root changed under permutation");
    assert_eq!(
        expected.rendered_nodes, actual.rendered_nodes,
        "node count changed under permutation"
    );
    assert_eq!(
        diagnostics(&expected),
        diagnostics(&actual),
        "diagnostics changed under permutation"
    );
    assert!(
        actual.rendered_nodes <= MAX_RENDERED_NODES,
        "permuted program exceeded the node budget"
    );
});
