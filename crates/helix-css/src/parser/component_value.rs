//! CSS Syntax Level 3 component values, simple blocks, and functions (§5.4.7–§5.4.8).

use std::fmt::Write as _;

use helix_core::{Diagnostic, DiagnosticSink, HelixError, Severity, Span, Subsystem};

use crate::limits::CssLimits;
use crate::tokenizer::{Token, TokenKind};

/// Delimiter kind enclosing a CSS simple block.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    /// `{ ... }`
    Curly,
    /// `[ ... ]`
    Square,
    /// `( ... )`
    Paren,
}

impl BlockKind {
    fn closing_kind(self) -> fn(&TokenKind) -> bool {
        match self {
            Self::Curly => |k| matches!(k, TokenKind::RightCurly),
            Self::Square => |k| matches!(k, TokenKind::RightSquare),
            Self::Paren => |k| matches!(k, TokenKind::RightParen),
        }
    }

    fn delimiters(self) -> (char, char) {
        match self {
            Self::Curly => ('{', '}'),
            Self::Square => ('[', ']'),
            Self::Paren => ('(', ')'),
        }
    }
}

/// A preserved CSS component value per CSS Syntax Level 3 §5.1.
#[derive(Clone, Debug, PartialEq)]
pub enum ComponentValue {
    /// A single preserved token.
    Token(Token),
    /// A balanced simple block (`{...}`, `[...]`, `(...)`).
    SimpleBlock {
        /// Enclosing delimiter kind.
        kind: BlockKind,
        /// Inner component values.
        values: Vec<ComponentValue>,
        /// Full byte span from opening to closing delimiter (or EOF).
        span: Span,
    },
    /// A CSS function call (`name(arguments...)`).
    Function {
        /// Function name (without trailing `(`).
        name: String,
        /// Inner argument component values.
        arguments: Vec<ComponentValue>,
        /// Full byte span from function token to closing `)` (or EOF).
        span: Span,
    },
}

impl ComponentValue {
    /// Returns the source byte span of this component value.
    pub fn span(&self) -> Span {
        match self {
            Self::Token(t) => t.span,
            Self::SimpleBlock { span, .. } | Self::Function { span, .. } => *span,
        }
    }

    /// Returns `true` if this is a whitespace token.
    pub fn is_whitespace(&self) -> bool {
        matches!(
            self,
            Self::Token(Token {
                kind: TokenKind::Whitespace,
                ..
            })
        )
    }
}

/// Cursor helper turning a flat token slice into nested [`ComponentValue`] nodes.
pub(crate) struct TokenCursor<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> TokenCursor<'a> {
    pub(crate) fn new(tokens: &'a [Token]) -> Self {
        Self { tokens, pos: 0 }
    }

    pub(crate) fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    pub(crate) fn next(&mut self) -> Option<&'a Token> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    pub(crate) fn is_eof(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    pub(crate) fn remaining_slice(&self) -> &'a [Token] {
        self.tokens.get(self.pos..).unwrap_or(&[])
    }

    pub(crate) fn consume_component_value(
        &mut self,
        limits: CssLimits,
        func_depth: usize,
        block_depth: usize,
        diagnostics: &mut DiagnosticSink,
    ) -> Result<Option<ComponentValue>, HelixError> {
        let Some(tok) = self.next() else {
            return Ok(None);
        };
        match &tok.kind {
            TokenKind::LeftCurly => self
                .consume_simple_block(
                    BlockKind::Curly,
                    tok.span,
                    limits,
                    func_depth,
                    block_depth,
                    diagnostics,
                )
                .map(Some),
            TokenKind::LeftSquare => self
                .consume_simple_block(
                    BlockKind::Square,
                    tok.span,
                    limits,
                    func_depth,
                    block_depth,
                    diagnostics,
                )
                .map(Some),
            TokenKind::LeftParen => self
                .consume_simple_block(
                    BlockKind::Paren,
                    tok.span,
                    limits,
                    func_depth,
                    block_depth,
                    diagnostics,
                )
                .map(Some),
            TokenKind::Function(name) => self
                .consume_function(
                    name.clone(),
                    tok.span,
                    limits,
                    func_depth,
                    block_depth,
                    diagnostics,
                )
                .map(Some),
            _ => Ok(Some(ComponentValue::Token(tok.clone()))),
        }
    }

    pub(crate) fn consume_simple_block(
        &mut self,
        kind: BlockKind,
        open_span: Span,
        limits: CssLimits,
        func_depth: usize,
        block_depth: usize,
        diagnostics: &mut DiagnosticSink,
    ) -> Result<ComponentValue, HelixError> {
        let next_depth = block_depth.saturating_add(1);
        if let Err(err) = limits.check_nesting_depth(next_depth) {
            diagnostics.record(Diagnostic {
                subsystem: Subsystem::Css,
                severity: Severity::Error,
                code: "css.limit-exceeded",
                message: err.to_string(),
                span: Some(open_span),
            });
            return Err(err);
        }
        let is_close = kind.closing_kind();
        let mut values = Vec::new();
        let mut end = open_span.end;
        while let Some(tok) = self.peek() {
            if is_close(&tok.kind) {
                end = tok.span.end;
                self.next();
                return Ok(ComponentValue::SimpleBlock {
                    kind,
                    values,
                    span: Span::new(open_span.start, end),
                });
            }
            if let Some(cv) =
                self.consume_component_value(limits, func_depth, next_depth, diagnostics)?
            {
                end = cv.span().end;
                values.push(cv);
            }
        }
        diagnostics.record(Diagnostic {
            subsystem: Subsystem::Css,
            severity: Severity::Warning,
            code: "css.unclosed-block",
            message: "unclosed simple block before EOF".to_owned(),
            span: Some(Span::new(open_span.start, end)),
        });
        Ok(ComponentValue::SimpleBlock {
            kind,
            values,
            span: Span::new(open_span.start, end),
        })
    }

    fn consume_function(
        &mut self,
        name: String,
        open_span: Span,
        limits: CssLimits,
        func_depth: usize,
        block_depth: usize,
        diagnostics: &mut DiagnosticSink,
    ) -> Result<ComponentValue, HelixError> {
        let next_depth = func_depth.saturating_add(1);
        if let Err(err) = limits.check_function_depth(next_depth) {
            diagnostics.record(Diagnostic {
                subsystem: Subsystem::Css,
                severity: Severity::Error,
                code: "css.limit-exceeded",
                message: err.to_string(),
                span: Some(open_span),
            });
            return Err(err);
        }
        let mut arguments = Vec::new();
        let mut end = open_span.end;
        while let Some(tok) = self.peek() {
            if matches!(tok.kind, TokenKind::RightParen) {
                end = tok.span.end;
                self.next();
                return Ok(ComponentValue::Function {
                    name,
                    arguments,
                    span: Span::new(open_span.start, end),
                });
            }
            if let Some(cv) =
                self.consume_component_value(limits, next_depth, block_depth, diagnostics)?
            {
                end = cv.span().end;
                arguments.push(cv);
            }
        }
        diagnostics.record(Diagnostic {
            subsystem: Subsystem::Css,
            severity: Severity::Warning,
            code: "css.unclosed-function",
            message: format!("unclosed function '{name}()' before EOF"),
            span: Some(Span::new(open_span.start, end)),
        });
        Ok(ComponentValue::Function {
            name,
            arguments,
            span: Span::new(open_span.start, end),
        })
    }
}

/// Trims leading and trailing whitespace component values.
pub fn trim_whitespace(values: &[ComponentValue]) -> &[ComponentValue] {
    let start = values
        .iter()
        .position(|v| !v.is_whitespace())
        .unwrap_or(values.len());
    let end = values
        .iter()
        .rposition(|v| !v.is_whitespace())
        .map_or(start, |i| i + 1);
    &values[start..end]
}

/// Serializes component values back into CSS text (for diagnostics, custom properties, and CLI).
pub fn serialize_component_values(values: &[ComponentValue]) -> String {
    let mut out = String::new();
    for cv in values {
        write_component_value(cv, &mut out);
    }
    out
}

fn write_component_value(cv: &ComponentValue, out: &mut String) {
    match cv {
        ComponentValue::Token(tok) => write_token_kind(&tok.kind, out),
        ComponentValue::SimpleBlock { kind, values, .. } => {
            let (open, close) = kind.delimiters();
            out.push(open);
            for inner in values {
                write_component_value(inner, out);
            }
            out.push(close);
        }
        ComponentValue::Function {
            name, arguments, ..
        } => {
            out.push_str(name);
            out.push('(');
            for inner in arguments {
                write_component_value(inner, out);
            }
            out.push(')');
        }
    }
}

fn write_token_kind(kind: &TokenKind, out: &mut String) {
    match kind {
        TokenKind::Ident(s) => out.push_str(s),
        TokenKind::Function(s) => {
            out.push_str(s);
            out.push('(');
        }
        TokenKind::AtKeyword(s) => {
            out.push('@');
            out.push_str(s);
        }
        TokenKind::Hash { value, .. } => {
            out.push('#');
            out.push_str(value);
        }
        TokenKind::String(s) => {
            out.push('"');
            for ch in s.chars() {
                if ch == '"' || ch == '\\' {
                    out.push('\\');
                }
                out.push(ch);
            }
            out.push('"');
        }
        TokenKind::BadString => out.push_str("\"\""),
        TokenKind::Url(u) => {
            let _ = write!(out, "url({u})");
        }
        TokenKind::BadUrl => out.push_str("url()"),
        TokenKind::Delim(c) => out.push(*c),
        TokenKind::Number { value, .. } => {
            let _ = write!(out, "{value}");
        }
        TokenKind::Percentage { value, .. } => {
            let _ = write!(out, "{value}%");
        }
        TokenKind::Dimension { value, unit, .. } => {
            let _ = write!(out, "{value}{unit}");
        }
        TokenKind::Whitespace => out.push(' '),
        TokenKind::Cdo => out.push_str("<!--"),
        TokenKind::Cdc => out.push_str("-->"),
        TokenKind::Colon => out.push(':'),
        TokenKind::Semicolon => out.push(';'),
        TokenKind::Comma => out.push(','),
        TokenKind::LeftSquare => out.push('['),
        TokenKind::RightSquare => out.push(']'),
        TokenKind::LeftParen => out.push('('),
        TokenKind::RightParen => out.push(')'),
        TokenKind::LeftCurly => out.push('{'),
        TokenKind::RightCurly => out.push('}'),
        TokenKind::Eof => {}
    }
}
