# ADR-0042: Out-of-Process Windows Media Foundation Backend for Helix

> **Numbering Note:** Phase 13.1 used filename `ADR-0042-SERVO-SHELL-INTEGRATION.md` and Phase 13.2 used `ADR-0043-WINDOWS-APPCONTAINER.md`. This document uses the requested Phase 14.0 deliverable filename `ADR-0042-MEDIA-BACKEND-SELECTION.md` (logical sequence: **ADR-0044**).

- **Date:** 2026-12-25
- **Status:** Accepted (Phase 14.0)
- **Branch:** `feature/phase-14.0-media-foundation`

## Context
Helix Browser (`servo = "=0.9.0"`, zero-capability Windows `AppContainer`) currently runs `servo-media-dummy`, which returns `""` for all `canPlayType()` queries and performs no decoding or playback. Enabling Servo's optional `media-gstreamer` feature would add ~100–200 MB of third-party C DLLs, introduce LGPL/GPL/codec-patent redistribution exposure, and place complex native media parsers inside the renderer process.

Meanwhile, `windows = "0.62.2"` is already present in `crates/helix-servo-shell/Cargo.lock` (MIT OR Apache-2.0), and Windows 11 includes OS-licensed Media Foundation (H.264/AAC/MP3/WAV) plus D3D11/DXVA hardware decode and WASAPI audio.

## Decision
1. **Select Windows Media Foundation (`IMFSourceReader` + MFT + optional D3D11/DXVA) + WASAPI** as Helix's Phase 14.0 Windows media backend.
2. **Isolate all decoding & audio inside a dedicated Media Utility Process** (`helix-servo.exe --media-process <pipe> <token>`), spawned **lazily** on first media request:
   - Browser Process owns `MediaBroker`, enforces Windows Job Object (`KILL_ON_JOB_CLOSE`, `ACTIVE_PROCESS_LIMIT = 1`, `512 MiB` RAM cap, UI restrictions) + self-hardening (`StrictHandle`, `NoChildProc`) + `MFSTARTUP_NOSOCKET`.
   - Untrusted media bytes travel over authenticated Named Pipe IPC (`\\.\pipe\LOCAL\helix-media-*` with exact-SID AppContainer DACL + 32-byte CSPRNG token) into an in-memory custom COM `IMFByteStream` (zero untrusted disk access).
   - Renderer processes **never** weaken their zero-capability `AppContainer` (`Caps=0`, `Low 0x1000`).
3. **Create standalone crate `crates/helix-media`** (referenced only from `crates/helix-servo-shell`, leaving the 19-crate GNU root workspace untouched):
   - `unsafe_code = "deny"`; isolate COM/WMF/D3D11/WASAPI/pipe FFI strictly inside audited modules with `// SAFETY:` comments.
   - Keep `protocol.rs`, `limits.rs`, `clock.rs`, `broker.rs`, `error.rs` 100% safe Rust.
4. **Integrate with Servo `0.9.0` via `ServoMedia::init_with_backend` (zero upstream Servo patches):**
   - Call `install_helix_media_backend()` followed immediately by `let _ = ServoMedia::get();` before `ServoBuilder::build()` and before `servo::run_content_process()`.
   - Deliver decoded `MFVideoFormat_RGB32` frames as `ImageFormat::BGRA8` via `GenericSharedMemory` into `VideoFrameRenderer::render()`, and drive `PlayerEvent` callbacks cleanly.
   - Keep WebRTC / `MediaStream` / `WebAudio` honestly delegated to `DummyBackend` until future phases.
5. **Never fake codec support or bypass DRM:**
   - `can_play_type()` strictly reflects live `MFTEnumEx` probe results.
   - Reject GStreamer and FFmpeg as production defaults.

## Consequences
- **Positive:** 0 MB extra third-party codec DLLs; clean OS licensing; lazy 0 MB overhead on non-media tabs; crash-isolated decoding with automatic respawn; zero upstream Servo patches; renderer `AppContainer` preserved at 100%; real H.264/AAC/WAV/MP3 playback with hardware WASAPI clock sync.
- **Negative / Trade-offs:** Windows-only implementation; non-zero-copy CPU `BGRA8` frame transfer until `SoftwareRenderingContext` is replaced by a hardware GPU compositor; AV1/VP9/HEVC depend on installed Microsoft Store extensions; MSE/EME/YouTube remain blocked by upstream Servo `0.9.0`.
