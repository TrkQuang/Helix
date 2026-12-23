# GPU Engine Conformance & Parity Report (Phase 7)

- **Date**: `2026-12-23`
- **Crate**: `crates/helix-gpu` (`wgpu 31.0.1`, `#![forbid(unsafe_code)]`, zero extra runtime crates)
- **Host Hardware**: `AMD Ryzen 5 4600H with Radeon Graphics` (12 logical CPUs), Windows (`stable-x86_64-pc-windows-gnu`, `rustc 1.100.1`), WinLibs MinGW-W64 GCC 16.2.0
- **Discovered GPU Adapters (6)**:
  - `[0]` `NVIDIA GeForce GTX 1650` (`DiscreteGpu`, `Vulkan`, `max_tex=32768`, `timestamps=true`, `rgba8=true`)
  - `[1]` `AMD Radeon(TM) Graphics` (`IntegratedGpu`, `Vulkan`, `max_tex=16384`, `timestamps=true`, `rgba8=true`)
  - `[2]` `NVIDIA GeForce GTX 1650` (`DiscreteGpu`, `Dx12`, `max_tex=16384`, `timestamps=true`, `rgba8=true`)
  - `[3]` `AMD Radeon(TM) Graphics` (`IntegratedGpu`, `Dx12`, `max_tex=16384`, `timestamps=true`, `rgba8=true`) — **selected by `AdapterPreference::Auto`**
  - `[4]` `Microsoft Basic Render Driver` (`Cpu`, `Dx12`, `max_tex=16384`, `timestamps=true`, `rgba8=true`)
  - `[5]` `NVIDIA GeForce GTX 1650/PCIe/SSE2` (`Other`, `Gl`, `max_tex=32768`, `timestamps=true`, `rgba8=true`)

## 1. CPU vs GPU Parity Suite (`crates/helix-gpu/tests/cpu_gpu_parity.rs`)

Executed directly on `AMD Radeon(TM) Graphics` (`Dx12`) against `helix-paint::SoftwareRasterizer` on identical `DisplayList`s (**11/11 PASS**, `compare_buffers`):

| Test Category | Resolution | Tolerance | Max Channel Diff | Mismatched Pixels | Ratio | Result |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `solid_colors` | `64×64` | `0` | `0` | `0 / 4,096` | `0.0000%` | **PASS** |
| `sharp_rectangles` | `100×80` | `0` | `0` | `0 / 8,000` | `0.0000%` | **PASS** |
| `clipping_rect_nested_rounded` | `140×110` | `2` | `0` | `0 / 15,400` | `0.0000%` | **PASS** |
| `text_fixed_shaper` | `260×48` | `2` | `0` | `0 / 12,480` | `0.0000%` | **PASS** |
| `text_parley_shaper` | `260×48` | `3` | `1` | `0 / 12,480` | `0.0000%` | **PASS** |
| `alpha_blending` | `120×120` | `3` | `1` | `0 / 14,400` | `0.0000%` | **PASS** |
| `stacking_and_opacity_layers` | `140×100` | `3` | `1` | `0 / 14,000` | `0.0000%` | **PASS** |
| `borders_all_styles_mitered` | `330×116` | `3` | `3` | `0 / 38,280` | `0.0000%` | **PASS** |
| `flex_layout_dashboard` | `320×110` | `3` | `3` | `0 / 35,200` | `0.0000%` | **PASS** |
| `rounded_corners` | `200×80` | `2` | `10` | `3 / 16,000` | `0.0187%` | **PASS** |
| `nested_transforms` | `120×90` | `2` | `7` | `4 / 10,800` | `0.0370%` | **PASS** |
| `phase6_showcase_640x400` | `640×400` | `3` | `12` | `13 / 256,000` | `0.0051%` | **PASS** |

*Why minor differences occur on rounded corners and anti-aliased edges*:
1. GPU targets store 8-bit **premultiplied** RGBA8 (`Rgba8Unorm`) and un-premultiply on readback, introducing `±1..3` LSB quantization vs floating-point straight-alpha CPU math.
2. Fast-math `sqrt` and fragment-center rounding on elliptical SDF corner arcs differ at a tiny handful of edge pixels (3–13 pixels total across 16k–256k pixels = `99.963%–99.995%` parity).

## 2. Hardware GPU Integration Tests (`crates/helix-gpu/tests/gpu_integration.rs`)

- `adapter_enumeration_and_device_init`: **PASS** (6 real adapters enumerated, DX12 iGPU selected by `Auto`, `rgba8_unorm_renderable == true`, device healthy).
- `offscreen_render_readback_and_png_roundtrip`: **PASS** (real `rect`, `border`, `glyph` draw calls, lossless PNG encode/decode round-trip, `driver_reported_memory_bytes == None`).
- `multi_frame_reuse_keeps_gpu_memory_bounded_and_hits_caches`: **PASS** (10 consecutive frames: `tracked_gpu_bytes` remains flat after warmup; `pipeline_cache_hits > 0`, `glyph_atlas_hits > 0`).
- `cpu_backend_never_touches_gpu_and_gpu_never_silently_falls_back`: **PASS** (`Cpu` succeeds without touching `wgpu`; explicit `Gpu` fails loudly on tight limits; `Auto` falls back cleanly with populated `fallback_reason`).

## 3. Defensive Limits & Fuzzing (`crates/helix-gpu/tests/fuzz_and_limits.rs`)

- **All 13 `GpuLimits` verified (`enforces_all_gpu_limits`)**:
  `max_texture_dimension`, `max_texture_count`, `max_gpu_memory_bytes`, `max_buffer_bytes`, `max_upload_bytes`, `max_staging_bytes`, `max_readback_bytes`, `max_render_passes`, `max_layers`, `max_draw_calls`, `max_resource_cache_bytes`, `max_clip_depth`, `max_transform_depth`.
- **Malformed `DisplayList` fuzzer (`malformed_display_list_fuzz_never_panics`)**: **200/200** randomized adversarial inputs (`NaN`, `±Infinity`, negative sizes, `±1e9` coords, unbalanced `PopClip`/`PopTransform`/`EndLayer`, invalid opacity/radii/font sizes) — zero panics.
- **Invalid target dimensions (`invalid_dimensions_rejected_cleanly_on_gpu_renderer`)**: `0×10` and `u32::MAX × u32::MAX` rejected cleanly with typed `GpuError`.

## 4. Unit Tests (`crates/helix-gpu/src/`)

- **18/18 PASS**: adapter selection policy (all 4 modes + unrenderable filtering), `block_on` immediate & multi-poll futures, `GpuLimits` 256-B alignment & overflow checks, `GpuMemoryBudget` allocation/release/peak/overflow, `BufferPool` power-of-two bucketing, `PipelineCache` hit rate, `ShelfPacker` wrapping/full/reset, `ByteWriter` WGSL struct sizes, `depad_and_unpremultiply`, `SurfaceState` classification, batch coalescing, scissor-first clipping, and CLI argument parsing.

## 5. Scope Honesty

- Helix does **not** claim full WebGPU/CSS Graphics conformance. Optional window presentation (`winit`), CSS `filter`/`mix-blend-mode`/`box-shadow`/gradients, full 3×3/4×4 transforms, and more than 32 simultaneous nested rounded clips are deferred.
- Note: `parity_text_parley_shaper` + `parity_text_fixed_shaper` run inside one test function (`text_parley_and_fixed_shaper`), so the table shows 12 measured rows across 11 Rust test functions.
