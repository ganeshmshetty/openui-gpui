//! Rendered tree serialization back to OpenUI source text.
//!
//! [`serialize_tree`] writes the entry component first (named after the
//! root's statement id, or `root`), registers every other named component as
//! its own statement with children before parents, then appends host state
//! declarations. Named elements are reused through their
//! [`ElementNode::statement_id`]; elements without one render inline.
//!
//! Props follow the library schema's positional order. A missing required
//! position becomes `null`; a missing optional position becomes `null` only
//! when a later provided prop needs it as a placeholder; trailing optional
//! `null` arguments are trimmed.
//!
//! Values are written as OpenUI source: strings use JSON escaping, numbers use
//! JavaScript formatting, objects prefer unquoted identifier keys, bindings
//! become `$target`, action plans become `@Name(...)` for one step and
//! `Action([...])` for several, and expressions are written with grouping
//! parentheses wherever re-parsing would otherwise change the tree.

use std::collections::BTreeSet;

use crate::js;
use crate::library::Library;
use crate::ordered::OrderedJson;
use crate::types::{ActionPlan, ActionStep, BinaryOp, ElementNode, Expr, UnaryOp, Value};

/// Serializes a rendered component tree back to OpenUI source text.
///
/// The entry statement comes first and is named after
/// [`ElementNode::statement_id`] when present, otherwise `root`. Every other
/// element carrying a statement id becomes a separate statement, in
/// depth-first child-before-parent order. Host state is emitted last as
/// `$name = value` lines; entries whose value is an unevaluated `Query(...)` or
/// `Mutation(...)` call are skipped because those statements do not round-trip.
///
/// Names already carrying the `$` prefix are used as written.
pub fn serialize_tree(root: &ElementNode, library: &Library, state: &[(String, Value)]) -> String {
    let mut collector = StatementCollector::default();
    let root_expr = serialize_element_expr(root, library, &mut collector);
    let root_id = root.statement_id.as_deref().unwrap_or("root").to_owned();

    // Serialize state first so any named elements it reaches are registered
    // before we copy the collected statement list.
    let mut state_lines = Vec::new();
    for (name, value) in state {
        if is_query_or_mutation(value) {
            continue;
        }
        let name = if name.starts_with('$') {
            name.clone()
        } else {
            format!("${name}")
        };
        state_lines.push(format!(
            "{name} = {}",
            serialize_value_with(value, library, &mut collector)
        ));
    }

    let mut lines = Vec::with_capacity(2 + collector.statements.len() + state_lines.len());
    lines.push(format!("{root_id} = {root_expr}"));
    for statement in &collector.statements {
        if statement.id == root_id {
            continue;
        }
        lines.push(statement.text.clone());
    }
    lines.extend(state_lines);
    lines.join("\n")
}

/// Serializes one value as OpenUI source text.
///
/// Elements are always rendered inline here, because this entry point has no
/// statement table to reference. Use [`serialize_tree`] to emit named
/// component statements.
pub fn serialize_value(value: &Value, library: &Library) -> String {
    let mut collector = StatementCollector {
        inline_all: true,
        ..StatementCollector::default()
    };
    serialize_value_with(value, library, &mut collector)
}

/// A statement collected from a named element, in registration order.
struct CollectedStatement {
    id: String,
    text: String,
}

/// Tracks named elements so each gets exactly one statement.
#[derive(Default)]
struct StatementCollector {
    statements: Vec<CollectedStatement>,
    registered: BTreeSet<String>,
    in_progress: BTreeSet<String>,
    /// When set, named elements render inline instead of registering.
    inline_all: bool,
}

impl StatementCollector {
    fn contains(&self, id: &str) -> bool {
        self.registered.contains(id)
    }

    fn register(&mut self, id: &str, text: String) {
        if self.registered.insert(id.to_owned()) {
            self.statements.push(CollectedStatement {
                id: id.to_owned(),
                text,
            });
        }
    }
}

/// Serializes a value with access to the statement collector.
fn serialize_value_with(
    value: &Value,
    library: &Library,
    collector: &mut StatementCollector,
) -> String {
    match value {
        Value::Undefined | Value::Null => "null".to_owned(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => js::number_to_string(*value),
        Value::String(value) => json_string(value),
        Value::Array(values) => {
            let items = values
                .iter()
                .map(|item| serialize_value_with(item, library, collector))
                .collect::<Vec<_>>();
            format!("[{}]", items.join(", "))
        }
        Value::Object(object) => {
            let entries = object
                .iter()
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        object_key(key),
                        serialize_value_with(value, library, collector)
                    )
                })
                .collect::<Vec<_>>();
            format!("{{{}}}", entries.join(", "))
        }
        Value::Element(element) => serialize_element_value(element, library, collector),
        Value::Plan(plan) => serialize_plan(plan, library, collector),
        Value::Binding(binding) => binding.target.to_string(),
        Value::Expression(expression) => serialize_expression(expression, library, collector),
    }
}

/// Serializes an element as a reference when it has a reusable statement id,
/// otherwise inline.
fn serialize_element_value(
    element: &ElementNode,
    library: &Library,
    collector: &mut StatementCollector,
) -> String {
    let Some(id) = element
        .statement_id
        .as_deref()
        .filter(|_| !collector.inline_all)
    else {
        return serialize_element_expr(element, library, collector);
    };
    if collector.contains(id) {
        return id.to_owned();
    }
    // A cycle or shared node: return the reference and let a later visit
    // define it. Evaluation normally prevents cycles; this only guards the
    // serializer from recursing forever on a hand-built tree.
    if !collector.in_progress.insert(id.to_owned()) {
        return id.to_owned();
    }
    let expression = serialize_element_expr(element, library, collector);
    collector.in_progress.remove(id);
    collector.register(id, format!("{id} = {expression}"));
    id.to_owned()
}

/// Serializes one component call, with props in schema positional order.
fn serialize_element_expr(
    element: &ElementNode,
    library: &Library,
    collector: &mut StatementCollector,
) -> String {
    let arguments = match library.props(&element.type_name) {
        Some(params) => {
            let mut arguments: Vec<String> = params
                .iter()
                .map(|param| match element.props.get(&param.name) {
                    Some(value) => serialize_value_with(value, library, collector),
                    None => "null".to_owned(),
                })
                .collect();
            // Required positions hold their null. Optional trailing positions
            // are trimmed; a null before a later provided prop stays.
            while arguments.last().is_some_and(|last| last == "null") {
                let index = arguments.len() - 1;
                match params.get(index) {
                    Some(param) if param.is_optional() => {
                        arguments.pop();
                    }
                    _ => break,
                }
            }
            arguments
        }
        // Unknown component: fall back to the element's own prop order.
        None => element
            .props
            .values()
            .map(|value| serialize_value_with(value, library, collector))
            .collect(),
    };
    format!("{}({})", element.type_name, arguments.join(", "))
}

/// Serializes a plan as one action call, or `Action([...])` for several steps.
fn serialize_plan(
    plan: &ActionPlan,
    library: &Library,
    collector: &mut StatementCollector,
) -> String {
    if plan.steps.len() == 1 {
        return serialize_action_step(&plan.steps[0], library, collector);
    }
    let steps = plan
        .steps
        .iter()
        .map(|step| serialize_action_step(step, library, collector))
        .collect::<Vec<_>>();
    format!("Action([{}])", steps.join(", "))
}

/// Serializes one action step as an `@Name(...)` call.
fn serialize_action_step(
    step: &ActionStep,
    library: &Library,
    collector: &mut StatementCollector,
) -> String {
    match step {
        ActionStep::Run { statement_id, .. } => format!("@Run({statement_id})"),
        ActionStep::ContinueConversation { message, context } => match context {
            Some(context) => format!(
                "@ToAssistant({}, {})",
                serialize_value_with(message, library, collector),
                serialize_value_with(context, library, collector)
            ),
            None => format!(
                "@ToAssistant({})",
                serialize_value_with(message, library, collector)
            ),
        },
        ActionStep::OpenUrl { url } => format!("@OpenUrl({})", json_string(url)),
        ActionStep::Set { target, value } => {
            format!(
                "@Set({target}, {})",
                serialize_expression(value, library, collector)
            )
        }
        ActionStep::Reset { targets } => {
            let targets = targets
                .iter()
                .map(|target| target.to_string())
                .collect::<Vec<_>>();
            format!("@Reset({})", targets.join(", "))
        }
        ActionStep::CustomAction { name, params } => {
            let arguments = params
                .values()
                .map(|value| serialize_value_with(value, library, collector))
                .collect::<Vec<_>>();
            format!("@{name}({})", arguments.join(", "))
        }
    }
}

/// Serializes an unevaluated expression with the parser's precedence rules.
fn serialize_expression(
    expression: &Expr,
    library: &Library,
    collector: &mut StatementCollector,
) -> String {
    match expression {
        Expr::String(value) => json_string(value),
        Expr::Number(value) => js::number_to_string(*value),
        Expr::Bool(value) => value.to_string(),
        Expr::Null => "null".to_owned(),
        Expr::Array(values) => {
            let items = values
                .iter()
                .map(|value| serialize_expression(value, library, collector))
                .collect::<Vec<_>>();
            format!("[{}]", items.join(", "))
        }
        Expr::Object(entries) => {
            let entries = entries
                .iter()
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        object_key(key),
                        serialize_expression(value, library, collector)
                    )
                })
                .collect::<Vec<_>>();
            format!("{{{}}}", entries.join(", "))
        }
        Expr::Reference(name) => name.clone(),
        Expr::StateRef(name) => name.clone(),
        Expr::Placeholder(name) => name.clone(),
        Expr::Call {
            name,
            args,
            prefixed,
            ..
        } => {
            let arguments = args
                .iter()
                .map(|value| serialize_expression(value, library, collector))
                .collect::<Vec<_>>();
            let prefix = if *prefixed { "@" } else { "" };
            format!("{prefix}{name}({})", arguments.join(", "))
        }
        Expr::Binary { op, left, right } => {
            let precedence = binary_precedence(*op);
            format!(
                "{} {} {}",
                operand(left, precedence, library, collector),
                op.as_str(),
                operand(right, precedence + 1, library, collector)
            )
        }
        Expr::Unary { op, operand: inner } => {
            format!(
                "{}{}",
                unary_prefix(*op),
                operand(inner, 8, library, collector)
            )
        }
        Expr::Ternary {
            condition,
            then_branch,
            else_branch,
        } => format!(
            "{} ? {} : {}",
            operand(condition, 2, library, collector),
            operand(then_branch, 2, library, collector),
            operand(else_branch, 2, library, collector)
        ),
        Expr::Member { object, field } => {
            format!("{}.{field}", operand(object, 9, library, collector))
        }
        Expr::Index { object, index } => {
            format!(
                "{}[{}]",
                operand(object, 9, library, collector),
                serialize_expression(index, library, collector)
            )
        }
        Expr::Assign { target, value } => {
            format!(
                "{target} = {}",
                serialize_expression(value, library, collector)
            )
        }
        // A captured `@Each` item already holds an evaluated value.
        Expr::Cached(value) => serialize_value_with(value, library, collector),
    }
}

/// Writes `expression` parenthesized when it binds looser than `minimum`.
fn operand(
    expression: &Expr,
    minimum: u8,
    library: &Library,
    collector: &mut StatementCollector,
) -> String {
    let inner = serialize_expression(expression, library, collector);
    if expression_precedence(expression) < minimum {
        format!("({inner})")
    } else {
        inner
    }
}

/// Pratt binding power of an expression, as `syntax.rs` assigns it.
fn expression_precedence(expression: &Expr) -> u8 {
    match expression {
        // Assignment consumes the rest of its expression, so it must be
        // parenthesized whenever it is nested in a stronger context.
        Expr::Assign { .. } => 0,
        Expr::Ternary { .. } => 1,
        Expr::Binary { op, .. } => binary_precedence(*op),
        Expr::Unary { .. } => 8,
        _ => 10,
    }
}

fn binary_precedence(op: BinaryOp) -> u8 {
    match op {
        BinaryOp::Or => 2,
        BinaryOp::And => 3,
        BinaryOp::Equal | BinaryOp::NotEqual => 4,
        BinaryOp::Greater | BinaryOp::Less | BinaryOp::GreaterEqual | BinaryOp::LessEqual => 5,
        BinaryOp::Add | BinaryOp::Subtract => 6,
        BinaryOp::Multiply | BinaryOp::Divide | BinaryOp::Modulo => 7,
    }
}

fn unary_prefix(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Not => "!",
        UnaryOp::Negate => "-",
    }
}

/// Writes an object key unquoted when it is a valid OpenUI identifier.
///
/// `$` keys stay quoted: the grammar drops a leading `$` from a bare key, so
/// quoting is what preserves the key on the way back in.
fn object_key(key: &str) -> String {
    if crate::library::is_identifier(key) {
        key.to_owned()
    } else {
        json_string(key)
    }
}

/// Writes a JSON string literal.
fn json_string(value: &str) -> String {
    OrderedJson::String(value.to_owned()).to_json_string()
}

/// Whether a state value is a `Query` or `Mutation` statement, which does not
/// round-trip as a state declaration.
fn is_query_or_mutation(value: &Value) -> bool {
    matches!(
        value,
        Value::Expression(expression)
            if matches!(
                expression.as_ref(),
                Expr::Call {
                    name,
                    prefixed: false,
                    ..
                } if name == "Query" || name == "Mutation"
            )
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use indexmap::IndexMap;

    use super::*;
    use crate::parse::parse;
    use crate::types::{Binding, PropMap, StatementId};

    const FIXTURE_LIBRARY: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/1.0/library.json"
    ));

    fn fixture() -> Library {
        Library::from_json(FIXTURE_LIBRARY).expect("fixture library loads")
    }

    fn element(
        type_name: &str,
        props: Vec<(&str, Value)>,
        statement_id: Option<&str>,
    ) -> ElementNode {
        let mut map = PropMap::new();
        for (key, value) in props {
            map.insert(key.to_owned(), value);
        }
        ElementNode {
            statement_id: statement_id.map(StatementId::from),
            component_id: None,
            type_name: type_name.into(),
            props: map,
            partial: false,
            has_dynamic_props: false,
        }
    }

    fn reference(name: &str) -> Expr {
        Expr::Reference(name.to_owned())
    }

    fn state(name: &str) -> Expr {
        Expr::StateRef(name.to_owned())
    }

    fn expression_value(expression: Expr) -> Value {
        Value::Expression(Arc::new(expression))
    }

    #[test]
    fn props_are_positional_and_trailing_optional_nulls_trim() {
        let library = fixture();
        let stack = element(
            "Stack",
            vec![
                (
                    "children",
                    Value::array(vec![Value::Element(Arc::new(element(
                        "Text",
                        vec![("text", Value::string("A"))],
                        None,
                    )))]),
                ),
                ("direction", Value::string("column")),
            ],
            None,
        );
        assert_eq!(
            serialize_value(&Value::Element(Arc::new(stack)), &library),
            "Stack([Text(\"A\")], \"column\")"
        );

        let metric = element("Metric", vec![("label", Value::string("L"))], None);
        assert_eq!(
            serialize_value(&Value::Element(Arc::new(metric)), &library),
            "Metric(\"L\", null)"
        );

        let card = element("Card", vec![("title", Value::string("T"))], None);
        assert_eq!(
            serialize_value(&Value::Element(Arc::new(card)), &library),
            "Card(\"T\")"
        );
    }

    #[test]
    fn skipped_optional_positions_get_null_placeholders() {
        let library = fixture();
        let plan = ActionPlan {
            steps: vec![ActionStep::CustomAction {
                name: "CopyToClipboard".into(),
                params: IndexMap::from([("text".to_owned(), Value::string("link"))]),
            }],
        };
        let button = element(
            "Button",
            vec![
                ("label", Value::string("Share")),
                ("share", Value::Plan(Arc::new(plan))),
            ],
            None,
        );
        assert_eq!(
            serialize_value(&Value::Element(Arc::new(button)), &library),
            "Button(\"Share\", null, null, @CopyToClipboard(\"link\"))"
        );
    }

    #[test]
    fn values_cover_bindings_objects_and_numbers() {
        let library = fixture();
        let binding = Value::Binding(Arc::new(Binding {
            target: "$query".into(),
            expression: Arc::new(state("$query")),
        }));
        assert_eq!(serialize_value(&binding, &library), "$query");

        let object = Value::object(IndexMap::from([
            ("valid".to_owned(), Value::Number(1.5)),
            ("not valid".to_owned(), Value::Bool(true)),
            ("$key".to_owned(), Value::Number(2.0)),
        ]));
        assert_eq!(
            serialize_value(&object, &library),
            "{valid: 1.5, \"not valid\": true, \"$key\": 2}"
        );
        assert_eq!(
            serialize_value(&Value::string("a \"quote\""), &library),
            "\"a \\\"quote\\\"\""
        );
    }

    #[test]
    fn actions_render_one_step_inline_and_several_with_action() {
        let library = fixture();
        let set = ActionStep::Set {
            target: "$n".into(),
            value: Arc::new(Expr::Binary {
                op: BinaryOp::Add,
                left: Box::new(state("$n")),
                right: Box::new(Expr::Number(1.0)),
            }),
        };
        let single = Value::Plan(Arc::new(ActionPlan {
            steps: vec![set.clone()],
        }));
        assert_eq!(serialize_value(&single, &library), "@Set($n, $n + 1)");

        let several = Value::Plan(Arc::new(ActionPlan {
            steps: vec![
                set,
                ActionStep::ContinueConversation {
                    message: Value::string("done"),
                    context: None,
                },
                ActionStep::Run {
                    statement_id: "save".into(),
                    ref_type: crate::types::RunRefType::Mutation,
                },
            ],
        }));
        assert_eq!(
            serialize_value(&several, &library),
            "Action([@Set($n, $n + 1), @ToAssistant(\"done\"), @Run(save)])"
        );
    }

    #[test]
    fn expressions_add_parentheses_when_grouping_changes() {
        let subtract = |left: Expr, right: Expr| Expr::Binary {
            op: BinaryOp::Subtract,
            left: Box::new(left),
            right: Box::new(right),
        };
        let add = |left: Expr, right: Expr| Expr::Binary {
            op: BinaryOp::Add,
            left: Box::new(left),
            right: Box::new(right),
        };
        let library = fixture();

        assert_eq!(
            serialize_value(
                &expression_value(subtract(
                    reference("a"),
                    subtract(reference("b"), reference("c"))
                )),
                &library
            ),
            "a - (b - c)"
        );
        assert_eq!(
            serialize_value(
                &expression_value(Expr::Unary {
                    op: UnaryOp::Negate,
                    operand: Box::new(add(reference("a"), reference("b"))),
                }),
                &library
            ),
            "-(a + b)"
        );
        assert_eq!(
            serialize_value(
                &expression_value(Expr::Binary {
                    op: BinaryOp::Multiply,
                    left: Box::new(add(reference("a"), reference("b"))),
                    right: Box::new(reference("c")),
                }),
                &library
            ),
            "(a + b) * c"
        );
        assert_eq!(
            serialize_value(
                &expression_value(Expr::Ternary {
                    condition: Box::new(reference("a")),
                    then_branch: Box::new(reference("b")),
                    else_branch: Box::new(Expr::Ternary {
                        condition: Box::new(reference("c")),
                        then_branch: Box::new(reference("d")),
                        else_branch: Box::new(reference("e")),
                    }),
                }),
                &library
            ),
            "a ? b : (c ? d : e)"
        );
    }

    #[test]
    fn named_children_are_statements_before_their_parent() {
        let library = fixture();
        let header = element(
            "Text",
            vec![
                ("text", Value::string("Title")),
                ("variant", Value::string("heading")),
            ],
            Some("header"),
        );
        let root = element(
            "Stack",
            vec![(
                "children",
                Value::array(vec![Value::Element(Arc::new(header))]),
            )],
            Some("root"),
        );
        assert_eq!(
            serialize_tree(&root, &library, &[]),
            "root = Stack([header])\nheader = Text(\"Title\", \"heading\")"
        );
    }

    #[test]
    fn state_declarations_follow_components_and_skip_query_statements() {
        let library = fixture();
        let root = element(
            "Stack",
            vec![("children", Value::array(Vec::new()))],
            Some("root"),
        );
        let query = expression_value(Expr::Call {
            name: "Query".to_owned(),
            args: Vec::new(),
            prefixed: false,
            component_id: None,
        });
        let state_values = vec![
            ("$x".to_owned(), Value::Number(1.0)),
            ("count".to_owned(), Value::Number(2.0)),
            ("$items".to_owned(), query),
        ];
        assert_eq!(
            serialize_tree(&root, &library, &state_values),
            "root = Stack([])\n$x = 1\n$count = 2"
        );
    }

    #[test]
    fn roundtrip_restores_the_canonical_root() {
        let library = fixture();
        let header = element(
            "Text",
            vec![
                ("text", Value::string("Title")),
                ("variant", Value::string("heading")),
            ],
            Some("header"),
        );
        let body = element(
            "Text",
            vec![
                ("text", Value::string("Body")),
                ("variant", Value::string("body")),
            ],
            None,
        );
        let tag = element(
            "Tag",
            vec![
                ("text", Value::string("new")),
                ("color", Value::string("green")),
            ],
            None,
        );
        let card = element(
            "Card",
            vec![
                ("title", Value::string("Details")),
                (
                    "children",
                    Value::array(vec![
                        Value::Element(Arc::new(body)),
                        Value::Element(Arc::new(tag)),
                    ]),
                ),
            ],
            None,
        );
        let root = element(
            "Stack",
            vec![
                (
                    "children",
                    Value::array(vec![
                        Value::Element(Arc::new(header)),
                        Value::Element(Arc::new(card)),
                    ]),
                ),
                ("direction", Value::string("column")),
            ],
            Some("root"),
        );

        let serialized = serialize_tree(&root, &library, &[]);
        assert_eq!(
            serialized,
            "root = Stack([header, Card(\"Details\", [Text(\"Body\", \"body\"), Tag(\"new\", \"green\")])], \"column\")\nheader = Text(\"Title\", \"heading\")"
        );
        assert_eq!(materialize_root(&serialized, &library), root);
    }

    #[test]
    fn grammar_010_input_roundtrips_without_an_evaluator() {
        let library = fixture();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/1.0/grammar/010-roundtrip-tree/input.oui"
        );
        let input = std::fs::read_to_string(path).expect("grammar/010 input");
        let tree = materialize_root(&input, &library);
        let serialized = serialize_tree(&tree, &library, &[]);
        let reparsed = materialize_root(&serialized, &library);
        assert_eq!(reparsed, tree);
    }

    /// Test-only literal evaluator: turns a program of literal component calls
    /// and references into the rendered tree the serializer consumes.
    fn materialize_root(text: &str, library: &Library) -> ElementNode {
        let parsed = parse(text);
        assert!(
            parsed.meta.errors.is_empty(),
            "parse errors: {:?}",
            parsed.meta.errors
        );
        let symbols: IndexMap<String, Arc<Expr>> = parsed
            .statements
            .iter()
            .map(|statement| (statement.id.to_string(), statement.expr.clone()))
            .collect();
        let root = symbols.get("root").expect("root statement");
        materialize_expr(root, &symbols, library, Some("root"))
    }

    fn materialize_expr(
        expression: &Expr,
        symbols: &IndexMap<String, Arc<Expr>>,
        library: &Library,
        statement_id: Option<&str>,
    ) -> ElementNode {
        match expression {
            Expr::Reference(name) => {
                let target = symbols.get(name).expect("reference target");
                materialize_expr(target, symbols, library, Some(name))
            }
            Expr::Call {
                name,
                args,
                prefixed: false,
                ..
            } => {
                let mut props = PropMap::new();
                if let Some(params) = library.props(name) {
                    for (param, argument) in params.iter().zip(args) {
                        if matches!(argument, Expr::Null) {
                            continue;
                        }
                        props.insert(
                            param.name.clone(),
                            materialize_value(argument, symbols, library),
                        );
                    }
                }
                ElementNode {
                    statement_id: statement_id.map(StatementId::from),
                    component_id: None,
                    type_name: name.as_str().into(),
                    props,
                    partial: false,
                    has_dynamic_props: false,
                }
            }
            _ => panic!("unsupported test expression"),
        }
    }

    fn materialize_value(
        expression: &Expr,
        symbols: &IndexMap<String, Arc<Expr>>,
        library: &Library,
    ) -> Value {
        match expression {
            Expr::Array(items) => Value::array(
                items
                    .iter()
                    .map(|item| materialize_value(item, symbols, library))
                    .collect(),
            ),
            Expr::Object(entries) => {
                let mut map = IndexMap::new();
                for (key, value) in entries {
                    map.insert(key.clone(), materialize_value(value, symbols, library));
                }
                Value::object(map)
            }
            Expr::Call {
                prefixed: false, ..
            } => Value::Element(Arc::new(materialize_expr(
                expression, symbols, library, None,
            ))),
            Expr::Reference(name) => {
                let target = symbols.get(name).expect("reference target");
                Value::Element(Arc::new(materialize_expr(
                    target,
                    symbols,
                    library,
                    Some(name),
                )))
            }
            _ => expression.literal_value().expect("literal value"),
        }
    }
}
