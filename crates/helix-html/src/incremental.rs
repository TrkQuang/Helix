//! Incremental WHATWG HTML parser supporting pause-at-`</script>` and `document.write()`
//! insertion at the active tokenizer cursor (Phase 10 Milestone 10).

use helix_core::{Diagnostic, DiagnosticSink, HelixError, Severity, Subsystem};

use crate::token::Token;
use crate::tokenizer::{Tokenizer, TokenizerOptions, TokenizerState};
use crate::tree_builder::TreeBuilder;
use crate::tree_sink::TreeSink;
use crate::{ParseOptions, ParseResult};

/// Outcome of advancing [`IncrementalHtmlParser`] until the next parser-blocking boundary.
#[derive(Debug)]
pub enum ParseStep<H> {
    /// A non-template HTML `<script>` element closed and is ready for classification/execution.
    ScriptReady(H),
    /// End-of-file was reached and tree construction completed normally.
    Finished,
    /// Parsing stopped early because a limit was exceeded or [`IncrementalHtmlParser::cancel`] was called.
    Aborted(HelixError),
}

/// Pull-driven HTML parser that owns its input stream and yields at every closing `</script>` tag.
#[derive(Debug)]
pub struct IncrementalHtmlParser<S: TreeSink> {
    tokenizer: Tokenizer<'static>,
    builder: TreeBuilder<S>,
    options: ParseOptions,
    finished: bool,
    cancelled: bool,
    aborted: Option<HelixError>,
    pre_diagnostics: DiagnosticSink,
}

impl<S: TreeSink> IncrementalHtmlParser<S> {
    /// Constructs a new incremental parser owning `html` and targeting `sink`.
    pub fn new(html: String, sink: S, options: ParseOptions) -> Self {
        let mut pre_diagnostics = DiagnosticSink::new(options.limits.max_diagnostics);
        let (input, aborted, finished) = if html.len() > options.max_input_bytes {
            let len = html.len();
            pre_diagnostics.record(Diagnostic {
                subsystem: Subsystem::Html,
                severity: Severity::Error,
                code: "html.input-limit-exceeded",
                message: format!(
                    "input length {len} exceeds limit {}",
                    options.max_input_bytes
                ),
                span: None,
            });
            (
                String::new(),
                Some(HelixError::LimitExceeded {
                    resource: "html_input_bytes",
                    actual: len,
                    limit: options.max_input_bytes,
                }),
                true,
            )
        } else {
            (html, None, false)
        };

        let tok_opts = TokenizerOptions {
            initial_state: TokenizerState::Data,
            last_start_tag: None,
            max_diagnostics: options.limits.max_diagnostics,
            max_tokens: options.max_tokens,
            in_foreign_content: false,
        };
        let tokenizer = Tokenizer::with_options_owned(input, tok_opts);
        let builder = TreeBuilder::new(sink, options.limits, options.scripting_enabled);
        Self {
            tokenizer,
            builder,
            options,
            finished,
            cancelled: false,
            aborted,
            pre_diagnostics,
        }
    }

    /// Advances parsing until a `<script>` closes, EOF is reached, or a limit/cancellation stops it.
    pub fn step_until_script(&mut self) -> ParseStep<S::Handle> {
        if self.cancelled {
            return ParseStep::Aborted(self.aborted.clone().unwrap_or(HelixError::LimitExceeded {
                resource: "html_parse_cancelled",
                actual: 1,
                limit: 0,
            }));
        }
        if let Some(ref err) = self.aborted {
            return ParseStep::Aborted(err.clone());
        }
        if self.finished {
            return ParseStep::Finished;
        }

        loop {
            let token = self.tokenizer.next_token();
            if self.tokenizer.token_limit_exceeded() {
                let err = HelixError::LimitExceeded {
                    resource: "html_tokens",
                    actual: self.options.max_tokens.saturating_add(1),
                    limit: self.options.max_tokens,
                };
                self.aborted = Some(err.clone());
                self.finished = true;
                return ParseStep::Aborted(err);
            }
            let is_eof = matches!(token, Token::Eof);
            if let Err(err) = self.builder.process_token(token, &mut self.tokenizer) {
                self.aborted = Some(err.clone());
                self.finished = true;
                return ParseStep::Aborted(err);
            }
            if let Some(script_handle) = self.builder.take_completed_script() {
                return ParseStep::ScriptReady(script_handle);
            }
            if is_eof {
                self.finished = true;
                return ParseStep::Finished;
            }
        }
    }

    /// Splices `html` immediately at the tokenizer's active insertion cursor (for `document.write()`).
    ///
    /// # Errors
    /// Returns [`HelixError`] if the insertion point is closed/cancelled or `max_input_bytes` is exceeded.
    pub fn insert_at_insertion_point(&mut self, html: &str) -> Result<(), HelixError> {
        if self.finished || self.cancelled {
            return Err(HelixError::LimitExceeded {
                resource: "html_insertion_point_closed",
                actual: html.len(),
                limit: 0,
            });
        }
        self.tokenizer
            .insert_at_cursor(html, self.options.max_input_bytes)
    }

    /// Cancels further parsing (e.g. on navigation replacement or Stop).
    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.finished = true;
        if self.aborted.is_none() {
            self.aborted = Some(HelixError::LimitExceeded {
                resource: "html_parse_cancelled",
                actual: 1,
                limit: 0,
            });
        }
    }

    /// Swaps the underlying sink, allowing a caller to temporarily lend a `Document`
    /// out of an `Rc<RefCell<Document>>` during `step_until_script()` and restore it before JS runs.
    pub fn swap_sink(&mut self, sink: S) -> S {
        self.builder.swap_sink(sink)
    }

    /// Returns a shared reference to the active sink.
    pub const fn sink(&self) -> &S {
        self.builder.sink()
    }

    /// Returns `true` after EOF, abort, or cancellation.
    pub const fn is_finished(&self) -> bool {
        self.finished
    }

    /// Consumes the parser and returns the constructed sink, diagnostics, and any abort error.
    pub fn finish(self) -> ParseResult<S> {
        let (document, builder_diags) = self.builder.finish();
        let mut diagnostics = self.pre_diagnostics;
        diagnostics.merge_from(&self.tokenizer.into_diagnostics());
        diagnostics.merge_from(&builder_diags);
        ParseResult {
            document,
            diagnostics,
            aborted: self.aborted,
        }
    }
}
