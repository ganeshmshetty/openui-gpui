//! Expression evaluation, element-tree evaluation, and runtime helpers.
//!
//! [`Evaluator`] is the synchronous entry point the runtime calls: it lowers a
//! [`crate::parse::ParseResult`] through [`crate::materialize`] and evaluates
//! the resulting element props against a state snapshot, query/mutation
//! results, and host function implementations.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use indexmap::IndexMap;

use crate::builtins::{self, BuiltinKind};
use crate::error::{OpenUiError, OpenUiErrorCode};
use crate::js;
use crate::library::Library;
use crate::materialize::{Checked, Materializer, ValidationTarget, check_runtime_value, name_args};
use crate::parse::{EntryKind, ParseResult};
use crate::syntax::NESTING_LIMIT;
use crate::types::{
    ActionPlan, ActionStep, Binding, ElementNode, Expr, RunRefType, Statement, StatementKind, Value,
};

/// Maximum evaluation steps in one pass.
pub const MAX_EVALUATION_STEPS: u64 = 1_000_000;

/// Maximum rendered element/values in one pass.
pub const MAX_RENDERED_NODES: usize = 10_000;

/// A host function implementation: receives the callee name and evaluated,
/// named arguments, and returns a value or an error message.
pub type HostFunction<'a> =
    dyn Fn(&str, &IndexMap<String, Value>) -> Result<Value, String> + Sync + 'a;

/// A `Query(...)` statement evaluated with the current state.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryEvaluation {
    /// The tool name (`""` when the tool expression is nullish).
    pub tool: String,
    /// The evaluated args argument.
    pub args: Value,
    /// The evaluated defaults argument.
    pub defaults: Value,
    /// The evaluated refresh interval, when a fourth argument was written.
    pub refresh: Option<f64>,
}

/// A `Mutation(...)` statement evaluated with the current state.
#[derive(Clone, Debug, PartialEq)]
pub struct MutationEvaluation {
    /// The tool name (`""` when the tool expression is nullish).
    pub tool: String,
    /// The evaluated args argument.
    pub args: Value,
}

/// The result of one entry evaluation.
#[derive(Clone, Debug, Default)]
pub struct EvalOutput {
    /// The evaluated root element, when the entry produced a component.
    pub root: Option<Arc<ElementNode>>,
    /// Parser, materialization, and evaluation diagnostics.
    pub errors: Vec<OpenUiError>,
    /// Names referenced but never defined (first-met set semantics).
    pub unresolved: BTreeSet<String>,
    /// Statements the materializer reached.
    pub reached: BTreeSet<String>,
    /// Element nodes evaluated in this pass.
    pub rendered_nodes: usize,
}

/// Evaluates expressions and an entry statement against a state snapshot.
pub struct Evaluator<'a> {
    library: &'a Library,
    program: &'a ParseResult,
    state: IndexMap<String, Value>,
    query_results: IndexMap<String, Value>,
    mutation_results: IndexMap<String, Value>,
    host_function: Option<&'a HostFunction<'a>>,
    partial: bool,
    extra_scope: IndexMap<String, Value>,
    errors: Vec<OpenUiError>,
    unresolved: BTreeSet<String>,
    reached: BTreeSet<String>,
    steps_left: u64,
    rendered_nodes: usize,
    size_reported: bool,
    depth_reported: bool,
    aborted: Option<String>,
    query_stack: BTreeSet<String>,
    restricted: bool,
    restricted_stack: BTreeSet<String>,
    query_ids: BTreeSet<String>,
    mutation_ids: BTreeSet<String>,
    statement_index: HashMap<String, usize>,
    kinds: IndexMap<String, StatementKind>,
    current_statement: Option<String>,
    depth_element: Option<Arc<ElementNode>>,
}

impl<'a> Evaluator<'a> {
    /// Creates an evaluator for one library and parse result.
    pub fn new(library: &'a Library, program: &'a ParseResult) -> Self {
        let mut kinds = IndexMap::with_capacity(program.statements.len());
        let mut statement_index = HashMap::with_capacity(program.statements.len());
        let mut query_ids = BTreeSet::new();
        let mut mutation_ids = BTreeSet::new();
        for (index, statement) in program.statements.iter().enumerate() {
            kinds.insert(statement.id.to_string(), statement.kind);
            statement_index.insert(statement.id.to_string(), index);
            match statement.kind {
                StatementKind::Query => {
                    query_ids.insert(statement.id.to_string());
                }
                StatementKind::Mutation => {
                    mutation_ids.insert(statement.id.to_string());
                }
                _ => {}
            }
        }
        Self {
            library,
            program,
            state: IndexMap::new(),
            query_results: IndexMap::new(),
            mutation_results: IndexMap::new(),
            host_function: None,
            partial: false,
            extra_scope: IndexMap::new(),
            errors: Vec::new(),
            unresolved: BTreeSet::new(),
            reached: BTreeSet::new(),
            steps_left: MAX_EVALUATION_STEPS,
            rendered_nodes: 0,
            size_reported: false,
            depth_reported: false,
            aborted: None,
            query_stack: BTreeSet::new(),
            restricted: false,
            restricted_stack: BTreeSet::new(),
            query_ids,
            mutation_ids,
            statement_index,
            kinds,
            current_statement: None,
            depth_element: None,
        }
    }

    /// Sets the state snapshot (`$name` to value).
    pub fn with_state(mut self, state: &IndexMap<String, Value>) -> Self {
        self.state = state.clone();
        self
    }

    /// Sets the query results (statement id to value).
    pub fn with_query_results(mut self, results: &IndexMap<String, Value>) -> Self {
        self.query_results = results.clone();
        self
    }

    /// Sets the mutation results (statement id to value).
    pub fn with_mutation_results(mut self, results: &IndexMap<String, Value>) -> Self {
        self.mutation_results = results.clone();
        self
    }

    /// Sets the host function implementation.
    pub fn with_host_function(mut self, host: &'a HostFunction<'a>) -> Self {
        self.host_function = Some(host);
        self
    }

    /// Sets whether the parse is still streaming.
    pub fn with_partial(mut self, partial: bool) -> Self {
        self.partial = partial;
        self
    }

    /// The errors collected by the most recent operation.
    pub fn errors(&self) -> &[OpenUiError] {
        &self.errors
    }

    /// Evaluates the statement chosen by the parser as the entry, its props,
    /// nested elements, actions, and expressions.
    pub fn evaluate_entry(&mut self) -> EvalOutput {
        self.reset_pass();
        self.errors.extend(self.program.meta.errors.iter().cloned());
        let entry = self.program.entry.clone();
        let entry_id = entry.statement_id.clone();
        let mut root = None;

        match entry.kind {
            EntryKind::Root | EntryKind::Fallback => {
                if let Some(id) = entry_id.clone() {
                    let (value, materializer_errors) = self.materialize_statement(&id);
                    self.merge_materialized(materializer_errors);
                    if let Some(element) = self.entry_element(value) {
                        self.current_statement = Some(id.clone());
                        if entry.kind == EntryKind::Fallback {
                            self.push_no_root_fallback();
                        }
                        root = Some(self.evaluate_element_props(&element, 0));
                    } else if !self.partial {
                        if entry.kind == EntryKind::Fallback {
                            self.push_no_root_fallback();
                        }
                        self.push_no_root(
                            "root does not evaluate to a component".to_owned(),
                            Some(id),
                        );
                    }
                } else if !self.partial {
                    self.push_no_root_missing();
                }
            }
            EntryKind::Missing => {
                if !self.partial {
                    self.push_no_root_missing();
                }
            }
        }

        self.depth_element = None;
        self.current_statement = None;
        EvalOutput {
            root,
            errors: std::mem::take(&mut self.errors),
            unresolved: std::mem::take(&mut self.unresolved),
            reached: std::mem::take(&mut self.reached),
            rendered_nodes: self.rendered_nodes,
        }
    }

    /// Evaluates one (already materialized) expression, reporting runtime
    /// diagnostics. Used for query arguments, `@Set` values, and binding writes.
    pub fn evaluate_expr(&mut self, expression: &Expr) -> Value {
        self.aborted = None;
        self.depth_element = None;
        let value = self.evaluate(expression, 0, false);
        if let Some(message) = self.aborted.take() {
            self.report_runtime(message);
            return Value::Null;
        }
        value
    }

    /// Evaluates every `$state` declaration in declaration order, then
    /// auto-declares referenced-but-undeclared `$name`s as null.
    ///
    /// The restricted context reads earlier defaults and plain statements,
    /// built-ins work, and query results, custom functions, and custom actions
    /// read as null.
    pub fn evaluate_state_defaults(&mut self) -> IndexMap<String, Value> {
        let saved_state = std::mem::take(&mut self.state);
        let saved_scope = std::mem::take(&mut self.extra_scope);
        let saved_restricted = self.restricted;
        let saved_steps = self.steps_left;
        let saved_stack = std::mem::take(&mut self.restricted_stack);
        self.restricted = true;
        self.steps_left = MAX_EVALUATION_STEPS;

        let declarations: Vec<(String, Arc<Expr>)> = self
            .program
            .state_declarations
            .iter()
            .map(|(name, expression)| (name.clone(), expression.clone()))
            .collect();
        let mut defaults: IndexMap<String, Value> = IndexMap::new();
        for (name, expression) in declarations {
            self.state.clear();
            for (key, value) in &defaults {
                self.state.insert(key.clone(), value.clone());
            }
            let expression = state_default_expr(&expression, self.library);
            let value = self.evaluate(&expression, 0, false);
            defaults.insert(name.clone(), value.clone());
            self.state.insert(name, value);
        }

        let mut seen: BTreeSet<String> = defaults.keys().cloned().collect();
        let mut referenced: Vec<String> = Vec::new();
        for statement in &self.program.statements {
            collect_state_names(&statement.expr, &mut referenced, &mut seen);
        }
        for name in referenced {
            defaults.entry(name).or_insert(Value::Null);
        }

        self.state = saved_state;
        self.extra_scope = saved_scope;
        self.restricted = saved_restricted;
        self.steps_left = saved_steps;
        self.restricted_stack = saved_stack;
        defaults
    }

    /// Evaluates a `Query` statement's four positional arguments.
    pub fn evaluate_query_call(&mut self, statement_id: &str) -> Option<QueryEvaluation> {
        let statement = self.statement(statement_id)?;
        if statement.kind != StatementKind::Query {
            return None;
        }
        let Expr::Call { name, args, .. } = statement.expr.as_ref() else {
            return None;
        };
        if name != "Query" {
            return None;
        }
        let tool = self.evaluate_argument(args.first()?);
        let tool = if tool.is_nullish() {
            String::new()
        } else {
            js::to_js_string(&tool)
        };
        let arguments = args
            .get(1)
            .map(|expression| self.evaluate_argument(expression))
            .unwrap_or(Value::Null);
        let defaults = args
            .get(2)
            .map(|expression| self.evaluate_argument(expression))
            .unwrap_or(Value::Null);
        let refresh = args.get(3).map(|expression| {
            let value = self.evaluate_argument(expression);
            js::to_number(&value)
        });
        Some(QueryEvaluation {
            tool,
            args: arguments,
            defaults,
            refresh,
        })
    }

    /// Evaluates a `Mutation` statement's two positional arguments.
    pub fn evaluate_mutation_call(&mut self, statement_id: &str) -> Option<MutationEvaluation> {
        let statement = self.statement(statement_id)?;
        if statement.kind != StatementKind::Mutation {
            return None;
        }
        let Expr::Call { name, args, .. } = statement.expr.as_ref() else {
            return None;
        };
        if name != "Mutation" {
            return None;
        }
        let tool = self.evaluate_argument(args.first()?);
        let tool = if tool.is_nullish() {
            String::new()
        } else {
            js::to_js_string(&tool)
        };
        let arguments = args
            .get(1)
            .map(|expression| self.evaluate_argument(expression))
            .unwrap_or(Value::Null);
        Some(MutationEvaluation {
            tool,
            args: arguments,
        })
    }

    /// Evaluates a binding expression with `$value` bound, for two-way writes.
    ///
    /// Returns `Undefined` when the binding is exactly `$value` and the written
    /// value is nullish (the store removes the key).
    pub fn evaluate_binding_write(&mut self, binding: &Binding, value: Value) -> Value {
        if value.is_nullish()
            && matches!(binding.expression.as_ref(), Expr::StateRef(name) if name == "$value")
        {
            return Value::Undefined;
        }
        let saved_scope = self.extra_scope.clone();
        self.extra_scope.insert("$value".to_owned(), value);
        self.aborted = None;
        self.depth_element = None;
        let result = self.evaluate(&binding.expression, 0, false);
        self.extra_scope = saved_scope;
        if let Some(message) = self.aborted.take() {
            self.report_runtime(message);
            return Value::Null;
        }
        result
    }

    // ------------------------------------------------------------------
    // Entry helpers
    // ------------------------------------------------------------------

    fn reset_pass(&mut self) {
        self.errors.clear();
        self.unresolved.clear();
        self.reached.clear();
        self.steps_left = MAX_EVALUATION_STEPS;
        self.rendered_nodes = 0;
        self.size_reported = false;
        self.depth_reported = false;
        self.aborted = None;
        self.query_stack.clear();
        self.extra_scope.clear();
        self.restricted = false;
        self.restricted_stack.clear();
        self.current_statement = None;
        self.depth_element = None;
    }

    fn statement(&self, id: &str) -> Option<&'a Statement> {
        self.statement_index
            .get(id)
            .and_then(|index| self.program.statements.get(*index))
    }

    fn materialize_statement(&mut self, id: &str) -> (Value, Materializer<'a>) {
        let mut materializer = Materializer::new(self.library, self.program, self.partial);
        let value = materializer.materialize_statement(id);
        (value, materializer)
    }

    fn merge_materialized(&mut self, materializer: Materializer<'a>) {
        let (errors, unresolved, reached) = materializer.into_parts();
        self.errors.extend(errors);
        self.unresolved.extend(unresolved);
        self.reached.extend(reached);
    }

    fn materialize_argument(&mut self, expression: &Expr) -> Expr {
        let mut materializer = Materializer::new(self.library, self.program, self.partial);
        let lowered = materializer.materialize_expression(expression);
        self.merge_materialized(materializer);
        lowered
    }

    fn evaluate_argument(&mut self, expression: &Expr) -> Value {
        let lowered = self.materialize_argument(expression);
        self.evaluate_expr(&lowered)
    }

    fn entry_element(&mut self, value: Value) -> Option<Arc<ElementNode>> {
        match value {
            Value::Element(element) => Some(element),
            Value::Expression(expression) => match self.evaluate(&expression, 0, true) {
                Value::Element(element) => Some(element),
                _ => None,
            },
            _ => None,
        }
    }

    fn push_no_root(&mut self, message: String, statement_id: Option<String>) {
        let mut error = OpenUiError::runtime(OpenUiErrorCode::NoRoot, message);
        if let Some(statement_id) = statement_id {
            error = error.with_statement_id(statement_id);
        }
        self.errors.push(error);
    }

    fn push_no_root_missing(&mut self) {
        let message = match self.library.root() {
            Some(component) => {
                format!("No root statement, and no statement calls the root component {component}")
            }
            None => "No root statement".to_owned(),
        };
        self.push_no_root(message, None);
    }

    fn push_no_root_fallback(&mut self) {
        let message = match self.library.root() {
            Some(component) => format!(
                "No root statement. Rendering the first statement that calls the root component {component}"
            ),
            None => "No root statement".to_owned(),
        };
        let mut error = OpenUiError::runtime(OpenUiErrorCode::NoRoot, message).as_warning();
        if let Some(statement) = &self.program.entry.statement_id {
            error = error.with_statement_id(statement.to_string());
        }
        self.errors.push(error);
    }

    // ------------------------------------------------------------------
    // Element evaluation
    // ------------------------------------------------------------------

    /// Evaluates every dynamic prop on an element, recursively.
    pub fn evaluate_element_props(
        &mut self,
        element: &Arc<ElementNode>,
        depth: usize,
    ) -> Arc<ElementNode> {
        if !element.has_dynamic_props {
            return element.clone();
        }
        self.rendered_nodes = self.rendered_nodes.saturating_add(1);
        if depth >= NESTING_LIMIT {
            self.depth_failure();
            let mut clone = (**element).clone();
            clone.props = IndexMap::new();
            clone.has_dynamic_props = true;
            return Arc::new(clone);
        }
        if self.rendered_nodes > MAX_RENDERED_NODES {
            self.size_failure("rendered content exceeds the 10,000 entry limit");
            return element.clone();
        }
        let saved_element = self.depth_element.replace(element.clone());
        let mut props = IndexMap::with_capacity(element.props.len());
        for (key, value) in &element.props {
            let reactive = self.library.is_bindable(&element.type_name, key);
            self.aborted = None;
            let evaluated = self.evaluate_prop_core(value, reactive, depth + 1, Recursion::Tree);
            if let Some(message) = self.aborted.take() {
                props.insert(key.clone(), value.clone());
                let wrapped = format!(
                    "Evaluating prop \"{key}\" on {} failed: {message}",
                    element.type_name
                );
                self.report_runtime_for(&wrapped, element, Some(key.clone()));
            } else {
                props.insert(key.clone(), evaluated);
            }
        }
        self.depth_element = saved_element;
        let mut clone = (**element).clone();
        clone.props = props;
        clone.has_dynamic_props = true;
        Arc::new(clone)
    }

    fn evaluate_element_inline(
        &mut self,
        element: &Arc<ElementNode>,
        depth: usize,
    ) -> Arc<ElementNode> {
        if !element.has_dynamic_props {
            return element.clone();
        }
        self.rendered_nodes = self.rendered_nodes.saturating_add(1);
        if depth >= NESTING_LIMIT {
            self.depth_failure();
            let mut clone = (**element).clone();
            clone.props = IndexMap::new();
            return Arc::new(clone);
        }
        let mut props = IndexMap::with_capacity(element.props.len());
        for (key, value) in &element.props {
            let reactive = self.library.is_bindable(&element.type_name, key);
            props.insert(
                key.clone(),
                self.evaluate_prop_core(value, reactive, depth + 1, Recursion::Inline),
            );
        }
        let mut clone = (**element).clone();
        clone.props = props;
        clone.has_dynamic_props = element.has_dynamic_props;
        Arc::new(clone)
    }

    fn evaluate_prop_core(
        &mut self,
        value: &Value,
        reactive: bool,
        depth: usize,
        recursion: Recursion,
    ) -> Value {
        if !self.charge() {
            return Value::Null;
        }
        if depth >= NESTING_LIMIT {
            self.depth_failure();
            return Value::Null;
        }
        match value {
            Value::Undefined
            | Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_) => value.clone(),
            Value::Binding(binding) => {
                if reactive {
                    value.clone()
                } else {
                    self.get_state(&binding.target)
                }
            }
            Value::Element(element) => {
                let evaluated = match recursion {
                    Recursion::Tree => self.evaluate_element_props(element, depth + 1),
                    Recursion::Inline => self.evaluate_element_inline(element, depth + 1),
                };
                Value::Element(evaluated)
            }
            Value::Plan(_) => value.clone(),
            Value::Array(items) => Value::array(
                items
                    .iter()
                    .map(|item| self.evaluate_prop_core(item, reactive, depth + 1, recursion))
                    .collect(),
            ),
            Value::Object(object) => {
                let needs_evaluation = object.values().any(|value| {
                    !matches!(
                        value,
                        Value::Undefined
                            | Value::Null
                            | Value::Bool(_)
                            | Value::Number(_)
                            | Value::String(_)
                    )
                });
                if !needs_evaluation {
                    return value.clone();
                }
                let mut output = IndexMap::with_capacity(object.len());
                for (key, value) in object.iter() {
                    output.insert(
                        key.clone(),
                        self.evaluate_prop_core(value, reactive, depth + 1, recursion),
                    );
                }
                Value::object(output)
            }
            Value::Expression(expression) => {
                if reactive {
                    if let Expr::StateRef(name) = expression.as_ref() {
                        return Value::Binding(Arc::new(Binding {
                            target: Arc::from(name.as_str()),
                            expression: Arc::new(Expr::StateRef("$value".to_owned())),
                        }));
                    }
                }
                let result = self.evaluate(expression, depth + 1, true);
                match result {
                    Value::Element(element) => {
                        let evaluated = match recursion {
                            Recursion::Tree => self.evaluate_element_props(&element, depth + 1),
                            Recursion::Inline => self.evaluate_element_inline(&element, depth + 1),
                        };
                        Value::Element(evaluated)
                    }
                    Value::Array(items) => Value::array(
                        items
                            .iter()
                            .map(|item| match item {
                                Value::Element(element) => {
                                    let evaluated = match recursion {
                                        Recursion::Tree => {
                                            self.evaluate_element_props(element, depth + 1)
                                        }
                                        Recursion::Inline => {
                                            self.evaluate_element_inline(element, depth + 1)
                                        }
                                    };
                                    Value::Element(evaluated)
                                }
                                other => other.clone(),
                            })
                            .collect(),
                    ),
                    Value::Binding(binding) if !reactive => self.get_state(&binding.target),
                    other => other,
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Expression evaluation
    // ------------------------------------------------------------------

    fn charge(&mut self) -> bool {
        if self.steps_left == 0 {
            self.size_failure("the evaluation step budget is exhausted");
            return false;
        }
        self.steps_left -= 1;
        true
    }

    fn size_failure(&mut self, message: &str) {
        if self.size_reported {
            return;
        }
        self.size_reported = true;
        let mut error = OpenUiError::runtime(OpenUiErrorCode::SizeLimit, message);
        if let Some(element) = &self.depth_element {
            if let Some(statement) = &element.statement_id {
                error = error.with_statement_id(statement.to_string());
            }
            error = error.with_component(element.type_name.to_string());
        } else if let Some(statement) = &self.current_statement {
            error = error.with_statement_id(statement.to_string());
        }
        self.errors.push(error);
    }

    fn depth_failure(&mut self) {
        if self.depth_reported {
            return;
        }
        self.depth_reported = true;
        let mut error = OpenUiError::runtime(
            OpenUiErrorCode::DepthLimit,
            "the value exceeds the nesting depth limit",
        );
        if let Some(element) = &self.depth_element {
            if let Some(statement) = &element.statement_id {
                error = error.with_statement_id(statement.to_string());
            }
            error = error.with_component(element.type_name.to_string());
        } else if let Some(statement) = &self.current_statement {
            error = error.with_statement_id(statement.to_string());
        }
        self.errors.push(error);
    }

    fn report_runtime(&mut self, message: String) {
        let mut error = OpenUiError::runtime(OpenUiErrorCode::RuntimeError, message);
        if let Some(element) = &self.depth_element {
            if let Some(statement) = &element.statement_id {
                error = error.with_statement_id(statement.to_string());
            }
            error = error.with_component(element.type_name.to_string());
        } else if let Some(statement) = &self.current_statement {
            error = error.with_statement_id(statement.to_string());
        }
        self.errors.push(error);
    }

    fn report_runtime_for(
        &mut self,
        message: &str,
        element: &Arc<ElementNode>,
        prop: Option<String>,
    ) {
        let mut error = OpenUiError::runtime(OpenUiErrorCode::RuntimeError, message);
        if let Some(statement) = &element.statement_id {
            error = error.with_statement_id(statement.to_string());
        }
        error = error.with_component(element.type_name.to_string());
        if let Some(prop) = prop {
            error = error.with_hint(format!("Check the expression used for prop \"{prop}\""));
        }
        self.errors.push(error);
    }

    fn get_state(&self, name: &str) -> Value {
        match self.state.get(name) {
            Some(value) if !value.is_nullish() => value.clone(),
            _ => Value::Null,
        }
    }

    /// Evaluates a materialized AST node.
    fn evaluate(&mut self, expression: &Expr, depth: usize, schema_context: bool) -> Value {
        if self.aborted.is_some() {
            return Value::Null;
        }
        if !self.charge() {
            return Value::Null;
        }
        if depth >= NESTING_LIMIT {
            self.depth_failure();
            return Value::Null;
        }
        match expression {
            Expr::String(text) => Value::string(text.clone()),
            Expr::Number(number) => Value::Number(*number),
            Expr::Bool(value) => Value::Bool(*value),
            Expr::Null | Expr::Placeholder(_) => Value::Null,
            Expr::Cached(value) => value.as_ref().clone(),
            Expr::StateRef(name) => {
                if let Some(value) = self.extra_scope.get(name) {
                    if !value.is_nullish() {
                        return value.clone();
                    }
                }
                self.get_state(name)
            }
            Expr::Reference(name) => self.resolve_reference(name, depth),
            Expr::Array(values) => Value::array(
                values
                    .iter()
                    .map(|value| self.evaluate(value, depth + 1, schema_context))
                    .collect(),
            ),
            Expr::Object(entries) => {
                let mut output = IndexMap::with_capacity(entries.len());
                for (key, value) in entries {
                    let evaluated = self.evaluate(value, depth + 1, schema_context);
                    if key != "__proto__" {
                        crate::materialize::js_insert(&mut output, key.clone(), evaluated);
                    }
                }
                Value::object(output)
            }
            Expr::Call {
                name,
                args,
                component_id,
                ..
            } => self.evaluate_call(name, args, component_id.as_deref(), depth, schema_context),
            Expr::Binary { op, left, right } => {
                let left_value = self.evaluate(left, depth + 1, schema_context);
                match op {
                    crate::types::BinaryOp::And => {
                        if js::truthy(&left_value) {
                            return self.evaluate(right, depth + 1, schema_context);
                        }
                        return left_value;
                    }
                    crate::types::BinaryOp::Or => {
                        if js::truthy(&left_value) {
                            return left_value;
                        }
                        return self.evaluate(right, depth + 1, schema_context);
                    }
                    _ => {}
                }
                let right_value = self.evaluate(right, depth + 1, schema_context);
                self.binary(*op, &left_value, &right_value)
            }
            Expr::Unary { op, operand } => {
                let value = self.evaluate(operand, depth + 1, schema_context);
                match op {
                    crate::types::UnaryOp::Not => Value::Bool(!js::truthy(&value)),
                    crate::types::UnaryOp::Negate => Value::Number(-js::to_number(&value)),
                }
            }
            Expr::Ternary {
                condition,
                then_branch,
                else_branch,
            } => {
                let condition = self.evaluate(condition, depth + 1, schema_context);
                if js::truthy(&condition) {
                    self.evaluate(then_branch, depth + 1, schema_context)
                } else {
                    self.evaluate(else_branch, depth + 1, schema_context)
                }
            }
            Expr::Member { object, field } => {
                let object = self.evaluate(object, depth + 1, schema_context);
                self.member(&object, field)
            }
            Expr::Index { object, index } => {
                let object = self.evaluate(object, depth + 1, schema_context);
                let index = self.evaluate(index, depth + 1, schema_context);
                self.index(&object, &index)
            }
            Expr::Assign { target, value } => Value::Binding(Arc::new(Binding {
                target: Arc::from(target.as_str()),
                expression: Arc::new(value.as_ref().clone()),
            })),
        }
    }

    fn binary(&mut self, operator: crate::types::BinaryOp, left: &Value, right: &Value) -> Value {
        use crate::types::BinaryOp;
        match operator {
            BinaryOp::Add => match js::add(left, right) {
                Ok(value) => value,
                Err(_) => {
                    self.aborted = Some("Invalid string length".to_owned());
                    Value::Null
                }
            },
            BinaryOp::Subtract => js::subtract(left, right),
            BinaryOp::Multiply => js::multiply(left, right),
            BinaryOp::Divide => js::divide(left, right),
            BinaryOp::Modulo => js::modulo(left, right),
            BinaryOp::Equal => Value::Bool(js::loose_equals(left, right)),
            BinaryOp::NotEqual => Value::Bool(!js::loose_equals(left, right)),
            BinaryOp::Greater => Value::Bool(js::greater_than(left, right)),
            BinaryOp::Less => Value::Bool(js::less_than(left, right)),
            BinaryOp::GreaterEqual => Value::Bool(js::greater_equal(left, right)),
            BinaryOp::LessEqual => Value::Bool(js::less_equal(left, right)),
            BinaryOp::And | BinaryOp::Or => Value::Null,
        }
    }

    fn member(&mut self, object: &Value, field: &str) -> Value {
        match object {
            Value::Null | Value::Undefined => Value::Null,
            Value::Array(items) => {
                if field == "length" {
                    return Value::Number(items.len() as f64);
                }
                if !self.charge() {
                    return Value::Null;
                }
                // `rows.name` plucks; each item's own property is read directly,
                // so `m.0` on `[[1,2],[3,4]]` gives `[1,3]`.
                Value::array(
                    items
                        .iter()
                        .map(|item| {
                            if item.is_nullish() {
                                Value::Null
                            } else {
                                match read_property(item, field) {
                                    Value::Undefined => Value::Null,
                                    value => value,
                                }
                            }
                        })
                        .collect(),
                )
            }
            other => read_property(other, field),
        }
    }

    fn index(&mut self, object: &Value, index: &Value) -> Value {
        if object.is_nullish() || index.is_nullish() {
            return Value::Null;
        }
        match object {
            Value::Array(items) => {
                let number = js::to_number(index);
                if number.is_finite()
                    && number >= 0.0
                    && number.fract() == 0.0
                    && (number as usize) < items.len()
                {
                    items[number as usize].clone()
                } else {
                    Value::Undefined
                }
            }
            Value::String(text) => {
                let number = js::to_number(index);
                if number.is_finite()
                    && number >= 0.0
                    && number.fract() == 0.0
                    && (number as usize) < js::utf16_len(text)
                {
                    let mut units = text.encode_utf16();
                    let unit = units.nth(number as usize);
                    match unit.and_then(|unit| char::from_u32(u32::from(unit))) {
                        Some(character) => Value::string(character.to_string()),
                        None => Value::Undefined,
                    }
                } else {
                    Value::Undefined
                }
            }
            Value::Object(_) => read_property(object, &js::to_js_string(index)),
            _ => Value::Undefined,
        }
    }

    fn resolve_reference(&mut self, name: &str, depth: usize) -> Value {
        if self.restricted {
            return self.resolve_restricted_reference(name, depth);
        }
        if self.query_ids.contains(name) {
            if let Some(value) = self.query_results.get(name) {
                return value.clone();
            }
            return self.query_defaults(name, depth);
        }
        if self.mutation_ids.contains(name) {
            if let Some(value) = self.mutation_results.get(name) {
                return value.clone();
            }
            return idle_mutation_value();
        }
        if let Some(value) = self.extra_scope.get(name) {
            return value.clone();
        }
        Value::Null
    }

    fn query_defaults(&mut self, name: &str, depth: usize) -> Value {
        if self.query_stack.contains(name) {
            self.aborted = Some("Maximum call stack size exceeded".to_owned());
            return Value::Null;
        }
        let Some(statement) = self.statement(name) else {
            return Value::Null;
        };
        let Expr::Call {
            name: call, args, ..
        } = statement.expr.as_ref()
        else {
            return Value::Null;
        };
        if call != "Query" {
            return Value::Null;
        }
        let Some(defaults) = args.get(2) else {
            return Value::Null;
        };
        self.query_stack.insert(name.to_owned());
        let lowered = self.materialize_argument(defaults);
        let saved_scope = std::mem::take(&mut self.extra_scope);
        let value = self.evaluate(&lowered, depth + 1, false);
        self.extra_scope = saved_scope;
        self.query_stack.remove(name);
        value
    }

    fn resolve_restricted_reference(&mut self, name: &str, depth: usize) -> Value {
        if self.query_ids.contains(name) || self.mutation_ids.contains(name) {
            return Value::Null;
        }
        if let Some(value) = self.extra_scope.get(name) {
            return value.clone();
        }
        if self.restricted_stack.contains(name) {
            self.unresolved.insert(name.to_owned());
            return Value::Null;
        }
        let Some(statement) = self.statement(name) else {
            return Value::Null;
        };
        let expression = statement.expr.clone();
        self.restricted_stack.insert(name.to_owned());
        let value = self.evaluate(&expression, depth + 1, false);
        self.restricted_stack.remove(name);
        value
    }

    // ------------------------------------------------------------------
    // Calls
    // ------------------------------------------------------------------

    fn evaluate_call(
        &mut self,
        name: &str,
        args: &[Expr],
        component_id: Option<&str>,
        depth: usize,
        schema_context: bool,
    ) -> Value {
        if let Some(definition) = builtins::lookup(name) {
            match definition.kind {
                BuiltinKind::Function => {
                    if definition.lazy {
                        return self.evaluate_each(args, depth, schema_context);
                    }
                    let named = self.evaluate_builtin_args(args, definition.params, depth);
                    for value in named.values() {
                        if let Some(items) = value.as_array() {
                            if !self.charge_by(items.len()) {
                                return Value::Null;
                            }
                        }
                    }
                    return builtins::call_builtin(name, &named).unwrap_or(Value::Null);
                }
                BuiltinKind::Step => return self.evaluate_action_call(name, args, depth),
            }
        }
        if self.restricted
            && (self.library.function(name).is_some() || self.library.action(name).is_some())
        {
            return Value::Null;
        }
        if let Some(definition) = self.library.function(name) {
            let definition = definition.clone();
            return self.call_function(name, &definition, args, depth);
        }
        if let Some(definition) = self.library.action(name) {
            let definition = definition.clone();
            return self.custom_action(name, &definition, args, depth);
        }
        if self.library.component(name).is_some() {
            return self.evaluate_component(name, args, component_id, depth, schema_context);
        }
        Value::Null
    }

    fn charge_by(&mut self, amount: usize) -> bool {
        if self.steps_left < amount as u64 {
            self.size_failure("the evaluation step budget is exhausted");
            return false;
        }
        self.steps_left -= amount as u64;
        true
    }

    fn evaluate_builtin_args(
        &mut self,
        args: &[Expr],
        params: &[&str],
        depth: usize,
    ) -> IndexMap<String, Value> {
        let mut named = IndexMap::with_capacity(params.len().min(args.len()));
        for (index, argument) in args.iter().enumerate().take(params.len()) {
            named.insert(
                params[index].to_owned(),
                self.evaluate(argument, depth + 1, true),
            );
        }
        named
    }

    fn evaluate_args_for(
        &mut self,
        args: &[Expr],
        params: &[crate::schema::ParamDef],
        depth: usize,
    ) -> IndexMap<String, Value> {
        let named = name_args(args, params);
        let mut output = IndexMap::with_capacity(named.len());
        for (key, expression) in named {
            output.insert(key, self.evaluate(expression, depth + 1, true));
        }
        output
    }

    fn call_args(
        &mut self,
        args: &[Expr],
        definition: &crate::library::LibraryCall,
        depth: usize,
    ) -> IndexMap<String, Value> {
        let mut output = self.evaluate_args_for(args, &definition.params, depth);
        let keys: Vec<String> = output.keys().cloned().collect();
        for key in keys {
            if output
                .get(&key)
                .is_some_and(|value| matches!(value, Value::Null))
            {
                let optional = definition.param(&key).is_some_and(|param| !param.required);
                if optional {
                    output.shift_remove(&key);
                }
            }
        }
        output
    }

    fn misses_required(
        &self,
        args: &IndexMap<String, Value>,
        definition: &crate::library::LibraryCall,
    ) -> bool {
        definition.params.iter().any(|param| {
            param.required
                && args.get(&param.name).is_none_or(Value::is_nullish)
                && param.default.is_none()
        })
    }

    fn call_function(
        &mut self,
        name: &str,
        definition: &crate::library::LibraryCall,
        args: &[Expr],
        depth: usize,
    ) -> Value {
        let raw = self.call_args(args, definition, depth);
        if self.misses_required(&raw, definition) {
            return Value::Null;
        }
        let object = Value::object(raw.clone());
        let (checked, messages) = check_runtime_value(
            self.library,
            self.partial,
            &object,
            &definition.params_schema,
            name,
            "",
            ValidationTarget::Argument,
        );
        for error in messages {
            self.report_runtime(format!("@{name}: {}", error.message));
        }
        let checked = match checked {
            Checked::Value(value) => value,
            Checked::Invalid => return Value::Null,
        };
        let arguments = match checked.as_object() {
            Some(object) => object.clone(),
            None => raw,
        };
        let Some(host) = self.host_function else {
            self.report_runtime(format!("@{name}: no implementation registered"));
            return Value::Null;
        };
        let result = match host(name, &arguments) {
            Ok(value) => value,
            Err(message) => {
                self.report_runtime(format!("@{name} threw: {message}"));
                return Value::Null;
            }
        };
        if let Some(returns) = &definition.returns {
            let (checked, messages) = check_runtime_value(
                self.library,
                self.partial,
                &result,
                returns,
                name,
                "/returns",
                ValidationTarget::Argument,
            );
            for error in messages {
                self.report_runtime(format!("@{name}: {}", error.message));
            }
            return match checked {
                Checked::Value(value) if !value.is_undefined() => value,
                _ => Value::Null,
            };
        }
        result
    }

    fn custom_action(
        &mut self,
        name: &str,
        definition: &crate::library::LibraryCall,
        args: &[Expr],
        depth: usize,
    ) -> Value {
        let raw = self.call_args(args, definition, depth);
        if self.misses_required(&raw, definition) {
            return empty_plan();
        }
        let object = Value::object(raw.clone());
        let (checked, messages) = check_runtime_value(
            self.library,
            self.partial,
            &object,
            &definition.params_schema,
            name,
            "",
            ValidationTarget::Argument,
        );
        for error in messages {
            self.report_runtime(format!("@{name}: {}", error.message));
        }
        let params = match checked {
            Checked::Value(value) => match value.as_object() {
                Some(object) => object.clone(),
                None => return empty_plan(),
            },
            Checked::Invalid => return empty_plan(),
        };
        Value::Plan(Arc::new(ActionPlan {
            steps: vec![ActionStep::CustomAction {
                name: Arc::from(name),
                params,
            }],
        }))
    }

    fn evaluate_component(
        &mut self,
        name: &str,
        args: &[Expr],
        component_id: Option<&str>,
        depth: usize,
        schema_context: bool,
    ) -> Value {
        let Some(component) = self.library.component(name) else {
            return Value::Null;
        };
        let params = component.params.clone();
        let mut props: IndexMap<String, Value> = IndexMap::new();
        for index in 0..args.len().min(params.len()) {
            let key = params[index].name.clone();
            let expression = &args[index];
            if let Expr::StateRef(state_name) = expression {
                if schema_context {
                    if self.library.is_bindable(name, &key) {
                        props.insert(
                            key,
                            Value::Binding(Arc::new(Binding {
                                target: Arc::from(state_name.as_str()),
                                expression: Arc::new(Expr::StateRef("$value".to_owned())),
                            })),
                        );
                    } else {
                        props.insert(key, self.get_state(state_name));
                    }
                } else {
                    props.insert(key, Value::Expression(Arc::new(expression.clone())));
                }
            } else {
                let value = self.evaluate(expression, depth + 1, schema_context);
                props.insert(key, value);
            }
        }
        if schema_context {
            let keys: Vec<String> = props.keys().cloned().collect();
            for key in keys {
                let value = props.get(&key).cloned().unwrap_or(Value::Null);
                let evaluated = match value {
                    Value::Element(element) => {
                        Value::Element(self.evaluate_element_inline(&element, depth + 1))
                    }
                    Value::Array(items) => Value::array(
                        items
                            .iter()
                            .map(|item| match item {
                                Value::Element(element) => {
                                    Value::Element(self.evaluate_element_inline(element, depth + 1))
                                }
                                other => other.clone(),
                            })
                            .collect(),
                    ),
                    other => other,
                };
                props.insert(key, evaluated);
            }
        }
        Value::Element(Arc::new(ElementNode {
            statement_id: None,
            component_id: component_id.map(Into::into),
            type_name: Arc::from(name),
            props,
            partial: false,
            has_dynamic_props: true,
        }))
    }

    // ------------------------------------------------------------------
    // Actions
    // ------------------------------------------------------------------

    fn evaluate_action_call(&mut self, name: &str, args: &[Expr], depth: usize) -> Value {
        match name {
            "Action" => {
                let list = match args.first() {
                    Some(expression) => self.evaluate(expression, depth + 1, false),
                    None => Value::array(Vec::new()),
                };
                let steps = match list.as_array() {
                    Some(items) => flatten_plans(items),
                    None => Vec::new(),
                };
                Value::Plan(Arc::new(ActionPlan { steps }))
            }
            "ToAssistant" => {
                let params = ["message", "context"];
                let mut values = IndexMap::new();
                for (index, argument) in args.iter().enumerate().take(params.len()) {
                    values.insert(
                        params[index].to_owned(),
                        self.evaluate(argument, depth + 1, false),
                    );
                }
                let message = values.get("message").cloned().unwrap_or(Value::Undefined);
                let context = values.get("context").cloned().unwrap_or(Value::Undefined);
                let message = if message.is_nullish() {
                    String::new()
                } else {
                    js::to_js_string(&message)
                };
                Value::Plan(Arc::new(ActionPlan {
                    steps: vec![ActionStep::ContinueConversation {
                        message: Value::string(message),
                        context: if context.is_nullish() {
                            None
                        } else {
                            Some(context)
                        },
                    }],
                }))
            }
            "OpenUrl" => {
                let url = match args.first() {
                    Some(expression) => self.evaluate(expression, depth + 1, false),
                    None => Value::Null,
                };
                let url = if url.is_nullish() {
                    String::new()
                } else {
                    js::to_js_string(&url)
                };
                Value::Plan(Arc::new(ActionPlan {
                    steps: vec![ActionStep::OpenUrl { url }],
                }))
            }
            "Run" => {
                let Some(Expr::Reference(target)) = args.first() else {
                    return empty_plan();
                };
                let ref_type = match self.kinds.get(target.as_str()) {
                    Some(StatementKind::Query) => RunRefType::Query,
                    Some(StatementKind::Mutation) => RunRefType::Mutation,
                    _ => return empty_plan(),
                };
                Value::Plan(Arc::new(ActionPlan {
                    steps: vec![ActionStep::Run {
                        statement_id: Arc::from(target.as_str()),
                        ref_type,
                    }],
                }))
            }
            "Set" => {
                if args.len() < 2 {
                    return empty_plan();
                }
                let Expr::StateRef(target) = &args[0] else {
                    return empty_plan();
                };
                Value::Plan(Arc::new(ActionPlan {
                    steps: vec![ActionStep::Set {
                        target: Arc::from(target.as_str()),
                        value: Arc::new(args[1].clone()),
                    }],
                }))
            }
            "Reset" => {
                let targets: Vec<_> = args
                    .iter()
                    .filter_map(|argument| match argument {
                        Expr::StateRef(target) => Some(Arc::from(target.as_str())),
                        _ => None,
                    })
                    .collect();
                if targets.is_empty() {
                    return empty_plan();
                }
                Value::Plan(Arc::new(ActionPlan {
                    steps: vec![ActionStep::Reset { targets }],
                }))
            }
            _ => empty_plan(),
        }
    }

    // ------------------------------------------------------------------
    // @Each
    // ------------------------------------------------------------------

    fn evaluate_each(&mut self, args: &[Expr], depth: usize, schema_context: bool) -> Value {
        if args.len() < 3 {
            return Value::array(Vec::new());
        }
        let list = self.evaluate(&args[0], depth + 1, schema_context);
        let Some(items) = list.as_array() else {
            return Value::array(Vec::new());
        };
        let variable = match &args[1] {
            Expr::Reference(name) => name.clone(),
            Expr::String(name) => name.clone(),
            Expr::Cached(value) => value.as_str().map(str::to_owned).unwrap_or_default(),
            _ => String::new(),
        };
        if variable.is_empty() {
            return Value::array(Vec::new());
        }
        let template = &args[2];
        let mut output = Vec::with_capacity(items.len());
        for item in items {
            let substituted = self.substitute_ref(template, &variable, item, depth + 1);
            let previous = self.extra_scope.insert(variable.clone(), item.clone());
            let result = self.evaluate(&substituted, depth + 1, schema_context);
            match previous {
                Some(previous) => {
                    self.extra_scope.insert(variable.clone(), previous);
                }
                None => {
                    self.extra_scope.shift_remove(&variable);
                }
            }
            let result = if schema_context {
                match result {
                    Value::Element(element) => {
                        Value::Element(self.evaluate_element_inline(&element, depth + 1))
                    }
                    other => other,
                }
            } else {
                result
            };
            output.push(result);
        }
        Value::array(output)
    }

    fn substitute_ref(
        &mut self,
        expression: &Expr,
        name: &str,
        value: &Value,
        depth: usize,
    ) -> Expr {
        self.substitute_ref_scoped(expression, name, value, None, depth)
    }

    /// Substitutes `name` outside a nested `@Each` template, whose own loop
    /// variable (`shadow`) must keep its binding (language.md §3.5).
    fn substitute_ref_scoped(
        &mut self,
        expression: &Expr,
        name: &str,
        value: &Value,
        shadow: Option<&str>,
        depth: usize,
    ) -> Expr {
        if !self.charge() || depth >= NESTING_LIMIT {
            if depth >= NESTING_LIMIT {
                self.depth_failure();
            }
            return Expr::Null;
        }
        match expression {
            Expr::Reference(reference) if reference == name => {
                if shadow == Some(reference.as_str()) {
                    expression.clone()
                } else {
                    Expr::Cached(Arc::new(value.clone()))
                }
            }
            Expr::Member { object, field } => {
                let object = self.substitute_ref_scoped(object, name, value, shadow, depth + 1);
                match &object {
                    Expr::Cached(cached) => {
                        let member = js::member(cached, field);
                        Expr::Cached(Arc::new(member))
                    }
                    _ => Expr::Member {
                        object: Box::new(object),
                        field: field.clone(),
                    },
                }
            }
            Expr::Index { object, index } => {
                let object_value =
                    self.substitute_ref_scoped(object, name, value, shadow, depth + 1);
                let index_value = self.substitute_ref_scoped(index, name, value, shadow, depth + 1);
                match (&object_value, &index_value) {
                    (Expr::Cached(cached), Expr::Cached(key)) => {
                        let result = self.index(cached, key);
                        Expr::Cached(Arc::new(result))
                    }
                    _ => Expr::Index {
                        object: Box::new(object_value),
                        index: Box::new(index_value),
                    },
                }
            }
            Expr::Array(values) => Expr::Array(
                values
                    .iter()
                    .map(|element| {
                        self.substitute_ref_scoped(element, name, value, shadow, depth + 1)
                    })
                    .collect(),
            ),
            Expr::Object(entries) => Expr::Object(
                entries
                    .iter()
                    .map(|(key, value_expr)| {
                        (
                            key.clone(),
                            self.substitute_ref_scoped(value_expr, name, value, shadow, depth + 1),
                        )
                    })
                    .collect(),
            ),
            Expr::Call {
                name: call,
                args,
                prefixed,
                component_id,
            } if call == "Each" && args.len() >= 3 => {
                // The second argument is a binding name, not a reference; the
                // template is evaluated under the nested loop variable.
                let mut next = Vec::with_capacity(args.len());
                next.push(self.substitute_ref_scoped(&args[0], name, value, shadow, depth + 1));
                next.push(args[1].clone());
                let inner = match &args[1] {
                    Expr::Reference(variable) | Expr::String(variable) => Some(variable.as_str()),
                    Expr::Cached(variable) => variable.as_str(),
                    _ => None,
                };
                next.push(self.substitute_ref_scoped(&args[2], name, value, inner, depth + 1));
                for argument in &args[3..] {
                    next.push(self.substitute_ref_scoped(argument, name, value, shadow, depth + 1));
                }
                Expr::Call {
                    name: call.clone(),
                    args: next,
                    prefixed: *prefixed,
                    component_id: component_id.clone(),
                }
            }
            Expr::Call {
                name: call,
                args,
                prefixed,
                component_id,
            } => Expr::Call {
                name: call.clone(),
                args: args
                    .iter()
                    .map(|argument| {
                        self.substitute_ref_scoped(argument, name, value, shadow, depth + 1)
                    })
                    .collect(),
                prefixed: *prefixed,
                component_id: component_id.clone(),
            },
            Expr::Binary { op, left, right } => Expr::Binary {
                op: *op,
                left: Box::new(self.substitute_ref_scoped(left, name, value, shadow, depth + 1)),
                right: Box::new(self.substitute_ref_scoped(right, name, value, shadow, depth + 1)),
            },
            Expr::Unary { op, operand } => Expr::Unary {
                op: *op,
                operand: Box::new(self.substitute_ref_scoped(
                    operand,
                    name,
                    value,
                    shadow,
                    depth + 1,
                )),
            },
            Expr::Ternary {
                condition,
                then_branch,
                else_branch,
            } => Expr::Ternary {
                condition: Box::new(self.substitute_ref_scoped(
                    condition,
                    name,
                    value,
                    shadow,
                    depth + 1,
                )),
                then_branch: Box::new(self.substitute_ref_scoped(
                    then_branch,
                    name,
                    value,
                    shadow,
                    depth + 1,
                )),
                else_branch: Box::new(self.substitute_ref_scoped(
                    else_branch,
                    name,
                    value,
                    shadow,
                    depth + 1,
                )),
            },
            Expr::Assign {
                target,
                value: assigned,
            } => Expr::Assign {
                target: target.clone(),
                value: Box::new(self.substitute_ref_scoped(
                    assigned,
                    name,
                    value,
                    shadow,
                    depth + 1,
                )),
            },
            other => other.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recursion {
    Tree,
    Inline,
}

fn empty_plan() -> Value {
    Value::Plan(Arc::new(ActionPlan { steps: Vec::new() }))
}

fn idle_mutation_value() -> Value {
    let mut object = IndexMap::new();
    object.insert("status".to_owned(), Value::string("idle"));
    object.insert("data".to_owned(), Value::Null);
    object.insert("error".to_owned(), Value::Null);
    Value::object(object)
}

/// An own-property read: array index/length, string code unit/length, object
/// key. Inherited names never resolve (there is no prototype chain).
fn read_property(value: &Value, key: &str) -> Value {
    match value {
        Value::Array(items) => {
            if key == "length" {
                return Value::Number(items.len() as f64);
            }
            match array_index(key) {
                Some(index) => items.get(index).cloned().unwrap_or(Value::Undefined),
                None => Value::Undefined,
            }
        }
        Value::String(text) => {
            if key == "length" {
                return Value::Number(js::utf16_len(text) as f64);
            }
            match array_index(key) {
                Some(index) if index < js::utf16_len(text) => {
                    match text.encode_utf16().nth(index) {
                        Some(unit) => match char::from_u32(u32::from(unit)) {
                            Some(character) => Value::string(character.to_string()),
                            None => Value::Undefined,
                        },
                        None => Value::Undefined,
                    }
                }
                _ => Value::Undefined,
            }
        }
        Value::Object(map) => map.get(key).cloned().unwrap_or(Value::Undefined),
        Value::Element(element) => match key {
            "typeName" => Value::string(element.type_name.to_string()),
            "partial" => Value::Bool(element.partial),
            "hasDynamicProps" => Value::Bool(element.has_dynamic_props),
            "statementId" => element
                .statement_id
                .as_ref()
                .map_or(Value::Undefined, |id| Value::string(id.to_string())),
            "componentId" => element
                .component_id
                .as_ref()
                .map_or(Value::Undefined, |id| Value::string(id.to_string())),
            _ => Value::Undefined,
        },
        _ => Value::Undefined,
    }
}

fn array_index(key: &str) -> Option<usize> {
    if key.is_empty() || key.len() > 10 || (key.len() > 1 && key.starts_with('0')) {
        return None;
    }
    if !key.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    key.parse::<usize>().ok()
}

fn flatten_plans(values: &[Value]) -> Vec<ActionStep> {
    let mut steps = Vec::new();
    for value in values {
        if let Value::Plan(plan) = value {
            steps.extend(plan.steps.iter().cloned());
        }
    }
    steps
}

/// Mirrors upstream `stateDefault`: a default expression that calls anything
/// other than a built-in function evaluates to null, and plain arrays and
/// objects are checked entry by entry.
fn state_default_expr(expression: &Expr, library: &Library) -> Expr {
    match expression {
        Expr::Array(items) => Expr::Array(
            items
                .iter()
                .map(|item| state_default_expr(item, library))
                .collect(),
        ),
        Expr::Object(entries) => Expr::Object(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), state_default_expr(value, library)))
                .collect(),
        ),
        // A component value materializes to an element node, which upstream
        // `stateDefault` returns as-is. Only nested component calls are nulled.
        _ if is_component_call(expression, library) => expression.clone(),
        _ if only_builtin_functions(expression, library) => expression.clone(),
        _ => Expr::Null,
    }
}

/// True when the expression is a call to a catalog component.
fn is_component_call(expression: &Expr, library: &Library) -> bool {
    matches!(expression, Expr::Call { name, .. } if library.component(name).is_some())
}

/// True when every call in the expression is a built-in function.
///
/// A component call nested inside an expression is not a built-in, so the
/// enclosing expression evaluates to null.
fn only_builtin_functions(expression: &Expr, library: &Library) -> bool {
    match expression {
        Expr::Call { name, args, .. } => {
            if library.component(name).is_some() {
                return false;
            }
            if !matches!(builtins::lookup(name), Some(definition) if definition.kind == BuiltinKind::Function)
            {
                return false;
            }
            args.iter().all(|arg| only_builtin_functions(arg, library))
        }
        Expr::Array(items) => items
            .iter()
            .all(|item| only_builtin_functions(item, library)),
        Expr::Object(entries) => entries
            .values()
            .all(|value| only_builtin_functions(value, library)),
        Expr::Binary { left, right, .. } => {
            only_builtin_functions(left, library) && only_builtin_functions(right, library)
        }
        Expr::Unary { operand, .. } => only_builtin_functions(operand, library),
        Expr::Ternary {
            condition,
            then_branch,
            else_branch,
        } => {
            only_builtin_functions(condition, library)
                && only_builtin_functions(then_branch, library)
                && only_builtin_functions(else_branch, library)
        }
        Expr::Member { object, .. } => only_builtin_functions(object, library),
        Expr::Index { object, index } => {
            only_builtin_functions(object, library) && only_builtin_functions(index, library)
        }
        Expr::Assign { value, .. } => only_builtin_functions(value, library),
        _ => true,
    }
}

fn collect_state_names(expression: &Expr, out: &mut Vec<String>, seen: &mut BTreeSet<String>) {
    let mut stack = vec![expression];
    while let Some(current) = stack.pop() {
        match current {
            Expr::StateRef(name) => {
                if seen.insert(name.clone()) {
                    out.push(name.clone());
                }
            }
            Expr::Assign { target, value } => {
                if seen.insert(target.clone()) {
                    out.push(target.clone());
                }
                stack.push(value);
            }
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
            _ => {}
        }
    }
}
