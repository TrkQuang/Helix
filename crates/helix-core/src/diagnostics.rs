//! Source spans and bounded diagnostic collection.

/// A human-readable source position alongside byte offset.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SourcePos {
    /// Zero-based UTF-8 byte offset.
    pub offset: usize,
    /// One-based line number.
    pub line: u32,
    /// One-based column number.
    pub column: u32,
}

/// A half-open UTF-8 byte range `[start, end)` inside a source string.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    /// Inclusive starting byte offset.
    pub start: usize,
    /// Exclusive ending byte offset.
    pub end: usize,
}

impl Span {
    /// Creates a span from byte offsets.
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Returns the byte length of the span (`0` if inverted).
    pub fn len(self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Returns `true` if `start >= end`.
    pub fn is_empty(self) -> bool {
        self.start >= self.end
    }

    /// Returns the smallest span covering both `self` and `other`.
    #[must_use]
    pub fn merge(self, other: Span) -> Span {
        Self::new(self.start.min(other.start), self.end.max(other.end))
    }

    /// Safely slices `source` for this span, returning `None` for inverted,
    /// out-of-bounds, or non-UTF-8-boundary offsets.
    pub fn slice(self, source: &str) -> Option<&str> {
        if self.start > self.end {
            return None;
        }
        source.get(self.start..self.end)
    }
}

/// Severity of an engine diagnostic.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Severity {
    /// Recoverable or fatal error condition.
    Error,
    /// Non-fatal spec violation or deprecation notice.
    Warning,
    /// Informational diagnostic message.
    Info,
}

/// Subsystem emitting a diagnostic.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Subsystem {
    /// Core primitives (`helix-core`).
    Core,
    /// HTML tokenizer and tree builder (`helix-html`).
    Html,
    /// Document Object Model (`helix-dom`).
    Dom,
    /// CSS tokenizer and parser (`helix-css`).
    Css,
    /// Style cascade and matching (`helix-style`).
    Style,
    /// Layout computation (`helix-layout`).
    Layout,
    /// Display list and software rasterization (`helix-paint`).
    Paint,
    /// GPU compositing (`helix-gpu`).
    Gpu,
    /// JavaScript runtime (`helix-js`).
    Js,
    /// HTTP/TLS networking (`helix-network`).
    Network,
    /// Fetch lifecycle (`helix-fetch`).
    Fetch,
    /// Origin, CORS, CSP, and sandboxing (`helix-security`).
    Security,
    /// Persistent storage (`helix-storage`).
    Storage,
}

/// A structured non-fatal diagnostic emitted during parsing, layout, or execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Subsystem that produced the diagnostic.
    pub subsystem: Subsystem,
    /// Diagnostic severity.
    pub severity: Severity,
    /// Stable short diagnostic identifier (e.g. `"html.unexpected-eof"`).
    pub code: &'static str,
    /// Human-readable description.
    pub message: String,
    /// Optional source span where the condition occurred.
    pub span: Option<Span>,
}

/// A memory-bounded collector for engine diagnostics.
#[derive(Clone, Debug)]
pub struct DiagnosticSink {
    entries: Vec<Diagnostic>,
    max_entries: usize,
    dropped_count: usize,
}

impl DiagnosticSink {
    /// Creates a sink storing at most `max_entries` diagnostics.
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            max_entries,
            dropped_count: 0,
        }
    }

    /// Records a diagnostic, incrementing `dropped_count` if at capacity.
    pub fn record(&mut self, diagnostic: Diagnostic) {
        if self.entries.len() < self.max_entries {
            self.entries.push(diagnostic);
        } else {
            self.dropped_count += 1;
        }
    }

    /// Returns all retained diagnostics.
    pub fn entries(&self) -> &[Diagnostic] {
        &self.entries
    }

    /// Returns the number of diagnostics dropped after hitting `max_entries`.
    pub fn dropped_count(&self) -> usize {
        self.dropped_count
    }

    /// Merges another sink's retained entries and dropped count into `self` while respecting `max_entries`.
    pub fn merge_from(&mut self, other: &Self) {
        for entry in &other.entries {
            self.record(entry.clone());
        }
        self.dropped_count = self.dropped_count.saturating_add(other.dropped_count);
    }

    /// Returns total diagnostics observed (retained + dropped).
    pub fn total_count(&self) -> usize {
        self.entries.len() + self.dropped_count
    }

    /// Returns `true` if any retained diagnostic has [`Severity::Error`].
    pub fn has_errors(&self) -> bool {
        self.entries.iter().any(|d| d.severity == Severity::Error)
    }

    /// Clears retained entries and resets the dropped counter.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.dropped_count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_slice_is_bounds_and_utf8_safe() {
        let s = "hi🦀!";
        assert_eq!(Span::new(0, 2).slice(s), Some("hi"));
        assert_eq!(Span::new(2, 6).slice(s), Some("🦀"));
        assert_eq!(Span::new(2, 4).slice(s), None); // inside UTF-8 char
        assert_eq!(Span::new(5, 2).slice(s), None); // inverted
        assert_eq!(Span::new(0, 99).slice(s), None); // out of bounds
        assert_eq!(Span::new(2, 2).slice(s), Some(""));
    }

    #[test]
    fn span_merge_covers_both_spans() {
        let a = Span::new(4, 10);
        let b = Span::new(2, 7);
        assert_eq!(a.merge(b), Span::new(2, 10));
        assert_eq!(b.merge(a).len(), 8);
        assert!(Span::new(5, 3).is_empty());
    }

    #[test]
    fn sink_enforces_capacity_and_tracks_dropped_entries() {
        let mut sink = DiagnosticSink::new(2);
        let make = |severity, code| Diagnostic {
            subsystem: Subsystem::Html,
            severity,
            code,
            message: String::from("msg"),
            span: None,
        };

        sink.record(make(Severity::Warning, "w1"));
        assert!(!sink.has_errors());
        sink.record(make(Severity::Error, "e1"));
        sink.record(make(Severity::Info, "i1"));

        assert_eq!(sink.entries().len(), 2);
        assert_eq!(sink.dropped_count(), 1);
        assert_eq!(sink.total_count(), 3);
        assert!(sink.has_errors());

        sink.clear();
        assert_eq!(sink.entries(), []);
        assert_eq!(sink.dropped_count(), 0);
        assert_eq!(sink.total_count(), 0);
        assert!(!sink.has_errors());
    }
}
