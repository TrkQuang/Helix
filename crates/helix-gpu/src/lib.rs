//! Hardware-accelerated `wgpu` rendering backend, GPU resource management, glyph atlas,
//! and compositing pipeline for Helix Engine (Phase 7).
//!
//! Strictly consumes backend-agnostic [`helix_paint::DisplayList`] inputs with zero DOM
//! dependency and enforces `#![forbid(unsafe_code)]`.

#![forbid(unsafe_code)]

pub mod adapter;
pub mod compositor;
pub mod device;
pub mod diagnostics;
pub mod error;
pub mod fallback;
pub mod limits;
pub mod pipeline;
pub mod readback;
pub mod renderer;
pub mod resource;
pub mod surface;
mod sync;
pub mod texture;
pub mod upload;

pub use adapter::{
    enumerate_adapters, select_adapter_index, AdapterCapabilities, AdapterInfoSummary,
    AdapterPreference, BackendPreference, GpuBackendKind, GpuDeviceType,
};
pub use compositor::{compile_display_list, CompiledFrame, DrawOp, LayerPass, ScissorRect};
pub use device::{GpuContext, GpuContextConfig};
pub use diagnostics::GpuDiagnostics;
pub use error::GpuError;
pub use fallback::{ActiveBackend, BackendRenderOutput, PaintBackendEngine, RenderBackendChoice};
pub use limits::{align_up_u32, align_up_usize, GpuLimits, COPY_BYTES_PER_ROW_ALIGNMENT};
pub use readback::{depad_and_unpremultiply, readback_texture_to_pixel_buffer, ReadbackMetrics};
pub use renderer::{GpuFrameStats, GpuRenderOutput, GpuRenderer};
pub use resource::{
    BufferPool, GpuMemoryAccounting, GpuMemoryBudget, OffscreenTargetPool, PipelineCache,
    PipelineKind, PooledBuffer, PooledTexture, ResourceHandle, ResourceId, ResourceKind,
};
pub use surface::{
    choose_surface_format, configure_wgpu_surface, handle_surface_result, GpuPresentOutput,
    PresentModePreference, PresentStatus, SurfaceConfig, SurfaceManager, SurfaceState,
    SurfaceStats,
};
pub use texture::{AtlasRegion, GlyphAtlas, GlyphAtlasStats, ShelfPacker};
