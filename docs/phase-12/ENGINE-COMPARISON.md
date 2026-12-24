# Helix Engine — Phase 12 Weighted Engine Comparison

- **Date:** `2026-12-24`
- **Decision Goal:** Choose the optimal **Chromium-free**, Rust-first architecture for Helix Browser delivering modern website compatibility, low RAM/CPU/GPU usage, Windows 11 stability, and real OS security.
- **Evidence Base:** [phase-12-audit.md](phase-12-audit.md), [COMPATIBILITY-GAP-ANALYSIS.md](COMPATIBILITY-GAP-ANALYSIS.md), [POC-RESULTS.md](POC-RESULTS.md), [BENCHMARK-RESULTS.md](BENCHMARK-RESULTS.md), [MEMORY-ARCHITECTURE-ANALYSIS.md](MEMORY-ARCHITECTURE-ANALYSIS.md).

---

## 1. Evaluation Criteria & Weights

| Criterion | Weight |
|---|---:|
| Website compatibility | **25%** |
| RAM efficiency | **20%** |
| CPU/GPU performance | **15%** |
| Windows integration | **10%** |
| Security architecture | **10%** |
| Maintainability | **10%** |
| Rust integration | **5%** |
| Build complexity | **5%** |
| **Total** | **100%** |

*Scoring scale: `0`–`10` (higher is better). Every score reflects verified Phase 12 evidence, **not** language preference or marketing claims.*

---

## 2. Weighted Comparison Matrix

| Criterion (Weight) | **Option A: Servo `v0.9.0`+ LTS + Helix Shell/Sandbox** | **Option B: Helix Custom + Selective Reuse** | **Option C: Controlled Hybrid (`Blitz`/`Stylo`/`Taffy` + Helix JS/Net)** | **Option D: Ladybird (`LibWeb`/`LibJS`)** |
|---|---:|---:|---:|---:|
| Website compatibility (25%) | **8.0** *(2.000)* | 2.5 *(0.625)* | 4.5 *(1.125)* | 7.5 *(1.875)* |
| RAM efficiency (20%) | 7.5 *(1.500)* | **8.0** *(1.600)* | 7.5 *(1.500)* | 6.0 *(1.200)* |
| CPU/GPU performance (15%) | **8.5** *(1.275)* | 5.0 *(0.750)* | 6.0 *(0.900)* | 6.5 *(0.975)* |
| Windows integration (10%) | 6.5 *(0.650)* | **8.0** *(0.800)* | 6.5 *(0.650)* | 3.0 *(0.300)* |
| Security architecture (10%) | 7.0 *(0.700)*¹ | **8.0** *(0.800)* | 7.5 *(0.750)* | 6.0 *(0.600)* |
| Maintainability (10%) | **7.5** *(0.750)* | 4.5 *(0.450)* | 5.5 *(0.550)* | 5.0 *(0.500)* |
| Rust integration (5%) | 9.0 *(0.450)* | **9.5** *(0.475)* | 9.0 *(0.450)* | 2.5 *(0.125)* |
| Build complexity (5%) | 2.5 *(0.125)* | **8.5** *(0.425)* | 6.0 *(0.300)* | 2.5 *(0.125)* |
| **Weighted Total** | **`7.45 / 10`** | **`5.93 / 10`** | **`6.23 / 10`** | **`5.70 / 10`** |

> ¹ **Crucial Security Distinction:** Upstream Servo `v0.9.0` *alone* on Windows would score **~4.0/10** on Security because `components/constellation/sandboxing.rs` disables `gaol` on Windows and spawns `Process::Unsandboxed`, and the official Windows zip bundles EOL OpenSSL 1.1.x (`libcrypto-1_1-x64.dll` / `libssl-1_1-x64.dll`). Option A scores **7.0** *only* when paired with Helix's `helix-sandbox` (Windows Job Objects + Mitigations + Phase 13 `AppContainer`) and removing/updating OpenSSL 1.1.x.

---

## 3. Upstream vs Embedding vs Post-Integration Breakdown

### Option A — Servo (`servo` crate / `libservo` LTS) as Core Engine + Helix Shell
- **Upstream engine capability:** 582 WebIDL files, `html5ever 0.40.1`, `stylo 0.25.0`, `taffy 0.16.1` (`grid`+`calc`), `webrender 0.70.1`, SpiderMonkey (`js_jit` + ES Modules + WASM), `hyper` HTTP/1.1+HTTP/2, `rustls`, `tungstenite` WebSockets, `cookie 0.18`, `image 0.25`, `components/storage` (`webstorage`, `indexeddb`, `cache_storage`), `accesskit 0.24`, optional GStreamer media/WebRTC. Verified rendering `google.com`, `example.com`, `facebook.com` login, CSS Grid, SVG shapes, and `js_heavy.html` in `19–27 ms`.
- **Embedding API capability:** Clean `servo 0.9.0` crate on crates.io (`MPL-2.0`): `ServoBuilder`, `WebView`, `WebViewBuilder`, `WebViewDelegate`, `EventLoopWaker`, `WindowRenderingContext`, `OffscreenRenderingContext`, `SoftwareRenderingContext`. Directly matches Helix's `winit 0.30` shell (`examples/winit_minimal.rs`).
- **Real post-integration capability in Helix:** Full single-engine tab management (`1 WebView` per tab, **1 shared GPU/compositor context**), Helix custom Chrome UI, omnibox, bookmarks, history, low-RAM tab suspension, and Helix's Windows OS sandbox + security policy layer.
- **What Helix must still build:** Windows MSVC + LLVM toolchain migration (`glslopt` failed on GNU); Windows `AppContainer` sandbox wrapping Servo content processes; removing/replacing EOL OpenSSL 1.1.x DLLs; multi-tab shell UI chrome integration; tab suspension & memory budgets; upstream/shell gaps (`IntersectionObserver`, AV1/modern codecs, HTTP/3 `quinn`/`h3`, complete Service Workers).
- **Pros:** Massive compatibility leap (years saved), `5.5×–7.8×` faster JIT JS, lowest idle memory (`183.5 MB` WS / `224.8 MB` private), monthly releases + 9-month LTS, 100% Chromium-free.
- **Cons / Risks:** `748`-crate graph, requires MSVC + LLVM on Windows, `275.88 MB` extracted bundle (primarily >130 MB FFmpeg/GStreamer DLLs), upstream breaking API churn outside LTS, missing Windows sandbox upstream.
- **Development Cost:** **Medium (months to polished multi-tab browser)** — vs multi-year for Option B.

### Option B — Helix Custom Engine + Selective Library Reuse
- **Upstream library capability:** Mature leaf crates (`html5ever 0.40.1`, `taffy 0.17.0`, `image 0.25.10`, `quinn 0.11.12`, `h3 0.0.9`, `hyper 1.10`, `parley 0.14`).
- **Embedding API capability:** Direct Rust crate integration, zero `libservo` API constraints, compiles cleanly on `x86_64-pc-windows-gnu`.
- **Real post-integration capability in Helix:** Smallest binary (`32.86 MB`), strongest pure-Rust `#![forbid(unsafe_code)]` posture (18/19 crates), lowest idle GPU memory (`27.89 MB`), **but still missing ~70–80% of modern web APIs** and stuck on non-JIT QuickJS-NG (`149 ms` vs `19–27 ms`).
- **What Helix must still build:** CSS Grid/Transforms/Animations, SVG, `<canvas>` 2D, WebGL/WebGPU, Image/Video/Audio decoding + MSE, Cookies, `localStorage`/`IndexedDB`, HTTP/2+3+Brotli, ES Modules, JIT JS engine (replacing QuickJS-NG), WebSockets, Web Workers, Service Workers, WebRTC, Forms UI, Accessibility (`AccessKit`), 500+ WebIDL interfaces.
- **Pros:** Total architectural control, tiny binary, fast GNU builds, clean existing test suite (`318` passing).
- **Cons / Risks:** **Extremely high risk of never reaching daily-driver compatibility** on GitHub/YouTube/Facebook/Discord/Gmail with a small team; QuickJS-NG lacks JIT.
- **Development Cost:** **Very High (multi-year full browser engine build)**.

### Option C — Controlled Hybrid (`Blitz`/`Stylo`/`Taffy`/`html5ever` + Helix JS/Net/Shell)
- **Upstream capability:** `Stylo` (Firefox-grade CSS), `Taffy` (Flexbox+Grid+`calc`, verified `235 us` / `1.97 MB`), `html5ever`, `Vello` (GPU 2D).
- **Embedding capability:** Clean Rust crates (`Apache-2.0`/`MIT`/`MPL-2.0`); no dual DOM/CSS if `blitz-dom` owns rendering.
- **Real post-integration capability in Helix:** Great static HTML/CSS/Grid documents with lighter weight than full Servo, **but still lacks WebIDL breadth, JIT JS, WebGL/WebGPU, WebRTC, Media, Storage, Service Workers**.
- **What Helix must still build:** Nearly all of the JS/DOM WebIDL bindings (500+ APIs), JIT JS integration, Storage/IndexedDB, Media, WebSockets, Workers, Service Workers, Accessibility.
- **Pros:** Lighter than Servo (no SpiderMonkey/GStreamer by default), strong Rust layout/CSS foundation.
- **Cons / Risks:** Solves HTML+CSS+Layout only (~25–30% of modern web compatibility); leaves the hardest 70% (JS JIT + WebIDLs + Media + Workers) unbuilt.
- **Development Cost:** **High (multi-year for real web apps)**.

### Option D — Ladybird (`LibWeb`/`LibJS`)
- **Upstream capability:** Independent C++ engine (BSD-2-Clause), >2M WPT subtests, pivoting Swift → Rust (LibJS frontend ported in Feb 2026).
- **Embedding capability:** No stable Rust embedding crate on crates.io; designed as standalone desktop browser application.
- **Real post-integration capability in Helix:** High compatibility potential on Linux/macOS, **poor fit on Windows** today (Clang-CL/WSL2 only, no native MSVC/GNU release) and heavy C++ FFI impedance against Helix's Rust shell.
- **What Helix must still build:** Custom C++/Rust FFI embedding layer, Windows port/sandbox, shell UI integration.
- **Pros:** Permissive BSD-2-Clause license, rapid WPT progress, strong architectural clarity.
- **Cons / Risks:** C++ core safety gap, mid-transition Swift→Rust churn, weak Windows status, zero crates.io embedding path.
- **Development Cost:** **Very High for Windows Rust integration**.

---

## 4. Note on Alternative Architecture
No separate 5th Chromium-free browser engine matches Servo's combination of Rust-native embedding API, LTS releases, SpiderMonkey JIT, 582 WebIDLs, and working Windows 11 binaries. The strongest realistic **Alternative** is simply **Option A with phased toolchain/feature trimming**: compile `servo` LTS with `--no-default-features` + explicit feature flags (making heavy GStreamer media optional/pluggable or isolated, eliminating EOL OpenSSL 1.1.x, and wrapping content processes with `helix-sandbox`).
