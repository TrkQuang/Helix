//! Selectors Level 4 pseudo-classes and `An+B` microsyntax.

use crate::parser::ComponentValue;
use crate::selectors::selector::{RelativeSelector, SelectorList};
use crate::selectors::specificity::Specificity;
use crate::tokenizer::{Token, TokenKind};

/// Parsed `An+B` pattern per CSS Syntax Level 3 §6.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct AnPlusB {
    /// Step multiplier `A`.
    pub a: i32,
    /// Offset `B`.
    pub b: i32,
}

impl AnPlusB {
    /// Creates an `An+B` pattern.
    pub const fn new(a: i32, b: i32) -> Self {
        Self { a, b }
    }

    /// Returns `true` if a 1-based sibling index matches `An + B` for some integer `n >= 0`.
    pub fn matches(self, index_1_based: usize) -> bool {
        let Ok(idx) = i32::try_from(index_1_based) else {
            return false;
        };
        if self.a == 0 {
            return idx == self.b;
        }
        let diff = idx - self.b;
        if diff % self.a != 0 {
            return false;
        }
        diff / self.a >= 0
    }

    /// Parses an `An+B` pattern from non-whitespace component values.
    pub fn parse(values: &[ComponentValue]) -> Option<Self> {
        let compact: Vec<&ComponentValue> = values.iter().filter(|v| !v.is_whitespace()).collect();
        if compact.is_empty() {
            return None;
        }
        if compact.len() == 1 {
            if let ComponentValue::Token(Token {
                kind: TokenKind::Ident(s),
                ..
            }) = compact[0]
            {
                if s.eq_ignore_ascii_case("odd") {
                    return Some(Self::new(2, 1));
                }
                if s.eq_ignore_ascii_case("even") {
                    return Some(Self::new(2, 0));
                }
                if s.eq_ignore_ascii_case("n") {
                    return Some(Self::new(1, 0));
                }
                if s.eq_ignore_ascii_case("-n") {
                    return Some(Self::new(-1, 0));
                }
                if let Some(rest) = strip_prefix_ignore_ascii_case(s, "n-") {
                    let b = rest.parse::<i32>().ok()?;
                    return Some(Self::new(1, -b));
                }
                if let Some(rest) = strip_prefix_ignore_ascii_case(s, "-n-") {
                    let b = rest.parse::<i32>().ok()?;
                    return Some(Self::new(-1, -b));
                }
                return None;
            }
            if let ComponentValue::Token(Token {
                kind:
                    TokenKind::Number {
                        int_value: Some(b), ..
                    },
                ..
            }) = compact[0]
            {
                return i32::try_from(*b).ok().map(|b| Self::new(0, b));
            }
            if let ComponentValue::Token(Token {
                kind:
                    TokenKind::Dimension {
                        int_value: Some(a),
                        unit,
                        ..
                    },
                ..
            }) = compact[0]
            {
                let a = i32::try_from(*a).ok()?;
                if unit.eq_ignore_ascii_case("n") {
                    return Some(Self::new(a, 0));
                }
                if let Some(rest) = strip_prefix_ignore_ascii_case(unit, "n-") {
                    let b = rest.parse::<i32>().ok()?;
                    return Some(Self::new(a, -b));
                }
                return None;
            }
            return None;
        }

        // Two-part or three-part forms: [+|-]n [+|-] B, An [+|-] B, An -B
        let (a, next_idx) = parse_a_part(&compact)?;
        if next_idx == compact.len() {
            return Some(Self::new(a, 0));
        }
        let b = parse_b_part(&compact[next_idx..])?;
        Some(Self::new(a, b))
    }
}

fn parse_a_part(compact: &[&ComponentValue]) -> Option<(i32, usize)> {
    match compact.first()? {
        ComponentValue::Token(Token {
            kind:
                TokenKind::Dimension {
                    int_value: Some(a),
                    unit,
                    ..
                },
            ..
        }) => {
            let a = i32::try_from(*a).ok()?;
            if unit.eq_ignore_ascii_case("n") {
                Some((a, 1))
            } else if unit.eq_ignore_ascii_case("n-") {
                let b_tok = compact.get(1)?;
                let ComponentValue::Token(Token {
                    kind:
                        TokenKind::Number {
                            int_value: Some(b),
                            has_sign: false,
                            ..
                        },
                    ..
                }) = b_tok
                else {
                    return None;
                };
                let _ = b;
                None // handled in parse_an_plus_b_with_n_dash? fallback below
            } else {
                None
            }
        }
        ComponentValue::Token(Token {
            kind: TokenKind::Ident(s),
            ..
        }) if s.eq_ignore_ascii_case("n") => Some((1, 1)),
        ComponentValue::Token(Token {
            kind: TokenKind::Ident(s),
            ..
        }) if s.eq_ignore_ascii_case("-n") => Some((-1, 1)),
        ComponentValue::Token(Token {
            kind: TokenKind::Delim('+'),
            ..
        }) => match compact.get(1)? {
            ComponentValue::Token(Token {
                kind: TokenKind::Ident(s),
                ..
            }) if s.eq_ignore_ascii_case("n") => Some((1, 2)),
            _ => None,
        },
        _ => None,
    }
}

fn parse_b_part(rest: &[&ComponentValue]) -> Option<i32> {
    match rest {
        [ComponentValue::Token(Token {
            kind:
                TokenKind::Number {
                    int_value: Some(b),
                    has_sign: true,
                    ..
                },
            ..
        })]
        | [ComponentValue::Token(Token {
            kind: TokenKind::Delim('+'),
            ..
        }), ComponentValue::Token(Token {
            kind:
                TokenKind::Number {
                    int_value: Some(b),
                    has_sign: false,
                    ..
                },
            ..
        })] => i32::try_from(*b).ok(),
        [ComponentValue::Token(Token {
            kind: TokenKind::Delim('-'),
            ..
        }), ComponentValue::Token(Token {
            kind:
                TokenKind::Number {
                    int_value: Some(b),
                    has_sign: false,
                    ..
                },
            ..
        })] => i32::try_from(-*b).ok(),
        _ => None,
    }
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len()
        && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    {
        s.get(prefix.len()..)
    } else {
        None
    }
}

/// Supported CSS pseudo-classes per Selectors Level 4.
#[derive(Clone, Debug, PartialEq)]
pub enum PseudoClass {
    /// `:root`
    Root,
    /// `:empty`
    Empty,
    /// `:first-child`
    FirstChild,
    /// `:last-child`
    LastChild,
    /// `:only-child`
    OnlyChild,
    /// `:nth-child(An+B [of S])`
    NthChild {
        /// Parsed `An+B` pattern.
        pattern: AnPlusB,
        /// Optional `of S` filter selector list.
        of_selector: Option<SelectorList>,
    },
    /// `:nth-last-child(An+B [of S])`
    NthLastChild {
        /// Parsed `An+B` pattern.
        pattern: AnPlusB,
        /// Optional `of S` filter selector list.
        of_selector: Option<SelectorList>,
    },
    /// `:nth-of-type(An+B)`
    NthOfType(AnPlusB),
    /// `:nth-last-of-type(An+B)`
    NthLastOfType(AnPlusB),
    /// `:not(<selector-list>)`
    Not(SelectorList),
    /// `:is(<forgiving-selector-list>)`
    Is(SelectorList),
    /// `:where(<forgiving-selector-list>)` (always zero specificity)
    Where(SelectorList),
    /// `:has(<relative-selector-list>)`
    Has(Vec<RelativeSelector>),
    /// `:checked`
    Checked,
    /// `:disabled`
    Disabled,
    /// `:enabled`
    Enabled,
    /// `:focus`
    Focus,
    /// `:hover`
    Hover,
    /// `:active`
    Active,
    /// `:link`
    Link,
    /// `:visited`
    Visited,
}

impl PseudoClass {
    /// Computes specificity contribution per Selectors Level 4 §16.
    pub fn specificity(&self) -> Specificity {
        match self {
            Self::Where(_) => Specificity::ZERO,
            Self::Is(list) | Self::Not(list) => list.max_specificity(),
            Self::Has(rels) => rels
                .iter()
                .map(|r| r.selector.specificity())
                .max()
                .unwrap_or(Specificity::ZERO),
            Self::NthChild {
                of_selector: Some(list),
                ..
            }
            | Self::NthLastChild {
                of_selector: Some(list),
                ..
            } => Specificity::CLASS.add(list.max_specificity()),
            _ => Specificity::CLASS,
        }
    }
}
