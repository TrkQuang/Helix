//! Immutable Paint-ready Fragment Tree node types (supports multi-fragment boxes).

use helix_core::{Color, Index, Rect};
use helix_dom::NodeId;

use crate::box_tree::BoxId;
use crate::geometry::BoxGeometry;

/// Generational handle referencing a [`Fragment`] inside a [`crate::FragmentTree`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FragmentId(pub Index);

/// Kind of geometric fragment produced by layout.
#[derive(Clone, Debug, PartialEq)]
pub enum FragmentKind {
    /// Box fragment (block, flex item/container, inline-block, or split inline span).
    Box,
    /// Horizontal line box emitted by an Inline Formatting Context.
    Line,
    /// Positioned text run fragment with baseline offset from the fragment top.
    Text {
        /// Whitespace-processed display text for this run.
        text: String,
        /// Baseline offset in CSS pixels from the fragment's content-box top.
        baseline: f32,
    },
    /// Anonymous box fragment.
    Anonymous,
}

/// A finalized layout fragment ready for Phase 6 display-list construction & hit testing.
#[derive(Clone, Debug, PartialEq)]
pub struct Fragment {
    /// Originating [`BoxId`] (`None` for synthetic line boxes).
    pub box_id: Option<BoxId>,
    /// Originating DOM [`NodeId`] (`None` for anonymous boxes / line boxes).
    pub dom_node: Option<NodeId>,
    /// Fragment kind.
    pub kind: FragmentKind,
    /// Final resolved box model geometry relative to parent fragment's content origin.
    pub geometry: BoxGeometry,
    /// Optional clip rectangle (padding box) when `overflow` clips content.
    pub clip_rect: Option<Rect>,
    /// Scrollable overflow bounding rectangle in this fragment's local coordinate space.
    pub scrollable_overflow: Rect,
    /// Stacking level (`z-index`) if specified.
    pub z_index: Option<i32>,
    /// Background color snapshot for paint convenience.
    pub background_color: Color,
    /// Foreground color snapshot for text/border paint convenience.
    pub color: Color,
    /// Parent fragment handle.
    pub parent: Option<FragmentId>,
    /// First child fragment handle.
    pub first_child: Option<FragmentId>,
    /// Last child fragment handle.
    pub last_child: Option<FragmentId>,
    /// Previous sibling fragment handle.
    pub prev_sibling: Option<FragmentId>,
    /// Next sibling fragment handle.
    pub next_sibling: Option<FragmentId>,
}

impl Fragment {
    #[allow(dead_code)]
    pub(crate) fn new(
        box_id: Option<BoxId>,
        dom_node: Option<NodeId>,
        kind: FragmentKind,
        geometry: BoxGeometry,
    ) -> Self {
        let padding_rect = geometry.padding_rect();
        Self {
            box_id,
            dom_node,
            kind,
            geometry,
            clip_rect: None,
            scrollable_overflow: padding_rect,
            z_index: None,
            background_color: Color::TRANSPARENT,
            color: Color::BLACK,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
        }
    }
}
