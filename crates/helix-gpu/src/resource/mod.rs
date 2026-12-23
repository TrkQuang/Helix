//! GPU memory budget tracking, buffer pooling, offscreen target caching, and pipeline cache.

pub mod budget;
pub mod buffer_pool;
pub mod pipeline_cache;
pub mod texture_cache;

pub use budget::{GpuMemoryAccounting, GpuMemoryBudget, ResourceHandle, ResourceId, ResourceKind};
pub use buffer_pool::{BufferPool, PooledBuffer};
pub use pipeline_cache::{PipelineCache, PipelineKind};
pub use texture_cache::{OffscreenTargetPool, PooledTexture};
