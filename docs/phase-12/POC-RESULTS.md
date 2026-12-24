# Helix Engine — Phase 12 Proof of Concept (POC) Results

- **Date:** `2026-12-24`
- **Host:** Windows 11 Home `10.0.26300` Build `26300`, Intel Core i5-12500H (`12C/16T`), `8 GB` DDR4-3200 single-channel (`7.63 GiB` usable), RTX 3050 Laptop (`4095 MB`) + Intel UHD Graphics (`2048 MB`)
- **Host Rust Toolchain:** `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu`), WinLibs MinGW-W64 `gcc 16.2.0`; **`cl.exe` (MSVC), `clang.exe` (LLVM), and `x86_64-pc-windows-msvc` target are NOT installed**
- **Isolation Guarantee:** All POC Cargo projects, downloaded archives, and temporary images were placed strictly inside `C:\Users\shuut\.gemini\antigravity\brain\4bb51d1a-fae9-4740-91e0-2e3881b4c9d1\scratch\phase12-poc\` — **zero** experimental dependencies were added to Helix's production `Cargo.toml` / `Cargo.lock`.

---

## 1. POC A1 — Embedding `servo = "0.9.0"` from Source (`x86_64-pc-windows-gnu`)

- **Manifest:** `poc-servo-embed/Cargo.toml` (`servo = { version = "0.9.0", default-features = false, features = ["aws-lc-rs", "bundled", "js_jit", "harfrust"] }`)
- **Command:** `cargo check --manifest-path ...\poc-servo-embed\Cargo.toml`
- **Result:** **FAILED (`exit 101`)** after `~4 min` (locking **`748` packages** including `mozjs_icu_* v153.8.0`, `stylo 0.25.0`, `webrender 0.70.1`, `taffy 0.16.1`, `vello 0.12`, `accesskit 0.24`, `gaol 0.2.1`).
- **Exact First Hard Build Blocker:**
  ```text
  error: failed to run custom build command for `glslopt v0.1.14`
    glsl-optimizer/include/c11/threads_win32.h:643:1: error: static declaration of 'timespec_get' follows non-static declaration
    mingw64/x86_64-w64-mingw32/include/time.h:252:15: note: previous declaration of 'timespec_get' with type 'int(struct timespec *, int)'
  ```
- **Engineering Meaning:**
  1. `servo 0.9.0` cannot be built from source on this host's `x86_64-pc-windows-gnu` (WinLibs UCRT) toolchain.
  2. Official Servo Windows releases target **`x86_64-windows-msvc`** (requiring Visual Studio Build Tools `cl.exe` + LLVM/Clang for `mozjs_sys`/`bindgen` + prebuilt MSVC GStreamer deps if media is enabled).
  3. The transitive dependency graph (`748` crates) is **dramatically heavier** than Helix's current 19-crate workspace and `poc-selective-reuse` (`48` crates).

---

## 2. POC A2 — Official Prebuilt Servo `v0.9.0` Windows Runtime (`servoshell.exe`)

- **Source URL:** `https://github.com/servo/servo/releases/download/v0.9.0/servo-x86_64-windows-msvc.zip` (`99 MB`)
- **SHA-256 Verification:**
  - Expected: `138a9150ede0c7a0fd14c0fb2ba51742c02939d1a14600763a4fe58046722c57`
  - Actual:   `138a9150ede0c7a0fd14c0fb2ba51742c02939d1a14600763a4fe58046722c57`
  - Match: **`True`**
- **Extracted Package Inspection:**
  - Executable: `servoshell.exe` (**`105.41 MB`**, `Version: Servo 0.9.0-d3c09dcb1`)
  - Total extracted size: **`275.88 MB`** across **`91` DLLs**
  - Largest bundled DLLs: `avcodec-59.dll` (`92.73 MB`), `avformat-59.dll` (`32.34 MB`), `libGLESv2.dll` (`5.58 MB`, ANGLE), `avutil-57.dll` (`3.90 MB`), **`libcrypto-1_1-x64.dll` (`3.28 MB`) & `libssl-1_1-x64.dll` (`0.66 MB`)** (security note: OpenSSL 1.1.x bundled for GStreamer reached EOL in Sept 2023!), `gstvpx.dll` (`2.63 MB`), `libjpeg-8.dll` (`2.28 MB`), `libpng16-16.dll` (`2.04 MB`).
- **Windows Sandbox Source Verification (`components/constellation/sandboxing.rs` @ `v0.9.0`):**
  - Servo's `gaol` OS sandbox is **compiled out on Windows** — it logs `"Sandboxed multiprocess is not supported on this platform."` and spawns `Process::Unsandboxed(child)`.
- **Headless Runtime Results (`servoshell.exe -z -x --temporary-storage --window-size=1280x720 -o <png> <url>`):**

| Target URL | Wall Time | PNG Bytes | Visual & Console Result |
|---|---:|---:|---|
| `https://example.com` | `3,288.4 ms` | `111,523` | **PASS** — Crisp SVG icon + Arabic (RTL), CJK, French, Cyrillic, Spanish |
| `https://www.google.com` | `2,099.0 ms` | `69,870` | **PASS** — Pixel-accurate Vietnamese Google homepage, logo, buttons, color emoji, footer |
| `https://www.facebook.com` | `5,408.3 ms` | `613,052` | **PARTIAL/HIGH** — Full login layout, JPEG background photo, crisp typography, Meta logo, JS self-XSS console warning ran; QR box blank and 1 `ErrorUtils` font promise error |
| `https://github.com` | `2,124.3 ms` | `29,688` | **PARTIAL** — Crisp top navbar (`Products`/`Developers`/`Search`/`Sign in`/`Sign up`); hero area blank at `-x` exit; logged `IntersectionObserver is not defined`, missing GStreamer `AV1` decoder (`video/x-av1`), and `GStreamer-CRITICAL` |
| `https://www.youtube.com` | `3,732.5 ms` | `30,261` | **PARTIAL** — Crisp header (`YouTube VN`, Search, mic, `Sign in`); feed blank at `-x` exit; logged `ytmainappweb` JS errors and `GStreamer-CRITICAL` |
| `http://127.0.0.1/index.html` | `2,348.7 ms` | `141,204` | **PASS** — True 3-column CSS Grid, cards, buttons, JS `init_ms=14` |
| `http://127.0.0.1/js_heavy.html` | `656.7 ms` | `34,211` | **PASS** — SpiderMonkey JIT completed 60k-object sort+bucket in **`27 ms`** (`total=359980`) |
| `http://127.0.0.1/media_heavy.html` | `662.6 ms` | `101,399` | **PARTIAL** — Flexbox wrap + all SVG shapes/circles/badges rendered (`init_ms=24`); minor `<text>` omission inside some SVG tiles |

*Confounding note:* `-x` exits immediately after the document `load` event, so late client-side SPA hydration (GitHub/YouTube body, Facebook QR code) may be cut short before painting.

---

## 3. POC B — Current Helix Engine (`target\release\helix.exe`, Phase 11 @ `0fbe421`)

- **Binary:** `target\release\helix.exe` (**`32.86 MB`**, single self-contained executable — `8.4×` smaller on disk than extracted Servo `275.88 MB`).
- **Self-Check:** `PASS (28/28)`
- **Local Fixture Results (`helix.exe navigate --output --backend gpu --js-debug`):**

| Target URL | Wall Time | PNG Bytes | Visual & Console Result |
|---|---:|---:|---|
| `http://127.0.0.1/index.html` | `1,906.9 ms` | `44,269` | **PARTIAL** — Crisp Helix Chrome UI + buttons + `init_ms=3` (faster init than Servo's `14 ms`), **but CSS Grid collapsed to 1 column** |
| `http://127.0.0.1/js_heavy.html` | `1,135.2 ms` | `22,677` | **PASS (slow JIT gap)** — QuickJS-NG completed exact same 60k-object workload (`total=359980`) in **`149 ms`** (**5.5× slower** than Servo's `27 ms`); standalone `eval-js` took `228.6 ms`, `js_heap_used=11.13 MB` |
| `http://127.0.0.1/media_heavy.html` | `1,040.0 ms` | `32,884` | **PARTIAL** — Flexbox wrap clean + `init_ms=1`, **but all inline `<svg>` graphics are invisible** |

- **Live HTTPS `helix.exe navigate` Results (headless fetch + parse + style + JS, zero image/video decoding):**
  - `https://example.com`: `200`, `981.7 ms`, `js_errors=1`
  - `https://github.com`: `200`, `7,404.3 ms`, `stylesheets=24`, `scripts=0`, `js_errors=5`
  - `https://www.google.com`: `200`, `1,058.4 ms`, `stylesheets=1`, `scripts=11`, `js_errors=0`
  - `https://www.youtube.com`: `200`, `8,376.0 ms`, `stylesheets=5`, `scripts=38`, `js_errors=5`
  - `https://www.facebook.com`: `200`, `2,429.1 ms`, `stylesheets=1`, `scripts=0`, **`js_errors=48`** (strict CSP blocked `data:application/x-javascript` script elements)

---

## 4. POC C — Selective Component Reuse (`html5ever 0.40.1` + `taffy 0.17.0` on GNU)

- **Manifest:** `poc-selective-reuse/Cargo.toml` (`html5ever 0.40.1`, `markup5ever_rcdom 0.38`, `taffy 0.17.0` with `features = ["grid", "calc"]`)
- **Result:** **PASS** on `x86_64-pc-windows-gnu`!
  - Locked **`48` packages** (vs `748` for `servo 0.9.0`).
  - Release build time: **`38.90 s`** (zero MSVC/LLVM/Clang required).
  - Release binary size: **`1.97 MB`**.
  - 3-column CSS Grid computation (`1024 px` wide, `16 px` gap): `grid_root=(1024.0×176.0)`, `c1=(0.0,0.0,331.0×80.0)`, `c4=(0.0,96.0,331.0×80.0)` in **`235 us`**.
- **Caveat:** `poc-selective-reuse` printed unused-dependency warnings for `html5ever`/`markup5ever_rcdom` because only `taffy` layout was invoked in the micro-POC; additionally, `stylo` + `mozjs` + `webrender` would still be needed to match Servo's CSS/JS/WebGL/Canvas/Storage compatibility, pulling back the MSVC/LLVM toolchain requirement and massive crate graph.
