//! Inline Formatting Context (CSS 2.2 §9.4.2, CSS Inline 3, CSS Text 3).
//!
//! Emits `Line` fragments containing `Text` run fragments, split inline `Box` fragments
//! (multiple fragments pointing to the same `BoxId` when wrapped across lines), and `inline-block`s.

use helix_core::{EdgeSizes, HelixError, Rect};
use helix_css::{TextAlignValue, WhiteSpaceValue};
use helix_style::{ComputedStyle, ComputedVerticalAlign};

use crate::box_tree::{BoxId, BoxKind, BoxTree};
use crate::fragment_tree::{Fragment, FragmentId, FragmentKind, FragmentTree};
use crate::geometry::BoxGeometry;
use crate::layout::box_model::{resolve_border, resolve_padding};
use crate::limits::{LayoutLimits, LayoutStats};
use crate::text::{allows_soft_wrap, segment_text, TextMeasurer, TextSegment, TextStyleKey};

/// A single inline item placed onto a line box.
enum LinePiece {
    Text {
        box_id: BoxId,
        dom_node: Option<helix_dom::NodeId>,
        style: Box<ComputedStyle>,
        text: String,
        width: f32,
        ascent: f32,
        descent: f32,
        line_height: f32,
        is_collapsible_space: bool,
    },
    InlineBlock {
        frag_id: FragmentId,
        width: f32,
        height: f32,
        margin: EdgeSizes,
        vertical_align: ComputedVerticalAlign,
    },
}

impl LinePiece {
    fn width(&self) -> f32 {
        match self {
            Self::Text { width, .. } => *width,
            Self::InlineBlock { width, margin, .. } => *width + margin.horizontal_sum(),
        }
    }

    fn is_collapsible_space(&self) -> bool {
        matches!(
            self,
            Self::Text {
                is_collapsible_space: true,
                ..
            }
        )
    }
}

/// Callback used by IFC to lay out an embedded `inline-block` child at shrink-to-fit/definite size.
pub(crate) type InlineBlockLayouter<'a> =
    &'a mut dyn FnMut(
        BoxId,
        f32,
        &mut FragmentTree,
        &mut LayoutStats,
    ) -> Result<(FragmentId, BoxGeometry), HelixError>;

/// Lays out all inline-level children of `container_id` inside `available_width`.
///
/// Appends `Line` fragments directly to `container_frag` and returns the total inline block height.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn layout_inline_children(
    tree: &BoxTree,
    container_id: BoxId,
    container_style: &ComputedStyle,
    available_width: f32,
    container_frag: FragmentId,
    fragments: &mut FragmentTree,
    measurer: &dyn TextMeasurer,
    limits: LayoutLimits,
    stats: &mut LayoutStats,
    layout_inline_block: InlineBlockLayouter<'_>,
) -> Result<f32, HelixError> {
    let mut lines: Vec<Vec<LinePiece>> = vec![Vec::new()];
    let mut cur_x = 0.0_f32;
    let can_wrap_default = allows_soft_wrap(container_style.inherited.white_space);

    // Flatten direct inline children (entering inline `<span>` boxes so text wraps cleanly
    // while keeping each run tagged with its owning inline `BoxId`).
    let mut flat_items: Vec<(BoxId, Option<BoxId>)> = Vec::new();
    let mut stack: Vec<(BoxId, Option<BoxId>)> = Vec::new();
    for cid in tree.children(container_id) {
        stack.push((cid, None));
    }
    stack.reverse();
    while let Some((id, inline_owner)) = stack.pop() {
        let Some(b) = tree.get(id) else {
            continue;
        };
        if b.is_out_of_flow {
            continue;
        }
        match b.kind {
            BoxKind::TextRun(_) | BoxKind::InlineBlock => {
                flat_items.push((id, inline_owner));
            }
            BoxKind::InlineBox => {
                let mut kids: Vec<BoxId> = tree.children(id).collect();
                kids.reverse();
                for k in kids {
                    stack.push((k, Some(id)));
                }
            }
            _ => {}
        }
    }

    for (item_id, inline_owner) in flat_items {
        let Some(item_box) = tree.get(item_id) else {
            continue;
        };
        stats.nodes_visited += 1;
        match &item_box.kind {
            BoxKind::TextRun(raw) => {
                let style_key = TextStyleKey::from_style(&item_box.style);
                let families = &item_box.style.inherited.font_family;
                let fm = measurer.font_metrics_with_family(style_key, families);
                let can_wrap = allows_soft_wrap(item_box.style.inherited.white_space);
                let segs = segment_text(raw, item_box.style.inherited.white_space);
                for seg in segs {
                    match seg {
                        TextSegment::ForcedBreak => {
                            trim_trailing_collapsible(lines.last_mut());
                            lines.push(Vec::new());
                            cur_x = 0.0;
                        }
                        TextSegment::Space { text, collapsible } => {
                            if collapsible && lines.last().is_some_and(Vec::is_empty) {
                                // Collapse leading whitespace at start of a line box.
                                continue;
                            }
                            let w =
                                measurer.measure_advance_with_family(&text, style_key, families);
                            if can_wrap
                                && !collapsible
                                && item_box.style.inherited.white_space
                                    == WhiteSpaceValue::BreakSpaces
                                && cur_x > 0.0
                                && cur_x + w > available_width
                            {
                                lines.push(Vec::new());
                                cur_x = 0.0;
                            }
                            cur_x += w;
                            if let Some(line) = lines.last_mut() {
                                line.push(LinePiece::Text {
                                    box_id: inline_owner.unwrap_or(item_id),
                                    dom_node: item_box.dom_node,
                                    style: Box::new(item_box.style.clone()),
                                    text,
                                    width: w,
                                    ascent: fm.ascent,
                                    descent: fm.descent,
                                    line_height: fm.line_height,
                                    is_collapsible_space: collapsible,
                                });
                            }
                        }
                        TextSegment::Word(word) => {
                            let w =
                                measurer.measure_advance_with_family(&word, style_key, families);
                            if can_wrap && cur_x > 0.0 && cur_x + w > available_width {
                                trim_trailing_collapsible(lines.last_mut());
                                lines.push(Vec::new());
                                cur_x = 0.0;
                            }
                            cur_x += w;
                            if let Some(line) = lines.last_mut() {
                                line.push(LinePiece::Text {
                                    box_id: inline_owner.unwrap_or(item_id),
                                    dom_node: item_box.dom_node,
                                    style: Box::new(item_box.style.clone()),
                                    text: word,
                                    width: w,
                                    ascent: fm.ascent,
                                    descent: fm.descent,
                                    line_height: fm.line_height,
                                    is_collapsible_space: false,
                                });
                            }
                        }
                    }
                }
            }
            BoxKind::InlineBlock => {
                let (ib_frag, ib_geo) =
                    layout_inline_block(item_id, available_width, fragments, stats)?;
                let outer_w = ib_geo.margin_box_size().width;
                let outer_h = ib_geo.margin_box_size().height;
                if can_wrap_default && cur_x > 0.0 && cur_x + outer_w > available_width {
                    trim_trailing_collapsible(lines.last_mut());
                    lines.push(Vec::new());
                    cur_x = 0.0;
                }
                cur_x += outer_w;
                if let Some(line) = lines.last_mut() {
                    line.push(LinePiece::InlineBlock {
                        frag_id: ib_frag,
                        width: ib_geo.border_box_size().width,
                        height: outer_h,
                        margin: ib_geo.margin,
                        vertical_align: item_box.style.vertical_align(),
                    });
                }
            }
            _ => {}
        }
    }
    trim_trailing_collapsible(lines.last_mut());

    // Emit Line fragments & child fragments.
    let container_fm = measurer.font_metrics_with_family(
        TextStyleKey::from_style(container_style),
        &container_style.inherited.font_family,
    );
    let align = container_style.inherited.text_align;
    let mut y_cursor = 0.0_f32;

    for line in lines {
        if line.is_empty() && y_cursor > 0.0 {
            // Preserve height of explicit forced blank line (`<pre>\n\n`).
            let empty_h = container_fm.line_height;
            stats.line_boxes += 1;
            limits.check_line_boxes(stats.line_boxes)?;
            let lfrag = fragments.alloc(
                Fragment::new(
                    None,
                    None,
                    FragmentKind::Line,
                    BoxGeometry {
                        content_rect: Rect::new(0.0, y_cursor, available_width, empty_h),
                        ..BoxGeometry::default()
                    },
                ),
                limits,
            )?;
            fragments.append_child(container_frag, lfrag);
            y_cursor += empty_h;
            continue;
        }
        if line.is_empty() {
            continue;
        }
        stats.line_boxes += 1;
        limits.check_line_boxes(stats.line_boxes)?;

        let content_w: f32 = line.iter().map(LinePiece::width).sum();
        let mut max_ascent = container_fm.ascent;
        let mut max_descent = container_fm.descent;
        let mut max_line_h = container_fm.line_height;
        for piece in &line {
            match piece {
                LinePiece::Text {
                    ascent,
                    descent,
                    line_height,
                    ..
                } => {
                    max_ascent = max_ascent.max(*ascent);
                    max_descent = max_descent.max(*descent);
                    max_line_h = max_line_h.max(*line_height);
                }
                LinePiece::InlineBlock { height, .. } => {
                    max_ascent = max_ascent.max(*height);
                    max_line_h = max_line_h.max(*height);
                }
            }
        }
        let line_h = max_line_h.max(max_ascent + max_descent);
        let leading = (line_h - (max_ascent + max_descent)).max(0.0) * 0.5;
        let baseline_y = leading + max_ascent;

        let start_x = match align {
            TextAlignValue::Right | TextAlignValue::End => (available_width - content_w).max(0.0),
            TextAlignValue::Center => ((available_width - content_w) * 0.5).max(0.0),
            TextAlignValue::Start | TextAlignValue::Left | TextAlignValue::Justify => 0.0,
        };

        let line_frag = fragments.alloc(
            Fragment::new(
                None,
                None,
                FragmentKind::Line,
                BoxGeometry {
                    content_rect: Rect::new(0.0, y_cursor, available_width, line_h),
                    ..BoxGeometry::default()
                },
            ),
            limits,
        )?;
        fragments.append_child(container_frag, line_frag);

        let mut x = start_x;
        for piece in line {
            match piece {
                LinePiece::Text {
                    box_id,
                    dom_node,
                    style,
                    text,
                    width,
                    ascent,
                    descent,
                    ..
                } => {
                    stats.text_runs += 1;
                    limits.check_text_runs(stats.text_runs)?;
                    let run_h = ascent + descent;
                    let base_y = baseline_y - ascent;
                    let va_offset = compute_vertical_align_offset(
                        style.vertical_align(),
                        line_h,
                        run_h,
                        baseline_y,
                        ascent,
                    );
                    let pad = resolve_padding(&style, Some(available_width));
                    let brd = resolve_border(&style);
                    let mut frag = Fragment::new(
                        Some(box_id),
                        dom_node,
                        FragmentKind::Text {
                            text,
                            baseline: ascent,
                        },
                        BoxGeometry {
                            content_rect: Rect::new(x, base_y + va_offset, width, run_h),
                            padding: pad,
                            border: brd,
                            margin: EdgeSizes::ZERO,
                        },
                    );
                    frag.color = style.color();
                    frag.background_color = style.background_color();
                    let fid = fragments.alloc(frag, limits)?;
                    fragments.append_child(line_frag, fid);
                    x += width;
                }
                LinePiece::InlineBlock {
                    frag_id,
                    width,
                    height,
                    margin,
                    vertical_align,
                } => {
                    let va_offset = compute_vertical_align_offset(
                        vertical_align,
                        line_h,
                        height,
                        baseline_y,
                        height,
                    );
                    let target_y = (baseline_y - height + va_offset).max(0.0);
                    fragments.translate_fragment(frag_id, x + margin.left, target_y + margin.top);
                    fragments.append_child(line_frag, frag_id);
                    x += width + margin.horizontal_sum();
                }
            }
        }
        y_cursor += line_h;
    }

    Ok(y_cursor)
}

fn trim_trailing_collapsible(line: Option<&mut Vec<LinePiece>>) {
    let Some(items) = line else {
        return;
    };
    while items.last().is_some_and(LinePiece::is_collapsible_space) {
        items.pop();
    }
}

fn compute_vertical_align_offset(
    va: ComputedVerticalAlign,
    line_h: f32,
    item_h: f32,
    baseline_y: f32,
    ascent: f32,
) -> f32 {
    match va {
        ComputedVerticalAlign::Baseline => 0.0,
        ComputedVerticalAlign::Top => -(baseline_y - ascent),
        ComputedVerticalAlign::Bottom => line_h - (baseline_y - ascent + item_h),
        ComputedVerticalAlign::Middle => (line_h - item_h) * 0.5 - (baseline_y - ascent),
        ComputedVerticalAlign::TextTop => -(baseline_y - ascent) * 0.5,
        ComputedVerticalAlign::TextBottom => (line_h - item_h) * 0.25,
        ComputedVerticalAlign::Sub => item_h * 0.2,
        ComputedVerticalAlign::Super => -item_h * 0.2,
        ComputedVerticalAlign::Px(px) => -px,
        ComputedVerticalAlign::Percentage(p) => -(line_h * (p / 100.0)),
    }
}
