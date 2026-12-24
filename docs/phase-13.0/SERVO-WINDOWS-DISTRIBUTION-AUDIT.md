# Helix Engine — Phase 13.0 Servo Windows Distribution Audit

- **Date:** `2026-12-24`
- **Target Artifact:** `scratch\phase12-poc\servo-v0.9.0\servo\` (official `v0.9.0` Windows ZIP, SHA-256 verified)
- **Method:** Python PE import-table graph scan over `servoshell.exe` + all `91` DLLs, **plus** live runtime module inspection (`(Get-Process -Id $pid).Modules`) on a running `servoshell.exe -M https://example.com`.

---

## 1. Verified Facts — Complete Binary & DLL Breakdown

- **Executable:** `servoshell.exe` = **`105.41 MB`** (`49` direct DLL imports)
- **All DLLs:** **`91` files = `168.28 MB`** (remainder `~2.2 MB` resources = **`275.88 MB`** extracted total)

| Category | Count | Total MB | Largest Files | Mandatory w/o GStreamer? |
|---|---:|---:|---|---|
| **GStreamer + FFmpeg plugins** | `66` | **`147.94 MB`** | `avcodec-59.dll` (`92.73 MB`), `avformat-59.dll` (`32.34 MB`), `avutil-57.dll` (`3.90 MB`), `gstvpx.dll` (`2.63 MB`), `avfilter-8.dll` (`1.36 MB`) | **NO** (optional `media-gstreamer` feature!) |
| **Other codec/img support** | `8` | `5.80 MB` | `libjpeg-8.dll` (`2.28 MB`), `libpng16-16.dll` (`2.04 MB`), `libwinpthread-1.dll` (`0.53 MB`), `opus-0.dll` (`0.40 MB`) | **NO** (GStreamer-bundled; Servo decodes images via Rust `image 0.25`!) |
| **ANGLE (OpenGL ES on D3D11)** | `2` | `5.68 MB` | `libGLESv2.dll` (`5.58 MB`), `libEGL.dll` (`0.10 MB`) | Yes (if using GL/ANGLE `WindowRenderingContext`) |
| **GLib / GIO / Support** | `10` | `4.25 MB` | `gio-2.0-0.dll` (`1.71 MB`), `glib-2.0-0.dll` (`1.33 MB`), `orc-0.4-0.dll`, `pcre2-8-0.dll`, `gobject-2.0-0.dll` | **NO** (GStreamer dependency only!) |
| **OpenSSL 1.1.x (EOL!)** | **`2`** | **`3.94 MB`** | **`libcrypto-1_1-x64.dll` (`3.28 MB`), `libssl-1_1-x64.dll` (`0.66 MB`)** | **NO** (GStreamer DTLS / `libnice` only!) |
| **MSVC CRT** | `3` | `0.67 MB` | `msvcp140.dll` (`0.53 MB`), `vcruntime140.dll` (`0.12 MB`), `api-ms-win-crt-runtime-l1-1-0.dll` | Yes (or standard VC++ Redist) |

### Duplicate / Multi-Variant DLL Names
No byte-duplicate DLLs were found; only GStreamer library vs plugin pairs share prefixes: `gstapp-1.0-0.dll` / `gstapp.dll`, `gstrtp-1.0-0.dll` / `gstrtp.dll`, `gstwebrtc-1.0-0.dll` / `gstwebrtc.dll`.

---

## 2. Verified Facts — OpenSSL 1.1.x EOL Root Cause & LIVE Runtime Load!

### Static PE Import Graph
- `servoshell.exe` **does NOT** import `libcrypto-1_1-x64.dll` or `libssl-1_1-x64.dll` — HTTPS uses **`rustls` + `aws-lc-rs` + `crypt32.dll`**.
- **Exact importers of OpenSSL 1.1.x:**
  - `libcrypto-1_1-x64.dll` ← `gstdtls.dll`, `libssl-1_1-x64.dll`, `nice-10.dll`
  - `libssl-1_1-x64.dll` ← `gstdtls.dll`

### Live Runtime Observation (`servoshell.exe -M https://example.com`)
> [!CAUTION]
> **Critical Security Discovery:** Even on **`https://example.com`** (zero audio, zero video, zero WebRTC!), the live `--content-process` (`PID 11488`) **actively loaded**:
> **`libcrypto-1_1-x64.dll`**, **`libssl-1_1-x64.dll`**, **`gstdtls.dll`**, **`nice-10.dll`**, **`gstlibav.dll`**, **`avcodec-59.dll` (`92.73 MB`!)**, and ~50 other GStreamer plugins!
> (Parent process `PID 21596` loaded `11` core GStreamer DLLs directly because `servoshell.exe` statically imports them.)

### Security & Footprint Impact
- OpenSSL 1.1.1 reached End-of-Life in **September 2023** (no public security patches). Loading it into every unsandboxed content process dramatically expands attack surface *and* contributes to the measured `~37 MB` Private / `~75 MB` WS / `~28–30` threads per `-M` content process.
- **Clean Mitigation:** Building `servo` with **`default-features = false`** (omitting `media-gstreamer`, matching `ports/servoshell/Cargo.toml` `default_base`) eliminates **`86` of `91` DLLs (`~161.9 MB`, `96.2%` of DLL bytes!)** including ALL FFmpeg, GStreamer, GLib, and EOL OpenSSL 1.1.x DLLs — bringing the Windows distribution down to **`~114 MB` uncompressed** (before further binary trimming). Media can later be shipped as a separate, updated, OpenSSL-3-or-rustls/MediaFoundation-backed component.

---

## 3. License Compatibility Audit

| Component | License | Commercial / Helix Compatibility | Notes |
|---|---|---|---|
| `servo` / `stylo` / `webrender` / `mozjs` | `MPL-2.0` | Compatible (file-level copyleft) | Must publish modifications to MPL-2.0 files; shell stays cleanly MIT/Apache-2.0 |
| `html5ever`, `parley`, `rustls`, `image`, `quinn` | `MIT OR Apache-2.0` | Fully compatible | Permissive |
| `taffy`, `h3`, `rquickjs` | `MIT` | Fully compatible | Permissive |
| GStreamer core / plugins (`gst*`, `glib*`) | `LGPL-2.1` | Dynamic linking OK with attribution/relink notice | Avoid shipping statically |
| `avcodec-59.dll` / `avformat-59.dll` (FFmpeg) | `LGPL-2.1` or `GPL` *(unverified configure flags)* | **Requires legal/build-flag audit** | Verify exact codec patent / `--enable-gpl` flags before redistributing |
| `libcrypto-1_1-x64.dll` / `libssl-1_1-x64.dll` | OpenSSL 1.1.1 (Apache/SSLeay) | **REJECT (EOL)** | Must not ship in Helix releases |

## 4. Hypotheses & Unresolved Questions
- **Hypothesis:** Disabling `media-gstreamer` will significantly reduce per-content-process RAM and startup threads in `-M` mode.
- **Unresolved Question:** Exact Windows `MediaFoundation` vs updated OpenSSL-3 GStreamer packaging path to restore YouTube/H.264/VP9/AV1 playback safely without shipping OpenSSL 1.1.x.
