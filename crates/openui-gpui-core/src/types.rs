//! Shared AST and value types.
//!
//! The value model follows JavaScript's observable semantics that OpenUI
//! exposes: a distinct `undefined`, immutable container identity, own-property
//! reads only, and structural equality for Rust `PartialEq`. Language `==`
//! identity rules live in [`crate::js::loose_equals`].

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use indexmap::IndexMap;

use crate::ordered::OrderedJson;

/// Name of a statement, exactly as written (`root`, `header`, `$tab`).
pub type StatementId = Arc<str>;

/// An ordered property map on a rendered element.
pub type PropMap = IndexMap<String, Value>;

/// A shared, ordered array of values.
pub type ArrayRef = Arc<Vec<Value>>;

/// A shared, ordered object of values.
pub type ObjectRef = Arc<IndexMap<String, Value>>;

/// A value at the evaluation boundary.
///
/// `Undefined` is distinct from `Null`: it is what a missing member read
/// produces, and object keys holding it are dropped when converting to JSON.
/// `Array`, `Object`, `Element`, `Plan`, and `Binding` carry JavaScript
/// reference identity through `Arc`; `Expression` keeps an unevaluated AST
/// node in place, as `lang-core` does.
#[derive(Clone, Debug)]
pub enum Value {
    /// JavaScript `undefined`.
    Undefined,
    /// JSON `null`.
    Null,
    /// A boolean.
    Bool(bool),
    /// A number. JavaScript has one number type.
    Number(f64),
    /// A string.
    String(Arc<str>),
    /// An immutable array with reference identity.
    Array(ArrayRef),
    /// An immutable object with reference identity and key order.
    Object(ObjectRef),
    /// A component instance with reference identity.
    Element(Arc<ElementNode>),
    /// An action plan with reference identity.
    Plan(Arc<ActionPlan>),
    /// A two-way binding with reference identity.
    Binding(Arc<Binding>),
    /// An unevaluated runtime expression.
    Expression(Arc<Expr>),
}

impl Value {
    /// Creates a string value.
    pub fn string(value: impl Into<Arc<str>>) -> Self {
        Self::String(value.into())
    }

    /// Creates an array value from owned items.
    pub fn array(items: Vec<Value>) -> Self {
        Self::Array(Arc::new(items))
    }

    /// Creates an object value from an ordered map.
    pub fn object(map: IndexMap<String, Value>) -> Self {
        Self::Object(Arc::new(map))
    }

    /// Creates an object value with no entries.
    pub fn empty_object() -> Self {
        Self::object(IndexMap::new())
    }

    /// Converts an ordered JSON value into a value tree.
    pub fn from_json(json: &OrderedJson) -> Self {
        match json {
            OrderedJson::Null => Self::Null,
            OrderedJson::Bool(value) => Self::Bool(*value),
            OrderedJson::Number(value) => Self::Number(*value),
            OrderedJson::String(value) => Self::string(value.clone()),
            OrderedJson::Array(values) => Self::array(values.iter().map(Self::from_json).collect()),
            OrderedJson::Object(object) => {
                let mut map = IndexMap::with_capacity(object.len());
                for (key, value) in object.iter() {
                    map.insert(key.to_owned(), Self::from_json(value));
                }
                Self::object(map)
            }
        }
    }

    /// Converts a `serde_json` value into a value tree.
    pub fn from_serde_json(value: &serde_json::Value) -> Self {
        Self::from_json(&OrderedJson::from_serde_json(value))
    }

    /// Returns `true` for `null` or `undefined`.
    pub fn is_nullish(&self) -> bool {
        matches!(self, Self::Null | Self::Undefined)
    }

    /// Returns `true` for `undefined`.
    pub fn is_undefined(&self) -> bool {
        matches!(self, Self::Undefined)
    }

    /// Returns the value as a boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns the value as a number.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns the value as a string slice.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the value as an array slice.
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }

    /// Returns the value as an object map.
    pub fn as_object(&self) -> Option<&IndexMap<String, Value>> {
        match self {
            Self::Object(object) => Some(object),
            _ => None,
        }
    }

    /// Returns the value as a component element.
    pub fn as_element(&self) -> Option<&Arc<ElementNode>> {
        match self {
            Self::Element(element) => Some(element),
            _ => None,
        }
    }

    /// Returns the value as an action plan.
    pub fn as_plan(&self) -> Option<&Arc<ActionPlan>> {
        match self {
            Self::Plan(plan) => Some(plan),
            _ => None,
        }
    }

    /// Returns the value as a binding.
    pub fn as_binding(&self) -> Option<&Arc<Binding>> {
        match self {
            Self::Binding(binding) => Some(binding),
            _ => None,
        }
    }

    /// Returns the value as an unevaluated expression.
    pub fn as_expression(&self) -> Option<&Arc<Expr>> {
        match self {
            Self::Expression(expression) => Some(expression),
            _ => None,
        }
    }

    /// The JavaScript-visible type name.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Undefined => "undefined",
            Self::Null => "object",
            Self::Bool(_) => "boolean",
            Self::Number(_) => "number",
            Self::String(_) => "string",
            Self::Array(_) => "object",
            Self::Object(_) | Self::Element(_) | Self::Plan(_) | Self::Binding(_) => "object",
            Self::Expression(_) => "object",
        }
    }

    /// A stable identity for container values, used by language `==`.
    ///
    /// Returns `None` for scalars and for expressions (which compare by
    /// structural equality in `lang-core` and by identity in the Swift port;
    /// OpenUI Lang only exposes identity for arrays, objects, and elements).
    pub fn container_identity(&self) -> Option<*const ()> {
        match self {
            Self::Array(value) => Some(Arc::as_ptr(value).cast()),
            Self::Object(value) => Some(Arc::as_ptr(value).cast()),
            Self::Element(value) => Some(Arc::as_ptr(value).cast()),
            Self::Plan(value) => Some(Arc::as_ptr(value).cast()),
            Self::Binding(value) => Some(Arc::as_ptr(value).cast()),
            Self::Expression(value) => Some(Arc::as_ptr(value).cast()),
            _ => None,
        }
    }

    /// Converts the value to JSON, dropping object keys that hold
    /// `undefined`, as `JSON.stringify` does.
    pub fn to_json(&self) -> OrderedJson {
        match self {
            Self::Undefined => OrderedJson::Null,
            Self::Null => OrderedJson::Null,
            Self::Bool(value) => OrderedJson::Bool(*value),
            Self::Number(value) => OrderedJson::Number(*value),
            Self::String(value) => OrderedJson::String(value.to_string()),
            Self::Array(values) => OrderedJson::Array(values.iter().map(Self::to_json).collect()),
            Self::Object(object) => {
                let mut json = crate::ordered::OrderedObject::new();
                for (key, value) in object.iter() {
                    if !value.is_undefined() {
                        json.insert(key.clone(), value.to_json());
                    }
                }
                OrderedJson::Object(json)
            }
            Self::Element(element) => {
                let mut props = crate::ordered::OrderedObject::new();
                for (key, value) in element.props.iter() {
                    if !value.is_undefined() {
                        props.insert(key.clone(), value.to_json());
                    }
                }
                let mut json = crate::ordered::OrderedObject::new();
                json.insert("type", OrderedJson::String(element.type_name.to_string()));
                json.insert("props", OrderedJson::Object(props));
                OrderedJson::Object(json)
            }
            Self::Plan(plan) => {
                let mut json = crate::ordered::OrderedObject::new();
                json.insert(
                    "steps",
                    OrderedJson::Array(plan.steps.iter().map(ActionStep::to_json).collect()),
                );
                OrderedJson::Object(json)
            }
            Self::Binding(binding) => {
                let mut json = crate::ordered::OrderedObject::new();
                json.insert("$binding", OrderedJson::String(binding.target.to_string()));
                OrderedJson::Object(json)
            }
            Self::Expression(_) => OrderedJson::Null,
        }
    }

    /// A structural hash compatible with [`PartialEq`]: equal values hash the
    /// same. Containers hash shallowly (their identity is not structural).
    pub fn structural_hash(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash_shallow(&mut hasher);
        hasher.finish()
    }

    fn hash_shallow(&self, hasher: &mut DefaultHasher) {
        match self {
            Self::Undefined => 0_u8.hash(hasher),
            Self::Null => 1_u8.hash(hasher),
            Self::Bool(value) => value.hash(hasher),
            Self::Number(value) => value.to_bits().hash(hasher),
            Self::String(value) => value.hash(hasher),
            Self::Array(values) => values.len().hash(hasher),
            Self::Object(object) => object.keys().count().hash(hasher),
            Self::Element(element) => element.type_name.hash(hasher),
            Self::Plan(plan) => plan.steps.len().hash(hasher),
            Self::Binding(binding) => binding.target.hash(hasher),
            Self::Expression(expression) => Arc::as_ptr(expression).hash(hasher),
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        structural_eq(self, other, 0)
    }
}

/// Structural equality with a recursion guard. Two `NaN` numbers compare
/// equal, matching the Swift port; containers are compared by contents.
fn structural_eq(left: &Value, right: &Value, depth: usize) -> bool {
    if depth > 512 {
        return false;
    }
    match (left, right) {
        (Value::Undefined, Value::Undefined) | (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => a == b || (a.is_nan() && b.is_nan()),
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Array(a), Value::Array(b)) => {
            if Arc::ptr_eq(a, b) {
                return true;
            }
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|(x, y)| structural_eq(x, y, depth + 1))
        }
        (Value::Object(a), Value::Object(b)) => {
            if Arc::ptr_eq(a, b) {
                return true;
            }
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|((ak, av), (bk, bv))| ak == bk && structural_eq(av, bv, depth + 1))
        }
        (Value::Element(a), Value::Element(b)) => Arc::ptr_eq(a, b) || a == b,
        (Value::Plan(a), Value::Plan(b)) => Arc::ptr_eq(a, b) || a == b,
        (Value::Binding(a), Value::Binding(b)) => Arc::ptr_eq(a, b) || a == b,
        (Value::Expression(a), Value::Expression(b)) => Arc::ptr_eq(a, b) || a == b,
        _ => false,
    }
}

impl std::fmt::Display for Value {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.to_json().to_json_string())
    }
}

/// A rendered component instance.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementNode {
    /// The statement that produced the element, when it came from one.
    pub statement_id: Option<StatementId>,
    /// The component call identifier: the statement name, or `name.n` for the
    /// nth call inside a statement.
    pub component_id: Option<StatementId>,
    /// The component name from the library.
    pub type_name: Arc<str>,
    /// Evaluated props in schema position order.
    pub props: PropMap,
    /// Set while the call is still streaming.
    pub partial: bool,
    /// `false` when every prop is a static literal.
    pub has_dynamic_props: bool,
}

impl ElementNode {
    /// Creates an element with the given type and props.
    pub fn new(type_name: impl Into<Arc<str>>, props: PropMap) -> Self {
        Self {
            statement_id: None,
            component_id: None,
            type_name: type_name.into(),
            props,
            partial: false,
            has_dynamic_props: true,
        }
    }
}

/// A two-way binding written by a reactive prop.
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    /// The state variable target, including the `$` prefix.
    pub target: StatementId,
    /// The expression that produced the binding, kept for re-evaluation.
    pub expression: Arc<Expr>,
}

/// An ordered sequence of actions.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionPlan {
    /// Steps in execution order.
    pub steps: Vec<ActionStep>,
}

/// One step in an [`ActionPlan`].
#[derive(Clone, Debug, PartialEq)]
pub enum ActionStep {
    /// `@Run(ref)`: run a mutation or refetch a query.
    Run {
        /// The statement id of the query or mutation.
        statement_id: StatementId,
        /// Whether the target is a query or a mutation.
        ref_type: RunRefType,
    },
    /// `@ToAssistant(message, context?)`.
    ContinueConversation {
        /// The human-facing message.
        message: Value,
        /// Optional structured context, passed through unchanged.
        context: Option<Value>,
    },
    /// `@OpenUrl(url)`. Only http and https URLs are emitted.
    OpenUrl {
        /// The URL as written.
        url: String,
    },
    /// `@Set($var, value)`: the value AST is evaluated when the action runs.
    Set {
        /// The state variable target, including the `$` prefix.
        target: StatementId,
        /// The unevaluated value expression.
        value: Arc<Expr>,
    },
    /// `@Reset($a, $b, ...)`.
    Reset {
        /// State variable targets, including the `$` prefix.
        targets: Vec<StatementId>,
    },
    /// A library-defined action.
    CustomAction {
        /// The action name.
        name: Arc<str>,
        /// Evaluated arguments keyed by the library's param names.
        params: IndexMap<String, Value>,
    },
}

impl ActionStep {
    fn to_json(&self) -> OrderedJson {
        let mut json = crate::ordered::OrderedObject::new();
        match self {
            Self::Run {
                statement_id,
                ref_type,
            } => {
                json.insert("type", OrderedJson::String("run".to_owned()));
                json.insert("statementId", OrderedJson::String(statement_id.to_string()));
                json.insert("refType", OrderedJson::String(ref_type.as_str().to_owned()));
            }
            Self::ContinueConversation { message, context } => {
                json.insert(
                    "type",
                    OrderedJson::String("continue_conversation".to_owned()),
                );
                json.insert("message", message.to_json());
                if let Some(context) = context {
                    json.insert("context", context.to_json());
                }
            }
            Self::OpenUrl { url } => {
                json.insert("type", OrderedJson::String("open_url".to_owned()));
                json.insert("url", OrderedJson::String(url.clone()));
            }
            Self::Set { target, .. } => {
                json.insert("type", OrderedJson::String("set".to_owned()));
                json.insert("target", OrderedJson::String(target.to_string()));
            }
            Self::Reset { targets } => {
                json.insert("type", OrderedJson::String("reset".to_owned()));
                json.insert(
                    "targets",
                    OrderedJson::Array(
                        targets
                            .iter()
                            .map(|target| OrderedJson::String(target.to_string()))
                            .collect(),
                    ),
                );
            }
            Self::CustomAction { name, params } => {
                json.insert("type", OrderedJson::String("custom_action".to_owned()));
                json.insert("name", OrderedJson::String(name.to_string()));
                let mut values = crate::ordered::OrderedObject::new();
                for (key, value) in params {
                    values.insert(key.clone(), value.to_json());
                }
                json.insert("params", OrderedJson::Object(values));
            }
        }
        OrderedJson::Object(json)
    }
}

/// Whether an `@Run` target is a query or a mutation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunRefType {
    /// A `Query` statement.
    Query,
    /// A `Mutation` statement.
    Mutation,
}

impl RunRefType {
    /// The wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Mutation => "mutation",
        }
    }
}

/// A statement kind, classified at parse time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatementKind {
    /// A plain value statement.
    Value,
    /// A `$name = default` state declaration.
    State,
    /// A `Query(...)` statement.
    Query,
    /// A `Mutation(...)` statement.
    Mutation,
}

/// One parsed statement.
#[derive(Clone, Debug, PartialEq)]
pub struct Statement {
    /// The statement name, including `$` for state declarations.
    pub id: StatementId,
    /// The classified kind.
    pub kind: StatementKind,
    /// The right-hand expression.
    pub expr: Arc<Expr>,
}

impl Statement {
    /// Creates a statement.
    pub fn new(id: impl Into<StatementId>, kind: StatementKind, expr: Expr) -> Self {
        Self {
            id: id.into(),
            kind,
            expr: Arc::new(expr),
        }
    }
}

/// An OpenUI Lang expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    /// A string literal.
    String(String),
    /// A number literal.
    Number(f64),
    /// A boolean literal.
    Bool(bool),
    /// The `null` literal.
    Null,
    /// An array literal.
    Array(Vec<Expr>),
    /// An object literal, in key order.
    Object(IndexMap<String, Expr>),
    /// A bare reference to a statement.
    Reference(String),
    /// A `$name` state reference, including the `$` prefix.
    StateRef(String),
    /// An unresolved reference placeholder.
    Placeholder(String),
    /// A component call or `@` function/action call.
    Call {
        /// The callee name (without `@`).
        name: String,
        /// Positional arguments.
        args: Vec<Expr>,
        /// `true` when written with `@`.
        prefixed: bool,
        /// The call's component id, assigned by the parser.
        component_id: Option<String>,
    },
    /// A binary operation.
    Binary {
        /// The operator.
        op: BinaryOp,
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// A unary operation.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// The operand.
        operand: Box<Expr>,
    },
    /// A conditional expression.
    Ternary {
        /// The condition.
        condition: Box<Expr>,
        /// The value when truthy.
        then_branch: Box<Expr>,
        /// The value otherwise.
        else_branch: Box<Expr>,
    },
    /// A dot member read.
    Member {
        /// The object.
        object: Box<Expr>,
        /// The field name.
        field: String,
    },
    /// A bracket index read.
    Index {
        /// The object.
        object: Box<Expr>,
        /// The index expression.
        index: Box<Expr>,
    },
    /// `$name = expression` inside an expression, used for two-way binding.
    Assign {
        /// The state name, including `$`.
        target: String,
        /// The assigned expression.
        value: Box<Expr>,
    },
    /// A captured loop item inserted by `@Each` (native; keeps its identity).
    ///
    /// `@Each` substitutes the item itself into the template so a deferred
    /// action such as `@Set($x, item.id)` keeps the item, not a structural
    /// copy.
    Cached(Arc<Value>),
}

impl Expr {
    /// Returns `true` when the expression is a literal only.
    pub fn is_literal(&self) -> bool {
        match self {
            Self::String(_) | Self::Number(_) | Self::Bool(_) | Self::Null | Self::Cached(_) => {
                true
            }
            Self::Array(values) => values.iter().all(Self::is_literal),
            Self::Object(entries) => entries.values().all(Self::is_literal),
            _ => false,
        }
    }

    /// Converts a literal expression to a value. Returns `None` for any
    /// expression that needs evaluation.
    pub fn literal_value(&self) -> Option<Value> {
        match self {
            Self::String(value) => Some(Value::string(value.clone())),
            Self::Number(value) => Some(Value::Number(*value)),
            Self::Bool(value) => Some(Value::Bool(*value)),
            Self::Null => Some(Value::Null),
            Self::Array(values) => values
                .iter()
                .map(Self::literal_value)
                .collect::<Option<Vec<_>>>()
                .map(Value::array),
            Self::Object(entries) => {
                let mut map = IndexMap::with_capacity(entries.len());
                for (key, value) in entries {
                    if key == "__proto__" {
                        continue;
                    }
                    map.insert(key.clone(), value.literal_value()?);
                }
                Some(Value::object(map))
            }
            Self::Cached(value) => Some(value.as_ref().clone()),
            _ => None,
        }
    }

    /// The nesting height, computed iteratively.
    pub fn height(&self) -> usize {
        let mut stack = vec![(self, 0_usize)];
        let mut maximum = 0;
        while let Some((expression, depth)) = stack.pop() {
            if depth > maximum {
                maximum = depth;
            }
            match expression {
                Self::Array(values) => {
                    for value in values {
                        stack.push((value, depth + 1));
                    }
                }
                Self::Object(entries) => {
                    for value in entries.values() {
                        stack.push((value, depth + 1));
                    }
                }
                Self::Call { args, .. } => {
                    for arg in args {
                        stack.push((arg, depth + 1));
                    }
                }
                Self::Binary { left, right, .. } => {
                    stack.push((left, depth + 1));
                    stack.push((right, depth + 1));
                }
                Self::Unary { operand, .. } => stack.push((operand, depth + 1)),
                Self::Ternary {
                    condition,
                    then_branch,
                    else_branch,
                } => {
                    stack.push((condition, depth + 1));
                    stack.push((then_branch, depth + 1));
                    stack.push((else_branch, depth + 1));
                }
                Self::Member { object, .. } => stack.push((object, depth + 1)),
                Self::Index { object, index } => {
                    stack.push((object, depth + 1));
                    stack.push((index, depth + 1));
                }
                Self::Assign { value, .. } => stack.push((value, depth + 1)),
                _ => {}
            }
        }
        maximum
    }
}

/// A binary operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    /// `+`
    Add,
    /// `-`
    Subtract,
    /// `*`
    Multiply,
    /// `/`
    Divide,
    /// `%`
    Modulo,
    /// `==`
    Equal,
    /// `!=`
    NotEqual,
    /// `>`
    Greater,
    /// `<`
    Less,
    /// `>=`
    GreaterEqual,
    /// `<=`
    LessEqual,
    /// `&&`
    And,
    /// `||`
    Or,
}

impl BinaryOp {
    /// The source spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Modulo => "%",
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::Greater => ">",
            Self::Less => "<",
            Self::GreaterEqual => ">=",
            Self::LessEqual => "<=",
            Self::And => "&&",
            Self::Or => "||",
        }
    }
}

/// A unary operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    /// `!`
    Not,
    /// `-`
    Negate,
}

impl UnaryOp {
    /// The source spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Not => "!",
            Self::Negate => "-",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_equality_is_structural() {
        let first = Value::array(vec![Value::Number(1.0), Value::string("x")]);
        let second = Value::array(vec![Value::Number(1.0), Value::string("x")]);
        assert_eq!(first, second);
        assert_ne!(first, Value::array(vec![Value::Number(1.0)]));
    }

    #[test]
    fn undefined_is_distinct_from_null() {
        assert_ne!(Value::Undefined, Value::Null);
        assert!(Value::Undefined.is_nullish());
        assert!(Value::Null.is_nullish());
    }

    #[test]
    fn json_drops_undefined_object_keys() {
        let mut map = IndexMap::new();
        map.insert("a".to_owned(), Value::Number(1.0));
        map.insert("b".to_owned(), Value::Undefined);
        let json = Value::object(map).to_json();
        assert_eq!(json.to_json_string(), r#"{"a":1}"#);
    }

    #[test]
    fn literal_value_rejects_references() {
        let expression = Expr::Binary {
            op: BinaryOp::Add,
            left: Box::new(Expr::Number(1.0)),
            right: Box::new(Expr::Number(2.0)),
        };
        assert!(expression.literal_value().is_none());
    }

    #[test]
    fn literal_object_skips_proto_key() {
        let mut entries = IndexMap::new();
        entries.insert("__proto__".to_owned(), Expr::Number(1.0));
        entries.insert("a".to_owned(), Expr::Number(2.0));
        let value = Expr::Object(entries).literal_value().expect("literal");
        assert_eq!(value.to_json().to_json_string(), r#"{"a":2}"#);
    }

    #[test]
    fn expression_height_counts_nesting() {
        let expression = Expr::Array(vec![Expr::Array(vec![Expr::Number(1.0)])]);
        assert_eq!(expression.height(), 2);
    }
}
