//! Safe, pure-Rust little-endian GPU buffer serialization (`#![forbid(unsafe_code)]`,
//! zero `bytemuck` dependency) and shared uniform/instance layouts.

use helix_core::Color;
use helix_paint::BorderRadii;

/// Maximum rounded clip regions stored inside one uniform table per flush.
pub const MAX_ROUNDED_CLIPS: usize = 32;

/// Static unit quad vertex byte payload: `[0,0], [1,0], [1,1], [0,1]` (4 × 8 bytes = 32 bytes).
pub const UNIT_QUAD_VERTICES_BYTES: [u8; 32] = {
    let mut out = [0_u8; 32];
    let verts: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let mut i = 0;
    while i < 4 {
        let x = verts[i][0].to_le_bytes();
        let y = verts[i][1].to_le_bytes();
        let base = i * 8;
        out[base] = x[0];
        out[base + 1] = x[1];
        out[base + 2] = x[2];
        out[base + 3] = x[3];
        out[base + 4] = y[0];
        out[base + 5] = y[1];
        out[base + 6] = y[2];
        out[base + 7] = y[3];
        i += 1;
    }
    out
};

/// Static unit quad triangle index payload (`[0, 1, 2, 0, 2, 3]` as `u16`, 12 bytes).
pub const UNIT_QUAD_INDICES_BYTES: [u8; 12] = [0, 0, 1, 0, 2, 0, 0, 0, 2, 0, 3, 0];

/// Exact byte stride of one `RectInstance` vertex-instance record (80 bytes).
pub const RECT_INSTANCE_BYTES: usize = 80;

/// Exact byte stride of one `BorderInstance` storage-buffer record (192 bytes).
pub const BORDER_INSTANCE_BYTES: usize = 192;

/// Exact byte stride of one `GlyphInstance` vertex-instance record (64 bytes).
pub const GLYPH_INSTANCE_BYTES: usize = 64;

/// Exact byte size of `ViewportUniform` (16 bytes).
pub const VIEWPORT_UNIFORM_BYTES: usize = 16;

/// Exact byte size of `RoundedClipEntry` (48 bytes).
pub const ROUNDED_CLIP_ENTRY_BYTES: usize = 48;

/// Exact byte size of `RoundedClipTableUniform` (16 + 32 * 48 = 1,552 bytes).
pub const ROUNDED_CLIP_TABLE_BYTES: usize = 16 + MAX_ROUNDED_CLIPS * ROUNDED_CLIP_ENTRY_BYTES;

/// Exact byte size of `LayerUniform` (64 bytes).
pub const LAYER_UNIFORM_BYTES: usize = 64;

/// Little-endian byte serializer for GPU uniform/instance/storage buffers.
#[derive(Clone, Debug, Default)]
pub struct ByteWriter {
    buf: Vec<u8>,
}

impl ByteWriter {
    /// Creates an empty writer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a writer with preallocated byte capacity.
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
        }
    }

    /// Appends one `f32` in little-endian order.
    pub fn push_f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Appends one `u32` in little-endian order.
    pub fn push_u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Appends `[f32; 4]` in little-endian order.
    pub fn push_vec4(&mut self, v: [f32; 4]) {
        for c in v {
            self.push_f32(c);
        }
    }

    /// Appends `[u32; 4]` in little-endian order.
    pub fn push_uvec4(&mut self, v: [u32; 4]) {
        for c in v {
            self.push_u32(c);
        }
    }

    /// Appends straight-alpha `Color` converted to normalized `[r, g, b, a]` floats.
    pub fn push_color(&mut self, c: Color) {
        self.push_vec4([
            f32::from(c.r) / 255.0,
            f32::from(c.g) / 255.0,
            f32::from(c.b) / 255.0,
            f32::from(c.a) / 255.0,
        ]);
    }

    /// Returns current length in bytes.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// Returns `true` if empty.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Borrows the encoded byte slice.
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    /// Clears contents while retaining capacity.
    pub fn clear(&mut self) {
        self.buf.clear();
    }
}

/// GPU-ready rounded clip region stored inside `RoundedClipTableUniform`.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct GpuRoundedClip {
    /// `[x, y, width, height]`.
    pub rect: [f32; 4],
    /// `[tl_rx, tl_ry, tr_rx, tr_ry]`.
    pub radii_tl_tr: [f32; 4],
    /// `[br_rx, br_ry, bl_rx, bl_ry]`.
    pub radii_br_bl: [f32; 4],
}

impl GpuRoundedClip {
    /// Builds a uniform entry from a CSS rect and normalized corner radii.
    pub fn new(x: f32, y: f32, w: f32, h: f32, radii: BorderRadii) -> Self {
        let nr = radii.normalized(w, h);
        Self {
            rect: [x, y, w, h],
            radii_tl_tr: [
                nr.top_left[0],
                nr.top_left[1],
                nr.top_right[0],
                nr.top_right[1],
            ],
            radii_br_bl: [
                nr.bottom_right[0],
                nr.bottom_right[1],
                nr.bottom_left[0],
                nr.bottom_left[1],
            ],
        }
    }
}

/// Encodes `ViewportUniform` (16 bytes).
#[allow(clippy::missing_panics_doc)]
pub fn encode_viewport_uniform(width: f32, height: f32) -> [u8; VIEWPORT_UNIFORM_BYTES] {
    let mut w = ByteWriter::with_capacity(VIEWPORT_UNIFORM_BYTES);
    w.push_vec4([width.max(1.0), height.max(1.0), 0.0, 0.0]);
    w.as_bytes()
        .try_into()
        .expect("exact viewport uniform size")
}

/// Encodes the full 32-slot `RoundedClipTableUniform` (1,552 bytes).
pub fn encode_rounded_clip_table(entries: &[GpuRoundedClip]) -> Vec<u8> {
    let count = entries.len().min(MAX_ROUNDED_CLIPS);
    let mut w = ByteWriter::with_capacity(ROUNDED_CLIP_TABLE_BYTES);
    w.push_uvec4([count as u32, 0, 0, 0]);
    for i in 0..MAX_ROUNDED_CLIPS {
        let e = entries.get(i).copied().unwrap_or_default();
        w.push_vec4(e.rect);
        w.push_vec4(e.radii_tl_tr);
        w.push_vec4(e.radii_br_bl);
    }
    debug_assert_eq!(w.len(), ROUNDED_CLIP_TABLE_BYTES);
    w.buf
}

/// Encodes `LayerUniform` (64 bytes).
#[allow(clippy::missing_panics_doc)]
pub fn encode_layer_uniform(
    dst_rect: [f32; 4],
    opacity: f32,
    clip_start: u32,
    clip_count: u32,
) -> [u8; LAYER_UNIFORM_BYTES] {
    let mut w = ByteWriter::with_capacity(LAYER_UNIFORM_BYTES);
    w.push_vec4(dst_rect);
    w.push_vec4([opacity.clamp(0.0, 1.0), 0.0, 0.0, 0.0]);
    w.push_uvec4([clip_start, clip_count, 0, 0]);
    w.push_uvec4([0, 0, 0, 0]);
    w.as_bytes().try_into().expect("exact layer uniform size")
}

/// Maps `BorderStyleValue` to the WGSL shader integer discriminant.
pub const fn border_style_code(style: helix_css::BorderStyleValue) -> u32 {
    use helix_css::BorderStyleValue;
    match style {
        BorderStyleValue::None | BorderStyleValue::Hidden => 0,
        BorderStyleValue::Solid => 1,
        BorderStyleValue::Dashed => 2,
        BorderStyleValue::Dotted => 3,
        BorderStyleValue::Double => 4,
        BorderStyleValue::Groove => 5,
        BorderStyleValue::Ridge => 6,
        BorderStyleValue::Inset => 7,
        BorderStyleValue::Outset => 8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_byte_sizes_match_wgsl_layouts() {
        assert_eq!(encode_viewport_uniform(800.0, 600.0).len(), 16);
        assert_eq!(
            encode_rounded_clip_table(&[]).len(),
            ROUNDED_CLIP_TABLE_BYTES
        );
        assert_eq!(
            encode_layer_uniform([0.0, 0.0, 100.0, 50.0], 0.5, 0, 0).len(),
            LAYER_UNIFORM_BYTES
        );
        assert_eq!(UNIT_QUAD_VERTICES_BYTES.len(), 32);
        assert_eq!(UNIT_QUAD_INDICES_BYTES.len(), 12);
    }
}
