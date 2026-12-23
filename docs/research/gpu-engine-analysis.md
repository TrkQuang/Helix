# GPU Engine Specification Audit & Analysis (Phase 7.0)

- **Access Date**: `2026-12-23`
- **Target Crate**: `crates/helix-gpu`
- **Safety Policy**: `#![forbid(unsafe_code)]`, zero regex, zero embedded browser engines, zero silent CPU fallback when `--backend gpu` is requested.

## 1. Audit of Phase 6 Paint Contracts (`helix-paint`)

Inspected baseline at commit `d0a1387` (`main`, with `feature/phase-6-paint` already merged):

- **`DisplayList`** (`crates/helix-paint/src/display_list/mod.rs`): Immutable, owned sequence of `DisplayItem { command: PaintCommand, bounds: Rect }` with `viewport: Size` and `stacking_context_count: usize`. Zero borrows into DOM/Layout.
- **`PaintCommand`** (`crates/helix-paint/src/display_list/command.rs`):
  - `SolidColor { color }`
  - `FillRect { rect, color }`
  - `FillRoundedRect { rect, radii, color }`
  - `StrokeRect { rect, width, color }`
  - `FillBorder { border_rect, padding_rect, spec }` (9 CSS border styles + elliptical/circular `BorderRadii`)
  - `DrawText(TextPaintRun)` (origin, baseline, bounds, text, color, font_size, font_weight, font_family)
  - `PushClip(ClipRegion)` / `PopClip` (rectangular or rounded padding-box clips)
  - `PushTransform(Transform2D)` / `PopTransform` (translate + scale 2D affine)
  - `BeginLayer { bounds, opacity }` / `EndLayer` (isolated offscreen compositing layers)
- **`TextShaper` & `ParleyTextShaper`** (`crates/helix-paint/src/text/`): Returns positioned `ShapedGlyphBitmap { x, y, width, height, alpha }` coverage masks (`0..=255`). Helix GPU reuses `TextShaper` directly without rewriting Parley/Swash.
- **`PixelBuffer`** (`crates/helix-paint/src/raster/pixel_buffer.rs`): Straight-alpha RGBA8 (`data.len() == width * height * 4`), bounded by `PaintLimits`.
- **`SoftwareRasterizer`** (`crates/helix-paint/src/raster/rasterizer.rs`): Deterministic Porter-Duff `source-over` straight-alpha CPU reference rasterizer. Retained untouched as the independent CPU backend and fallback.
- **`PaintLimits`** (`crates/helix-paint/src/limits.rs`): 10 defensive ceilings guarding dimensions, clip/transform/stacking depth, display items, temporary bytes, and raster ops.

## 2. `wgpu` Evaluation (Crates.io, `2026-12-23`)

| Property | Observed Value | Assessment |
| --- | --- | --- |
| **Version** | `wgpu = "31"` (`31.0.x`) | Current stable WebGPU-aligned release |
| **MSRV** | `1.87.0` | Compatible with host `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu`) |
| **License** | `MIT OR Apache-2.0` | Matches workspace license policy |
| **Windows Backends** | `dx12`, `vulkan` (enabled by default); `gles` | Host MinGW-W64 WinLibs provides `libd3d12.a`, `libdxgi.a`, `libd3dcompiler.a`; `C:\Windows\System32\{d3d12.dll, vulkan-1.dll}` both exist |
| **Cross-Platform** | Metal (macOS/iOS), Vulkan (Linux/Android/Win), DX12 (Win), GLES, WebGPU | Portable across target desktop & browser-wasm platforms |
| **Shading Language** | `wgsl` (default) via Naga | Zero external DXC/glslc compiler SDK required |
| **Host GPUs Discovered** | `AMD Radeon(TM) Graphics` (iGPU) & `NVIDIA GeForce GTX 1650` (dGPU, 4 GiB) | Dual-GPU test host enables real adapter selection verification |

## 3. CPU/GPU Synchronization, Upload, Pipeline & Readback Cost Analysis

Unlike CPU `SoftwareRasterizer` which writes directly into RAM:
1. **Cold-start overhead**: Instance creation, adapter enumeration (`enumerate_adapters`), device/queue request, and WGSL-to-DXIL/SPIR-V pipeline compilation typically cost tens to hundreds of milliseconds once per process. Caching compiled pipelines across frames amortizes this cost.
2. **Per-frame upload cost**: Vertex/instance/storage/uniform buffers and newly encountered glyph bitmaps must be uploaded to GPU memory via `queue.write_buffer` / `queue.write_texture`. Instanced batching minimizes API calls and state transitions.
3. **Headless readback cost**: Exporting a GPU texture to CPU RGBA8 requires a `COPY_DST | MAP_READ` staging buffer aligned to `wgpu::COPY_BYTES_PER_ROW_ALIGNMENT` (256 bytes), `copy_texture_to_buffer`, `queue.submit`, `map_async`, `device.poll(PollType::wait_indefinitely())`, row-depadding, and un-premultiplication. Readback forces a full CPU/GPU pipeline flush.
4. **Honest performance expectation**: For tiny pages or single cold-start frames with mandatory PNG readback, GPU end-to-end latency can legitimately be **slower** than CPU software rasterization. GPU acceleration primarily wins on steady-state multi-frame rendering, large surfaces (720p/1080p/1440p), dense rounded/bordered primitives, and direct swapchain presentation where readback is eliminated.

## 4. Premultiplied-Alpha Parity Proof (`GPU` vs `CPU`)

`SoftwareRasterizer` uses straight-alpha Porter-Duff `source-over` (`helix-paint::raster::blend::src_over_coverage`):
- Let `sa = (src.a / 255) * coverage`, `da = dst.a / 255`, `out_a = sa + da * (1 - sa)`.
- `out_rgb_straight = (src.rgb * sa + dst.rgb * da * (1 - sa)) / out_a`.

On GPU, `Rgba8Unorm` render targets store **premultiplied alpha** `(r * a, g * a, b * a, a)` with `BlendState::PREMULTIPLIED_ALPHA_BLENDING`:
- Fragment shader outputs `src_p = vec4(src.rgb * sa, sa)`.
- Fixed-function blender computes: `dst_p' = src_p + dst_p * (1 - sa)`.
  - Alpha channel: `out_a = sa + da * (1 - sa)` (algebraically identical).
  - Color channels: `out_p = src.rgb * sa + dst.rgb * da * (1 - sa)` (identical numerator!).
- On CPU readback (or layer un-premultiply), straight color is recovered via `c = round(c_p * 255 / a)` when `1 <= a < 255`.
- Because `Rgba8Unorm` quantizes intermediate premultiplied channels to 8-bit integers, minor `±1..2` LSB rounding differences occur on stacked translucent layers and anti-aliased fringes — matching expected real-world CPU/GPU parity tolerances.

## 5. GPU Memory Accounting Honesty

`wgpu` does not expose exact physical VRAM usage across all drivers/backends. `helix-gpu` therefore reports **three distinct, honestly labeled metrics**:
- **`tracked_gpu_allocations_bytes`**: Exact sum of logical byte sizes of live buffers and textures allocated through `helix-gpu` pools/atlas.
- **`estimated_gpu_memory_bytes`**: Aligned/padded estimate accounting for 256-byte row alignment and staging overhead.
- **`driver_reported_memory_bytes: Option<u64>`**: Always `None` unless the active backend/API reports exact driver bytes (never fabricated).
