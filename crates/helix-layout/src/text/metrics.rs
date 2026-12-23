//! Pluggable font metrics & text measurement abstraction (ADR-0014).
//!
//! Phase 5 uses deterministic headless metrics (`FixedMetricsTextMeasurer`) with zero external
//! dependencies. Phase 6 will plug in `parley` behind [`TextMeasurer`] for real font shaping.

use helix_css::WhiteSpaceValue;
use helix_style::{ComputedLineHeight, ComputedStyle};

/// Line and glyph vertical metrics for a resolved font size.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FontMetrics {
    /// Distance from baseline up to ascender top (`>= 0.0`).
    pub ascent: f32,
    /// Distance from baseline down to descender bottom (`>= 0.0`).
    pub descent: f32,
    /// Resolved line-box height in CSS pixels.
    pub line_height: f32,
    /// Approximate lowercase x-height in CSS pixels.
    pub x_height: f32,
}

/// Subset of computed style properties affecting text measurement.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextStyleKey {
    /// Computed `font-size` in CSS pixels.
    pub font_size: f32,
    /// Computed `font-weight` (`100..=1000`).
    pub font_weight: u16,
    /// Computed `line-height`.
    pub line_height: ComputedLineHeight,
    /// Computed `white-space`.
    pub white_space: WhiteSpaceValue,
}

impl TextStyleKey {
    /// Extracts measurement parameters from a [`ComputedStyle`].
    pub fn from_style(style: &ComputedStyle) -> Self {
        Self {
            font_size: style.inherited.font_size,
            font_weight: style.inherited.font_weight,
            line_height: style.inherited.line_height,
            white_space: style.inherited.white_space,
        }
    }
}

/// Pluggable text measurement interface separating layout from font shaping backends.
pub trait TextMeasurer {
    /// Returns vertical metrics for `style`.
    fn font_metrics(&self, style: TextStyleKey) -> FontMetrics;

    /// Returns the horizontal advance width of `text` under `style`.
    fn measure_advance(&self, text: &str, style: TextStyleKey) -> f32;

    /// Returns the horizontal advance width of a single Unicode scalar value.
    fn char_advance(&self, ch: char, style: TextStyleKey) -> f32;

    /// Returns vertical metrics for `style` resolved against CSS `font-family` candidates.
    ///
    /// Defaults to [`Self::font_metrics`] for backwards compatibility.
    fn font_metrics_with_family(&self, style: TextStyleKey, _families: &[String]) -> FontMetrics {
        self.font_metrics(style)
    }

    /// Returns horizontal advance width of `text` under `style` and CSS `font-family` candidates.
    ///
    /// Defaults to [`Self::measure_advance`] for backwards compatibility.
    fn measure_advance_with_family(
        &self,
        text: &str,
        style: TextStyleKey,
        _families: &[String],
    ) -> f32 {
        self.measure_advance(text, style)
    }
}

/// Deterministic headless text measurer for reproducible Phase 5 tests & benchmarks.
///
/// NOTE: Does **not** perform real OpenType shaping, kerning, `BiDi`, or font fallback.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FixedMetricsTextMeasurer {
    /// Ratio of nominal glyph advance width to `font_size` (default `0.6`).
    pub advance_ratio: f32,
    /// Ratio of default `normal` line-height to `font_size` (default `1.2`).
    pub normal_line_height_ratio: f32,
}

impl Default for FixedMetricsTextMeasurer {
    fn default() -> Self {
        Self {
            advance_ratio: 0.6,
            normal_line_height_ratio: 1.2,
        }
    }
}

impl TextMeasurer for FixedMetricsTextMeasurer {
    fn font_metrics(&self, style: TextStyleKey) -> FontMetrics {
        let fs = style.font_size.max(0.0);
        let line_height = match style.line_height {
            ComputedLineHeight::Normal => fs * self.normal_line_height_ratio,
            ComputedLineHeight::Number(n) => (fs * n).max(0.0),
            ComputedLineHeight::Px(px) => px.max(0.0),
        };
        FontMetrics {
            ascent: fs * 0.8,
            descent: fs * 0.2,
            line_height,
            x_height: fs * 0.5,
        }
    }

    fn measure_advance(&self, text: &str, style: TextStyleKey) -> f32 {
        text.chars().map(|ch| self.char_advance(ch, style)).sum()
    }

    fn char_advance(&self, ch: char, style: TextStyleKey) -> f32 {
        let base = style.font_size.max(0.0) * self.advance_ratio;
        if ch == ' ' {
            base * 0.5
        } else if ch == '\t' {
            base * 2.0
        } else {
            base
        }
    }
}
