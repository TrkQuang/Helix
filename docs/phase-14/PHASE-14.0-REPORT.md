# Phase 14.0 — Final Report: Windows Media Foundation & Secure Multimedia Architecture

- **Project:** Helix Browser (Rust + `servo = "=0.9.0"`, zero-capability Windows `AppContainer`)
- **Date:** 2026-12-25
- **Branch:** `feature/phase-14.0-media-foundation`
- **Starting HEAD:** `a1860b5` *(1 commit after Phase 13.5 commit `84108ce`: branding/logo commit `feat(branding): integrate official Helix logo, icons, and NTP hero mark`; preserved intact without reset/rebase)*
- **Overall Release Decision:** **`CONDITIONAL GO`** *(Core H.264/AAC MP4 + WAV PCM hardware-decoded playback works end-to-end inside Servo `0.9.0` AppContainer with zero upstream patches and zero third-party codec DLLs; MSE/EME/YouTube, AV1/WebM decode verification, release-profile benchmarks, and utility-process AppContainer remain open for Phase 14.1)*

---

## 1. Baseline & Git Provenance
- Started from clean `feature/phase-13.5-rendering-completeness` @ `a1860b5` (`parent = 84108ce`).
- Created `feature/phase-14.0-media-foundation` directly from `a1860b5`.
- Existing branches (`main` @ `507e88e`, `feature/phase-13.2-windows-appcontainer` @ `7768aca`, `feature/phase-13.3-memory-engineering` @ `2e5fb89`, `feature/phase-13.4-web-compatibility` @ `bf8e443`, `feature/phase-13.5-rendering-completeness` @ `a1860b5`) remain completely untouched.
- **No push, no merge, no PR, no history rewrite, no branch deletion.**

## 2. Architecture Decisions
Full rationale documented in [ADR-0042-MEDIA-BACKEND-SELECTION.md](ADR-0042-MEDIA-BACKEND-SELECTION.md), [MEDIA-ARCHITECTURE-ANALYSIS.md](MEDIA-ARCHITECTURE-ANALYSIS.md), and [MEDIA-TECHNOLOGY-COMPARISON.md](MEDIA-TECHNOLOGY-COMPARISON.md):
- **Selected backend:** Windows Media Foundation (`IMFSourceReader`, `MFTEnumEx`, optional `IMFDXGIDeviceManager`/D3D11 DXVA) + dedicated-thread **WASAPI** audio (`IAudioClient`, `IAudioRenderClient`, `IAudioClock`).
- **Isolation:** Dedicated lazily spawned **Media Utility Process** (`helix-servo.exe --media-process <pipe> <token>`) — **0 MB** RAM overhead on non-media tabs.
- **Transport:** **Dual unidirectional Windows Named Pipes** (`-cmd` / `-evt`) eliminating synchronous `ReadFile`/`WriteFile` deadlocks; exact-SID AppContainer DACL + Low Mandatory Label `S:(ML;;NW;;;LW)` + 32-byte CSPRNG `BCryptGenRandom` auth token (constant-time verify).
- **Upstream Servo patches:** **ZERO new upstream Servo patches required** — integrates cleanly via `ServoMedia::init_with_backend` + synchronous `ServoMedia::get()` before `ServoBuilder::build()` and before `servo::run_content_process()`.

## 3. Implemented Features
- **`crates/helix-media`** (`unsafe_code = "deny"`, isolated `#[allow(unsafe_code)]` only in `wmf/`, `wasapi.rs`, `pipe.rs`):
  - Bounded binary IPC protocol (`limits.rs`, `protocol.rs`), `FrameBufferPool` (`4` slots/player), `AvSyncClock` (`clock.rs`), MIME/codec parser (`codec.rs`).
  - Custom in-memory COM `IMFByteStream` (`memory_stream.rs`) implementing **both** sync `Read` and async `BeginRead`/`EndRead` (`MFCreateAsyncResult` + `MFInvokeCallback`).
  - `D3d11VideoContext` (`d3d11.rs`) with `IMFDXGIDeviceManager` + DXGI 1.4 `QueryVideoMemoryInfo`.
  - `WmfSourceDecoder` (`decoder.rs`) outputting `MFVideoFormat_RGB32` (native WebRender `BGRA8`, zero swizzle) and `MFAudioFormat_Float`.
  - `WasapiAudioOutput` (`wasapi.rs`) running on its own `helix-wasapi` thread with linear resampler, channel remix, volume/mute, underrun counter, and hardware `IAudioClock`.
  - `probe_host_codecs` (`probe.rs`) & deterministic legal fixture generator (`synth.rs` with top-down `MF_MT_DEFAULT_STRIDE`).
  - `MediaBroker` + `MediaBridgeClient` (`broker.rs`) with lazy spawning, Job Object (`KILL_ON_JOB_CLOSE`, `ACTIVE_PROCESS_LIMIT = 1`, `512 MiB`), crash detection, reaping, and automatic respawn.
- **`crates/helix-servo-shell`** (remains strictly **`#![forbid(unsafe_code)]`**):
  - `src/media_backend.rs`: `HelixServoMediaBackend` + `HelixServoPlayer` wired directly into Servo `0.9.0`.
  - `src/main.rs`: `--media-process <pipe> <token>` and `--probe-media` CLI flags.
  - `src/engine.rs`: Installs backend in both Browser Process & AppContainer Content Process; passes `HELIX_MEDIA_PIPE` + `HELIX_MEDIA_TOKEN` in explicit minimal child env; shuts down `MediaBroker` cleanly on exit.
  - `src/bin/media_benchmark.rs`: Reproducible `480p`/`720p`/`1080p` + concurrency + cycle benchmark.

## 4. Dependencies & Licenses
**Zero new third-party crates added outside `crates/helix-servo-shell/Cargo.lock`:**
- `windows = "0.62.2"` / `windows-core = "0.62.2"` — **MIT OR Apache-2.0** (already locked).
- `servo-media* = "=0.9.0"`, `servo-base = "=0.9.0"`, `servo-malloc-size-of = "=0.9.0"` — **MPL-2.0** (already locked).
- **Zero** GStreamer, FFmpeg, GLib, OpenSSL 1.1.x, Chromium, or WebView2 DLLs added.
- Root `Cargo.toml` and `Cargo.lock` (19 GNU crates) are **100% unmodified**.

## 5. Codec Support Matrix Summary
Full table in [MEDIA-CODEC-CAPABILITY-MATRIX.md](MEDIA-CODEC-CAPABILITY-MATRIX.md):
- **VERIFIED:** MP4 container, H.264/AVC (`hw=true` runtime DXVA), AAC (`underruns=0`), WAV/PCM (`48 kHz`).
- **PARTIALLY VERIFIED:** MP3 (`1 SW MFT`, `canPlayType="probably"`, file decode not yet run).
- **OPTIONAL COMPONENT REQUIRED:** WebM, VP8, VP9, Opus, Vorbis (extensions present on this host, file decode not yet tested); AV1 (**absent**, honestly reported `""`).
- **UNSUPPORTED (upstream Servo `0.9.0`):** `MediaSource` (MSE), EME/DRM (`navigator.requestMediaKeySystemAccess`), YouTube live playback (`BLOCKED_BY_UPSTREAM`).

## 6. Real Playback Evidence (Visual + Behavioral)
- Screenshot captured directly from Servo `0.9.0` WebRender inside zero-cap `AppContainer` (`-M --headless`): [web_video_render.png](data/web_video_render.png) (`101,488 B`, `capture_ms=8`).
- Visually inspected: crisp, right-side-up SMPTE color bars, dark bottom band, white moving sweep bar inside purple `<video>` border; zero color swizzle or orientation defect.
- Live JS probe inside AppContainer:
  ```json
  {"canH264":"probably","canAv1":"","canMp3":"probably","canWav":"probably","mse":false,"eme":false,"meta":true,"playing":true,"pausedOk":true,"seekOk":true,"w":854,"h":480,"dur":2.005,"t":0.941583}
  ```

## 7. Security Verification Summary
Full model in [MEDIA-SECURITY-THREAT-MODEL.md](MEDIA-SECURITY-THREAT-MODEL.md).
- Renderer zero-capability Windows `AppContainer` (`Caps=0`, `Low 0x1000`) **100% preserved** (`origin_isolation_sop` 4/4, `sandbox_crash_recovery` 1/1, `frame_lifecycle` 4/4 PASS).
- Negative tests verified: wrong 32-byte token rejected, oversized 16 MiB+ frame header rejected before allocation, invalid opcode `0xFE` rejected, malformed MP4 yields clean `Error`, 9th concurrent player rejected, forced `TerminateProcess` crash reaped & automatically respawned, **`LEFTOVER=0`**.
- **Documented gap:** Media Utility Process itself currently runs under owner token + Job Object + `apply_renderer_self_hardening()` + `MFSTARTUP_NOSOCKET` + in-memory `IMFByteStream` (not yet inside its own AppContainer/Restricted Token).

## 8. Performance, Memory & GPU Summary (Debug Build)
Full table in [MEDIA-PERFORMANCE-REPORT.md](MEDIA-PERFORMANCE-REPORT.md).
- `480p` (`hw=true`): `107.30 / 88.03 MB`, GPU `19.79 / 26.31 MB`, `60/60` decoded, `0` dropped, `8` underruns, avg drift `24.4 ms`.
- `720p` (`hw=true`): `134.07 / 105.66 MB`, GPU `33.94 / 32.07 MB`, `60/60` decoded, `0` dropped, `1` underrun, avg drift `19.6 ms`.
- `1080p` (`hw=true`): `207.39 / 144.34 MB`, GPU `64.54 / 58.39 MB`, `60/60` decoded, `0` dropped, `1` underrun, avg drift `10.2 ms` (`23.0 ms` max).
- 3 concurrent `480p`: peak `279.66 / 226.82 MB` → `211.09 / 173.15 MB` after close.
- 5 repeated start/stop cycles: `211.09 → 146.63 MB` Private (`-64.46 MB` reclaimed, zero leak).
- **Not measured:** CPU %, GPU utilization %, Release (`thin-LTO`) numbers, 5-mixed / 10+1 tab browser workloads, 30-min soak, Brave comparison.

## 9. Automated Test Results
Full report in [MEDIA-TEST-REPORT.md](MEDIA-TEST-REPORT.md):
- **`helix-servo-shell` (MSVC `1.99.1`):** `fmt --check` PASS, `clippy --all-targets --features servo-engine -- -D warnings` PASS (0 warnings in Helix code), **`37 / 37` PASS**, `LEFTOVER=0`.
- **`crates/helix-media`:** Formatted with `rustfmt --edition 2021`, `clippy` clean (0 warnings), runtime-verified via `media_poc_integration` & `media_servo_web`. Inline unit tests were not executed via `-p helix-media` due to Cargo workspace hierarchy rule (documented in `MEDIA-TEST-REPORT.md`).

## 10. Quality Gates (`G1`–`G11`)

| Gate | Description | Verdict | Rationale / Evidence |
|---|---|---|---|
| **G1** | Architecture feasibility | **GO** | `ServoMedia::init_with_backend` + dual-pipe utility process works with **0 upstream Servo patches** |
| **G2** | Codec capability validation | **CONDITIONAL GO** | H.264/AAC/MP4/WAV verified; MP3/VP8/VP9/Opus/Vorbis enumerated only; AV1 absent (honestly `""`) |
| **G3** | Real video decoding | **GO** | `480p`/`720p`/`1080p` `hw=true` DXVA decoded (`60/60`, `0` dropped) + live Servo `<video>` PNG visually verified |
| **G4** | Real audio playback | **GO** | Real 48 kHz WASAPI shared-mode audio output for both AAC MP4 (`underruns=0` in PoC) and PCM WAV |
| **G5** | Audio/video synchronization | **CONDITIONAL GO** | `10.2–24.4 ms` avg drift (`23–38.9 ms` max) in debug benchmarks; 1–8 cold/startup underruns |
| **G6** | Servo integration | **CONDITIONAL GO** | `<video>` `canPlayType`/metadata/play/pause/seek/frame rendering work in AppContainer `-M`; **MSE/EME/YouTube blocked by upstream Servo `0.9.0`** |
| **G7** | AppContainer & IPC security | **CONDITIONAL GO** | Renderer AppContainer 100% preserved, exact-SID Low-IL bridge + CSPRNG auth + negative tests PASS; utility process itself not yet AppContainer/Restricted-Token |
| **G8** | Memory & CPU performance | **CONDITIONAL GO** | Lazy 0 MB idle, `207 MB` Priv / `144 MB` WS at 1080p debug, leak-free 5-cycle drop; CPU %, release build & Brave comparison **NOT MEASURED** |
| **G9** | Crash recovery & resource lifecycle | **GO** | Forced `TerminateProcess` reaped & auto-respawned (`spawn_count >= 2`), bounded limits enforced, `LEFTOVER=0` |
| **G10** | Licensing & distribution | **GO** | 0 MB extra third-party codec DLLs, `windows 0.62.2` MIT/Apache-2.0 only, zero DRM bypass |
| **G11** | Automated tests & regression | **GO** | `37 / 37` MSVC tests PASS (incl. Phase 13.5 regressions), `clippy -D warnings` clean, root GNU workspace untouched |

## 11. Known Blockers & Recommended Next Step (Phase 14.1)
1. **Top compatibility blocker:** YouTube & modern streaming sites require `MediaSource` (MSE) + newer upstream Servo hydration (and EME/DRM where applicable).
2. **Next engineering steps (Phase 14.1):**
   - Run **Release (`thin-LTO`)** `media_benchmark` + CPU%/GPU%/5-mixed/10+1 tab/30-min soak + identical Brave comparison.
   - Actually decode MP3, WebM/VP9, and Opus test assets to upgrade `G2`.
   - Harden `--media-process` with a Low-IL Restricted Token (verify DXVA & WASAPI compatibility).
   - Design D3D11 shared texture (`SHARED_NTHANDLE`) zero-copy path once `helix-servo-shell` adopts a hardware GPU compositor surface.
   - Move `crates/helix-media` under `crates/helix-servo-shell/crates/` (or add a clean workspace manifest) so `cargo test -p helix-media --lib` runs natively in CI.

## 12. Commit History on `feature/phase-14.0-media-foundation`
- `a1860b5` — Baseline (Phase 13.5 `84108ce` + Helix branding/logo)
- `b24da4c` — Stage 1–2 docs (`MEDIA-ARCHITECTURE-ANALYSIS.md`, `MEDIA-TECHNOLOGY-COMPARISON.md`, `ADR-0042-MEDIA-BACKEND-SELECTION.md`)
- `b0b3b73` — `crates/helix-media` + `media_backend.rs` + Servo shell wiring
- *(final commit)* — Async `BeginRead`/`EndRead`, Low-IL AppContainer bridge SDDL, `NeedData`/EOF metadata/clock-anchor fixes, `MF_MT_DEFAULT_STRIDE`, `media_benchmark`, integration/security tests, screenshot evidence, and Stage 3–12 reports.
