# ADR-0048 — Đánh giá Kiến trúc Native UI: GPUI / GPUI Kit so với `winit` + `surfman::wgl` Chrome hiện tại

- **Trạng thái:** ĐÃ CHẤP NHẬN — **KEEP (GIỮ NGUYÊN)** cho Phase 15; **DEFER (HOÃN)** tích hợp GPUI
- **Ngày:** 2026-12-25
- **Nhánh:** `feature/phase-15-browser-productization`
- **Liên quan:** [ADR-0047](file:///C:/Users/shuut/Documents/HelixEngine/docs/phase-14.3/ADR-0047-GPU-PRESENTATION-ARCHITECTURE.md)

---

## 1. Bối cảnh & Mục tiêu

Phase 15 đặt câu hỏi: có nên thay thế tầng giao diện Chrome hiện tại (`winit 0.30.13` + `surfman 0.14.0` WGL/D3D11 + Chrome RGBA texture blit) bằng **GPUI / GPUI Kit** hay không?

Ràng buộc bất biến của dự án Helix Browser:
1. **Không dùng Wry / WebView2 / Electron / Chromium** làm UI hay web engine.
2. Môi trường mục tiêu thực tế: **Windows 11 x64, 8 GB RAM**, ngân sách bộ nhớ chặt chẽ.
3. Không làm hỏng đường trình diễn GPU zero-copy đã kiểm chứng ở Phase 14.3 (`WGL_NV_DX_interop` + `D3D11 SHARED_NTHANDLE`).
4. Ưu tiên không thêm hàng loạt dependency mới khi chưa có lợi ích đo lường rõ rệt.

## 2. Số liệu nền đã đo thực tế (Baseline Phase 14.3)

Nguồn đối chiếu trực tiếp trong kho mã nguồn:
- Kích thước binary phát hành (`crates/helix-servo-shell/target/release/helix-servo.exe`): **`115,312,640` bytes (`115.3 MB`)** (bản target-triple `target/x86_64-pc-windows-msvc/release/helix-servo.exe`: `114,396,672` bytes; debug: `206,198,272` bytes).
- Tải `about:blank` idle (`docs/phase-14.3/data/gui_vs_brave_comparison.txt`):
  - `procs = 3`, **`priv = 238.23 MB`**, **`ws = 162.10 MB`**, `threads = 83`, `handles = 1,317`.
- `HELIX_5_TABS_IDLE`: `procs = 7`, `priv = 297.19 MB`, `ws = 305.53 MB`.
- `HELIX_10_TABS_IDLE`: `procs = 12`, `priv = 360.52 MB`, `ws = 479.79 MB`.
- Hiệu năng GUI GPU thật (`docs/phase-14.3/data/release_gpu_gui_stats.txt`, NVIDIA GeForce RTX 3050 Laptop GPU, `interop=true`, `cpu_fallback_frames=0`):
  - **480p:** `init_ms = 626.79 ms`, `frames = 390`, `gpu_frames_ready = 108`, `gpu_frames_presented = 130`.
  - **720p:** `init_ms = 498.45 ms`, `frames = 459`, `gpu_frames_ready = 112`, `gpu_frames_presented = 143`.
  - **1080p:** `init_ms = 532.31 ms`, `frames = 384`, `gpu_frames_ready = 108`, `gpu_frames_presented = 124`.
- Phiên bản dependency hiện tại trong `crates/helix-servo-shell/Cargo.lock`:
  - `servo = 0.9.0`
  - `surfman = 0.14.0`
  - `winit = 0.30.13`
  - `softbuffer = 0.4.8`
  - `icu_normalizer = 2.1.1` (ghi chú trong `chrome.rs`: `helix-paint`/`parley` yêu cầu `icu_normalizer ^2.4.0` nên đã bị tách khỏi workspace Servo!)
  - `gpui`: **không có mặt** trong `Cargo.lock`.

## 3. Phân tích kỹ thuật: GPUI / GPUI Kit so với `winit` + `surfman::wgl`

| Tiêu chí | Hiện tại (`winit` + `surfman::wgl` + GL Chrome) | GPUI / GPUI Kit |
| --- | --- | --- |
| Tương thích rendering pipeline | **Trực tiếp:** cùng `ID3D11Device` & WGL context với `Servo 0.9.0` (`window_rc.surfman_details()`), blit chrome bằng 1 texture GL + `blit_framebuffer` | **Xung đột kiến trúc:** GPUI trên Windows tự khởi tạo pipeline **DirectX/Blade/Direct3D11 riêng** và event loop/windowing riêng, tách biệt khỏi `surfman::wgl` của Servo 0.9.0 |
| Chi phí GPU/RAM (8 GB RAM) | **1 GPU context** (`window_rc` + `offscreen_rc`); `about:blank = 162.10 MB WS` | **2 GPU contexts** + texture staging/swapchain bổ sung + DirectWrite caches → tăng Private Bytes và rủi ro đồng bộ adapter LUID trên laptop GPU kép (iGPU/dGPU) |
| Xung đột dependency & `Cargo.lock` | **0 crate mới**; tránh hoàn toàn xung đột `icu_normalizer ~2.1.1` | Kéo theo đồ thị crate rất lớn (Blade/DirectX bindings, DirectWrite, async executor riêng, bộ text shaping/layout riêng), nguy cơ cao xung đột phiên bản `icu_*` / `windows` / `winit` với Servo `0.9.0` |
| Dung lượng binary & thời gian biên dịch MSVC | `115.3 MB` release; biên dịch tăng dần nhanh trên 8 GB RAM | Tăng mạnh kích thước binary & áp lực RAM khi link MSVC (nguy cơ OOM trên máy 8 GB nếu không tách process) |
| Tuân thủ `#![forbid(unsafe_code)]` | **`chrome.rs` và `window.rs` 100% safe Rust** | Nhiều tích hợp DirectX/Win32 COM và custom surface embedding đòi hỏi `unsafe` shim mới |
| Chất lượng Typography / IME / Accessibility / Widget phức tạp | **Hạn chế:** `glyph_5x7` chỉ vẽ ASCII thô, chưa có DirectWrite/HarfBuzz shaping cho tiếng Việt/CJK trong Chrome, chưa có UIA accessibility tree hoàn chỉnh | **Mạnh hơn hẳn:** layout flexbox kiểu GPU, font shaping/antialiased qua DirectWrite, component hệ thống phong phú (khi GPUI là chủ sở hữu cửa sổ chính) |

## 4. Quyết định (`KEEP` / `DEFER`)

1. **Quyết định Phase 15:** **GIỮ NGUYÊN (`KEEP`)** kiến trúc `winit 0.30.13` + `surfman 0.14.0 (WGL + WGL_NV_DX_interop)` + Chrome RGBA-to-GL-texture hiện tại.
2. **Trạng thái GPUI / GPUI Kit:** **HOÃN (`DEFER`)** — chưa tích hợp trong Phase 15.
3. **Không sử dụng:** Tiếp tục cấm tuyệt đối Wry, WebView2, Electron, Chromium.

## 5. Lý do quyết định

- Hiện tại **nút thắt sản phẩm của Helix Browser không phải là khung vẽ thanh tab/omnibox**, mà là: (1) lưu trữ hồ sơ bền vững (`user_data.rs`), (2) vòng đời tab đầy đủ (`duplicate`/`reorder`/`restore`/`private`/`crash recovery`), (3) tối ưu bộ nhớ (đặc biệt `browser` process `222.7 MB` Private ở `about:blank`), và (4) hoàn thiện media/security/network trên Servo `0.9.0`.
- Di chuyển sang GPUI lúc này sẽ **phá vỡ đường trình diễn GPU zero-copy đã kiểm chứng ở ADR-0047** (`0` CPU fallback trên 480p/720p/1080p) mà không giải quyết được bất kỳ nút thắt bộ nhớ hay bảo mật nào.
- Lựa chọn **nâng cấp tăng dần (incremental)** trên Chrome hiện tại giải quyết đúng nhu cầu ngắn hạn với **0 MB RAM phụ trội** và **0 crate mới**.

## 6. Lộ trình điều kiện để xem xét lại ADR-0048 (Revisit Triggers)

Chỉ mở lại đề xuất chuyển sang GPUI (hoặc giải pháp tương đương như vẽ Chrome bằng font rasterizer nhẹ có hỗ trợ Unicode/UIA) khi **đồng thời** thỏa mãn:
1. Nhu cầu UX thực tế yêu cầu **tiếng Việt/Unicode có dấu, IME nâng cao, menu popup phức tạp, DevTools/Settings UI giàu tương tác**, hoặc **accessibility (Windows UI Automation)** không còn đáp ứng được bằng `chrome.rs` hiện tại.
2. Có một **PoC cô lập** chứng minh chia sẻ được texture `ID3D11Texture2D` giữa `Servo 0.9.0` (`surfman::wgl`) và DirectX/Blade của GPUI trên cùng `adapter_luid` với `cpu_readback = 0`, không tăng Private Bytes quá `+25 MB`, và không làm OOM tiến trình link MSVC trên máy `8 GB RAM`.
3. Xử lý sạch xung đột phiên bản `icu_normalizer` (`2.1.1` vs `^2.4.0`) trong `Cargo.lock` mà không phải fork Servo.

## 7. Giải pháp trung gian ít rủi ro hơn trước khi tính đến GPUI

Nếu mục tiêu kế tiếp ở Phase 16 chỉ là **làm đẹp chữ tiếng Việt và biểu tượng vector sắc nét trong thanh Chrome**, hướng chi phí thấp nhất (giữ nguyên `ADR-0047`) là tái sử dụng chính **WebRender/Servo** hoặc một rasterizer font nhẹ (`ab_glyph` **đã có sẵn** trong `Cargo.lock` — dòng 6: `ab_glyph = 0.2.33`!) để vẽ text Unicode sắc nét lên cùng `chrome_tex` mà **không cần đổi windowing/GPU context hay thêm 1 byte dependency mới**.
