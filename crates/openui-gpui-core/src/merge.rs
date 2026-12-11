//! Statement-boundary-aware incremental edit merging.
//!
//! [`merge_statements`] prepares both texts with the parser's normal fence,
//! comment, and statement-boundary rules, then merges patch statements into
//! the current program by name:
//!
//! - a patch statement whose name already exists replaces it in place;
//! - a new name is appended at the end;
//! - names absent from the patch are kept;
//! - the last definition of a duplicate name wins;
//! - a top-level `name = null` patch statement deletes that statement,
//!   including state declarations;
//! - after merging, when a `root` statement exists, value statements that
//!   `root` cannot reach are removed. Reachability matches the parser's
//!   orphan analysis: references in query, mutation, and state-default
//!   arguments are followed, and state, query, and mutation statements are
//!   always kept. With no `root` statement, nothing is garbage-collected.
//!
//! A patch statement left incomplete by the end of the patch (an unclosed
//! string or bracket) is skipped, so a half-written edit cannot replace a
//! complete statement.

use std::collections::BTreeSet;

use indexmap::IndexMap;

use crate::parse::{ParseResult, StatementSpan, parse};
use crate::types::{Expr, StatementKind};

/// The outcome of merging a patch into a program.
#[derive(Clone, Debug)]
pub struct MergeResult {
    /// The merged program text: kept statements first, new names appended,
    /// joined by a single `\n`.
    pub text: String,
    /// Statement names read from [`MergeResult::text`]: every line that starts
    /// with `name =` at column 0, in textual order, including `$` names.
    pub statements: Vec<String>,
    /// The merged text parsed as a fresh program.
    ///
    /// Parsed without a library root component, so
    /// [`ParseResult::entry`](crate::parse::ParseResult::entry) only selects
    /// the `root` statement; hosts that need the library fallback entry can
    /// re-parse [`MergeResult::text`] with their own
    /// [`ParseOptions`](crate::parse::ParseOptions).
    pub program: ParseResult,
}

/// Merges a patch program into the current program by statement name.
///
/// Both inputs are prepared exactly as the batch parser prepares them, so
/// Markdown fences and comments are handled and statement boundaries include
/// multi-line ternaries. When `patch` is prose plus an `openui` fenced block,
/// only the fenced program is merged.
///
/// Returns the merged text, the statement names read from that text, and the
/// merged text parsed as a program. This function does not evaluate anything:
/// state defaults, reachability metadata, and errors come from the parser.
pub fn merge_statements(current: &str, patch: &str) -> MergeResult {
    let old = parse(current);
    let updates = parse(patch);

    let mut order: Vec<String> = Vec::new();
    let mut merged: IndexMap<String, MergedStatement> = IndexMap::new();

    for span in &old.spans {
        let Some(statement) = merged_statement(span) else {
            continue;
        };
        if !merged.contains_key(span.name.as_str()) {
            order.push(span.name.clone());
        }
        merged.insert(span.name.clone(), statement);
    }

    for span in &updates.spans {
        // A patch cut off mid-statement is not merged (spec §7; Native
        // deviation: lang-core merges it as written).
        if span.needs_closing {
            continue;
        }
        let Some(statement) = merged_statement(span) else {
            continue;
        };
        // `name = null` in a patch deletes the statement. Inside a single
        // program, `name = null` is an ordinary binding (spec §7.1 step 3).
        if matches!(statement.expr.as_ref(), Expr::Null) {
            merged.shift_remove(span.name.as_str());
            order.retain(|name| name != &span.name);
            continue;
        }
        if !merged.contains_key(span.name.as_str()) {
            order.push(span.name.clone());
        }
        merged.insert(span.name.clone(), statement);
    }

    if let Some(reached) = reachable_from_root(&merged) {
        order.retain(|name| {
            reached.contains(name)
                || merged
                    .get(name.as_str())
                    .is_some_and(|statement| statement.kind != StatementKind::Value)
        });
    }

    let text = order
        .iter()
        .filter_map(|name| merged.get(name.as_str()))
        .map(|statement| statement.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    let statements = statement_names(&text);
    let program = parse(&text);

    MergeResult {
        text,
        statements,
        program,
    }
}

/// One physical statement kept during the merge.
struct MergedStatement {
    /// The statement text exactly as it appeared in its prepared source.
    text: String,
    /// The parsed right-hand expression.
    expr: std::sync::Arc<Expr>,
    /// The classified statement kind.
    kind: StatementKind,
}

/// Re-parses one prepared statement span to recover its expression and kind.
///
/// Spans already carry the exact source text, so this only runs the normal
/// statement parser over a single statement. A span that yields no statement
/// is skipped rather than merged with a guessed expression.
fn merged_statement(span: &StatementSpan) -> Option<MergedStatement> {
    let parsed = parse(&span.text);
    let statement = parsed.statements.first()?;
    Some(MergedStatement {
        text: span.text.trim_end().to_owned(),
        expr: statement.expr.clone(),
        kind: statement.kind,
    })
}

/// Returns the statement names in `text`, in textual order.
///
/// A name counts when a line starts with `name =` at column 0 (plus optional
/// spaces before the `=`), matching the fixture README's `statements` rule.
/// `==` does not start a statement.
fn statement_names(text: &str) -> Vec<String> {
    text.lines().filter_map(statement_name).collect()
}

/// Returns the name introduced by one line, when the line starts a statement.
fn statement_name(line: &str) -> Option<String> {
    // Column 0 only: a continuation line never starts a new statement.
    if line.chars().next().is_some_and(char::is_whitespace) {
        return None;
    }
    if !crate::source::starts_statement(line) {
        return None;
    }
    let equals = line.find('=')?;
    let name = line[..equals].trim_end();
    if name.is_empty() {
        return None;
    }
    Some(name.to_owned())
}

/// Walks references from `root` and from every non-value statement.
///
/// Mirrors the parser's orphan-analysis reachability: `root` reaches the
/// statements it references (transitively), and query, mutation, and state
/// statements are evaluated regardless of the entry, so the statements their
/// arguments reference are reachable too.
fn reachable_from_root(merged: &IndexMap<String, MergedStatement>) -> Option<BTreeSet<String>> {
    let root = merged.get("root")?;
    let mut reached = BTreeSet::new();
    reached.insert("root".to_owned());
    let mut stack = BTreeSet::new();
    stack.insert("root".to_owned());
    let mut scopes: Vec<BTreeSet<String>> = vec![BTreeSet::new()];

    mark_references(&root.expr, merged, &mut reached, &mut stack, &mut scopes);
    stack.remove("root");

    for statement in merged.values() {
        if statement.kind != StatementKind::Value {
            mark_references(
                &statement.expr,
                merged,
                &mut reached,
                &mut stack,
                &mut scopes,
            );
        }
    }

    Some(reached)
}

/// Marks every statement reference in `expression` as reachable, recursively.
fn mark_references(
    expression: &Expr,
    merged: &IndexMap<String, MergedStatement>,
    reached: &mut BTreeSet<String>,
    stack: &mut BTreeSet<String>,
    scopes: &mut Vec<BTreeSet<String>>,
) {
    match expression {
        Expr::Reference(name) => {
            if scopes.iter().any(|scope| scope.contains(name)) || stack.contains(name) {
                return;
            }
            let Some(statement) = merged.get(name.as_str()) else {
                return;
            };
            reached.insert(name.clone());
            stack.insert(name.clone());
            mark_references(&statement.expr, merged, reached, stack, scopes);
            stack.remove(name.as_str());
        }
        Expr::Array(values) => {
            for value in values {
                mark_references(value, merged, reached, stack, scopes);
            }
        }
        Expr::Object(entries) => {
            for value in entries.values() {
                mark_references(value, merged, reached, stack, scopes);
            }
        }
        Expr::Call { name, args, .. } => {
            if name == "Each" && args.len() >= 3 {
                let variable = match &args[1] {
                    Expr::Reference(name) => Some(name.clone()),
                    Expr::String(name) => Some(name.clone()),
                    _ => None,
                };
                mark_references(&args[0], merged, reached, stack, scopes);
                let mut scope = BTreeSet::new();
                if let Some(variable) = variable {
                    scope.insert(variable);
                }
                scopes.push(scope);
                mark_references(&args[2], merged, reached, stack, scopes);
                scopes.pop();
            } else {
                for argument in args {
                    mark_references(argument, merged, reached, stack, scopes);
                }
            }
        }
        Expr::Binary { left, right, .. } => {
            mark_references(left, merged, reached, stack, scopes);
            mark_references(right, merged, reached, stack, scopes);
        }
        Expr::Unary { operand, .. } => {
            mark_references(operand, merged, reached, stack, scopes);
        }
        Expr::Ternary {
            condition,
            then_branch,
            else_branch,
        } => {
            mark_references(condition, merged, reached, stack, scopes);
            mark_references(then_branch, merged, reached, stack, scopes);
            mark_references(else_branch, merged, reached, stack, scopes);
        }
        Expr::Member { object, .. } => {
            mark_references(object, merged, reached, stack, scopes);
        }
        Expr::Index { object, index } => {
            mark_references(object, merged, reached, stack, scopes);
            mark_references(index, merged, reached, stack, scopes);
        }
        Expr::Assign { value, .. } => {
            mark_references(value, merged, reached, stack, scopes);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_in_place_and_appends_new_names() {
        let result = merge_statements(
            "root = Stack([a, b])\na = Text(\"A\")\nb = Text(\"B\")",
            "root = Stack([a, b, c])\na = Text(\"A2\")\nc = Text(\"C\")",
        );
        assert_eq!(result.statements, ["root", "a", "b", "c"]);
        assert_eq!(
            result.text,
            "root = Stack([a, b, c])\na = Text(\"A2\")\nb = Text(\"B\")\nc = Text(\"C\")"
        );
    }

    #[test]
    fn null_deletes_and_unreachable_values_are_collected() {
        let result = merge_statements(
            "root = Stack([a, b, c])\n$x = 1\na = Text(\"A\")\nb = Text(\"B\")\nc = Text(\"C\")",
            "root = Stack([a])\nb = null",
        );
        assert_eq!(result.statements, ["root", "$x", "a"]);
        assert!(!result.text.contains("b ="));
        assert!(!result.text.contains("c ="));
    }

    #[test]
    fn no_root_means_no_garbage_collection() {
        let result = merge_statements(
            "page = Stack([a])\na = Text(\"A\")\nx = Text(\"X\")",
            "x = Text(\"X2\")",
        );
        assert_eq!(result.statements, ["page", "a", "x"]);
        assert_eq!(result.program.meta.orphans, BTreeSet::new());
    }

    #[test]
    fn incomplete_patch_statement_is_skipped() {
        let result = merge_statements("root = Stack([a])\na = Text(\"A\")", "a = Text(\"A2");
        assert_eq!(result.text, "root = Stack([a])\na = Text(\"A\")");
    }

    #[test]
    fn multiline_ternary_patch_is_one_statement() {
        let result = merge_statements(
            "root = Stack([])\na = Text(\"A\")\nb = Text(\"B\")",
            "root = $dark\n  ? a\n  : b",
        );
        assert_eq!(result.statements, ["root", "a", "b"]);
        assert!(result.text.contains('?'));
        assert!(!result.text.contains("\n? "));
    }

    #[test]
    fn query_and_mutation_statements_survive_gc_and_keep_their_refs() {
        let result = merge_statements(
            "root = Stack([a])\na = Text(\"A\")\nq = Query(\"list\", { seed: b }, null)\nm = Mutation(\"save\", { seed: b })\nb = Text(\"B\")\nc = Text(\"C\")",
            "root = Stack([])",
        );
        assert!(result.statements.iter().any(|name| name == "q"));
        assert!(result.statements.iter().any(|name| name == "m"));
        assert!(result.statements.iter().any(|name| name == "b"));
        assert!(!result.statements.iter().any(|name| name == "c"));
    }

    #[test]
    fn deleting_an_unknown_statement_does_nothing() {
        let result = merge_statements("root = Stack([])", "ghost = null");
        assert_eq!(result.text, "root = Stack([])");
        assert_eq!(result.statements, ["root"]);
    }

    #[test]
    fn fenced_prose_patch_merges_only_the_fence() {
        let result = merge_statements(
            "root = Stack([a])\na = Text(\"A\")",
            "Sure, here you go:\n```openui\na = Text(\"A2\")\n```\nEnjoy!",
        );
        assert_eq!(result.text, "root = Stack([a])\na = Text(\"A2\")");
    }
}
