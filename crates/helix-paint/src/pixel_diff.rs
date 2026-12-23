//! Pixel-diff comparison metrics for independent reference image testing.

use crate::raster::PixelBuffer;

/// Bounding box `[min_x, min_y, max_x, max_y]` (inclusive pixel coords) of mismatched pixels.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PixelBBox {
    /// Minimum X coordinate.
    pub min_x: u32,
    /// Minimum Y coordinate.
    pub min_y: u32,
    /// Maximum X coordinate.
    pub max_x: u32,
    /// Maximum Y coordinate.
    pub max_y: u32,
}

/// Quantitative comparison between an actual rendered buffer and a reference buffer.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PixelDiffReport {
    /// `true` when zero pixels differ beyond the configured per-channel tolerance.
    pub exact_match: bool,
    /// Total pixels compared.
    pub total_pixels: usize,
    /// Pixels with at least one channel difference exceeding tolerance.
    pub mismatched_pixels: usize,
    /// Fraction of mismatched pixels in `0.0..=1.0`.
    pub mismatch_ratio: f64,
    /// Maximum absolute per-channel difference observed across all pixels.
    pub max_channel_diff: u8,
    /// Bounding box enclosing all mismatched pixels (`None` when matched).
    pub mismatch_bbox: Option<PixelBBox>,
}

/// Compares `actual` and `expected` RGBA buffers with per-channel tolerance `tolerance`.
///
/// If dimensions differ, every pixel in the larger area is counted as mismatched.
pub fn compare_buffers(
    actual: &PixelBuffer,
    expected: &PixelBuffer,
    tolerance: u8,
) -> PixelDiffReport {
    let w = actual.width().max(expected.width());
    let h = actual.height().max(expected.height());
    let total_pixels = (w as usize) * (h as usize);
    let mut mismatched = 0_usize;
    let mut max_diff = 0_u8;
    let mut bbox: Option<PixelBBox> = None;

    for y in 0..h {
        for x in 0..w {
            let diff = match (actual.get_pixel(x, y), expected.get_pixel(x, y)) {
                (Some(a), Some(b)) => {
                    a.r.abs_diff(b.r)
                        .max(a.g.abs_diff(b.g))
                        .max(a.b.abs_diff(b.b))
                        .max(a.a.abs_diff(b.a))
                }
                _ => 255,
            };
            max_diff = max_diff.max(diff);
            if diff > tolerance {
                mismatched += 1;
                bbox = Some(match bbox {
                    None => PixelBBox {
                        min_x: x,
                        min_y: y,
                        max_x: x,
                        max_y: y,
                    },
                    Some(b) => PixelBBox {
                        min_x: b.min_x.min(x),
                        min_y: b.min_y.min(y),
                        max_x: b.max_x.max(x),
                        max_y: b.max_y.max(y),
                    },
                });
            }
        }
    }

    let mismatch_ratio = if total_pixels == 0 {
        0.0
    } else {
        mismatched as f64 / total_pixels as f64
    };
    PixelDiffReport {
        exact_match: mismatched == 0,
        total_pixels,
        mismatched_pixels: mismatched,
        mismatch_ratio,
        max_channel_diff: max_diff,
        mismatch_bbox: bbox,
    }
}
