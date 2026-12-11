//! Source preparation: fence extraction, comment stripping, and pending-input
//! closing shared by the batch parser, streaming parser, and edit merge.

/// Applies the OpenUI source preparation pipeline:
/// fence extraction, comment stripping, and trimming.
pub fn prepare(text: &str) -> String {
    strip_comments(&extract_program(text)).trim().to_owned()
}

/// Extracts a program from Markdown fences according to language.md §1.2.
pub fn extract_program(text: &str) -> String {
    let mut blocks: Vec<String> = Vec::new();
    let mut outside: Vec<String> = Vec::new();
    let mut block_body: Vec<String> = Vec::new();
    let mut in_fence = false;
    let mut fence_is_js = false;
    let mut in_double = false;

    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if in_fence {
            if in_double {
                if !fence_is_js {
                    block_body.push(line.to_owned());
                }
                track_double_quotes(line, &mut in_double);
                continue;
            }
            if let Some(rest) = fence_opener(line) {
                if !closes_on_same_line(rest) {
                    if !fence_is_js {
                        blocks.push(block_body.join("\n"));
                    }
                    block_body.clear();
                    in_fence = false;
                    fence_is_js = false;
                    continue;
                }
            }
            if !fence_is_js {
                block_body.push(line.to_owned());
            }
            track_double_quotes(line, &mut in_double);
            continue;
        }

        if in_double {
            outside.push(line.to_owned());
            track_double_quotes(line, &mut in_double);
            continue;
        }

        if let Some(rest) = fence_opener(line) {
            if !closes_on_same_line(rest) {
                let (tag, code) = split_tag(rest);
                in_fence = true;
                fence_is_js = tag == "openui-js";
                if !fence_is_js {
                    if let Some(opener) = opener_code(tag, code) {
                        block_body.push(opener);
                    }
                }
                track_double_quotes(code, &mut in_double);
                continue;
            }
        }

        outside.push(line.to_owned());
        if starts_statement(line) {
            track_double_quotes(line, &mut in_double);
        }
    }

    if in_fence && !fence_is_js {
        blocks.push(block_body.join("\n"));
    }

    let outside_text = outside.join("\n");
    let block_starts_statement = blocks
        .iter()
        .any(|block| first_code_line_starts_statement(block));
    if block_starts_statement {
        blocks.join("\n")
    } else if outside_has_statement(&outside_text) {
        outside_text
    } else if !blocks.is_empty() {
        blocks.join("\n")
    } else {
        outside_text
    }
}

/// Returns the text after a fence opener, or `None` when the line is not one.
fn fence_opener(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    trimmed.strip_prefix("```")
}

/// A fence line with another three backticks on it is inline code.
fn closes_on_same_line(rest: &str) -> bool {
    rest.contains("```")
}

fn split_tag(rest: &str) -> (&str, &str) {
    let trimmed = rest.trim_start();
    let tag_end = trimmed
        .find(|character: char| {
            !(character.is_ascii_alphanumeric()
                || character == '_'
                || character == '.'
                || character == '+'
                || character == '-')
        })
        .unwrap_or(trimmed.len());
    let tag = &trimmed[..tag_end];
    let code = trimmed[tag_end..].trim_start();
    (tag, code)
}

/// Code on a fence opener's line (` ```root = ...` or `` ```= ... ``), or `None`.
fn opener_code(tag: &str, code: &str) -> Option<String> {
    if starts_statement(code) {
        return Some(code.to_owned());
    }
    if !tag.is_empty() && code.starts_with('=') && !code.starts_with("==") {
        return Some(format!("{tag} {code}"));
    }
    None
}

fn first_code_line_starts_statement(block: &str) -> bool {
    for line in block.split('\n') {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
            continue;
        }
        return starts_statement(line);
    }
    false
}

fn outside_has_statement(text: &str) -> bool {
    text.split('\n').any(starts_statement)
}

/// Whether a line begins with `name =` (not `==`).
pub fn starts_statement(line: &str) -> bool {
    let trimmed = line.trim_start();
    let mut characters = trimmed.char_indices().peekable();
    let Some((_, first)) = characters.next() else {
        return false;
    };
    if first == '$' {
        match characters.next() {
            Some((_, next)) if next.is_ascii_alphabetic() || next == '_' => {}
            _ => return false,
        }
    } else if !first.is_ascii_alphabetic() && first != '_' {
        return false;
    }
    let mut position = 0;
    for (index, character) in trimmed.char_indices() {
        if !(character.is_ascii_alphanumeric() || character == '_' || character == '$') {
            position = index;
            break;
        }
        position = index + character.len_utf8();
    }
    let rest = trimmed[position..].trim_start();
    rest.starts_with('=') && !rest.starts_with("==")
}

fn track_double_quotes(line: &str, in_double: &mut bool) {
    let mut escaped = false;
    for character in line.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' && *in_double {
            escaped = true;
            continue;
        }
        if character == '"' {
            *in_double = !*in_double;
        }
    }
}

/// Removes `//` and `#` comments outside strings, keeping newlines.
pub fn strip_comments(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    let mut in_double = false;
    let mut in_single = false;
    while let Some(character) = characters.next() {
        if in_double {
            output.push(character);
            if character == '\\' {
                if let Some(next) = characters.next() {
                    output.push(next);
                }
            } else if character == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            output.push(character);
            if character == '\\' {
                if let Some(next) = characters.next() {
                    output.push(next);
                }
            } else if character == '\'' {
                in_single = false;
            }
            continue;
        }
        match character {
            '"' => {
                in_double = true;
                output.push(character);
            }
            '\'' => {
                in_single = true;
                output.push(character);
            }
            '/' if characters.peek() == Some(&'/') => {
                for next in characters.by_ref() {
                    if next == '\n' {
                        output.push('\n');
                        break;
                    }
                }
            }
            '#' => {
                for next in characters.by_ref() {
                    if next == '\n' {
                        output.push('\n');
                        break;
                    }
                }
            }
            other => output.push(other),
        }
    }
    output
}

/// Closes an unterminated string and unclosed brackets for provisional parsing.
///
/// Returns the closed text and whether anything had to be closed.
pub fn close_pending(text: &str) -> (String, bool) {
    let mut output = String::with_capacity(text.len() + 8);
    let mut stack: Vec<char> = Vec::new();
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for character in text.chars() {
        output.push(character);
        if in_double || in_single {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if in_double && character == '"' {
                in_double = false;
            } else if in_single && character == '\'' {
                in_single = false;
            }
            continue;
        }
        match character {
            '"' => in_double = true,
            '\'' => in_single = true,
            '(' | '[' | '{' => stack.push(character),
            ')' | ']' | '}' => {
                let expected = match character {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if stack.last() == Some(&expected) {
                    stack.pop();
                }
            }
            _ => {}
        }
    }

    let incomplete = in_double || in_single || !stack.is_empty();
    if in_double || in_single {
        if escaped {
            output.push('\\');
        }
        output.push(if in_double { '"' } else { '\'' });
    }
    for opener in stack.iter().rev() {
        output.push(match opener {
            '(' => ')',
            '[' => ']',
            _ => '}',
        });
    }
    (output, incomplete)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_multiple_fences_and_keeps_backticks_in_strings() {
        let text =
            "prose\n```openui\nroot = Card([\"a ``` b\"])\n```\nmore prose\n```openui\nx = 1";
        let extracted = extract_program(text);
        assert_eq!(extracted, "root = Card([\"a ``` b\"])\nx = 1");
    }

    #[test]
    fn ignores_prose_when_the_first_code_line_starts_a_statement() {
        let text = "here is a program\n```openui\nroot = Card([])\n```";
        assert_eq!(extract_program(text), "root = Card([])");
    }

    #[test]
    fn keeps_a_statement_on_the_fence_opener_line() {
        assert_eq!(
            extract_program("```root = Card([])\n```"),
            "root = Card([])"
        );
        assert_eq!(
            extract_program("```openui root = Card([])\n```"),
            "root = Card([])"
        );
        assert_eq!(
            extract_program("```openui = Card([])\n```"),
            "openui = Card([])"
        );
        assert_eq!(extract_program("```root=Card([])\n```"), "root =Card([])");
    }

    #[test]
    fn uses_outside_text_when_the_block_is_just_helpers() {
        let text = "root = Card([])\n```js\nconst x = 1\n```";
        assert_eq!(extract_program(text), "root = Card([])");
    }

    #[test]
    fn strips_comments_outside_strings_only() {
        let text = "a = \"x // y\" // gone\nb = 'p # q' # gone\n# whole\nc = 1";
        assert_eq!(
            strip_comments(text),
            "a = \"x // y\" \nb = 'p # q' \n\nc = 1"
        );
    }

    #[test]
    fn closes_strings_and_brackets() {
        let (closed, incomplete) = close_pending("root = Card([Text(\"a");
        assert!(incomplete);
        assert_eq!(closed, "root = Card([Text(\"a\")])");
    }

    #[test]
    fn closes_a_trailing_escape() {
        let (closed, incomplete) = close_pending("root = Text(\"a\\");
        assert!(incomplete);
        assert_eq!(closed, "root = Text(\"a\\\\\")");
    }
}
