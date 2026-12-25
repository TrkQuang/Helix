# Báo cáo kỹ thuật tổng kết Phase 14.3 (`PHASE-14.3-REPORT`) — Helix Browser

**Tên phase:** Native GPU Presentation, WebRender External Images & Media Sandbox Finalization  
**Nhánh Git:** `feature/phase-14.3-native-gpu-presentation` (tách từ `feature/phase-14.2-zero-copy-media @ 7c47d24`)  
**Ngày hoàn tất:** 2026-12-25  
**Phần cứng kiểm chứng:** Intel Core i5-12500H · `8 GB DDR4-3200` single-channel · `NVIDIA GeForce RTX 3050 Laptop GPU` (`3962 MB`, `luid=0xfee3`) + `Intel(R) UHD Graphics` (`128 MB`) · NVMe SSD · Windows 11 25H2 Pro x64  
**Toolchain:** Rust MSVC `1.99.1` · Visual Studio Build Tools 2022 (`14.44.35230.0`) · Windows SDK `10.0.22621` · `windows 0.62.2` · `Servo 0.9.0`  

## 1. Tóm tắt điều hành

Phase 14.3 đã chuyển đổi **đường ống trình diễn media production** của Helix từ `CPU BGRA8 readback + SoftwareRenderingContext` sang **100% GPU Zero-Copy Presentation (`WMF DXVA NV12 -> IMFDXGIBuffer -> D3D11 SHARED_NTHANDLE -> DuplicateHandle -> WGL_NV_DX_interop -> HelixMediaExternalImages -> WebRender -> WindowRenderingContext -> HWND`)**, đồng thời hoàn thiện bảo mật Media Utility bằng cách **thay `OW` bằng `LogonSid` và loại bỏ thành công `TokenUser` khỏi `RestrictedSids`** (kernel thực sự chặn cả đọc lẫn ghi `%USERPROFILE%`).

**Kết luận phát hành:** **`GO`** (cho phạm vi Phase 14.3 Desktop Windows 11 x64; ghi nhận trung thực các hạng mục `NOT TESTED` dài hạn như soak 30 phút và TDR driver thật).

## 2. Bảng Quality Gates (`G1`–`G13`)

| Gate | Tiêu chí | Trạng thái | Bằng chứng đo trực tiếp |
|---|---|---|---|
| **G1** | Kiến trúc GPU không phụ thuộc ANGLE/Chromium (`ADR-0047`) | **PASS** | `surfman::wgl` + C shim `wgl_dx_interop_shim.c`; `0` crate mới trong `Cargo.lock`. |
| **G2** | Cửa sổ GPU native (`WindowRenderingContext`) & fallback `--cpu-render` | **PASS** | `RENDER_BACKEND=gpu-wgl-d3d11 adapter="NVIDIA GeForce RTX 3050 Laptop GPU" luid=0xfee3 interop=true`; `--cpu-render` hoạt động sạch. |
| **G3** | Cầu nối WebRender `ExternalImage` (`#![forbid(unsafe_code)]`) | **PASS** | `WEBRENDER_MEDIA_HANDLER=helix-gpu-wgl-d3d11`; `HelixTopDownMediaWrapper` sửa orientation UV top-down. |
| **G4** | Loại bỏ hoàn toàn CPU readback trên đường ống GPU | **PASS** | **`cpu_readback_frames=0, cpu_fallback_frames=0`** trên `480p`, `720p`, `1080p`, `10+1` GUI. |
| **G5** | Trình diễn video GUI mượt trên Release (`> 30` frames / `5 s`) | **PASS** | Sau bản vá `painter.rs`: `480p: 108/130 frames (t=4.87s)`, `720p: 112/143 (t=4.83s)`, `1080p: 108/124 (t=4.83s)`, `10+1: 46/57 (t=2.71s)`. |
| **G6** | Đồng bộ GPU, `WAIT_TIMEOUT`, resize, device recreate & crash recovery | **PASS** | `media_gpu_sync_and_recovery_p14_3` **4/4 PASS** (vá `DropLate` leak & `os error 232` teardown race); `1.000 handoffs = 81.3 ms`. |
| **G7** | Sandbox `LogonSid`, loại bỏ `TokenUser` & chặn đọc/ghi `%USERPROFILE%` | **PASS** | `S-1-5-5-0-806029`, **`user_r=true, user_w=true, win_temp_w=true, il=0x1000, restricted=true`**, DXVA 480p/720p/1080p + WASAPI `gpu_frames=3, cpu_frames=0`. |
| **G8** | WASAPI pre-buffering (`40 ms` / `120 ms`) & hồi quy A/V sync | **PASS** | `media_av_sync_regression` **11/11 PASS** (`med=18.8 ms`, `max=39.2 ms`); soak 300s Release **`slope=+0.001 ms/s`**, `med=20.0 ms`, `p95=27.8 ms`. |
| **G9** | Thu hồi Media Utility rảnh theo `idle_ttl = 15 s` (5 bất biến) | **PASS** | `media_idle_ttl_p14_3` **4/4 PASS** (0 spawn lúc nghỉ, recycle về 0 MB, không cắt player sống, crash recovery sạch). |
| **G10** | Full MSVC test, `fmt`, `clippy`, `dumpbin` & an toàn Rust | **PASS** | **`76/76 PASS`**, `0` warnings Clippy, `0` `transmute`, `0` `.unwrap()`, `0` DLL bị cấm (`helix-servo.exe = 115,312,640 B`). |
| **G11** | Ngân sách bộ nhớ `5 mixed < 512 MiB` Job Object hard cap | **PASS** | `WORKLOAD_5_MIXED: frames=450, peak_priv=404.08 MB (< 512 MiB)`. |
| **G12** | So sánh công bằng GUI-vs-GUI với Brave Stable `159.1.101.68` | **PASS** | Helix thắng **7/7 kịch bản về Working Set** (`−22.7%` đến `−56.9%`), `10 tabs` thắng cả Private Bytes (`360.52` vs `397.98 MB`). |
| **G13** | Bảo toàn 19 crate gốc, nhánh cũ & đủ 17 báo cáo tiếng Việt | **PASS** | `ROOT-DIFF = 0`, `main`/`14.0`/`14.1`/`14.2` nguyên vẹn, `MD_COUNT = 17`, `LEFTOVER_HELIX = 0`. |

## 3. Các lỗi gốc thực tế được phát hiện & khắc phục trong Phase 14.3

1. **UV bị lật ngược dọc ở `WebRenderExternalImageHandlers`:** sửa qua `HelixTopDownMediaWrapper` đảo `uv0.y ↔ uv1.y` cho `WebRenderImageHandlerType::Media`.
2. **Đụng độ `VideoFrameData::Texture(u32)` đa tiến trình `-M`:** giải quyết bằng `gpu_token: u32` duy nhất toàn cục do `GpuFrameRegistry` (Browser Process) cấp.
3. **Rò rỉ `IDXGIKeyedMutex` khi `DropLate` / `DropStaleGeneration` (`utility.rs`):** trả khóa `1 -> 0` ngay cho Producer khi bỏ khung.
4. **D3D11 pipe-vs-process teardown race `os error 232` (`broker.rs`):** bổ sung `LiveUtility::disconnected: Arc<AtomicBool>` và retry-once trong `create_player()`.
5. **Đứng hình GUI ở đúng `5` GPU frames (`patches/servo-paint-0.9.0/painter.rs`):** `MediaFrameRenderer::render()` gửi `updates` rỗng cho GL external image khiến WebRender picture cache ngừng gọi `lock()`. Bổ sung theo dõi `external_media_images` để invalidate tile và gọi `generate_frame(ANIMATED_PROPERTY)` — lập tức tăng từ `4–5` lên **`124–143` frames trình diễn mượt**!
6. **Vệ sinh mailbox `superseded` (`broker.rs`):** thêm cờ `latest_presented` tránh đẩy slot đã đọc vào hàng đợi `superseded`.

## 4. Hạng mục `NOT TESTED` & giới hạn còn lại

- **Soak liên tục 30 phút wall-clock:** `NOT TESTED` (đã chạy soak `30 s` và `300 s` Release).
- **Mô phỏng TDR `DXGI_ERROR_DEVICE_REMOVED` thực ở cấp driver kernel:** `NOT TESTED`.
- **Private Bytes nền của Browser Process (`~222–260 MB`):** vẫn cao hơn Brave browser (`~44–55 MB`), là mục tiêu tối ưu chính cho Phase 15.
- **Đếm `audio_underruns` giả ở đuôi EOF:** mỗi vòng lặp 3s ghi nhận `+8 underruns` khi luồng AAC cạn sớm hơn `video_eof`; có thể tắt cờ đếm sau `audio_eof` ở phase sau.

## 5. Danh mục đầy đủ 17 tài liệu tiếng Việt (`docs/phase-14.3/`)

1. `PHASE-14.3-ARCHITECTURE-AUDIT.md`
2. `ADR-0047-GPU-PRESENTATION-ARCHITECTURE.md`
3. `ANGLE-D3D11-INTEGRATION.md`
4. `GPU-FALLBACK-REPORT.md`
5. `WEBRENDER-EXTERNAL-IMAGES.md`
6. `GPU-RESOURCE-LIFECYCLE.md`
7. `GPU-SYNCHRONIZATION-REPORT.md`
8. `MEDIA-SANDBOX-FINALIZATION.md`
9. `LOGON-SID-PIPE-SECURITY.md`
10. `MEDIA-SECURITY-REGRESSION.md`
11. `MEDIA-AV-SYNC-REPORT.md`
12. `MEDIA-UTILITY-IDLE-TTL.md`
13. `MEDIA-PERFORMANCE-BENCHMARK.md`
14. `MEDIA-BRAVE-COMPARISON.md`
15. `PHASE-14.3-TEST-REPORT.md`
16. `RELEASE-DEPENDENCY-AUDIT.md`
17. `PHASE-14.3-REPORT.md`
