//! Overflow-safe RGBA8 pixel buffer bounded by [`crate::PaintLimits`].

use helix_core::{Color, HelixError};

use crate::limits::PaintLimits;

/// Owned straight-alpha RGBA8 framebuffer (`data.len() == width * height * 4`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixelBuffer {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl PixelBuffer {
    /// Allocates a new buffer filled with `clear_color`, validating `limits` against integer overflow.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] if dimensions, pixel count, or byte size exceed `limits`.
    pub fn new(
        width: u32,
        height: u32,
        clear_color: Color,
        limits: PaintLimits,
    ) -> Result<Self, HelixError> {
        let byte_len = limits.check_image_dimensions(width, height)?;
        let mut data = Vec::with_capacity(byte_len);
        let px = [clear_color.r, clear_color.g, clear_color.b, clear_color.a];
        let pixels = byte_len / 4;
        for _ in 0..pixels {
            data.extend_from_slice(&px);
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    /// Constructs a buffer from raw RGBA8 bytes after validating length & `limits`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] on size mismatch or limit breach.
    pub fn from_rgba(
        width: u32,
        height: u32,
        data: Vec<u8>,
        limits: PaintLimits,
    ) -> Result<Self, HelixError> {
        let expected = limits.check_image_dimensions(width, height)?;
        if data.len() != expected {
            return Err(HelixError::LimitExceeded {
                resource: "paint_pixel_buffer_bytes",
                actual: data.len(),
                limit: expected,
            });
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    /// Buffer width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Buffer height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Raw RGBA8 byte slice (row-major, top-to-bottom).
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Mutable raw RGBA8 byte slice.
    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// Exact backing buffer size in bytes.
    pub fn memory_bytes(&self) -> usize {
        self.data.len()
    }

    /// Reads the pixel at `(x, y)` or returns `None` if out of bounds.
    pub fn get_pixel(&self, x: u32, y: u32) -> Option<Color> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        Some(Color::rgba(
            self.data[idx],
            self.data[idx + 1],
            self.data[idx + 2],
            self.data[idx + 3],
        ))
    }

    /// Overwrites the pixel at `(x, y)` (no-op if out of bounds).
    pub fn set_pixel(&mut self, x: u32, y: u32, color: Color) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        self.data[idx] = color.r;
        self.data[idx + 1] = color.g;
        self.data[idx + 2] = color.b;
        self.data[idx + 3] = color.a;
    }

    /// Fills every pixel with `color`.
    pub fn clear(&mut self, color: Color) {
        for px in self.data.as_chunks_mut::<4>().0 {
            px[0] = color.r;
            px[1] = color.g;
            px[2] = color.b;
            px[3] = color.a;
        }
    }

    /// Blends `src` with fractional `coverage` (`0.0..=1.0`) onto `(x, y)` using Porter-Duff `source-over`.
    pub fn blend_pixel(&mut self, x: u32, y: u32, src: Color, coverage: f32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let dst = Color::rgba(
            self.data[idx],
            self.data[idx + 1],
            self.data[idx + 2],
            self.data[idx + 3],
        );
        let out = crate::raster::blend::src_over_coverage(dst, src, coverage);
        self.data[idx] = out.r;
        self.data[idx + 1] = out.g;
        self.data[idx + 2] = out.b;
        self.data[idx + 3] = out.a;
    }
}
