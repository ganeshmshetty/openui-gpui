//! Expression parsing and AST helpers.
//!
//! A Pratt parser over the tokens from [`crate::lex`]. Newlines are significant
//! at bracket depth zero but are skipped inside calls, arrays, objects, and
//! parentheses. A multi-line ternary continues across newlines.

use std::collections::BTreeSet;

use crate::js::number_to_string;
use crate::lex::{Token, TokenKind};
use crate::types::{BinaryOp, Expr, UnaryOp};

/// Maximum expression nesting depth.
pub const NESTING_LIMIT: usize = 128;

/// Result of parsing one expression.
#[derive(Clone, Debug)]
pub struct ParsedExpression {
    /// The expression, or `None` when the input had no expression.
    pub expression: Option<Expr>,
    /// Token index after the expression.
    pub position: usize,
    /// Whether the depth limit was exceeded.
    pub depth_exceeded: bool,
}

/// Parses an expression starting at `position`.
pub fn parse_expression(tokens: &[Token], position: usize) -> ParsedExpression {
    let mut parser = ExpressionParser::new(tokens, position);
    let expression = parser.parse_bp(0, false, false);
    ParsedExpression {
        expression,
        position: parser.position,
        depth_exceeded: parser.depth_exceeded,
    }
}

struct ExpressionParser<'a> {
    tokens: &'a [Token],
    position: usize,
    depth: usize,
    depth_exceeded: bool,
}

impl<'a> ExpressionParser<'a> {
    fn new(tokens: &'a [Token], position: usize) -> Self {
        Self {
            tokens,
            position,
            depth: 0,
            depth_exceeded: false,
        }
    }

    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.position)
    }

    fn kind(&self) -> TokenKind {
        self.peek().map_or(TokenKind::Eof, |token| token.kind)
    }

    fn skip_newlines(&mut self) {
        while self.kind() == TokenKind::Newline {
            self.position += 1;
        }
    }

    fn next_non_newline(&self) -> Option<TokenKind> {
        let mut index = self.position;
        while let Some(token) = self.tokens.get(index) {
            if token.kind != TokenKind::Newline {
                return Some(token.kind);
            }
            index += 1;
        }
        Some(TokenKind::Eof)
    }

    fn enter(&mut self) -> bool {
        self.depth += 1;
        if self.depth > NESTING_LIMIT {
            self.depth_exceeded = true;
            false
        } else {
            true
        }
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn parse_bp(&mut self, min_bp: u8, newlines: bool, stop_at_colon: bool) -> Option<Expr> {
        if !self.enter() {
            return Some(Expr::Null);
        }
        let result = self.parse_bp_inner(min_bp, newlines, stop_at_colon);
        self.leave();
        result
    }

    /// A required operand: a missing one becomes `null` (upstream `parsePrefix`),
    /// unlike a statement with no expression at all, which stays `None`.
    fn parse_required(&mut self, min_bp: u8, newlines: bool, stop_at_colon: bool) -> Expr {
        self.parse_bp(min_bp, newlines, stop_at_colon)
            .unwrap_or(Expr::Null)
    }

    fn parse_bp_inner(&mut self, min_bp: u8, newlines: bool, stop_at_colon: bool) -> Option<Expr> {
        if newlines {
            self.skip_newlines();
        }
        if self.kind() == TokenKind::Newline || self.kind() == TokenKind::Eof {
            return None;
        }

        let mut left = match self.kind() {
            TokenKind::Not | TokenKind::Minus => {
                let operator = if self.kind() == TokenKind::Not {
                    UnaryOp::Not
                } else {
                    UnaryOp::Negate
                };
                self.position += 1;
                let operand = self.parse_required(8, newlines, stop_at_colon);
                Expr::Unary {
                    op: operator,
                    operand: Box::new(operand),
                }
            }
            _ => self.parse_primary(newlines)?,
        };

        // Postfix member access and indexing bind tightest.
        loop {
            if newlines {
                self.skip_newlines();
            }
            match self.kind() {
                TokenKind::Dot => {
                    self.position += 1;
                    let field = self.parse_field();
                    left = Expr::Member {
                        object: Box::new(left),
                        field,
                    };
                }
                TokenKind::LBrack => {
                    self.position += 1;
                    let index = self.parse_required(0, true, false);
                    self.skip_newlines();
                    if self.kind() == TokenKind::RBrack {
                        self.position += 1;
                    }
                    left = Expr::Index {
                        object: Box::new(left),
                        index: Box::new(index),
                    };
                }
                _ => break,
            }
        }

        loop {
            let kind = self.kind();
            if kind == TokenKind::Newline {
                if newlines {
                    self.skip_newlines();
                    continue;
                }
                if self.next_non_newline() == Some(TokenKind::Question) {
                    self.skip_newlines();
                    continue;
                }
                break;
            }
            if kind == TokenKind::Colon && stop_at_colon {
                break;
            }
            if kind == TokenKind::Question {
                const TERNARY_BP: u8 = 1;
                if TERNARY_BP < min_bp {
                    break;
                }
                self.position += 1;
                self.skip_newlines();
                let then_branch = self.parse_required(0, false, false);
                self.skip_newlines();
                let else_branch = if self.kind() == TokenKind::Colon {
                    self.position += 1;
                    self.skip_newlines();
                    self.parse_required(TERNARY_BP, false, stop_at_colon)
                } else {
                    Expr::Null
                };
                left = Expr::Ternary {
                    condition: Box::new(left),
                    then_branch: Box::new(then_branch),
                    else_branch: Box::new(else_branch),
                };
                continue;
            }
            let Some((left_bp, right_bp, operator)) = infix_binding(kind) else {
                break;
            };
            if left_bp < min_bp {
                break;
            }
            self.position += 1;
            need_newlines_after_operator(self, newlines);
            let right = self.parse_required(right_bp, newlines, stop_at_colon);
            left = Expr::Binary {
                op: operator,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Some(left)
    }

    fn parse_primary(&mut self, newlines: bool) -> Option<Expr> {
        let token = self.peek()?;
        match token.kind {
            TokenKind::Num => {
                self.position += 1;
                Some(Expr::Number(token.number))
            }
            TokenKind::Str => {
                self.position += 1;
                Some(Expr::String(token.text.clone().unwrap_or_default()))
            }
            TokenKind::True => {
                self.position += 1;
                Some(Expr::Bool(true))
            }
            TokenKind::False => {
                self.position += 1;
                Some(Expr::Bool(false))
            }
            TokenKind::Null => {
                self.position += 1;
                Some(Expr::Null)
            }
            TokenKind::StateVar => {
                self.position += 1;
                Some(Expr::StateRef(token.text.clone().unwrap_or_default()))
            }
            TokenKind::Ident | TokenKind::Type => {
                let name = token.text.clone().unwrap_or_default();
                self.position += 1;
                let mut lookahead = self.position;
                if newlines {
                    while self
                        .tokens
                        .get(lookahead)
                        .is_some_and(|token| token.kind == TokenKind::Newline)
                    {
                        lookahead += 1;
                    }
                }
                if self
                    .tokens
                    .get(lookahead)
                    .is_some_and(|token| token.kind == TokenKind::LParen)
                {
                    self.position = lookahead;
                    let args = self.parse_arguments(true)?;
                    Some(Expr::Call {
                        name,
                        args,
                        prefixed: false,
                        component_id: None,
                    })
                } else {
                    Some(Expr::Reference(name))
                }
            }
            TokenKind::BuiltinCall => {
                let name = token.text.clone().unwrap_or_default();
                self.position += 1;
                if self.kind() != TokenKind::LParen {
                    return Some(Expr::Null);
                }
                let args = self.parse_arguments(true)?;
                Some(Expr::Call {
                    name,
                    args,
                    prefixed: true,
                    component_id: None,
                })
            }
            TokenKind::LBrack => {
                self.position += 1;
                Some(Expr::Array(self.parse_elements(TokenKind::RBrack, true)?))
            }
            TokenKind::LBrace => {
                self.position += 1;
                Some(Expr::Object(self.parse_object()?))
            }
            TokenKind::LParen => {
                self.position += 1;
                let inner = self.parse_required(0, true, false);
                self.skip_newlines();
                if self.kind() == TokenKind::RParen {
                    self.position += 1;
                }
                Some(inner)
            }
            _ => None,
        }
    }

    fn parse_arguments(&mut self, newlines: bool) -> Option<Vec<Expr>> {
        // At an LParen.
        self.position += 1;
        let mut arguments = Vec::new();
        loop {
            if newlines {
                self.skip_newlines();
            }
            match self.kind() {
                TokenKind::RParen => {
                    self.position += 1;
                    break;
                }
                TokenKind::Eof => break,
                TokenKind::Comma => {
                    self.position += 1;
                    continue;
                }
                _ => {}
            }
            let before = self.position;
            if let Some(expression) = self.parse_bp(0, newlines, false) {
                arguments.push(expression);
            }
            if newlines {
                self.skip_newlines();
            }
            match self.kind() {
                TokenKind::Comma => {
                    self.position += 1;
                }
                TokenKind::RParen => {
                    self.position += 1;
                    break;
                }
                TokenKind::Eof => break,
                _ => {
                    if self.position == before {
                        self.position += 1;
                    }
                }
            }
        }
        Some(arguments)
    }

    fn parse_elements(&mut self, close: TokenKind, newlines: bool) -> Option<Vec<Expr>> {
        let mut elements = Vec::new();
        loop {
            if newlines {
                self.skip_newlines();
            }
            match self.kind() {
                kind if kind == close => {
                    self.position += 1;
                    break;
                }
                TokenKind::Eof => break,
                TokenKind::Comma => {
                    self.position += 1;
                    continue;
                }
                _ => {}
            }
            let before = self.position;
            if let Some(expression) = self.parse_bp(0, newlines, false) {
                elements.push(expression);
            }
            if newlines {
                self.skip_newlines();
            }
            match self.kind() {
                TokenKind::Comma => {
                    self.position += 1;
                }
                kind if kind == close => {
                    self.position += 1;
                    break;
                }
                TokenKind::Eof => break,
                _ => {
                    if self.position == before {
                        self.position += 1;
                    }
                }
            }
        }
        Some(elements)
    }

    fn parse_object(&mut self) -> Option<indexmap::IndexMap<String, Expr>> {
        let mut entries = indexmap::IndexMap::new();
        loop {
            self.skip_newlines();
            match self.kind() {
                TokenKind::RBrace => {
                    self.position += 1;
                    break;
                }
                TokenKind::Eof => break,
                TokenKind::Comma => {
                    self.position += 1;
                    continue;
                }
                _ => {}
            }
            let Some(key) = self.parse_key() else {
                break;
            };
            self.skip_newlines();
            if self.kind() != TokenKind::Colon {
                break;
            }
            self.position += 1;
            self.skip_newlines();
            let value = self.parse_required(0, true, false);
            entries.insert(key, value);
            self.skip_newlines();
            match self.kind() {
                TokenKind::Comma => {
                    self.position += 1;
                }
                TokenKind::RBrace => {
                    self.position += 1;
                    break;
                }
                TokenKind::Eof => break,
                _ => {}
            }
        }
        Some(entries)
    }

    fn parse_key(&mut self) -> Option<String> {
        let token = self.peek()?;
        let key = match token.kind {
            TokenKind::Ident | TokenKind::Type => token.text.clone().unwrap_or_default(),
            TokenKind::Str => token.text.clone().unwrap_or_default(),
            TokenKind::Num => number_to_string(token.number),
            TokenKind::StateVar => token
                .text
                .as_deref()
                .unwrap_or_default()
                .trim_start_matches('$')
                .to_owned(),
            TokenKind::BuiltinCall => token.text.clone().unwrap_or_default(),
            TokenKind::Colon | TokenKind::RBrace | TokenKind::Eof => return None,
            _ => "?".to_owned(),
        };
        self.position += 1;
        Some(key)
    }

    fn parse_field(&mut self) -> String {
        let Some(token) = self.peek() else {
            return "?".to_owned();
        };
        let field = match token.kind {
            TokenKind::Ident | TokenKind::Type => token.text.clone().unwrap_or_default(),
            TokenKind::Str => token.text.clone().unwrap_or_default(),
            TokenKind::Num => number_to_string(token.number),
            TokenKind::StateVar => token
                .text
                .as_deref()
                .unwrap_or_default()
                .trim_start_matches('$')
                .to_owned(),
            TokenKind::BuiltinCall => token.text.clone().unwrap_or_default(),
            _ => "?".to_owned(),
        };
        self.position += 1;
        field
    }
}

fn need_newlines_after_operator(parser: &mut ExpressionParser<'_>, newlines: bool) {
    if newlines {
        parser.skip_newlines();
    }
}

fn infix_binding(kind: TokenKind) -> Option<(u8, u8, BinaryOp)> {
    let (left, right, operator) = match kind {
        TokenKind::Or => (2, 3, BinaryOp::Or),
        TokenKind::And => (3, 4, BinaryOp::And),
        TokenKind::EqEq => (4, 5, BinaryOp::Equal),
        TokenKind::NotEq => (4, 5, BinaryOp::NotEqual),
        TokenKind::Greater => (5, 6, BinaryOp::Greater),
        TokenKind::Less => (5, 6, BinaryOp::Less),
        TokenKind::GreaterEq => (5, 6, BinaryOp::GreaterEqual),
        TokenKind::LessEq => (5, 6, BinaryOp::LessEqual),
        TokenKind::Plus => (6, 7, BinaryOp::Add),
        TokenKind::Minus => (6, 7, BinaryOp::Subtract),
        TokenKind::Star => (7, 8, BinaryOp::Multiply),
        TokenKind::Slash => (7, 8, BinaryOp::Divide),
        TokenKind::Percent => (7, 8, BinaryOp::Modulo),
        _ => return None,
    };
    Some((left, right, operator))
}

/// Walks an expression tree pre-order.
pub fn walk_expr(expression: &Expr, visit: &mut dyn FnMut(&Expr)) {
    let mut stack = vec![expression];
    while let Some(current) = stack.pop() {
        visit(current);
        match current {
            Expr::Array(values) => stack.extend(values.iter().rev()),
            Expr::Object(entries) => stack.extend(entries.values().rev()),
            Expr::Call { args, .. } => stack.extend(args.iter().rev()),
            Expr::Binary { left, right, .. } => {
                stack.push(right);
                stack.push(left);
            }
            Expr::Unary { operand, .. } => stack.push(operand),
            Expr::Ternary {
                condition,
                then_branch,
                else_branch,
            } => {
                stack.push(else_branch);
                stack.push(then_branch);
                stack.push(condition);
            }
            Expr::Member { object, .. } => stack.push(object),
            Expr::Index { object, index } => {
                stack.push(index);
                stack.push(object);
            }
            Expr::Assign { value, .. } => stack.push(value),
            _ => {}
        }
    }
}

/// Collects bare statement references, excluding `$state` reads and `@Set`
/// targets. The `@Each` loop variable is excluded inside its template.
pub fn collect_references(expression: &Expr, out: &mut BTreeSet<String>) {
    let mut scopes: Vec<BTreeSet<String>> = vec![BTreeSet::new()];
    collect_references_scoped(expression, out, &mut scopes);
}

fn collect_references_scoped(
    expression: &Expr,
    out: &mut BTreeSet<String>,
    scopes: &mut Vec<BTreeSet<String>>,
) {
    match expression {
        Expr::Reference(name) => {
            let shadowed = scopes.iter().any(|scope| scope.contains(name));
            if !shadowed {
                out.insert(name.clone());
            }
        }
        Expr::Array(values) => {
            for value in values {
                collect_references_scoped(value, out, scopes);
            }
        }
        Expr::Object(entries) => {
            for value in entries.values() {
                collect_references_scoped(value, out, scopes);
            }
        }
        Expr::Call { name, args, .. } => {
            if name == "Each" && args.len() >= 3 {
                let variable = match &args[1] {
                    Expr::Reference(name) => Some(name.clone()),
                    Expr::String(name) => Some(name.clone()),
                    _ => None,
                };
                collect_references_scoped(&args[0], out, scopes);
                let mut scope = BTreeSet::new();
                if let Some(variable) = variable {
                    scope.insert(variable);
                }
                scopes.push(scope);
                collect_references_scoped(&args[2], out, scopes);
                scopes.pop();
            } else {
                for argument in args {
                    collect_references_scoped(argument, out, scopes);
                }
            }
        }
        Expr::Binary { left, right, .. } => {
            collect_references_scoped(left, out, scopes);
            collect_references_scoped(right, out, scopes);
        }
        Expr::Unary { operand, .. } => collect_references_scoped(operand, out, scopes),
        Expr::Ternary {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_references_scoped(condition, out, scopes);
            collect_references_scoped(then_branch, out, scopes);
            collect_references_scoped(else_branch, out, scopes);
        }
        Expr::Member { object, .. } => collect_references_scoped(object, out, scopes),
        Expr::Index { object, index } => {
            collect_references_scoped(object, out, scopes);
            collect_references_scoped(index, out, scopes);
        }
        Expr::Assign { value, .. } => collect_references_scoped(value, out, scopes),
        _ => {}
    }
}

/// Whether the expression is a direct call to `name` without `@`.
pub fn is_direct_call(expression: &Expr, name: &str) -> bool {
    matches!(
        expression,
        Expr::Call {
            name: call,
            prefixed: false,
            ..
        } if call == name
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lex::tokenize;

    fn parse(source: &str) -> Expr {
        parse_expression(&tokenize(source), 0)
            .expression
            .expect("expression")
    }

    #[test]
    fn parses_precedence_and_associativity() {
        let expression = parse("1 + 2 * 3 == 7 && true");
        let Expr::Binary {
            op: BinaryOp::And, ..
        } = expression
        else {
            panic!("expected &&");
        };
    }

    #[test]
    fn parses_multiline_ternary() {
        let expression = parse("$dark\n  ? lightPage\n  : darkPage");
        assert!(matches!(expression, Expr::Ternary { .. }));
    }

    #[test]
    fn parses_optional_commas() {
        let expression = parse(r#"Card("a" Text("b"),)"#);
        let Expr::Call { args, .. } = expression else {
            panic!("expected call");
        };
        assert_eq!(args.len(), 2);
    }

    #[test]
    fn parses_object_keys_of_every_form() {
        let expression = parse(r#"{a: 1, "b": 2, 3: 4, $d: 5, Card: 6}"#);
        let Expr::Object(entries) = expression else {
            panic!("expected object");
        };
        assert_eq!(
            entries.keys().collect::<Vec<_>>(),
            ["a", "b", "3", "d", "Card"]
        );
    }

    #[test]
    fn missing_ternary_colon_becomes_null_else() {
        let expression = parse("a ? b");
        let Expr::Ternary {
            then_branch,
            else_branch,
            ..
        } = expression
        else {
            panic!("expected ternary");
        };
        assert!(matches!(*then_branch, Expr::Reference(ref name) if name == "b"));
        assert_eq!(*else_branch, Expr::Null);
    }

    #[test]
    fn object_missing_value_becomes_null() {
        let Expr::Object(entries) = parse("{k:}") else {
            panic!("expected object");
        };
        assert_eq!(entries.get("k"), Some(&Expr::Null));

        let Expr::Object(entries) = parse("{k:, a: 1}") else {
            panic!("expected object");
        };
        assert_eq!(entries.get("k"), Some(&Expr::Null));
        assert_eq!(entries.get("a"), Some(&Expr::Number(1.0)));
    }

    #[test]
    fn missing_required_operands_become_null() {
        let Expr::Binary { right, .. } = parse("1 +") else {
            panic!("expected binary");
        };
        assert_eq!(*right, Expr::Null);
        let Expr::Unary { operand, .. } = parse("-") else {
            panic!("expected unary");
        };
        assert_eq!(*operand, Expr::Null);
        let Expr::Index { index, .. } = parse("a[") else {
            panic!("expected index");
        };
        assert_eq!(*index, Expr::Null);
    }

    #[test]
    fn member_digit_field_is_a_string() {
        let expression = parse("o.0");
        let Expr::Member { field, .. } = expression else {
            panic!("expected member");
        };
        assert_eq!(field, "0");
    }

    #[test]
    fn collects_references_and_skips_each_variable() {
        let expression = parse(r#"@Each(rows, "r", Text(r.x, footer))"#);
        let mut references = BTreeSet::new();
        collect_references(&expression, &mut references);
        assert!(references.contains("rows"));
        assert!(references.contains("footer"));
        assert!(!references.contains("r"));
    }
}
