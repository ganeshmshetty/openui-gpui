//! Tokenizer and token definitions for OpenUI Lang.
//!
//! The lexer never fails: characters that match no rule are skipped. Newlines
//! are significant tokens; spaces, tabs, and `\r` only separate tokens.

/// Every token kind produced by [`tokenize`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// A `\n` newline. `\r` before it is whitespace.
    Newline,
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `[`
    LBrack,
    /// `]`
    RBrack,
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `,`
    Comma,
    /// `:`
    Colon,
    /// `=` (a single equals sign)
    Equals,
    /// `true`
    True,
    /// `false`
    False,
    /// `null`
    Null,
    /// End of input.
    Eof,
    /// A decoded string literal.
    Str,
    /// A number literal.
    Num,
    /// A lowercase (or `_`-prefixed) identifier.
    Ident,
    /// An uppercase identifier; a component name or a reference.
    Type,
    /// `$name`, including the `$`.
    StateVar,
    /// `.`
    Dot,
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `%`
    Percent,
    /// `==`
    EqEq,
    /// `!=`
    NotEq,
    /// `>`
    Greater,
    /// `<`
    Less,
    /// `>=`
    GreaterEq,
    /// `<=`
    LessEq,
    /// `&&` (or a single `&`)
    And,
    /// `||` (or a single `|`)
    Or,
    /// `!`
    Not,
    /// `?`
    Question,
    /// `@name`, without the `@` in `text`.
    BuiltinCall,
}

/// One lexed token, with its byte offset in the source.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    /// The token kind.
    pub kind: TokenKind,
    /// The decoded string for [`TokenKind::Str`], or the name for identifiers,
    /// state variables, and `@` calls.
    pub text: Option<String>,
    /// The numeric value for [`TokenKind::Num`].
    pub number: f64,
    /// Byte offset of the token's first character (of the `@` for a call).
    pub start: usize,
}

impl Token {
    fn new(kind: TokenKind, start: usize) -> Self {
        Self {
            kind,
            text: None,
            number: 0.0,
            start,
        }
    }

    fn eof(start: usize) -> Self {
        Self::new(TokenKind::Eof, start)
    }
}

/// The length in bytes of the character starting at `index`.
fn char_width(source: &str, index: usize) -> usize {
    source[index..].chars().next().map_or(1, char::len_utf8)
}

/// True for `[a-zA-Z_]`.
fn is_identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

/// True for `[a-zA-Z0-9_]`.
fn is_identifier_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// True for an ASCII digit.
fn is_digit(byte: u8) -> bool {
    byte.is_ascii_digit()
}

/// Tokenizes an OpenUI Lang source string.
///
/// Newlines are tokens; other whitespace and unknown characters are skipped.
/// `#` and `//` start line comments. String escapes follow the language rules:
/// double-quoted strings use JSON escapes, single-quoted strings support
/// `\'`, `\\`, `\n`, and `\t`.
pub fn tokenize(source: &str) -> Vec<Token> {
    let bytes = source.as_bytes();
    let length = bytes.len();
    let mut tokens = Vec::with_capacity(length / 3 + 2);
    let mut index = 0;

    while index < length {
        while index < length && matches!(bytes[index], b' ' | b'\t' | b'\r') {
            index += 1;
        }
        if index >= length {
            break;
        }

        let byte = bytes[index];
        let next = bytes.get(index + 1).copied();
        match byte {
            b'\n' => {
                tokens.push(Token::new(TokenKind::Newline, index));
                index += 1;
            }
            b'(' => {
                tokens.push(Token::new(TokenKind::LParen, index));
                index += 1;
            }
            b')' => {
                tokens.push(Token::new(TokenKind::RParen, index));
                index += 1;
            }
            b'[' => {
                tokens.push(Token::new(TokenKind::LBrack, index));
                index += 1;
            }
            b']' => {
                tokens.push(Token::new(TokenKind::RBrack, index));
                index += 1;
            }
            b'{' => {
                tokens.push(Token::new(TokenKind::LBrace, index));
                index += 1;
            }
            b'}' => {
                tokens.push(Token::new(TokenKind::RBrace, index));
                index += 1;
            }
            b',' => {
                tokens.push(Token::new(TokenKind::Comma, index));
                index += 1;
            }
            b':' => {
                tokens.push(Token::new(TokenKind::Colon, index));
                index += 1;
            }
            b'=' => {
                if next == Some(b'=') {
                    tokens.push(Token::new(TokenKind::EqEq, index));
                    index += 2;
                } else {
                    tokens.push(Token::new(TokenKind::Equals, index));
                    index += 1;
                }
            }
            b'!' => {
                if next == Some(b'=') {
                    tokens.push(Token::new(TokenKind::NotEq, index));
                    index += 2;
                } else {
                    tokens.push(Token::new(TokenKind::Not, index));
                    index += 1;
                }
            }
            b'>' => {
                if next == Some(b'=') {
                    tokens.push(Token::new(TokenKind::GreaterEq, index));
                    index += 2;
                } else {
                    tokens.push(Token::new(TokenKind::Greater, index));
                    index += 1;
                }
            }
            b'<' => {
                if next == Some(b'=') {
                    tokens.push(Token::new(TokenKind::LessEq, index));
                    index += 2;
                } else {
                    tokens.push(Token::new(TokenKind::Less, index));
                    index += 1;
                }
            }
            b'&' => {
                tokens.push(Token::new(TokenKind::And, index));
                index += if next == Some(b'&') { 2 } else { 1 };
            }
            b'|' => {
                tokens.push(Token::new(TokenKind::Or, index));
                index += if next == Some(b'|') { 2 } else { 1 };
            }
            b'.' => {
                tokens.push(Token::new(TokenKind::Dot, index));
                index += 1;
            }
            b'?' => {
                tokens.push(Token::new(TokenKind::Question, index));
                index += 1;
            }
            b'+' => {
                tokens.push(Token::new(TokenKind::Plus, index));
                index += 1;
            }
            b'*' => {
                tokens.push(Token::new(TokenKind::Star, index));
                index += 1;
            }
            b'#' => {
                while index < length && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'/' if next == Some(b'/') => {
                while index < length && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'/' => {
                tokens.push(Token::new(TokenKind::Slash, index));
                index += 1;
            }
            b'%' => {
                tokens.push(Token::new(TokenKind::Percent, index));
                index += 1;
            }
            b'"' => {
                index = lex_double_quoted(source, index, &mut tokens);
            }
            b'\'' => {
                index = lex_single_quoted(source, index, &mut tokens);
            }
            b'-' => {
                let after_value = tokens.last().is_some_and(|token| {
                    matches!(
                        token.kind,
                        TokenKind::Num
                            | TokenKind::Str
                            | TokenKind::Ident
                            | TokenKind::Type
                            | TokenKind::RParen
                            | TokenKind::RBrack
                            | TokenKind::True
                            | TokenKind::False
                            | TokenKind::Null
                            | TokenKind::StateVar
                            | TokenKind::BuiltinCall
                    )
                });
                let negative_number = next.is_some_and(is_digit);
                if !after_value && negative_number {
                    // Fall through to the number branch below.
                } else {
                    tokens.push(Token::new(TokenKind::Minus, index));
                    index += 1;
                    continue;
                }
                let start = index;
                index += 1;
                while index < length && is_digit(bytes[index]) {
                    index += 1;
                }
                if index < length
                    && bytes[index] == b'.'
                    && bytes.get(index + 1).copied().is_some_and(is_digit)
                {
                    index += 1;
                    while index < length && is_digit(bytes[index]) {
                        index += 1;
                    }
                }
                if index < length && matches!(bytes[index], b'e' | b'E') {
                    index += 1;
                    if index < length && matches!(bytes[index], b'+' | b'-') {
                        index += 1;
                    }
                    while index < length && is_digit(bytes[index]) {
                        index += 1;
                    }
                }
                let mut token = Token::new(TokenKind::Num, start);
                token.number = crate::js::string_to_number(&source[start..index]);
                tokens.push(token);
            }
            byte if is_digit(byte) => {
                let start = index;
                while index < length && is_digit(bytes[index]) {
                    index += 1;
                }
                if index < length
                    && bytes[index] == b'.'
                    && bytes.get(index + 1).copied().is_some_and(is_digit)
                {
                    index += 1;
                    while index < length && is_digit(bytes[index]) {
                        index += 1;
                    }
                }
                if index < length && matches!(bytes[index], b'e' | b'E') {
                    index += 1;
                    if index < length && matches!(bytes[index], b'+' | b'-') {
                        index += 1;
                    }
                    while index < length && is_digit(bytes[index]) {
                        index += 1;
                    }
                }
                let mut token = Token::new(TokenKind::Num, start);
                token.number = crate::js::string_to_number(&source[start..index]);
                tokens.push(token);
            }
            b'$' if next.is_some_and(is_identifier_start) => {
                let start = index;
                index += 1;
                while index < length && is_identifier_continue(bytes[index]) {
                    index += 1;
                }
                let mut token = Token::new(TokenKind::StateVar, start);
                token.text = Some(source[start..index].to_owned());
                tokens.push(token);
            }
            byte if is_identifier_start(byte) => {
                let start = index;
                while index < length && is_identifier_continue(bytes[index]) {
                    index += 1;
                }
                let word = &source[start..index];
                let kind = match word {
                    "true" => TokenKind::True,
                    "false" => TokenKind::False,
                    "null" => TokenKind::Null,
                    _ if bytes[start].is_ascii_uppercase() => TokenKind::Type,
                    _ => TokenKind::Ident,
                };
                let mut token = Token::new(kind, start);
                if matches!(kind, TokenKind::Ident | TokenKind::Type) {
                    token.text = Some(word.to_owned());
                }
                tokens.push(token);
            }
            b'@' if next.is_some_and(is_identifier_start) => {
                let start = index;
                index += 1;
                let name_start = index;
                while index < length && is_identifier_continue(bytes[index]) {
                    index += 1;
                }
                let mut token = Token::new(TokenKind::BuiltinCall, start);
                token.text = Some(source[name_start..index].to_owned());
                tokens.push(token);
            }
            _ => {
                index += char_width(source, index);
            }
        }
    }

    tokens.push(Token::eof(length));
    tokens
}

/// Lexes a double-quoted string starting at `start`, returning the next index.
fn lex_double_quoted(source: &str, start: usize, tokens: &mut Vec<Token>) -> usize {
    let bytes = source.as_bytes();
    let length = bytes.len();
    let mut index = start + 1;
    let mut closed = false;
    while index < length {
        match bytes[index] {
            b'\\' => {
                index += 1;
                if index < length {
                    index += char_width(source, index);
                }
            }
            b'"' => {
                index += 1;
                closed = true;
                break;
            }
            _ => index += char_width(source, index),
        }
    }

    let raw = &source[start..index];
    let decoded = if closed {
        serde_json::from_str::<String>(raw).ok()
    } else {
        let mut candidate = String::with_capacity(raw.len() + 1);
        candidate.push_str(raw);
        candidate.push('"');
        serde_json::from_str::<String>(&candidate).ok()
    };
    let value = decoded.unwrap_or_else(|| strip_string_quotes(raw));
    let mut token = Token::new(TokenKind::Str, start);
    token.text = Some(value);
    tokens.push(token);
    index
}

/// The `JSON.parse` fallback: strip one leading and one trailing quote.
fn strip_string_quotes(raw: &str) -> String {
    let mut text = raw;
    if let Some(rest) = text.strip_prefix('"') {
        text = rest;
    }
    if text.len() > 1 && text.ends_with('"') {
        text = &text[..text.len() - 1];
    }
    text.to_owned()
}

/// Lexes a single-quoted string starting at `start`, returning the next index.
fn lex_single_quoted(source: &str, start: usize, tokens: &mut Vec<Token>) -> usize {
    let mut index = start + 1;
    let mut value = String::new();
    while index < source.len() {
        let character = match source[index..].chars().next() {
            Some(character) => character,
            None => break,
        };
        match character {
            '\\' => {
                index += 1;
                if index < source.len() {
                    let escaped = match source[index..].chars().next() {
                        Some(escaped) => escaped,
                        None => break,
                    };
                    value.push(match escaped {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                    index += escaped.len_utf8();
                }
            }
            '\'' => {
                index += 1;
                break;
            }
            other => {
                value.push(other);
                index += other.len_utf8();
            }
        }
    }
    let mut token = Token::new(TokenKind::Str, start);
    token.text = Some(value);
    tokens.push(token);
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(source: &str) -> Vec<TokenKind> {
        tokenize(source)
            .into_iter()
            .map(|token| token.kind)
            .collect()
    }

    #[test]
    fn lexes_keywords_and_names() {
        let tokens = tokenize("root = Stack([$x, true, null, Foo])");
        assert_eq!(tokens[0].kind, TokenKind::Ident);
        assert_eq!(tokens[0].text.as_deref(), Some("root"));
        assert!(tokens.iter().any(|token| token.kind == TokenKind::StateVar));
        assert!(tokens.iter().any(|token| token.kind == TokenKind::Type));
        assert!(tokens.iter().any(|token| token.kind == TokenKind::True));
        assert!(tokens.iter().any(|token| token.kind == TokenKind::Null));
    }

    #[test]
    fn decodes_double_quoted_json_escapes() {
        let tokens = tokenize(r#""q\"d\\b\tt\u0041""#);
        assert_eq!(tokens[0].kind, TokenKind::Str);
        assert_eq!(tokens[0].text.as_deref(), Some("q\"d\\b\ttA"));
    }

    #[test]
    fn decodes_single_quoted_escapes_only() {
        let tokens = tokenize(r#"'it\'s' 'x\ny' '\z'"#);
        assert_eq!(tokens[0].text.as_deref(), Some("it's"));
        assert_eq!(tokens[1].text.as_deref(), Some("x\ny"));
        assert_eq!(tokens[2].text.as_deref(), Some("z"));
    }

    #[test]
    fn multi_line_strings_keep_raw_newlines() {
        let tokens = tokenize("\"line one\nstill inside\"");
        assert_eq!(tokens[0].text.as_deref(), Some("line one\nstill inside"));
        assert!(tokens.iter().all(|token| token.kind != TokenKind::Newline));
    }

    #[test]
    fn minus_after_value_is_an_operator() {
        let tokens = tokenize("1 -2");
        assert_eq!(tokens[0].kind, TokenKind::Num);
        assert_eq!(tokens[0].number, 1.0);
        assert_eq!(tokens[1].kind, TokenKind::Minus);
        assert_eq!(tokens[2].kind, TokenKind::Num);
        assert_eq!(tokens[2].number, 2.0);
    }

    #[test]
    fn minus_after_comma_is_a_number() {
        let tokens = tokenize("[1, -5]");
        let numbers: Vec<f64> = tokens
            .iter()
            .filter(|token| token.kind == TokenKind::Num)
            .map(|token| token.number)
            .collect();
        assert_eq!(numbers, vec![1.0, -5.0]);
    }

    #[test]
    fn unknown_characters_are_skipped() {
        assert_eq!(
            kinds("a;b"),
            vec![TokenKind::Ident, TokenKind::Ident, TokenKind::Eof]
        );
    }

    #[test]
    fn comments_run_to_the_newline() {
        let tokens = tokenize("a // note\n# other\nb");
        assert_eq!(
            tokens.iter().map(|token| token.kind).collect::<Vec<_>>(),
            vec![
                TokenKind::Ident,
                TokenKind::Newline,
                TokenKind::Newline,
                TokenKind::Ident,
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn number_exponent_without_digits_is_nan() {
        let tokens = tokenize("1e");
        assert_eq!(tokens[0].kind, TokenKind::Num);
        assert!(tokens[0].number.is_nan());
    }

    #[test]
    fn single_and_double_ampersands_both_mean_and() {
        assert_eq!(
            kinds("a & b && c"),
            vec![
                TokenKind::Ident,
                TokenKind::And,
                TokenKind::Ident,
                TokenKind::And,
                TokenKind::Ident,
                TokenKind::Eof
            ]
        );
    }
}
