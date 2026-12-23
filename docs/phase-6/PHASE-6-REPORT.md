# Helix Engine — Phase 6 Final Report
## Software Rendering Pipeline & Headless Rasterization

- **Branch**: `feature/phase-6-paint` (branched from `main` at `28437b4`)
- **Date**: `2026-12-23`
- **Safety Policy**: `#![forbid(unsafe_code)]`, zero regex, zero embedded browser engines.

---

## 1. Kiến trúc Paint Pipeline

```text
HTML -> helix-html -> helix-dom -> helix-css + helix-style -> helix-layout (BoxTree + FragmentTree)
     -> helix-paint::StackingContextTree (CSS 2.2 Appendix E)
     -> helix-paint::DisplayList (immutable, backend-agnostic)
     -> helix-paint::SoftwareRasterizer (CPU RGBA8 PixelBuffer)
     -> helix-paint::png_codec (png 0.18 headless PNG)
```

`helix-paint` hoàn toàn **không phụ thuộc `helix-dom`, `helix-html` hay `helix-events`** — chỉ đọc `(&BoxTree, &FragmentTree)` (hoặc `&LayoutOutput`). Chi tiết tại [paint-architecture.md](../architecture/paint-architecture.md).

## 2. Crate và Module mới

- `crates/helix-paint/` (`Cargo.toml` + `src/`):
  - `limits.rs`: `PaintLimits` (10 trần tài nguyên) và `PaintStats`.
  - `display_list/{command,debug,mod}.rs`: `BorderRadii`, `BorderSide`, `BorderSpec`, `ClipRegion`, `Transform2D`, `TextPaintRun`, `PaintCommand`, `DisplayItem`, `DisplayList`, `format_display_list`.
  - `stacking/{context,mod}.rs`: `PaintRef`, `StackingContext`, `build_stacking_tree`.
  - `builder.rs`: `DisplayListBuilder`, `DisplayListOutput`.
  - `raster/{pixel_buffer,blend,geometry,border,rasterizer,mod}.rs`: `PixelBuffer`, Porter-Duff `src_over`/`src_over_coverage`, `ClipStack`, `TransformStack`, SDF rounded rect, mitered 4-side borders, `SoftwareRasterizer`.
  - `text/{mod,fallback,parley_shaper}.rs`: `TextShaper`, `ShapedGlyphBitmap`, `ParleyTextShaper` (`parley 0.14` + `swash 0.2`), `FixedMetricsBitmapShaper`.
  - `png_codec.rs`: `encode_png`, `decode_png` (`png 0.18`).
  - `pixel_diff.rs`: `PixelBBox`, `PixelDiffReport`, `compare_buffers`.
- Mở rộng cộng thêm (tương thích ngược) ở crate cũ:
  - `helix-css` & `helix-style`: rare-data `border-radius` (4 longhand + shorthand 1–4 giá trị & `/`).
  - `helix-layout`: default methods `font_metrics_with_family` & `measure_advance_with_family` trên `TextMeasurer`; sửa lỗi nested out-of-flow layout trong `positioned.rs`.
  - `helix-browser`: thêm `helix render` và `helix inspect-paint`, nâng `self-check` lên **13/13**.

## 3. Tính năng đã triển khai

- Display List bất biến, thứ tự xác định, debug formatter phân cấp.
- Stacking Context Tree và thứ tự vẽ 7 pha theo CSS 2.2 Appendix E (`z-index`, `opacity < 1.0`, canvas background propagation `html`/`body`, `visibility: hidden` + descendant `visible`).
- Clipping hình chữ nhật và bo góc lồng nhau, giao nhau chính xác, clip-bounds culling.
- Transform pipeline `Transform2D` (translate + scale) và stack tích hợp.
- Nền solid/trong suốt, alpha compositing Porter-Duff `source-over`, group opacity layer (`BeginLayer`/`EndLayer`).
- Border 4 cạnh cắt góc chéo (mitered) không chập alpha seam, hỗ trợ `solid`, `dashed`, `dotted`, `double`, `groove`, `ridge`, `inset`, `outset`, `none`/`hidden`, và `border-radius` tròn/elip chuẩn CSS §5.5.
- CPU Software Rasterizer thuần Rust (`#![forbid(unsafe_code)]`) chống overflow/NaN/Inf/tọa độ cực lớn.
- Shaping văn bản thực bằng `parley 0.14.0` + `swash 0.2.11` thống nhất giữa Layout (`TextMeasurer`) và Paint (`TextShaper`), kèm fallback `FixedMetricsBitmapShaper`.
- Xuất/giải mã PNG headless qua `png 0.18.1` và CLI `helix render` / `helix inspect-paint`.

## 4. Specification đã đối chiếu

Chi tiết trong [paint-engine-analysis.md](../research/paint-engine-analysis.md):
- CSS 2.2 Visual Formatting Model (§9.9) & Appendix E (Stacking Contexts / Painting Order).
- CSS Backgrounds and Borders Level 3 (§2.11.2, §3–4, §5.1, §5.3, §5.5).
- CSS Color Level 4 (sRGBA straight-alpha).
- CSS Overflow Level 3 (padding-box clipping).
- CSS Positioned Layout Level 3 (`z-index: auto` vs integer).
- CSS Compositing and Blending Level 1 (§3.2 Porter-Duff `source-over` & group opacity).
- CSS Transforms Level 1 & CSS Masking Level 1 (định hướng hook mở rộng).

## 5. Thiết kế Display List

- `DisplayList` sở hữu hoàn toàn `Vec<DisplayItem>`, `viewport: Size`, `stacking_context_count` — không borrow `Document`, `BoxTree` hay `FragmentTree`.
- Các `PaintCommand`: `SolidColor`, `FillRect`, `FillRoundedRect`, `StrokeRect`, `FillBorder`, `DrawText`, `PushClip`, `PopClip`, `PushTransform`, `PopTransform`, `BeginLayer`, `EndLayer`.
- Trực tiếp tái sử dụng được cho backend GPU `wgpu` ở Phase 7.

## 6. Triển khai Stacking Context

- Khởi tạo stacking context cho: root element, phần tử positioned (`position != Static`) có `z-index` nguyên, flex item có `z-index` nguyên, và phần tử có `opacity < 1.0`.
- Lưu `inherited_clips` khi hoisting để giữ nguyên `overflow` clip của tổ tiên xuyên qua stacking context.
- Sắp xếp ổn định theo `(z_index, tree_order)`.
- Đã xác minh trên fixture showcase (`z-index: -1` nằm sau nền của parent `position: relative; z-index: auto` đúng theo CSS 2.2 Appendix E).

## 7. Kiến trúc Rasterizer

- `PixelBuffer` kiểm tra `checked_mul` chống integer overflow trước khi cấp phát.
- `ClipStack` cắt toàn bộ hình học về khoảng pixel nguyên `[x0..x1, y0..y1]` trước khi lặp; fast path không AA cho hình chữ nhật sắc cạnh, SDF chuẩn hóa gradient cho góc bo tròn/elip.
- `FillBorder` tính `outer_cov - inner_cov` và phân cạnh bằng mặt phẳng chéo miter chuẩn hóa theo bề rộng viền.
- `BeginLayer`/`EndLayer` cấp phát offscreen buffer giới hạn bởi `max_temporary_bytes`, composite lại theo group `opacity`.

## 8. Tích hợp Text Shaping (`parley 0.14.0` + `swash 0.2.11`)

- Toàn bộ kiểu `parley` và `swash` bị cô lập bên trong `crates/helix-paint/src/text/parley_shaper.rs`.
- `ParleyTextShaper` cài đặt đồng thời `helix_layout::TextMeasurer` (có `font-family` + `font-weight`) và `helix_paint::TextShaper` (dùng cùng pipeline shaping để tránh lệch dòng/chữ).
- Glyph cache (`HashMap<GlyphCacheKey, CachedGlyph>`) có giới hạn theo `max_temporary_bytes` và tự giải phóng khi đầy.
- Ghi chú: Chưa hỗ trợ full Unicode BiDi reordering ở tầng line-breaker của `helix-layout`, webfont `@font-face`, hoặc color emoji COLR/CBDT.

## 9. Mẫu PNG đầu ra

Fixture: [`tests/fixtures/paint/showcase.html`](../../tests/fixtures/paint/showcase.html) + [`showcase.css`](../../tests/fixtures/paint/showcase.css).
Lệnh CLI: `cargo run -p helix-browser -- render <html-showcase> <css-showcase> --output helix_phase6_showcase.png --width 640 --height 400`
Kết quả thực tế đã kiểm tra trực quan bằng `read_file`:
- **Kích thước**: `640×400` (`30,866 bytes`, RGBA8 PNG hợp lệ).
- **Thống kê**: `items=101`, `stacking_contexts=3`, `clips=1`, `layers=1`, `text_runs=70`, `glyphs=273`, `raster_ops=659,804`, `dl_bytes=15,608 B`, `fb_bytes=1,024,000 B`, `peak_tmp=51,034 B`.
- Đã xác nhận hiển thị rõ: tiêu đề/đoạn văn chống răng cưa, card bo góc, viền 4 màu mitered mượt, viền dashed, lớp mờ `opacity: 0.88`, clip bo góc cắt gọn chữ đỏ bên ngoài, 4 ô màu Flexbox ở footer.

## 10. Kết quả Pixel-Diff độc lập

Trong [`crates/helix-paint/tests/pixel_diff_conformance.rs`](../../crates/helix-paint/tests/pixel_diff_conformance.rs) (**5/5 PASS**, reference dựng từ công thức hình học độc lập, không gọi `helix-paint`):
- `analytical_solid_box_and_border_exact_pixel_match` (tol=0): **Pass**
- `analytical_flexbox_bands_exact_pixel_match` (tol=0): **Pass**
- `analytical_z_index_isolation_and_overflow_clip_exact_match` (tol=0): **Pass** *(đã phát hiện và sửa bug nested out-of-flow layout trong `helix-layout/src/layout/positioned.rs`!)*
- `analytical_opacity_half_exact_channel_within_one` (tol=1): **Pass**
- `analytical_rounded_rect_mask_matches_center_and_corners` (tol=0): **Pass**

## 11. WPT Conformance (16 fixture gốc không chỉnh sửa)

Nguồn: `https://github.com/web-platform-tests/wpt` commit `4d11e98842aed5ad29f5a248b56a1d8bdf3e0561` (W3C 3-Clause BSD, truy cập `2026-12-23`), chi tiết tại [paint-conformance.md](../testing/paint-conformance.md):
- **Stability (HTML→DOM→Style→Layout→Paint→PNG)**: **16 / 16** xuất PNG hợp lệ, 0 panic.
- **Pass (assertion pixel trực tiếp / crash test)**: **4**.
- **Fail**: **0**.
- **Skip: Unsupported feature**: **7**.
- **Skip: Requires browser integration**: **5**.
- Helix **không** tuyên bố đạt full WPT conformance.

## 12. Kết quả Fuzzing

[`crates/helix-paint/tests/fuzz_and_limits.rs`](../../crates/helix-paint/tests/fuzz_and_limits.rs):
- **200 ca fuzz HTML+CSS→PNG xác định** (phối hợp display, position, overflow, rgba/transparent, border styles, border-radius tròn/elip, opacity, visibility, z-index): **200 / 200** không panic, PNG hợp lệ giải mã lại được (hoặc từ chối an toàn bởi `LimitExceeded`).
- Kiểm tra `NaN`, `±Infinity`, kích thước âm, tọa độ `-1e9..2e9`, và `PixelBuffer::new(u32::MAX, u32::MAX)`: xử lý an toàn.

## 13. Giới hạn bảo mật (`PaintLimits`)

Cả **10/10** giới hạn đã có unit test xác nhận trả về `Err(HelixError::LimitExceeded)`:
`max_display_items`, `max_stacking_depth`, `max_clip_depth`, `max_transform_depth`, `max_image_width`, `max_image_height`, `max_pixels`, `max_pixel_buffer_bytes`, `max_temporary_bytes`, `max_raster_ops`.

## 14. Performance Benchmarks (Release)

Chạy bằng `cargo run --release --example paint_bench -p helix-paint` trên `12th Gen Intel Core i5-12500H`, `7.63 GB RAM`, `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu`). Số liệu đầy đủ cũng được lưu tại [PERFORMANCE.md](../../PERFORMANCE.md):

| Stage / Microbenchmark | Thời gian đo thực tế |
| --- | ---: |
| `stage_stacking_tree` | `1.15 us/op` |
| `stage_display_list_build` | `2.86 us/op` |
| `stage_clip_processing_8x` | `0.34 us/op` |
| `stage_alpha_blend_1m` | `40.82 ms` |
| `stage_raster_rect_round` (400×300 fixed) | `1,888.77 us/op` |
| `stage_text_parley_swash` (warm glyph cache) | `99.84 us/op` |
| `stage_png_encode_400x300` (`2,020 B`) | `1,376.61 us/op` |

| Workload (Full HTML→PNG) | Latency | Throughput | Items | DL Bytes | FB Bytes | PNG Bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `1_small_page` (400×300) | `6.52 ms` | `18.4 Mpx/s` | 7 | 1,053 B | 480,000 B | 5,218 B |
| `2_nested_blocks` (640×480) | `29.71 ms` | `10.3 Mpx/s` | 401 | 60,038 B | 1,228,800 B | 14,952 B |
| `3_text_heavy` (640×480) | `70.00 ms` | `4.4 Mpx/s` | 721 | 119,658 B | 1,228,800 B | 65,073 B |
| `4_flex_dashboard` (800×480) | `37.58 ms` | `10.2 Mpx/s` | 193 | 29,957 B | 1,536,000 B | 29,772 B |
| `5_positioning_heavy` (480×320) | `5.85 ms` | `26.3 Mpx/s` | 61 | 7,808 B | 614,400 B | 3,418 B |
| `6_large_surface_720p` (1280×720) | `57.50 ms` | `16.0 Mpx/s` | 3 | 384 B | 3,686,400 B | 6,492 B |
| `7_nested_clipping` (400×300) | `32.13 ms` | `3.7 Mpx/s` | 626 | 80,128 B | 480,000 B | 1,745 B |
| `8_mixed_bg_and_borders` (640×360) | `36.12 ms` | `6.4 Mpx/s` | 61 | 7,808 B | 921,600 B | 8,332 B |

## 15. Phân tích bộ nhớ

- `size_of::<DisplayItem>()` = `128 B`
- `size_of::<PixelBuffer>()` = `32 B` (handle; dữ liệu RGBA = `w * h * 4`)
- `size_of::<TextPaintRun>()` = `88 B`
- `tmp` trong bảng benchmark đo peak temporary bytes theo từng lệnh `rasterize` (offscreen opacity layer); bộ nhớ glyph cache dài hạn nằm trên `ParleyTextShaper::cached_glyph_bytes()`.
- Không dùng `unsafe GlobalAlloc` để đếm heap allocation do chính sách `#![forbid(unsafe_code)]`.

## 16. Dependencies & ADR mới

- **Dependencies thêm trong `helix-paint`**:
  - `parley = "0.14"` (`Apache-2.0 OR MIT`, MSRV `1.96`)
  - `swash = "0.2"` (`Apache-2.0 OR MIT`)
  - `png = "0.18"` (`MIT OR Apache-2.0`, MSRV `1.73`)
  - `tiny-skia` bị từ chối vì Helix tự triển khai CPU software rasterizer độc lập.
- **ADR**: ADR-0016, ADR-0017, ADR-0018, ADR-0019 trong [ENGINEERING_DECISIONS.md](../../ENGINEERING_DECISIONS.md).

## 17. Tính năng chưa hỗ trợ

- GPU acceleration & compositor (`wgpu`, Phase 7 `helix-gpu`).
- `background-image`, gradients, `box-shadow`, `outline`, `filter`, `mix-blend-mode`, CSS `mask`/`clip-path`.
- Parse CSS `transform` & ma trận 3×3 / 4×4 (mới có `Transform2D` translate/scale).
- Webfont `@font-face`, `text-decoration`, `letter-spacing`, `word-spacing`, color emoji COLR/CBDT, subpixel LCD text AA.
- Full Unicode BiDi reordering across split inline runs trong `helix-layout`.
- Floats painting, replaced elements (`<img>`, `<canvas>`, `<video>`, `<svg>`), form controls, interactive window (`winit`/`softbuffer`).

## 18. Git Commits (`feature/phase-6-paint`)

- `f58177b` — `docs,feat(helix-css,helix-style,helix-layout): complete Phase 6.0 paint research, ADRs, border-radius, and family-aware TextMeasurer`
- `5be2950` — `feat(helix-paint): implement DisplayList, stacking contexts, CPU rasterizer, Parley/Swash text shaping, and PNG codec (Phase 6.1-6.6)`
- `e15a6c5` — `feat(helix-browser): add headless PNG render, inspect-paint CLI, Phase 6 self-check, and paint fixtures (Phase 6.7)`
- `075bc6e` — `fix(helix-layout),test(helix-paint): fix nested out-of-flow layout and add WPT paint fixtures, pixel-diff oracle, and 10 limits (Phase 6.8)`
- *(Milestone 6.9 commit sẽ được tạo ngay sau khi chạy xong final workspace quality gates)*
