//! Top-level `LayoutEngine`, incremental relayout, and tree formatting helpers for CLI/debugging.

use std::fmt::Write as _;

use helix_core::{DiagnosticSink, HelixError};
use helix_dom::Document;
use helix_style::{ComputedStyleMap, Viewport};

use crate::box_tree::{BoxId, BoxKind, BoxTree};
use crate::fragment_tree::{FragmentId, FragmentKind, FragmentTree};
use crate::geometry::ContainingBlock;
use crate::invalidation::LayoutInvalidator;
use crate::layout::bfc::{layout_box, LayoutCtx};
use crate::layout::positioned::{
    apply_relative_offsets, compute_overflow_and_clips, layout_out_of_flow_boxes,
};
use crate::limits::{LayoutLimits, LayoutStats};
use crate::sizing::IntrinsicCache;
use crate::text::{FixedMetricsTextMeasurer, TextMeasurer};

/// Complete result of a Helix layout pass ready for Phase 6 Paint.
#[derive(Debug)]
pub struct LayoutOutput {
    /// Abstract CSS Box Tree.
    pub box_tree: BoxTree,
    /// Immutable finalized Fragment Tree.
    pub fragment_tree: FragmentTree,
    /// Performance and reuse counters.
    pub stats: LayoutStats,
    /// Bounded diagnostic sink.
    pub diagnostics: DiagnosticSink,
    /// Reusable intrinsic cache preserved for incremental relayouts.
    pub intrinsic_cache: IntrinsicCache,
    /// Last root viewport used (enables incremental subtree reuse checks).
    pub viewport: Viewport,
}

/// Configurable layout engine transforming DOM + computed styles into geometric fragments.
#[derive(Debug)]
pub struct LayoutEngine {
    viewport: Viewport,
    limits: LayoutLimits,
}

impl Default for LayoutEngine {
    fn default() -> Self {
        Self::new(Viewport::default())
    }
}

impl LayoutEngine {
    /// Creates a layout engine for the given `viewport` with default [`LayoutLimits`].
    pub fn new(viewport: Viewport) -> Self {
        Self {
            viewport,
            limits: LayoutLimits::default(),
        }
    }

    /// Configures defensive [`LayoutLimits`].
    #[must_use]
    pub const fn with_limits(mut self, limits: LayoutLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Lays out a document using [`FixedMetricsTextMeasurer`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] if any configured ceiling is breached.
    pub fn layout_document(
        &self,
        doc: &Document,
        styles: &ComputedStyleMap,
    ) -> Result<LayoutOutput, HelixError> {
        self.layout_document_with_measurer(doc, styles, &FixedMetricsTextMeasurer::default())
    }

    /// Lays out a document using a caller-supplied [`TextMeasurer`] (e.g. `parley` in Phase 6).
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] if any configured ceiling is breached.
    pub fn layout_document_with_measurer(
        &self,
        doc: &Document,
        styles: &ComputedStyleMap,
        measurer: &dyn TextMeasurer,
    ) -> Result<LayoutOutput, HelixError> {
        let box_tree = BoxTree::build(doc, styles, self.limits)?;
        let mut intrinsic_cache = IntrinsicCache::new();
        self.run_layout_pass(box_tree, &mut intrinsic_cache, None, None, measurer)
    }

    /// Re-runs layout in place on an existing [`LayoutOutput`] without cloning [`BoxTree`],
    /// reusing clean subtree fragments whenever viewport dimensions match.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] if any configured ceiling is breached.
    pub fn relayout_incremental(
        &self,
        prev: &mut LayoutOutput,
        invalidator: &mut LayoutInvalidator,
        measurer: &dyn TextMeasurer,
    ) -> Result<(), HelixError> {
        let can_reuse = (prev.viewport.width - self.viewport.width).abs() < 1e-4
            && (prev.viewport.height - self.viewport.height).abs() < 1e-4;
        let box_tree_ref = &prev.box_tree;
        let mut fragments = FragmentTree::new();
        let mut stats = LayoutStats {
            layout_boxes: box_tree_ref.node_count(),
            layout_passes: 1,
            ..LayoutStats::default()
        };
        self.limits.check_layout_passes(stats.layout_passes)?;

        let mut out_of_flow = Vec::new();
        let cb = ContainingBlock::definite(self.viewport.width, self.viewport.height);

        if let Some(root_box) = box_tree_ref.root() {
            let root_frag = if can_reuse && invalidator.is_clean(root_box) {
                if let Some(prev_root) = prev.fragment_tree.root() {
                    if let Some((cloned, count)) =
                        fragments.clone_subtree_from(&prev.fragment_tree, prev_root, self.limits)?
                    {
                        stats.nodes_reused += count;
                        cloned
                    } else {
                        self.full_pass_inner(
                            box_tree_ref,
                            root_box,
                            cb,
                            &mut fragments,
                            &mut prev.intrinsic_cache,
                            &mut out_of_flow,
                            measurer,
                            &mut stats,
                        )?
                    }
                } else {
                    self.full_pass_inner(
                        box_tree_ref,
                        root_box,
                        cb,
                        &mut fragments,
                        &mut prev.intrinsic_cache,
                        &mut out_of_flow,
                        measurer,
                        &mut stats,
                    )?
                }
            } else {
                self.full_pass_inner(
                    box_tree_ref,
                    root_box,
                    cb,
                    &mut fragments,
                    &mut prev.intrinsic_cache,
                    &mut out_of_flow,
                    measurer,
                    &mut stats,
                )?
            };
            fragments.root = Some(root_frag);
        }

        invalidator.clear();
        stats.fragments = fragments.node_count();
        stats.peak_temporary_bytes = stats
            .peak_temporary_bytes
            .max(prev.intrinsic_cache.tracked_bytes());

        prev.fragment_tree = fragments;
        prev.stats = stats;
        prev.viewport = self.viewport;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn full_pass_inner(
        &self,
        box_tree: &BoxTree,
        root_box: BoxId,
        cb: ContainingBlock,
        fragments: &mut FragmentTree,
        intrinsic_cache: &mut IntrinsicCache,
        out_of_flow: &mut Vec<(BoxId, FragmentId)>,
        measurer: &dyn TextMeasurer,
        stats: &mut LayoutStats,
    ) -> Result<FragmentId, HelixError> {
        let mut ctx = LayoutCtx {
            tree: box_tree,
            measurer,
            limits: self.limits,
            stats,
            intrinsic_cache,
            out_of_flow,
        };
        let res = layout_box(&mut ctx, root_box, cb, fragments, 1)?;
        let root_frag = res.frag_id;
        layout_out_of_flow_boxes(&mut ctx, fragments, cb, root_frag)?;
        apply_relative_offsets(box_tree, fragments, root_frag);
        compute_overflow_and_clips(box_tree, fragments, root_frag);
        Ok(root_frag)
    }

    fn run_layout_pass(
        &self,
        box_tree: BoxTree,
        intrinsic_cache: &mut IntrinsicCache,
        _prev_fragments: Option<&FragmentTree>,
        _invalidator: Option<&LayoutInvalidator>,
        measurer: &dyn TextMeasurer,
    ) -> Result<LayoutOutput, HelixError> {
        let mut fragments = FragmentTree::new();
        let mut stats = LayoutStats {
            layout_boxes: box_tree.node_count(),
            layout_passes: 1,
            ..LayoutStats::default()
        };
        self.limits.check_layout_passes(stats.layout_passes)?;
        let mut out_of_flow = Vec::new();
        let cb = ContainingBlock::definite(self.viewport.width, self.viewport.height);

        if let Some(root_box) = box_tree.root() {
            let root_frag = self.full_pass_inner(
                &box_tree,
                root_box,
                cb,
                &mut fragments,
                intrinsic_cache,
                &mut out_of_flow,
                measurer,
                &mut stats,
            )?;
            fragments.root = Some(root_frag);
        }

        stats.fragments = fragments.node_count();
        stats.peak_temporary_bytes = stats
            .peak_temporary_bytes
            .max(intrinsic_cache.tracked_bytes());

        Ok(LayoutOutput {
            box_tree,
            fragment_tree: fragments,
            stats,
            diagnostics: DiagnosticSink::new(1_000),
            intrinsic_cache: std::mem::take(intrinsic_cache),
            viewport: self.viewport,
        })
    }
}

/// Formats a [`BoxTree`] into a human-readable indented summary.
pub fn format_box_tree(tree: &BoxTree) -> String {
    let mut out = String::new();
    if let Some(root) = tree.root() {
        write_box_node(tree, root, 0, &mut out);
    }
    out
}

fn write_box_node(tree: &BoxTree, id: BoxId, depth: usize, out: &mut String) {
    let Some(b) = tree.get(id) else {
        return;
    };
    let indent = "  ".repeat(depth);
    let kind_str = match &b.kind {
        BoxKind::BlockContainer => String::from("Block"),
        BoxKind::InlineBox => String::from("Inline"),
        BoxKind::InlineBlock => String::from("InlineBlock"),
        BoxKind::FlexContainer => String::from("Flex"),
        BoxKind::TextRun(t) => format!("Text({t:?})"),
        BoxKind::AnonymousBlock => String::from("AnonBlock"),
        BoxKind::AnonymousInline => String::from("AnonInline"),
    };
    let oof = if b.is_out_of_flow { " [OOF]" } else { "" };
    let _ = writeln!(out, "{indent}{kind_str} fc={:?}{oof}", b.formatting_context);
    for child in tree.children(id) {
        write_box_node(tree, child, depth + 1, out);
    }
}

/// Formats a [`FragmentTree`] into a human-readable indented geometry report.
pub fn format_fragment_tree(tree: &FragmentTree) -> String {
    let mut out = String::new();
    if let Some(root) = tree.root() {
        write_frag_node(tree, root, 0, &mut out);
    }
    out
}

fn write_frag_node(tree: &FragmentTree, id: FragmentId, depth: usize, out: &mut String) {
    let Some(f) = tree.get(id) else {
        return;
    };
    let indent = "  ".repeat(depth);
    let r = f.geometry.content_rect;
    let label = match &f.kind {
        FragmentKind::Box => String::from("Box"),
        FragmentKind::Line => String::from("Line"),
        FragmentKind::Text { text, .. } => format!("Text({text:?})"),
        FragmentKind::Anonymous => String::from("Anon"),
    };
    let clip = f.clip_rect.map_or_else(String::new, |c| {
        format!(
            " clip=({:.1},{:.1},{:.1}x{:.1})",
            c.origin.x, c.origin.y, c.size.width, c.size.height
        )
    });
    let _ = writeln!(
        out,
        "{indent}{label} content=({:.1},{:.1},{:.1}x{:.1}) border=({:.1},{:.1},{:.1}x{:.1}){clip}",
        r.origin.x,
        r.origin.y,
        r.size.width,
        r.size.height,
        f.geometry.border_rect().origin.x,
        f.geometry.border_rect().origin.y,
        f.geometry.border_rect().size.width,
        f.geometry.border_rect().size.height
    );
    for child in tree.children(id) {
        write_frag_node(tree, child, depth + 1, out);
    }
}
