//! Independent CSS Syntax Level 3 tokenizer, parser, selectors, values, and property registry.
//!
//! This crate has zero external runtime dependencies and zero DOM dependencies.
//! DOM-coupled selector matching, cascade resolution, custom property substitution,
//! and computed style storage live in `helix-style`.

#![forbid(unsafe_code)]

pub mod limits;
pub mod tokenizer;

pub use limits::CssLimits;
pub use tokenizer::{Token, TokenKind, Tokenizer};
