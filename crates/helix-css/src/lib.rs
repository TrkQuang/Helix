//! Independent CSS Syntax Level 3 tokenizer, parser, selectors, values, and property registry.
//!
//! This crate has zero external runtime dependencies and zero DOM dependencies.
//! DOM-coupled selector matching, cascade resolution, custom property substitution,
//! and computed style storage live in `helix-style`.

#![forbid(unsafe_code)]

pub mod limits;
pub mod parser;
pub mod selectors;
pub mod tokenizer;

pub use limits::CssLimits;
pub use parser::{
    parse_declaration_list, serialize_component_values, AtRule, AtRuleBlock, AtRuleKind, BlockKind,
    ComponentValue, Declaration, DeclarationListResult, QualifiedRule, Rule, Stylesheet,
};
pub use selectors::{
    parse_forgiving_selector_list, parse_selector_list, AnPlusB, AttrCaseSensitivity, AttrOp,
    AttributeSelector, Combinator, ComplexSelector, CompoundSelector, PseudoClass,
    RelativeSelector, SelectorList, SimpleSelector, Specificity,
};
pub use tokenizer::{Token, TokenKind, Tokenizer};
