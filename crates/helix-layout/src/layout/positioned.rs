//! CSS Positioned Layout Level 3 (`static`, `relative`, `absolute`, `fixed`)
//! and CSS Overflow Level 3 (`clip_rect` and `scrollable_overflow` geometry).

use helix_core::{EdgeSizes, HelixError, Rect, Size};
use helix_css::{OverflowValue, PositionValue};
use helix_style::{ComputedLengthPercentageAuto, ComputedStyle};

use crate::box_tree::BoxTree;
use crate::fragment_tree::{FragmentId, FragmentTree};
use crate::geometry::ContainingBlock;
use crate::layout::bfc::{layout_box, LayoutCtx};
use crate::layout::box_model::{
    clamp_content_size, resolve_border, resolve_margin_value, resolve_padding,
    resolve_size_to_content,
};

/// Resolves an inset offset (`top`/`right`/`bottom`/`left`) against containing block axis size.
fn resolve_inset(v: ComputedLengthPercentageAuto, cb_size: f32) -> Option<f32> {
    match v {
        ComputedLengthPercentageAuto::Auto => None,
        ComputedLengthPercentageAuto::Px(px) => Some(px),
        ComputedLengthPercentageAuto::Percentage(p) => Some(cb_size * (p / 100.0)),
    }
}

/// Applies `position: relative` visual offsets in place without affecting siblings.
pub(crate) fn apply_relative_offsets(
    tree: &BoxTree,
    fragments: &mut FragmentTree,
    root_frag: FragmentId,
) {
    let mut stack = vec![root_frag];
    while let Some(fid) = stack.pop() {
        let box_id = fragments.get(fid).and_then(|f| f.box_id);
        let parent_size = fragments
            .get(fid)
            .and_then(|f| f.parent)
            .and_then(|pid| fragments.get(pid))
            .map_or(Size::ZERO, |pf| pf.geometry.content_size());

        if let Some(bid) = box_id {
            if let Some(b) = tree.get(bid) {
                if b.style.position() == PositionValue::Relative {
                    let insets = b.style.insets();
                    let top = resolve_inset(insets[0], parent_size.height);
                    let right = resolve_inset(insets[1], parent_size.width);
                    let bottom = resolve_inset(insets[2], parent_size.height);
                    let left = resolve_inset(insets[3], parent_size.width);

                    // CSS Position 3: if both left & right are specified (LTR), left wins.
                    let dx = match (left, right) {
                        (Some(l), _) => l,
                        (None, Some(r)) => -r,
                        (None, None) => 0.0,
                    };
                    let dy = match (top, bottom) {
                        (Some(t), _) => t,
                        (None, Some(b_val)) => -b_val,
                        (None, None) => 0.0,
                    };
                    if dx != 0.0 || dy != 0.0 {
                        fragments.translate_fragment(fid, dx, dy);
                    }
                }
            }
        }
        for child in fragments.children(fid) {
            stack.push(child);
        }
    }
}

/// Lays out all collected out-of-flow (`position: absolute | fixed`) boxes against their
/// nearest non-static ancestor's padding box (or viewport ICB for `fixed` / no ancestor).
#[allow(clippy::too_many_lines)]
pub(crate) fn layout_out_of_flow_boxes(
    ctx: &mut LayoutCtx<'_>,
    fragments: &mut FragmentTree,
    viewport_cb: ContainingBlock,
    root_frag: FragmentId,
) -> Result<(), HelixError> {
    let mut processed = 0_usize;
    while !ctx.out_of_flow.is_empty() {
        let pending = std::mem::take(ctx.out_of_flow);
        for (box_id, static_parent_frag) in pending {
            processed += 1;
            ctx.limits.check_layout_nodes(processed)?;
            let Some(oof_box) = ctx.tree.get(box_id) else {
                continue;
            };
            let style = oof_box.style.clone();
            let is_fixed = style.position() == PositionValue::Fixed;

            let (cb_frag, cb_rect) = if is_fixed {
                (
                    root_frag,
                    Rect::new(
                        0.0,
                        0.0,
                        viewport_cb.width.unwrap_or(0.0),
                        viewport_cb.height.unwrap_or(0.0),
                    ),
                )
            } else {
                find_positioned_containing_block(
                    ctx.tree,
                    fragments,
                    static_parent_frag,
                    root_frag,
                    viewport_cb,
                )
            };

            let pad = resolve_padding(&style, Some(cb_rect.size.width));
            let brd = resolve_border(&style);
            let edge_h = pad.horizontal_sum() + brd.horizontal_sum();
            let edge_v = pad.vertical_sum() + brd.vertical_sum();

            let insets = style.insets();
            let top = resolve_inset(insets[0], cb_rect.size.height);
            let right = resolve_inset(insets[1], cb_rect.size.width);
            let bottom = resolve_inset(insets[2], cb_rect.size.height);
            let left = resolve_inset(insets[3], cb_rect.size.width);

            let ml = resolve_margin_value(style.reset.margin[3], Some(cb_rect.size.width));
            let mr = resolve_margin_value(style.reset.margin[1], Some(cb_rect.size.width));
            let mt = resolve_margin_value(style.reset.margin[0], Some(cb_rect.size.width));
            let mb = resolve_margin_value(style.reset.margin[2], Some(cb_rect.size.width));

            let intr = ctx.intrinsic_cache.compute_for_box(
                ctx.tree,
                box_id,
                ctx.measurer,
                ctx.limits,
                ctx.stats,
            )?;

            let spec_w = resolve_size_to_content(
                style.reset.width,
                Some(cb_rect.size.width),
                style.reset.box_sizing,
                edge_h,
            );
            let (x_pos, content_w, left_m, right_m) = solve_abs_axis(
                cb_rect.size.width,
                left,
                right,
                spec_w,
                ml,
                mr,
                edge_h,
                (intr.max_content - edge_h).max(0.0),
                &style,
                true,
            );

            let cb_for_box = ContainingBlock {
                width: Some(content_w + edge_h),
                height: Some(cb_rect.size.height),
                origin: helix_core::Point::ZERO,
            };
            let res = layout_box(ctx, box_id, cb_for_box, fragments, 1)?;
            let spec_h = resolve_size_to_content(
                style.reset.height,
                Some(cb_rect.size.height),
                style.reset.box_sizing,
                edge_v,
            );
            let (y_pos, content_h, top_m, bottom_m) = solve_abs_axis(
                cb_rect.size.height,
                top,
                bottom,
                spec_h,
                mt,
                mb,
                edge_v,
                res.geometry.content_size().height,
                &style,
                false,
            );

            if let Some(f) = fragments.get_mut(res.frag_id) {
                f.geometry.content_rect = Rect::new(
                    cb_rect.origin.x + x_pos + left_m + brd.left + pad.left,
                    cb_rect.origin.y + y_pos + top_m + brd.top + pad.top,
                    content_w,
                    content_h,
                );
                f.geometry.margin = EdgeSizes::new(top_m, right_m, bottom_m, left_m);
                f.scrollable_overflow = f.geometry.padding_rect();
            }
            fragments.append_child(cb_frag, res.frag_id);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn solve_abs_axis(
    cb_size: f32,
    start: Option<f32>,
    end: Option<f32>,
    explicit_content: Option<f32>,
    m_start: Option<f32>,
    m_end: Option<f32>,
    edge_sum: f32,
    auto_content: f32,
    style: &ComputedStyle,
    is_horiz: bool,
) -> (f32, f32, f32, f32) {
    let (min_s, max_s) = if is_horiz {
        (style.reset.min_width, style.reset.max_width)
    } else {
        (style.reset.min_height, style.reset.max_height)
    };
    let min_v = resolve_size_to_content(min_s, Some(cb_size), style.reset.box_sizing, edge_sum);
    let max_v = resolve_size_to_content(max_s, Some(cb_size), style.reset.box_sizing, edge_sum);

    let (pos, content, ms, me) = match (start, explicit_content, end) {
        (Some(s), Some(w), Some(e)) => {
            let cw = clamp_content_size(w, min_v, max_v);
            let rem = cb_size - s - e - cw - edge_sum;
            match (m_start, m_end) {
                (None, None) => (s, cw, (rem * 0.5).max(0.0), (rem * 0.5).max(0.0)),
                (None, Some(me)) => (s, cw, rem - me, me),
                (Some(ms), None) => (s, cw, ms, rem - ms),
                (Some(ms), Some(me)) => (s, cw, ms, me),
            }
        }
        (Some(s), None, Some(e)) => {
            let ms = m_start.unwrap_or(0.0);
            let me = m_end.unwrap_or(0.0);
            let cw = clamp_content_size(cb_size - s - e - edge_sum - ms - me, min_v, max_v);
            (s, cw, ms, me)
        }
        (Some(s), Some(w), None) => (
            s,
            clamp_content_size(w, min_v, max_v),
            m_start.unwrap_or(0.0),
            m_end.unwrap_or(0.0),
        ),
        (None, Some(w), Some(e)) => {
            let cw = clamp_content_size(w, min_v, max_v);
            let ms = m_start.unwrap_or(0.0);
            let me = m_end.unwrap_or(0.0);
            (cb_size - e - cw - edge_sum - ms - me, cw, ms, me)
        }
        (Some(s), None, None) => (
            s,
            clamp_content_size(auto_content, min_v, max_v),
            m_start.unwrap_or(0.0),
            m_end.unwrap_or(0.0),
        ),
        (None, None, Some(e)) => {
            let cw = clamp_content_size(auto_content, min_v, max_v);
            let ms = m_start.unwrap_or(0.0);
            let me = m_end.unwrap_or(0.0);
            (cb_size - e - cw - edge_sum - ms - me, cw, ms, me)
        }
        (None, Some(w), None) => (
            0.0,
            clamp_content_size(w, min_v, max_v),
            m_start.unwrap_or(0.0),
            m_end.unwrap_or(0.0),
        ),
        (None, None, None) => (
            0.0,
            clamp_content_size(auto_content, min_v, max_v),
            m_start.unwrap_or(0.0),
            m_end.unwrap_or(0.0),
        ),
    };
    (pos, content, ms, me)
}

fn find_positioned_containing_block(
    tree: &BoxTree,
    fragments: &FragmentTree,
    start_frag: FragmentId,
    root_frag: FragmentId,
    viewport_cb: ContainingBlock,
) -> (FragmentId, Rect) {
    let mut cur = Some(start_frag);
    while let Some(fid) = cur {
        if let Some(frag) = fragments.get(fid) {
            if let Some(bid) = frag.box_id {
                if let Some(b) = tree.get(bid) {
                    if b.style.position() != PositionValue::Static {
                        // Padding box relative to this positioned ancestor's content origin.
                        let pad_rel = Rect::new(
                            -frag.geometry.padding.left,
                            -frag.geometry.padding.top,
                            frag.geometry.padding_rect().size.width,
                            frag.geometry.padding_rect().size.height,
                        );
                        return (fid, pad_rel);
                    }
                }
            }
            cur = frag.parent;
        } else {
            break;
        }
    }
    (
        root_frag,
        Rect::new(
            0.0,
            0.0,
            viewport_cb.width.unwrap_or(0.0),
            viewport_cb.height.unwrap_or(0.0),
        ),
    )
}

/// Computes `clip_rect` and bottom-up `scrollable_overflow` across the entire fragment tree.
pub(crate) fn compute_overflow_and_clips(
    tree: &BoxTree,
    fragments: &mut FragmentTree,
    root_frag: FragmentId,
) {
    // Post-order via two stacks (non-recursive).
    let mut order = Vec::new();
    let mut stack = vec![root_frag];
    while let Some(fid) = stack.pop() {
        order.push(fid);
        for child in fragments.children(fid) {
            stack.push(child);
        }
    }
    for fid in order.into_iter().rev() {
        let Some(frag) = fragments.get(fid) else {
            continue;
        };
        let pad_rect = frag.geometry.padding_rect();
        let (ov_x, ov_y) = frag
            .box_id
            .and_then(|bid| tree.get(bid))
            .map_or((OverflowValue::Visible, OverflowValue::Visible), |b| {
                (b.style.reset.overflow_x, b.style.reset.overflow_y)
            });
        let clips = ov_x != OverflowValue::Visible || ov_y != OverflowValue::Visible;
        let clip_rect = clips.then_some(pad_rect);

        let mut scroll_ov = pad_rect;
        for child in fragments.children(fid) {
            if let Some(cf) = fragments.get(child) {
                let child_box = cf.geometry.border_rect().union(cf.scrollable_overflow);
                scroll_ov = scroll_ov.union(child_box);
            }
        }
        if let Some(f) = fragments.get_mut(fid) {
            f.clip_rect = clip_rect;
            f.scrollable_overflow = scroll_ov;
        }
    }
}
