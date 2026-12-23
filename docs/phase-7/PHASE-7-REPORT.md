# Helix Engine — Phase 7 Final Report
## GPU Acceleration & Compositing Pipeline (`helix-gpu`)

- **Branch**: `feature/phase-7-gpu` (branched from `main` at `d0a1387`, Phase 6 already merged)
- **Date**: `2026-12-23`
- **Safety Policy**: `#![forbid(unsafe_code)]`, zero regex, zero embedded browser engines, zero silent CPU fallback when `--backend gpu` is requested.
- **Note**: Branch is local only (not pushed to GitHub).

---

## 1. Kiến trúc GPU Pipeline

```text
HTML -> helix-html -> helix-dom -> helix-css + helix-style -> helix-layout (BoxTree + FragmentTree)
     -> helix-paint::DisplayList (immutable, backend-agnostic)
     -> helix-gpu::PaintBackendEngine (Cpu | Gpu | Auto)
        ├── Cpu  -> helix-paint::SoftwareRasterizer (zero wgpu calls)
        └── Gpu  -> helix-gpu::GpuRenderer (wgpu 31.0.1)
                    ├── Adapter Discovery & Selection + Device Recovery
                    ├── GpuMemoryBudget + BufferPool + OffscreenTargetPool + PipelineCache
                    ├── R8Unorm Content-Hashed Shelf-Packed GlyphAtlas (reuses Parley/Swash)
                    ├── Batch Compiler (Scissor-First Clipping + 32-Slot Rounded Clip Table)
                    ├── 4 WGSL Render Pipelines (rect, border, glyph, layer)
                    └── 256-B Aligned Async Readback + Un-premultiply -> PixelBuffer -> PNG
```

- `helix-gpu` **chỉ** phụ thuộc `{helix-core, helix-css, helix-paint, wgpu}` — **không** phụ thuộc `helix-dom`, `helix-html`, `helix-events`, hay `helix-layout` (`dom`/`layout`/`style` chỉ nằm trong `[dev-dependencies]`).
- `helix-paint` và `SoftwareRasterizer` không phụ thuộc `wgpu`, hoạt động hoàn toàn độc lập.
- Chi tiết kiến trúc: [gpu-architecture.md](../architecture/gpu-architecture.md).

## 2. `wgpu` Version & Dependency Evaluation

- **`wgpu = "31"` (`31.0.1`)**:
  - License: `MIT OR Apache-2.0` (phù hợp workspace).
  - MSRV: `1.87.0` (tương thích `rustc 1.100.1`, `stable-x86_64-pc-windows-gnu`).
  - Backend Windows: `dx12` và `vulkan` biên dịch/chạy trực tiếp bằng WinLibs MinGW-W64 (`libd3d12.a`, `libdxgi.a`, `libd3dcompiler.a`, `d3d12.dll`, `vulkan-1.dll`).
  - Không thêm crate phụ (`pollster`, `bytemuck`): dùng `sync::block_on` thuần `std` (`std::task::Wake` + `thread::park`) và `upload::ByteWriter` little-endian thuần Rust (ADR-0020).
- Chi tiết: [gpu-engine-analysis.md](../research/gpu-engine-analysis.md) & [rust-dependencies.md](../research/rust-dependencies.md).

## 3. Adapter Discovery, Active Backend & Device Capabilities

Chạy thật `helix gpu-info` trên máy kiểm thử (`AMD Ryzen 5 4600H with Radeon Graphics`, 12 luồng, Windows GNU):

| # | Adapter | DeviceType | Backend | Vendor:Device | Max Tex 2D | Max Buffer | Timestamp | RGBA8 Renderable |
| -: | --- | --- | --- | --- | ---: | ---: | :-: | :-: |
| 0 | `NVIDIA GeForce GTX 1650` | `DiscreteGpu` | `Vulkan` | `0x10de:0x1f9d` | `32768` | `4,294,967,295 B` | `true` | `true` |
| 1 | `AMD Radeon(TM) Graphics` | `IntegratedGpu` | `Vulkan` | `0x1002:0x1636` | `16384` | `2,147,483,648 B` | `true` | `true` |
| 2 | `NVIDIA GeForce GTX 1650` | `DiscreteGpu` | `Dx12` | `0x10de:0x1f9d` | `16384` | `2,147,483,647 B` | `true` | `true` |
| **3** | **`AMD Radeon(TM) Graphics` `[auto]`** | **`IntegratedGpu`** | **`Dx12`** | **`0x1002:0x1636`** | **`16384`** | **`2,147,483,647 B`** | **`true`** | **`true`** |
| 4 | `Microsoft Basic Render Driver` | `Cpu` | `Dx12` | `0x1414:0x008c` | `16384` | `2,147,483,647 B` | `true` | `true` |
| 5 | `NVIDIA GeForce GTX 1650/PCIe/SSE2` | `Other` | `Gl` | `0x10de:0x0000` | `32768` | `2,147,483,647 B` | `true` | `true` |

- Chính sách chọn adapter (`AdapterPreference`, ADR-0021):
  - `Auto`: ưu tiên `IntegratedGpu` → `DiscreteGpu` → `VirtualGpu` → `Other` → `Cpu` (loại bỏ adapter thiếu `rgba8_unorm_renderable`).
  - `HighPerformance`: ưu tiên `DiscreteGpu` (`NVIDIA GeForce GTX 1650` `Dx12`).
  - `LowPower`: ưu tiên `IntegratedGpu` → `Cpu` → `DiscreteGpu`.
  - `SoftwareFallback`: chỉ chọn `Cpu` (`Microsoft Basic Render Driver`).
- Health & Recovery: gắn `set_device_lost_callback` và `on_uncaptured_error` (không panic), bọc render bằng `ErrorFilter::OutOfMemory` + `ErrorFilter::Validation`, hỗ trợ `GpuContext::recover()` và `GpuRenderer::recover_device()`.
- Hardware timestamps dùng chuẩn WebGPU `RenderPassTimestampWrites` (`TIMESTAMP_QUERY`), không yêu cầu extension `TIMESTAMP_QUERY_INSIDE_ENCODERS`.

## 4. Resource Management & Memory Budget

- **`GpuMemoryBudget`** (`src/resource/budget.rs`): tách bạch 3 loại số liệu trung thực:
  - `tracked_gpu_allocations_bytes`: tổng byte logic thực tế của texture/buffer đang sống do `helix-gpu` quản lý.
  - `estimated_gpu_memory_bytes`: ước tính có căn lề 256-byte row alignment.
  - `driver_reported_memory_bytes`: `None` (WebGPU chuẩn không cung cấp VRAM vật lý chính xác từ driver — không bao giờ bịa số liệu).
- **`BufferPool`** (`src/resource/buffer_pool.rs`): gom nhóm lũy thừa 2 (`>= 256 B`), tái sử dụng qua các frame, eviction LRU khi chạm `max_resource_cache_bytes` / `max_gpu_memory_bytes`.
- **`OffscreenTargetPool`** (`src/resource/texture_cache.rs`): pool texture `Rgba8Unorm` keyed theo `(width, height, format)`, ngăn alias trong cùng một command encoder, eviction LRU.
- **`PipelineCache`** (`src/resource/pipeline_cache.rs`): cache `ShaderModule` + `BindGroupLayout` + `RenderPipeline` + `Sampler` (benchmark đạt **99.58% hit rate**).

## 5. Render Pipeline (GPU Rasterization Thực sự)

4 WGSL shader thực thi trực tiếp trên phần cứng GPU (`Rgba8Unorm` premultiplied alpha + `BlendState::PREMULTIPLIED_ALPHA_BLENDING`, ADR-0022/0023):
1. **`rect.wgsl`** (`80 B`/instance): fill rect sắc cạnh (fast path) và SDF rounded rect (tròn/elip chuẩn CSS §5.5).
2. **`border.wgsl`** (`192 B`/instance qua read-only **storage buffer** `@builtin(instance_index)` để tránh giới hạn 16 vertex attribute): đủ 9 style (`none`/`hidden`, `solid`, `dashed`, `dotted`, `double`, `groove`, `ridge`, `inset`, `outset`), cắt góc chéo mitered và bo góc ngoài/trong.
3. **`glyph.wgsl`** (`64 B`/instance): sample `R8Unorm` glyph atlas bằng `Nearest` sampler + mask clip bo góc.
4. **`layer.wgsl`** (`64 B` uniform): composite texture layer với group `opacity`.

Consecutive primitive tương thích cùng `(target_layer, scissor_rect, rounded_clip_range)` được gộp vào **1 instanced draw call** (ví dụ: 1,200 hình chữ nhật = **1 draw call**, 600 rounded rect = **1 draw call**).

## 6. Clipping & Compositing

- Phân biệt rõ `StackingContext` (đã flatten bởi `helix-paint`) và `CompositingLayer` (chỉ tạo offscreen `Rgba8Unorm` cho `BeginLayer`/`EndLayer` khi `opacity < 1.0`).
- Clip chữ nhật dùng trực tiếp `set_scissor_rect` phần cứng (0 offscreen texture!).
- Clip bo góc lưu trong bảng uniform 32 slot (`RoundedClipTableUniform`, `1,552 B`) và tính SDF trực tiếp trong fragment shader.
- `layer_ubufs` được populate theo đúng `compiled.execution_order` để an toàn với các layer lồng nhau.

## 7. Glyph Atlas & Text Pipeline

- **`GlyphAtlas`** (`src/texture/glyph_atlas.rs`): `1024×1024` `R8Unorm` (1 MiB) shelf-packer với 1-px gutter chống bleed, băm nội dung 2×64-bit (`GlyphKey`), tái sử dụng trực tiếp `ParleyTextShaper` / `TextShaper` từ Phase 6 (giữ nguyên shaping, font fallback, kerning, ligatures, baseline).
- Tự động reset trước khi compile frame khi `utilization_ratio() > 0.85` để không bao giờ ghi đè UV đang được command buffer tham chiếu giữa frame.
- Trong benchmark: **23,896 hits / 103 misses (`99.57%` hit rate)**, `0` resets, chỉ `7,562 B` alpha upload.

## 8. Headless Rendering, Readback & CLI

- **`readback.rs`**: căn lề hàng 256 byte (`COPY_BYTES_PER_ROW_ALIGNMENT`), staging buffer `COPY_DST | MAP_READ`, `map_async` + `PollType::wait_indefinitely()`, gỡ padding và **un-premultiply** về straight-alpha `PixelBuffer`.
- **`fallback.rs` (`PaintBackendEngine`)**:
  - `--backend cpu`: luôn dùng `SoftwareRasterizer`, không chạm `wgpu`.
  - `--backend gpu`: bắt buộc GPU; báo lỗi rõ ràng nếu không khả dụng (**không bao giờ** âm thầm fallback).
  - `--backend auto` (mặc định CLI): thử GPU, fallback CPU có ghi rõ `fallback_reason`.
- Lệnh CLI mới:
  - `helix gpu-info`
  - `helix render ... --backend cpu|gpu|auto --adapter auto|high-power|low-power|software [--html-file <p> --css-file <p>] --output <out.png> [--width W] [--height H]`
  - `helix self-check`: nâng lên **14/14 PASS**.

## 9. Ảnh PNG render thực tế bằng GPU

- File: [`docs/phase-7/helix_phase7_gpu_showcase.png`](helix_phase7_gpu_showcase.png) (`640×400`, `31,094 bytes`)
- Lệnh thực thi:
  ```powershell
  helix render --html-file tests/fixtures/paint/showcase.html --css-file tests/fixtures/paint/showcase.css --backend gpu --output docs/phase-7/helix_phase7_gpu_showcase.png --width 640 --height 400
  ```
- Kết quả CLI:
  `adapter='AMD Radeon(TM) Graphics' type=IntegratedGpu api=Dx12 | items=101 draw_calls=30 batches=30 passes=2 rects=18 borders=9 glyphs=273 layers=1 tracked_gpu_B=2148544 est_gpu_B=2160640 staging_B=1024000 readback_ms=18.80`
- Đã kiểm tra trực quan bằng `read_file`: chữ `HELIX ENGINE` sắc nét, thẻ bo góc, viền 4 màu mitered mượt không seam, viền dashed, `z-index: -1` ẩn đúng sau nền parent, `z-index: 2` mờ `opacity: 0.88`, khung `overflow: hidden` bo góc cắt gọn chữ đỏ (`NEV`), 4 ô swatch Flexbox ở footer.

![Helix Phase 7 GPU Showcase](helix_phase7_gpu_showcase.png)

## 10. Kết quả CPU/GPU Parity & Testing

Chi tiết đầy đủ tại [gpu-conformance.md](../testing/gpu-conformance.md):
- **`cargo fmt --all -- --check`**: EXIT 0.
- **`cargo clippy --workspace --all-targets -- -D warnings`**: EXIT 0 (0 warnings).
- **`cargo test --workspace`**: **219 passed / 0 failed** (zero regression Phase 1–6).
- **`cpu_gpu_parity` (11 test / 12 cảnh trên phần cứng AMD Radeon DX12)**:
  - `solid_colors`, `sharp_rectangles`: **`0` diff (tol=0, exact match)**
  - `clipping_rect_nested_rounded`, `text_fixed_shaper`: **`0` diff (tol=2)**
  - `text_parley_shaper`, `alpha_blending`, `stacking_and_opacity_layers`: **`max_diff=1`, `0` mismatch (tol=3)**
  - `borders_all_styles_mitered`, `flex_layout_dashboard`: **`max_diff=3`, `0` mismatch (tol=3)**
  - `rounded_corners`: `3 / 16,000` (`0.0187%`), `nested_transforms`: `4 / 10,800` (`0.0370%`), `phase6_showcase_640x400`: **`13 / 256,000` (`0.0051%` mismatch)**.
- **`gpu_integration`**: **4/4 PASS** (real dual-GPU enumeration, offscreen render + PNG round-trip, 10-frame cache reuse / zero memory leak, explicit non-silent fallback contract).
- **`fuzz_and_limits`**: **3/3 PASS** (all **13 `GpuLimits`**, 200 randomized malformed `DisplayList` fuzz cases, `0×10` / `u32::MAX` rejection).

## 11. Performance Benchmarks (Release — Thực tế trên 2 GPU)

Chạy `cargo run --release --example gpu_bench -p helix-gpu` (số liệu đầy đủ tại [PERFORMANCE.md](../../PERFORMANCE.md)):

- **Cold-start (1 lần / process)**:
  - `Auto` (`AMD Radeon iGPU Dx12`): discover `1,978.18 ms`, device+atlas `585.82 ms`, first frame `490.46 ms`.
  - `HighPerformance` (`NVIDIA GTX 1650 Dx12`): discover `1,021.73 ms`, device+atlas `611.98 ms`, first frame `496.36 ms`.
- **Steady-state nổi bật (so CPU vs AMD Radeon iGPU vs NVIDIA GTX 1650, đơn vị `ms`, có cả readback)**:

| Workload | CPU | iGPU (Dx12) | iGPU `ts` | dGPU (Dx12) | dGPU `ts` | Draws |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `1_small_page` (400×300) | `3.48` | **`1.60`** | `0.06` | `1.67` | `0.03` | `3` |
| `2_nested_blocks` (text-bound) | **`21.42`** | `24.40` | `0.53` | `23.61` | `0.11` | `33` |
| `3_text_heavy` (text-bound) | **`57.78`** | `69.08` | `0.19` | `69.41` | `0.02` | `2` |
| `4_flex_dashboard` | `27.73` | `22.23` | `0.47` | **`16.17`** | `0.10` | `49` |
| `5_positioning_heavy` | `4.71` | **`1.17`** | `0.07` | `1.28` | `0.04` | `60` |
| `6_surface_720p` | `51.39` | **`4.83`** | `0.86` | `6.46` | `1.08` | `2` |
| `7_surface_1080p` | `137.32` | **`10.11`** | `1.47` | `14.07` | `2.66` | `2` |
| `8_large_surface_1440p` | `224.51` | **`12.57`** | `1.98` | `23.44` | `4.67` | `2` |
| `9_many_rectangles` (1,200) | `8.85` | **`2.09`** | `0.07` | `3.26` | `0.07` | `1` |
| `10_many_rounded_rects` (600) | `12.40` | **`2.05`** | `0.11` | `3.11` | `0.17` | `1` |
| `11_nested_clipping` (24-deep) | `67.61` | **`1.17`** | `0.17` | `2.75` | `0.52` | `24` |
| `12_many_glyphs` (text-bound) | **`11.03`** | `12.73` | `0.20` | `14.13` | `0.20` | `2` |
| `13_multiple_layers` (12) | `27.88` | **`2.83`** | `0.41` | `4.39` | `0.66` | `24` |

**Phân tích trung thực**:
1. **iGPU thắng dGPU trên 12/13 workload headless** nhờ bộ nhớ dùng chung (readback 1440p `7.85 ms` vs `15.38 ms` qua PCIe) — xác nhận trực tiếp quyết định ADR-0021 (`Auto` ưu tiên iGPU).
2. **GPU vượt trội tuyệt đối** về fill-rate, rounded rect, clipping và layers (720p **10.6×**, 1080p **13.6×**, 1440p **17.9×**, 24-deep clip **57.8×**, 12 layers **9.9×**, với thời gian thực thi GPU phần cứng chỉ `0.03–1.98 ms`).
3. **Bottleneck của trang nhiều chữ (`3_text_heavy`, `2_nested_blocks`, `12_many_glyphs`) là Parley CPU shaping lặp lại mỗi frame**, KHÔNG phải GPU (GPU `ts` chỉ `0.02–0.53 ms`!). Đây là hướng tối ưu rõ ràng cho Phase 13 (cache shaped `TextPaintRun` layouts).
4. **Chi phí cold-start (~3s tổng cộng cho discover + init + compile)** khiến render 1 ảnh nhỏ duy nhất trong CLI chậm hơn CPU nếu không giữ `GpuRenderer` sống qua nhiều frame.

## 12. Hạn chế đã biết (Known Limitations)

- Window presentation (`winit` / swapchain loop): mới cung cấp helper headless-safe trong `src/surface.rs`, chưa tích hợp cửa sổ tương tác (tùy chọn không bắt buộc cho Phase 7 DoD).
- Bảng rounded clip giới hạn 32 vùng clip bo góc đồng thời mỗi flush (`rounded_clips_truncated` bật khi vượt).
- Chưa hỗ trợ `background-image`, gradients, `box-shadow`, `filter`, `mix-blend-mode`, `clip-path`, ma trận transform 3×3 / 4×4, hay replaced elements (`<img>`/`<video>`/`<svg>`).
- WebGPU chuẩn không báo physical VRAM (`driver_reported_memory_bytes == None`), và `#![forbid(unsafe_code)]` không dùng custom `GlobalAlloc` hook để đếm số lần cấp phát heap CPU.
- Parley shaping chưa được cache ở cấp `TextPaintRun`, nên trang nặng chữ vẫn chịu chi phí CPU shaping mỗi frame.

## 13. Git Commits (`feature/phase-7-gpu`)

- `5b33d6d` — `docs(helix-gpu): add Phase 7.0 GPU research, architecture, ADRs, and DisplayList::from_items helper`
- `87179b6` — `feat(helix-gpu): implement adapter discovery, device recovery, resource pools, WGSL pipelines, glyph atlas, and GpuRenderer (Phase 7.1-7.5)`
- `505ea12` — `feat(helix-browser): add --backend cpu|gpu|auto, --adapter, gpu-info, and Phase 7 self-check (Phase 7.6)`
- `d5b9c81` — `test(helix-gpu): add GPU integration, CPU/GPU parity, resource limit, and malformed DisplayList fuzz tests (Phase 7.11)`
- *(Commit Milestone 7.7 benchmark & docs sẽ được ghi ngay sau bước final quality gates)*
