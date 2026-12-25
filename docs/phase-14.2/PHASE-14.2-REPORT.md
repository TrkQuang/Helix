# Báo cáo Tổng kết Phase 14.2 — Zero-Copy Media Pipeline, D3D11 Shared Texture & A/V Synchronization

- **Dự án:** Helix Browser (`https://github.com/TrkQuang/Helix`)
- **Nhánh:** `feature/phase-14.2-zero-copy-media` *(tách từ Phase 14.1 `2bdf534`; **chưa push, chưa merge**)*
- **Ngày hoàn tất:** 2026-12-25
- **Nền tảng & Phần cứng:** Windows 11 25H2 Pro x64 · Intel Core i5-12500H · 8 GB DDR4-3200 (single-channel) · NVIDIA GeForce RTX 3050 Laptop 4 GB (`luid=0x10040`) / Intel(R) UHD Graphics (`luid=0x11298`) · NVMe SSD
- **Toolchain:** Rust MSVC `1.99.1-x86_64-pc-windows-msvc` · Visual Studio Build Tools 2022 · LLVM/Clang
- **Kết luận Tổng thể Phase 14.2:** **`CONDITIONAL GO`** *(đạt toàn bộ mục tiêu A/V sync, D3D11 Shared NT Handle PoC, NV12 VRAM, `5 mixed < 512 MiB`, bảo mật & benchmark Release; giữ nguyên trạng thái trung thực **`G6 = BLOCKED`** vì `Servo 0.9.0` + `SoftwareRenderingContext` chưa hỗ trợ import `DXGI NT handle` trực tiếp vào WebRender)*

---

## 1. Bảng Cổng Chất lượng (Quality Gates `G1`–`G14`)

| Gate | Tiêu chí | Trạng thái | Bằng chứng Thực nghiệm |
|---|---|---|---|
| **G1** | Git Safety & Baseline Integrity | **PASS** | Nhánh `feature/phase-14.2-zero-copy-media` tách từ `2bdf534`; `main` (`91a7a5e`), `14.0` (`3db8e9e`), `14.1` (`2bdf534`) và 18 crate gốc hoàn toàn nguyên vẹn; không push/merge/PR |
| **G2** | Sửa triệt để `BUG-14.1-SYNC-01` | **PASS** | `WASAPI Stop()+Reset()`, `hw_pos_anchor`, `seek_generation`, sliding `VecDeque`, clamp seek vượt cuối. **Release `seek_loop_300s` (`100 loops`): `slope = +0.001 ms/s`, `max = 52.5 ms`, `dropped = 0/8910`** |
| **G3** | 11 Kiểm thử Hồi quy A/V Sync | **PASS** | `media_av_sync_regression.rs`: **11 / 11 PASS** (`seek_loop_resync_30s` Debug: `dropped=0`, `med=21.5 ms`, `slope=-0.046 ms/s`) |
| **G4** | PoC `D3D11 SHARED_NTHANDLE` + `KeyedMutex` | **PASS** | `media_d3d11_shared_texture.rs`: **9 / 9 PASS**; cross-process Low-IL `DuplicateHandle`; bắt raw `HRESULT` `WAIT_TIMEOUT (0x102)` |
| **G5** | Giải mã `NV12` VRAM & Chuyển màu GPU | **PASS** | `via_dxgi_vram=5/5` (test) & `30/30` (bench) trên `480p`/`720p`/`1080p`; `BT.601`/`BT.709`/`Limited`/`Full` xác minh pixel thực; **`1.15 ms` @ `1080p` (`0.0 MiB/s` CPU copy)** |
| **G6** | Tích hợp Zero-Copy Trực tiếp Vào WebRender | **`BLOCKED`** | `engine.rs:634` dùng `SoftwareRenderingContext` (CPU `swgl` + `softbuffer`); `servo-media-player-0.9.0/src/video.rs` chỉ có `VideoFrameData::{Raw, Texture(u32), OESTexture(u32)}`, không có Windows NT handle. **Không giả lập zero-copy!** |
| **G7** | Khắc phục `5 mixed` dưới trần cứng **`512 MiB`** | **PASS** | **Giữ nguyên `512 MiB`:** Release **`peak_priv = 405.72 MB`**, `peak_ws = 250.99 MB`, `450/450` frames, `0` OOM (`-106.03 MB` so với Phase 14.1 `511.75 MB → OOM`) |
| **G8** | Vòng đời Tài nguyên & `FrameSlotRing` | **PASS** | `FrameSlotRing` 6 trạng thái (`Free/Decoding/Ready/InUse/Presented/Retired`); `TEXTURE_LIFECYCLE_1000` (`vram_delta=-6.37 MB`); `100` chu kỳ lifecycle; crash recovery dọn sạch handle |
| **G9** | Bảo mật Sandbox & `TokenUser` Audit | **PASS** | Renderer `AppContainer` (`Caps=0`, `Low IL 0x1000`); Media Utility `Restricted Token + Low IL 0x1000 + Job 512 MiB`; chặn `ExportSharedTestFrame` từ Renderer bridge; hoàn tất audit 8 điểm `TokenUser` |
| **G10** | Đa Adapter & Fallback An toàn | **PASS** | Chặn lệch LUID **`RTX 3050 (0x10040) != Intel UHD (0x11298)`**; từ chối handle lỗi (`0`, `MAX`, `0xDEAD_BEEF`); giữ nguyên fallback CPU `BGRA8` |
| **G11** | Audit `unsafe` & Rust Safety | **PASS** | `helix-servo-shell`: **`0` `unsafe`** (`#![forbid(unsafe_code)]`); `helix-media`: **`118` khối `unsafe`** cô lập trong 10 file FFI, **`0` `transmute`**, **`0` runtime `.unwrap()`** |
| **G12** | Release `thin-LTO` Build & Zero Forbidden DLL | **PASS** | `helix-servo.exe` `115,098,112 B` (`109.77 MiB`); `dumpbin /dependents`: **0** GStreamer / FFmpeg / OpenSSL 1.1.x |
| **G13** | So sánh Công bằng Với Brave & Tài liệu Tiếng Việt | **PASS** | Đủ **17 / 17** báo cáo & ADR tiếng Việt trong `docs/phase-14.2/`; so sánh cây tiến trình đầy đủ với Brave `159.1.101.68` (`LEFTOVER_HELIX=0`) |
| **G14** | Minh bạch Số lần Copy CPU / GPU Thực tế | **PASS** | Báo cáo rõ từng bản sao trên cả pipeline Production (`G6=BLOCKED`) và pipeline PoC (`NV12` GPU) ở Mục 2 |

---

## 2. Phân tích Số lần Copy CPU & GPU Thực tế (`G14`)

| Đường Pipeline | Giải mã | Copy CPU (Utility→Pipe→Browser→WebRender) | Copy GPU (VRAM→VRAM) | Trạng thái |
|---|---|---:|---:|---|
| **Production hiện tại** (`SoftwareRenderingContext` + `BGRA8`) | WMF DXVA → Readback RGB32 | **`4` bản sao CPU** *(giải phóng drop/realloc bằng `write_video_frame_borrowed`)* | `0` | Đang chạy trên `helix-servo.exe` |
| **PoC Phase 14.2 — Pipeline B (`NV12 Shared`)** | WMF DXVA → `IMFDXGIBuffer` | **`0` bản sao CPU** | **`1` copy VRAM** (`CopySubresourceRegion` → `SharedGpuSurface`) | Đã kiểm chứng (`30/30`, **`1.08 ms`** @ `1080p`) |
| **PoC Phase 14.2 — Pipeline C (`NV12 + GPU VP`)** | WMF DXVA → `IMFDXGIBuffer` → `ID3D11VideoProcessor` | **`0` bản sao CPU** | **`2` bước GPU** (`CopySubresourceRegion` + `VideoProcessorBlt` sang `dst_bgra` shared) | Đã kiểm chứng (`0.0 MiB/s` CPU, **`1.15 ms`** @ `1080p`) |

---

## 3. Phân loại Trung thực: ĐÃ TRIỂN KHAI / ĐÃ KIỂM THỬ / CHƯA KIỂM THỬ / BLOCKED

- **ĐÃ TRIỂN KHAI & ĐÃ KIỂM THỬ:**
  - Sửa `BUG-14.1-SYNC-01` (`wasapi.rs`, `clock.rs`, `utility.rs`) + `11/11` regression tests + soak Release `30s` & `300s` (`100 loops`, `0` drop, `slope=+0.001 ms/s`).
  - PoC `D3D11 SHARED_NTHANDLE | SHARED_KEYEDMUTEX` + `WmfNv12GpuDecoder` + `D3d11Nv12Converter` + `keyed_mutex_acquire` raw vtable `HRESULT` + `DuplicateHandle` cross-process Low-IL + `9/9` tests + benchmark Release A/B/C/D/E.
  - Shared `Arc<D3d11VideoContext>`, `write_video_frame_borrowed`, `MAX_FRAME_POOL_SLOTS: 4→2`, `FrameSlotRing` → **`5 mixed` đạt `405.72 MB < 512 MiB` (Release)**.
  - Toàn bộ **`66 / 66` test MSVC PASS**, `0` clippy warning trên code Helix (`7` cảnh báo cũ `servo-net`).
- **CHƯA KIỂM THỬ (`NOT TESTED`):**
  - Soak liên tục **`30 phút`** (mới kiểm chứng `30 s` và `300 s`).
  - HDR10 / `P010` 10-bit, rotation metadata, anamorphic PAR.
  - Chạy thực tế trên máy chỉ có Intel UHD iGPU (chỉ test từ chối adapter mismatch giữa `RTX 3050` và `Intel UHD` trên cùng máy).
- **BỊ CHẶN (`BLOCKED`):**
  - **`G6` — Tích hợp zero-copy trực tiếp vào `WebRender` của `Servo 0.9.0`** (cần chuyển GUI sang ANGLE D3D11 và mở rộng `VideoFrameData` / `webrender_external_images.rs` ở Phase 14.3).
  - Loại bỏ hoàn toàn `TokenUser` khỏi `RestrictedSids` (cần thay `OW` pipe DACL bằng `LogonSid` duy nhất và tái kiểm chứng DXVA/WASAPI ở Phase 14.3).

---

## 4. Danh sách 17 Tài liệu Tiếng Việt Trong `docs/phase-14.2/`
1. `PHASE-14.2-REPORT.md` *(tài liệu này)*
2. `MEDIA-PIPELINE-AUDIT.md`
3. `MEDIA-AV-SYNC-FIX.md`
4. `MEDIA-AV-SYNC-TEST-REPORT.md`
5. `D3D11-SHARED-TEXTURE-ANALYSIS.md`
6. `DXGI-HANDLE-SECURITY.md`
7. `NV12-PIPELINE-REPORT.md`
8. `WEBRENDER-INTEGRATION-REPORT.md`
9. `MEDIA-MEMORY-OPTIMIZATION.md`
10. `GPU-FALLBACK-REPORT.md`
11. `MEDIA-PERFORMANCE-BENCHMARK.md`
12. `MEDIA-BRAVE-COMPARISON.md`
13. `MEDIA-RESOURCE-LIFECYCLE.md`
14. `MEDIA-SECURITY-REGRESSION.md`
15. `PHASE-14.2-TEST-REPORT.md`
16. `ADR-0045-D3D11-SHARED-TEXTURE.md`
17. `ADR-0046-MEDIA-FRAME-LIFECYCLE.md`
