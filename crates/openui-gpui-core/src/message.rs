//! The `]]>openui:` message protocol (prompt.md section 7).
//!
//! Stored model responses wrap a program in marker lines. The reader never
//! shows markers, uses the last `content` section, and holds back a partial
//! marker while streaming. The writer produces the canonical marker format.

use indexmap::IndexMap;

use crate::ordered::OrderedJson;

const PREFIX: &str = "]]>openui:";
const CONTENT_BLOCK: &str = "]]>openui:content";

/// The body of a `context` section: parsed JSON when valid, raw text otherwise.
#[derive(Clone, Debug, PartialEq)]
pub enum MessageContext {
    /// Valid JSON, preserving object key order.
    Json(OrderedJson),
    /// Text that is not valid JSON yet.
    Text(String),
}

impl MessageContext {
    /// Parses context text, keeping it raw when it is not valid JSON.
    pub fn parse(text: &str) -> Self {
        match OrderedJson::parse(text) {
            Ok(json) => Self::Json(json),
            Err(_) => Self::Text(text.to_owned()),
        }
    }

    /// The text written after the context marker.
    pub fn as_text(&self) -> String {
        match self {
            Self::Json(json) => json.to_json_string(),
            Self::Text(text) => text.clone(),
        }
    }

    /// The parsed JSON, when the context was valid JSON.
    pub fn as_json(&self) -> Option<&OrderedJson> {
        match self {
            Self::Json(json) => Some(json),
            Self::Text(_) => None,
        }
    }
}

/// A parsed stored message.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedMessage {
    /// The body of the last `content` section, or the whole text when none.
    pub content: String,
    /// The `context` section when it follows the winning content section.
    pub context: Option<MessageContext>,
    /// Attributes of the winning `content` marker, decoded.
    pub attributes: IndexMap<String, String>,
    /// Whether an `end` line follows the winning content section.
    pub end: bool,
}

/// Options for [`parse_message`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ParseMessageOptions {
    /// Hold back a final line that may still become a marker.
    pub streaming: bool,
}

struct Section<'a> {
    kind: Option<&'a str>,
    attributes: IndexMap<String, String>,
    lines: Vec<&'a str>,
}

/// Input for [`build_message`].
#[derive(Clone, Debug)]
pub struct BuildMessageInput<'a> {
    /// The program or prose body.
    pub content: &'a str,
    /// Optional context section.
    pub context: Option<&'a MessageContext>,
    /// Attributes of the content marker, written in this order.
    pub attributes: &'a IndexMap<String, String>,
    /// Whether to append an `end` line.
    pub end: bool,
}

/// Splits a stored message into content, context, attributes, and end flag.
pub fn parse_message(raw: &str, options: ParseMessageOptions) -> ParsedMessage {
    if !raw.contains("]]>") {
        let newline = raw.rfind('\n');
        let last = &raw[newline.map_or(0, |index| index + 1)..];
        let held = options.streaming && !last.is_empty() && PREFIX.starts_with(last);
        let content = if held {
            raw[..newline.unwrap_or(0)]
                .strip_suffix('\r')
                .unwrap_or(&raw[..newline.unwrap_or(0)])
                .to_owned()
        } else {
            raw.to_owned()
        };
        return ParsedMessage {
            content,
            context: None,
            attributes: IndexMap::new(),
            end: false,
        };
    }

    let mut text = insert_retry_newlines(raw);
    if options.streaming {
        text = cut_partial_retry(&text);
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    let last = lines.last().copied().unwrap_or("");
    let held = options.streaming
        && !last.is_empty()
        && (last.starts_with(PREFIX) || PREFIX.starts_with(last));
    if held {
        lines.pop();
    }

    let mut sections: Vec<Section<'_>> = vec![Section {
        kind: None,
        attributes: IndexMap::new(),
        lines: Vec::new(),
    }];
    let mut end_at: isize = -1;

    let mut index = 0;
    while index < lines.len() {
        let raw_line = lines[index];
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let Some((kind, query)) = parse_marker(line) else {
            if let Some(section) = sections.last_mut() {
                section.lines.push(raw_line);
            }
            index += 1;
            continue;
        };
        close_last_line(&mut sections);
        if kind == "end" {
            end_at = sections.len() as isize - 1;
            if index + 2 == lines.len() && lines[index + 1].is_empty() {
                break;
            }
            index += 1;
            continue;
        }
        sections.push(Section {
            kind: Some(kind),
            attributes: read_attributes(query.unwrap_or("")),
            lines: Vec::new(),
        });
        index += 1;
    }
    if held {
        close_last_line(&mut sections);
    }

    let mut win = 0_usize;
    let mut context_index: Option<usize> = None;
    for (position, section) in sections.iter().enumerate() {
        if section.kind == Some("content") {
            win = position;
        }
        if section.kind == Some("context") {
            context_index = Some(position);
        }
    }

    let context = context_index
        .filter(|position| *position > win)
        .map(|position| MessageContext::parse(&sections[position].lines.join("\n")));
    let (content, attributes) = sections.get(win).map_or_else(
        || (String::new(), indexmap::IndexMap::new()),
        |winner| (winner.lines.join("\n"), winner.attributes.clone()),
    );
    ParsedMessage {
        content,
        context,
        attributes,
        end: end_at >= win as isize,
    }
}

fn close_last_line(sections: &mut [Section<'_>]) {
    if let Some(section) = sections.last_mut() {
        if let Some(last) = section.lines.last_mut() {
            if let Some(stripped) = last.strip_suffix('\r') {
                *last = stripped;
            }
        }
    }
}

/// Writes a stored message with its marker lines.
pub fn build_message(input: BuildMessageInput<'_>) -> String {
    let mut query = String::new();
    for (index, (key, value)) in input.attributes.iter().enumerate() {
        if index > 0 {
            query.push('&');
        }
        query.push_str(&encode_component(key));
        query.push('=');
        query.push_str(&encode_component(value));
    }
    let mut output = String::new();
    output.push_str(PREFIX);
    output.push_str("content");
    if !query.is_empty() {
        output.push('?');
        output.push_str(&query);
    }
    output.push('\n');
    output.push_str(input.content);
    if let Some(context) = input.context {
        output.push('\n');
        output.push_str(PREFIX);
        output.push_str("context\n");
        output.push_str(&context.as_text());
    }
    if input.end {
        output.push('\n');
        output.push_str(PREFIX);
        output.push_str("end");
    }
    output
}

/// Parses a marker line into its kind and query string.
fn parse_marker(line: &str) -> Option<(&str, Option<&str>)> {
    let rest = line.strip_prefix(PREFIX)?;
    let (kind, query) = match rest.split_once('?') {
        Some((kind, query)) => (kind, Some(query)),
        None => (rest, None),
    };
    if kind.is_empty() || !kind.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return None;
    }
    Some((kind, query))
}

/// Reads `application/x-www-form-urlencoded` attributes, preserving order.
fn read_attributes(query: &str) -> IndexMap<String, String> {
    let mut attributes = IndexMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (decode_component(key), Some(value)),
            None => (decode_component(pair), None),
        };
        if key.is_empty() {
            continue;
        }
        let value = value.map_or_else(String::new, decode_component);
        attributes.insert(key, value);
    }
    attributes
}

/// Inserts a newline before a mid-line `content` marker so the last one wins.
fn insert_retry_newlines(text: &str) -> String {
    let mut output = String::with_capacity(text.len() + 8);
    let mut last = 0;
    for (position, _) in text.match_indices(CONTENT_BLOCK) {
        if position < last {
            continue;
        }
        let before = text[..position].chars().next_back();
        let after = &text[position + CONTENT_BLOCK.len()..];
        let qualifies = before.is_some_and(|character| character != '\n')
            && (after.is_empty()
                || after.starts_with('?')
                || after.starts_with('\n')
                || after.starts_with("\r\n"));
        if qualifies {
            output.push_str(&text[last..position]);
            output.push('\n');
            last = position;
        }
    }
    output.push_str(&text[last..]);
    output
}

/// Drops a trailing partial marker that may grow into a content marker.
fn cut_partial_retry(text: &str) -> String {
    let line_start = text.rfind('\n').map_or(0, |index| index + 1);
    let line = &text[line_start..];
    let Some(position) = line.find("]]>") else {
        return text.to_owned();
    };
    if position == 0 {
        return text.to_owned();
    }
    let candidate = &line[position..];
    let is_prefix = candidate.strip_prefix("]]>").is_some_and(|rest| {
        rest.bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b':')
    });
    if !is_prefix || !CONTENT_BLOCK.starts_with(candidate) {
        return text.to_owned();
    }
    text[..line_start + position].to_owned()
}

/// `encodeURIComponent` plus the reference's extra escapes and `%20` as `+`.
fn encode_component(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                output.push(char::from(byte));
            }
            b' ' => output.push('+'),
            _ => {
                use std::fmt::Write as _;
                let _ = write!(output, "%{byte:02X}");
            }
        }
    }
    output
}

/// `decodeURIComponent` with `+` as space; like upstream, any invalid escape
/// falls back to the entire original text.
fn decode_component(text: &str) -> String {
    let replaced = text.replace('+', " ");
    let bytes = replaced.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = bytes.get(index + 1).and_then(|byte| from_hex(*byte));
            let low = bytes.get(index + 2).and_then(|byte| from_hex(*byte));
            let (Some(high), Some(low)) = (high, low) else {
                return text.to_owned();
            };
            output.push(high * 16 + low);
            index += 3;
            continue;
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(output).unwrap_or_else(|_| text.to_owned())
}

fn from_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attributes(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn builds_and_parses_a_marked_message() {
        let attrs = attributes(&[("library", "support@1.2.0")]);
        let message = build_message(BuildMessageInput {
            content: "root = Card([])\n",
            context: Some(&MessageContext::Json(
                OrderedJson::parse(r#"{"a":1}"#).expect("json"),
            )),
            attributes: &attrs,
            end: true,
        });
        assert_eq!(
            message,
            "]]>openui:content?library=support%401.2.0\nroot = Card([])\n\n]]>openui:context\n{\"a\":1}\n]]>openui:end"
        );
        let parsed = parse_message(&message, ParseMessageOptions::default());
        assert_eq!(parsed.content, "root = Card([])\n");
        assert_eq!(
            parsed.attributes.get("library").map(String::as_str),
            Some("support@1.2.0")
        );
        assert_eq!(
            parsed.context,
            Some(MessageContext::Json(
                OrderedJson::parse(r#"{"a":1}"#).expect("json")
            ))
        );
        assert!(parsed.end);
    }

    #[test]
    fn last_content_wins() {
        let raw = "]]>openui:content\nroot = A\n]]>openui:context\n{\"old\":true}\n]]>openui:content?x=1\nroot = B\n]]>openui:end";
        let parsed = parse_message(raw, ParseMessageOptions::default());
        assert_eq!(parsed.content, "root = B");
        assert_eq!(parsed.context, None);
        assert_eq!(parsed.attributes.get("x").map(String::as_str), Some("1"));
        assert!(parsed.end);
    }

    #[test]
    fn no_marker_returns_the_whole_text() {
        let parsed = parse_message("root = Card([])", ParseMessageOptions::default());
        assert_eq!(parsed.content, "root = Card([])");
        assert!(!parsed.end);
    }

    #[test]
    fn streaming_holds_back_a_partial_marker() {
        let parsed = parse_message(
            "root = Card([])\n]]>openui:con",
            ParseMessageOptions { streaming: true },
        );
        assert_eq!(parsed.content, "root = Card([])");
        let parsed = parse_message(
            "root = Card([])\n]]>openui:",
            ParseMessageOptions { streaming: true },
        );
        assert_eq!(parsed.content, "root = Card([])");
    }

    #[test]
    fn mid_line_content_marker_starts_a_new_section() {
        let raw = "some text ]] >";
        assert_eq!(
            parse_message(raw, ParseMessageOptions::default()).content,
            raw
        );
        let raw = "cut off]]>openui:content\nroot = B";
        let parsed = parse_message(raw, ParseMessageOptions::default());
        assert_eq!(parsed.content, "root = B");
    }

    #[test]
    fn unknown_kinds_are_stripped() {
        let raw = "]]>openui:other\nignored\n]]>openui:content\nroot = A";
        let parsed = parse_message(raw, ParseMessageOptions::default());
        assert_eq!(parsed.content, "root = A");
    }

    #[test]
    fn context_keeps_raw_text_when_invalid_json() {
        let raw = "]]>openui:content\nroot = A\n]]>openui:context\nnot json";
        let parsed = parse_message(raw, ParseMessageOptions::default());
        assert_eq!(
            parsed.context,
            Some(MessageContext::Text("not json".to_owned()))
        );
    }

    #[test]
    fn attributes_decode_forms_encoding() {
        let raw = "]]>openui:content?library=support%401.2.0&note=a+b%21\nroot = A";
        let parsed = parse_message(raw, ParseMessageOptions::default());
        assert_eq!(
            parsed.attributes.get("library").map(String::as_str),
            Some("support@1.2.0")
        );
        assert_eq!(
            parsed.attributes.get("note").map(String::as_str),
            Some("a b!")
        );
    }

    #[test]
    fn invalid_escapes_return_the_whole_original() {
        let raw = "]]>openui:content?k=%41%ZZ+x&p=a+b\nroot = A";
        let parsed = parse_message(raw, ParseMessageOptions::default());
        assert_eq!(
            parsed.attributes.get("k").map(String::as_str),
            Some("%41%ZZ+x")
        );
        assert_eq!(parsed.attributes.get("p").map(String::as_str), Some("a b"));
    }
}
