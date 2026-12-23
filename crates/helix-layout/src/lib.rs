//! Independent CSS Layout Engine for Helix Engine (Phase 5).
//!
//! Transforms `helix_dom::Document` + `helix_style::ComputedStyleMap` into a Paint-ready
//! [`FragmentTree`] via a separated [`BoxTree`] with `#![forbid(unsafe_code)]` and zero
//! external runtime dependencies.

#![forbid(unsafe_code)]

pub mod box_tree;
pub mod fragment_tree;
pub mod geometry;
pub mod layout;
pub mod limits;

pub use box_tree::{BoxChildrenIter, BoxId, BoxKind, BoxTree, FormattingContextKind, LayoutBox};
pub use fragment_tree::{Fragment, FragmentChildrenIter, FragmentId, FragmentKind, FragmentTree};
pub use geometry::{BoxGeometry, ContainingBlock};
pub use limits::{LayoutLimits, LayoutStats};
