//! Error types for the engine-agnostic `helix-js` abstraction.

use std::fmt;

/// Categorized failure modes produced during script compilation, execution, or job draining.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum JsErrorKind {
    /// Source failed ECMAScript parsing / syntax checks.
    SyntaxError,
    /// Uncaught JavaScript runtime exception (e.g. `TypeError`, `ReferenceError`, thrown value).
    RuntimeException,
    /// Rejected `Promise` without an attached rejection handler.
    UnhandledRejection,
    /// Preempted by monotonic wall-clock execution timeout.
    Timeout,
    /// Preempted by external cancellation token (e.g. navigation superseded or tab closed).
    Cancelled,
    /// Blocked by hard JavaScript heap memory ceiling.
    MemoryLimitExceeded,
    /// Blocked by hard JavaScript call-stack ceiling.
    StackOverflow,
    /// Blocked by a host-enforced limit (script size, nesting, microtask budget, etc.).
    LimitExceeded,
    /// Attempted to execute on a disposed [`crate::JsRealm`].
    Disposed,
    /// Underlying engine or conversion failure.
    EngineError,
}

impl JsErrorKind {
    /// Short stable label for diagnostics and logs.
    pub const fn label(self) -> &'static str {
        match self {
            Self::SyntaxError => "SyntaxError",
            Self::RuntimeException => "RuntimeException",
            Self::UnhandledRejection => "UnhandledRejection",
            Self::Timeout => "Timeout",
            Self::Cancelled => "Cancelled",
            Self::MemoryLimitExceeded => "MemoryLimitExceeded",
            Self::StackOverflow => "StackOverflow",
            Self::LimitExceeded => "LimitExceeded",
            Self::Disposed => "Disposed",
            Self::EngineError => "EngineError",
        }
    }
}

/// Structured JavaScript error carrying kind, message, optional source location, and stack trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsError {
    /// Error category.
    pub kind: JsErrorKind,
    /// Human-readable error message.
    pub message: String,
    /// Script filename or URL, if known.
    pub filename: Option<String>,
    /// Optional Web IDL / `DOMException` error name (e.g. `"TypeError"`, `"HierarchyRequestError"`).
    pub dom_name: Option<String>,
    /// Engine stack trace string, if available.
    pub stack: Option<String>,
}

impl JsError {
    /// Creates a new [`JsError`] with no location or stack trace.
    pub fn new(kind: JsErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            filename: None,
            dom_name: None,
            stack: None,
        }
    }

    /// Creates a Web IDL `TypeError` host exception.
    pub fn type_error(message: impl Into<String>) -> Self {
        Self::dom_exception("TypeError", message)
    }

    /// Creates a named Web IDL / `DOMException` host exception (e.g. `"HierarchyRequestError"`).
    pub fn dom_exception(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: JsErrorKind::RuntimeException,
            message: message.into(),
            filename: None,
            dom_name: Some(name.into()),
            stack: None,
        }
    }

    /// Attaches a Web IDL / `DOMException` error name.
    #[must_use]
    pub fn with_dom_name(mut self, name: impl Into<String>) -> Self {
        self.dom_name = Some(name.into());
        self
    }

    /// Attaches a source filename/URL.
    #[must_use]
    pub fn with_filename(mut self, filename: impl Into<String>) -> Self {
        self.filename = Some(filename.into());
        self
    }

    /// Attaches an engine stack trace.
    #[must_use]
    pub fn with_stack(mut self, stack: impl Into<String>) -> Self {
        let s = stack.into();
        if !s.is_empty() {
            self.stack = Some(s);
        }
        self
    }
}

impl fmt::Display for JsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.label(), self.message)?;
        if let Some(ref file) = self.filename {
            write!(f, " ({file})")?;
        }
        Ok(())
    }
}

impl std::error::Error for JsError {}
