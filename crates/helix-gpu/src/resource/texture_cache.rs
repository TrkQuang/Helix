//! Reusable LRU pool of offscreen `Rgba8Unorm` render-target textures.

use std::collections::VecDeque;

use crate::error::GpuError;
use crate::limits::{align_up_u32, COPY_BYTES_PER_ROW_ALIGNMENT};
use crate::resource::budget::{GpuMemoryBudget, ResourceHandle, ResourceKind};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct TargetKey {
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
}

/// Owned pooled GPU texture with pre-created view and budget handle.
pub struct PooledTexture {
    /// Underlying `wgpu::Texture`.
    pub texture: wgpu::Texture,
    /// Default 2D view covering the entire texture.
    pub view: wgpu::TextureView,
    /// Texture width in pixels.
    pub width: u32,
    /// Texture height in pixels.
    pub height: u32,
    /// Texture pixel format.
    pub format: wgpu::TextureFormat,
    /// Budget tracking handle.
    pub handle: ResourceHandle,
    last_used_frame: u64,
}

/// LRU pool of offscreen render targets preventing per-frame GPU texture churn and aliasing.
pub struct OffscreenTargetPool {
    idle: VecDeque<PooledTexture>,
    in_use: Vec<PooledTexture>,
    idle_bytes: usize,
    reuse_hits: u64,
    alloc_misses: u64,
}

impl Default for OffscreenTargetPool {
    fn default() -> Self {
        Self::new()
    }
}

impl OffscreenTargetPool {
    /// Creates an empty offscreen target pool.
    pub const fn new() -> Self {
        Self {
            idle: VecDeque::new(),
            in_use: Vec::new(),
            idle_bytes: 0,
            reuse_hits: 0,
            alloc_misses: 0,
        }
    }

    /// Acquires an `Rgba8Unorm` render target usable for rendering, sampling, and readback.
    ///
    /// Returns an index valid until [`Self::end_frame`] returns all targets to the idle pool.
    ///
    /// # Errors
    /// Returns [`GpuError::InvalidDimensions`] or [`GpuError::LimitExceeded`] when exceeding
    /// texture dimension, texture count, or memory budget ceilings.
    #[allow(clippy::missing_panics_doc)]
    pub fn acquire_target(
        &mut self,
        device: &wgpu::Device,
        budget: &mut GpuMemoryBudget,
        width: u32,
        height: u32,
        frame_id: u64,
        label: &'static str,
    ) -> Result<usize, GpuError> {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let logical_bytes = budget.limits().check_texture_dimensions(width, height, 4)?;
        let padded_row = align_up_u32(width.saturating_mul(4), COPY_BYTES_PER_ROW_ALIGNMENT)
            .unwrap_or(width.saturating_mul(4));
        let est_bytes = (padded_row as usize)
            .saturating_mul(height as usize)
            .max(logical_bytes);
        let key = TargetKey {
            width,
            height,
            format,
        };

        if let Some(pos) = self.idle.iter().position(|t| {
            TargetKey {
                width: t.width,
                height: t.height,
                format: t.format,
            } == key
        }) {
            let mut tex = self.idle.remove(pos).expect("valid idle texture index");
            self.idle_bytes = self.idle_bytes.saturating_sub(tex.handle.bytes);
            tex.last_used_frame = frame_id;
            self.reuse_hits += 1;
            let idx = self.in_use.len();
            self.in_use.push(tex);
            return Ok(idx);
        }

        let handle = if let Ok(h) = budget.allocate(ResourceKind::Texture, logical_bytes, est_bytes)
        {
            h
        } else {
            self.evict_idle(budget, logical_bytes);
            budget.allocate(ResourceKind::Texture, logical_bytes, est_bytes)?
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.alloc_misses += 1;
        let idx = self.in_use.len();
        self.in_use.push(PooledTexture {
            texture,
            view,
            width,
            height,
            format,
            handle,
            last_used_frame: frame_id,
        });
        Ok(idx)
    }

    /// Borrows an in-use texture acquired during the active frame.
    pub fn get_in_use(&self, idx: usize) -> &PooledTexture {
        &self.in_use[idx]
    }

    /// Returns all active-frame targets to the idle pool and trims above `max_resource_cache_bytes`.
    pub fn end_frame(&mut self, budget: &mut GpuMemoryBudget) {
        while let Some(tex) = self.in_use.pop() {
            self.idle_bytes = self.idle_bytes.saturating_add(tex.handle.bytes);
            self.idle.push_back(tex);
        }
        let cache_cap = budget.limits().max_resource_cache_bytes;
        while self.idle_bytes > cache_cap {
            let Some(evicted) = self.idle.pop_front() else {
                break;
            };
            self.idle_bytes = self.idle_bytes.saturating_sub(evicted.handle.bytes);
            budget.release(evicted.handle);
            budget.record_eviction();
        }
    }

    /// Evicts oldest idle textures until at least `target_bytes` are released or pool empties.
    pub fn evict_idle(&mut self, budget: &mut GpuMemoryBudget, target_bytes: usize) {
        let mut freed = 0_usize;
        while freed < target_bytes {
            let Some(evicted) = self.idle.pop_front() else {
                break;
            };
            freed = freed.saturating_add(evicted.handle.bytes);
            self.idle_bytes = self.idle_bytes.saturating_sub(evicted.handle.bytes);
            budget.release(evicted.handle);
            budget.record_eviction();
        }
    }

    /// Drops all cached and in-use textures (used during device-loss recovery).
    pub fn clear(&mut self, budget: &mut GpuMemoryBudget) {
        for t in self.in_use.drain(..) {
            budget.release(t.handle);
        }
        while let Some(t) = self.idle.pop_front() {
            budget.release(t.handle);
        }
        self.idle_bytes = 0;
    }

    /// Returns `(reuse_hits, alloc_misses)`.
    pub const fn stats(&self) -> (u64, u64) {
        (self.reuse_hits, self.alloc_misses)
    }

    /// Total idle bytes retained inside the pool.
    pub const fn idle_bytes(&self) -> usize {
        self.idle_bytes
    }
}
