//! Structured errors and diagnostics.
//!
//! Error codes and the wire shape follow `spec/language.md` section 8. The
//! native port adds `depth-limit` and `size-limit` for enforced resource
//! limits.

use std::error::Error;
use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error as ThisError;

/// Where an error came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum OpenUiErrorSource {
    /// The batch or streaming parser.
    Parser,
    /// The evaluator or materializer.
    Runtime,
    /// A `Query` tool call.
    Query,
    /// A `Mutation` tool call.
    Mutation,
}

impl OpenUiErrorSource {
    /// The wire name of the source.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Parser => "parser",
            Self::Runtime => "runtime",
            Self::Query => "query",
            Self::Mutation => "mutation",
        }
    }
}

impl fmt::Display for OpenUiErrorSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Every diagnostic code defined by the language and the native safety limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum OpenUiErrorCode {
    /// A component is not registered in the library.
    UnknownComponent,
    /// A required prop is absent.
    MissingRequired,
    /// A required prop is null.
    NullRequired,
    /// An argument does not match the prop's type or enum.
    TypeMismatch,
    /// More arguments were passed than the component has props.
    ExcessArgs,
    /// `Query` or `Mutation` appeared in a value position.
    InlineReserved,
    /// A `@Name` call is not a built-in, action, or custom function.
    UnknownFunction,
    /// Queries read each other's results.
    QueryCycle,
    /// No usable entry statement.
    NoRoot,
    /// The response has text but yields no statements.
    ParseFailed,
    /// The parser itself failed.
    ParseException,
    /// Evaluating an expression failed.
    RuntimeError,
    /// A component renderer failed.
    RenderError,
    /// A tool name is not registered with the host.
    ToolNotFound,
    /// A tool call failed.
    ToolError,
    /// An MCP tool call failed.
    McpError,
    /// The nesting depth limit was exceeded.
    DepthLimit,
    /// A resource or input size limit was exceeded.
    SizeLimit,
}

impl OpenUiErrorCode {
    /// The wire string for this code.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownComponent => "unknown-component",
            Self::MissingRequired => "missing-required",
            Self::NullRequired => "null-required",
            Self::TypeMismatch => "type-mismatch",
            Self::ExcessArgs => "excess-args",
            Self::InlineReserved => "inline-reserved",
            Self::UnknownFunction => "unknown-function",
            Self::QueryCycle => "query-cycle",
            Self::NoRoot => "no-root",
            Self::ParseFailed => "parse-failed",
            Self::ParseException => "parse-exception",
            Self::RuntimeError => "runtime-error",
            Self::RenderError => "render-error",
            Self::ToolNotFound => "tool-not-found",
            Self::ToolError => "tool-error",
            Self::McpError => "mcp-error",
            Self::DepthLimit => "depth-limit",
            Self::SizeLimit => "size-limit",
        }
    }

    /// Whether this error prevents anything from rendering.
    ///
    /// `no-root` is fatal unless a fallback entry renders, which the parser
    /// decides; callers pass that case explicitly through [`ErrorSeverity`].
    pub fn is_fatal(self) -> bool {
        matches!(self, Self::ParseFailed | Self::ParseException)
    }
}

impl fmt::Display for OpenUiErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The severity of an error. Errors without a severity are recoverable and
/// render the rest of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ErrorSeverity {
    /// The page renders through this problem.
    Warning,
}

/// One structured diagnostic, in the wire shape of `spec/language.md` §8.3.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenUiError {
    /// The subsystem that produced the error.
    pub source: OpenUiErrorSource,
    /// The diagnostic code.
    pub code: OpenUiErrorCode,
    /// The statement the error points at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement_id: Option<String>,
    /// The component involved, when any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    /// The JSON-pointer-like path inside the component.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// A human- and model-readable message.
    pub message: String,
    /// A short hint: a prop-name signature or the available names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Set to `warning` for non-fatal `no-root`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<ErrorSeverity>,
    /// The tool name for query and mutation errors.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
}

impl OpenUiError {
    /// Creates a parser error.
    pub fn parser(code: OpenUiErrorCode, message: impl Into<String>) -> Self {
        Self::new(OpenUiErrorSource::Parser, code, message)
    }

    /// Creates a runtime error.
    pub fn runtime(code: OpenUiErrorCode, message: impl Into<String>) -> Self {
        Self::new(OpenUiErrorSource::Runtime, code, message)
    }

    /// Creates an error from explicit parts.
    pub fn new(
        source: OpenUiErrorSource,
        code: OpenUiErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            source,
            code,
            statement_id: None,
            component: None,
            path: None,
            message: message.into(),
            hint: None,
            severity: None,
            tool_name: None,
        }
    }

    /// Attaches the statement id.
    pub fn with_statement_id(mut self, statement_id: impl Into<String>) -> Self {
        self.statement_id = Some(statement_id.into());
        self
    }

    /// Attaches the component name.
    pub fn with_component(mut self, component: impl Into<String>) -> Self {
        self.component = Some(component.into());
        self
    }

    /// Attaches the prop path.
    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Attaches a hint.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Attaches the tool name.
    pub fn with_tool_name(mut self, tool_name: impl Into<String>) -> Self {
        self.tool_name = Some(tool_name.into());
        self
    }

    /// Marks the error as a non-fatal warning.
    pub fn as_warning(mut self) -> Self {
        self.severity = Some(ErrorSeverity::Warning);
        self
    }

    /// Whether this error is a warning the page renders through.
    pub fn is_warning(&self) -> bool {
        self.severity == Some(ErrorSeverity::Warning) || !self.code.is_fatal()
    }
}

impl fmt::Display for OpenUiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)?;
        if let Some(hint) = &self.hint {
            write!(formatter, " ({hint})")?;
        }
        Ok(())
    }
}

impl Error for OpenUiError {}

/// A library definition error, produced while validating a `LibrarySpec` or
/// while extending a library.
#[derive(Clone, Debug, PartialEq, Eq, ThisError)]
#[non_exhaustive]
pub enum OpenUiLibraryError {
    /// A component, function, or action name is invalid.
    #[error("invalid OpenUI name {name:?}")]
    InvalidName {
        /// The offending name.
        name: String,
    },
    /// A built-in, reserved, or otherwise unavailable name was used.
    #[error("name {name:?} is reserved")]
    ReservedName {
        /// The offending name.
        name: String,
    },
    /// A component is defined twice.
    #[error("duplicate component {name:?}")]
    DuplicateComponent {
        /// The component name.
        name: String,
    },
    /// A function is defined twice.
    #[error("duplicate function {name:?}")]
    DuplicateFunction {
        /// The function name.
        name: String,
    },
    /// An action is defined twice.
    #[error("duplicate action {name:?}")]
    DuplicateAction {
        /// The action name.
        name: String,
    },
    /// A required prop follows an optional prop.
    #[error("component {component:?}: required prop {prop:?} follows an optional prop")]
    RequiredAfterOptional {
        /// The component name.
        component: String,
        /// The offending prop.
        prop: String,
    },
    /// The root component is not registered.
    #[error("root component {name:?} is not registered")]
    UnknownRoot {
        /// The root name.
        name: String,
    },
    /// A component group names a component that is not registered.
    #[error("component group {group:?} names unknown component {component:?}")]
    UnknownGroupComponent {
        /// The group name.
        group: String,
        /// The component name.
        component: String,
    },
    /// A component removal would remove the root or the only type a slot
    /// accepts.
    #[error("{message}")]
    UnsafeRemoval {
        /// Explanation of the conflict.
        message: String,
    },
    /// The library's schema is structurally invalid.
    #[error("{message}")]
    InvalidSchema {
        /// Explanation of the problem.
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_use_wire_names() {
        assert_eq!(
            OpenUiErrorCode::UnknownComponent.as_str(),
            "unknown-component"
        );
        assert_eq!(
            serde_json::to_string(&OpenUiErrorCode::MissingRequired).expect("serialize"),
            "\"missing-required\""
        );
        assert_eq!(OpenUiErrorCode::McpError.as_str(), "mcp-error");
    }

    #[test]
    fn error_serializes_the_spec_shape() {
        let error = OpenUiError::parser(
            OpenUiErrorCode::MissingRequired,
            "missing required field \"/labels\"",
        )
        .with_statement_id("chart")
        .with_component("BarChart")
        .with_path("/labels")
        .with_hint("Signature: BarChart(labels*, series*)");
        let json = serde_json::to_value(&error).expect("serialize");
        assert_eq!(json["source"], "parser");
        assert_eq!(json["code"], "missing-required");
        assert_eq!(json["statementId"], "chart");
        assert_eq!(json["component"], "BarChart");
        assert_eq!(json["path"], "/labels");
        assert!(json.get("severity").is_none());
    }

    #[test]
    fn warning_severity_is_serialized() {
        let error = OpenUiError::parser(OpenUiErrorCode::NoRoot, "no root").as_warning();
        let json = serde_json::to_value(&error).expect("serialize");
        assert_eq!(json["severity"], "warning");
    }
}
