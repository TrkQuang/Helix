# Báo cáo Kiểm thử Tổng hợp Phase 14.1 (`helix-servo-shell` + `helix-media`)

- **Ngày thực thi:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening` @ `7e16f37`
- **Toolchain:** Rust MSVC `1.99.1-x86_64-pc-windows-msvc` + Visual Studio Build Tools 2022 + LLVM/Clang

---

## 1. Kiểm tra Định dạng & Tĩnh (`fmt` / `clippy`)
- `cargo fmt -- --check` (`helix-servo-shell` & `helix-media`): **PASS**.
- `cargo clippy --all-targets --features servo-engine -- -D warnings`: **PASS** — **0 cảnh báo** trên mã Helix (`helix-media`, `helix-servo-shell`, tất cả test & binary). Có **7 cảnh báo cũ** không liên quan nằm trong crate vá upstream `patches/servo-net-0.9.0`.
- Root 19-crate workspace: **không bị sửa đổi** từ `3db8e9e`.

---

## 2. Kết quả Thực thi Toàn bộ Bộ Kiểm thử MSVC (`43 / 43 PASS`)

| Bộ kiểm thử | Số test | Kết quả | Thời gian | Ghi chú thực tế |
|---|---:|---|---:|---|
| Unit tests (`src/lib.rs`) | 13 | **PASS** | `0.01 s` | Tabs, input, security, chrome logo, memory profiler, metrics |
| `tests/frame_lifecycle.rs` | 4 | **PASS** | `6.02 s` | Bao gồm live multiprocess AppContainer screenshot & 100-iteration sync |
| `tests/lifecycle_stress.rs` | 3 | **PASS** | `1.40 s` | Rapid 10-tab switch, invalid URLs, clean shutdown |
| `tests/media_codec_validation.rs` *(mới 14.1)* | 1 | **PASS** | `8.23 s` | Real decode `480p`/`720p`/`1080p` (`hw=true`, `dropped=0`), `WAV`, `MP3`, WebM/Ogg probe, `5/5` malformed safe |
| `tests/media_hardening_security.rs` *(mới 14.1)* | 4 | **PASS** | `0.39 s` | Kernel Low-IL Restricted Token, `SelfSecurityProbe`, `AuthHello` replay, dup `CreatePlayer`, `player_id==0`, `NaN/Inf`, **2.500 fuzz inputs (0 panic)** |
| `tests/media_lifecycle_stress.rs` *(mới 14.1)* | 1 | **PASS** | `46.09 s` | **100 chu kỳ** ổn định trên `pid=5652` + mid-playback crash recovery respawn Low-IL `pid=3916` |
| `tests/media_poc_integration.rs` | 2 | **PASS** | `3.07 s` | Real MP4/WAV playback + pause/seek/stop + auth/oversized/opcode/limit/crash |
| `tests/media_servo_web.rs` | 1 | **PASS** | `4.85 s` | Live `<video>` trong `AppContainer` (`-M --headless`), `w=854`, `h=480`, `meta=true`, `playing=true`, `pausedOk=true`, `seekOk=true` |
| `tests/network_loading.rs` | 2 | **PASS** | `3.34 s` | Redirects, chunked, gzip, range, abort, IPv6 loopback, live HTTPS |
| `tests/origin_isolation_sop.rs` | 4 | **PASS** *(rerun)* | `7.18 s` | **Ghi nhận flake trung thực:** Lần chạy 1 (`task-5935`), test `sop_dom_postmessage_storage_cookie_and_opaque_iframes` báo thiếu `xhostCookie` do race timing khi tải iframe `localhost`; chạy lại ngay (`task-5944`) **4/4 PASS**. Không sửa test và không liên quan code Phase 14.1. |
| `tests/sandbox_crash_recovery.rs` | 1 | **PASS** | `24.08 s` | Kill 1 `AppContainer` content process không ảnh hưởng browser & sibling tab |
| `tests/web_platform_apis.rs` | 3 | **PASS** | `5.01 s` | `canPlayType` probe, private browsing isolation, Web API matrix |
| `tests/wpt_compat.rs` | 4 | **PASS** | `4.87 s` | IntersectionObserver, DOM geometry/observers, CORS/CSP/Referrer, Storage/IDB dưới AppContainer |
| **Tổng cộng** | **43** | **43 / 43 PASS** | — | **`LEFTOVER=0`** (`helix-servo.exe`) |

---

## 3. Hạn chế Kiểm thử
- Chưa có bitstream hợp pháp cho `VP8`/`VP9`/`Opus`/`Vorbis` trên máy host (thiếu `ffmpeg`).
- `origin_isolation_sop::sop_dom_postmessage_storage_cookie_and_opaque_iframes` có 1 lần flake timing thoáng qua dưới tải nặng (cần chờ sự kiện `xchild_host` ổn định hơn thay vì timeout cứng ở test phase sau).
- Chưa tích hợp fuzzing liên tục ngoài tiến trình (`libFuzzer`).
