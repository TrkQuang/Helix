//! Text shaping and glyph rasterization boundary isolating third-party font crates.

pub mod fallback;
pub mod parley_shaper;

pub use fallback::FixedMetricsBitmapShaper;
pub use parley_shaper::ParleyTextShaper;

use helix_core::HelixError;

use crate::display_list::TextPaintRun;
use crate::limits::PaintLimits;

/// A single rasterized glyph coverage mask positioned in absolute canvas pixel space.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapedGlyphBitmap {
    /// Left X offset in CSS pixels.
    pub x: f32,
    /// Top Y offset in CSS pixels.
    pub y: f32,
    /// Bitmap width in pixels.
    pub width: u32,
    /// Bitmap height in pixels.
    pub height: u32,
    /// Row-major alpha coverage values (`0..=255`, `len == width * height`).
    pub alpha: Vec<u8>,
}

/// Pluggable text shaping & glyph rasterization backend consumed by [`crate::SoftwareRasterizer`].
pub trait TextShaper {
    /// Shapes `run` and returns positioned anti-aliased alpha bitmaps for every visible glyph.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] if glyph-cache temporary bytes exceed `limits`.
    fn shape_and_rasterize(
        &self,
        run: &TextPaintRun,
        limits: PaintLimits,
        temp_bytes: &mut usize,
    ) -> Result<Vec<ShapedGlyphBitmap>, HelixError>;
}
