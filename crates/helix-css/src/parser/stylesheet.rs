//! CSS Syntax Level 3 stylesheet parser (§5.3.3).

use helix_core::{Diagnostic, DiagnosticSink, HelixError, Severity, Span, Subsystem};

use crate::limits::CssLimits;
use crate::parser::at_rule::{AtRule, AtRuleBlock, AtRuleKind};
use crate::parser::component_value::{trim_whitespace, BlockKind, ComponentValue, TokenCursor};
use crate::parser::declaration::parse_declarations_from_components;
use crate::parser::rule::{QualifiedRule, Rule};
use crate::tokenizer::{TokenKind, Tokenizer};

/// A parsed CSS stylesheet with bounded diagnostics and optional fatal limit error.
#[derive(Clone, Debug)]
pub struct Stylesheet {
    /// Parsed top-level rules in source order.
    pub rules: Vec<Rule>,
    /// Diagnostics emitted during tokenization and parsing.
    pub diagnostics: DiagnosticSink,
    /// Fatal [`HelixError::LimitExceeded`] error if a resource limit stopped parsing.
    pub aborted: Option<HelixError>,
}

impl Stylesheet {
    /// Parses a CSS stylesheet using default [`CssLimits`].
    pub fn parse(input: &str) -> Self {
        Self::parse_with_limits(input, CssLimits::default())
    }

    /// Parses a CSS stylesheet enforcing custom [`CssLimits`].
    pub fn parse_with_limits(input: &str, limits: CssLimits) -> Self {
        let mut tokenizer = Tokenizer::with_limits(input, limits);
        let tokens = tokenizer.tokenize_all();
        let (mut diagnostics, mut aborted) = tokenizer.into_parts();
        let mut rules = Vec::new();
        if aborted.is_none() {
            let mut cursor = TokenCursor::new(&tokens);
            let mut rule_count = 0_usize;
            let mut decl_count = 0_usize;
            if let Err(err) = parse_rule_list(
                &mut cursor,
                true,
                limits,
                0,
                &mut rule_count,
                &mut decl_count,
                &mut diagnostics,
                &mut rules,
            ) {
                aborted = Some(err);
            }
        }
        Self {
            rules,
            diagnostics,
            aborted,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_rule_list(
    cursor: &mut TokenCursor<'_>,
    top_level: bool,
    limits: CssLimits,
    block_depth: usize,
    rule_count: &mut usize,
    decl_count: &mut usize,
    diagnostics: &mut DiagnosticSink,
    out: &mut Vec<Rule>,
) -> Result<(), HelixError> {
    while let Some(tok) = cursor.peek() {
        match &tok.kind {
            TokenKind::Whitespace => {
                cursor.next();
            }
            TokenKind::Cdo | TokenKind::Cdc if top_level => {
                cursor.next();
            }
            TokenKind::AtKeyword(name) => {
                let name = name.to_ascii_lowercase();
                let start = tok.span;
                cursor.next();
                let at_rule = consume_at_rule(
                    name,
                    start,
                    cursor,
                    limits,
                    block_depth,
                    rule_count,
                    decl_count,
                    diagnostics,
                )?;
                bump_rules(limits, rule_count, at_rule.span, diagnostics)?;
                out.push(Rule::At(at_rule));
            }
            _ => {
                if let Some(qrule) =
                    consume_qualified_rule(cursor, limits, block_depth, decl_count, diagnostics)?
                {
                    bump_rules(limits, rule_count, qrule.span, diagnostics)?;
                    out.push(Rule::Qualified(qrule));
                }
            }
        }
    }
    Ok(())
}

fn bump_rules(
    limits: CssLimits,
    rule_count: &mut usize,
    span: Span,
    diagnostics: &mut DiagnosticSink,
) -> Result<(), HelixError> {
    *rule_count = rule_count.saturating_add(1);
    if let Err(err) = limits.check_rules(*rule_count) {
        diagnostics.record(Diagnostic {
            subsystem: Subsystem::Css,
            severity: Severity::Error,
            code: "css.limit-exceeded",
            message: err.to_string(),
            span: Some(span),
        });
        return Err(err);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn consume_at_rule(
    name: String,
    start_span: Span,
    cursor: &mut TokenCursor<'_>,
    limits: CssLimits,
    block_depth: usize,
    rule_count: &mut usize,
    decl_count: &mut usize,
    diagnostics: &mut DiagnosticSink,
) -> Result<AtRule, HelixError> {
    let kind = AtRuleKind::from_name(&name);
    let mut prelude = Vec::new();
    let mut end = start_span.end;
    let mut block_tokens = None;

    while let Some(tok) = cursor.peek() {
        match &tok.kind {
            TokenKind::Semicolon => {
                end = tok.span.end;
                cursor.next();
                break;
            }
            TokenKind::LeftCurly => {
                let open_span = tok.span;
                cursor.next();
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
                let raw = slice_block_tokens(cursor, open_span, diagnostics);
                end = raw.1;
                block_tokens = Some((raw.0, open_span, end));
                break;
            }
            _ => {
                if let Some(cv) =
                    cursor.consume_component_value(limits, 0, block_depth, diagnostics)?
                {
                    end = cv.span().end;
                    prelude.push(cv);
                }
            }
        }
    }

    let block = if let Some((inner_tokens, open_span, close_end)) = block_tokens {
        let mut inner_cursor = TokenCursor::new(inner_tokens);
        match kind {
            AtRuleKind::Media
            | AtRuleKind::Supports
            | AtRuleKind::Layer
            | AtRuleKind::Container => {
                let mut nested_rules = Vec::new();
                parse_rule_list(
                    &mut inner_cursor,
                    false,
                    limits,
                    block_depth + 1,
                    rule_count,
                    decl_count,
                    diagnostics,
                    &mut nested_rules,
                )?;
                Some(AtRuleBlock::Rules(nested_rules))
            }
            AtRuleKind::FontFace => {
                let components =
                    collect_components(&mut inner_cursor, limits, block_depth + 1, diagnostics)?;
                let mut declarations = Vec::new();
                parse_declarations_from_components(
                    &components,
                    limits,
                    decl_count,
                    diagnostics,
                    &mut declarations,
                )?;
                Some(AtRuleBlock::Declarations(declarations))
            }
            AtRuleKind::Keyframes
            | AtRuleKind::Unknown
            | AtRuleKind::Import
            | AtRuleKind::Namespace
            | AtRuleKind::Charset => {
                let _ = (open_span, close_end);
                let components =
                    collect_components(&mut inner_cursor, limits, block_depth + 1, diagnostics)?;
                Some(AtRuleBlock::Raw(components))
            }
        }
    } else {
        None
    };

    Ok(AtRule {
        name,
        kind,
        prelude: trim_whitespace(&prelude).to_vec(),
        block,
        span: Span::new(start_span.start, end),
    })
}

fn consume_qualified_rule(
    cursor: &mut TokenCursor<'_>,
    limits: CssLimits,
    block_depth: usize,
    decl_count: &mut usize,
    diagnostics: &mut DiagnosticSink,
) -> Result<Option<QualifiedRule>, HelixError> {
    let Some(start) = cursor.peek().map(|t| t.span) else {
        return Ok(None);
    };
    let mut prelude = Vec::new();
    let mut end = start.end;

    while let Some(tok) = cursor.peek() {
        match &tok.kind {
            TokenKind::LeftCurly => {
                let open_span = tok.span;
                cursor.next();
                let block = cursor.consume_simple_block(
                    BlockKind::Curly,
                    open_span,
                    limits,
                    0,
                    block_depth,
                    diagnostics,
                )?;
                end = block.span().end;
                let mut declarations = Vec::new();
                if let ComponentValue::SimpleBlock { values, .. } = block {
                    parse_declarations_from_components(
                        &values,
                        limits,
                        decl_count,
                        diagnostics,
                        &mut declarations,
                    )?;
                }
                let trimmed_prelude = trim_whitespace(&prelude).to_vec();
                let selector_list = crate::selectors::parse_selector_list(&trimmed_prelude, limits);
                if selector_list.is_none() {
                    diagnostics.record(Diagnostic {
                        subsystem: Subsystem::Css,
                        severity: Severity::Warning,
                        code: "css.invalid-selector",
                        message: "invalid selector list or selector depth limit exceeded"
                            .to_owned(),
                        span: Some(start),
                    });
                }
                return Ok(Some(QualifiedRule {
                    prelude: trimmed_prelude,
                    selector_list,
                    declarations,
                    span: Span::new(start.start, end),
                }));
            }
            _ => {
                if let Some(cv) =
                    cursor.consume_component_value(limits, 0, block_depth, diagnostics)?
                {
                    end = cv.span().end;
                    prelude.push(cv);
                }
            }
        }
    }

    diagnostics.record(Diagnostic {
        subsystem: Subsystem::Css,
        severity: Severity::Warning,
        code: "css.eof-in-qualified-rule",
        message: "unexpected EOF while parsing qualified rule prelude".to_owned(),
        span: Some(Span::new(start.start, end)),
    });
    Ok(None)
}

fn collect_components(
    cursor: &mut TokenCursor<'_>,
    limits: CssLimits,
    block_depth: usize,
    diagnostics: &mut DiagnosticSink,
) -> Result<Vec<ComponentValue>, HelixError> {
    let mut out = Vec::new();
    while !cursor.is_eof() {
        if let Some(cv) = cursor.consume_component_value(limits, 0, block_depth, diagnostics)? {
            out.push(cv);
        }
    }
    Ok(out)
}

/// Slices raw tokens inside `{ ... }` so nested rule parsing preserves accurate nesting depth.
fn slice_block_tokens<'a>(
    cursor: &mut TokenCursor<'a>,
    open_span: Span,
    diagnostics: &mut DiagnosticSink,
) -> (&'a [crate::tokenizer::Token], usize) {
    let mut depth = 1_usize;
    let mut collected_end = open_span.end;
    let remaining_start = cursor.remaining_slice();
    let mut count = 0_usize;
    while let Some(tok) = cursor.next() {
        collected_end = tok.span.end;
        match tok.kind {
            TokenKind::LeftCurly => depth += 1,
            TokenKind::RightCurly => {
                depth -= 1;
                if depth == 0 {
                    return (&remaining_start[..count], collected_end);
                }
            }
            _ => {}
        }
        count += 1;
    }
    diagnostics.record(Diagnostic {
        subsystem: Subsystem::Css,
        severity: Severity::Warning,
        code: "css.unclosed-at-rule-block",
        message: "unclosed at-rule block before EOF".to_owned(),
        span: Some(Span::new(open_span.start, collected_end)),
    });
    (&remaining_start[..count], collected_end)
}
