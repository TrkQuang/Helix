//! Categorized diagnostics produced by `helix-js-runtime`.

use std::fmt;

use helix_js::{JsError, JsErrorKind};

/// Category distinguishing network, parse, compile, runtime, timeout, limit, and unsupported errors.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum JsDiagnosticKind {
    /// Failed fetching an external script resource.
    NetworkError,
    /// HTML/URL script attribute or MIME parse issue.
    ParseError,
    /// ECMAScript syntax/compilation error.
    CompilationError,
    /// Uncaught JavaScript runtime exception.
    RuntimeException,
    /// Rejected `Promise` with no rejection handler attached.
    UnhandledRejection,
    /// Preempted by wall-clock execution timeout.
    ExecutionTimeout,
    /// Aborted due to navigation cancellation or tab closure.
    Cancelled,
    /// Blocked by a hard or soft resource limit (heap, stack, script size, microtasks).
    ResourceLimitExceeded,
    /// Recognized HTML/JS feature not yet supported in Phase 9 (e.g. `type="module"`).
    UnsupportedFeature,
}

impl JsDiagnosticKind {
    /// Short stable label for logs and CLI `--js-debug`.
    pub const fn label(self) -> &'static str {
        match self {
            Self::NetworkError => "NetworkError",
            Self::ParseError => "ParseError",
            Self::CompilationError => "CompilationError",
            Self::RuntimeException => "RuntimeException",
            Self::UnhandledRejection => "UnhandledRejection",
            Self::ExecutionTimeout => "ExecutionTimeout",
            Self::Cancelled => "Cancelled",
            Self::ResourceLimitExceeded => "ResourceLimitExceeded",
            Self::UnsupportedFeature => "UnsupportedFeature",
        }
    }
}

/// Structured developer diagnostic recorded during a document's JS lifecycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsDiagnostic {
    /// Diagnostic category.
    pub kind: JsDiagnosticKind,
    /// Human-readable message.
    pub message: String,
    /// Script URL or inline label (`inline-script#0`), if known.
    pub source: Option<String>,
    /// Engine stack trace, if available.
    pub stack: Option<String>,
}

impl JsDiagnostic {
    /// Creates a new diagnostic entry.
    pub fn new(kind: JsDiagnosticKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            source: None,
            stack: None,
        }
    }

    /// Attaches a source label/URL.
    #[must_use]
    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }

    /// Converts an engine [`JsError`] into a categorized [`JsDiagnostic`].
    pub fn from_js_error(err: &JsError, fallback_source: &str) -> Self {
        let kind = match err.kind {
            JsErrorKind::SyntaxError => JsDiagnosticKind::CompilationError,
            JsErrorKind::RuntimeException | JsErrorKind::EngineError => {
                JsDiagnosticKind::RuntimeException
            }
            JsErrorKind::UnhandledRejection => JsDiagnosticKind::UnhandledRejection,
            JsErrorKind::Timeout => JsDiagnosticKind::ExecutionTimeout,
            JsErrorKind::Cancelled | JsErrorKind::Disposed => JsDiagnosticKind::Cancelled,
            JsErrorKind::MemoryLimitExceeded
            | JsErrorKind::StackOverflow
            | JsErrorKind::LimitExceeded => JsDiagnosticKind::ResourceLimitExceeded,
        };
        Self {
            kind,
            message: err.message.clone(),
            source: err
                .filename
                .clone()
                .or_else(|| Some(fallback_source.to_owned())),
            stack: err.stack.clone(),
        }
    }
}

impl fmt::Display for JsDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.kind.label(), self.message)?;
        if let Some(ref src) = self.source {
            write!(f, " ({src})")?;
        }
        Ok(())
    }
}
