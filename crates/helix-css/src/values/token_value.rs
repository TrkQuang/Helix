//! CSS `<url>` and CSS-wide keywords.

use crate::parser::ComponentValue;
use crate::tokenizer::{Token, TokenKind};

/// A parsed CSS `<url>` string value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CssUrl(pub String);

impl CssUrl {
    /// Parses a `<url>` from an unquoted `<url-token>` or quoted `url("...")` function.
    pub fn parse(cv: &ComponentValue) -> Option<Self> {
        match cv {
            ComponentValue::Token(Token {
                kind: TokenKind::Url(u),
                ..
            }) => Some(Self(u.clone())),
            ComponentValue::Function {
                name, arguments, ..
            } if name.eq_ignore_ascii_case("url") => {
                let compact: Vec<&ComponentValue> =
                    arguments.iter().filter(|v| !v.is_whitespace()).collect();
                if compact.len() == 1 {
                    if let ComponentValue::Token(Token {
                        kind: TokenKind::String(u),
                        ..
                    }) = compact[0]
                    {
                        return Some(Self(u.clone()));
                    }
                }
                None
            }
            _ => None,
        }
    }
}

/// CSS-wide keywords defined in CSS Cascading and Inheritance Level 5 §7.3.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CssWideKeyword {
    /// `initial`
    Initial,
    /// `inherit`
    Inherit,
    /// `unset`
    Unset,
    /// `revert`
    Revert,
    /// `revert-layer`
    RevertLayer,
}

impl CssWideKeyword {
    /// Parses a CSS-wide keyword from a trimmed component-value slice.
    pub fn parse(values: &[ComponentValue]) -> Option<Self> {
        let [ComponentValue::Token(Token {
            kind: TokenKind::Ident(ident),
            ..
        })] = values
        else {
            return None;
        };
        match ident.to_ascii_lowercase().as_str() {
            "initial" => Some(Self::Initial),
            "inherit" => Some(Self::Inherit),
            "unset" => Some(Self::Unset),
            "revert" => Some(Self::Revert),
            "revert-layer" => Some(Self::RevertLayer),
            _ => None,
        }
    }
}
