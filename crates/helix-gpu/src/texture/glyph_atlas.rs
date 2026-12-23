//! Content-hashed `R8Unorm` shelf-packed GPU glyph atlas reusing `helix-paint::TextShaper`.

use std::collections::HashMap;

use helix_paint::ShapedGlyphBitmap;

use crate::error::GpuError;
use crate::resource::budget::{GpuMemoryBudget, ResourceHandle, ResourceKind};

/// Default glyph atlas side length in pixels (`1024×1024` = 1 MiB `R8Unorm`).
pub const DEFAULT_ATLAS_DIM: u32 = 1024;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct GlyphKey {
    width: u32,
    height: u32,
    hash_a: u64,
    hash_b: u64,
}

impl GlyphKey {
    fn from_bitmap(bitmap: &ShapedGlyphBitmap) -> Self {
        let mut h1 = 0xcbf2_9ce4_8422_2325_u64;
        let mut h2 = 0x9e37_79b9_7f4a_7c15_u64;
        for &b in &bitmap.alpha {
            h1 ^= u64::from(b);
            h1 = h1.wrapping_mul(0x0100_0000_01b3);
            h2 = h2.rotate_left(7).wrapping_add(u64::from(b));
            h2 = h2.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        }
        Self {
            width: bitmap.width,
            height: bitmap.height,
            hash_a: h1,
            hash_b: h2,
        }
    }
}

/// Normalized UV region and pixel coordinates for a glyph stored in [`GlyphAtlas`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AtlasRegion {
    /// Pixel X origin inside the atlas texture.
    pub x: u32,
    /// Pixel Y origin inside the atlas texture.
    pub y: u32,
    /// Glyph width in pixels.
    pub width: u32,
    /// Glyph height in pixels.
    pub height: u32,
    /// `[u0, v0, u1, v1]` normalized texture coordinates.
    pub uv_rect: [f32; 4],
}

/// Pure CPU shelf-packing allocator (with 1-pixel gutter) for deterministic testing.
#[derive(Copy, Clone, Debug)]
pub struct ShelfPacker {
    width: u32,
    height: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    gutter: u32,
}

impl ShelfPacker {
    /// Creates a new shelf packer covering `width × height` with 1-px transparent padding.
    pub const fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            cursor_x: 1,
            cursor_y: 1,
            row_height: 0,
            gutter: 1,
        }
    }

    /// Reserves space for a `gw × gh` bitmap, returning `(x, y)` or `None` if atlas is full.
    pub fn allocate(&mut self, gw: u32, gh: u32) -> Option<(u32, u32)> {
        if gw == 0 || gh == 0 {
            return None;
        }
        let req_w = gw.checked_add(self.gutter * 2)?;
        let req_h = gh.checked_add(self.gutter * 2)?;
        if req_w > self.width || req_h > self.height {
            return None;
        }
        if self.cursor_x.saturating_add(gw).saturating_add(self.gutter) > self.width {
            self.cursor_x = self.gutter;
            self.cursor_y = self
                .cursor_y
                .saturating_add(self.row_height)
                .saturating_add(self.gutter);
            self.row_height = 0;
        }
        if self.cursor_y.saturating_add(gh).saturating_add(self.gutter) > self.height {
            return None;
        }
        let pos = (self.cursor_x, self.cursor_y);
        self.cursor_x = self.cursor_x.saturating_add(gw).saturating_add(self.gutter);
        self.row_height = self.row_height.max(gh);
        Some(pos)
    }

    /// Resets the packer back to the top-left corner.
    pub fn reset(&mut self) {
        self.cursor_x = self.gutter;
        self.cursor_y = self.gutter;
        self.row_height = 0;
    }

    /// Returns `true` if a glyph of size `gw × gh` can ever fit inside an empty atlas.
    pub const fn can_ever_fit(&self, gw: u32, gh: u32) -> bool {
        let g = self.gutter * 2;
        gw.saturating_add(g) <= self.width && gh.saturating_add(g) <= self.height
    }
}

/// Telemetry reported for glyph atlas cache efficiency.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphAtlasStats {
    /// Cache hits reusing an already-uploaded glyph region.
    pub hits: u64,
    /// Cache misses requiring `queue.write_texture` upload.
    pub misses: u64,
    /// Number of glyph entries evicted when the atlas was reset.
    pub evictions: u64,
    /// Number of times the atlas filled and required a reset.
    pub atlas_resets: u64,
    /// Cumulative alpha bytes uploaded to the GPU atlas.
    pub uploaded_bytes: u64,
    /// Tracked GPU byte size of the `R8Unorm` atlas texture.
    pub atlas_gpu_bytes: usize,
    /// Number of glyph entries currently resident in the atlas.
    pub cached_glyphs: usize,
}

#[derive(Copy, Clone, Debug)]
struct CachedEntry {
    region: AtlasRegion,
    last_used_frame: u64,
}

/// GPU-resident `R8Unorm` texture atlas storing rasterized alpha glyph masks.
pub struct GlyphAtlas {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
    handle: ResourceHandle,
    packer: ShelfPacker,
    entries: HashMap<GlyphKey, CachedEntry>,
    stats: GlyphAtlasStats,
}

impl GlyphAtlas {
    /// Allocates a new `R8Unorm` atlas texture tracked by `budget`.
    ///
    /// # Errors
    /// Returns [`GpuError::InvalidDimensions`] or [`GpuError::LimitExceeded`] if atlas size
    /// exceeds device or memory limits.
    pub fn new(
        device: &wgpu::Device,
        budget: &mut GpuMemoryBudget,
        requested_dim: u32,
    ) -> Result<Self, GpuError> {
        let dim = requested_dim.min(budget.limits().max_texture_dimension);
        let bytes = budget.limits().check_texture_dimensions(dim, dim, 1)?;
        let handle = budget.allocate(ResourceKind::GlyphAtlas, bytes, bytes)?;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("helix-gpu-glyph-atlas"),
            size: wgpu::Extent3d {
                width: dim,
                height: dim,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Self {
            texture,
            view,
            width: dim,
            height: dim,
            handle,
            packer: ShelfPacker::new(dim, dim),
            entries: HashMap::new(),
            stats: GlyphAtlasStats {
                atlas_gpu_bytes: bytes,
                ..GlyphAtlasStats::default()
            },
        })
    }

    /// Returns the atlas `TextureView` for binding in `glyph.wgsl`.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Returns the atlas texture width and height.
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Returns approximate vertical atlas fill ratio (`0.0..=1.0`).
    pub fn utilization_ratio(&self) -> f32 {
        if self.height == 0 {
            return 1.0;
        }
        let used_y = self.packer.cursor_y.saturating_add(self.packer.row_height);
        (used_y as f32 / self.height as f32).clamp(0.0, 1.0)
    }

    /// Returns current glyph atlas telemetry.
    pub fn stats(&self) -> GlyphAtlasStats {
        let mut s = self.stats;
        s.cached_glyphs = self.entries.len();
        s
    }

    /// Looks up a glyph region by content hash, uploading it if missing.
    ///
    /// Returns:
    /// - `Ok(Some(region))` when resident/uploaded.
    /// - `Ok(None)` if the glyph is empty or too large to ever fit inside the atlas.
    ///
    /// # Errors
    /// Returns [`AtlasInsertStatus::AtlasFull`] when the atlas must be flushed/reset, or
    /// [`AtlasInsertStatus::UploadLimitExceeded`] when the per-frame upload ceiling is hit.
    pub fn try_get_or_insert(
        &mut self,
        queue: &wgpu::Queue,
        bitmap: &ShapedGlyphBitmap,
        frame_id: u64,
        upload_bytes_accum: &mut usize,
        upload_limit: usize,
    ) -> Result<Option<AtlasRegion>, AtlasInsertStatus> {
        if bitmap.width == 0 || bitmap.height == 0 {
            return Ok(None);
        }
        let expected = (bitmap.width as usize).saturating_mul(bitmap.height as usize);
        if bitmap.alpha.len() != expected || !self.packer.can_ever_fit(bitmap.width, bitmap.height)
        {
            return Ok(None);
        }
        let key = GlyphKey::from_bitmap(bitmap);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used_frame = frame_id;
            self.stats.hits += 1;
            return Ok(Some(entry.region));
        }
        let Some((x, y)) = self.packer.allocate(bitmap.width, bitmap.height) else {
            return Err(AtlasInsertStatus::AtlasFull);
        };
        let next_upload = upload_bytes_accum.saturating_add(bitmap.alpha.len());
        if next_upload > upload_limit {
            return Err(AtlasInsertStatus::UploadLimitExceeded {
                actual: next_upload,
                limit: upload_limit,
            });
        }
        *upload_bytes_accum = next_upload;

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &bitmap.alpha,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bitmap.width),
                rows_per_image: Some(bitmap.height),
            },
            wgpu::Extent3d {
                width: bitmap.width,
                height: bitmap.height,
                depth_or_array_layers: 1,
            },
        );
        self.stats.misses += 1;
        self.stats.uploaded_bytes += bitmap.alpha.len() as u64;

        let aw = self.width as f32;
        let ah = self.height as f32;
        let region = AtlasRegion {
            x,
            y,
            width: bitmap.width,
            height: bitmap.height,
            uv_rect: [
                x as f32 / aw,
                y as f32 / ah,
                (x + bitmap.width) as f32 / aw,
                (y + bitmap.height) as f32 / ah,
            ],
        };
        self.entries.insert(
            key,
            CachedEntry {
                region,
                last_used_frame: frame_id,
            },
        );
        Ok(Some(region))
    }

    /// Clears all cached entries and resets shelf packing (must follow a GPU flush).
    pub fn reset(&mut self, budget: &mut GpuMemoryBudget) {
        self.stats.evictions += self.entries.len() as u64;
        self.stats.atlas_resets += 1;
        self.entries.clear();
        self.packer.reset();
        budget.record_eviction();
    }

    /// Releases the atlas texture from `budget` tracking (called on device loss/drop).
    pub fn release_budget(&self, budget: &mut GpuMemoryBudget) {
        budget.release(self.handle);
    }
}

/// Non-fatal or limit result when inserting a glyph into [`GlyphAtlas`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtlasInsertStatus {
    /// Shelf packer is full; caller should flush queued glyph draws then reset.
    AtlasFull,
    /// Per-frame upload byte budget would be exceeded.
    UploadLimitExceeded {
        /// Proposed upload bytes.
        actual: usize,
        /// Configured ceiling.
        limit: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_packer_places_wraps_and_detects_full() {
        let mut p = ShelfPacker::new(10, 10);
        assert_eq!(p.allocate(4, 3), Some((1, 1)));
        assert_eq!(p.allocate(3, 3), Some((6, 1)));
        // Next wraps to y = 1 + 3 + 1 = 5
        assert_eq!(p.allocate(4, 4), Some((1, 5)));
        // Cannot fit any more height
        assert_eq!(p.allocate(8, 4), None);
        assert!(!p.can_ever_fit(9, 1));
        assert!(p.can_ever_fit(8, 8));
        p.reset();
        assert_eq!(p.allocate(4, 3), Some((1, 1)));
    }
}
