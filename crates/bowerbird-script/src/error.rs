use std::fmt;

use crate::host::{MAX_VALUE_DEPTH, nests_deeper};
use bowerbird_core::{ErrorKind, OperationError, Span, duration_words};
use rhai::{EvalAltResult, ParseError, Position};
use schemars::JsonSchema;
use serde::Serialize;

bowerbird_core::text_enum! {
    pub enum ScriptErrorKind ("script error kind") {
        /// The source does not compile.
        Syntax = "syntax",
        /// The script failed while running: a type error, a missing variable, a thrown value.
        Runtime = "runtime",
        /// The script hit one of the limits in `ScriptLimits`.
        Limit = "limit",
        /// The entry function does not exist with that number of parameters.
        MissingFunction = "missing_function",
        /// The host's input could not be turned into Rhai values.
        Input = "input",
        /// The script returned a value of the wrong shape.
        Output = "output",
    }
}

/// A script failure, located in the source where Rhai knows the spot.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, JsonSchema)]
pub struct ScriptError {
    pub kind: ScriptErrorKind,
    #[schemars(with = "bowerbird_core::FreeText")]
    pub message: String,
    /// 1-based.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// 1-based.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    /// The likely fix, for an agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<bowerbird_core::FreeText>")]
    pub hint: Option<String>,
    /// What the script threw, for a host that reads typed failures out of it.
    #[serde(skip)]
    #[schemars(skip)]
    pub thrown: Option<serde_json::Value>,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.line, self.column) {
            (Some(line), Some(column)) => write!(f, "line {line}, column {column}: ")?,
            (Some(line), None) => write!(f, "line {line}: ")?,
            _ => {}
        }
        f.write_str(&self.message)
    }
}

impl ScriptError {
    pub fn new(kind: ScriptErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            line: None,
            column: None,
            hint: None,
            thrown: None,
        }
    }

    fn at(mut self, position: Position) -> Self {
        self.line = position.line();
        self.column = position.position();
        self
    }

    fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn from_parse(error: &ParseError) -> Self {
        Self::new(ScriptErrorKind::Syntax, error.err_type().to_string()).at(error.position())
    }

    pub fn from_eval(error: EvalAltResult, wall_time: Span) -> Self {
        // Errors inside a script function arrive wrapped once per call frame; the innermost
        // one carries the position that points at the faulty line.
        let mut inner = error;
        while let EvalAltResult::ErrorInFunctionCall(.., wrapped, _)
        | EvalAltResult::ErrorInModule(_, wrapped, _) = inner
        {
            inner = *wrapped;
        }
        let position = inner.take_position();
        let message = match &inner {
            // Rhai's own signature lists every type tried.
            EvalAltResult::ErrorFunctionNotFound(signature, _)
                if signature.starts_with(|c: char| c.is_alphabetic() || c == '_') =>
            {
                let name = signature.split(" (").next().unwrap_or(signature);
                format!("no function {name} for this call")
            }
            EvalAltResult::ErrorPropertyNotFound(name, _) => format!("no field {name}"),
            _ => inner.to_string(),
        };
        let thrown = match &inner {
            EvalAltResult::ErrorRuntime(value, _) if !nests_deeper(value, MAX_VALUE_DEPTH) => {
                rhai::serde::from_dynamic(value).ok()
            }
            _ => None,
        };
        let (kind, hint) = match inner {
            EvalAltResult::ErrorParsing(..) => (ScriptErrorKind::Syntax, None),
            EvalAltResult::ErrorTooManyOperations(_) => (
                ScriptErrorKind::Limit,
                Some(
                    "too many operations: look for a loop that never ends, or do less work per call",
                ),
            ),
            EvalAltResult::ErrorStackOverflow(_) => (
                ScriptErrorKind::Limit,
                Some("calls nest too deep: replace recursion with a loop"),
            ),
            EvalAltResult::ErrorDataTooLarge(..) => (
                ScriptErrorKind::Limit,
                Some(
                    "a string, array or map grew past its size limit: build less, or filter as you go",
                ),
            ),
            EvalAltResult::ErrorTooManyVariables(_) | EvalAltResult::ErrorTooManyModules(_) => {
                (ScriptErrorKind::Limit, None)
            }
            EvalAltResult::ErrorTerminated(..) => {
                return Self::new(
                    ScriptErrorKind::Limit,
                    format!("ran longer than {}", duration_words(wall_time.to_std())),
                )
                .at(position)
                .with_hint("do less work per call, or call host functions less often");
            }
            EvalAltResult::ErrorFunctionNotFound(..) if position.is_none() => (
                ScriptErrorKind::MissingFunction,
                Some(
                    "define the entry function with exactly one parameter, e.g. `fn parse(input) { ... }`",
                ),
            ),
            EvalAltResult::ErrorModuleNotFound(..) => (
                ScriptErrorKind::Runtime,
                Some("scripts cannot import modules; use the functions the host provides"),
            ),
            _ => (ScriptErrorKind::Runtime, None),
        };
        let mut error = Self::new(kind, message).at(position);
        error.thrown = thrown;
        match hint {
            Some(hint) => error.with_hint(hint),
            None => error,
        }
    }
}

impl From<ScriptError> for OperationError {
    fn from(error: ScriptError) -> Self {
        let hint = error.hint.clone();
        // The host failing to serialize its own value is a host bug, not the caller's.
        let kind = match error.kind {
            ScriptErrorKind::Input => ErrorKind::Internal,
            _ => ErrorKind::InvalidInput,
        };
        let operation_error = OperationError::new(kind, error.to_string());
        match hint {
            Some(hint) => operation_error.with_hint(hint),
            None => operation_error,
        }
    }
}
