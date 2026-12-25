# Báo cáo kiểm thử tổng hợp (`Phase 14.3 Test Report`) — Helix Browser

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Toolchain:** Rust MSVC `1.99.1-x86_64-pc-windows-msvc` · Windows 11 25H2 Pro x64 · RTX 3050 (`luid=0xfee3`)  
**Ngày kiểm chứng:** 2026-12-25  

## 1. Kết quả tổng thể

- **`cargo fmt --check`:** **PASS** (`0` khác biệt).
- **`cargo clippy --no-deps --all-targets --features servo-engine -- -D warnings`:** **PASS** (`0` cảnh báo trên `helix-servo-shell` và `helix-media`).
- **Kiểm toán tĩnh an toàn Rust:**
  - `std::mem::transmute`: **`0`** lần dùng trong mã nguồn.
  - `#![forbid(unsafe_code)]`: được xác minh trên `helix-servo-shell/src/{lib.rs, main.rs, gpu_media.rs, bin/media_benchmark.rs}`.
  - `.unwrap()` runtime trong mã production (`broker.rs`, `sandbox.rs`, `pipe.rs`, `wasapi.rs`, `utility.rs`, `wgl_interop.rs`, `gpu_media.rs`): **`0`**.
- **Toàn bộ `cargo test --features servo-engine`:** **`76/76 PASS`** (`0 failed`, `0 ignored` — gồm **66** bài kiểm thử kế thừa từ Phase 14.2 và **10** bài kiểm thử mới của Phase 14.3).

## 2. Bảng chi tiết từng binary kiểm thử

| Bộ kiểm thử | Pass | Fail | Ignored | Thời gian | Ghi chú trọng tâm |
|---|---:|---:|---:|---:|---|
| Unit tests (`helix-servo-shell` lib) | 13 | 0 | 0 | `0.01s` | Logic điều phối shell, chrome, router |
| `frame_lifecycle` | 4 | 0 | 0 | `7.90s` | Chu trình frame & render loop |
| `lifecycle_stress` | 3 | 0 | 0 | `1.48s` | Tạo/đóng tab liên tiếp |
| `media_av_sync_regression` | **11** | 0 | 0 | `55.80s` | Hồi quy `BUG-14.1-SYNC-01` + Stage G pre-buffer `40 ms`/`120 ms` |
| `media_codec_validation` | 1 | 0 | 0 | `9.03s` | Xác thực codec H.264/AAC/WAV/MP3 |
| `media_d3d11_shared_texture` | **9** | 0 | 0 | `1.76s` | DXGI `SHARED_NTHANDLE`, BT.601/BT.709, multi-adapter, 1.000 stress |
| `media_gpu_sync_and_recovery_p14_3` *(mới — Stage E)* | **4** | 0 | 0 | `5.58s` | `WAIT_TIMEOUT`, 1.000 handoffs + 50 resize, 10 device recreate, 20 crash + từ chối `ConfigureGpuTarget` trên wire |
| `media_hardening_security` | **4** | 0 | 0 | `0.45s` | Fuzz 2.500 input, replay `AuthHello`, Low-IL probe |
| `media_idle_ttl_p14_3` *(mới — Stage H)* | **4** | 0 | 0 | `1.71s` | 0 spawn lúc nghỉ, recycle sau `idle_ttl`, bảo vệ player sống, crash trong TTL |
| `media_lifecycle_stress` | 1 | 0 | 0 | `45.25s` | 100 chu kỳ tạo/phát/dừng dưới Low-IL |
| `media_memory_and_security_p14_2` | 3 | 0 | 0 | `7.69s` | `FrameSlotRing`, `5 mixed < 512 MiB`, từ chối lệnh đặc quyền bridge |
| `media_poc_integration` | 2 | 0 | 0 | `3.53s` | MP4/WAV play/pause/seek/stop & negative auth tests |
| `media_sandbox_logonsid_p14_3` *(mới — Stage F)* | **2** | 0 | 0 | `4.35s` | `LogonSid` SDDL, loại `TokenUser`, `user_r=true`, DXVA 480p/720p/1080p + WASAPI |
| `media_servo_web` | 1 | 0 | 0 | `5.01s` | `<video>` trong `AppContainer` `canPlayType` & render |
| `network_loading` | 2 | 0 | 0 | `3.95s` | Redirect, chunked, gzip, Range, IPv6 & HTTPS |
| `origin_isolation_sop` | 4 | 0 | 0 | `7.01s` | Cross-scheme/cross-port AppContainer, same-origin reuse, SOP |
| `sandbox_crash_recovery` | 1 | 0 | 0 | `11.76s` | Kill 1 content process giữ sống Browser & tab khác |
| `web_platform_apis` | 3 | 0 | 0 | `5.18s` | Codec probe, private browsing, ma trận Web APIs |
| `wpt_compat` | 4 | 0 | 0 | `4.91s` | IntersectionObserver, CORS/CSP, DOM/Geometry, IndexedDB |
| **Tổng cộng** | **76** | **0** | **0** | — | **100% PASS** |

## 3. Các lỗi thực tế được test phát hiện và xử lý

1. **`utility.rs` (`DropLate` KeyedMutex leak):** Đã sửa để trả ngay `key=1 -> key=0` khi hủy khung hình trễ hoặc lệch thế hệ.
2. **`broker.rs` (D3D11 pipe-vs-process teardown race `os error 232`):** Đã thêm `LiveUtility::disconnected: Arc<AtomicBool>` và cơ chế retry-once trong `create_player()`.
3. **`media_idle_ttl_p14_3.rs` (parallel temp file collision `0x80070020`):** Đã tách thư mục tạm theo `tag + pid`.
4. **6 lỗi Clippy pedantic (`gpu_media.rs`, `window.rs`) & 3 lỗi (`media_gpu_sync_and_recovery_p14_3.rs`):** Đã xử lý sạch trước khi chạy toàn bộ suite.

## 4. Hạng mục `NOT TESTED` (báo cáo trung thực)

- **Soak liên tục 30 phút wall-clock:** `NOT TESTED` (thực hiện soak `30s` và `300s` Release ở Stage J).
- **Mô phỏng TDR `DXGI_ERROR_DEVICE_REMOVED` ở cấp driver kernel thật:** `NOT TESTED` (chỉ kiểm chứng luồng `recreate_if_removed()` và từ chối sai `adapter_luid`).
