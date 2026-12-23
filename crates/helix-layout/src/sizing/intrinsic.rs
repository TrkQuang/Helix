//! CSS Box Sizing Level 3 intrinsic size calculation (`min-content`, `max-content`) and bounded cache.

use std::collections::HashMap;
use std::mem::size_of;

use helix_core::HelixError;

use crate::box_tree::{BoxId, BoxKind, BoxTree, FormattingContextKind};
use crate::layout::box_model::{resolve_border, resolve_padding, resolve_size_to_content};
use crate::limits::{LayoutLimits, LayoutStats};
use crate::text::{allows_soft_wrap, segment_text, TextMeasurer, TextSegment, TextStyleKey};

/// Minimum and maximum content-based inline widths of a layout box.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct IntrinsicSizes {
    /// Narrowest width without causing avoidable overflow (`min-content`).
    pub min_content: f32,
    /// Preferred unwrapped width (`max-content`).
    pub max_content: f32,
}

impl IntrinsicSizes {
    /// Zero intrinsic sizes.
    pub const ZERO: Self = Self {
        min_content: 0.0,
        max_content: 0.0,
    };
}

/// Memory- and iteration-bounded intrinsic sizing cache.
#[derive(Debug, Default)]
pub struct IntrinsicCache {
    entries: HashMap<BoxId, IntrinsicSizes>,
    tracked_bytes: usize,
    iterations: usize,
}

impl IntrinsicCache {
    /// Creates an empty intrinsic cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Invalidates the cached intrinsic entry for `id`.
    pub fn remove(&mut self, id: BoxId) {
        if self.entries.remove(&id).is_some() {
            let entry_bytes = size_of::<BoxId>() + size_of::<IntrinsicSizes>() + 16;
            self.tracked_bytes = self.tracked_bytes.saturating_sub(entry_bytes);
        }
    }

    /// Clears all cached intrinsic entries.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.tracked_bytes = 0;
    }

    /// Returns currently tracked temporary bytes in this cache.
    pub const fn tracked_bytes(&self) -> usize {
        self.tracked_bytes
    }

    /// Computes or returns cached [`IntrinsicSizes`] (border-box outer contribution) for `box_id`.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] when `max_intrinsic_iterations` or `max_temporary_bytes`
    /// is exceeded.
    #[allow(clippy::too_many_lines)]
    pub fn compute_for_box(
        &mut self,
        tree: &BoxTree,
        box_id: BoxId,
        measurer: &dyn TextMeasurer,
        limits: LayoutLimits,
        stats: &mut LayoutStats,
    ) -> Result<IntrinsicSizes, HelixError> {
        if let Some(&cached) = self.entries.get(&box_id) {
            stats.intrinsic_cache_hits += 1;
            return Ok(cached);
        }
        stats.intrinsic_cache_misses += 1;
        self.iterations += 1;
        limits.check_intrinsic_iterations(self.iterations)?;

        let Some(layout_box) = tree.get(box_id) else {
            return Ok(IntrinsicSizes::ZERO);
        };

        let result = if let BoxKind::TextRun(text) = &layout_box.kind {
            let style_key = TextStyleKey::from_style(&layout_box.style);
            measure_text_intrinsic(
                text,
                style_key,
                &layout_box.style.inherited.font_family,
                measurer,
            )
        } else {
            let pad = resolve_padding(&layout_box.style, None);
            let brd = resolve_border(&layout_box.style);
            let edges_h = pad.horizontal_sum() + brd.horizontal_sum();
            let explicit_w = resolve_size_to_content(
                layout_box.style.reset.width,
                None,
                layout_box.style.reset.box_sizing,
                edges_h,
            );

            let inner = match layout_box.formatting_context {
                FormattingContextKind::Flex => {
                    let is_row = layout_box.style.flex_direction().is_row();
                    let wraps =
                        !matches!(layout_box.style.flex_wrap(), helix_css::FlexWrap::Nowrap);
                    let col_gap = match layout_box.style.column_gap() {
                        helix_style::ComputedLengthPercentage::Px(px) => px.max(0.0),
                        helix_style::ComputedLengthPercentage::Percentage(_) => 0.0,
                    };
                    let mut min_acc = 0.0_f32;
                    let mut max_acc = 0.0_f32;
                    let mut count = 0_usize;
                    for child in tree.children(box_id) {
                        if tree.get(child).is_some_and(|c| c.is_out_of_flow) {
                            continue;
                        }
                        let cs = self.compute_for_box(tree, child, measurer, limits, stats)?;
                        count += 1;
                        if is_row {
                            max_acc += cs.max_content;
                            if wraps {
                                min_acc = min_acc.max(cs.min_content);
                            } else {
                                min_acc += cs.min_content;
                            }
                        } else {
                            min_acc = min_acc.max(cs.min_content);
                            max_acc = max_acc.max(cs.max_content);
                        }
                    }
                    if is_row && count > 1 {
                        let gaps = col_gap * (count - 1) as f32;
                        max_acc += gaps;
                        if !wraps {
                            min_acc += gaps;
                        }
                    }
                    IntrinsicSizes {
                        min_content: min_acc,
                        max_content: max_acc,
                    }
                }
                FormattingContextKind::Inline => {
                    let mut min_w = 0.0_f32;
                    let mut max_w = 0.0_f32;
                    let mut cur_line_max = 0.0_f32;
                    for child in tree.children(box_id) {
                        if tree.get(child).is_some_and(|c| c.is_out_of_flow) {
                            continue;
                        }
                        let cs = self.compute_for_box(tree, child, measurer, limits, stats)?;
                        min_w = min_w.max(cs.min_content);
                        cur_line_max += cs.max_content;
                        max_w = max_w.max(cur_line_max);
                    }
                    IntrinsicSizes {
                        min_content: min_w,
                        max_content: max_w,
                    }
                }
                FormattingContextKind::Block | FormattingContextKind::None => {
                    let mut min_w = 0.0_f32;
                    let mut max_w = 0.0_f32;
                    for child in tree.children(box_id) {
                        if tree.get(child).is_some_and(|c| c.is_out_of_flow) {
                            continue;
                        }
                        let cs = self.compute_for_box(tree, child, measurer, limits, stats)?;
                        min_w = min_w.max(cs.min_content);
                        max_w = max_w.max(cs.max_content);
                    }
                    IntrinsicSizes {
                        min_content: min_w,
                        max_content: max_w,
                    }
                }
            };

            let content_min = explicit_w.unwrap_or(inner.min_content);
            let content_max = explicit_w.unwrap_or(inner.max_content);
            IntrinsicSizes {
                min_content: content_min + edges_h,
                max_content: content_max + edges_h,
            }
        };

        let entry_bytes = size_of::<BoxId>() + size_of::<IntrinsicSizes>() + 16;
        let next_bytes = self.tracked_bytes.saturating_add(entry_bytes);
        limits.check_temporary_bytes(next_bytes)?;
        self.tracked_bytes = next_bytes;
        stats.peak_temporary_bytes = stats.peak_temporary_bytes.max(self.tracked_bytes);
        self.entries.insert(box_id, result);
        Ok(result)
    }
}

fn measure_text_intrinsic(
    raw: &str,
    style: TextStyleKey,
    families: &[String],
    measurer: &dyn TextMeasurer,
) -> IntrinsicSizes {
    let segs = segment_text(raw, style.white_space);
    let can_wrap = allows_soft_wrap(style.white_space);
    let mut max_word = 0.0_f32;
    let mut max_line = 0.0_f32;
    let mut cur_line = 0.0_f32;

    for seg in segs {
        match seg {
            TextSegment::Word(w) => {
                let adv = measurer.measure_advance_with_family(&w, style, families);
                max_word = max_word.max(adv);
                cur_line += adv;
                max_line = max_line.max(cur_line);
            }
            TextSegment::Space { text, .. } => {
                let adv = measurer.measure_advance_with_family(&text, style, families);
                cur_line += adv;
                max_line = max_line.max(cur_line);
            }
            TextSegment::ForcedBreak => {
                cur_line = 0.0;
            }
        }
    }
    let min_content = if can_wrap { max_word } else { max_line };
    IntrinsicSizes {
        min_content,
        max_content: max_line,
    }
}
