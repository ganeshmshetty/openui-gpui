//! Batch parser: prepares source, splits statements, classifies them, and
//! builds the statement table plus reachability metadata.

use std::collections::BTreeSet;
use std::sync::Arc;

use indexmap::IndexMap;

use crate::error::{OpenUiError, OpenUiErrorCode};
use crate::lex::{Token, TokenKind, tokenize};
use crate::source::{close_pending, prepare};
use crate::syntax::{NESTING_LIMIT, parse_expression};
use crate::types::{Expr, Statement, StatementKind};

/// Maximum accepted input size in bytes.
pub const MESSAGE_BYTES: usize = 1_048_576;

/// How a program's entry statement was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A statement named `root`.
    Root,
    /// The first value statement calling the library's root component.
    Fallback,
    /// No entry; a fatal `no-root` follows at stream end.
    Missing,
}

/// The chosen entry statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryCandidate {
    /// The statement name, when there is one.
    pub statement_id: Option<String>,
    /// How the entry was chosen.
    pub kind: EntryKind,
}

/// One physical statement's source span, for edit merging.
#[derive(Clone, Debug, PartialEq)]
pub struct StatementSpan {
    /// The statement name.
    pub name: String,
    /// The statement text in the prepared source.
    pub text: String,
    /// Byte offset in the prepared source.
    pub start: usize,
    /// Byte offset in the prepared source (exclusive).
    pub end: usize,
    /// Whether provisional closing was needed to parse it.
    pub needs_closing: bool,
}

/// Parse diagnostics and metadata.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParseMeta {
    /// True when the input ended inside an unclosed string or bracket.
    pub incomplete: bool,
    /// Parser errors, in source order.
    pub errors: Vec<OpenUiError>,
    /// Number of physical `name = expression` statements found.
    pub statement_count: usize,
    /// Names referenced but never defined, deduplicated.
    pub unresolved: BTreeSet<String>,
    /// Value statements the entry cannot reach.
    pub orphans: BTreeSet<String>,
}

/// The output of one parse.
#[derive(Clone, Debug)]
pub struct ParseResult {
    /// Effective statements in first-definition order, later definitions winning.
    pub statements: Vec<Statement>,
    /// Name to position in [`ParseResult::statements`].
    pub statement_index: IndexMap<String, usize>,
    /// State declarations in effective order.
    pub state_declarations: IndexMap<String, Arc<Expr>>,
    /// Diagnostics and reachability metadata.
    pub meta: ParseMeta,
    /// The chosen entry.
    pub entry: EntryCandidate,
    /// Physical statement spans in source order.
    pub spans: Vec<StatementSpan>,
    /// The prepared source text.
    pub source: String,
}

/// Options for [`parse_with_options`].
#[derive(Clone, Debug, Default)]
pub struct ParseOptions {
    /// The library's root component name, used for the fallback entry.
    pub root_component: Option<String>,
    /// Whether this parse is a provisional streaming pass.
    pub streaming: bool,
}

/// Parses prepared source with default options.
pub fn parse(text: &str) -> ParseResult {
    parse_with_options(text, &ParseOptions::default())
}

/// Parses raw source, applying preparation and provisional closing.
pub fn parse_with_options(text: &str, options: &ParseOptions) -> ParseResult {
    let truncated = truncate_utf8(text, MESSAGE_BYTES);
    let mut prepared = prepare(truncated);
    if prepared.len() > MESSAGE_BYTES {
        prepared = truncate_utf8(&prepared, MESSAGE_BYTES).to_owned();
    }
    let (closed, incomplete) = close_pending(&prepared);
    let tokens = tokenize(&closed);
    let mut errors = Vec::new();
    if truncated.len() < text.len() || prepared.len() > MESSAGE_BYTES {
        errors.push(OpenUiError::parser(
            OpenUiErrorCode::SizeLimit,
            "the input exceeds the 1 MiB message limit",
        ));
    }

    let mut raw: Vec<RawStatement> = Vec::new();
    let mut position = 0;
    while position < tokens.len() {
        let token = &tokens[position];
        if token.kind == TokenKind::Eof {
            break;
        }
        if token.kind == TokenKind::Newline {
            position += 1;
            continue;
        }
        let is_name = matches!(
            token.kind,
            TokenKind::Ident | TokenKind::Type | TokenKind::StateVar
        );
        if !is_name {
            position = skip_line(&tokens, position);
            continue;
        }
        if tokens
            .get(position + 1)
            .is_none_or(|next| next.kind != TokenKind::Equals)
        {
            position = skip_line(&tokens, position);
            continue;
        }
        let name = token.text.clone().unwrap_or_default();
        let start = token.start;
        let parsed = parse_expression(&tokens, position + 2);
        let Some(expression) = parsed.expression else {
            position = skip_line(&tokens, position);
            continue;
        };

        let mut end_position = parsed.position;
        let end = match tokens.get(end_position) {
            Some(token) if token.kind == TokenKind::Newline => token.start,
            Some(token) if token.kind == TokenKind::Eof => prepared.len(),
            _ => {
                end_position = skip_line(&tokens, end_position);
                tokens
                    .get(end_position)
                    .filter(|token| token.kind == TokenKind::Newline)
                    .map_or(prepared.len(), |token| token.start)
            }
        };
        let end = end.min(prepared.len()).max(start);
        let kind = classify(&name, &expression);
        let mut expression = expression;
        assign_component_ids(&mut expression, &name);
        if parsed.depth_exceeded || expression.height() > NESTING_LIMIT {
            errors.push(
                OpenUiError::parser(
                    OpenUiErrorCode::DepthLimit,
                    "the expression exceeds the nesting depth limit",
                )
                .with_statement_id(name.clone()),
            );
        }
        collect_inline_reserved(&expression, &name, &mut errors);
        raw.push(RawStatement {
            statement: Statement::new(name.clone(), kind, expression),
            span: StatementSpan {
                name,
                text: prepared[start..end].to_owned(),
                start,
                end,
                needs_closing: incomplete && end >= prepared.len(),
            },
        });
        position = end_position;
        if tokens
            .get(position)
            .is_some_and(|token| token.kind == TokenKind::Newline)
        {
            position += 1;
        }
    }

    // Build the effective statement table. A streaming tail that needed
    // implicit closing never replaces an already completed name.
    let effective: Vec<&RawStatement> = if options.streaming {
        let mut effective: Vec<&RawStatement> = Vec::new();
        for index in 0..raw.len() {
            let is_last = index + 1 == raw.len();
            let pending = is_last && raw[index].span.needs_closing;
            if pending
                && raw[..index]
                    .iter()
                    .any(|earlier| earlier.statement.id == raw[index].statement.id)
            {
                continue;
            }
            effective.push(&raw[index]);
        }
        effective
    } else {
        raw.iter().collect()
    };
    let mut table: IndexMap<String, Statement> = IndexMap::new();
    for entry in &effective {
        table.insert(entry.statement.id.to_string(), entry.statement.clone());
    }
    let mut state_declarations = IndexMap::new();
    for statement in table.values() {
        if statement.kind == StatementKind::State {
            state_declarations.insert(statement.id.to_string(), statement.expr.clone());
        }
    }
    let statement_count = table.len();
    let mut statements = Vec::with_capacity(table.len());
    let mut statement_index = IndexMap::with_capacity(table.len());
    for (name, statement) in table {
        statement_index.insert(name, statements.len());
        statements.push(statement);
    }

    let entry = choose_entry(&statements, options.root_component.as_deref());
    let (unresolved, orphans) = if entry.kind == EntryKind::Missing {
        (BTreeSet::new(), BTreeSet::new())
    } else {
        reachability(&statements, &entry)
    };

    if prepared.is_empty() {
        errors.clear();
    } else if raw.is_empty() {
        errors.push(OpenUiError::parser(
            OpenUiErrorCode::ParseFailed,
            "the response has text but no parseable statements",
        ));
    }

    ParseResult {
        statements,
        statement_index,
        state_declarations,
        meta: ParseMeta {
            incomplete,
            errors,
            statement_count,
            unresolved,
            orphans,
        },
        entry,
        spans: raw.into_iter().map(|entry| entry.span).collect(),
        source: prepared,
    }
}

struct RawStatement {
    statement: Statement,
    span: StatementSpan,
}

fn classify(name: &str, expression: &Expr) -> StatementKind {
    if let Expr::Call {
        name: call,
        prefixed: false,
        ..
    } = expression
    {
        if call == "Query" {
            return StatementKind::Query;
        }
        if call == "Mutation" {
            return StatementKind::Mutation;
        }
    }
    if name.starts_with('$') {
        StatementKind::State
    } else {
        StatementKind::Value
    }
}

fn choose_entry(statements: &[Statement], root_component: Option<&str>) -> EntryCandidate {
    if statements
        .iter()
        .any(|statement| statement.id.as_ref() == "root")
    {
        return EntryCandidate {
            statement_id: Some("root".to_owned()),
            kind: EntryKind::Root,
        };
    }
    if let Some(root) = root_component {
        for statement in statements {
            if statement.kind == StatementKind::Value
                && matches!(
                    statement.expr.as_ref(),
                    Expr::Call {
                        name,
                        prefixed: false,
                        ..
                    } if name == root
                )
            {
                return EntryCandidate {
                    statement_id: Some(statement.id.to_string()),
                    kind: EntryKind::Fallback,
                };
            }
        }
    }
    EntryCandidate {
        statement_id: None,
        kind: EntryKind::Missing,
    }
}

fn reachability(
    statements: &[Statement],
    entry: &EntryCandidate,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut map: IndexMap<&str, &Statement> = IndexMap::new();
    for statement in statements {
        map.insert(statement.id.as_ref(), statement);
    }
    let mut reached: BTreeSet<String> = BTreeSet::new();
    let mut unresolved: BTreeSet<String> = BTreeSet::new();
    let mut stack: BTreeSet<String> = BTreeSet::new();
    let mut scopes: Vec<BTreeSet<String>> = vec![BTreeSet::new()];

    if let Some(entry_id) = &entry.statement_id {
        reached.insert(entry_id.clone());
        if let Some(statement) = map.get(entry_id.as_str()) {
            stack.insert(entry_id.clone());
            walk_references(
                &statement.expr,
                &map,
                &mut reached,
                &mut unresolved,
                &mut stack,
                &mut scopes,
            );
            stack.remove(entry_id.as_str());
        }
    }
    // Queries, mutations, and state defaults evaluate regardless of the entry;
    // statements they reference are reachable.
    for statement in statements {
        match statement.kind {
            StatementKind::Query | StatementKind::Mutation | StatementKind::State => {
                walk_references(
                    &statement.expr,
                    &map,
                    &mut reached,
                    &mut unresolved,
                    &mut stack,
                    &mut scopes,
                );
            }
            StatementKind::Value => {}
        }
    }

    let orphans = statements
        .iter()
        .filter(|statement| {
            statement.kind == StatementKind::Value && !reached.contains(statement.id.as_ref())
        })
        .map(|statement| statement.id.to_string())
        .collect();
    (unresolved, orphans)
}

fn walk_references(
    expression: &Expr,
    map: &IndexMap<&str, &Statement>,
    reached: &mut BTreeSet<String>,
    unresolved: &mut BTreeSet<String>,
    stack: &mut BTreeSet<String>,
    scopes: &mut Vec<BTreeSet<String>>,
) {
    match expression {
        Expr::Reference(name) => {
            if scopes.iter().any(|scope| scope.contains(name)) {
                return;
            }
            if stack.contains(name) {
                unresolved.insert(name.clone());
                return;
            }
            if reached.contains(name) {
                return;
            }
            let Some(statement) = map.get(name.as_str()) else {
                unresolved.insert(name.clone());
                return;
            };
            reached.insert(name.clone());
            stack.insert(name.clone());
            walk_references(&statement.expr, map, reached, unresolved, stack, scopes);
            stack.remove(name.as_str());
        }
        Expr::Array(values) => {
            for value in values {
                walk_references(value, map, reached, unresolved, stack, scopes);
            }
        }
        Expr::Object(entries) => {
            for value in entries.values() {
                walk_references(value, map, reached, unresolved, stack, scopes);
            }
        }
        Expr::Call { name, args, .. } => {
            if name == "Each" && args.len() >= 3 {
                let variable = match &args[1] {
                    Expr::Reference(name) => Some(name.clone()),
                    Expr::String(name) => Some(name.clone()),
                    _ => None,
                };
                walk_references(&args[0], map, reached, unresolved, stack, scopes);
                let mut scope = BTreeSet::new();
                if let Some(variable) = variable {
                    scope.insert(variable);
                }
                scopes.push(scope);
                walk_references(&args[2], map, reached, unresolved, stack, scopes);
                scopes.pop();
            } else {
                for argument in args {
                    walk_references(argument, map, reached, unresolved, stack, scopes);
                }
            }
        }
        Expr::Binary { left, right, .. } => {
            walk_references(left, map, reached, unresolved, stack, scopes);
            walk_references(right, map, reached, unresolved, stack, scopes);
        }
        Expr::Unary { operand, .. } => {
            walk_references(operand, map, reached, unresolved, stack, scopes);
        }
        Expr::Ternary {
            condition,
            then_branch,
            else_branch,
        } => {
            walk_references(condition, map, reached, unresolved, stack, scopes);
            walk_references(then_branch, map, reached, unresolved, stack, scopes);
            walk_references(else_branch, map, reached, unresolved, stack, scopes);
        }
        Expr::Member { object, .. } => {
            walk_references(object, map, reached, unresolved, stack, scopes);
        }
        Expr::Index { object, index } => {
            walk_references(object, map, reached, unresolved, stack, scopes);
            walk_references(index, map, reached, unresolved, stack, scopes);
        }
        Expr::Assign { value, .. } => {
            walk_references(value, map, reached, unresolved, stack, scopes);
        }
        _ => {}
    }
}

fn collect_inline_reserved(expression: &Expr, statement_id: &str, errors: &mut Vec<OpenUiError>) {
    fn walk(
        expression: &Expr,
        value_position: bool,
        statement_id: &str,
        errors: &mut Vec<OpenUiError>,
    ) {
        match expression {
            Expr::Call {
                name,
                args,
                prefixed: false,
                ..
            } if name == "Query" || name == "Mutation" => {
                if value_position {
                    push_error(errors, statement_id);
                }
                let _ = args;
            }
            Expr::Call {
                name,
                args,
                prefixed: false,
                ..
            } => {
                let _ = name;
                for argument in args {
                    walk(argument, true, statement_id, errors);
                }
            }
            Expr::Call { args, .. } => {
                for argument in args {
                    walk(argument, false, statement_id, errors);
                }
            }
            Expr::Array(values) => {
                for value in values {
                    walk(value, true, statement_id, errors);
                }
            }
            Expr::Object(entries) => {
                for value in entries.values() {
                    walk(value, false, statement_id, errors);
                }
            }
            Expr::Binary { left, right, .. } => {
                walk(left, false, statement_id, errors);
                walk(right, false, statement_id, errors);
            }
            Expr::Unary { operand, .. } => walk(operand, false, statement_id, errors),
            Expr::Ternary {
                condition,
                then_branch,
                else_branch,
            } => {
                walk(condition, false, statement_id, errors);
                walk(then_branch, false, statement_id, errors);
                walk(else_branch, false, statement_id, errors);
            }
            Expr::Member { object, .. } => walk(object, false, statement_id, errors),
            Expr::Index { object, index } => {
                walk(object, false, statement_id, errors);
                walk(index, false, statement_id, errors);
            }
            Expr::Assign { value, .. } => walk(value, false, statement_id, errors),
            _ => {}
        }
    }

    fn push_error(errors: &mut Vec<OpenUiError>, statement_id: &str) {
        if errors.iter().any(|error| {
            error.code == OpenUiErrorCode::InlineReserved
                && error.statement_id.as_deref() == Some(statement_id)
        }) {
            return;
        }
        errors.push(
            OpenUiError::parser(
                OpenUiErrorCode::InlineReserved,
                "Query and Mutation are statement forms, not values",
            )
            .with_statement_id(statement_id.to_owned()),
        );
    }

    walk(expression, false, statement_id, errors);
}

fn assign_component_ids(expression: &mut Expr, statement_id: &str) {
    let mut counter = 0_usize;
    assign_component_ids_inner(expression, statement_id, &mut counter);
}

fn assign_component_ids_inner(expression: &mut Expr, statement_id: &str, counter: &mut usize) {
    if let Expr::Call {
        name,
        prefixed,
        component_id,
        ..
    } = expression
    {
        let reserved = name == "Query" || name == "Mutation";
        if !*prefixed && !reserved {
            *component_id = Some(if *counter == 0 {
                statement_id.to_owned()
            } else {
                format!("{statement_id}.{counter}")
            });
            *counter += 1;
        }
    }
    match expression {
        Expr::Array(values) => {
            for value in values {
                assign_component_ids_inner(value, statement_id, counter);
            }
        }
        Expr::Object(entries) => {
            for value in entries.values_mut() {
                assign_component_ids_inner(value, statement_id, counter);
            }
        }
        Expr::Call { args, .. } => {
            for argument in args {
                assign_component_ids_inner(argument, statement_id, counter);
            }
        }
        Expr::Binary { left, right, .. } => {
            assign_component_ids_inner(left, statement_id, counter);
            assign_component_ids_inner(right, statement_id, counter);
        }
        Expr::Unary { operand, .. } => assign_component_ids_inner(operand, statement_id, counter),
        Expr::Ternary {
            condition,
            then_branch,
            else_branch,
        } => {
            assign_component_ids_inner(condition, statement_id, counter);
            assign_component_ids_inner(then_branch, statement_id, counter);
            assign_component_ids_inner(else_branch, statement_id, counter);
        }
        Expr::Member { object, .. } => assign_component_ids_inner(object, statement_id, counter),
        Expr::Index { object, index } => {
            assign_component_ids_inner(object, statement_id, counter);
            assign_component_ids_inner(index, statement_id, counter);
        }
        Expr::Assign { value, .. } => assign_component_ids_inner(value, statement_id, counter),
        _ => {}
    }
}

fn skip_line(tokens: &[Token], mut position: usize) -> usize {
    while let Some(token) = tokens.get(position) {
        if token.kind == TokenKind::Newline || token.kind == TokenKind::Eof {
            return position;
        }
        position += 1;
    }
    position
}

fn truncate_utf8(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_with_root(text: &str, root: &str) -> ParseResult {
        parse_with_options(
            text,
            &ParseOptions {
                root_component: Some(root.to_owned()),
                streaming: false,
            },
        )
    }

    #[test]
    fn classifies_statements() {
        let result = parse_with_root(
            "root = Stack([x])\nx = Text(\"a\")\nq = Query(\"t\", {}, null)\nm = Mutation(\"t\", {})",
            "Stack",
        );
        assert_eq!(result.statements.len(), 4);
        assert_eq!(result.entry.kind, EntryKind::Root);
        assert_eq!(result.statements[2].kind, StatementKind::Query);
        assert_eq!(result.statements[3].kind, StatementKind::Mutation);
    }

    #[test]
    fn dollar_query_is_a_query_statement() {
        let result = parse_with_root("$items = Query(\"t\", {}, null)\nroot = Stack([])", "Stack");
        assert_eq!(result.statements[0].kind, StatementKind::Query);
        assert!(!result.state_declarations.contains_key("$items"));
    }

    #[test]
    fn duplicate_later_wins() {
        let result = parse_with_root(
            "root = Stack([])\nt = Text(\"one\")\nt = Text(\"two\")",
            "Stack",
        );
        assert_eq!(result.meta.statement_count, 2);
        let statement = &result.statements[result.statement_index["t"]];
        assert!(matches!(
            statement.expr.as_ref(),
            Expr::Call { name, args, .. } if name == "Text" && matches!(args[0], Expr::String(_))
        ));
    }

    #[test]
    fn fenced_opener_line_keeps_the_statement_name() {
        let result = parse_with_root("```root = Card([])\n```", "Stack");
        assert_eq!(result.entry.kind, EntryKind::Root);
        assert!(result.statement_index.contains_key("root"));

        let result = parse_with_root("```root=Card([])\n```", "Stack");
        assert_eq!(result.entry.kind, EntryKind::Root);
        assert!(result.statement_index.contains_key("root"));
    }

    #[test]
    fn empty_grouped_operand_keeps_the_statement() {
        for source in ["root = (", "root = ()"] {
            let result = parse_with_root(source, "Stack");
            assert_eq!(result.entry.kind, EntryKind::Root, "{source}");
            assert_eq!(
                result.statements[result.statement_index["root"]]
                    .expr
                    .as_ref(),
                &Expr::Null,
                "{source}"
            );
        }
    }

    #[test]
    fn shared_reference_dag_is_walked_once() {
        let mut source = String::from("root = Stack([a0])\n");
        for index in 0..30 {
            source.push_str(&format!(
                "a{index} = Card([a{next}, a{next}])\n",
                next = index + 1
            ));
        }
        source.push_str("a30 = Card([])");
        let result = parse_with_root(&source, "Stack");
        assert!(result.meta.unresolved.is_empty());
        assert!(result.meta.orphans.is_empty());
    }

    #[test]
    fn missing_operand_keeps_the_statement() {
        let result = parse_with_root("root = Stack([])\nx = 1 +", "Stack");
        let statement = &result.statements[result.statement_index["x"]];
        assert!(matches!(
            statement.expr.as_ref(),
            Expr::Binary {
                right,
                ..
            } if matches!(right.as_ref(), Expr::Null)
        ));
    }

    #[test]
    fn fallback_entry_finds_the_first_root_component_call() {
        let result = parse_with_root("a = Text(\"x\")\npage = Stack([a])", "Stack");
        assert_eq!(result.entry.kind, EntryKind::Fallback);
        assert_eq!(result.entry.statement_id.as_deref(), Some("page"));
        assert!(!result.meta.orphans.contains("page"));
    }

    #[test]
    fn missing_entry_reports_no_orphans() {
        let result = parse_with_root("title = Text(\"x\")", "Stack");
        assert_eq!(result.entry.kind, EntryKind::Missing);
        assert!(result.meta.orphans.is_empty());
    }

    #[test]
    fn detects_reference_cycles_as_unresolved() {
        let result = parse_with_root("root = Stack([a])\na = Card([b])\nb = Card([a])", "Stack");
        assert!(result.meta.unresolved.contains("a"));
    }

    #[test]
    fn collects_orphans() {
        let result = parse_with_root(
            "root = Stack([a])\na = Text(\"a\")\nold = Text(\"b\")",
            "Stack",
        );
        assert!(result.meta.orphans.contains("old"));
        assert!(!result.meta.orphans.contains("a"));
    }

    #[test]
    fn multiline_ternary_is_one_statement() {
        let result = parse_with_root(
            "root = $dark\n  ? darkPage\n  : lightPage\ndarkPage = Card([])\nlightPage = Card([])\n$dark = false",
            "Stack",
        );
        assert_eq!(result.meta.statement_count, 4);
        assert!(result.statement_index.contains_key("root"));
        assert!(matches!(
            result.statements[result.statement_index["root"]]
                .expr
                .as_ref(),
            Expr::Ternary { .. }
        ));
    }

    #[test]
    fn streaming_pending_does_not_replace_completed() {
        let result = parse_with_options(
            "root = Stack([])\nt = Text(\"old\")\nt = Text(\"new",
            &ParseOptions {
                root_component: Some("Stack".to_owned()),
                streaming: true,
            },
        );
        let t = &result.statements[result.statement_index["t"]];
        assert!(matches!(
            t.expr.as_ref(),
            Expr::Call { args, .. } if matches!(args.first(), Some(Expr::String(value)) if value == "old")
        ));
    }

    #[test]
    fn incomplete_flag_tracks_unclosed_input() {
        let result = parse_with_root("root = Stack([Text(\"a", "Stack");
        assert!(result.meta.incomplete);
        assert_eq!(result.entry.kind, EntryKind::Root);
    }

    #[test]
    fn inline_reserved_is_reported_in_value_positions_only() {
        let result = parse_with_root(
            "root = Stack([Query(\"t\", {}, null)])\nx = Query(\"t\", {}, null) == null",
            "Stack",
        );
        assert!(
            result
                .meta
                .errors
                .iter()
                .any(|error| error.code == OpenUiErrorCode::InlineReserved)
        );
        assert_eq!(
            result
                .meta
                .errors
                .iter()
                .filter(|error| error.code == OpenUiErrorCode::InlineReserved)
                .count(),
            1
        );
    }
}
