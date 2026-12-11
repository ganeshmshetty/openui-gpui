//! Incremental streaming parser.
//!
//! Chunks accumulate, and the pending tail is reparsed with provisional
//! closing after every push. Completed statements therefore never change, and
//! `finish()` performs a final batch parse so the streamed result is exactly
//! the batch result.

use crate::parse::{ParseOptions, ParseResult, parse_with_options};

/// An incremental OpenUI Lang parser.
#[derive(Clone, Debug)]
pub struct StreamParser {
    text: String,
    options: ParseOptions,
    result: ParseResult,
    finished: bool,
}

impl Default for StreamParser {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamParser {
    /// Creates a parser with no root component and no chunks yet.
    pub fn new() -> Self {
        Self::with_options(ParseOptions::default())
    }

    /// Creates a parser with explicit options.
    pub fn with_options(mut options: ParseOptions) -> Self {
        options.streaming = true;
        let result = parse_with_options("", &options);
        Self {
            text: String::new(),
            options,
            result,
            finished: false,
        }
    }

    /// Sets the library root component used for the fallback entry.
    pub fn set_root_component(&mut self, root_component: Option<String>) {
        self.options.root_component = root_component;
    }

    /// Feeds one chunk and returns the provisional parse result.
    pub fn push(&mut self, chunk: &str) -> &ParseResult {
        if self.finished {
            self.text.clear();
            self.finished = false;
        }
        self.text.push_str(chunk);
        self.options.streaming = true;
        self.result = parse_with_options(&self.text, &self.options);
        &self.result
    }

    /// Ends the stream and returns the final result, equal to a batch parse.
    pub fn finish(&mut self) -> &ParseResult {
        if !self.finished {
            self.finished = true;
            self.options.streaming = false;
            self.result = parse_with_options(&self.text, &self.options);
        }
        &self.result
    }

    /// Whether the stream has been finished.
    pub fn is_streaming(&self) -> bool {
        !self.finished
    }

    /// The raw accumulated text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The latest parse result.
    pub fn result(&self) -> &ParseResult {
        &self.result
    }

    /// Resets the parser for a new stream.
    pub fn reset(&mut self) {
        self.text.clear();
        self.finished = false;
        self.options.streaming = true;
        self.result = parse_with_options("", &self.options);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunks_from_fixture(name: &str) -> Vec<String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../tests/fixtures/1.0/{name}"));
        let text = std::fs::read_to_string(path.join("chunks.json")).expect("chunks");
        serde_json::from_str::<Vec<String>>(&text).expect("chunks array")
    }

    #[test]
    fn streamed_result_equals_batch_parse() {
        let chunks = chunks_from_fixture("streaming/001-worked-example");
        let joined = chunks.concat();
        let mut parser = StreamParser::with_options(ParseOptions {
            root_component: Some("Stack".to_owned()),
            streaming: true,
        });
        for chunk in &chunks {
            parser.push(chunk);
        }
        let streamed = parser.finish().clone();
        let batch = parse_with_options(
            &joined,
            &ParseOptions {
                root_component: Some("Stack".to_owned()),
                streaming: false,
            },
        );
        assert_eq!(streamed.meta.incomplete, batch.meta.incomplete);
        assert_eq!(streamed.entry, batch.entry);
        assert_eq!(streamed.statements.len(), batch.statements.len());
        assert_eq!(streamed.meta.unresolved, batch.meta.unresolved);
        assert_eq!(streamed.meta.orphans, batch.meta.orphans);
    }

    #[test]
    fn character_by_character_equals_batch() {
        let chunks = chunks_from_fixture("streaming/003-multiline-ternary-across-chunks");
        let joined = chunks.concat();
        let mut parser = StreamParser::with_options(ParseOptions {
            root_component: Some("Stack".to_owned()),
            streaming: true,
        });
        for character in joined.chars() {
            parser.push(&character.to_string());
        }
        let streamed = parser.finish().clone();
        let batch = parse_with_options(
            &joined,
            &ParseOptions {
                root_component: Some("Stack".to_owned()),
                streaming: false,
            },
        );
        assert_eq!(streamed.entry, batch.entry);
        assert_eq!(streamed.meta.unresolved, batch.meta.unresolved);
    }

    #[test]
    fn push_after_finish_starts_a_new_stream() {
        let mut parser = StreamParser::new();
        parser.push("root = Card([])");
        parser.finish();
        parser.push("root = Text(\"x\")");
        assert!(matches!(
            parser.result().statements[0].expr.as_ref(),
            crate::types::Expr::Call { name, .. } if name == "Text"
        ));
    }
}
