# Phase 13.5 Milestone 13.5.5 — Media & Codec Architecture Report

- **Date:** 2026-12-25
- **Branch:** `feature/phase-13.5-rendering-completeness`
- **G6 Media Gate Verdict:** **NO-GO / BLOCKED_BY_UPSTREAM** (real H.264/VP9/AV1/AAC/MSE/EME playback is not available in pinned `servo = "=0.9.0"` on Windows without adding GStreamer + FFmpeg)

## 1. Live Behavioral Media Probe (`tests/web_platform_apis.rs`, `-M` AppContainer)
Actual runtime output from `helix-servo.exe -M --headless`:
```json
{
  "mp4H264": "",
  "webmVp9": "",
  "av1": "",
  "mp3": "",
  "oggOpus": "",
  "mediaSource": false,
  "eme": false
}
```

| Feature | Result | Explanation |
|---|---|---|
| `<video>` H.264/AAC MP4 (`canPlayType`) | `""` (Unsupported) | Active backend is `servo-media-dummy` |
| `<video>` VP9/Opus WebM (`canPlayType`) | `""` (Unsupported) | Active backend is `servo-media-dummy` |
| `<video>` AV1 MP4 (`canPlayType`) | `""` (Unsupported) | Active backend is `servo-media-dummy` |
| `<audio>` MP3 (`canPlayType`) | `""` (Unsupported) | Active backend is `servo-media-dummy` |
| `<audio>` Ogg/Opus (`canPlayType`) | `""` (Unsupported) | Active backend is `servo-media-dummy` |
| `MediaSource` (MSE) | `false` | Not exposed / unimplemented in `servo = "=0.9.0"` |
| `navigator.requestMediaKeySystemAccess` (EME/DRM) | `false` | Not supported; DRM is not bypassed |
| `https://www.youtube.com/` live capture | Skeleton only (`23,997 B`) | Masthead placeholder rendered; Polymer/Lit SPA hydration + media playback blocked by upstream Servo `0.9.0` |

## 2. Host Environment Check
- `C:\gstreamer`: **Absent** (`False`)
- `GSTREAMER_1_0_ROOT_MSVC_X86_64`: **Unset / empty**
- `gst-launch-1.0`: **Not installed**

## 3. Architecture Evaluation (`servo-0.9.0/Cargo.toml`)
Pinned `servo = "=0.9.0"` ships **only two Windows media backends**: `servo-media-dummy` (default, active) and optional feature `media-gstreamer` (`gstreamer = "0.25"`, `servo-media-gstreamer = "=0.9.0"`).

| Option | Extra Binary / DLL Footprint | Licensing / Patent Risk | AppContainer Sandbox Impact | Engineering Effort | Recommendation |
|---|---|---|---|---|---|
| **`servo-media-dummy` (Current)** | **0 MB / 0 DLLs** | Clean (MIT/MPL-2.0) | **Minimal** (no native codec parser surface) | Done | **Keep for Phase 13.5** (honest no-media baseline) |
| **Servo `media-gstreamer`** | **~100–200 MB** of GStreamer + GLib + FFmpeg DLLs | **High** (LGPL/GPL plugin split + H.264/AAC patent exposure) | **High** (complex C media parsers inside renderer process unless isolated) | Medium (requires SDK installation + packaging + AppContainer DLL ACLs) | **Reject for production default** |
| **FFmpeg direct integration** | ~30–80 MB DLLs | **High** (LGPL/GPL + patent licensing) | **High** unless moved to utility process | High (no upstream Servo `0.9.0` backend) | **Reject** |
| **Windows Media Foundation (WMF)** | **0 MB extra DLLs** (OS-provided codecs) | **Clean** (OS-licensed codecs) | **Low** when run inside a dedicated **out-of-process Media Utility Process** | High (custom `servo-media` backend + IPC video frames) | **Recommended for Phase 14** |

## 4. Honest Conclusion
- Helix Browser **does not fake video/audio playback** and does not embed Chromium/WebView2/CEF/GStreamer hacks.
- Real-world video sites (e.g., YouTube) remain **`BLOCKED_BY_UPSTREAM`** until Phase 14 introduces an out-of-process Windows Media Foundation backend (or evaluates a newer upstream Servo release with MSE/codec improvements).
