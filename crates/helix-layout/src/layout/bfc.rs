//! CSS 2.2 Block Formatting Context (BFC) solver with vertical margin collapsing.

use helix_core::{EdgeSizes, HelixError, Rect, Size};

use crate::box_tree::{BoxId, BoxKind, BoxTree, FormattingContextKind};
use crate::fragment_tree::{Fragment, FragmentId, FragmentKind, FragmentTree};
use crate::geometry::{BoxGeometry, ContainingBlock};
use crate::layout::box_model::{
    resolve_border, resolve_definite_content_height, resolve_margin_value, resolve_padding,
    solve_block_horizontal,
};
use crate::layout::flex::layout_flex_container;
use crate::layout::ifc::layout_inline_children;
use crate::layout::margin_collapse::CollapsibleMargin;
use crate::limits::{LayoutLimits, LayoutStats};
use crate::sizing::IntrinsicCache;
use crate::text::TextMeasurer;

/// Context shared across recursive formatting-context layout calls.
pub(crate) struct LayoutCtx<'a> {
    pub(crate) tree: &'a BoxTree,
    pub(crate) measurer: &'a dyn TextMeasurer,
    pub(crate) limits: LayoutLimits,
    pub(crate) stats: &'a mut LayoutStats,
    pub(crate) intrinsic_cache: &'a mut IntrinsicCache,
    pub(crate) out_of_flow: &'a mut Vec<(BoxId, FragmentId)>,
}

/// Output of laying out an in-flow block-level box (carries collapsed margin bounds).
#[derive(Copy, Clone, Debug)]
pub(crate) struct BlockLayoutResult {
    pub(crate) frag_id: FragmentId,
    pub(crate) geometry: BoxGeometry,
    /// Top margin propagated outward when no border/padding/BFC prevents collapsing.
    pub(crate) collapsed_top: CollapsibleMargin,
    /// Bottom margin propagated outward when no border/padding/height/BFC prevents collapsing.
    pub(crate) collapsed_bottom: CollapsibleMargin,
    /// `true` when the box is empty/self-collapsing (zero height, zero vertical border/padding).
    pub(crate) is_self_collapsing: bool,
}

/// Dispatches layout for a single in-flow box inside a containing block.
pub(crate) fn layout_box(
    ctx: &mut LayoutCtx<'_>,
    box_id: BoxId,
    cb: ContainingBlock,
    fragments: &mut FragmentTree,
    depth: usize,
) -> Result<BlockLayoutResult, HelixError> {
    layout_box_with_height(ctx, box_id, cb, fragments, depth, None)
}

/// Dispatches layout for a box with an optional definite stretched cross-axis height (Flexbox §9.8).
pub(crate) fn layout_box_with_height(
    ctx: &mut LayoutCtx<'_>,
    box_id: BoxId,
    cb: ContainingBlock,
    fragments: &mut FragmentTree,
    depth: usize,
    forced_content_h: Option<f32>,
) -> Result<BlockLayoutResult, HelixError> {
    ctx.limits.check_layout_depth(depth)?;
    let Some(layout_box) = ctx.tree.get(box_id) else {
        let frag_id = fragments.alloc(
            Fragment::new(
                Some(box_id),
                None,
                FragmentKind::Anonymous,
                BoxGeometry::default(),
            ),
            ctx.limits,
        )?;
        return Ok(BlockLayoutResult {
            frag_id,
            geometry: BoxGeometry::default(),
            collapsed_top: CollapsibleMargin::ZERO,
            collapsed_bottom: CollapsibleMargin::ZERO,
            is_self_collapsing: true,
        });
    };
    ctx.stats.nodes_visited += 1;
    ctx.stats.nodes_recalculated += 1;

    match layout_box.kind {
        BoxKind::FlexContainer => {
            layout_flex_container(ctx, box_id, cb, fragments, depth, forced_content_h)
        }
        _ => layout_block_box(ctx, box_id, cb, fragments, depth, forced_content_h),
    }
}

/// Lays out a block container (including anonymous block boxes and inline-block boxes).
#[allow(clippy::too_many_lines)]
pub(crate) fn layout_block_box(
    ctx: &mut LayoutCtx<'_>,
    box_id: BoxId,
    cb: ContainingBlock,
    fragments: &mut FragmentTree,
    depth: usize,
    forced_content_h: Option<f32>,
) -> Result<BlockLayoutResult, HelixError> {
    let lbox = ctx.tree.get(box_id).unwrap();
    let style = lbox.style.clone();
    let dom_node = lbox.dom_node;
    let is_anon = matches!(lbox.kind, BoxKind::AnonymousBlock);
    let establishes_bfc = lbox.establishes_bfc();
    let fc = lbox.formatting_context;

    let padding = resolve_padding(&style, cb.width);
    let border = resolve_border(&style);
    let cb_w = cb.width.unwrap_or(0.0);
    let horiz = solve_block_horizontal(&style, cb_w, padding, border);
    let mt = resolve_margin_value(style.reset.margin[0], cb.width).unwrap_or(0.0);
    let mb = resolve_margin_value(style.reset.margin[2], cb.width).unwrap_or(0.0);
    let margin = EdgeSizes::new(mt, horiz.margin_right, mb, horiz.margin_left);

    let definite_h = forced_content_h
        .or_else(|| resolve_definite_content_height(&style, cb.height, padding, border));

    // Allocate fragment early so children can attach to it directly.
    let frag_kind = if is_anon {
        FragmentKind::Anonymous
    } else {
        FragmentKind::Box
    };
    let placeholder_geo = BoxGeometry {
        content_rect: Rect::new(0.0, 0.0, horiz.content_width, definite_h.unwrap_or(0.0)),
        padding,
        border,
        margin,
    };
    let mut frag = Fragment::new(Some(box_id), dom_node, frag_kind, placeholder_geo);
    frag.color = style.color();
    frag.background_color = style.background_color();
    frag.z_index = style.z_index();
    let frag_id = fragments.alloc(frag, ctx.limits)?;

    let can_collapse_top = !establishes_bfc && padding.top == 0.0 && border.top == 0.0;
    let can_collapse_bottom =
        !establishes_bfc && padding.bottom == 0.0 && border.bottom == 0.0 && definite_h.is_none();

    let mut own_top_collapsed = CollapsibleMargin::from_value(mt);
    let mut own_bot_collapsed = CollapsibleMargin::from_value(mb);

    let content_h = match fc {
        FormattingContextKind::Inline => {
            let inner_h = {
                let tree_ref = ctx.tree;
                let measurer = ctx.measurer;
                let limits = ctx.limits;
                let stats = &mut *ctx.stats;
                let intrinsic_cache = &mut *ctx.intrinsic_cache;
                let out_of_flow = &mut *ctx.out_of_flow;
                layout_inline_children(
                    tree_ref,
                    box_id,
                    &style,
                    horiz.content_width,
                    frag_id,
                    fragments,
                    measurer,
                    limits,
                    stats,
                    &mut |ib_id, avail_w, frags, st| {
                        let ib_box = tree_ref.get(ib_id).unwrap();
                        let ib_pad = resolve_padding(&ib_box.style, Some(avail_w));
                        let ib_brd = resolve_border(&ib_box.style);
                        let ib_edge_h = ib_pad.horizontal_sum() + ib_brd.horizontal_sum();
                        let ib_cb_w = match ib_box.style.reset.width {
                            helix_style::ComputedSize::Auto | helix_style::ComputedSize::None => {
                                let intr = intrinsic_cache
                                    .compute_for_box(tree_ref, ib_id, measurer, limits, st)?;
                                intr.max_content.min(avail_w).max(ib_edge_h)
                            }
                            _ => avail_w,
                        };
                        let mut sub_ctx = LayoutCtx {
                            tree: tree_ref,
                            measurer,
                            limits,
                            stats: st,
                            intrinsic_cache,
                            out_of_flow,
                        };
                        let res = layout_box(
                            &mut sub_ctx,
                            ib_id,
                            ContainingBlock::with_width(ib_cb_w),
                            frags,
                            depth + 1,
                        )?;
                        Ok((res.frag_id, res.geometry))
                    },
                )?
            };
            // Record any out-of-flow direct children.
            for child_id in ctx.tree.children(box_id) {
                if ctx.tree.get(child_id).is_some_and(|c| c.is_out_of_flow) {
                    ctx.out_of_flow.push((child_id, frag_id));
                }
            }
            inner_h
        }
        FormattingContextKind::Block
        | FormattingContextKind::Flex
        | FormattingContextKind::None => {
            let child_cb = ContainingBlock {
                width: Some(horiz.content_width),
                height: definite_h,
                origin: helix_core::Point::ZERO,
            };
            let mut cursor_y = 0.0_f32;
            let mut pending_margin = CollapsibleMargin::ZERO;
            let mut saw_in_flow_non_empty = false;

            let children: Vec<BoxId> = ctx.tree.children(box_id).collect();
            for child_id in children {
                let Some(child_box) = ctx.tree.get(child_id) else {
                    continue;
                };
                if child_box.is_out_of_flow {
                    ctx.out_of_flow.push((child_id, frag_id));
                    continue;
                }
                let child_res = layout_box(ctx, child_id, child_cb, fragments, depth + 1)?;
                let child_edge_top = child_res.geometry.border.top + child_res.geometry.padding.top;
                let child_edge_bot =
                    child_res.geometry.border.bottom + child_res.geometry.padding.bottom;

                if child_res.is_self_collapsing {
                    pending_margin.combine(child_res.collapsed_top);
                    pending_margin.combine(child_res.collapsed_bottom);
                    let child_y = cursor_y + pending_margin.resolved() + child_edge_top;
                    fragments.translate_fragment(
                        child_res.frag_id,
                        child_res.geometry.margin.left
                            + child_res.geometry.border.left
                            + child_res.geometry.padding.left,
                        child_y,
                    );
                    fragments.append_child(frag_id, child_res.frag_id);
                    continue;
                }

                if !saw_in_flow_non_empty && can_collapse_top {
                    // Collapse parent top margin with first in-flow child top margin (CSS 2.2 §8.3.1).
                    own_top_collapsed.combine(pending_margin);
                    own_top_collapsed.combine(child_res.collapsed_top);
                    let child_y = child_edge_top;
                    fragments.translate_fragment(
                        child_res.frag_id,
                        child_res.geometry.margin.left
                            + child_res.geometry.border.left
                            + child_res.geometry.padding.left,
                        child_y,
                    );
                    cursor_y =
                        child_res.geometry.content_size().height + child_edge_top + child_edge_bot;
                } else {
                    pending_margin.combine(child_res.collapsed_top);
                    let gap = pending_margin.resolved();
                    let child_y = cursor_y + gap + child_edge_top;
                    fragments.translate_fragment(
                        child_res.frag_id,
                        child_res.geometry.margin.left
                            + child_res.geometry.border.left
                            + child_res.geometry.padding.left,
                        child_y,
                    );
                    cursor_y = child_y + child_res.geometry.content_size().height + child_edge_bot;
                }

                fragments.append_child(frag_id, child_res.frag_id);
                pending_margin = child_res.collapsed_bottom;
                saw_in_flow_non_empty = true;
            }

            if saw_in_flow_non_empty {
                if can_collapse_bottom {
                    own_bot_collapsed.combine(pending_margin);
                } else {
                    cursor_y += pending_margin.resolved();
                }
            } else if can_collapse_top && can_collapse_bottom {
                own_top_collapsed.combine(pending_margin);
            }
            cursor_y
        }
    };

    let final_h = definite_h.unwrap_or(content_h).max(0.0);
    let final_geo = BoxGeometry {
        content_rect: Rect::from_origin_size(
            helix_core::Point::ZERO,
            Size::new(horiz.content_width, final_h),
        ),
        padding,
        border,
        margin,
    };
    if let Some(f) = fragments.get_mut(frag_id) {
        f.geometry = final_geo;
        f.scrollable_overflow = final_geo.padding_rect();
    }

    let is_self_collapsing = !establishes_bfc
        && padding.top == 0.0
        && padding.bottom == 0.0
        && border.top == 0.0
        && border.bottom == 0.0
        && final_h == 0.0;

    if is_self_collapsing {
        own_top_collapsed.combine(own_bot_collapsed);
        own_bot_collapsed = own_top_collapsed;
    }

    Ok(BlockLayoutResult {
        frag_id,
        geometry: final_geo,
        collapsed_top: own_top_collapsed,
        collapsed_bottom: own_bot_collapsed,
        is_self_collapsing,
    })
}
