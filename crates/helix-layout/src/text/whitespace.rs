//! CSS Text Level 3 §4.1 whitespace processing and break-opportunity segmentation.

use helix_css::WhiteSpaceValue;

/// A processed inline text token produced for line breaking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextSegment {
    /// Non-whitespace unbreakable word run (may be force-split only if overflow requires).
    Word(String),
    /// Collapsible single space (`collapsible = true`) or preserved space/tab run (`false`).
    Space {
        /// Space text payload.
        text: String,
        /// Whether this space collapses/hangs at line edges.
        collapsible: bool,
    },
    /// Mandatory line break (`\n`).
    ForcedBreak,
}

/// Returns `true` if `white_space` collapses runs of spaces and tabs.
pub const fn collapses_spaces(ws: WhiteSpaceValue) -> bool {
    matches!(
        ws,
        WhiteSpaceValue::Normal | WhiteSpaceValue::Nowrap | WhiteSpaceValue::PreLine
    )
}

/// Returns `true` if `white_space` preserves explicit newline segment breaks.
pub const fn preserves_newlines(ws: WhiteSpaceValue) -> bool {
    matches!(
        ws,
        WhiteSpaceValue::Pre
            | WhiteSpaceValue::PreWrap
            | WhiteSpaceValue::PreLine
            | WhiteSpaceValue::BreakSpaces
    )
}

/// Returns `true` if `white_space` permits soft wrapping between opportunities.
pub const fn allows_soft_wrap(ws: WhiteSpaceValue) -> bool {
    !matches!(ws, WhiteSpaceValue::Nowrap | WhiteSpaceValue::Pre)
}

/// Splits raw text into [`TextSegment`]s following CSS Text Level 3 §4.1 rules.
pub fn segment_text(raw: &str, ws: WhiteSpaceValue) -> Vec<TextSegment> {
    let collapse = collapses_spaces(ws);
    let keep_nl = preserves_newlines(ws);
    let mut out = Vec::new();
    let mut chars = raw.chars().peekable();
    let mut word = String::new();
    let mut pending_space = String::new();

    while let Some(ch) = chars.next() {
        let is_nl = ch == '\n' || ch == '\r';
        if is_nl {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if !word.is_empty() {
                out.push(TextSegment::Word(std::mem::take(&mut word)));
            }
            if keep_nl {
                if !pending_space.is_empty() {
                    if collapse {
                        pending_space.clear();
                    } else {
                        out.push(TextSegment::Space {
                            text: std::mem::take(&mut pending_space),
                            collapsible: false,
                        });
                    }
                }
                out.push(TextSegment::ForcedBreak);
            } else {
                pending_space.push(' ');
            }
        } else if ch == ' ' || ch == '\t' {
            if !word.is_empty() {
                out.push(TextSegment::Word(std::mem::take(&mut word)));
            }
            pending_space.push(ch);
        } else {
            if !pending_space.is_empty() {
                if collapse {
                    pending_space.clear();
                    out.push(TextSegment::Space {
                        text: String::from(" "),
                        collapsible: true,
                    });
                } else {
                    out.push(TextSegment::Space {
                        text: std::mem::take(&mut pending_space),
                        collapsible: false,
                    });
                }
            }
            word.push(ch);
        }
    }

    if !word.is_empty() {
        out.push(TextSegment::Word(word));
    }
    if !pending_space.is_empty() {
        if collapse {
            out.push(TextSegment::Space {
                text: String::from(" "),
                collapsible: true,
            });
        } else {
            out.push(TextSegment::Space {
                text: pending_space,
                collapsible: false,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_normal_and_preserves_pre_whitespace() {
        assert_eq!(
            segment_text("  Hello\t \n  world ", WhiteSpaceValue::Normal),
            vec![
                TextSegment::Space {
                    text: " ".into(),
                    collapsible: true
                },
                TextSegment::Word("Hello".into()),
                TextSegment::Space {
                    text: " ".into(),
                    collapsible: true
                },
                TextSegment::Word("world".into()),
                TextSegment::Space {
                    text: " ".into(),
                    collapsible: true
                },
            ]
        );

        assert_eq!(
            segment_text("a  b\nc", WhiteSpaceValue::Pre),
            vec![
                TextSegment::Word("a".into()),
                TextSegment::Space {
                    text: "  ".into(),
                    collapsible: false
                },
                TextSegment::Word("b".into()),
                TextSegment::ForcedBreak,
                TextSegment::Word("c".into()),
            ]
        );

        assert_eq!(
            segment_text("a  \n  b", WhiteSpaceValue::PreLine),
            vec![
                TextSegment::Word("a".into()),
                TextSegment::ForcedBreak,
                TextSegment::Space {
                    text: " ".into(),
                    collapsible: true
                },
                TextSegment::Word("b".into()),
            ]
        );
    }
}
