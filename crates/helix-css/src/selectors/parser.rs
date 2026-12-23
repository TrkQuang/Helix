//! Selectors Level 4 parser over preserved [`ComponentValue`] slices.

use helix_core::HelixError;

use crate::limits::CssLimits;
use crate::parser::{trim_whitespace, BlockKind, ComponentValue};
use crate::selectors::pseudo_class::{AnPlusB, PseudoClass};
use crate::selectors::selector::{
    AttrCaseSensitivity, AttrOp, AttributeSelector, Combinator, ComplexSelector, CompoundSelector,
    RelativeSelector, SelectorList, SimpleSelector,
};
use crate::tokenizer::{Token, TokenKind};

/// Parses a strict comma-separated [`SelectorList`]. Returns `None` if any selector is invalid
/// or exceeds `limits.max_selector_depth`.
pub fn parse_selector_list(values: &[ComponentValue], limits: CssLimits) -> Option<SelectorList> {
    parse_selector_list_inner(values, limits, 0, false).unwrap_or_default()
}

/// Parses a forgiving selector list (`:is()` / `:where()`), discarding invalid items while still
/// aborting on `limits.max_selector_depth`.
pub fn parse_forgiving_selector_list(
    values: &[ComponentValue],
    limits: CssLimits,
) -> Option<SelectorList> {
    parse_selector_list_inner(values, limits, 0, true).unwrap_or_default()
}

fn parse_selector_list_inner(
    values: &[ComponentValue],
    limits: CssLimits,
    depth: usize,
    forgiving: bool,
) -> Result<Option<SelectorList>, HelixError> {
    limits.check_selector_depth(depth)?;
    let trimmed = trim_whitespace(values);
    if trimmed.is_empty() {
        return Ok(forgiving.then(|| SelectorList(Vec::new())));
    }

    let mut selectors = Vec::new();
    let mut start = 0_usize;
    for (idx, cv) in trimmed.iter().enumerate() {
        if matches!(
            cv,
            ComponentValue::Token(Token {
                kind: TokenKind::Comma,
                ..
            })
        ) {
            let slice = trim_whitespace(&trimmed[start..idx]);
            match parse_complex_selector(slice, limits, depth)? {
                Some(sel) => selectors.push(sel),
                None if forgiving => {}
                None => return Ok(None),
            }
            start = idx + 1;
        }
    }
    let tail = trim_whitespace(&trimmed[start..]);
    match parse_complex_selector(tail, limits, depth)? {
        Some(sel) => selectors.push(sel),
        None if forgiving => {}
        None => return Ok(None),
    }
    if selectors.is_empty() && !forgiving {
        return Ok(None);
    }
    Ok(Some(SelectorList(selectors)))
}

fn parse_relative_selector_list(
    values: &[ComponentValue],
    limits: CssLimits,
    depth: usize,
) -> Result<Option<Vec<RelativeSelector>>, HelixError> {
    limits.check_selector_depth(depth)?;
    let trimmed = trim_whitespace(values);
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut out = Vec::new();
    let mut start = 0_usize;
    for (idx, cv) in trimmed.iter().enumerate() {
        if matches!(
            cv,
            ComponentValue::Token(Token {
                kind: TokenKind::Comma,
                ..
            })
        ) {
            let Some(rel) =
                parse_relative_selector(trim_whitespace(&trimmed[start..idx]), limits, depth)?
            else {
                return Ok(None);
            };
            out.push(rel);
            start = idx + 1;
        }
    }
    let Some(rel) = parse_relative_selector(trim_whitespace(&trimmed[start..]), limits, depth)?
    else {
        return Ok(None);
    };
    out.push(rel);
    Ok(Some(out))
}

fn parse_relative_selector(
    values: &[ComponentValue],
    limits: CssLimits,
    depth: usize,
) -> Result<Option<RelativeSelector>, HelixError> {
    let Some(first) = values.first() else {
        return Ok(None);
    };
    let (leading, rest) = match first {
        ComponentValue::Token(Token {
            kind: TokenKind::Delim('>'),
            ..
        }) => (Combinator::Child, trim_whitespace(&values[1..])),
        ComponentValue::Token(Token {
            kind: TokenKind::Delim('+'),
            ..
        }) => (Combinator::NextSibling, trim_whitespace(&values[1..])),
        ComponentValue::Token(Token {
            kind: TokenKind::Delim('~'),
            ..
        }) => (Combinator::SubsequentSibling, trim_whitespace(&values[1..])),
        _ => (Combinator::Descendant, values),
    };
    let Some(selector) = parse_complex_selector(rest, limits, depth)? else {
        return Ok(None);
    };
    Ok(Some(RelativeSelector {
        leading_combinator: leading,
        selector,
    }))
}

fn parse_complex_selector(
    values: &[ComponentValue],
    limits: CssLimits,
    depth: usize,
) -> Result<Option<ComplexSelector>, HelixError> {
    if values.is_empty() {
        return Ok(None);
    }
    let mut parts = Vec::new();
    let mut combinators = Vec::new();
    let mut idx = 0_usize;

    let Some(first) = parse_compound_selector(values, &mut idx, limits, depth)? else {
        return Ok(None);
    };
    parts.push(first);

    while idx < values.len() {
        let mut saw_ws = false;
        while values.get(idx).is_some_and(ComponentValue::is_whitespace) {
            saw_ws = true;
            idx += 1;
        }
        if idx >= values.len() {
            break;
        }
        let comb = match values.get(idx) {
            Some(ComponentValue::Token(Token {
                kind: TokenKind::Delim('>'),
                ..
            })) => {
                idx += 1;
                Combinator::Child
            }
            Some(ComponentValue::Token(Token {
                kind: TokenKind::Delim('+'),
                ..
            })) => {
                idx += 1;
                Combinator::NextSibling
            }
            Some(ComponentValue::Token(Token {
                kind: TokenKind::Delim('~'),
                ..
            })) => {
                idx += 1;
                Combinator::SubsequentSibling
            }
            _ if saw_ws => Combinator::Descendant,
            _ => return Ok(None),
        };
        while values.get(idx).is_some_and(ComponentValue::is_whitespace) {
            idx += 1;
        }
        let Some(next_compound) = parse_compound_selector(values, &mut idx, limits, depth)? else {
            return Ok(None);
        };
        combinators.push(comb);
        parts.push(next_compound);
    }

    Ok(Some(ComplexSelector { parts, combinators }))
}

fn parse_compound_selector(
    values: &[ComponentValue],
    idx: &mut usize,
    limits: CssLimits,
    depth: usize,
) -> Result<Option<CompoundSelector>, HelixError> {
    let mut simple = Vec::new();
    while let Some(cv) = values.get(*idx) {
        if cv.is_whitespace() {
            break;
        }
        match cv {
            ComponentValue::Token(tok) => match &tok.kind {
                TokenKind::Delim('*') => {
                    *idx += 1;
                    simple.push(SimpleSelector::Universal);
                }
                TokenKind::Ident(name) => {
                    *idx += 1;
                    simple.push(SimpleSelector::Type(name.clone()));
                }
                TokenKind::Hash { value, .. } => {
                    *idx += 1;
                    simple.push(SimpleSelector::Id(value.clone()));
                }
                TokenKind::Delim('.') => {
                    let Some(ComponentValue::Token(Token {
                        kind: TokenKind::Ident(class_name),
                        ..
                    })) = values.get(*idx + 1)
                    else {
                        return Ok(None);
                    };
                    *idx += 2;
                    simple.push(SimpleSelector::Class(class_name.clone()));
                }
                TokenKind::Colon => {
                    // Reject pseudo-elements (`::before`) as selector-matching pseudo-classes for now.
                    if matches!(
                        values.get(*idx + 1),
                        Some(ComponentValue::Token(Token {
                            kind: TokenKind::Colon,
                            ..
                        }))
                    ) {
                        return Ok(None);
                    }
                    let Some(pc) = parse_pseudo_class(values, idx, limits, depth)? else {
                        return Ok(None);
                    };
                    simple.push(SimpleSelector::PseudoClass(pc));
                }
                TokenKind::Delim('>' | '+' | '~') | TokenKind::Comma => break,
                _ => return Ok(None),
            },
            ComponentValue::SimpleBlock {
                kind: BlockKind::Square,
                values: inner,
                ..
            } => {
                *idx += 1;
                let Some(attr) = parse_attribute_selector(inner) else {
                    return Ok(None);
                };
                simple.push(SimpleSelector::Attribute(attr));
            }
            _ => return Ok(None),
        }
    }
    if simple.is_empty() {
        Ok(None)
    } else {
        Ok(Some(CompoundSelector { simple }))
    }
}

fn parse_attribute_selector(values: &[ComponentValue]) -> Option<AttributeSelector> {
    let trimmed = trim_whitespace(values);
    let ComponentValue::Token(Token {
        kind: TokenKind::Ident(name),
        ..
    }) = trimmed.first()?
    else {
        return None;
    };
    let mut idx = 1_usize;
    while trimmed.get(idx).is_some_and(ComponentValue::is_whitespace) {
        idx += 1;
    }
    if idx >= trimmed.len() {
        return Some(AttributeSelector {
            name: name.clone(),
            op: None,
            value: None,
            case_sensitivity: AttrCaseSensitivity::Default,
        });
    }

    let op = match trimmed.get(idx)? {
        ComponentValue::Token(Token {
            kind: TokenKind::Delim('='),
            ..
        }) => {
            idx += 1;
            AttrOp::Exact
        }
        ComponentValue::Token(Token {
            kind: TokenKind::Delim(ch),
            ..
        }) if matches!(
            trimmed.get(idx + 1),
            Some(ComponentValue::Token(Token {
                kind: TokenKind::Delim('='),
                ..
            }))
        ) =>
        {
            idx += 2;
            match ch {
                '~' => AttrOp::Includes,
                '|' => AttrOp::DashMatch,
                '^' => AttrOp::Prefix,
                '$' => AttrOp::Suffix,
                '*' => AttrOp::Substring,
                _ => return None,
            }
        }
        _ => return None,
    };

    while trimmed.get(idx).is_some_and(ComponentValue::is_whitespace) {
        idx += 1;
    }
    let value = match trimmed.get(idx)? {
        ComponentValue::Token(Token {
            kind: TokenKind::Ident(s) | TokenKind::String(s),
            ..
        }) => {
            idx += 1;
            s.clone()
        }
        _ => return None,
    };

    while trimmed.get(idx).is_some_and(ComponentValue::is_whitespace) {
        idx += 1;
    }
    let case_sensitivity = match trimmed.get(idx) {
        None => AttrCaseSensitivity::Default,
        Some(ComponentValue::Token(Token {
            kind: TokenKind::Ident(flag),
            ..
        })) if idx + 1 == trimmed.len() => {
            if flag.eq_ignore_ascii_case("i") {
                AttrCaseSensitivity::AsciiCaseInsensitive
            } else if flag.eq_ignore_ascii_case("s") {
                AttrCaseSensitivity::CaseSensitive
            } else {
                return None;
            }
        }
        _ => return None,
    };

    Some(AttributeSelector {
        name: name.clone(),
        op: Some(op),
        value: Some(value),
        case_sensitivity,
    })
}

fn parse_pseudo_class(
    values: &[ComponentValue],
    idx: &mut usize,
    limits: CssLimits,
    depth: usize,
) -> Result<Option<PseudoClass>, HelixError> {
    let Some(next) = values.get(*idx + 1) else {
        return Ok(None);
    };
    match next {
        ComponentValue::Token(Token {
            kind: TokenKind::Ident(name),
            ..
        }) => {
            *idx += 2;
            let pc = match name.to_ascii_lowercase().as_str() {
                "root" => PseudoClass::Root,
                "empty" => PseudoClass::Empty,
                "first-child" => PseudoClass::FirstChild,
                "last-child" => PseudoClass::LastChild,
                "only-child" => PseudoClass::OnlyChild,
                "checked" => PseudoClass::Checked,
                "disabled" => PseudoClass::Disabled,
                "enabled" => PseudoClass::Enabled,
                "focus" => PseudoClass::Focus,
                "hover" => PseudoClass::Hover,
                "active" => PseudoClass::Active,
                "link" => PseudoClass::Link,
                "visited" => PseudoClass::Visited,
                _ => return Ok(None),
            };
            Ok(Some(pc))
        }
        ComponentValue::Function {
            name, arguments, ..
        } => {
            *idx += 2;
            let next_depth = depth.saturating_add(1);
            let pc = match name.to_ascii_lowercase().as_str() {
                "not" => parse_selector_list_inner(arguments, limits, next_depth, false)?
                    .map(PseudoClass::Not),
                "is" => parse_selector_list_inner(arguments, limits, next_depth, true)?
                    .map(PseudoClass::Is),
                "where" => parse_selector_list_inner(arguments, limits, next_depth, true)?
                    .map(PseudoClass::Where),
                "has" => parse_relative_selector_list(arguments, limits, next_depth)?
                    .map(PseudoClass::Has),
                "nth-child" => parse_nth_child_args(arguments, limits, next_depth)?.map(
                    |(pattern, of_selector)| PseudoClass::NthChild {
                        pattern,
                        of_selector,
                    },
                ),
                "nth-last-child" => parse_nth_child_args(arguments, limits, next_depth)?.map(
                    |(pattern, of_selector)| PseudoClass::NthLastChild {
                        pattern,
                        of_selector,
                    },
                ),
                "nth-of-type" => AnPlusB::parse(arguments).map(PseudoClass::NthOfType),
                "nth-last-of-type" => AnPlusB::parse(arguments).map(PseudoClass::NthLastOfType),
                _ => None,
            };
            Ok(pc)
        }
        _ => Ok(None),
    }
}

fn parse_nth_child_args(
    args: &[ComponentValue],
    limits: CssLimits,
    depth: usize,
) -> Result<Option<(AnPlusB, Option<SelectorList>)>, HelixError> {
    let trimmed = trim_whitespace(args);
    let of_pos = trimmed.iter().position(|cv| {
        matches!(
            cv,
            ComponentValue::Token(Token {
                kind: TokenKind::Ident(s),
                ..
            }) if s.eq_ignore_ascii_case("of")
        )
    });
    if let Some(pos) = of_pos {
        let Some(pattern) = AnPlusB::parse(&trimmed[..pos]) else {
            return Ok(None);
        };
        let Some(sel) = parse_selector_list_inner(&trimmed[pos + 1..], limits, depth, false)?
        else {
            return Ok(None);
        };
        Ok(Some((pattern, Some(sel))))
    } else {
        Ok(AnPlusB::parse(trimmed).map(|p| (p, None)))
    }
}
