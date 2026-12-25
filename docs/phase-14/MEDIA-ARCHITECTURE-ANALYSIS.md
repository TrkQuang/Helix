# Phase 14.0 — Stage 1: Media Architecture Analysis & Source Audit

- **Date:** 2026-12-25
- **Branch:** `feature/phase-14.0-media-foundation`
- **Base Commit:** `a1860b5` *(1 commit after Phase 13.5 final commit `84108ce`: branding/logo integration `feat(branding): integrate official Helix logo, icons, and NTP hero mark`; zero modifications to `main` or prior phase branches)*
- **Engine:** `servo = "=0.9.0"` (standalone sub-workspace `crates/helix-servo-shell`)
- **Target Platform:** Windows 11 25H2 x64 (`i5-12500H`, `8 GB DDR4-3200`, `RTX 3050 Laptop 4GB` + `Intel UHD Graphics`)

---

## 1. Baseline & Delta Audit

| Item | Expected | Actual Verified | Notes |
|---|---|---|---|
| Starting branch | `feature/phase-13.5-rendering-completeness` | `feature/phase-13.5-rendering-completeness` | Clean working tree |
| Starting HEAD | `84108ce` | `a1860b5` (`parent = 84108ce`) | `a1860b5` added `assets/logo/*`, `build.rs`/`helix.rc`, and NTP hero logo; kept intact without reset/rebase |
| New branch | `feature/phase-14.0-media-foundation` | `feature/phase-14.0-media-foundation` | Branched from clean `a1860b5` |
| Renderer sandbox | Windows `AppContainer` | Active (`Caps=0`, `Low 0x1000`, `InJob=True`, `StrictHandle=True`, `NoChildProc=True`) | Preserved unchanged |
| Origin isolation | Implemented | `ProcessSiteKey` schemeful+port reuse | Preserved unchanged |
| Root workspace | 19 GNU crates `#![forbid(unsafe_code)]` (excl. `helix-sandbox`) | Untouched | `helix-media` linked only from `helix-servo-shell` |
| Existing `windows` crate | Not specified | `windows = "0.62.2"`, `windows-core = "0.62.2"`, `windows-sys = "0.61.2"` already in `crates/helix-servo-shell/Cargo.lock` | Zero new third-party dependencies needed |

---

## 2. Source-Code Answers to Stage 1 Questions

### Q1. Where does Servo `0.9.0` initialize media?
In `servo-0.9.0/servo.rs`:
- **Lines 120–181 (`mod media_platform`):** Compile-time backend selection:
  - `#[cfg(all(feature = "media-gstreamer", not(any(target_os = "android", target_env = "ohos"))))]` → `ServoMedia::init_with_backend(|| GStreamerBackend::init_with_plugins(...))`
  - `#[cfg(target_env = "ohos")]` → `ServoMedia::init::<OhosBackend>()`
  - Default on Windows without `media-gstreamer` → **`ServoMedia::init::<servo_media_dummy::DummyBackend>()`**
- **Line 1459 (`run_content_process`):** Inside `UnprivilegedContent::ScriptEventLoop`, Servo calls `media_platform::init()`.
- **Global singleton (`servo-media-0.9.0/lib.rs:32, 98–112`):**
  ```rust
  static INSTANCE: OnceLock<Arc<ServoMedia>> = OnceLock::new();
  pub fn init_with_backend<F>(backend_factory: F)
  where F: Fn() -> Box<dyn Backend> + Send + 'static
  {
      thread::spawn(move || INSTANCE.get_or_init(|| Arc::new(ServoMedia(backend_factory()))));
  }
  pub fn get() -> Arc<ServoMedia> {
      INSTANCE.wait().clone()
  }
  ```
  **Critical architectural discovery:** Because `INSTANCE` is a `OnceLock`, calling `ServoMedia::init_with_backend(...)` **followed immediately by `let _ = ServoMedia::get();`** before `ServoBuilder::build()` (browser process) and before `servo::run_content_process()` (content process) guarantees our custom `helix_media` backend wins the `OnceLock::get_or_init` race **with zero upstream Servo patches**.

### Q2. Why is the current media backend incomplete?
`servo-media-dummy-0.9.0/lib.rs`:
- `can_play_type(&self, _media_type: &str)` unconditionally returns `SupportsMediaType::No` (line 113).
- `create_player(...)` returns `DummyPlayer`, whose `play`, `pause`, `stop`, `seek`, `push_data`, and `end_of_stream` are all no-ops returning `Ok(())` (lines 147–224).
- `buffered()` and `seekable()` always return `vec![]`.
- `HTMLMediaElement` queries `ServoMedia::get().can_play_type(...)` at `htmlmediaelement.rs:1371` and `:3406`, so every `<video>` and `<audio>` source fails immediately.
- Host machine has no GStreamer (`C:\gstreamer` absent, `GSTREAMER_1_0_ROOT_MSVC_X86_64` unset).

### Q3. Which media APIs are already implemented in Servo `0.9.0`?
From `servo-script-0.9.0/dom/html/embedded_content/htmlmediaelement.rs` & `servo-script-0.9.0/dom/media/`:
- `HTMLMediaElement`, `HTMLVideoElement`, `HTMLAudioElement` DOM bindings, state machine, controls (`media-controls.css`, `media-controls.js`).
- `PlayerEvent` dispatch (`htmlmediaelement.rs:4388–4420`): `DurationChanged`, `EndOfStream`, `EnoughData`, `Error`, `MetadataUpdated`, `NeedData`, `PositionChanged`, `SeekData(u64, SeekLock)`, `SeekDone`, `StateChanged`, `VideoFrameUpdated`.
- Progressive HTTP streaming fetch pushing `Vec<u8>` chunks via `player.push_data(payload)` (`htmlmediaelement.rs:3928`) + `set_input_size` (`:4140`, `:4238`) + `DataBuffer::EndOfStream` (`:4245`).
- `MediaFrameRenderer` (`media_frame_renderer.rs:226–368`) supporting **both** raw CPU `BGRA8` frames via `GenericSharedMemory` (`ImageFormat::BGRA8`, line 240) **and** GL external textures (`ExternalImageType::TextureHandle`).
- `MediaSession`, `MediaQueryList`, `MediaError`, `MediaFragmentParser`, basic `WebAudio` scaffolding (backed by dummy sink/decoder without GStreamer).

### Q4. Which APIs are missing?
- **`MediaSource` (MSE):** Not implemented (`htmlmediaelement.rs:1869` is `// TODO Step 7.3. If the media element's assigned media provider object is a MediaSource`).
- **Encrypted Media Extensions (EME / DRM):** `navigator.requestMediaKeySystemAccess` is absent.
- **Native Windows Media Backend:** No WMF / D3D11 / WASAPI backend exists in `servo-0.9.0`.
- **GL Video on SoftwareRenderingContext:** `helix-servo-shell` uses `SoftwareRenderingContext` (`crates/helix-servo-shell/src/engine.rs:583`), so `WindowGLContext` is inactive (`media_glvideo_enabled` has no WGL/DXGI texture sharing path here).
- **WebRTC / `getUserMedia` / `WebAudio` real sink:** Backed by `DummyBackend` when GStreamer is disabled.

### Q5. Can Windows Media Foundation (WMF) integrate with Servo?
**Yes — cleanly and with zero upstream Servo patches** via `ServoMedia::init_with_backend` implementing `servo_media::Backend` and `servo_media_player::Player`:
- `push_data(Vec<u8>)` feeds a bounded in-memory custom COM `IMFByteStream` (`MFCreateSourceReaderFromByteStream`) inside an isolated **Media Utility Process**.
- `IMFSourceReader` decodes H.264/AAC (and any OS-installed MFT codecs) into `MFVideoFormat_RGB32` (memory layout `B, G, R, X`, directly matching Servo's `ImageFormat::BGRA8` with **zero color swizzle**) and `MFAudioFormat_Float` (32-bit float PCM).
- Decoded video frames return over authenticated Named Pipe IPC and are passed into `VideoFrameRenderer::render(VideoFrame)` (`media_frame_renderer.rs:226`), which uploads them to WebRender via `GenericSharedMemory` and updates the `<video>` element on `PlayerEvent::VideoFrameUpdated`.

### Q6. Can decoded frames reach WebRender efficiently?
- **In Phase 14.0 (`SoftwareRenderingContext`):** Direct `MFVideoFormat_RGB32` → `BGRA8` pooled frame buffer (`MAX_FRAME_POOL_SLOTS = 4`) → `GenericSharedMemory` matches WebRender's `ImageFormat::BGRA8` (`media_frame_renderer.rs:240`) with zero channel conversion. Note that because `helix-servo-shell` currently presents via `SoftwareRenderingContext` + `softbuffer` (CPU readback), D3D11 **hardware decoding (DXVA)** happens on the GPU inside the Media Utility Process, while frame transport into WebRender currently uses bounded CPU `BGRA8` buffers (honestly documented as **not yet zero-copy** until `helix-servo-shell` switches to a hardware D3D11/ANGLE/WebGPU compositor surface).
- **Path to Zero-Copy (Future Phase 14.x):** Create `ID3D11Texture2D` shared handles (`D3D11_RESOURCE_MISC_SHARED_NTHANDLE | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX`) via `IMFDXGIDeviceManager` and import into ANGLE/wgpu/WebRender via `ExternalImageType::TextureHandle`.

### Q7. Can audio playback run independently of the UI thread?
**Yes.** Windows **WASAPI** (`IMMDeviceEnumerator` → `IAudioClient` → `IAudioRenderClient` + `IAudioClock`) executes on a dedicated background audio thread inside the **Media Utility Process**, completely decoupled from both the Browser UI thread and the renderer's `ScriptThread`. Hardware clock position (`IAudioClock::GetPosition`) drives A/V synchronization with zero UI stalls and zero busy waiting.

### Q8. Can decoding work under AppContainer?
- **Renderer content processes** MUST remain at zero-capability Windows `AppContainer` (`Caps=0`, `Low 0x1000`, `NoChildProc`, `StrictHandle`).
- Inside zero-cap `AppContainer`, direct WASAPI audio device access and certain D3D11/MFT COM activations are restricted by design (no `soundRecording`, no arbitrary brokered device access, and complex native C++ parsers should not execute inside the web content renderer).
- Therefore, **decoding and audio run inside a dedicated, least-privilege out-of-process Media Utility Process (`helix-servo.exe --media-process`)**:
  - Spawned lazily by the Browser Process only when media is requested.
  - Restricted with a Windows **Job Object** (`KILL_ON_JOB_CLOSE`, `ACTIVE_PROCESS_LIMIT = 1`, `512 MiB` memory cap, UI restrictions), `apply_renderer_self_hardening()` (`StrictHandle`, `NoChildProc`, DEP/ASLR), `MFSTARTUP_NOSOCKET` (no Winsock in WMF), **in-memory `IMFByteStream`** (no filesystem writes/reads of untrusted media), and **authenticated Named Pipe IPC** (`\\.\pipe\LOCAL\helix-media-*` with exact-SID AppContainer DACL + 32-byte CSPRNG token).
  - *Exact token/integrity level behavior on this Windows 11 25H2 host will be probed empirically in Stage 3 & Stage 4 rather than assumed.*

### Q9. Which upstream Servo modifications are necessary?
**Zero upstream Servo modifications are required for Phase 14.0 core playback.**
- The existing 4 Phase 13.x patches (`ipc-channel-0.23.2`, `servo-constellation-0.9.0`, `servo-paint-0.9.0`, `servo-net-0.9.0`) remain untouched.
- Optional future upstream work (not required for Phase 14.0 baseline): exposing `MediaSource` (MSE), `WebGL`/`WebGPU` shared D3D11 textures for zero-copy video compositing, and real `WebAudio`/WebRTC backends.

---

## 3. Host Hardware & OS Codec Extensions Discovered
- **OS:** Windows 11 25H2 Pro x64
- **CPU:** Intel Core i5-12500H
- **RAM:** 8 GB DDR4-3200 (single-channel)
- **GPUs:** NVIDIA GeForce RTX 3050 Laptop GPU (`32.0.16.1091`, 4 GB VRAM) + Intel(R) UHD Graphics (`32.0.101.6790`)
- **Audio Devices (all `OK`):** Realtek High Definition Audio, Intel Smart Sound Technology (Bluetooth / USB), NVIDIA High Definition Audio, NVIDIA Virtual Audio Device
- **Pre-installed Microsoft Store Codec Extensions (`Get-AppxPackage`):**
  - `Microsoft.MPEG2VideoExtension 1.2.32.0`
  - `Microsoft.WebMediaExtensions 2.1.51.0` (enables Ogg/Vorbis/Theora/WebM parsing on Windows)
  - `Microsoft.VP9VideoExtensions 1.2.48.0` (enables VP9 decoding)
  - `Microsoft.RawImageExtension 2.5.49.0`
  - **NOT installed:** `Microsoft.AV1VideoExtension`, `Microsoft.HEVCVideoExtension`
