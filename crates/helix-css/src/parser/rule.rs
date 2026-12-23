//! CSS rule AST (`QualifiedRule` and `AtRule`).

use helix_core::Span;

use crate::parser::at_rule::AtRule;
use crate::parser::component_value::ComponentValue;
use crate::parser::declaration::Declaration;
use crate::selectors::SelectorList;

/// A top-level or nested CSS rule.
#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    /// A style rule (`selector { declarations }`).
    Qualified(QualifiedRule),
    /// An at-rule (`@media ...`, `@layer ...`, etc.).
    At(AtRule),
}

/// A CSS qualified style rule.
#[derive(Clone, Debug, PartialEq)]
pub struct QualifiedRule {
    /// Raw prelude component values before `{`.
    pub prelude: Vec<ComponentValue>,
    /// Parsed Selectors Level 4 list (`None` if invalid or exceeding `max_selector_depth`).
    pub selector_list: Option<SelectorList>,
    /// Declarations parsed from the `{ ... }` body in source order.
    pub declarations: Vec<Declaration>,
    /// Full source byte span of the rule.
    pub span: Span,
}
