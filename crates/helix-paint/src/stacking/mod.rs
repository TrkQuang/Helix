//! Stacking context tree builder implementing CSS 2.2 §9.9 & Appendix E classification.

pub mod context;

pub use context::{PaintRef, StackingContext};

use std::collections::HashMap;

use helix_core::{HelixError, Point, Rect};
use helix_css::{OverflowValue, PositionValue};
use helix_layout::{BoxKind, BoxTree, FragmentId, FragmentKind, FragmentTree};
use helix_style::{ComputedLengthPercentage, ComputedStyle};

use crate::display_list::{BorderRadii, ClipRegion};
use crate::limits::PaintLimits;

/// Extracts resolved corner radii for a box given its border-box width and height.
pub(crate) fn resolve_border_radii(style: &ComputedStyle, border_rect: Rect) -> BorderRadii {
    let raw = style.border_radius();
    let resolve = |lp: ComputedLengthPercentage, axis: f32| match lp {
        ComputedLengthPercentage::Px(px) => px.max(0.0),
        ComputedLengthPercentage::Percentage(p) => (axis * (p / 100.0)).max(0.0),
    };
    let w = border_rect.size.width.max(0.0);
    let h = border_rect.size.height.max(0.0);
    BorderRadii {
        top_left: [resolve(raw[0][0], w), resolve(raw[0][1], h)],
        top_right: [resolve(raw[1][0], w), resolve(raw[1][1], h)],
        bottom_right: [resolve(raw[2][0], w), resolve(raw[2][1], h)],
        bottom_left: [resolve(raw[3][0], w), resolve(raw[3][1], h)],
    }
    .normalized(w, h)
}

/// Computes the clip region for a fragment if `overflow` clips content.
pub(crate) fn fragment_clip_region(
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    frag_id: FragmentId,
    parent_origin: Point,
) -> Option<ClipRegion> {
    let frag = frag_tree.get(frag_id)?;
    let local_clip = frag.clip_rect?;
    let abs_clip = Rect::new(
        local_clip.origin.x + parent_origin.x,
        local_clip.origin.y + parent_origin.y,
        local_clip.size.width,
        local_clip.size.height,
    );
    let radii = frag
        .box_id
        .and_then(|bid| box_tree.get(bid))
        .map_or(BorderRadii::ZERO, |b| {
            let local_border = frag.geometry.border_rect();
            let outer = resolve_border_radii(&b.style, local_border);
            if outer.is_zero() {
                BorderRadii::ZERO
            } else {
                outer.deflate(
                    frag.geometry.border.top,
                    frag.geometry.border.right,
                    frag.geometry.border.bottom,
                    frag.geometry.border.left,
                )
            }
        });
    let _ = (OverflowValue::Visible, OverflowValue::Hidden);
    Some(ClipRegion {
        rect: abs_clip,
        radii,
    })
}

/// Checks whether a fragment establishes a new CSS stacking context and returns its effective `z-index`.
fn stacking_context_z_index(
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    frag_id: FragmentId,
    is_root: bool,
) -> Option<(i32, f32)> {
    let frag = frag_tree.get(frag_id)?;
    let Some(box_id) = frag.box_id else {
        return is_root.then_some((0, 1.0));
    };
    let Some(lbox) = box_tree.get(box_id) else {
        return is_root.then_some((0, 1.0));
    };
    let opacity = lbox.style.opacity().clamp(0.0, 1.0);
    if is_root {
        return Some((0, opacity));
    }
    let is_positioned = lbox.style.position() != PositionValue::Static;
    let is_flex_item = lbox
        .parent
        .and_then(|pid| box_tree.get(pid))
        .is_some_and(|p| matches!(p.kind, BoxKind::FlexContainer));
    let explicit_z = lbox.style.z_index().or(frag.z_index);

    if (is_positioned || is_flex_item) && explicit_z.is_some() {
        return Some((explicit_z.unwrap_or(0), opacity));
    }
    if opacity < 1.0 {
        return Some((explicit_z.unwrap_or(0), opacity));
    }
    None
}

/// Builds the complete, sorted [`StackingContext`] tree from `(&BoxTree, &FragmentTree)`.
///
/// # Errors
/// Returns [`HelixError::LimitExceeded`] if `max_stacking_depth` is exceeded.
pub fn build_stacking_tree(
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    limits: PaintLimits,
) -> Result<Option<StackingContext>, HelixError> {
    build_stacking_tree_with_scrolls(box_tree, frag_tree, limits, &HashMap::new())
}

/// Builds a [`StackingContext`] tree applying per-fragment container scroll offsets.
///
/// Each fragment's own `clip_rect` stays fixed in parent space while its children are
/// translated by `-scroll_offset`, enabling zero-relayout scrolling.
///
/// # Errors
/// Returns [`HelixError::LimitExceeded`] if `max_stacking_depth` is exceeded.
pub fn build_stacking_tree_with_scrolls<S: std::hash::BuildHasher>(
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    limits: PaintLimits,
    scroll_offsets: &HashMap<FragmentId, Point, S>,
) -> Result<Option<StackingContext>, HelixError> {
    let Some(root_frag) = frag_tree.root() else {
        return Ok(None);
    };
    limits.check_stacking_depth(1)?;
    let mut order_counter = 0_usize;
    let root_opacity = frag_tree
        .get(root_frag)
        .and_then(|f| f.box_id)
        .and_then(|bid| box_tree.get(bid))
        .map_or(1.0, |b| b.style.opacity().clamp(0.0, 1.0));
    let root_bounds = abs_bounds_with_overflow(frag_tree, root_frag, Point::ZERO);
    let root_ref = PaintRef {
        frag_id: root_frag,
        parent_origin: Point::ZERO,
        inherited_clips: Vec::new(),
        tree_order: order_counter,
        opacity: root_opacity,
    };
    order_counter += 1;

    let mut root_ctx = StackingContext::new(root_ref, 0, root_bounds);
    let mut root_clips = Vec::new();
    if let Some(clip) = fragment_clip_region(box_tree, frag_tree, root_frag, Point::ZERO) {
        root_clips.push(clip);
    }
    let root_scroll = scroll_offsets
        .get(&root_frag)
        .copied()
        .unwrap_or(Point::ZERO);
    let root_content_origin = frag_tree.get(root_frag).map_or(Point::ZERO, |f| {
        Point::new(
            f.geometry.content_rect.origin.x - root_scroll.x,
            f.geometry.content_rect.origin.y - root_scroll.y,
        )
    });

    collect_children(
        box_tree,
        frag_tree,
        root_frag,
        root_content_origin,
        &root_clips,
        &mut root_ctx,
        1,
        limits,
        &mut order_counter,
        scroll_offsets,
    )?;
    root_ctx.sort_children();
    Ok(Some(root_ctx))
}

fn abs_bounds_with_overflow(
    frag_tree: &FragmentTree,
    frag_id: FragmentId,
    parent_origin: Point,
) -> Rect {
    let Some(f) = frag_tree.get(frag_id) else {
        return Rect::ZERO;
    };
    let local = f.geometry.border_rect().union(f.scrollable_overflow);
    Rect::new(
        local.origin.x + parent_origin.x,
        local.origin.y + parent_origin.y,
        local.size.width.max(0.0),
        local.size.height.max(0.0),
    )
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn collect_children<S: std::hash::BuildHasher>(
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    parent_frag: FragmentId,
    parent_content_origin: Point,
    active_clips: &[ClipRegion],
    owner_ctx: &mut StackingContext,
    stacking_depth: usize,
    limits: PaintLimits,
    order_counter: &mut usize,
    scroll_offsets: &HashMap<FragmentId, Point, S>,
) -> Result<(), HelixError> {
    for child_id in frag_tree.children(parent_frag) {
        let Some(child) = frag_tree.get(child_id) else {
            continue;
        };
        let tree_order = *order_counter;
        *order_counter += 1;

        let child_scroll = scroll_offsets
            .get(&child_id)
            .copied()
            .unwrap_or(Point::ZERO);
        let child_content_origin = Point::new(
            parent_content_origin.x + child.geometry.content_rect.origin.x - child_scroll.x,
            parent_content_origin.y + child.geometry.content_rect.origin.y - child_scroll.y,
        );

        let mut next_clips = active_clips;
        let extended_clips;
        let own_clip = fragment_clip_region(box_tree, frag_tree, child_id, parent_content_origin);
        if let Some(c) = own_clip {
            let mut v = active_clips.to_vec();
            v.push(c);
            extended_clips = v;
            next_clips = &extended_clips;
        }

        // Check if this child establishes a new stacking context.
        if let Some((z, opacity)) = stacking_context_z_index(box_tree, frag_tree, child_id, false) {
            limits.check_stacking_depth(stacking_depth + 1)?;
            let bounds = abs_bounds_with_overflow(frag_tree, child_id, parent_content_origin);
            let child_ref = PaintRef {
                frag_id: child_id,
                parent_origin: parent_content_origin,
                inherited_clips: active_clips.to_vec(),
                tree_order,
                opacity,
            };
            let mut child_ctx = StackingContext::new(child_ref, z, bounds);
            collect_children(
                box_tree,
                frag_tree,
                child_id,
                child_content_origin,
                next_clips,
                &mut child_ctx,
                stacking_depth + 1,
                limits,
                order_counter,
                scroll_offsets,
            )?;
            if z < 0 {
                owner_ctx.negative_contexts.push(child_ctx);
            } else {
                owner_ctx.non_negative_contexts.push(child_ctx);
            }
            continue;
        }

        let is_positioned_auto = child
            .box_id
            .and_then(|bid| box_tree.get(bid))
            .is_some_and(|b| b.style.position() != PositionValue::Static);

        if is_positioned_auto {
            // Phase 6: positioned element with `z-index: auto` paints above blocks & inlines
            // and collects its non-stacking-context descendants in tree order.
            owner_ctx.positioned_auto.push(PaintRef {
                frag_id: child_id,
                parent_origin: parent_content_origin,
                inherited_clips: active_clips.to_vec(),
                tree_order,
                opacity: 1.0,
            });
            // Still hoist any stacking-context descendants into owner_ctx.
            hoist_stacking_descendants(
                box_tree,
                frag_tree,
                child_id,
                child_content_origin,
                next_clips,
                owner_ctx,
                stacking_depth,
                limits,
                order_counter,
                scroll_offsets,
            )?;
            continue;
        }

        match child.kind {
            FragmentKind::Text { .. } => {
                owner_ctx.inlines.push(PaintRef {
                    frag_id: child_id,
                    parent_origin: parent_content_origin,
                    inherited_clips: active_clips.to_vec(),
                    tree_order,
                    opacity: 1.0,
                });
            }
            FragmentKind::Line => {
                // Recurse into line boxes so child Text runs and InlineBlock boxes are collected.
                collect_children(
                    box_tree,
                    frag_tree,
                    child_id,
                    child_content_origin,
                    next_clips,
                    owner_ctx,
                    stacking_depth,
                    limits,
                    order_counter,
                    scroll_offsets,
                )?;
            }
            FragmentKind::Box | FragmentKind::Anonymous => {
                let is_inline_block = child
                    .box_id
                    .and_then(|bid| box_tree.get(bid))
                    .is_some_and(|b| matches!(b.kind, BoxKind::InlineBlock | BoxKind::InlineBox));
                if is_inline_block {
                    owner_ctx.inlines.push(PaintRef {
                        frag_id: child_id,
                        parent_origin: parent_content_origin,
                        inherited_clips: active_clips.to_vec(),
                        tree_order,
                        opacity: 1.0,
                    });
                } else {
                    owner_ctx.blocks.push(PaintRef {
                        frag_id: child_id,
                        parent_origin: parent_content_origin,
                        inherited_clips: active_clips.to_vec(),
                        tree_order,
                        opacity: 1.0,
                    });
                }
                // Continue descending to hoist positioned/stacking descendants & flatten phase order.
                collect_children(
                    box_tree,
                    frag_tree,
                    child_id,
                    child_content_origin,
                    next_clips,
                    owner_ctx,
                    stacking_depth,
                    limits,
                    order_counter,
                    scroll_offsets,
                )?;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn hoist_stacking_descendants<S: std::hash::BuildHasher>(
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    parent_frag: FragmentId,
    parent_content_origin: Point,
    active_clips: &[ClipRegion],
    owner_ctx: &mut StackingContext,
    stacking_depth: usize,
    limits: PaintLimits,
    order_counter: &mut usize,
    scroll_offsets: &HashMap<FragmentId, Point, S>,
) -> Result<(), HelixError> {
    for child_id in frag_tree.children(parent_frag) {
        let Some(child) = frag_tree.get(child_id) else {
            continue;
        };
        let tree_order = *order_counter;
        *order_counter += 1;

        let child_scroll = scroll_offsets
            .get(&child_id)
            .copied()
            .unwrap_or(Point::ZERO);
        let child_content_origin = Point::new(
            parent_content_origin.x + child.geometry.content_rect.origin.x - child_scroll.x,
            parent_content_origin.y + child.geometry.content_rect.origin.y - child_scroll.y,
        );
        let mut next_clips = active_clips;
        let extended_clips;
        if let Some(c) = fragment_clip_region(box_tree, frag_tree, child_id, parent_content_origin)
        {
            let mut v = active_clips.to_vec();
            v.push(c);
            extended_clips = v;
            next_clips = &extended_clips;
        }
        if let Some((z, opacity)) = stacking_context_z_index(box_tree, frag_tree, child_id, false) {
            limits.check_stacking_depth(stacking_depth + 1)?;
            let bounds = abs_bounds_with_overflow(frag_tree, child_id, parent_content_origin);
            let child_ref = PaintRef {
                frag_id: child_id,
                parent_origin: parent_content_origin,
                inherited_clips: active_clips.to_vec(),
                tree_order,
                opacity,
            };
            let mut child_ctx = StackingContext::new(child_ref, z, bounds);
            collect_children(
                box_tree,
                frag_tree,
                child_id,
                child_content_origin,
                next_clips,
                &mut child_ctx,
                stacking_depth + 1,
                limits,
                order_counter,
                scroll_offsets,
            )?;
            if z < 0 {
                owner_ctx.negative_contexts.push(child_ctx);
            } else {
                owner_ctx.non_negative_contexts.push(child_ctx);
            }
        } else {
            hoist_stacking_descendants(
                box_tree,
                frag_tree,
                child_id,
                child_content_origin,
                next_clips,
                owner_ctx,
                stacking_depth,
                limits,
                order_counter,
                scroll_offsets,
            )?;
        }
    }
    Ok(())
}
