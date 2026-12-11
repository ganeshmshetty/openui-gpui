#![no_main]

//! Parser fuzzing:
//! - batch parsing must equal streaming parsing fed the same text in random
//!   char-boundary chunks,
//! - parse results must survive a canonical serialize/reparse round trip when
//!   the program is a pure value tree.
//!
//! `ParseOptions` and `MESSAGE_BYTES` are the only parser limits exposed by
//! core today; there is no configurable `SyntaxLimits` struct to randomize.

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use openui_gpui_core::eval::Evaluator;
use openui_gpui_core::library::Library;
use openui_gpui_core::parse::{ParseOptions, ParseResult, parse, parse_with_options};
use openui_gpui_core::serialize::serialize_tree;
use openui_gpui_core::stream::StreamParser;
use openui_gpui_core::types::StatementKind;

const FIXTURE_LIBRARY: &str = include_str!("../../tests/fixtures/1.0/library.json");

fn library() -> &'static Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    LIBRARY.get_or_init(|| Library::from_json(FIXTURE_LIBRARY).expect("fixture library"))
}

fn chunks(text: &str, mut seed: u64) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    while start < text.len() {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let want = 1 + (seed % 31) as usize;
        let mut end = (start + want).min(text.len());
        while end < text.len() && !text.is_char_boundary(end) {
            end += 1;
        }
        if end == start {
            end = text.len();
        }
        parts.push(&text[start..end]);
        start = end;
    }
    parts
}

fn assert_same(expected: &ParseResult, actual: &ParseResult) {
    assert_eq!(expected.statements, actual.statements);
    assert_eq!(expected.statement_index, actual.statement_index);
    assert_eq!(expected.state_declarations, actual.state_declarations);
    assert_eq!(expected.meta, actual.meta);
    assert_eq!(expected.entry, actual.entry);
    assert_eq!(expected.spans, actual.spans);
    assert_eq!(expected.source, actual.source);
}

fn canonical_round_trip(program: &ParseResult) {
    if !program.meta.errors.is_empty()
        || !program.state_declarations.is_empty()
        || !program
            .statements
            .iter()
            .all(|statement| statement.kind == StatementKind::Value)
    {
        return;
    }
    let mut evaluator = Evaluator::new(library(), program);
    let output = evaluator.evaluate_entry();
    if !output.errors.is_empty() {
        return;
    }
    let Some(root) = output.root else {
        return;
    };
    let canonical = serialize_tree(&root, library(), &[]);

    let reparsed = parse(&canonical);
    assert!(
        reparsed.meta.errors.is_empty(),
        "serialized source must reparse: {:?}\n{canonical}",
        reparsed.meta.errors
    );
    let mut evaluator = Evaluator::new(library(), &reparsed);
    let output = evaluator.evaluate_entry();
    assert!(
        output.errors.is_empty(),
        "serialized source must re-evaluate: {:?}\n{canonical}",
        output.errors
    );
    let Some(root) = output.root else {
        panic!("serialized source lost its root: {canonical}");
    };
    assert_eq!(
        serialize_tree(&root, library(), &[]),
        canonical,
        "serialize -> parse -> serialize must be stable"
    );
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let options = ParseOptions {
        root_component: (data.first().copied().unwrap_or(0) % 3 == 0).then(|| "Stack".to_owned()),
        streaming: false,
    };

    let expected = parse_with_options(&text, &options);
    let mut parser = StreamParser::with_options(options.clone());
    let seed = data.iter().fold(0x2545_f491_u64, |state, byte| {
        state.wrapping_mul(131).wrapping_add(u64::from(*byte))
    });
    for part in chunks(&text, seed) {
        parser.push(part);
    }
    let actual = parser.finish();
    assert_same(&expected, actual);

    canonical_round_trip(&expected);
});
