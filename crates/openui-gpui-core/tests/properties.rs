//! Seeded whole-program streaming property plus an example-program parse guard.
//!
//! Every generated program is parsed batch-first, then streamed through
//! [`StreamParser`] and [`Runtime`] with deterministic chunkings; the results
//! must agree. A scaling guard catches exponential shared-reference walks.

mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use openui_gpui_core::error::OpenUiError;
use openui_gpui_core::library::Library;
use openui_gpui_core::parse::{ParseOptions, ParseResult, parse_with_options};
use openui_gpui_core::runtime::Runtime;
use openui_gpui_core::stream::StreamParser;
use openui_gpui_core::types::ElementNode;

fn library() -> Arc<Library> {
    Arc::new(Library::from_ordered_json(&support::library_json()).expect("fixture library"))
}

fn options() -> ParseOptions {
    ParseOptions {
        root_component: Some("Stack".to_owned()),
        streaming: false,
    }
}

/// xorshift64, the sibling suite's deterministic generator.
fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

fn truncate_chars(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// Builds one varied program. Some variants are intentionally incomplete.
fn generated(seed: u64) -> String {
    let mut rng = seed.wrapping_add(0x63a9_4b21);
    let n = next(&mut rng);
    let variant = n % 10;
    let word = format!("w{}", n % 10_000);
    match variant {
        0 => format!("root = Stack([t])\nt = Text(\"{word} {seed}\")\n"),
        1 => {
            let depth = 2 + (n % 5) as usize;
            let mut text = String::from("a0 = Text(\"leaf\")\n");
            for level in 1..depth {
                text.push_str(&format!(
                    "a{level} = Card(\"c{level}\", [a{}, a{}])\n",
                    level - 1,
                    level - 1
                ));
            }
            text.push_str(&format!("root = Stack([a{}])\n", depth - 1));
            text
        }
        2 => {
            format!("root = Stack([a])\na = Text(\"first {word}\")\na = Text(\"second {word}\")\n")
        }
        3 => format!(
            "$name = \"Ada {word}\"\nroot = Stack([t])\nt = Text($name)\n$count = {}\n",
            n % 100
        ),
        4 => format!(
            "root = Stack([t])\nt = Text(q.title)\nq = Query(\"tool\", {{}}, {{title: \"{word}\"}})\nm = Mutation(\"tool\", {{id: {}}})\n",
            n % 7
        ),
        5 => "root = Stack([a])\na = Text(\"x\",\n".to_owned(),
        6 => format!(
            "Here is the UI:\r\n```openui\r\nroot = Stack([a])\r\na = Text(\"{word}\")\r\n```\r\nDone.\r\n"
        ),
        7 => format!("root = Stack([t, null])\nt = Text(\"héllo 😀 مرحبا {word}\")\n"),
        8 => format!(
            "$missing = null\nroot = Stack([t, null])\nt = Text($missing)\nu = Text({word})\n"
        ),
        _ => {
            let base =
                format!("root = Stack([a, b])\na = Card(\"A\", [Text(\"{word}\")])\nb = Text(a)\n");
            let cut = (n as usize % 20) + 20;
            truncate_chars(&base, cut)
        }
    }
}

/// Splits text at UTF-8 boundaries into chunks whose byte width is chosen by
/// `width` (1..=97 for the seeded runs).
fn chunk(text: &str, mut width: impl FnMut() -> usize) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let target = start + width().clamp(1, 97);
        let mut end = text.len();
        for (offset, character) in text[start..].char_indices() {
            let boundary = start + offset + character.len_utf8();
            if boundary >= target {
                end = boundary;
                break;
            }
        }
        chunks.push(&text[start..end]);
        start = end;
    }
    chunks
}

fn assert_parse_same(batch: &ParseResult, streamed: &ParseResult, seed: u64, label: &str) {
    assert_eq!(
        streamed.statements, batch.statements,
        "seed {seed}, {label}: statements"
    );
    assert_eq!(
        streamed.statement_index, batch.statement_index,
        "seed {seed}, {label}: statement index"
    );
    assert_eq!(
        streamed.state_declarations, batch.state_declarations,
        "seed {seed}, {label}: state declarations"
    );
    assert_eq!(streamed.meta, batch.meta, "seed {seed}, {label}: meta");
    assert_eq!(streamed.entry, batch.entry, "seed {seed}, {label}: entry");
    assert_eq!(streamed.spans, batch.spans, "seed {seed}, {label}: spans");
    assert_eq!(
        streamed.source, batch.source,
        "seed {seed}, {label}: prepared source"
    );
}

fn stream_parse(chunks: &[&str]) -> ParseResult {
    let mut parser = StreamParser::with_options(options());
    for piece in chunks {
        let _ = parser.push(piece);
    }
    parser.finish().clone()
}

fn runtime_batch(
    library: &Arc<Library>,
    text: &str,
) -> (Option<Arc<ElementNode>>, Vec<OpenUiError>) {
    let mut runtime = Runtime::new(library.clone());
    let update = runtime.set_source(text, false);
    (update.tree.clone(), update.errors.to_vec())
}

fn runtime_stream(
    library: &Arc<Library>,
    chunks: &[&str],
) -> (Option<Arc<ElementNode>>, Vec<OpenUiError>) {
    let mut runtime = Runtime::new(library.clone());
    for piece in chunks {
        let _ = runtime.push_chunk(piece);
    }
    let update = runtime.finish_stream();
    (update.tree.clone(), update.errors.to_vec())
}

fn run_seed(library: &Arc<Library>, batch: &ParseResult, seed: u64) {
    let text = generated(seed);
    let batch = if text == batch.source {
        batch.clone()
    } else {
        parse_with_options(&text, &options())
    };

    let mut rng = seed.wrapping_add(1);
    let primary = chunk(&text, || 1 + (next(&mut rng) % 97) as usize);
    assert_parse_same(&batch, &stream_parse(&primary), seed, "primary");

    let (batch_tree, batch_errors) = runtime_batch(library, &text);
    let (stream_tree, stream_errors) = runtime_stream(library, &primary);
    assert_eq!(stream_tree, batch_tree, "seed {seed}: runtime tree");
    assert_eq!(stream_errors, batch_errors, "seed {seed}: runtime errors");

    // Whole input and one-byte-at-a-time chunkings.
    let whole = chunk(&text, || 97);
    let one_byte = chunk(&text, || 1);
    assert_parse_same(&batch, &stream_parse(&whole), seed, "whole");
    assert_parse_same(&batch, &stream_parse(&one_byte), seed, "one byte");

    // Eight seeded random chunkings.
    for round in 0..8 {
        let mut rng = seed.wrapping_add(17 + round);
        let chunks = chunk(&text, || 1 + (next(&mut rng) % 97) as usize);
        assert_parse_same(&batch, &stream_parse(&chunks), seed, "random");
    }
}

#[test]
fn seeded_streams_equal_batch() {
    let count = std::env::var("OPENUI_STREAM_CASES")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(64);
    assert!(count > 0);
    let library = library();
    for seed in 0..count {
        let text = generated(seed);
        let batch = parse_with_options(&text, &options());
        run_seed(&library, &batch, seed);
    }
    eprintln!("PASS: {count} seeded programs, stream == batch across 11 chunkings");
}

#[test]
fn shared_reference_chain_scales_linearly() {
    const LEVELS: usize = 30;
    let mut text = String::from("a0 = Text(\"leaf\")\n");
    for level in 1..LEVELS {
        text.push_str(&format!(
            "a{level} = Stack([a{}, a{}])\n",
            level - 1,
            level - 1
        ));
    }
    text.push_str(&format!("root = Stack([a{}])\n", LEVELS - 1));

    let started = Instant::now();
    let mut parser = StreamParser::with_options(options());
    let _ = parser.push(&text);
    let streamed = parser.finish().clone();
    let mut runtime = Runtime::new(library());
    let update = runtime.set_source(&text, false);
    let elapsed = started.elapsed();

    assert_eq!(streamed.statements.len(), LEVELS + 1);
    assert!(update.tree.is_some(), "chain render: {:?}", update.errors);
    assert!(
        elapsed < Duration::from_secs(5),
        "shared-reference chain took {elapsed:?}"
    );
}

/// Fenced examples that are full programs and expected to stay valid.
/// Other docs use illustrative pseudocode (`RootComp`, `SomeComponent`) and
/// are skipped by file allowlist.
const VALID_DOC_FILES: &[&str] = &["fixtures.md"];

fn fenced_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(body) = &mut current {
            if trimmed.starts_with("```") {
                blocks.push(body.join("\n"));
                current = None;
            } else {
                body.push(line);
            }
        } else if trimmed.starts_with("```openui") {
            current = Some(Vec::new());
        }
    }
    if let Some(body) = current {
        blocks.push(body.join("\n"));
    }
    blocks
}

#[test]
fn documentation_examples_parse() {
    let programs_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/programs");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&programs_dir)
        .expect("examples/programs directory")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "oui"))
        .collect();
    files.sort();

    let card_options = ParseOptions {
        root_component: Some("Card".to_owned()),
        streaming: false,
    };
    let mut parsed = 0;
    for path in files {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("program.oui");
        let text = std::fs::read_to_string(&path).expect("example program");
        let result = parse_with_options(&text, &card_options);
        assert!(
            result.meta.errors.is_empty(),
            "{name}: example program does not parse cleanly: {:?}\n{text}",
            result.meta.errors
        );
        assert!(!result.statements.is_empty(), "{name}: empty program");
        parsed += 1;
    }

    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    if let Ok(entries) = std::fs::read_dir(&docs) {
        let mut doc_files: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
            .collect();
        doc_files.sort();
        for path in doc_files {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !VALID_DOC_FILES.contains(&name) {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("doc file");
            for block in fenced_blocks(&text) {
                let result = parse_with_options(&block, &options());
                assert!(
                    result.meta.errors.is_empty(),
                    "{name}: documented block does not parse: {:?}\n{block}",
                    result.meta.errors
                );
                assert!(!result.statements.is_empty(), "{name}: empty block");
                parsed += 1;
                let has_root = result
                    .statements
                    .iter()
                    .any(|statement| statement.id.as_ref() == "root");
                if has_root {
                    let mut runtime = Runtime::new(library());
                    let update = runtime.set_source(&block, false);
                    assert!(update.tree.is_some(), "{name}: block does not render");
                }
            }
        }
    }

    assert!(parsed >= 1, "no example or documentation programs found");
}
