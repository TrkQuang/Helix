//! HTML tokenizer output tokens, namespaces, and document quirks mode.

/// XML/HTML element namespace.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Namespace {
    /// Standard HTML namespace (`http://www.w3.org/1999/xhtml`).
    #[default]
    Html,
    /// SVG namespace (`http://www.w3.org/2000/svg`).
    Svg,
    /// `MathML` namespace (`http://www.w3.org/1998/Math/MathML`).
    MathMl,
}

/// Document quirks mode determined during `initial` insertion mode.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum QuirksMode {
    /// Standards mode.
    #[default]
    NoQuirks,
    /// Legacy quirks mode.
    Quirks,
    /// Limited-quirks ("almost standards") mode.
    LimitedQuirks,
}

/// A single element attribute `(name, value)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Attribute {
    /// Attribute name (ASCII-lowercased in HTML namespace).
    pub name: String,
    /// Decoded attribute value.
    pub value: String,
}

impl Attribute {
    /// Creates a new attribute pair.
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

/// Payload for a `DOCTYPE` token.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DoctypeToken {
    /// Lowercased DOCTYPE name, if present.
    pub name: Option<String>,
    /// Public identifier string, if present.
    pub public_id: Option<String>,
    /// System identifier string, if present.
    pub system_id: Option<String>,
    /// Whether the parser must force quirks mode.
    pub force_quirks: bool,
}

/// Payload for a start-tag or end-tag token.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagToken {
    /// ASCII-lowercased tag name.
    pub name: String,
    /// Whether the tag ended with `/>`.
    pub self_closing: bool,
    /// Deduplicated attributes in source order (first wins).
    pub attrs: Vec<Attribute>,
}

/// Tokens produced by [`crate::Tokenizer`] per WHATWG §13.2.5.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    /// A `<!DOCTYPE ...>` declaration token.
    Doctype(DoctypeToken),
    /// A `<tag ...>` or `<tag .../>` start-tag token.
    StartTag(TagToken),
    /// A `</tag>` end-tag token.
    EndTag(TagToken),
    /// A `<!-- ... -->` comment token.
    Comment(String),
    /// One or more coalesced character code points.
    Characters(String),
    /// End-of-file sentinel token.
    Eof,
}
