# Helix GPU Acceleration & Compositing Architecture (`helix-gpu`)

## 1. End-to-End Rendering Pipeline

```mermaid
flowchart LR
    Html["HTML / CSS"] --> Dom["helix-dom / helix-style"]
    Dom --> Layout["helix-layout<br/>(BoxTree + FragmentTree)"]
    Layout --> DL["helix-paint::DisplayList<br/>(Immutable, Backend-Agnostic)"]
    DL --> Choice{"PaintBackendEngine<br/>(cpu | gpu | auto)"}
    Choice -->|"cpu / fallback"| Cpu["helix-paint::SoftwareRasterizer<br/>(CPU RGBA8 PixelBuffer)"]
    Choice -->|"gpu"| Gpu["helix-gpu::GpuRenderer<br/>(wgpu 31)"]
    subgraph GpuSub["helix-gpu Internals"]
        Dev["Adapter Discovery &<br/>Device/Queue + Recovery"]
        Res["Resource Manager<br/>(Budget, BufferPool,<br/>OffscreenTargetPool, PipelineCache)"]
        Atlas["R8Unorm GlyphAtlas<br/>(Content-Hashed Shelf Packer)"]
        Comp["Batch Compiler &<br/>Compositor (Scissor +<br/>32-Slot Rounded Clip Table)"]
        Pipe["4 WGSL Render Pipelines<br/>(rect, border, glyph, layer)"]
        RB["Aligned Async Readback<br/>& Un-premultiply"]
        Dev --> Res --> Comp --> Pipe --> RB
        Atlas --> Pipe
    end
    Gpu --> GpuSub
    Cpu --> Png["png_codec / Output"]
    RB --> Png
```

## 2. Crate Dependency Boundaries

```text
helix-core
 ├── helix-css
 ├── helix-paint (depends on core, css, layout, style, parley, swash, png)
 └── helix-gpu   (depends STRICTLY on core, css, paint, wgpu)
                  └─ dev-dependencies only: dom, layout, style
```

- **Zero DOM coupling**: `helix-gpu` never imports `helix-dom`, `helix-html`, or `helix-events`.
- **Zero `wgpu` leakage**: No other engine crate (`helix-core`, `helix-html`, `helix-dom`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`) depends on `wgpu`.
- **Independent CPU backend**: `SoftwareRasterizer` compiles and runs with zero dependency on `helix-gpu` or `wgpu`.

## 3. Module Layout (`crates/helix-gpu/src/`)

| Module | Responsibility |
| --- | --- |
| `error.rs` | `GpuError` (limits, no adapter, device loss, OOM, validation, invalid dims, readback, surface, paint error). |
| `limits.rs` | `GpuLimits` (13 defensive ceilings + checked 256-B aligned readback math). |
| `diagnostics.rs` | `GpuDiagnostics` wrapping `helix_core::DiagnosticSink` (`Subsystem::Gpu`). |
| `sync.rs` | Pure-`std` zero-`unsafe` `block_on` via `std::task::Wake` + `thread::park`. |
| `adapter.rs` | Adapter enumeration, capability inspection, and pure scoring policy (`Auto`, `HighPerformance`, `LowPower`, `SoftwareFallback`). |
| `device.rs` | `GpuContext`, device/queue creation, timestamp query probing, lost/uncaptured-error callbacks, `recover()`. |
| `surface.rs` | Optional headless-safe `wgpu::Surface` configuration/resize/error recovery contract (no `winit` dependency). |
| `resource/` | `GpuMemoryBudget` & accounting, `BufferPool` (power-of-two LRU), `OffscreenTargetPool` (LRU `Rgba8Unorm`), `PipelineCache` (hit/miss metrics). |
| `texture/glyph_atlas.rs` | Content-hashed `R8Unorm` shelf-packed glyph atlas with 1-px gutters and safe batch-flush reset. |
| `upload.rs` | Explicit little-endian `ByteWriter` (no `unsafe`/`bytemuck`), unit quad geometry, `ViewportUniform`, 32-slot `RoundedClipTableUniform`. |
| `shaders/` | `rect.wgsl`, `border.wgsl`, `glyph.wgsl`, `layer.wgsl`. |
| `pipeline/` | Bind group layouts and render pipeline constructors for the 4 GPU pipelines. |
| `compositor/` | `DisplayList` → batched GPU draw list compiler separating `StackingContext` from `CompositingLayer`, scissor-first clipping, transform stack. |
| `readback.rs` | 256-B aligned `copy_texture_to_buffer` readback, async map + poll, un-premultiply to straight-alpha `PixelBuffer`. |
| `renderer.rs` | `GpuRenderer` orchestrating frame lifecycle, error scopes, stats, resource release, and optional timestamp queries. |
| `fallback.rs` | `RenderBackendChoice`, `ActiveBackend`, `PaintBackendEngine` (CPU never touches `wgpu`; GPU never silently falls back; Auto falls back cleanly). |

## 4. Key Architectural Properties

1. **Real GPU Rasterization (Zero CPU-Bitmap Cheat)**: Every rectangle, rounded rectangle, 9-style mitered CSS border, glyph quad, and compositing layer is genuinely rasterized by WGSL shaders on the GPU.
2. **Instanced Batching**: Consecutive compatible primitives sharing `(target_layer, scissor_rect, rounded_clip_range)` coalesce into a single instanced draw call.
3. **Storage Buffer for Borders**: `BorderInstance` (192 bytes) uses a read-only storage buffer indexed by `@builtin(instance_index)` to stay well below WebGPU's 16-vertex-attribute limit on all backends.
4. **Scissor-First Clipping**: Rectangular `PushClip`/`PopClip` updates hardware `set_scissor_rect` with zero offscreen allocations; rounded clips add entries to a 32-slot uniform table evaluated inside fragment shaders.
5. **Stacking Context ≠ Compositing Layer**: Only `BeginLayer`/`EndLayer` (e.g., group `opacity < 1.0`) allocate pooled offscreen `Rgba8Unorm` textures.
6. **Device-Loss & OOM Safety**: Uncaptured error and device-lost callbacks record diagnostics instead of panicking; error scopes convert GPU OOM/validation errors into typed `GpuError` values.
