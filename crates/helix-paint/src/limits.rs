//! Defensive resource ceilings and telemetry counters for `helix-paint`.

use helix_core::HelixError;

/// Configurable limits guarding display-list building, rasterization, and PNG codecs
/// against untrusted HTML/CSS inputs and unbounded memory allocation.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PaintLimits {
    /// Maximum [`crate::DisplayItem`] entries permitted in a [`crate::DisplayList`].
    pub max_display_items: usize,
    /// Maximum nesting depth of CSS stacking contexts.
    pub max_stacking_depth: usize,
    /// Maximum nesting depth of clip stack entries.
    pub max_clip_depth: usize,
    /// Maximum nesting depth of transform stack entries.
    pub max_transform_depth: usize,
    /// Maximum output or decoded image width in pixels.
    pub max_image_width: u32,
    /// Maximum output or decoded image height in pixels.
    pub max_image_height: u32,
    /// Maximum total pixel count (`width * height`).
    pub max_pixels: usize,
    /// Maximum RGBA pixel buffer size in bytes (`width * height * 4`).
    pub max_pixel_buffer_bytes: usize,
    /// Maximum tracked temporary scratch/layer/glyph-cache bytes.
    pub max_temporary_bytes: usize,
    /// Maximum rasterization pixel visits/operations per frame.
    pub max_raster_ops: usize,
}

impl Default for PaintLimits {
    fn default() -> Self {
        Self {
            max_display_items: 500_000,
            max_stacking_depth: 128,
            max_clip_depth: 64,
            max_transform_depth: 64,
            max_image_width: 8_192,
            max_image_height: 8_192,
            max_pixels: 16_777_216,
            max_pixel_buffer_bytes: 64 * 1024 * 1024,
            max_temporary_bytes: 32 * 1024 * 1024,
            max_raster_ops: 100_000_000,
        }
    }
}

impl PaintLimits {
    /// Validates `count <= max_display_items`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when exceeded.
    pub fn check_display_items(self, count: usize) -> Result<(), HelixError> {
        check("paint_display_items", count, self.max_display_items)
    }

    /// Validates `depth <= max_stacking_depth`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when exceeded.
    pub fn check_stacking_depth(self, depth: usize) -> Result<(), HelixError> {
        check("paint_stacking_depth", depth, self.max_stacking_depth)
    }

    /// Validates `depth <= max_clip_depth`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when exceeded.
    pub fn check_clip_depth(self, depth: usize) -> Result<(), HelixError> {
        check("paint_clip_depth", depth, self.max_clip_depth)
    }

    /// Validates `depth <= max_transform_depth`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when exceeded.
    pub fn check_transform_depth(self, depth: usize) -> Result<(), HelixError> {
        check("paint_transform_depth", depth, self.max_transform_depth)
    }

    /// Validates image dimensions, pixel count, and RGBA byte size with overflow protection.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] if any dimension, pixel count, or byte limit overflows
    /// or exceeds the configured ceiling.
    pub fn check_image_dimensions(self, width: u32, height: u32) -> Result<usize, HelixError> {
        if width > self.max_image_width {
            return Err(HelixError::LimitExceeded {
                resource: "paint_image_width",
                actual: width as usize,
                limit: self.max_image_width as usize,
            });
        }
        if height > self.max_image_height {
            return Err(HelixError::LimitExceeded {
                resource: "paint_image_height",
                actual: height as usize,
                limit: self.max_image_height as usize,
            });
        }
        let pixels =
            (width as usize)
                .checked_mul(height as usize)
                .ok_or(HelixError::LimitExceeded {
                    resource: "paint_pixels",
                    actual: usize::MAX,
                    limit: self.max_pixels,
                })?;
        check("paint_pixels", pixels, self.max_pixels)?;
        let bytes = pixels.checked_mul(4).ok_or(HelixError::LimitExceeded {
            resource: "paint_pixel_buffer_bytes",
            actual: usize::MAX,
            limit: self.max_pixel_buffer_bytes,
        })?;
        check(
            "paint_pixel_buffer_bytes",
            bytes,
            self.max_pixel_buffer_bytes,
        )?;
        Ok(bytes)
    }

    /// Validates `bytes <= max_temporary_bytes`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when exceeded.
    pub fn check_temporary_bytes(self, bytes: usize) -> Result<(), HelixError> {
        check("paint_temporary_bytes", bytes, self.max_temporary_bytes)
    }

    /// Validates `ops <= max_raster_ops`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when exceeded.
    pub fn check_raster_ops(self, ops: usize) -> Result<(), HelixError> {
        check("paint_raster_ops", ops, self.max_raster_ops)
    }
}

fn check(resource: &'static str, actual: usize, limit: usize) -> Result<(), HelixError> {
    if actual > limit {
        Err(HelixError::LimitExceeded {
            resource,
            actual,
            limit,
        })
    } else {
        Ok(())
    }
}

/// Telemetry counters collected during display-list build and software rasterization.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PaintStats {
    /// Total display items stored in the display list.
    pub display_items: usize,
    /// Total stacking contexts discovered.
    pub stacking_contexts: usize,
    /// Total `PushClip` commands emitted.
    pub clips_pushed: usize,
    /// Items skipped due to clip-bounds culling.
    pub clips_culled: usize,
    /// Total offscreen opacity layers pushed.
    pub layers_pushed: usize,
    /// Total text runs painted.
    pub text_runs_painted: usize,
    /// Total glyph bitmaps rasterized/blitted.
    pub glyphs_rasterized: usize,
    /// Total rasterization pixel visits/operations executed.
    pub raster_ops: usize,
    /// Approximate memory occupied by `DisplayList` items (bytes).
    pub display_list_bytes: usize,
    /// Primary RGBA `PixelBuffer` size (bytes).
    pub pixel_buffer_bytes: usize,
    /// Peak tracked temporary bytes (layers + glyph cache).
    pub peak_temporary_bytes: usize,
}
