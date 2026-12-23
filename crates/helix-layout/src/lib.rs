//! Independent CSS Layout Engine for Helix Engine (Phase 5).
//!
//! Transforms `helix_dom::Document` + `helix_style::ComputedStyleMap` into a Paint-ready
//! [`FragmentTree`] via a separated [`BoxTree`] with `#![forbid(unsafe_code)]` and zero
//! external runtime dependencies.

#![forbid(unsafe_code)]

pub mod box_tree;
pub mod engine;
pub mod fragment_tree;
pub mod geometry;
pub mod invalidation;
pub mod layout;
pub mod limits;
pub mod sizing;
pub mod text;

pub use box_tree::{BoxChildrenIter, BoxId, BoxKind, BoxTree, FormattingContextKind, LayoutBox};
pub use engine::{format_box_tree, format_fragment_tree, LayoutEngine, LayoutOutput};
pub use fragment_tree::{Fragment, FragmentChildrenIter, FragmentId, FragmentKind, FragmentTree};
pub use geometry::{BoxGeometry, ContainingBlock};
pub use invalidation::{DirtyFlags, LayoutInvalidator};
pub use limits::{LayoutLimits, LayoutStats};
pub use sizing::{IntrinsicCache, IntrinsicSizes};
pub use text::{
    allows_soft_wrap, collapses_spaces, preserves_newlines, segment_text, FixedMetricsTextMeasurer,
    FontMetrics, TextMeasurer, TextSegment, TextStyleKey,
};
