//! CSS Flexible Box Layout Level 1 (§9) solver.
//!
//! Faithfully implements axis mapping, `order`, `flex-basis`, automatic minimum size
//! (`min-width: auto` / `min-height: auto` per §4.5), line wrapping (§9.3), the §9.7
//! iterative freeze loop (`flex-grow` including sum < 1, scaled `flex-shrink`),
//! cross-axis sizing (§9.4), `align-content`, `align-items`/`align-self`, `justify-content`,
//! `gap`, and auto margins.

use helix_core::{EdgeSizes, HelixError, Point, Rect, Size};
use helix_css::{
    AlignContent, AlignItems, AlignSelf, BoxSizingValue, FlexWrap, JustifyContent, OverflowValue,
};
use helix_style::{ComputedFlexBasis, ComputedLengthPercentage, ComputedSize};

use crate::box_tree::BoxId;
use crate::fragment_tree::{Fragment, FragmentId, FragmentKind, FragmentTree};
use crate::geometry::{BoxGeometry, ContainingBlock};
use crate::layout::bfc::{layout_box_with_height, BlockLayoutResult, LayoutCtx};
use crate::layout::box_model::{
    clamp_content_size, resolve_border, resolve_definite_content_height, resolve_margin_value,
    resolve_padding, resolve_size_to_content, solve_block_horizontal,
};
use crate::layout::margin_collapse::CollapsibleMargin;

struct FlexItem {
    box_id: BoxId,
    frag_id: Option<FragmentId>,
    geometry: BoxGeometry,
    flex_grow: f32,
    flex_shrink: f32,
    flex_base_size: f32,
    hypothetical_main: f32,
    target_main: f32,
    min_main: f32,
    max_main: f32,
    frozen: bool,
    outer_cross: f32,
    margin_main_start: Option<f32>,
    margin_main_end: Option<f32>,
    margin_cross_start: Option<f32>,
    margin_cross_end: Option<f32>,
    align_self: AlignSelf,
    main_edge: f32,
    cross_edge: f32,
    cross_start_offset: f32,
}

/// Lays out a CSS Flexbox Level 1 container and all its in-flow flex items.
#[allow(clippy::too_many_lines)]
pub(crate) fn layout_flex_container(
    ctx: &mut LayoutCtx<'_>,
    box_id: BoxId,
    cb: ContainingBlock,
    fragments: &mut FragmentTree,
    depth: usize,
    forced_content_h: Option<f32>,
) -> Result<BlockLayoutResult, HelixError> {
    let container_box = ctx.tree.get(box_id).unwrap();
    let style = container_box.style.clone();
    let dom_node = container_box.dom_node;

    let padding = resolve_padding(&style, cb.width);
    let border = resolve_border(&style);
    let cb_w = cb.width.unwrap_or(0.0);
    let horiz = solve_block_horizontal(&style, cb_w, padding, border);
    let mt = resolve_margin_value(style.reset.margin[0], cb.width).unwrap_or(0.0);
    let mb = resolve_margin_value(style.reset.margin[2], cb.width).unwrap_or(0.0);
    let margin = EdgeSizes::new(mt, horiz.margin_right, mb, horiz.margin_left);
    let definite_h = forced_content_h
        .or_else(|| resolve_definite_content_height(&style, cb.height, padding, border));

    let mut container_frag = Fragment::new(
        Some(box_id),
        dom_node,
        FragmentKind::Box,
        BoxGeometry {
            content_rect: Rect::new(0.0, 0.0, horiz.content_width, definite_h.unwrap_or(0.0)),
            padding,
            border,
            margin,
        },
    );
    container_frag.color = style.color();
    container_frag.background_color = style.background_color();
    container_frag.z_index = style.z_index();
    let frag_id = fragments.alloc(container_frag, ctx.limits)?;

    let dir = style.flex_direction();
    let is_row = dir.is_row();
    let is_main_rev = dir.is_reverse();
    let wrap = style.flex_wrap();
    let is_wrap = !matches!(wrap, FlexWrap::Nowrap);
    let is_wrap_rev = matches!(wrap, FlexWrap::WrapReverse);

    let inner_main = if is_row {
        Some(horiz.content_width)
    } else {
        definite_h
    };
    let inner_cross = if is_row {
        definite_h
    } else {
        Some(horiz.content_width)
    };

    let main_gap = resolve_gap(
        if is_row {
            style.column_gap()
        } else {
            style.row_gap()
        },
        inner_main,
    );
    let cross_gap = resolve_gap(
        if is_row {
            style.row_gap()
        } else {
            style.column_gap()
        },
        inner_cross,
    );

    // 1. Gather in-flow children sorted stably by `order`.
    let mut ordered_children: Vec<(i32, usize, BoxId)> = Vec::new();
    for (idx, cid) in ctx.tree.children(box_id).enumerate() {
        let Some(cbox) = ctx.tree.get(cid) else {
            continue;
        };
        if cbox.is_out_of_flow {
            ctx.out_of_flow.push((cid, frag_id));
            continue;
        }
        ordered_children.push((cbox.style.order(), idx, cid));
    }
    ordered_children.sort_by_key(|&(ord, idx, _)| (ord, idx));

    // 2. Measure flex base sizes & hypothetical main sizes (§9.2).
    let mut items = Vec::with_capacity(ordered_children.len());
    for (_, _, cid) in ordered_children {
        let cbox = ctx.tree.get(cid).unwrap();
        let cst = cbox.style.clone();
        let c_pad = resolve_padding(&cst, Some(horiz.content_width));
        let c_brd = resolve_border(&cst);
        let main_edge = if is_row {
            c_pad.horizontal_sum() + c_brd.horizontal_sum()
        } else {
            c_pad.vertical_sum() + c_brd.vertical_sum()
        };
        let cross_edge = if is_row {
            c_pad.vertical_sum() + c_brd.vertical_sum()
        } else {
            c_pad.horizontal_sum() + c_brd.horizontal_sum()
        };

        let intr = ctx.intrinsic_cache.compute_for_box(
            ctx.tree,
            cid,
            ctx.measurer,
            ctx.limits,
            ctx.stats,
        )?;

        let definite_main_prop = if is_row {
            resolve_size_to_content(cst.reset.width, inner_main, cst.reset.box_sizing, main_edge)
        } else {
            resolve_size_to_content(
                cst.reset.height,
                inner_main,
                cst.reset.box_sizing,
                main_edge,
            )
        };

        let flex_base = match cst.flex_basis() {
            ComputedFlexBasis::Px(px) => match cst.reset.box_sizing {
                BoxSizingValue::ContentBox => px,
                BoxSizingValue::BorderBox => (px - main_edge).max(0.0),
            },
            ComputedFlexBasis::Percentage(p) => {
                if let Some(m) = inner_main {
                    let raw = m * (p / 100.0);
                    match cst.reset.box_sizing {
                        BoxSizingValue::ContentBox => raw,
                        BoxSizingValue::BorderBox => (raw - main_edge).max(0.0),
                    }
                } else {
                    (intr.max_content - main_edge).max(0.0)
                }
            }
            ComputedFlexBasis::Content => (intr.max_content - main_edge).max(0.0),
            ComputedFlexBasis::Auto => {
                definite_main_prop.unwrap_or_else(|| (intr.max_content - main_edge).max(0.0))
            }
        };

        // CSS Flexbox 1 §4.5: automatic minimum size (`min-width: auto` / `min-height: auto`).
        let (min_prop, max_prop, overflow_axis) = if is_row {
            (
                cst.reset.min_width,
                cst.reset.max_width,
                cst.reset.overflow_x,
            )
        } else {
            (
                cst.reset.min_height,
                cst.reset.max_height,
                cst.reset.overflow_y,
            )
        };
        let min_main = match min_prop {
            ComputedSize::Auto | ComputedSize::None => {
                if overflow_axis == OverflowValue::Visible {
                    let content_min = (intr.min_content - main_edge).max(0.0);
                    definite_main_prop.map_or(content_min, |s| s.min(content_min))
                } else {
                    0.0
                }
            }
            other => resolve_size_to_content(other, inner_main, cst.reset.box_sizing, main_edge)
                .unwrap_or(0.0),
        };
        let max_main =
            resolve_size_to_content(max_prop, inner_main, cst.reset.box_sizing, main_edge)
                .unwrap_or(f32::INFINITY);

        let hypothetical_main = clamp_content_size(flex_base, Some(min_main), Some(max_main));

        let m_top = resolve_margin_value(cst.reset.margin[0], Some(horiz.content_width));
        let m_right = resolve_margin_value(cst.reset.margin[1], Some(horiz.content_width));
        let m_bot = resolve_margin_value(cst.reset.margin[2], Some(horiz.content_width));
        let m_left = resolve_margin_value(cst.reset.margin[3], Some(horiz.content_width));

        let (m_main_s, m_main_e, m_cross_s, m_cross_e) = if is_row {
            (m_left, m_right, m_top, m_bot)
        } else {
            (m_top, m_bot, m_left, m_right)
        };

        // Fragment allocated after main-size resolution.
        items.push(FlexItem {
            box_id: cid,
            frag_id: None,
            geometry: BoxGeometry::default(),
            flex_grow: cst.flex_grow().max(0.0),
            flex_shrink: cst.flex_shrink().max(0.0),
            flex_base_size: flex_base,
            hypothetical_main,
            target_main: hypothetical_main,
            min_main,
            max_main,
            frozen: false,
            outer_cross: 0.0,
            margin_main_start: m_main_s,
            margin_main_end: m_main_e,
            margin_cross_start: m_cross_s,
            margin_cross_end: m_cross_e,
            align_self: cst.align_self(),
            main_edge,
            cross_edge,
            cross_start_offset: 0.0,
        });
    }

    // 3. Collect flex items into flex lines (§9.3).
    let avail_main = inner_main.unwrap_or(f32::INFINITY);
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut cur_line: Vec<usize> = Vec::new();
    let mut line_used = 0.0_f32;
    for (idx, item) in items.iter().enumerate() {
        let outer = item.hypothetical_main
            + item.main_edge
            + item.margin_main_start.unwrap_or(0.0)
            + item.margin_main_end.unwrap_or(0.0);
        let gap_add = if cur_line.is_empty() { 0.0 } else { main_gap };
        if is_wrap && !cur_line.is_empty() && line_used + gap_add + outer > avail_main + 0.01 {
            lines.push(std::mem::take(&mut cur_line));
            line_used = 0.0;
        }
        line_used += if cur_line.is_empty() {
            outer
        } else {
            main_gap + outer
        };
        cur_line.push(idx);
    }
    if !cur_line.is_empty() {
        lines.push(cur_line);
    }

    // 4. Resolve flexible lengths per line (§9.7) & lay out each item.
    let container_main = inner_main.unwrap_or_else(|| {
        lines
            .iter()
            .map(|ln| {
                let sum: f32 = ln
                    .iter()
                    .map(|&i| {
                        items[i].hypothetical_main
                            + items[i].main_edge
                            + items[i].margin_main_start.unwrap_or(0.0)
                            + items[i].margin_main_end.unwrap_or(0.0)
                    })
                    .sum();
                sum + main_gap * ln.len().saturating_sub(1) as f32
            })
            .fold(0.0_f32, f32::max)
    });

    let is_single_line = lines.len() == 1;
    let container_align_items = style.align_items();
    let mut line_cross_sizes = Vec::with_capacity(lines.len());
    for ln in &lines {
        resolve_flexible_lengths(&mut items, ln, container_main, main_gap, ctx.limits);

        // Lay out each item at its resolved main size to measure real cross size.
        let mut max_cross = 0.0_f32;
        for &i in ln {
            let main_outer = items[i].target_main + items[i].main_edge;
            let item_cb = if is_row {
                ContainingBlock {
                    width: Some(main_outer),
                    height: inner_cross,
                    origin: Point::ZERO,
                }
            } else {
                ContainingBlock {
                    width: inner_cross,
                    height: Some(main_outer),
                    origin: Point::ZERO,
                }
            };
            // CSS Flexbox 1 §9.8: stretched cross size on a single-line container with definite
            // cross size is considered definite for the item's own layout.
            let stretched_h = if is_single_line && is_row {
                inner_cross.and_then(|cc| {
                    let it = &items[i];
                    let eff = resolve_align_self(it.align_self, container_align_items);
                    let cst = &ctx.tree.get(it.box_id)?.style;
                    let is_auto_h =
                        matches!(cst.reset.height, ComputedSize::Auto | ComputedSize::None);
                    let has_auto_m =
                        it.margin_cross_start.is_none() || it.margin_cross_end.is_none();
                    if eff == AlignItems::Stretch && is_auto_h && !has_auto_m {
                        let m = it.margin_cross_start.unwrap_or(0.0)
                            + it.margin_cross_end.unwrap_or(0.0);
                        let raw = (cc - it.cross_edge - m).max(0.0);
                        let min_h = resolve_size_to_content(
                            cst.reset.min_height,
                            Some(cc),
                            cst.reset.box_sizing,
                            it.cross_edge,
                        );
                        let max_h = resolve_size_to_content(
                            cst.reset.max_height,
                            Some(cc),
                            cst.reset.box_sizing,
                            it.cross_edge,
                        );
                        Some(clamp_content_size(raw, min_h, max_h))
                    } else {
                        None
                    }
                })
            } else {
                None
            };
            let res = layout_box_with_height(
                ctx,
                items[i].box_id,
                item_cb,
                fragments,
                depth + 1,
                stretched_h,
            )?;
            items[i].frag_id = Some(res.frag_id);
            let mut g = res.geometry;
            // Enforce resolved flex main size on the fragment content rect.
            if is_row {
                g.content_rect.size.width = items[i].target_main;
            } else {
                g.content_rect.size.height = items[i].target_main;
            }
            if let Some(f) = fragments.get_mut(res.frag_id) {
                f.geometry = g;
                f.scrollable_overflow = g.padding_rect();
            }
            items[i].geometry = g;
            let cross_outer = (if is_row {
                g.border_box_size().height
            } else {
                g.border_box_size().width
            }) + items[i].margin_cross_start.unwrap_or(0.0)
                + items[i].margin_cross_end.unwrap_or(0.0);
            items[i].outer_cross = cross_outer;
            max_cross = max_cross.max(cross_outer);
        }
        line_cross_sizes.push(max_cross);
    }

    // 5. Determine container cross size & `align-content` line placement (§9.4).
    let total_lines_cross: f32 =
        line_cross_sizes.iter().sum::<f32>() + cross_gap * lines.len().saturating_sub(1) as f32;
    let container_cross = if lines.len() == 1 {
        let definite = inner_cross.unwrap_or(total_lines_cross);
        if let Some(l) = line_cross_sizes.first_mut() {
            *l = definite;
        }
        definite
    } else {
        inner_cross.unwrap_or(total_lines_cross)
    };

    let (mut line_offsets, final_line_cross) = distribute_align_content(
        style.align_content(),
        container_cross,
        &line_cross_sizes,
        cross_gap,
    );
    if is_wrap_rev {
        for (idx, off) in line_offsets.iter_mut().enumerate() {
            *off = container_cross - *off - final_line_cross[idx];
        }
    }

    // 6. Position items along main & cross axes (§9.5–§9.6).
    let align_items = style.align_items();
    let justify = style.justify_content();

    for (line_idx, ln) in lines.iter().enumerate() {
        let line_cross = final_line_cross[line_idx];
        let line_cross_origin = line_offsets[line_idx];

        let used_main: f32 = ln
            .iter()
            .map(|&i| {
                items[i].target_main
                    + items[i].main_edge
                    + items[i].margin_main_start.unwrap_or(0.0)
                    + items[i].margin_main_end.unwrap_or(0.0)
            })
            .sum::<f32>()
            + main_gap * ln.len().saturating_sub(1) as f32;
        let free_main = container_main - used_main;

        // Auto margins on the main axis absorb remaining positive free space first.
        let auto_main_count: usize = ln
            .iter()
            .map(|&i| {
                usize::from(items[i].margin_main_start.is_none())
                    + usize::from(items[i].margin_main_end.is_none())
            })
            .sum();
        let (auto_margin_val, start_offset, extra_gap) = if auto_main_count > 0 && free_main > 0.0 {
            (free_main / auto_main_count as f32, 0.0, 0.0)
        } else {
            let (s, g) = distribute_justify(justify, free_main, ln.len());
            (0.0, s, g)
        };

        let mut cursor_main = start_offset;
        for &i in ln {
            let item = &mut items[i];
            let main_start_m = item.margin_main_start.unwrap_or(auto_margin_val);
            let main_end_m = item.margin_main_end.unwrap_or(auto_margin_val);
            let item_outer_main = item.target_main + item.main_edge + main_start_m + main_end_m;

            let main_pos = if is_main_rev {
                container_main - cursor_main - item_outer_main + main_start_m
            } else {
                cursor_main + main_start_m
            };

            let eff_align = resolve_align_self(item.align_self, align_items);
            let cross_content = if is_row {
                item.geometry.content_size().height
            } else {
                item.geometry.content_size().width
            };
            let cross_border = cross_content + item.cross_edge;
            let free_cross = line_cross
                - cross_border
                - item.margin_cross_start.unwrap_or(0.0)
                - item.margin_cross_end.unwrap_or(0.0);

            let (cross_offset, stretched_cross) = if item.margin_cross_start.is_none()
                && item.margin_cross_end.is_none()
                && free_cross > 0.0
            {
                (free_cross * 0.5, None)
            } else if item.margin_cross_start.is_none() && free_cross > 0.0 {
                (free_cross, None)
            } else if item.margin_cross_end.is_none() && free_cross > 0.0 {
                (item.margin_cross_start.unwrap_or(0.0), None)
            } else {
                let base_m = item.margin_cross_start.unwrap_or(0.0);
                match eff_align {
                    AlignItems::Stretch if free_cross > 0.0 => {
                        let new_c = (cross_content + free_cross).max(0.0);
                        (base_m, Some(new_c))
                    }
                    AlignItems::FlexEnd | AlignItems::End => (base_m + free_cross.max(0.0), None),
                    AlignItems::Center => (base_m + free_cross * 0.5, None),
                    AlignItems::FlexStart
                    | AlignItems::Start
                    | AlignItems::Baseline
                    | AlignItems::Stretch => (base_m, None),
                }
            };
            item.cross_start_offset = line_cross_origin + cross_offset;

            let (dx, dy) = if is_row {
                (
                    main_pos + item.geometry.border.left + item.geometry.padding.left,
                    item.cross_start_offset + item.geometry.border.top + item.geometry.padding.top,
                )
            } else {
                (
                    item.cross_start_offset
                        + item.geometry.border.left
                        + item.geometry.padding.left,
                    main_pos + item.geometry.border.top + item.geometry.padding.top,
                )
            };

            let item_frag_id = item.frag_id.expect("flex item fragment allocated");
            if let Some(sc) = stretched_cross {
                if let Some(f) = fragments.get_mut(item_frag_id) {
                    if is_row {
                        f.geometry.content_rect.size.height = sc;
                    } else {
                        f.geometry.content_rect.size.width = sc;
                    }
                    f.scrollable_overflow = f.geometry.padding_rect();
                }
            }
            fragments.translate_fragment(item_frag_id, dx, dy);
            fragments.append_child(frag_id, item_frag_id);

            cursor_main += item_outer_main + main_gap + extra_gap;
        }
    }

    let final_h = definite_h.unwrap_or(if is_row {
        container_cross
    } else {
        container_main
    });
    let final_geo = BoxGeometry {
        content_rect: Rect::from_origin_size(
            Point::ZERO,
            Size::new(horiz.content_width, final_h.max(0.0)),
        ),
        padding,
        border,
        margin,
    };
    if let Some(f) = fragments.get_mut(frag_id) {
        f.geometry = final_geo;
        f.scrollable_overflow = final_geo.padding_rect();
    }

    Ok(BlockLayoutResult {
        frag_id,
        geometry: final_geo,
        collapsed_top: CollapsibleMargin::from_value(mt),
        collapsed_bottom: CollapsibleMargin::from_value(mb),
        is_self_collapsing: false,
    })
}

/// Exact iterative freeze loop per W3C CSS Flexbox Level 1 §9.7.
#[allow(clippy::too_many_lines)]
fn resolve_flexible_lengths(
    items: &mut [FlexItem],
    line: &[usize],
    container_main: f32,
    main_gap: f32,
    limits: crate::limits::LayoutLimits,
) {
    let gaps = main_gap * line.len().saturating_sub(1) as f32;
    let hyp_sum: f32 = line
        .iter()
        .map(|&i| {
            items[i].hypothetical_main
                + items[i].main_edge
                + items[i].margin_main_start.unwrap_or(0.0)
                + items[i].margin_main_end.unwrap_or(0.0)
        })
        .sum::<f32>()
        + gaps;
    let growing = hyp_sum < container_main;

    for &i in line {
        let item = &mut items[i];
        let inflexible = if growing {
            item.flex_grow == 0.0 || item.flex_base_size > item.hypothetical_main
        } else {
            item.flex_shrink == 0.0 || item.flex_base_size < item.hypothetical_main
        };
        if inflexible {
            item.target_main = item.hypothetical_main;
            item.frozen = true;
        } else {
            item.target_main = item.flex_base_size;
            item.frozen = false;
        }
    }

    let initial_free = container_main
        - gaps
        - line
            .iter()
            .map(|&i| {
                let it = &items[i];
                let m = it.margin_main_start.unwrap_or(0.0) + it.margin_main_end.unwrap_or(0.0);
                if it.frozen {
                    it.target_main + it.main_edge + m
                } else {
                    it.flex_base_size + it.main_edge + m
                }
            })
            .sum::<f32>();

    let max_iters = line.len().saturating_add(limits.max_layout_passes).max(1);
    for _ in 0..max_iters {
        let mut unfrozen_count = 0_usize;
        let mut factor_sum = 0.0_f32;
        let mut scaled_shrink_sum = 0.0_f32;
        let mut rem_free = container_main - gaps;

        for &i in line {
            let it = &items[i];
            let m = it.margin_main_start.unwrap_or(0.0) + it.margin_main_end.unwrap_or(0.0);
            if it.frozen {
                rem_free -= it.target_main + it.main_edge + m;
            } else {
                unfrozen_count += 1;
                rem_free -= it.flex_base_size + it.main_edge + m;
                factor_sum += if growing {
                    it.flex_grow
                } else {
                    it.flex_shrink
                };
                scaled_shrink_sum += it.flex_shrink * it.flex_base_size;
            }
        }
        if unfrozen_count == 0 {
            break;
        }

        // CSS Flexbox 1 §9.7 step 4.b: if sum of flex factors < 1, scale initial free space.
        if factor_sum < 1.0 && initial_free.abs() * factor_sum < rem_free.abs() {
            rem_free = initial_free * factor_sum;
        }

        if growing {
            if factor_sum > 0.0 {
                for &i in line {
                    let it = &mut items[i];
                    if !it.frozen {
                        it.target_main = it.flex_base_size + rem_free * (it.flex_grow / factor_sum);
                    }
                }
            }
        } else if scaled_shrink_sum > 0.0 {
            for &i in line {
                let it = &mut items[i];
                if !it.frozen {
                    let ratio = (it.flex_shrink * it.flex_base_size) / scaled_shrink_sum;
                    it.target_main = it.flex_base_size - (-rem_free).max(0.0) * ratio;
                }
            }
        }

        // Clamp and collect min/max violations.
        let mut total_violation = 0.0_f32;
        for &i in line {
            let it = &mut items[i];
            if !it.frozen {
                let unclamped = it.target_main;
                let clamped = clamp_content_size(unclamped, Some(it.min_main), Some(it.max_main));
                total_violation += clamped - unclamped;
                it.target_main = clamped;
            }
        }

        if total_violation.abs() < 1e-4 {
            for &i in line {
                items[i].frozen = true;
            }
            break;
        }
        for &i in line {
            let it = &mut items[i];
            if !it.frozen {
                let freeze = if total_violation > 0.0 {
                    it.target_main <= it.min_main + 1e-4
                } else {
                    it.target_main >= it.max_main - 1e-4
                };
                if freeze {
                    it.frozen = true;
                }
            }
        }
    }
}

fn resolve_gap(gap: ComputedLengthPercentage, axis_size: Option<f32>) -> f32 {
    match gap {
        ComputedLengthPercentage::Px(px) => px.max(0.0),
        ComputedLengthPercentage::Percentage(p) => {
            axis_size.map_or(0.0, |s| (s * (p / 100.0)).max(0.0))
        }
    }
}

fn resolve_align_self(self_align: AlignSelf, container: AlignItems) -> AlignItems {
    match self_align {
        AlignSelf::Auto => container,
        AlignSelf::Stretch => AlignItems::Stretch,
        AlignSelf::FlexStart => AlignItems::FlexStart,
        AlignSelf::FlexEnd => AlignItems::FlexEnd,
        AlignSelf::Center => AlignItems::Center,
        AlignSelf::Baseline => AlignItems::Baseline,
        AlignSelf::Start => AlignItems::Start,
        AlignSelf::End => AlignItems::End,
    }
}

fn distribute_justify(justify: JustifyContent, free: f32, count: usize) -> (f32, f32) {
    if count == 0 {
        return (0.0, 0.0);
    }
    let pos_free = free.max(0.0);
    match justify {
        JustifyContent::FlexStart | JustifyContent::Start => (0.0, 0.0),
        JustifyContent::FlexEnd | JustifyContent::End => (pos_free, 0.0),
        JustifyContent::Center => (pos_free * 0.5, 0.0),
        JustifyContent::SpaceBetween => {
            if count > 1 {
                (0.0, pos_free / (count - 1) as f32)
            } else {
                (0.0, 0.0)
            }
        }
        JustifyContent::SpaceAround => {
            let gap = pos_free / count as f32;
            (gap * 0.5, gap)
        }
        JustifyContent::SpaceEvenly => {
            let gap = pos_free / (count + 1) as f32;
            (gap, gap)
        }
    }
}

fn distribute_align_content(
    align: AlignContent,
    container_cross: f32,
    line_sizes: &[f32],
    cross_gap: f32,
) -> (Vec<f32>, Vec<f32>) {
    let n = line_sizes.len();
    if n == 0 {
        return (Vec::new(), Vec::new());
    }
    let total: f32 = line_sizes.iter().sum::<f32>() + cross_gap * (n - 1) as f32;
    let free = (container_cross - total).max(0.0);
    let mut final_sizes = line_sizes.to_vec();
    let (mut y, extra_gap) = match align {
        AlignContent::Stretch => {
            if free > 0.0 {
                let add = free / n as f32;
                for s in &mut final_sizes {
                    *s += add;
                }
            }
            (0.0, 0.0)
        }
        AlignContent::FlexStart => (0.0, 0.0),
        AlignContent::FlexEnd => (free, 0.0),
        AlignContent::Center => (free * 0.5, 0.0),
        AlignContent::SpaceBetween => (0.0, if n > 1 { free / (n - 1) as f32 } else { 0.0 }),
        AlignContent::SpaceAround => {
            let g = free / n as f32;
            (g * 0.5, g)
        }
        AlignContent::SpaceEvenly => {
            let g = free / (n + 1) as f32;
            (g, g)
        }
    };
    let mut offsets = Vec::with_capacity(n);
    for s in &final_sizes {
        offsets.push(y);
        y += *s + cross_gap + extra_gap;
    }
    (offsets, final_sizes)
}
