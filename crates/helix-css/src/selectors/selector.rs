//! Selectors Level 4 AST types.

use crate::selectors::pseudo_class::PseudoClass;
use crate::selectors::specificity::Specificity;

/// A comma-separated list of complex selectors.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectorList(pub Vec<ComplexSelector>);

impl SelectorList {
    /// Returns the highest specificity among all selectors in this list.
    pub fn max_specificity(&self) -> Specificity {
        self.0
            .iter()
            .map(ComplexSelector::specificity)
            .max()
            .unwrap_or(Specificity::ZERO)
    }
}

/// Combinator linking adjacent compound selectors (left-to-right order).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Combinator {
    /// Descendant combinator (` `)
    Descendant,
    /// Child combinator (`>`)
    Child,
    /// Next-sibling combinator (`+`)
    NextSibling,
    /// Subsequent-sibling combinator (`~`)
    SubsequentSibling,
}

/// A chain of compound selectors separated by combinators.
///
/// Invariant: `parts.len() == combinators.len() + 1` (and `parts` is non-empty).
#[derive(Clone, Debug, PartialEq)]
pub struct ComplexSelector {
    /// Compound selectors in left-to-right source order.
    pub parts: Vec<CompoundSelector>,
    /// Combinators between `parts[i]` and `parts[i + 1]`.
    pub combinators: Vec<Combinator>,
}

impl ComplexSelector {
    /// Computes the Selectors Level 4 specificity of this complex selector.
    pub fn specificity(&self) -> Specificity {
        self.parts
            .iter()
            .fold(Specificity::ZERO, |acc, part| acc.add(part.specificity()))
    }
}

/// A relative selector used inside `:has(...)`.
#[derive(Clone, Debug, PartialEq)]
pub struct RelativeSelector {
    /// Implicit or explicit leading combinator relative to the anchor element.
    pub leading_combinator: Combinator,
    /// Remaining complex selector.
    pub selector: ComplexSelector,
}

/// A sequence of simple selectors applying to the same element.
#[derive(Clone, Debug, PartialEq)]
pub struct CompoundSelector {
    /// Simple selectors in source order.
    pub simple: Vec<SimpleSelector>,
}

impl CompoundSelector {
    /// Computes specificity of this compound selector.
    pub fn specificity(&self) -> Specificity {
        self.simple
            .iter()
            .fold(Specificity::ZERO, |acc, s| acc.add(s.specificity()))
    }
}

/// An individual simple selector.
#[derive(Clone, Debug, PartialEq)]
pub enum SimpleSelector {
    /// `*`
    Universal,
    /// Element type selector (e.g. `div`, `svg`, `foreignObject`).
    Type(String),
    /// `#id`
    Id(String),
    /// `.class`
    Class(String),
    /// `[attr]`, `[attr=val]`, etc.
    Attribute(AttributeSelector),
    /// `:pseudo` or `:pseudo(...)`
    PseudoClass(PseudoClass),
}

impl SimpleSelector {
    /// Computes specificity contribution of this simple selector.
    pub fn specificity(&self) -> Specificity {
        match self {
            Self::Universal => Specificity::ZERO,
            Self::Type(_) => Specificity::TYPE,
            Self::Id(_) => Specificity::ID,
            Self::Class(_) | Self::Attribute(_) => Specificity::CLASS,
            Self::PseudoClass(pc) => pc.specificity(),
        }
    }
}

/// Matching operator for an attribute selector.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AttrOp {
    /// `[attr=val]`
    Exact,
    /// `[attr~=val]`
    Includes,
    /// `[attr|=val]`
    DashMatch,
    /// `[attr^=val]`
    Prefix,
    /// `[attr$=val]`
    Suffix,
    /// `[attr*=val]`
    Substring,
}

/// Case-sensitivity flag on an attribute selector.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AttrCaseSensitivity {
    /// Language default (case-sensitive for generic attributes).
    Default,
    /// Explicit ASCII case-insensitive flag (`i` / `I`).
    AsciiCaseInsensitive,
    /// Explicit case-sensitive flag (`s` / `S`).
    CaseSensitive,
}

/// Parsed attribute selector `[name op value flag]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeSelector {
    /// Attribute local name.
    pub name: String,
    /// Optional matching operator (`None` checks attribute presence only).
    pub op: Option<AttrOp>,
    /// Optional comparison value.
    pub value: Option<String>,
    /// Optional `i`/`s` case-sensitivity modifier.
    pub case_sensitivity: AttrCaseSensitivity,
}
