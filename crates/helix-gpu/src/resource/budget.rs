//! Explicit GPU memory budget and honest allocation tracking.
//!
//! Distinguishes exact tracked allocations created through `helix-gpu`, aligned
//! estimates, CPU staging memory, and optional driver-reported memory (`None` when
//! the backend API does not expose physical VRAM usage).

use helix_core::HelixError;

use crate::error::GpuError;
use crate::limits::GpuLimits;

/// Monotonically unique identifier for a tracked GPU resource.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResourceId(pub u64);

/// Category of a tracked GPU resource allocation.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    /// GPU buffer (vertex, index, instance, uniform, storage).
    Buffer,
    /// CPU-visible staging buffer (`MAP_READ` / `MAP_WRITE`).
    StagingBuffer,
    /// Render target or sampled texture.
    Texture,
    /// Glyph atlas texture.
    GlyphAtlas,
}

/// Lightweight handle describing an owned tracked resource.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ResourceHandle {
    /// Unique identifier assigned by [`GpuMemoryBudget`].
    pub id: ResourceId,
    /// Allocation category.
    pub kind: ResourceKind,
    /// Logical tracked byte size.
    pub bytes: usize,
    /// Aligned/estimated backend byte size.
    pub estimated_bytes: usize,
}

/// Honest snapshot of GPU resource allocations and memory estimates.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuMemoryAccounting {
    /// Exact sum of logical byte sizes of live GPU textures and buffers managed by `helix-gpu`.
    pub tracked_gpu_allocations_bytes: usize,
    /// Conservative aligned estimate including row padding / allocator granularity.
    pub estimated_gpu_memory_bytes: usize,
    /// Live CPU-visible staging buffer bytes held for readback/upload.
    pub staging_cpu_bytes: usize,
    /// Driver-reported physical VRAM usage if exposed by the backend (`None` on standard WebGPU).
    pub driver_reported_memory_bytes: Option<u64>,
    /// High-water mark of `tracked_gpu_allocations_bytes`.
    pub peak_tracked_gpu_bytes: usize,
    /// High-water mark of `staging_cpu_bytes`.
    pub peak_staging_bytes: usize,
    /// Number of live tracked textures (offscreen targets + atlas).
    pub live_textures: usize,
    /// Number of live tracked GPU buffers (excluding staging).
    pub live_buffers: usize,
    /// Number of live tracked staging buffers.
    pub live_staging_buffers: usize,
    /// Total number of cached resources evicted to stay within budget.
    pub evictions: usize,
}

/// Enforces [`GpuLimits`] and tracks live GPU/staging allocations with zero underflow.
#[derive(Debug)]
pub struct GpuMemoryBudget {
    next_id: u64,
    limits: GpuLimits,
    accounting: GpuMemoryAccounting,
}

impl GpuMemoryBudget {
    /// Creates a budget enforcing `limits`.
    pub fn new(limits: GpuLimits) -> Self {
        Self {
            next_id: 1,
            limits,
            accounting: GpuMemoryAccounting::default(),
        }
    }

    /// Returns the configured limits.
    pub const fn limits(&self) -> GpuLimits {
        self.limits
    }

    /// Updates effective limits (e.g. after clamping to device capabilities).
    pub fn set_limits(&mut self, limits: GpuLimits) {
        self.limits = limits;
    }

    /// Returns the current accounting snapshot.
    pub const fn accounting(&self) -> GpuMemoryAccounting {
        self.accounting
    }

    /// Reserves a tracked allocation if it fits within configured budgets.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] without mutating counters if any limit would be breached.
    pub fn allocate(
        &mut self,
        kind: ResourceKind,
        bytes: usize,
        estimated_bytes: usize,
    ) -> Result<ResourceHandle, GpuError> {
        let est = estimated_bytes.max(bytes);
        match kind {
            ResourceKind::StagingBuffer => {
                self.limits.check_buffer_bytes(bytes)?;
                let next_staging = self.accounting.staging_cpu_bytes.checked_add(bytes).ok_or(
                    GpuError::LimitExceeded(HelixError::LimitExceeded {
                        resource: "gpu_staging_bytes",
                        actual: usize::MAX,
                        limit: self.limits.max_staging_bytes,
                    }),
                )?;
                self.limits.check_staging_bytes(next_staging)?;
                self.accounting.staging_cpu_bytes = next_staging;
                self.accounting.peak_staging_bytes =
                    self.accounting.peak_staging_bytes.max(next_staging);
                self.accounting.live_staging_buffers += 1;
            }
            ResourceKind::Buffer => {
                self.limits.check_buffer_bytes(bytes)?;
                self.check_and_add_gpu(bytes, est)?;
                self.accounting.live_buffers += 1;
            }
            ResourceKind::Texture | ResourceKind::GlyphAtlas => {
                self.limits
                    .check_texture_count(self.accounting.live_textures.saturating_add(1))?;
                self.check_and_add_gpu(bytes, est)?;
                self.accounting.live_textures += 1;
            }
        }
        let id = ResourceId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1);
        Ok(ResourceHandle {
            id,
            kind,
            bytes,
            estimated_bytes: est,
        })
    }

    /// Releases a previously allocated handle (saturating to zero on defensive calls).
    pub fn release(&mut self, handle: ResourceHandle) {
        match handle.kind {
            ResourceKind::StagingBuffer => {
                self.accounting.staging_cpu_bytes = self
                    .accounting
                    .staging_cpu_bytes
                    .saturating_sub(handle.bytes);
                self.accounting.live_staging_buffers =
                    self.accounting.live_staging_buffers.saturating_sub(1);
            }
            ResourceKind::Buffer => {
                self.accounting.tracked_gpu_allocations_bytes = self
                    .accounting
                    .tracked_gpu_allocations_bytes
                    .saturating_sub(handle.bytes);
                self.accounting.estimated_gpu_memory_bytes = self
                    .accounting
                    .estimated_gpu_memory_bytes
                    .saturating_sub(handle.estimated_bytes);
                self.accounting.live_buffers = self.accounting.live_buffers.saturating_sub(1);
            }
            ResourceKind::Texture | ResourceKind::GlyphAtlas => {
                self.accounting.tracked_gpu_allocations_bytes = self
                    .accounting
                    .tracked_gpu_allocations_bytes
                    .saturating_sub(handle.bytes);
                self.accounting.estimated_gpu_memory_bytes = self
                    .accounting
                    .estimated_gpu_memory_bytes
                    .saturating_sub(handle.estimated_bytes);
                self.accounting.live_textures = self.accounting.live_textures.saturating_sub(1);
            }
        }
    }

    /// Records a cache eviction event.
    pub fn record_eviction(&mut self) {
        self.accounting.evictions = self.accounting.evictions.saturating_add(1);
    }

    /// Resets all live counters after device loss clears all pools.
    pub fn reset_live(&mut self) {
        self.accounting.tracked_gpu_allocations_bytes = 0;
        self.accounting.estimated_gpu_memory_bytes = 0;
        self.accounting.staging_cpu_bytes = 0;
        self.accounting.live_textures = 0;
        self.accounting.live_buffers = 0;
        self.accounting.live_staging_buffers = 0;
    }

    fn check_and_add_gpu(&mut self, bytes: usize, est: usize) -> Result<(), GpuError> {
        let next_tracked = self
            .accounting
            .tracked_gpu_allocations_bytes
            .checked_add(bytes)
            .ok_or(GpuError::LimitExceeded(HelixError::LimitExceeded {
                resource: "gpu_memory_bytes",
                actual: usize::MAX,
                limit: self.limits.max_gpu_memory_bytes,
            }))?;
        self.limits.check_gpu_memory_bytes(next_tracked)?;
        self.accounting.tracked_gpu_allocations_bytes = next_tracked;
        self.accounting.estimated_gpu_memory_bytes = self
            .accounting
            .estimated_gpu_memory_bytes
            .saturating_add(est);
        self.accounting.peak_tracked_gpu_bytes =
            self.accounting.peak_tracked_gpu_bytes.max(next_tracked);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_tracks_alloc_release_peak_and_rejects_overflow() {
        let limits = GpuLimits {
            max_gpu_memory_bytes: 1024,
            max_buffer_bytes: 600,
            max_texture_count: 1,
            max_staging_bytes: 512,
            ..GpuLimits::default()
        };
        let mut budget = GpuMemoryBudget::new(limits);
        let h1 = budget.allocate(ResourceKind::Texture, 512, 512).unwrap();
        assert!(budget.allocate(ResourceKind::Texture, 64, 64).is_err());
        let h2 = budget.allocate(ResourceKind::Buffer, 512, 512).unwrap();
        assert!(budget.allocate(ResourceKind::Buffer, 1, 1).is_err());
        let s1 = budget
            .allocate(ResourceKind::StagingBuffer, 256, 256)
            .unwrap();
        assert!(budget
            .allocate(ResourceKind::StagingBuffer, 257, 257)
            .is_err());

        let snap = budget.accounting();
        assert_eq!(snap.tracked_gpu_allocations_bytes, 1024);
        assert_eq!(snap.peak_tracked_gpu_bytes, 1024);
        assert_eq!(snap.staging_cpu_bytes, 256);
        assert_eq!(snap.live_textures, 1);
        assert_eq!(snap.live_buffers, 1);
        assert_eq!(snap.driver_reported_memory_bytes, None);

        budget.release(h1);
        budget.release(h2);
        budget.release(s1);
        let after = budget.accounting();
        assert_eq!(after.tracked_gpu_allocations_bytes, 0);
        assert_eq!(after.staging_cpu_bytes, 0);
        assert_eq!(after.peak_tracked_gpu_bytes, 1024);
    }
}
