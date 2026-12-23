//! CSS Syntax Level 3 declaration list parsing (§5.4.6) and inline `style=""` support.

use helix_core::{Diagnostic, DiagnosticSink, HelixError, Severity, Span, Subsystem};

use crate::limits::CssLimits;
use crate::parser::component_value::{trim_whitespace, ComponentValue, TokenCursor};
use crate::tokenizer::{Token, TokenKind, Tokenizer};

/// A single CSS declaration (`property: value [!important]`).
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    /// Property name (original case preserved for custom properties `--*`; ASCII-lowercased otherwise).
    pub name: String,
    /// Preserved value component values (trimmed of outer whitespace and trailing `!important`).
    pub value: Vec<ComponentValue>,
    /// Whether the declaration ended with `!important`.
    pub important: bool,
    /// Whether `name` begins with `"--"` (CSS Custom Property).
    pub is_custom_property: bool,
    /// Source byte span covering the declaration.
    pub span: Span,
}

/// Result of parsing a standalone declaration list (e.g. an inline `style=""` attribute).
#[derive(Debug)]
pub struct DeclarationListResult {
    /// Parsed declarations in source order (duplicates preserved).
    pub declarations: Vec<Declaration>,
    /// Diagnostics collected during parsing.
    pub diagnostics: DiagnosticSink,
    /// Fatal limit error, if any ceiling was hit.
    pub aborted: Option<HelixError>,
}

/// Parses an inline declaration list string (e.g. HTML `style="..."` attribute).
pub fn parse_declaration_list(input: &str, limits: CssLimits) -> DeclarationListResult {
    let mut tokenizer = Tokenizer::with_limits(input, limits);
    let tokens = tokenizer.tokenize_all();
    let (mut diagnostics, aborted) = tokenizer.into_parts();
    if aborted.is_some() {
        return DeclarationListResult {
            declarations: Vec::new(),
            diagnostics,
            aborted,
        };
    }
    let mut cursor = TokenCursor::new(&tokens);
    let mut components = Vec::new();
    let mut limit_err = None;
    while !cursor.is_eof() {
        match cursor.consume_component_value(limits, 0, 0, &mut diagnostics) {
            Ok(Some(cv)) => components.push(cv),
            Ok(None) => break,
            Err(err) => {
                limit_err = Some(err);
                break;
            }
        }
    }
    let mut declarations = Vec::new();
    if limit_err.is_none() {
        let mut count = 0_usize;
        if let Err(err) = parse_declarations_from_components(
            &components,
            limits,
            &mut count,
            &mut diagnostics,
            &mut declarations,
        ) {
            limit_err = Some(err);
        }
    }
    DeclarationListResult {
        declarations,
        diagnostics,
        aborted: limit_err,
    }
}

/// Parses declarations separated by `;` from an already-grouped component-value slice.
///
/// # Errors
///
/// Returns [`HelixError::LimitExceeded`] when `limits.max_declarations` is exceeded.
pub(crate) fn parse_declarations_from_components(
    components: &[ComponentValue],
    limits: CssLimits,
    total_declarations: &mut usize,
    diagnostics: &mut DiagnosticSink,
    out: &mut Vec<Declaration>,
) -> Result<(), HelixError> {
    let mut start = 0_usize;
    for (idx, cv) in components.iter().enumerate() {
        if matches!(
            cv,
            ComponentValue::Token(Token {
                kind: TokenKind::Semicolon,
                ..
            })
        ) {
            let chunk = trim_leading_whitespace(&components[start..idx]);
            if !chunk.is_empty() {
                if let Some(decl) = parse_single_declaration(chunk, diagnostics) {
                    *total_declarations = total_declarations.saturating_add(1);
                    if let Err(err) = limits.check_declarations(*total_declarations) {
                        diagnostics.record(Diagnostic {
                            subsystem: Subsystem::Css,
                            severity: Severity::Error,
                            code: "css.limit-exceeded",
                            message: err.to_string(),
                            span: Some(decl.span),
                        });
                        return Err(err);
                    }
                    out.push(decl);
                }
            }
            start = idx + 1;
        }
    }
    let tail = trim_leading_whitespace(&components[start..]);
    if !tail.is_empty() {
        if let Some(decl) = parse_single_declaration(tail, diagnostics) {
            *total_declarations = total_declarations.saturating_add(1);
            if let Err(err) = limits.check_declarations(*total_declarations) {
                diagnostics.record(Diagnostic {
                    subsystem: Subsystem::Css,
                    severity: Severity::Error,
                    code: "css.limit-exceeded",
                    message: err.to_string(),
                    span: Some(decl.span),
                });
                return Err(err);
            }
            out.push(decl);
        }
    }
    Ok(())
}

fn trim_leading_whitespace(values: &[ComponentValue]) -> &[ComponentValue] {
    let start = values
        .iter()
        .position(|v| !v.is_whitespace())
        .unwrap_or(values.len());
    &values[start..]
}

fn parse_single_declaration(
    chunk: &[ComponentValue],
    diagnostics: &mut DiagnosticSink,
) -> Option<Declaration> {
    let first = chunk.first()?;
    let span = first
        .span()
        .merge(chunk.last().map_or(first.span(), ComponentValue::span));
    let ComponentValue::Token(Token {
        kind: TokenKind::Ident(raw_name),
        ..
    }) = first
    else {
        diagnostics.record(Diagnostic {
            subsystem: Subsystem::Css,
            severity: Severity::Warning,
            code: "css.invalid-declaration",
            message: "declaration must start with a property identifier".to_owned(),
            span: Some(span),
        });
        return None;
    };

    let mut idx = 1_usize;
    while chunk.get(idx).is_some_and(ComponentValue::is_whitespace) {
        idx += 1;
    }
    if !matches!(
        chunk.get(idx),
        Some(ComponentValue::Token(Token {
            kind: TokenKind::Colon,
            ..
        }))
    ) {
        diagnostics.record(Diagnostic {
            subsystem: Subsystem::Css,
            severity: Severity::Warning,
            code: "css.missing-colon",
            message: format!("missing ':' in declaration '{raw_name}'"),
            span: Some(span),
        });
        return None;
    }
    idx += 1;

    let is_custom_property = raw_name.starts_with("--");
    let name = if is_custom_property {
        raw_name.clone()
    } else {
        raw_name.to_ascii_lowercase()
    };

    let raw_value = if is_custom_property {
        // Custom properties preserve interior whitespace; only strip leading space after ':'.
        let start_val = chunk[idx..]
            .iter()
            .position(|v| !v.is_whitespace())
            .map_or(chunk.len(), |p| idx + p);
        &chunk[start_val..]
    } else {
        trim_whitespace(&chunk[idx..])
    };

    let (value_slice, important) = strip_trailing_important(raw_value);
    let value = if is_custom_property {
        value_slice.to_vec()
    } else {
        trim_whitespace(value_slice).to_vec()
    };

    Some(Declaration {
        name,
        value,
        important,
        is_custom_property,
        span,
    })
}

fn strip_trailing_important(values: &[ComponentValue]) -> (&[ComponentValue], bool) {
    let mut end = values.len();
    while end > 0 && values[end - 1].is_whitespace() {
        end -= 1;
    }
    let Some(ComponentValue::Token(Token {
        kind: TokenKind::Ident(ident),
        ..
    })) = end.checked_sub(1).and_then(|i| values.get(i))
    else {
        return (values, false);
    };
    if !ident.eq_ignore_ascii_case("important") {
        return (values, false);
    }
    let mut bang_idx = end - 1;
    while bang_idx > 0 && values[bang_idx - 1].is_whitespace() {
        bang_idx -= 1;
    }
    if matches!(
        bang_idx.checked_sub(1).and_then(|i| values.get(i)),
        Some(ComponentValue::Token(Token {
            kind: TokenKind::Delim('!'),
            ..
        }))
    ) {
        (&values[..bang_idx - 1], true)
    } else {
        (values, false)
    }
}
