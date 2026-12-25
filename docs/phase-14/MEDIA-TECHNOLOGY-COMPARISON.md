# Phase 14.0 — Stage 2: Windows Media Technology Comparison

- **Date:** 2026-12-25
- **Branch:** `feature/phase-14.0-media-foundation`

## 1. Candidate Comparison Matrix

| Criterion | Windows Media Foundation (`IMFSourceReader` + MFT + DXVA + WASAPI) | GStreamer (`servo-media-gstreamer`) | FFmpeg (direct `libav*`) | `servo-media-dummy` (Phase 13.5 baseline) |
|---|---|---|---|---|
| **Extra binary / DLL footprint** | **0 MB** (uses Windows OS DLLs) | ~100–200 MB (`gstreamer`, `glib`, `gst-plugins-*`, `libav`) | ~30–80 MB (`avcodec`, `avformat`, `swscale`, `swresample`) | 0 MB |
| **RAM overhead (idle, non-media tabs)** | **0 MB** (lazy utility process) | ~10–30 MB DLL/GLib init | ~5–15 MB | 0 MB |
| **RAM overhead (active 1080p decode)** | Low–Moderate (OS DXVA shared surfaces + bounded 4-slot pool) | High (large plugin heap & queues) | Moderate | N/A (no playback) |
| **CPU overhead** | **Low** when DXVA/D3D11 hardware MFT active | Moderate–High (unless GstD3D11 tuned) | Low–Moderate (DXVA2/D3D11VA wiring required) | N/A |
| **Hardware acceleration** | Native **DXVA / D3D11** MFT (`IMFDXGIDeviceManager`) | Possible via `gstd3d11`, extra packaging complexity | Possible via `d3d11va` | None |
| **Default Windows codec coverage** | H.264, AAC, MP3, WAV/PCM built-in; VP9/WebM via optional Store extensions; AV1 requires Store extension or software decoder | Broad (if GPL/patent plugins bundled) | Broadest (if GPL/patent codecs compiled) | None (`""`) |
| **Rust integration** | `windows = "0.62.2"` (already in `Cargo.lock`, official Microsoft bindings) | `gstreamer = "0.25"` + external C SDK install (`C:\gstreamer`) | `ffmpeg-next` + external MSVC dev libs | Already active |
| **AppContainer / Sandbox compatibility** | **Clean** in dedicated out-of-process Media Utility Process (`MFSTARTUP_NOSOCKET` + in-memory `IMFByteStream`) | Poor inside renderer; requires custom DLL ACLs + complex C parser isolation | Poor inside renderer; requires custom utility process | Minimal surface |
| **Licensing & Redistribution** | **Clean** (OS-provided codecs; zero third-party media DLLs redistributed) | **High risk** (LGPL/GPL plugin split, H.264/AAC patent exposure) | **High risk** (LGPL/GPL build flags, H.264/AAC patent exposure) | Clean (MPL-2.0) |
| **Maintenance burden** | Low (Windows updates maintain OS codecs & security patches) | High (tracking GStreamer Windows MSI + GLib + CVE rebuilds) | High (tracking FFmpeg CVEs + static/dynamic build matrix) | None |
| **Servo `0.9.0` integration complexity** | Moderate (custom `servo_media::Backend` via `ServoMedia::init_with_backend`, **0 upstream patches**) | Low build-flag wiring, **High** runtime/packaging/legal cost | High (no upstream Servo backend) | Done |
| **Cross-platform story** | Windows-only (requires separate backend on Linux/macOS later) | Cross-platform | Cross-platform | Cross-platform |

## 2. Evaluation of WMF Sub-APIs

| WMF / Windows API | Role in Helix | Selected? | Rationale |
|---|---|---|---|
| **Media Foundation Source Reader (`IMFSourceReader`)** | Demux + decode video (`MFVideoFormat_RGB32`) and audio (`MFAudioFormat_Float`) from custom `IMFByteStream` | **YES (Primary)** | Synchronous pull API fits bounded backpressure & dedicated utility-process worker threads far better than opaque callback graphs |
| **Media Foundation Transforms (`MFTEnumEx` / MFTs)** | Hardware & software codec enumeration and honest `can_play_type()` | **YES** | Real capability probe directly on the target Windows host |
| **Media Session (`IMFMediaSession`)** | Full topology playback graph | **NO** | Opaque internal buffering, hard to enforce strict memory caps or route decoded frames directly into Servo/WebRender |
| **D3D11 + DXVA (`IMFDXGIDeviceManager`)** | Hardware video decode acceleration & DXGI memory accounting (`QueryVideoMemoryInfo`) | **YES** | Uses RTX 3050 / Intel UHD hardware decode and provides accurate dedicated/shared VRAM telemetry |
| **WASAPI (`IAudioClient` + `IAudioRenderClient` + `IAudioClock`)** | Independent low-latency shared-mode audio output & hardware A/V sync clock | **YES** | Zero extra crates, avoids UI-thread blocking, accurate hardware sample clock |
| **Custom `IMFByteStream`** | Feeds untrusted media bytes from IPC memory ring buffer to `IMFSourceReader` | **YES** | Prevents Media Utility Process from touching the filesystem for untrusted network media |
| **`MFSTARTUP_NOSOCKET`** | Disables Winsock inside WMF | **YES** | Ensures Media Utility Process cannot open arbitrary network sockets via WMF |

## 3. Dependency & License Assessment

`crates/helix-media` introduces **zero new third-party crates** outside `crates/helix-servo-shell/Cargo.lock`:
- `windows = "0.62.2"` — **MIT OR Apache-2.0** (Microsoft official Rust bindings, already locked in `crates/helix-servo-shell/Cargo.lock`).
- `helix-core`, `helix-sandbox` — **MIT OR Apache-2.0** (in-repo).
- No GStreamer, no FFmpeg, no GLib, no OpenSSL, no Chromium/WebView2.
- All codecs are OS-provided by Microsoft Windows; Helix does **not** redistribute proprietary H.264/AAC/HEVC encoders or decoders.

## 4. Honest Limitations of WMF
1. **AV1 / HEVC / Opus / Vorbis** depend on Microsoft Store extensions or Windows build defaults — not guaranteed on every Windows installation. Helix must report `""` honestly when a codec MFT is absent.
2. **MSE (`MediaSource`)** and **EME/DRM** are missing in upstream Servo `0.9.0`, so sites like YouTube remain blocked independently of the WMF decoder.
3. **True zero-copy GPU texture sharing** requires moving `helix-servo-shell` from `SoftwareRenderingContext` to a hardware GPU compositor surface (deferred past Phase 14.0).
4. **Windows-only backend:** Linux (PipeWire/VA-API) and macOS (VideoToolbox/CoreAudio) will require sibling backends behind the same `helix-media` IPC protocol in a future phase.
