# Helix Browser — Phase 13.0-R1 Dependency & Distribution Reduction Analysis

- **Date:** `2026-12-24`
- **Milestone:** `13.0-R1.6`
- **Empirical Comparison:** Official `servoshell.exe` (`v0.9.0`, `media-gstreamer` ON) vs newly built & executed `poc-servo-msvc.exe` (`servo = "=0.9.0"`, `default-features = false`, `features = ["aws-lc-rs", "bundled", "js_jit", "harfrust"]`)

---

## 1. Verified Direct Runtime DLL Comparison (Static PE Import Scan)

| Metric | Official `servoshell.exe` (`media-gstreamer` ON) | Built `poc-servo-msvc.exe` (`media-gstreamer` OFF) | Delta |
|---|---:|---:|---:|
| **Direct PE DLL Imports** | `49` DLLs | **`30` DLLs** | **`-19` direct DLLs** |
| **Bundled Sidecar DLLs** | **`91` DLLs (`168.28 MB`)** | **`0` extra sidecar DLLs** *(uses Windows OS + VC++ CRT only!)* | **`-91` DLLs (`-168.28 MB`)** |
| **GStreamer / FFmpeg DLLs** | `66` (`147.94 MB`, incl. `avcodec-59.dll` `92.73 MB`) | **`0`** | Eliminated |
| **GLib / GIO / Codec Support** | `18` (`10.05 MB`) | **`0`** | Eliminated |
| **OpenSSL 1.1.x EOL DLLs** | **`2` (`3.94 MB`, loaded in every `-M` child!)** | **`0`** | **Eliminated** |
| **HTTPS / TLS Backend** | `rustls` + `aws-lc-rs` + `crypt32.dll` | `rustls` + `aws-lc-rs` + `crypt32.dll` | Identical |
| **Image Decoding** | Rust `image 0.25` (PNG/JPEG/WebP/GIF/BMP/ICO) | Rust `image 0.25` | Identical |
| **Executable Size** | `105.41 MB` (release, stripped) | `174.21 MB` *(unoptimized `dev`, `debug=0`!)* | Release build size not yet measured |

### Complete `poc-servo-msvc.exe` Direct Imports (30 DLLs — All OS/CRT)
`kernel32.dll`, `KERNEL32.dll`, `bcryptprimitives.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `ntdll.dll`, `oleaut32.dll`, `api-ms-win-core-winrt-error-l1-1-0.dll`, `crypt32.dll`, `ws2_32.dll`, `WS2_32.dll`, `USER32.dll`, `dbghelp.dll`, `ADVAPI32.dll`, `d3d11.dll`, `GDI32.dll`, `OPENGL32.dll`, `MSVCP140.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`, `api-ms-win-crt-*.dll` (`11` UCRT forwarders).

*(Note: `poc-servo-msvc` used `SoftwareRenderingContext`; enabling `WindowRenderingContext` with ANGLE/EGL will add `libGLESv2.dll` `5.58 MB` + `libEGL.dll` `0.10 MB`, still zero GStreamer/FFmpeg/OpenSSL 1.1.x!)*

---

## 2. OpenSSL 1.1.x EOL Root Cause & Security Assessment
- **Source of OpenSSL 1.1.x:** Strictly `gstdtls.dll` (DTLS for GStreamer WebRTC) and `nice-10.dll` (`libnice` ICE/STUN/TURN) — **NOT** `servo-net` HTTPS (which uses `rustls` + `aws-lc-rs`).
- **Live Risk Proven in Phase 13.0:** When `media-gstreamer` is enabled, Servo's `--content-process` eagerly loads `libcrypto-1_1-x64.dll` and `libssl-1_1-x64.dll` (OpenSSL 1.1.1 reached EOL Sept 2023) even on `https://example.com`.
- **Safe Separation Strategy:** Keep `media-gstreamer` **OFF** in the core browser shell and script/content processes (verified working cleanly with `servo-media-dummy`). **Do NOT ship OpenSSL 1.1.x in Helix releases.**

## 3. Media Playback Trade-off (Why Not Blindly Delete Media Forever)
- **What Breaks Without `media-gstreamer`:** `<audio>`, `<video>`, Media Session, and WebRTC playback return dummy/unsupported (`servo-media-dummy`).
- **Recommended Replacement Path (Phase 13.2+ / 13.4):**
  1. Ship core Helix browser cleanly with `media-gstreamer` **disabled** (`0` EOL DLLs, minimal distribution & RAM).
  2. Evaluate a **dedicated, isolated Media Helper Process** using either **Windows MediaFoundation** (OS-native hardware codecs, zero bundled FFmpeg/OpenSSL!) or an **updated GStreamer build linked against OpenSSL 3.x / Schannel** — never linked into the untrusted JS content process!
  3. Re-audit FFmpeg `--enable-gpl` / codec patent licensing before redistributing any FFmpeg DLL.

## 4. Servo `0.9.0` Feature Flag Classification
| Feature | Role | Keep in Core? |
|---|---|---|
| `aws-lc-rs` | TLS 1.2/1.3 provider for `rustls` (modern, maintained) | **YES** |
| `bundled` | Baked-in resources + bundled freetype | **YES** |
| `js_jit` | SpiderMonkey JIT (`33–40 ms` vs `149 ms` QuickJS-NG) | **YES** |
| `harfrust` | Pure-Rust text shaping | **YES** |
| `multiprocess` | Isolated content processes (must pair with `helix-sandbox` AppContainer!) | **YES (gated on G7)** |
| `webgl` / `webgpu` | Optional 3D canvas / WebGPU | Conditional (test size/RAM impact) |
| `media-gstreamer` | Pulls 66 FFmpeg/GST + 10 GLib + 2 OpenSSL 1.1.x EOL DLLs | **NO in core** (isolate in Phase 13.4) |
| `devtools` / `webxr` / `bluetooth` | Optional tooling/hardware APIs | Defer / optional |
