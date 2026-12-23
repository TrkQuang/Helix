//! Power-of-two bucketed GPU buffer pool with LRU eviction and frame lifecycle management.

use std::collections::VecDeque;

use crate::error::GpuError;
use crate::resource::budget::{GpuMemoryBudget, ResourceHandle, ResourceKind};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct BufferPoolKey {
    usage: wgpu::BufferUsages,
    bucket_size: usize,
}

/// Owned pooled `wgpu::Buffer` tracked by [`GpuMemoryBudget`].
pub struct PooledBuffer {
    /// Underlying `wgpu` buffer object.
    pub buffer: wgpu::Buffer,
    /// Resource budget handle.
    pub handle: ResourceHandle,
    usage: wgpu::BufferUsages,
    bucket_size: usize,
    last_used_frame: u64,
}

impl PooledBuffer {
    /// Returns the allocated bucket capacity in bytes.
    pub const fn capacity(&self) -> usize {
        self.bucket_size
    }
}

/// Reusable pool of GPU and CPU-staging buffers minimizing per-frame allocations.
pub struct BufferPool {
    idle: VecDeque<PooledBuffer>,
    in_use: Vec<PooledBuffer>,
    idle_bytes: usize,
    reuse_hits: u64,
    alloc_misses: u64,
}

impl Default for BufferPool {
    fn default() -> Self {
        Self::new()
    }
}

impl BufferPool {
    /// Creates an empty buffer pool.
    pub const fn new() -> Self {
        Self {
            idle: VecDeque::new(),
            in_use: Vec::new(),
            idle_bytes: 0,
            reuse_hits: 0,
            alloc_misses: 0,
        }
    }

    /// Rounds `min_size` up to a power-of-two bucket (`>= 256` bytes, 4-byte aligned).
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] if rounding overflows `usize`.
    pub fn bucket_size(min_size: usize) -> Result<usize, GpuError> {
        let clamped = min_size.max(256);
        clamped
            .checked_next_power_of_two()
            .ok_or(GpuError::LimitExceeded(
                helix_core::HelixError::LimitExceeded {
                    resource: "gpu_buffer_bytes",
                    actual: clamped,
                    limit: isize::MAX as usize,
                },
            ))
    }

    /// Acquires a buffer matching `usage` and at least `min_size` bytes for the current frame.
    ///
    /// Returns an immutable index usable with [`Self::get_in_use`] until [`Self::end_frame`]
    /// returns all frame buffers to the idle pool.
    ///
    /// # Errors
    /// Returns [`GpuError::LimitExceeded`] if budget ceilings prevent allocation even after eviction.
    #[allow(clippy::missing_panics_doc)]
    pub fn acquire(
        &mut self,
        device: &wgpu::Device,
        budget: &mut GpuMemoryBudget,
        usage: wgpu::BufferUsages,
        min_size: usize,
        frame_id: u64,
        label: &'static str,
    ) -> Result<usize, GpuError> {
        let size = Self::bucket_size(min_size)?;
        budget.limits().check_buffer_bytes(size)?;
        let key = BufferPoolKey {
            usage,
            bucket_size: size,
        };

        if let Some(pos) = self.idle.iter().position(|b| {
            BufferPoolKey {
                usage: b.usage,
                bucket_size: b.bucket_size,
            } == key
        }) {
            let mut buf = self.idle.remove(pos).expect("valid idle buffer index");
            self.idle_bytes = self.idle_bytes.saturating_sub(buf.bucket_size);
            buf.last_used_frame = frame_id;
            self.reuse_hits += 1;
            let idx = self.in_use.len();
            self.in_use.push(buf);
            return Ok(idx);
        }

        let is_staging = usage.contains(wgpu::BufferUsages::MAP_READ)
            || usage.contains(wgpu::BufferUsages::MAP_WRITE);
        let kind = if is_staging {
            ResourceKind::StagingBuffer
        } else {
            ResourceKind::Buffer
        };

        // Try evicting idle buffers before failing on memory pressure.
        let handle = if let Ok(h) = budget.allocate(kind, size, size) {
            h
        } else {
            self.evict_idle(budget, size);
            budget.allocate(kind, size, size)?
        };

        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size as u64,
            usage,
            mapped_at_creation: false,
        });
        self.alloc_misses += 1;
        let idx = self.in_use.len();
        self.in_use.push(PooledBuffer {
            buffer,
            handle,
            usage,
            bucket_size: size,
            last_used_frame: frame_id,
        });
        Ok(idx)
    }

    /// Returns a reference to an in-use buffer acquired during the current frame.
    pub fn get_in_use(&self, idx: usize) -> &PooledBuffer {
        &self.in_use[idx]
    }

    /// Returns all buffers used in the finished frame to the idle pool and enforces cache ceiling.
    pub fn end_frame(&mut self, budget: &mut GpuMemoryBudget) {
        while let Some(buf) = self.in_use.pop() {
            self.idle_bytes = self.idle_bytes.saturating_add(buf.bucket_size);
            self.idle.push_back(buf);
        }
        let cache_cap = budget.limits().max_resource_cache_bytes;
        while self.idle_bytes > cache_cap {
            let Some(evicted) = self.idle.pop_front() else {
                break;
            };
            self.idle_bytes = self.idle_bytes.saturating_sub(evicted.bucket_size);
            budget.release(evicted.handle);
            budget.record_eviction();
        }
    }

    /// Evicts oldest idle buffers until at least `target_bytes` have been freed or pool is empty.
    pub fn evict_idle(&mut self, budget: &mut GpuMemoryBudget, target_bytes: usize) {
        let mut freed = 0_usize;
        while freed < target_bytes {
            let Some(evicted) = self.idle.pop_front() else {
                break;
            };
            freed = freed.saturating_add(evicted.bucket_size);
            self.idle_bytes = self.idle_bytes.saturating_sub(evicted.bucket_size);
            budget.release(evicted.handle);
            budget.record_eviction();
        }
    }

    /// Drops every pooled and in-use buffer and releases budget accounting (used on device loss).
    pub fn clear(&mut self, budget: &mut GpuMemoryBudget) {
        for b in self.in_use.drain(..) {
            budget.release(b.handle);
        }
        while let Some(b) = self.idle.pop_front() {
            budget.release(b.handle);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_size_rounds_to_power_of_two_with_256_floor() {
        assert_eq!(BufferPool::bucket_size(0).unwrap(), 256);
        assert_eq!(BufferPool::bucket_size(120).unwrap(), 256);
        assert_eq!(BufferPool::bucket_size(256).unwrap(), 256);
        assert_eq!(BufferPool::bucket_size(257).unwrap(), 512);
        assert_eq!(BufferPool::bucket_size(1025).unwrap(), 2048);
    }
}
