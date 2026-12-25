# Báo cáo Kiểm thử Tổng hợp Phase 14.2 (`helix-servo-shell` + `helix-media`)

- **Ngày thực thi:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Toolchain:** Rust MSVC `1.99.1-x86_64-pc-windows-msvc` · Visual Studio Build Tools 2022 · LLVM/Clang
- **Định dạng & Lint tĩnh:**
  - `cargo fmt -- --check` (`helix-servo-shell` & `helix-media`): **PASS**.
  - `cargo clippy --all-targets --features servo-engine -- -D warnings`: **PASS** — **0 cảnh báo Helix** *(7 cảnh báo cũ trong `patches/servo-net-0.9.0`)*.
  - Root 19-crate workspace: **không bị sửa đổi** từ `3db8e9e`.

---

## Toàn bộ Bộ Kiểm thử MSVC (`66 / 66 PASS` — 0 Failed, 0 Ignored, 0 Flake)

| Bộ kiểm thử | Số test | Kết quả | Thời gian | Nội dung chính |
|---|---:|---|---:|---|
| Unit tests (`src/lib.rs`) | 13 | **PASS** | `0.01 s` | Tabs, input, security, chrome logo, memory profiler, metrics |
| `tests/frame_lifecycle.rs` | 4 | **PASS** | `6.82 s` | Frame generation, AppContainer screenshot, 100-iter sync |
| `tests/lifecycle_stress.rs` | 3 | **PASS** | `1.45 s` | 10-tab rapid switch, invalid URLs, shutdown |
| `tests/media_av_sync_regression.rs` *(mới 14.2)* | 11 | **PASS** | `55.34 s` *(debug)* | **`seek_loop_resync_30s` (`dropped=0`, `med=21.5ms`, `slope=-0.046ms/s`)**, seek middle/end/rapid/paused/resume/buffering/restart, generation rejection |
| `tests/media_codec_validation.rs` | 1 | **PASS** | — | Real decode `480p`/`720p`/`1080p` (`hw=true`), `WAV`, `MP3`, WebM/Ogg probe, `5/5` malformed safe |
| `tests/media_d3d11_shared_texture.rs` *(mới 14.2)* | 9 | **PASS** | `1.86 s` | **`SHARED_NTHANDLE` + `NV12` VRAM `5/5`**, cross-process Low-IL `DuplicateHandle`, BT.601/BT.709/range, RTX 3050 ≠ Intel UHD LUID, `WAIT_TIMEOUT (0x102)`, 1.000 vòng VRAM `-6.37 MB`, crash release |
| `tests/media_hardening_security.rs` | 4 | **PASS** | `0.41 s` | Kernel Low-IL Restricted Token, `SelfSecurityProbe`, `AuthHello` replay, dup `CreatePlayer`, 2.500 fuzz input (`0` panic) |
| `tests/media_lifecycle_stress.rs` | 1 | **PASS** | `41.07 s` | 100 chu kỳ lifecycle + mid-playback crash recovery Low-IL |
| `tests/media_memory_and_security_p14_2.rs` *(mới 14.2)* | 3 | **PASS** | `7.47 s` | `FrameSlotRing` backpressure/retire, **`5 mixed` (`396.15 MB < 512 MiB`, `45/45` frame cả 5 luồng)**, chặn lệnh đặc quyền từ Renderer bridge |
| `tests/media_poc_integration.rs` | 2 | **PASS** | `3.43 s` | Real MP4/WAV playback (`dropped=0`, `avg_drift=24.9ms` ngay cả bản Debug!) + negative tests |
| `tests/media_servo_web.rs` | 1 | **PASS** | `4.87 s` | Live `<video>` trong `AppContainer` (`-M --headless`) |
| `tests/network_loading.rs` | 2 | **PASS** | `4.74 s` | Redirects, chunked, gzip, range, abort, IPv6, live HTTPS |
| `tests/origin_isolation_sop.rs` | 4 | **PASS** | `9.04 s` | Cross-port/scheme/host isolation, SOP DOM/postMessage/cookie/opaque iframe *(không còn flake)* |
| `tests/sandbox_crash_recovery.rs` | 1 | **PASS** | `11.66 s` | Kill 1 `AppContainer` renderer không ảnh hưởng browser & sibling tab |
| `tests/web_platform_apis.rs` | 3 | **PASS** | `4.97 s` | `canPlayType`, private browsing isolation, Web API matrix |
| `tests/wpt_compat.rs` | 4 | **PASS** | `4.91 s` | IntersectionObserver, DOM geometry, CORS/CSP/Referrer, Storage/IDB dưới AppContainer |
| **Tổng cộng** | **66** | **66 / 66 PASS** | — | **`LEFTOVER_HELIX = 0`** |
