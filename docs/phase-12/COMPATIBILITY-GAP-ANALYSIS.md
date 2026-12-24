# Helix Engine — Phase 12 Compatibility Gap Analysis

- **Date:** `2026-12-24`
- **Inspected Versions:**
  - **Helix Engine:** `feature/phase-12-engine-evaluation` @ `0fbe421` (Phases 0–11 complete, 19 crates, `58,458` src LOC)
  - **Servo:** `servo/servo` tag `v0.9.0` (`2026-12-11`, `main` `62dfa84295`, **582 WebIDL files** in `components/script_bindings/webidls`, >1.8M WPT subtests reported upstream)
  - **Ladybird:** `LadybirdBrowser/ladybird` `master` `c1fa0e7b6a` (`2026-12-24`, BSD-2-Clause, >2M WPT subtests reported upstream; LibJS frontend ported to Rust in Feb 2026; primary desktop alpha on macOS/Linux)

## 1. Classification Legend
- **Đã hỗ trợ** — Implemented and verified with real tests/fixtures in the codebase.
- **Hỗ trợ một phần** — Core subset implemented; notable spec gaps remain.
- **Chưa hỗ trợ** — Not implemented yet.
- **Có thể tái sử dụng từ thư viện** — Mature standalone crate exists (MIT/Apache-2.0/MPL-2.0/BSD).
- **Cần tự triển khai** — No drop-in standalone crate; requires engine/shell engineering.
- **Chưa xác định** — Not verified directly from source/runtime in this phase.

---

## 2. Eleven-Domain Web Compatibility Matrix

| Domain | Capability | Helix (`0fbe421`) | Servo (`v0.9.0`) | Ladybird (`c1fa0e7b6a`) | Standalone Reuse Option |
|---|---|---|---|---|---|
| **HTML** | HTML5 Tokenizer & Tree Builder | Hỗ trợ một phần (`helix-html`, `IncrementalHtmlParser`) | Đã hỗ trợ (`html5ever 0.40.1`) | Đã hỗ trợ (`LibWeb`) | `html5ever 0.40.1` (MIT/Apache-2.0) |
| **HTML** | Forms, validation, `<input>`/`<select>`/`<textarea>` UI | Chưa hỗ trợ | Hỗ trợ một phần | Hỗ trợ một phần | Cần tự triển khai (or via Servo/Blitz) |
| **HTML** | `<template>`, Custom Elements, Shadow DOM | Hỗ trợ một phần (`<template>` content only) | Hỗ trợ một phần | Hỗ trợ một phần | Cần tự triển khai / Servo |
| **DOM** | Node, Element, Document, Attributes, Traversal | Hỗ trợ một phần (`helix-dom`) | Đã hỗ trợ (582 WebIDLs) | Đã hỗ trợ (`LibWeb`) | Servo `script` |
| **DOM** | DOM Events (capture/target/bubble), `MutationObserver` | Hỗ trợ một phần (`helix-events`, `helix-js-runtime`) | Đã hỗ trợ | Đã hỗ trợ | Servo `script` |
| **DOM** | `Range`, `Selection`, `ResizeObserver`, `IntersectionObserver` | Chưa hỗ trợ | Hỗ trợ một phần | Hỗ trợ một phần | Servo / Cần tự triển khai |
| **CSS** | Tokenizer, Selectors Level 4, Cascade Level 5 | Hỗ trợ một phần (`helix-css`, `helix-style`) | Đã hỗ trợ (`stylo 0.25.0`) | Đã hỗ trợ (`LibWeb`) | `stylo 0.26.0` (MPL-2.0) |
| **CSS** | Block, Inline, Flexbox Level 1, Positioning | Hỗ trợ một phần (`helix-layout`, flex-column edge bug) | Đã hỗ trợ | Đã hỗ trợ | `taffy 0.17.0` (MIT) / Servo `layout` |
| **CSS** | CSS Grid, `calc()`, Container Queries, `@media` dynamic | Chưa hỗ trợ | Hỗ trợ một phần (`taffy` `calc`+`grid`) | Hỗ trợ một phần | `taffy 0.17.0` (`grid`, `calc`) |
| **CSS** | Transforms, Animations, Transitions, Filters, `::before`/`::after` | Chưa hỗ trợ | Hỗ trợ một phần | Hỗ trợ một phần | `stylo` + Servo `layout` |
| **CSS** | `@font-face` webfonts, full BiDi/CJK/Thai shaping | Chưa hỗ trợ (ICU4X warning noise on FB) | Hỗ trợ một phần (`harfrust 0.15`) | Hỗ trợ một phần | `parley 0.14` + `harfrust 0.16` |
| **JavaScript** | ES202x language, `Promise`, `async/await`, `BigInt`, `TypedArray` | Hỗ trợ một phần (`rquickjs 0.15` QuickJS-NG, interpreter only) | Đã hỗ trợ (SpiderMonkey `js` w/ `js_jit`) | Đã hỗ trợ (`LibJS` w/ Rust frontend + JIT) | `mozjs 0.29.2` (MPL-2.0) / `rquickjs 0.15` (MIT) / `boa_engine 0.22` (MIT/Unlicense) |
| **JavaScript** | ES Modules (`import`/`export`, dynamic `import()`) | Chưa hỗ trợ (boundary stub only) | Đã hỗ trợ (SpiderMonkey) | Đã hỗ trợ (`LibJS`) | `mozjs` / `rquickjs` |
| **JavaScript** | JIT compilation (critical for YouTube/Discord/Gmail) | Chưa hỗ trợ (QuickJS-NG has no JIT) | Đã hỗ trợ (`js_jit` feature) | Đã hỗ trợ | `mozjs` (SpiderMonkey) / `v8` (excluded? Chromium project — document tradeoff!) |
| **Web APIs** | `fetch`, `Headers`, `AbortController` | Hỗ trợ một phần (`helix-network` + JS bridge) | Đã hỗ trợ | Đã hỗ trợ | Servo `net` + `script` |
| **Web APIs** | `setTimeout`/`setInterval`/`queueMicrotask`/`requestAnimationFrame` | Hỗ trợ một phần (no `rAF` parity) | Đã hỗ trợ | Đã hỗ trợ | Servo `timers` |
| **Web APIs** | `localStorage`, `sessionStorage`, `IndexedDB`, `CacheStorage` | Chưa hỗ trợ | Đã hỗ trợ (`components/storage`: `webstorage`, `indexeddb`, `cache_storage`) | Hỗ trợ một phần | `rusqlite 0.38` (MIT) |
| **Web APIs** | `History.pushState`, `URLSearchParams`, `FormData`, `Intl` | Chưa hỗ trợ | Hỗ trợ một phần | Hỗ trợ một phần | Servo / ICU4X |
| **Security** | Origin, Same-Site, Secure Context, Mixed Content, PNA | Đã hỗ trợ (`helix-security`) | Hỗ trợ một phần | Hỗ trợ một phần | Giữ lại `helix-security` |
| **Security** | CORS preflight/`ACEH`/credentials + CSP Level 3 | Đã hỗ trợ (`helix-security` + live enforcement) | Hỗ trợ một phần | Hỗ trợ một phần | Giữ lại `helix-security` |
| **Security** | Cookie Jar (`HttpOnly`, `SameSite`, `Secure`, `Set-Cookie`) | Chưa hỗ trợ | Đã hỗ trợ (`cookie 0.18`) | Đã hỗ trợ | `cookie 0.18` (MIT/Apache-2.0) |
| **Security** | Windows OS-level process sandbox | Hỗ trợ một phần (Job Object + Mitigations; **`appcontainer_active: false`**) | **Chưa hỗ trợ** (`sandboxing.rs` logs `"Sandboxed multiprocess is not supported on this platform."` → `Process::Unsandboxed`) | Chưa hỗ trợ trên Windows (Linux/macOS focus) | Giữ & hoàn thiện `helix-sandbox` (AppContainer) |
| **Networking** | HTTP/1.1 + TLS 1.2/1.3 (`rustls`) | Đã hỗ trợ (`helix-network`) | Đã hỗ trợ (`hyper 1.10` + `rustls 0.23` + `rustls-platform-verifier`) | Đã hỗ trợ | `hyper 1.10` + `rustls 0.23` |
| **Networking** | HTTP/2 | Chưa hỗ trợ | Đã hỗ trợ (`hyper` `http2` feature) | Hỗ trợ một phần | `hyper` / `h2` |
| **Networking** | HTTP/3 (QUIC) | Chưa hỗ trợ | Chưa hỗ trợ (no `quinn`/`h3` in `v0.9.0` `Cargo.toml`) | Chưa hỗ trợ | `quinn 0.11.12` + `h3 0.0.9` |
| **Networking** | Brotli / Zstd / Gzip content decoding, disk cache | Chưa hỗ trợ | Hỗ trợ một phần (`flate2`, optional `brotli`) | Hỗ trợ một phần | `flate2`, `brotli`, `zstd` |
| **Graphics** | GPU rendering & compositing | Hỗ trợ một phần (`wgpu 31` instanced 2D) | Đã hỗ trợ (`webrender 0.70.1`, optional `vello 0.12`) | Hỗ trợ một phần | `webrender` / `vello 0.12.1` / `wgpu 31` |
| **Graphics** | `<canvas>` 2D, SVG rendering, WebGL, WebGPU | Chưa hỗ trợ | Đã hỗ trợ (`canvas`, `svg`, `webgl`, `webgpu` features) | Hỗ trợ một phần | Servo / `vello` |
| **Media** | Image decoding (PNG, JPEG, WebP, GIF, BMP, ICO, AVIF) | Chưa hỗ trợ (except PNG encode) | Đã hỗ trợ (`image 0.25`: bmp/gif/ico/jpeg/png/webp) | Đã hỗ trợ | `image 0.25.10` (MIT/Apache-2.0) |
| **Media** | Audio / Video playback & codecs (H.264/VP9/AV1/AAC/Opus) | Chưa hỗ trợ | Hỗ trợ một phần (`media-gstreamer` 0.25, external GStreamer DLLs) | Hỗ trợ một phần (FFmpeg) | `gstreamer` / `symphonia 0.6.1` (audio) |
| **Advanced** | Web Workers / `SharedWorker` | Chưa hỗ trợ | Đã hỗ trợ | Hỗ trợ một phần | Servo `script` |
| **Advanced** | WebSocket (`wss://`) | Chưa hỗ trợ | Đã hỗ trợ (`tungstenite`) | Đã hỗ trợ | `tungstenite` (MIT/Apache-2.0) |
| **Advanced** | Service Workers | Chưa hỗ trợ | Hỗ trợ một phần (`serviceworker.rs` in constellation; incomplete offline/fetch routing) | Chưa hỗ trợ / WIP | Cần tự triển khai / upstream Servo |
| **Advanced** | WebRTC | Chưa hỗ trợ | Hỗ trợ một phần (`gstreamer-webrtc` / `servo-media-webrtc` present) | Chưa hỗ trợ | `webrtc` / GStreamer |
| **Accessibility** | Accessibility tree (UIA on Windows) & keyboard navigation | Chưa hỗ trợ | Hỗ trợ một phần (`accesskit 0.24.0` + `accesskit_consumer 0.35.0`) | Hỗ trợ một phần | `accesskit 0.24` (MIT/Apache-2.0) |

---

## 3. Modern Real-World Website Gap Breakdown

> [!IMPORTANT]
> Rendering static HTML or passing unit tests is **not** modern web compatibility. Below are the concrete technical requirements for 6 representative real-world web applications and why Helix (`0fbe421`) cannot run them functionally today.

| Website | Critical Missing Capabilities in Helix (`0fbe421`) | Key Risks Even on Servo `v0.9.0` |
|---|---|---|
| **Google Search** | Cookie Jar, HTTP/2, Brotli, `<img>`/SVG, `@font-face`, CSS Grid/Flexbox refinements, full `History`/form submission, ES Modules | Generally highest likelihood of basic rendering/search; dynamic autocomplete/reCAPTCHA edge cases depend on WebAPI/fingerprint checks |
| **GitHub** | ES Modules, CSS Grid/Custom Properties/Transforms/`::before`/`::after`, Webfont icons/SVG, Cookie auth + `localStorage`, HTTP/2 + Brotli, `IntersectionObserver`/`ResizeObserver`, full form/CSRF flows | Complex Turbo/React hydration, code editors, WebAuthn passkeys, `Clipboard` edge cases |
| **YouTube** | **JIT JS execution** (QuickJS-NG is too slow), **MSE (Media Source Extensions) / EME (DRM) / VP9/AV1/H.264/Opus**, HTTP/2+3, Service Worker, `IndexedDB`, Shadow DOM / Polymer / Web Components, heavy Canvas/CSS Animations | **EME/Widevine DRM**, GStreamer MSVC codec bundling on Windows, high JS/DOM churn, Shadow DOM edge cases |
| **Facebook** | Full React/Comet ES Modules + **JIT JS**, WebSockets/MQTT realtime, `IndexedDB`, Cookies, **Image/WebP/Video codecs**, CJK/Vietnamese/Thai font shaping without ICU4X errors, CSS Grid/sticky/transforms, complex `MutationObserver` + `IntersectionObserver`, `ResizeObserver` | Heavy React virtual DOM, anti-bot/WebAPI probes, Service Worker push, audio/video calls (WebRTC) |
| **Discord** | **WebSocket (`wss://`)**, **WebRTC (voice/video + Opus/VP8/H.264)**, **JIT JS**, React + `IndexedDB` + `localStorage`, WebAudio, Notifications, Clipboard, complex CSS Grid/Flexbox/Animations, WebAssembly (voice noise suppression / E2EE) | WebRTC stability on Windows GStreamer, media permissions UI, WASM SIMD/threads, heavy continuous DOM updates |
| **Gmail** | **JIT JS**, complex `contenteditable`/IME/Selection/Range editing, Cookies + `IndexedDB` + Service Worker (offline), HTTP/2 + Brotli, `postMessage`/`iframe` cross-origin isolation, SVG/images, CSS Grid/Flexbox, Webfonts | Cross-origin `iframe` stability, `contenteditable` IME parity on Windows, OAuth/passkey flows |

### Summary Takeaway
- **Helix (`0fbe421`)** is missing **~70–80%** of the platform surface required for interactive daily use on the 6 target websites (most critically: **CSS Grid/Transforms/Animations, Image Decoding, Audio/Video Codecs + MSE, Cookies, `localStorage`/`IndexedDB`, HTTP/2 + Brotli, ES Modules, JIT JS, WebSockets, Web Workers, Service Workers, WebRTC, Form UI controls, Accessibility**).
- **Servo `v0.9.0`** already ships **582 WebIDL files**, `stylo 0.25`, `taffy 0.16.1` (`grid`+`calc`), `webrender 0.70.1`, SpiderMonkey (`js_jit` + WASM + ES Modules), `hyper` HTTP/2, `tungstenite` WebSockets, `cookie 0.18`, `image 0.25`, `components/storage` (`webstorage`, `indexeddb`, `cache_storage`), `accesskit 0.24`, and optional GStreamer media/WebRTC — representing **multiple engineer-years** of production browser-standards work that Helix would otherwise have to re-implement.
- Conversely, **Servo `v0.9.0` lacks a Windows OS sandbox** (`sandboxing.rs` explicitly spawns `Process::Unsandboxed`), lacks **HTTP/3 (`quinn`/`h3`)**, and lacks **complete Service Worker / EME DRM** support — areas where Helix's own `helix-sandbox` and `helix-security` architecture can add real, distinct value.
