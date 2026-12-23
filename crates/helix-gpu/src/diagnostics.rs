//! Bounded diagnostics collector scoped to `Subsystem::Gpu`.

use helix_core::{Diagnostic, DiagnosticSink, Severity, Subsystem};

/// Bounded diagnostic log for GPU adapter selection, resource eviction, and errors.
#[derive(Debug)]
pub struct GpuDiagnostics {
    sink: DiagnosticSink,
}

impl Default for GpuDiagnostics {
    fn default() -> Self {
        Self::new(256)
    }
}

impl GpuDiagnostics {
    /// Creates a diagnostic collector retaining at most `max_entries` messages.
    pub fn new(max_entries: usize) -> Self {
        Self {
            sink: DiagnosticSink::new(max_entries),
        }
    }

    /// Records an informational diagnostic.
    pub fn info(&mut self, code: &'static str, message: impl Into<String>) {
        self.record(Severity::Info, code, message);
    }

    /// Records a warning diagnostic.
    pub fn warn(&mut self, code: &'static str, message: impl Into<String>) {
        self.record(Severity::Warning, code, message);
    }

    /// Records an error diagnostic.
    pub fn error(&mut self, code: &'static str, message: impl Into<String>) {
        self.record(Severity::Error, code, message);
    }

    /// Records a diagnostic with explicit severity.
    pub fn record(&mut self, severity: Severity, code: &'static str, message: impl Into<String>) {
        self.sink.record(Diagnostic {
            subsystem: Subsystem::Gpu,
            severity,
            code,
            message: message.into(),
            span: None,
        });
    }

    /// Returns the underlying bounded [`DiagnosticSink`].
    pub fn sink(&self) -> &DiagnosticSink {
        &self.sink
    }

    /// Returns all retained diagnostics.
    pub fn entries(&self) -> &[Diagnostic] {
        self.sink.entries()
    }

    /// Clears all retained diagnostics.
    pub fn clear(&mut self) {
        self.sink.clear();
    }
}
