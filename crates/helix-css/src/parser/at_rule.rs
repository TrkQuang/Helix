//! CSS at-rule representation and preservation (never drops unknown at-rules).

use helix_core::Span;

use crate::parser::component_value::ComponentValue;
use crate::parser::declaration::Declaration;
use crate::parser::rule::Rule;

/// Known CSS at-rule categories recognized by the parser.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AtRuleKind {
    /// `@media`
    Media,
    /// `@supports`
    Supports,
    /// `@font-face`
    FontFace,
    /// `@import`
    Import,
    /// `@keyframes` (or `-webkit-keyframes` normalized only via `name`)
    Keyframes,
    /// `@layer`
    Layer,
    /// `@container`
    Container,
    /// `@namespace`
    Namespace,
    /// `@charset`
    Charset,
    /// Any other vendor/future/unknown at-rule (preserved verbatim).
    Unknown,
}

impl AtRuleKind {
    /// Classifies an at-keyword name (ASCII case-insensitive).
    pub fn from_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "media" => Self::Media,
            "supports" => Self::Supports,
            "font-face" => Self::FontFace,
            "import" => Self::Import,
            "keyframes" => Self::Keyframes,
            "layer" => Self::Layer,
            "container" => Self::Container,
            "namespace" => Self::Namespace,
            "charset" => Self::Charset,
            _ => Self::Unknown,
        }
    }
}

/// Parsed body of an at-rule block.
#[derive(Clone, Debug, PartialEq)]
pub enum AtRuleBlock {
    /// Nested rule list (`@media`, `@supports`, `@layer { ... }`, `@container`).
    Rules(Vec<Rule>),
    /// Declaration list (`@font-face { ... }`).
    Declarations(Vec<Declaration>),
    /// Uninterpreted raw component values (`@keyframes`, unknown at-rules).
    Raw(Vec<ComponentValue>),
}

/// A parsed CSS at-rule.
#[derive(Clone, Debug, PartialEq)]
pub struct AtRule {
    /// At-keyword name without leading `@` (ASCII-lowercased).
    pub name: String,
    /// Recognized at-rule category.
    pub kind: AtRuleKind,
    /// Prelude component values before `;` or `{`.
    pub prelude: Vec<ComponentValue>,
    /// Optional `{ ... }` body (`None` for statement at-rules like `@import`, `@charset`, `@layer a, b;`).
    pub block: Option<AtRuleBlock>,
    /// Source byte span.
    pub span: Span,
}

impl AtRule {
    /// Extracts comma-separated `@layer` names from a statement or block prelude.
    ///
    /// Returns an empty `Vec` for anonymous `@layer { ... }` blocks or non-`@layer` rules.
    pub fn layer_names(&self) -> Vec<String> {
        if self.kind != AtRuleKind::Layer {
            return Vec::new();
        }
        let mut names = Vec::new();
        let mut current = String::new();
        for cv in &self.prelude {
            match cv {
                ComponentValue::Token(tok) => match &tok.kind {
                    crate::tokenizer::TokenKind::Ident(s) => current.push_str(s),
                    crate::tokenizer::TokenKind::Delim('.') => current.push('.'),
                    crate::tokenizer::TokenKind::Comma if !current.is_empty() => {
                        names.push(std::mem::take(&mut current));
                    }
                    _ => {}
                },
                ComponentValue::SimpleBlock { .. } | ComponentValue::Function { .. } => {}
            }
        }
        if !current.is_empty() {
            names.push(current);
        }
        names
    }
}
