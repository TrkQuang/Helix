//! Defensive resource ceilings for `helix-gpu`.

use helix_core::HelixError;

use crate::error::GpuError;

/// WebGPU / `wgpu` row-alignment requirement in bytes for texture-buffer copies.
pub const COPY_BYTES_PER_ROW_ALIGNMENT: u32 = 256;

/// Configurable resource and safety ceilings guarding GPU memory, draw calls, and readback.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct GpuLimits {
    /// Maximum width or height for any GPU texture (further clamped by device limit).
    pub max_texture_dimension: u32,
    /// Maximum number of live tracked GPU textures (targets + atlas).
    pub max_texture_count: usize,
    /// Maximum tracked GPU memory budget across live buffers and textures (bytes).
    pub max_gpu_memory_bytes: usize,
    /// Maximum size of a single GPU buffer allocation (bytes).
    pub max_buffer_bytes: usize,
    /// Maximum bytes uploaded to the GPU within a single frame.
    pub max_upload_bytes: usize,
    /// Maximum CPU-visible staging buffer bytes held at one time.
    pub max_staging_bytes: usize,
    /// Maximum render passes recorded within a single frame.
    pub max_render_passes: usize,
    /// Maximum draw calls recorded within a single frame.
    pub max_draw_calls: usize,
    /// Maximum concurrent/total compositing layers permitted in a single frame.
    pub max_layers: usize,
    /// Maximum bytes permitted for a single texture-to-CPU readback buffer.
    pub max_readback_bytes: usize,
    /// Maximum bytes retained in idle pooled resource caches (buffers + offscreen targets).
    pub max_resource_cache_bytes: usize,
    /// Maximum nesting depth of clip stack entries.
    pub max_clip_depth: usize,
    /// Maximum nesting depth of transform stack entries.
    pub max_transform_depth: usize,
}

impl Default for GpuLimits {
    fn default() -> Self {
        Self {
            max_texture_dimension: 4_096,
            max_texture_count: 256,
            max_gpu_memory_bytes: 128 * 1024 * 1024,
            max_buffer_bytes: 32 * 1024 * 1024,
            max_upload_bytes: 32 * 1024 * 1024,
            max_staging_bytes: 32 * 1024 * 1024,
            max_render_passes: 256,
            max_draw_calls: 10_000,
            max_layers: 32,
            max_readback_bytes: 64 * 1024 * 1024,
            max_resource_cache_bytes: 64 * 1024 * 1024,
            max_clip_depth: 64,
            max_transform_depth: 64,
        }
    }
}

impl GpuLimits {
    /// Validates texture dimensions and returns `width * height * bytes_per_pixel` safely.
    ///
    /// # Errors
    /// Returns [`GpuError::InvalidDimensions`] when width or height is zero, or
    /// [`GpuError::LimitExceeded`] when exceeding dimension/memory limits or overflowing.
    pub fn check_texture_dimensions(
        self,
        width: u32,
        height: u32,
        bytes_per_pixel: usize,
    ) -> Result<usize, GpuError> {
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidDimensions { width, height });
        }
        if width > self.max_texture_dimension {
            return Err(limit_err(
                "gpu_texture_width",
                width as usize,
                self.max_texture_dimension as usize,
            ));
        }
        if height > self.max_texture_dimension {
            return Err(limit_err(
                "gpu_texture_height",
                height as usize,
                self.max_texture_dimension as usize,
            ));
        }
        let pixels = (width as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| limit_err("gpu_texture_pixels", usize::MAX, usize::MAX - 1))?;
        let bytes = pixels
            .checked_mul(bytes_per_pixel)
            .ok_or_else(|| limit_err("gpu_texture_bytes", usize::MAX, self.max_gpu_memory_bytes))?;
        self.check_gpu_memory_bytes(bytes)?;
        Ok(bytes)
    }

    /// Computes 256-byte aligned `(bytes_per_row, total_staging_bytes)` for RGBA8 readback.
    ///
    /// # Errors
    /// Returns [`GpuError::InvalidDimensions`] on zero dimensions or
    /// [`GpuError::LimitExceeded`] if alignment overflows or exceeds `max_readback_bytes` /
    /// `max_staging_bytes`.
    pub fn check_readback_size(self, width: u32, height: u32) -> Result<(u32, usize), GpuError> {
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidDimensions { width, height });
        }
        let unpadded = width
            .checked_mul(4)
            .ok_or_else(|| limit_err("gpu_readback_bytes", usize::MAX, self.max_readback_bytes))?;
        let align = COPY_BYTES_PER_ROW_ALIGNMENT;
        let rem = unpadded % align;
        let padded = if rem == 0 {
            unpadded
        } else {
            unpadded.checked_add(align - rem).ok_or_else(|| {
                limit_err("gpu_readback_bytes", usize::MAX, self.max_readback_bytes)
            })?
        };
        let total = (padded as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| limit_err("gpu_readback_bytes", usize::MAX, self.max_readback_bytes))?;
        check_le("gpu_readback_bytes", total, self.max_readback_bytes)?;
        check_le("gpu_staging_bytes", total, self.max_staging_bytes)?;
        Ok((padded, total))
    }

    /// Validates `count <= max_texture_count`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_texture_count(self, count: usize) -> Result<(), GpuError> {
        check_le("gpu_texture_count", count, self.max_texture_count)
    }

    /// Validates `bytes <= max_gpu_memory_bytes`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_gpu_memory_bytes(self, bytes: usize) -> Result<(), GpuError> {
        check_le("gpu_memory_bytes", bytes, self.max_gpu_memory_bytes)
    }

    /// Validates `bytes <= max_buffer_bytes`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_buffer_bytes(self, bytes: usize) -> Result<(), GpuError> {
        check_le("gpu_buffer_bytes", bytes, self.max_buffer_bytes)
    }

    /// Validates `bytes <= max_upload_bytes`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_upload_bytes(self, bytes: usize) -> Result<(), GpuError> {
        check_le("gpu_upload_bytes", bytes, self.max_upload_bytes)
    }

    /// Validates `bytes <= max_staging_bytes`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_staging_bytes(self, bytes: usize) -> Result<(), GpuError> {
        check_le("gpu_staging_bytes", bytes, self.max_staging_bytes)
    }

    /// Validates `passes <= max_render_passes`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_render_passes(self, passes: usize) -> Result<(), GpuError> {
        check_le("gpu_render_passes", passes, self.max_render_passes)
    }

    /// Validates `calls <= max_draw_calls`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_draw_calls(self, calls: usize) -> Result<(), GpuError> {
        check_le("gpu_draw_calls", calls, self.max_draw_calls)
    }

    /// Validates `layers <= max_layers`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_layers(self, layers: usize) -> Result<(), GpuError> {
        check_le("gpu_layers", layers, self.max_layers)
    }

    /// Validates `bytes <= max_resource_cache_bytes`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_resource_cache_bytes(self, bytes: usize) -> Result<(), GpuError> {
        check_le(
            "gpu_resource_cache_bytes",
            bytes,
            self.max_resource_cache_bytes,
        )
    }

    /// Validates `depth <= max_clip_depth`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_clip_depth(self, depth: usize) -> Result<(), GpuError> {
        check_le("gpu_clip_depth", depth, self.max_clip_depth)
    }

    /// Validates `depth <= max_transform_depth`.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] when exceeded.
    pub fn check_transform_depth(self, depth: usize) -> Result<(), GpuError> {
        check_le("gpu_transform_depth", depth, self.max_transform_depth)
    }

    /// Clamps `max_texture_dimension` to `device_max` so allocations never exceed hardware.
    #[must_use]
    pub const fn clamped_to_device(mut self, device_max_texture_dim: u32) -> Self {
        if device_max_texture_dim > 0 && device_max_texture_dim < self.max_texture_dimension {
            self.max_texture_dimension = device_max_texture_dim;
        }
        self
    }
}

/// Aligns `size` up to the nearest multiple of `alignment` (power of two).
pub const fn align_up_u32(size: u32, alignment: u32) -> Option<u32> {
    if alignment == 0 {
        return Some(size);
    }
    let rem = size % alignment;
    if rem == 0 {
        Some(size)
    } else {
        size.checked_add(alignment - rem)
    }
}

/// Aligns `size` up to the nearest multiple of `alignment`.
pub const fn align_up_usize(size: usize, alignment: usize) -> Option<usize> {
    if alignment == 0 {
        return Some(size);
    }
    let rem = size % alignment;
    if rem == 0 {
        Some(size)
    } else {
        size.checked_add(alignment - rem)
    }
}

fn check_le(resource: &'static str, actual: usize, limit: usize) -> Result<(), GpuError> {
    if actual > limit {
        Err(limit_err(resource, actual, limit))
    } else {
        Ok(())
    }
}

const fn limit_err(resource: &'static str, actual: usize, limit: usize) -> GpuError {
    GpuError::LimitExceeded(HelixError::LimitExceeded {
        resource,
        actual,
        limit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_dimension_and_overflow_checks() {
        let lim = GpuLimits::default();
        assert_eq!(lim.check_texture_dimensions(64, 64, 4).unwrap(), 16_384);
        assert!(matches!(
            lim.check_texture_dimensions(0, 64, 4),
            Err(GpuError::InvalidDimensions {
                width: 0,
                height: 64
            })
        ));
        assert!(matches!(
            lim.check_texture_dimensions(u32::MAX, u32::MAX, 4),
            Err(GpuError::LimitExceeded(HelixError::LimitExceeded {
                resource: "gpu_texture_width",
                ..
            }))
        ));
    }

    #[test]
    fn readback_alignment_rounds_to_256_bytes() {
        let lim = GpuLimits::default();
        let (bpr, total) = lim.check_readback_size(10, 5).unwrap();
        assert_eq!(bpr, 256);
        assert_eq!(total, 1280);

        let (bpr2, total2) = lim.check_readback_size(64, 4).unwrap();
        assert_eq!(bpr2, 256);
        assert_eq!(total2, 1024);

        let (bpr3, total3) = lim.check_readback_size(65, 2).unwrap();
        assert_eq!(bpr3, 512);
        assert_eq!(total3, 1024);
    }

    #[test]
    fn boundary_equality_allowed_and_plus_one_rejected() {
        let lim = GpuLimits {
            max_draw_calls: 5,
            max_layers: 2,
            max_render_passes: 3,
            max_texture_count: 4,
            max_buffer_bytes: 100,
            max_upload_bytes: 200,
            max_staging_bytes: 300,
            max_readback_bytes: 300,
            max_resource_cache_bytes: 400,
            max_clip_depth: 6,
            max_transform_depth: 7,
            ..GpuLimits::default()
        };
        assert!(lim.check_draw_calls(5).is_ok());
        assert!(lim.check_draw_calls(6).is_err());
        assert!(lim.check_layers(2).is_ok());
        assert!(lim.check_layers(3).is_err());
        assert!(lim.check_render_passes(3).is_ok());
        assert!(lim.check_render_passes(4).is_err());
        assert!(lim.check_texture_count(4).is_ok());
        assert!(lim.check_texture_count(5).is_err());
        assert!(lim.check_buffer_bytes(100).is_ok());
        assert!(lim.check_buffer_bytes(101).is_err());
        assert!(lim.check_upload_bytes(200).is_ok());
        assert!(lim.check_upload_bytes(201).is_err());
        assert!(lim.check_staging_bytes(300).is_ok());
        assert!(lim.check_staging_bytes(301).is_err());
        assert!(lim.check_resource_cache_bytes(400).is_ok());
        assert!(lim.check_resource_cache_bytes(401).is_err());
        assert!(lim.check_clip_depth(6).is_ok());
        assert!(lim.check_clip_depth(7).is_err());
        assert!(lim.check_transform_depth(7).is_ok());
        assert!(lim.check_transform_depth(8).is_err());
    }
}
