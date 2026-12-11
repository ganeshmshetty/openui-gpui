#![no_main]

//! Streaming parser equivalence. For deterministic random chunkings the final
//! streamed result must equal a batch parse, and intermediate pushes must never
//! panic. Core exposes no configurable limit struct, so the randomized inputs
//! are `ParseOptions.root_component` and the chunk boundaries themselves.

use libfuzzer_sys::fuzz_target;
use openui_gpui_core::parse::{ParseOptions, ParseResult, parse_with_options};
use openui_gpui_core::stream::StreamParser;

fn chunks(text: &str, mut seed: u64) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    while start < text.len() {
        seed = seed
            .wrapping_mul(2862933555777941757)
            .wrapping_add(3037000493);
        let want = 1 + (seed % 37) as usize;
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

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let options = ParseOptions {
        root_component: (data.first().copied().unwrap_or(0) & 1 == 1).then(|| "Stack".to_owned()),
        streaming: false,
    };
    let expected = parse_with_options(&text, &options);

    let seed = data.iter().fold(0x51ed_270b_u64, |state, byte| {
        state.wrapping_mul(1000003).wrapping_add(u64::from(*byte))
    });
    let parts = chunks(&text, seed);

    let mut parser = StreamParser::with_options(options.clone());
    let mut replayed = String::with_capacity(text.len());
    for part in &parts {
        let result_source = parser.push(part).source.clone();
        // Intermediate results must be internally consistent.
        assert_eq!(result_source, parser.result().source);
        replayed.push_str(part);
        assert_eq!(parser.text(), replayed);
    }
    assert!(parser.is_streaming());
    let actual = parser.finish().clone();
    assert!(!parser.is_streaming());
    assert_same(&expected, &actual);

    // Reusing the parser for a second stream must not retain the first text.
    let mut reused = StreamParser::with_options(options);
    reused.push(&text);
    reused.finish();
    assert_eq!(reused.text(), text);
    assert_same(&expected, reused.result());

    reused.reset();
    for part in &parts {
        reused.push(part);
    }
    reused.finish();
    assert_same(&expected, reused.result());
});
