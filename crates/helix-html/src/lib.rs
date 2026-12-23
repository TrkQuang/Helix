//! Independent WHATWG HTML Living Standard (§13.2) parser for Helix Engine.
//!
//! Architecture:
//! - [`tokenizer`]: State-machine tokenizer emitting [`Token`]s with bounded diagnostics.
//! - [`entities`]: Complete WHATWG named & numeric character reference resolution (no regex).
//! - [`tree_sink`]: Trait boundary enabling Phase 3 `helix-dom` to plug in directly.
//! - [`document`]: Default arena-backed [`HtmlDocument`] sink (built on `helix-core::Arena`).
//! - [`tree_builder`]: Insertion-mode tree construction with adoption agency & foster parenting.

#![forbid(unsafe_code)]

pub mod document;
pub mod entities;
mod entities_table;
pub mod incremental;
pub mod token;
pub mod tokenizer;
pub mod tree_builder;
pub mod tree_sink;

use helix_core::{Diagnostic, DiagnosticSink, HelixError, ResourceLimits, Severity, Subsystem};

pub use document::{HtmlDocument, Node, NodeId, NodeKind};
pub use incremental::{IncrementalHtmlParser, ParseStep};
pub use token::{Attribute, DoctypeToken, Namespace, QuirksMode, TagToken, Token};
pub use tokenizer::{Tokenizer, TokenizerOptions, TokenizerState};
pub use tree_builder::{InsertionMode, TreeBuilder};
pub use tree_sink::TreeSink;

/// Configuration options controlling parsing behavior and resource limits.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ParseOptions {
    /// Shared DOM/diagnostic resource limits from `helix-core`.
    pub limits: ResourceLimits,
    /// Whether scripting is enabled (`<noscript>` parsing behavior).
    pub scripting_enabled: bool,
    /// Maximum UTF-8 byte length of input HTML before aborting.
    pub max_input_bytes: usize,
    /// Maximum number of tokens emitted by the tokenizer before aborting.
    pub max_tokens: usize,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            limits: ResourceLimits::default(),
            scripting_enabled: false,
            max_input_bytes: 32 * 1024 * 1024,
            max_tokens: 2_000_000,
        }
    }
}

/// Context element descriptor for WHATWG §13.4 HTML fragment parsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FragmentContext {
    /// Local element name (e.g. `"div"`, `"table"`, `"textarea"`, `"svg"`).
    pub tag_name: String,
    /// Element namespace (`Html`, `Svg`, or `MathMl`).
    pub namespace: Namespace,
}

impl FragmentContext {
    /// Creates a fragment context in the HTML namespace (ASCII-lowercased).
    pub fn html(tag_name: &str) -> Self {
        Self {
            tag_name: tag_name.to_ascii_lowercase(),
            namespace: Namespace::Html,
        }
    }

    /// Creates a fragment context with an explicit namespace.
    pub fn new(tag_name: &str, namespace: Namespace) -> Self {
        let name = if namespace == Namespace::Html {
            tag_name.to_ascii_lowercase()
        } else {
            tag_name.to_owned()
        };
        Self {
            tag_name: name,
            namespace,
        }
    }
}

/// Result returned by document parsing entry points.
#[derive(Debug)]
pub struct ParseResult<T> {
    /// The constructed document or custom [`TreeSink`].
    pub document: T,
    /// Bounded non-fatal parse errors recorded during parsing.
    pub diagnostics: DiagnosticSink,
    /// Set if parsing stopped early because a defensive resource limit was exceeded.
    pub aborted: Option<HelixError>,
}

/// Parses a complete HTML document into an [`HtmlDocument`] using default options.
pub fn parse_document(html: &str) -> ParseResult<HtmlDocument> {
    parse_document_with_options(html, ParseOptions::default())
}

/// Parses a complete HTML document into an [`HtmlDocument`] with explicit options.
pub fn parse_document_with_options(html: &str, options: ParseOptions) -> ParseResult<HtmlDocument> {
    let sink = HtmlDocument::with_limits(options.limits);
    parse_into_sink(html, sink, options)
}

/// Parses HTML directly into any [`TreeSink`] implementation (e.g. Phase 3 `helix-dom`).
pub fn parse_into_sink<S: TreeSink>(html: &str, sink: S, options: ParseOptions) -> ParseResult<S> {
    if html.len() > options.max_input_bytes {
        let mut diagnostics = DiagnosticSink::new(options.limits.max_diagnostics);
        diagnostics.record(Diagnostic {
            subsystem: Subsystem::Html,
            severity: Severity::Error,
            code: "html.input-limit-exceeded",
            message: format!(
                "input length {} exceeds limit {}",
                html.len(),
                options.max_input_bytes
            ),
            span: None,
        });
        return ParseResult {
            document: sink,
            diagnostics,
            aborted: Some(HelixError::LimitExceeded {
                resource: "html_input_bytes",
                actual: html.len(),
                limit: options.max_input_bytes,
            }),
        };
    }

    let tok_opts = TokenizerOptions {
        initial_state: TokenizerState::Data,
        last_start_tag: None,
        max_diagnostics: options.limits.max_diagnostics,
        max_tokens: options.max_tokens,
        in_foreign_content: false,
    };
    let mut tokenizer = Tokenizer::with_options(html, tok_opts);
    let mut builder = TreeBuilder::new(sink, options.limits, options.scripting_enabled);
    let mut aborted = None;

    loop {
        let token = tokenizer.next_token();
        if tokenizer.token_limit_exceeded() {
            aborted = Some(HelixError::LimitExceeded {
                resource: "html_tokens",
                actual: options.max_tokens.saturating_add(1),
                limit: options.max_tokens,
            });
            break;
        }
        let is_eof = matches!(token, Token::Eof);
        if let Err(err) = builder.process_token(token, &mut tokenizer) {
            aborted = Some(err);
            break;
        }
        if is_eof {
            break;
        }
    }

    let (document, builder_diags) = builder.finish();
    let mut diagnostics = tokenizer.into_diagnostics();
    diagnostics.merge_from(&builder_diags);

    ParseResult {
        document,
        diagnostics,
        aborted,
    }
}

/// Parses an HTML fragment per WHATWG §13.4 directly into `sink`.
///
/// Returns `(sink, synthetic_root)` where the parsed fragment nodes are the direct
/// children of `synthetic_root` (ready to be moved via [`TreeSink::reparent_children`]
/// into a `DocumentFragment`).
///
/// # Panics
///
/// Panics if the sink refuses to allocate the synthetic fragment root element
/// (for example when `max_dom_nodes` is already exhausted before parsing starts).
pub fn parse_fragment_into_sink<S: TreeSink>(
    html: &str,
    context: &FragmentContext,
    sink: S,
    options: ParseOptions,
) -> ParseResult<(S, S::Handle)> {
    if html.len() > options.max_input_bytes {
        let mut diagnostics = DiagnosticSink::new(options.limits.max_diagnostics);
        diagnostics.record(Diagnostic {
            subsystem: Subsystem::Html,
            severity: Severity::Error,
            code: "html.input-limit-exceeded",
            message: format!(
                "input length {} exceeds limit {}",
                html.len(),
                options.max_input_bytes
            ),
            span: None,
        });
        let root = sink.document();
        return ParseResult {
            document: (sink, root),
            diagnostics,
            aborted: Some(HelixError::LimitExceeded {
                resource: "html_input_bytes",
                actual: html.len(),
                limit: options.max_input_bytes,
            }),
        };
    }

    let (initial_state, last_start_tag) = if context.namespace == Namespace::Html {
        let state = match context.tag_name.as_str() {
            "title" | "textarea" => TokenizerState::Rcdata,
            "style" | "xmp" | "iframe" | "noembed" | "noframes" => TokenizerState::Rawtext,
            "script" => TokenizerState::ScriptData,
            "plaintext" => TokenizerState::Plaintext,
            "noscript" if options.scripting_enabled => TokenizerState::Rawtext,
            _ => TokenizerState::Data,
        };
        (state, Some(context.tag_name.clone()))
    } else {
        (TokenizerState::Data, None)
    };

    let (mut builder, synthetic_root) = TreeBuilder::new_fragment(
        sink,
        options.limits,
        options.scripting_enabled,
        context.clone(),
    )
    .unwrap_or_else(|err| panic!("fragment synthetic root allocation failed: {err}"));

    let tok_opts = TokenizerOptions {
        initial_state,
        last_start_tag,
        max_diagnostics: options.limits.max_diagnostics,
        max_tokens: options.max_tokens,
        in_foreign_content: context.namespace != Namespace::Html,
    };
    let mut tokenizer = Tokenizer::with_options(html, tok_opts);
    let mut aborted = None;

    loop {
        let token = tokenizer.next_token();
        if tokenizer.token_limit_exceeded() {
            aborted = Some(HelixError::LimitExceeded {
                resource: "html_tokens",
                actual: options.max_tokens.saturating_add(1),
                limit: options.max_tokens,
            });
            break;
        }
        let is_eof = matches!(token, Token::Eof);
        if let Err(err) = builder.process_token(token, &mut tokenizer) {
            aborted = Some(err);
            break;
        }
        if is_eof {
            break;
        }
    }

    let (document, builder_diags) = builder.finish();
    let mut diagnostics = tokenizer.into_diagnostics();
    diagnostics.merge_from(&builder_diags);

    ParseResult {
        document: (document, synthetic_root),
        diagnostics,
        aborted,
    }
}

/// Tokenizes `html` into a vector of [`Token`]s (including trailing [`Token::Eof`]).
pub fn tokenize(html: &str, options: TokenizerOptions) -> (Vec<Token>, DiagnosticSink) {
    let mut tokenizer = Tokenizer::with_options(html, options);
    let mut tokens = Vec::new();
    loop {
        let tok = tokenizer.next_token();
        let is_eof = matches!(tok, Token::Eof);
        tokens.push(tok);
        if is_eof || tokenizer.token_limit_exceeded() {
            break;
        }
    }
    (tokens, tokenizer.into_diagnostics())
}
