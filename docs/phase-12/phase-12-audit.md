# Helix Engine — Phase 12 Repository & Git Forensic Audit

- **Date:** `2026-12-24`
- **Audit Branch:** `feature/phase-12-engine-evaluation` (branched cleanly from `feature/phase-11-security-isolation` @ `0fbe421`)
- **Working Tree Before Audit:** Clean (zero uncommitted modifications)
- **Phase 11 Status:** **Completed** (`0fbe421`, `318 passed; 0 failed; 0 ignored`, `28/28 self-check`, `cargo clippy --workspace --all-targets -- -D warnings` clean)

---

## 1. Git Branch, Tag & Ancestry Verification

### Branches & Tags
- **Tags:** *(none)*

| Branch | Commit | Status / Remote |
|---|---|---|
| `feature/phase-12-engine-evaluation` | `0fbe421` | **Active** (local only; not pushed) |
| `feature/phase-11-security-isolation` | `0fbe421` | Complete Phases 0–11 (local only; not pushed/merged to `main`) |
| `main` | `9df60c5` | `origin/main` (contains merged Phases 0–10) |
| `feature/phase-10-dom-webapis` | `c9b9494` | `origin/feature/phase-10-dom-webapis` (merged into `main`) |
| `feature/phase-9-javascript` | `e84e7ef` | `origin/feature/phase-9-javascript` (merged into `main`) |
| `origin/feature/phase-8-runtime` | `d3dc8d6` | Remote only (ancestor of `HEAD`) |
| `origin/feature/phase-7-gpu` | `171cd5d` | Remote only (ancestor of `HEAD`) |
| `feature/phase-6-paint` | `d0a1387` | `origin/feature/phase-6-paint` (ancestor of `HEAD`) |

### Verified Ancestry (`git merge-base --is-ancestor <branch> HEAD`)
Every prior phase branch is confirmed as a direct ancestor of `HEAD` (`0fbe421`):
- `feature/phase-6-paint` → `True`
- `origin/feature/phase-7-gpu` → `True`
- `origin/feature/phase-8-runtime` → `True`
- `feature/phase-9-javascript` → `True`
- `feature/phase-10-dom-webapis` → `True`
- `main` → `True` (6 Phase 11 commits ahead: `8598251`, `9ba5c81`, `1137a9d`, `3fdefbd`, `3fc7eae`, `0fbe421`)

> [!IMPORTANT]
> Because `feature/phase-11-security-isolation` (`0fbe421`) contains all completed work from Phases 0–11 and is ahead of `main` (`9df60c5`) by 6 commits, `feature/phase-12-engine-evaluation` was branched from `0fbe421` without modifying `main` or `feature/phase-11-security-isolation`.

---

## 2. Host Hardware & Toolchain Baseline (Exact Match to Target Spec)

| Component | Measured Value |
|---|---|
| **OS** | Microsoft Windows 11 Home Single Language `10.0.26300` Build `26300` |
| **CPU** | 12th Gen Intel(R) Core(TM) i5-12500H (`12C / 16T`) |
| **RAM** | `8 GB` DDR4-3200 single-channel Samsung (`7.63 GiB` total visible, `1.52 GiB` free at audit) |
| **GPUs** | NVIDIA GeForce RTX 3050 Laptop GPU (`4095 MB`, driver `32.0.16.1091`) + Intel(R) UHD Graphics (`2048 MB`, driver `32.0.101.6790`) |
| **Rust Toolchain** | `rustc 1.100.1 (20ddd0171 2026-11-25)` / `cargo 1.100.1` (`stable-x86_64-pc-windows-gnu`) |
| **Native Build Tools** | WinLibs MinGW-W64 `gcc` 16.2.0, `cmake`, `ninja`, `python` 3.13, `git`, `gh` |
| **Missing Build Tools** | **`cl.exe` (MSVC), `clang.exe` (LLVM), `x86_64-pc-windows-msvc` target, `uv`, `pwsh`** |
| **Installed Browsers** | Brave `159.1.101.67`, Microsoft Edge `159.0.4402.78` |
| **Helix Binaries** | `target\release\helix.exe` (`32.86 MB`), `target\debug\helix.exe` (`309.28 MB`) |

---

## 3. Workspace Inventory (19 Crates, ~58,458 Rust `src` LOC)

| Crate | `src` Files | `src` LOC | Int. Tests | `unsafe_code` Policy | Key External Runtime Deps |
|---|---:|---:|---:|---|---|
| `helix-core` | 9 | 1,345 | 0 | `#![forbid(unsafe_code)]` | *(none)* |
| `helix-events` | 4 | 572 | 0 | `#![forbid(unsafe_code)]` | *(none)* |
| `helix-html` | 14 | 8,511 | 4 | `#![forbid(unsafe_code)]` | *(none)* |
| `helix-dom` | 8 | 2,243 | 5 | `#![forbid(unsafe_code)]` | *(none)* |
| `helix-css` | 28 | 6,285 | 1 | `#![forbid(unsafe_code)]` | *(none)* |
| `helix-style` | 24 | 3,656 | 3 | `#![forbid(unsafe_code)]` | *(none)* |
| `helix-layout` | 22 | 3,918 | 6 | `#![forbid(unsafe_code)]` | *(none)* |
| `helix-paint` | 19 | 3,479 | 5 | `#![forbid(unsafe_code)]` | `parley 0.14`, `swash 0.2`, `png 0.18` |
| `helix-gpu` | 22 | 5,630 | 3 | `#![forbid(unsafe_code)]` | `wgpu 31` |
| `helix-network` | 10 | 2,354 | 3 | `#![forbid(unsafe_code)]` | `rustls 0.23` (`ring`), `webpki-roots`, `url 2` |
| `helix-security` | 8 | 1,763 | 4 | `#![forbid(unsafe_code)]` | `ring 0.17`, `url 2` |
| `helix-ipc` | 5 | 999 | 1 | `#![forbid(unsafe_code)]` | `url 2` |
| `helix-sandbox` | 5 | 660 | 1 | **`#![deny(unsafe_code)]`** (ADR-0040) | `windows-sys 0.61.2` |
| `helix-js` | 5 | 1,418 | 2 | `#![forbid(unsafe_code)]` | `rquickjs 0.15` (QuickJS-NG, C via `gcc`) |
| `helix-js-bindings` | 6 | 964 | 2 | `#![forbid(unsafe_code)]` | *(none)* |
| `helix-js-runtime` | 14 | 4,065 | 11 | `#![forbid(unsafe_code)]` | *(none)* |
| `helix-runtime` | 13 | 7,325 | 9 | `#![forbid(unsafe_code)]` | `url 2` |
| `helix-window` | 4 | 912 | 0 | `#![forbid(unsafe_code)]` | `winit 0.30`, `softbuffer 0.4` |
| `helix-browser` | 2 | 2,360 | 2 | `#![forbid(unsafe_code)]` | *(orchestrates workspace)* |
| **Total** | **222** | **58,458** | **62** | **18 forbid / 1 deny** | Zero Chromium/Blink/WebKit/Gecko/Servo |

---

## 4. Architecture Decisions Audited (`ADR-0001` – `ADR-0040`)

- **Phases 1–3 (`ADR-0001`–`0009`):** Acyclic Cargo workspace, generational `Arena<T>`, independent HTML5 (`TreeSink`, static entity table), intrusive DOM & `EventTargetState`.
- **Phases 4–5 (`ADR-0010`–`0015`):** Zero-dep CSS3/Selectors 4, `Rc<InheritedStyle>`, ancestor Bloom filter, `BoxTree`/`FragmentTree`, pluggable `TextMeasurer`.
- **Phases 6–7 (`ADR-0016`–`0023`):** Immutable `DisplayList`, `parley 0.14` + `swash 0.2`, CPU rasterizer + `png 0.18`, `wgpu 31` instanced GPU renderer + glyph atlas (`Auto` prefers iGPU).
- **Phase 8 (`ADR-0024`–`0028`):** `rustls` HTTP/1.1 worker-pool client, `winit 0.30` (`ControlFlow::Wait`), `softbuffer` fallback, paint-order hit testing, zero-relayout scroll, isolated Chrome UI.
- **Phases 9–10 (`ADR-0029`–`0036`):** QuickJS-NG (`rquickjs 0.15`), 3-crate JS boundary, dual preemptive limits, `Rc<RefCell<Document>>` DOM bridge, `WeakRef`/`FinalizationRegistry` wrappers, unified event loop (timers/`MutationObserver`/input), fail-closed Fetch subset, resumable `IncrementalHtmlParser` (`document.write`).
- **Phase 11 (`ADR-0037`–`0040`):** `helix-security` (`Origin`, same-site, CORS preflight/ACEH/PNA, CSP Level 3 w/ `ring::digest`), zero-unsafe `HLXI` v1 IPC (`helix-ipc`), brokered `helix renderer-worker` + crash recovery, isolated Windows Job Object + mitigation sandbox (`helix-sandbox`).

---

## 5. Forensic Code & Integration Findings

1. **Unintegrated Multi-Process Path:** Interactive `helix open` (`crates/helix-window/src/app.rs` line 516) instantiates `BrowserRuntime` **in-process**. Out-of-process `helix renderer-worker` (`crates/helix-browser/src/lib.rs` line 103) is exercised by `tests/multiprocess_isolation.rs` and `security_perf_bench.rs`, not yet wired into live tabs.
2. **Monolithic Binary Overhead:** `target\release\helix.exe` is `32.86 MB` because CLI, GPU (`wgpu`), windowing (`winit`), shaping (`parley`), and JS (`rquickjs`) compile into one executable, contributing to the measured `1,568.39 ms` cold worker spawn+handshake.
3. **Incomplete OS Sandboxing on Windows:** `helix-sandbox` sets Windows Job Objects (`KILL_ON_JOB_CLOSE`, `ActiveProcessLimit=1`, `ProcessMemoryLimit`, `BasicUIRestrictions`) and `SetProcessMitigationPolicy`, but `appcontainer_active: false` (full `AppContainer` profile provisioning deferred).
4. **Subtle Module Gaps / Duplication:**
   - No real unused crate dependency across the 19 crates (`helix-security` was cleanly extracted in Phase 11 and reused by `helix-network`, `helix-js-runtime`, `helix-ipc`, and `helix-runtime`).
   - Minor overlap: URL/scheme classification exists both in `helix-network::url_util` / `SchemePolicy` and `helix-security::origin` (intentional layering, candidate for consolidation if kept).
   - `helix-layout` flex-column `.card-item` stretch edge case (noted in Phase 10 showcase).
   - `parley` / ICU4X emits noisy warnings on CJK/Thai segmentation when visiting real-world sites such as Facebook.
5. **Major Missing Web-Platform Subsystems (relative to modern websites):**
   - No CSS Grid, CSS Transforms/Animations/Transitions, `calc()` full coverage, `@media` dynamic evaluation, `@font-face` webfont loading, or CSS pseudo-elements (`::before`/`::after`).
   - No image decoding (`<img>` PNG/JPEG/WebP/AVIF/SVG/GIF), audio/video codecs, `<canvas>` 2D, WebGL, WebGPU, WebAssembly.
   - No HTTP/2, HTTP/3 (QUIC), Brotli/Zstd decompression, persistent disk HTTP cache, Cookie Jar (`Set-Cookie`/`Cookie` header lifecycle), `localStorage`/`sessionStorage`/`IndexedDB`.
   - No ES Modules execution, Web Workers, Service Workers, WebSocket, WebRTC, History/PushState full API, Form submission/validation controls, Accessibility tree (`AccessKit`/`UIA`).
   - No OS-level `AppContainer` / Linux seccomp backend.
