//! CSS Syntax Level 3 token types with source spans and positions.

use helix_core::{SourcePos, Span};

/// A single CSS token emitted by [`crate::Tokenizer`].
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    /// Discriminant and payload for this token.
    pub kind: TokenKind,
    /// Byte span in the original UTF-8 input.
    pub span: Span,
    /// Starting line/column position.
    pub pos: SourcePos,
}

impl Token {
    /// Creates a token from kind, span, and starting position.
    pub const fn new(kind: TokenKind, span: Span, pos: SourcePos) -> Self {
        Self { kind, span, pos }
    }

    /// Returns `true` if this is the sentinel EOF token.
    pub const fn is_eof(&self) -> bool {
        matches!(self.kind, TokenKind::Eof)
    }
}

/// Token kinds defined in W3C CSS Syntax Module Level 3 §4.
#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    /// `<ident-token>`
    Ident(String),
    /// `<function-token>` (name without trailing `(`)
    Function(String),
    /// `<at-keyword-token>` (name without leading `@`)
    AtKeyword(String),
    /// `<hash-token>` (value without leading `#`; `is_id` when type flag is `"id"`).
    Hash {
        /// Decoded hash value.
        value: String,
        /// Whether the hash token satisfies the CSS `id` type flag.
        is_id: bool,
    },
    /// `<string-token>`
    String(String),
    /// `<bad-string-token>`
    BadString,
    /// `<url-token>`
    Url(String),
    /// `<bad-url-token>`
    BadUrl,
    /// `<delim-token>`
    Delim(char),
    /// `<number-token>`
    Number {
        /// Numeric value as `f64`.
        value: f64,
        /// Integer value when typed `"integer"` and within `i64` bounds.
        int_value: Option<i64>,
        /// Whether an explicit leading `+` or `-` sign was present.
        has_sign: bool,
    },
    /// `<percentage-token>`
    Percentage {
        /// Percentage value (`50%` stores `50.0`).
        value: f64,
        /// Integer value when typed `"integer"` and within `i64` bounds.
        int_value: Option<i64>,
    },
    /// `<dimension-token>`
    Dimension {
        /// Numeric value as `f64`.
        value: f64,
        /// Integer value when typed `"integer"` and within `i64` bounds.
        int_value: Option<i64>,
        /// Decoded unit identifier (original case preserved; compare ASCII-insensitively).
        unit: String,
    },
    /// `<whitespace-token>`
    Whitespace,
    /// `<CDO-token>` (`<!--`)
    Cdo,
    /// `<CDC-token>` (`-->`)
    Cdc,
    /// `<colon-token>` (`:`)
    Colon,
    /// `<semicolon-token>` (`;`)
    Semicolon,
    /// `<comma-token>` (`,`)
    Comma,
    /// `<[-token>` (`[`)
    LeftSquare,
    /// `<]-token>` (`]`)
    RightSquare,
    /// `<(-token>` (`(`)
    LeftParen,
    /// `<)-token>` (`)`)
    RightParen,
    /// `<{-token>` (`{`)
    LeftCurly,
    /// `<}-token>` (`}`)
    RightCurly,
    /// `<EOF-token>`
    Eof,
}
