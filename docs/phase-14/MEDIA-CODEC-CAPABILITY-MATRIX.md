# Phase 14.0 — Stage 3: Media Codec Capability Matrix

- **Date:** 2026-12-25
- **Host:** Windows 11 25H2 Pro x64 (`i5-12500H`, `RTX 3050 Laptop 4GB` + `Intel UHD Graphics`)
- **Probe Command:** `helix-servo.exe --probe-media` (executed inside isolated Media Utility Process, `sandboxed_probe=true`, `PROBE_EXIT=0`, `ELAPSED_MS=2932`, `LEFTOVER=0`)

## 1. Live Probe & Decoding Verification Matrix

| Container / Codec | Default Windows 11 Availability | Optional Component | Hardware Acceleration | AppContainer Path | Redistribution Risk | Actual Decode Result | Classification |
|---|---|---|---|---|---|---|---|
| **MP4 (container)** | Built-in (`IMFSourceReader` MPEG-4 byte stream handler) | None | N/A (demuxer) | Renderer → exact-SID Low-IL bridge → Media Utility Process | Clean (OS-provided) | `canPlayType("video/mp4")="maybe"`; real `854×480` H.264+AAC MP4 decoded & rendered inside Servo `-M` | **VERIFIED** |
| **H.264 / AVC** | Built-in (`1 SW MFT` via `MFTEnumEx`) | None | **Active at runtime via `IMFDXGIDeviceManager` (`hw=true`)** | Bridged via Media Utility Process | Clean (OS-licensed) | Real `480p`/`720p`/`1080p` decode + Servo `<video>` playback (`meta=true, w=854, h=480, dur=2.005s, t=1.439s`) | **VERIFIED** |
| **AAC** | Built-in (`1 SW MFT`) | None | Software MFT | Bridged via Media Utility Process | Clean (OS-licensed) | Decoded to 32-bit float PCM & output via WASAPI (`underruns=0`) | **VERIFIED** |
| **WAV / PCM** | Built-in (uncompressed RIFF PCM + WASAPI) | None | N/A | Bridged via Media Utility Process | Clean | Real `48 kHz` stereo 16-bit PCM WAV decoded to float & output via WASAPI (`EOF` verified) | **VERIFIED** |
| **MP3** | Built-in (`1 SW MFT`) | None | Software MFT | Bridged via Media Utility Process | Clean (OS-licensed) | Enumerated (`canPlayType("audio/mpeg")="probably"`); audio file decode not separately run | **PARTIALLY VERIFIED** |
| **WebM (container)** | Requires OS WebMediaExtensions | `Microsoft.WebMediaExtensions 2.1.51.0` (installed on this host) | N/A (demuxer) | Bridged via Media Utility Process | Clean (OS Store pkg) | Reported honestly as `"maybe"`; end-to-end WebM byte-stream decode not yet tested | **OPTIONAL COMPONENT REQUIRED** |
| **VP8** | Via installed Store extension (`1 SW MFT`) | `Microsoft.WebMediaExtensions` | Software MFT | Bridged via Media Utility Process | Clean (OS Store pkg) | Enumerated (`1 SW MFT`); real file decode not yet run | **OPTIONAL COMPONENT REQUIRED** |
| **VP9** | Via installed Store extension (`1 SW MFT`) | `Microsoft.VP9VideoExtensions 1.2.48.0` (installed on this host) | Hardware depends on GPU/extension (`0 HW MFT` in `MFTEnumEx` without LUID) | Bridged via Media Utility Process | Clean (OS Store pkg) | Enumerated (`1 SW MFT`); real file decode not yet run | **OPTIONAL COMPONENT REQUIRED** |
| **AV1** | **Not installed** (`0 MFT`) | `Microsoft.AV1VideoExtension` (absent on host) | Hardware depends on GPU (`RTX 3050`/`Intel UHD`) + extension | N/A | Clean (OS Store pkg) | `canPlayType('video/mp4; codecs="av01.0.04M.08"')=""` (honestly rejected) | **OPTIONAL COMPONENT REQUIRED** |
| **Opus** | Via installed Store extension (`1 SW MFT`) | `Microsoft.WebMediaExtensions 2.1.51.0` | Software MFT | Bridged via Media Utility Process | Clean (OS Store pkg) | Enumerated (`1 SW MFT`); real file decode not yet run | **OPTIONAL COMPONENT REQUIRED** |
| **Vorbis** | Via installed Store extension (`1 SW MFT`) | `Microsoft.WebMediaExtensions 2.1.51.0` | Software MFT | Bridged via Media Utility Process | Clean (OS Store pkg) | Enumerated (`1 SW MFT`); real file decode not yet run | **OPTIONAL COMPONENT REQUIRED** |

## 2. Web Platform Streaming & DRM Status
| API / Capability | Status | Reason |
|---|---|---|
| `MediaSource` (MSE) | **UNSUPPORTED** | Missing in upstream `servo = "=0.9.0"` (`htmlmediaelement.rs:1869` TODO) |
| `navigator.requestMediaKeySystemAccess` (EME/DRM) | **UNSUPPORTED** | Not implemented in upstream `servo = "=0.9.0"`; **no DRM bypass attempted** |
| YouTube live playback | **BLOCKED_BY_UPSTREAM** | Requires MSE + Polymer/Lit hydration + EME/auth where applicable |

## 3. Notes on `MFTEnumEx` vs Runtime DXVA (`hw=true`)
- `MFTEnumEx(..., MFT_ENUM_FLAG_HARDWARE)` returned `0 HW MFT` when queried **without** an adapter LUID/D3D11 manager attribute.
- However, at actual decode time, `WmfSourceDecoder::open(..., try_hardware=true)` attaches `IMFDXGIDeviceManager` + `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS=1` to `IMFSourceReader`, which succeeded with **`hw=true`** on this host (`Intel UHD` / `RTX 3050`).
