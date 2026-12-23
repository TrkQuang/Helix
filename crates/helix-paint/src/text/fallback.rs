//! Deterministic font-independent bitmap fallback matching `FixedMetricsTextMeasurer`.

use helix_core::HelixError;
use helix_layout::{FixedMetricsTextMeasurer, TextMeasurer};

use crate::display_list::TextPaintRun;
use crate::limits::PaintLimits;
use crate::text::{ShapedGlyphBitmap, TextShaper};

/// Headless fallback shaper emitting crisp deterministic rectangular glyph bitmaps
/// aligned with [`FixedMetricsTextMeasurer`] advances (used when system fonts are disabled
/// or in deterministic pixel unit tests).
#[derive(Copy, Clone, Debug, Default)]
pub struct FixedMetricsBitmapShaper {
    /// Underlying layout metric generator guaranteeing 1:1 advance consistency.
    pub metrics: FixedMetricsTextMeasurer,
}

impl TextShaper for FixedMetricsBitmapShaper {
    #[allow(clippy::cast_sign_loss)]
    fn shape_and_rasterize(
        &self,
        run: &TextPaintRun,
        limits: PaintLimits,
        temp_bytes: &mut usize,
    ) -> Result<Vec<ShapedGlyphBitmap>, HelixError> {
        let mut out = Vec::with_capacity(run.text.len());
        let style_key = helix_layout::TextStyleKey {
            font_size: run.font_size,
            font_weight: run.font_weight,
            line_height: helix_style::ComputedLineHeight::Normal,
            white_space: helix_css::WhiteSpaceValue::Normal,
        };
        let mut x = run.origin.x;
        let glyph_h = (run.font_size * 0.7).round().clamp(1.0, 256.0) as u32;
        let y = run.origin.y + run.baseline - glyph_h as f32;
        for ch in run.text.chars() {
            let adv = self.metrics.char_advance(ch, style_key);
            if !ch.is_whitespace() {
                let gw = (adv * 0.8).round().clamp(1.0, 256.0) as u32;
                let len = (gw as usize).saturating_mul(glyph_h as usize);
                limits.check_temporary_bytes(temp_bytes.saturating_add(len))?;
                // Draw a solid crisp glyph box so deterministic headless tests verify text placement.
                let alpha = vec![255_u8; len];
                out.push(ShapedGlyphBitmap {
                    x,
                    y,
                    width: gw,
                    height: glyph_h,
                    alpha,
                });
            }
            x += adv;
        }
        Ok(out)
    }
}
