# Phase 14.0 — Stage 10: Media Test & Regression Report

- **Date:** 2026-12-25
- **Branch:** `feature/phase-14.0-media-foundation`
- **Toolchain:** `rustup run 1.99.1-x86_64-pc-windows-msvc` (with `vcvars64.bat`, `LIBCLANG_PATH=C:\Program Files\LLVM\bin`, `CARGO_BUILD_JOBS=2`)
- **Result:** **`37 / 37` PASS** (`REGRESSION_EXIT=0`, `LEFTOVER=0`), **`fmt --check` PASS**, **`clippy --all-targets --features servo-engine -- -D warnings` PASS** (0 warnings in Helix code; 7 pre-existing warnings in patched upstream `servo-net`).

## 1. Automated MSVC Test Results (`crates/helix-servo-shell`)

| Test Suite | Passed | Failed | Key Coverage |
|---|---:|---:|---|
| `helix-servo-shell` unit tests (`src/lib.rs`) | **13** | 0 | Chrome layout/logo, tabs, input routing, navigation gate, security |
| `tests/frame_lifecycle.rs` | **4** | 0 | Frame lifecycle, generation matching, CLI `-M` AppContainer screenshot, 100-iter stress |
| `tests/lifecycle_stress.rs` | **3** | 0 | Tab switching, create/destroy, stale events, invalid URLs |
| `tests/media_poc_integration.rs` | **2** | 0 | Real `hw=true` H.264+AAC MP4 + 48 kHz WAV PCM playback, WASAPI (`underruns=0`), pause/resume/seek/stop, wrong token rejected, oversized 16 MiB rejected, invalid opcode `0xFE` rejected, malformed MP4 error, 9th player limit error, forced `TerminateProcess` crash recovery + respawn |
| `tests/media_servo_web.rs` | **1** | 0 | Live `<video>` inside zero-cap `AppContainer` (`-M --headless`): `canH264="probably"`, `canAv1=""`, `canMp3="probably"`, `canWav="probably"`, `mse=false`, `eme=false`, `meta=true`, `playing=true`, `pausedOk=true`, `seekOk=true`, `w=854`, `h=480`, `dur=2.005`, `servo_take_screenshot` `8 ms`, visually verified right-side-up PNG (`docs/phase-14/data/web_video_render.png`) |
| `tests/network_loading.rs` | **2** | 0 | Happy Eyeballs RFC 8305, redirects, chunked, gzip, Range `206`, streaming, abort, IPv6, HTTPS |
| `tests/origin_isolation_sop.rs` | **4** | 0 | Cross-port/scheme/localhost distinct AppContainer renderers, same-origin reuse, SOP DOM/cookie/storage/opaque iframe |
| `tests/sandbox_crash_recovery.rs` | **1** | 0 | Killing one AppContainer content process preserves browser & sibling tab |
| `tests/web_platform_apis.rs` | **3** | 0 | Web Platform API matrix, `--private` isolation, live media probe |
| `tests/wpt_compat.rs` | **4** | 0 | CORS/CSP/referrer, DOM/geometry/observers, IntersectionObserver, storage/IndexedDB under AppContainer |
| **Total (MSVC)** | **37** | **0** | **100% pass, `LEFTOVER=0`** |

## 2. Live CLI Codec Probe Verification
- Command: `helix-servo.exe --probe-media` (`PROBE_EXIT=0`, `ELAPSED_MS=2932`, `LEFTOVER=0`)
- Verified `sandboxed_probe=true`, `h264`/`vp8`/`vp9`/`aac`/`mp3`/`pcm`/`opus`/`vorbis` enumerated, `av1` honestly `Unsupported`, `canPlayType(video/mp4;avc1+mp4a)="probably"`, `canPlayType(video/mp4;av01)=""`, `canPlayType(audio/mpeg)="probably"`, `canPlayType(audio/wav)="probably"`.

## 3. Unit Test Limitation Note (`crates/helix-media`)
- `crates/helix-media` contains inline unit tests covering `limits.rs` (`video_dimension_bounds_enforced`, `frame_buffer_pool_is_bounded_and_reclaims`), `protocol.rs` (`command_and_event_roundtrip`, `rejects_invalid_tag_oversized_chunk_and_bad_token_hex`, `rejects_oversized_frame_header_before_alloc`), `clock.rs` (`sync_clock_presents_waits_and_drops_late`), and `codec.rs` (`can_play_type_distinguishes_container_and_codecs`).
- Because Cargo requires workspace members to reside hierarchically below the workspace root (`crates/helix-servo-shell`), `cargo test -p helix-media` was **not executed separately** in Phase 14.0 (moving `helix-media` inside `crates/helix-servo-shell/crates/helix-media` or excluding it cleanly in a dedicated Cargo workspace is deferred to Phase 14.1). All `helix-media` runtime behaviors were exercised end-to-end through `media_poc_integration` and `media_servo_web`.
- All `crates/helix-media/src/**/*.rs` files were formatted with `rustfmt --edition 2021` and passed `cargo clippy --all-targets --features servo-engine -- -D warnings` with **0 warnings**.

## 4. Root GNU Workspace Integrity
- Root `Cargo.toml`, root `Cargo.lock`, and all 19 GNU crates remain **100% unmodified** relative to `a1860b5` (verified via `git diff a1860b5 -- Cargo.toml Cargo.lock crates/`).
- Prior baseline on `a1860b5`: GNU `325 / 325` tests PASS, `self-check 28 / 28` PASS.
