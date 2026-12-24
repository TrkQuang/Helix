# Helix Engine — Phase 12 Final Report
## Engine Architecture Evaluation & Proof of Concept

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-12-engine-evaluation` (created from `feature/phase-11-security-isolation` @ `0fbe421`)
- **Git Policy:** Local commits only. **No push, no merge, no PR, no deleted branches, zero production `Cargo.toml`/`Cargo.lock` edits.**
- **Decision:** **`ADR-0041`** — Adopt **Servo (`libservo` `v0.9.0`+ LTS)** as the single Chromium-free web engine inside the **Helix Shell + `helix-sandbox`**, gated on Phase 13.0 Windows MSVC/LLVM source build & shared-GPU 10-tab RAM verification.

---

## 1. What Was Audited
- Verified full Git ancestry: `feature/phase-6-paint` (`d0a1387`), `origin/feature/phase-7-gpu` (`171cd5d`), `origin/feature/phase-8-runtime` (`d3dc8d6`), `feature/phase-9-javascript` (`e84e7ef`), `feature/phase-10-dom-webapis` (`c9b9494`), `main` (`9df60c5`), and Phase 11 (`0fbe421`, `318 passed; 0 failed; 0 ignored`, `28/28 self-check`) are all ancestors of `HEAD`.
- Audited all 19 workspace crates (`222` `src` files, `58,458` LOC, `18` `#![forbid(unsafe_code)]` + `1` `#![deny(unsafe_code)]` `helix-sandbox`), `ADR-0001`–`ADR-0040`, binary sizes (`release/helix.exe` = `32.86 MB`), and host hardware (**exact match to target spec**: Windows 11 Build `26300`, i5-12500H, `8 GB` DDR4-3200 single-channel, RTX 3050 Laptop + Intel UHD).
- Report: [phase-12-audit.md](phase-12-audit.md).

## 2. Engines & Libraries Researched
- **Servo `v0.9.0`** (`servo/servo`, `MPL-2.0`, `62dfa84295`, 582 WebIDLs, SpiderMonkey `js_jit`, `stylo 0.25`, `taffy 0.16.1`, `webrender 0.70.1`, `hyper` HTTP/1+HTTP/2, `rustls`, `tungstenite`, `cookie 0.18`, `image 0.25`, `components/storage`, `accesskit 0.24`, optional GStreamer; **no HTTP/3; `gaol` Windows sandbox disabled → `Process::Unsandboxed`**).
- **Ladybird** (`LadybirdBrowser/ladybird`, `BSD-2-Clause`, `c1fa0e7b6a`, >2M WPT subtests, pivoted Swift→Rust Feb 2026; primary macOS/Linux, Clang-CL/WSL2 on Windows, no Rust crates.io embedding API).
- **Standalone Rust Ecosystem:** `DioxusLabs/blitz` (`0.2.4`, `Apache-2.0`), `servo/stylo` (`0.26.0`, `MPL-2.0`), `DioxusLabs/taffy` (`0.17.0`, `MIT`), `servo/html5ever` (`0.40.1`, `MIT OR Apache-2.0`), `linebender/vello` (`0.12.1`, `MIT OR Apache-2.0`), `linebender/parley` (`0.14.0`), `rquickjs` (`0.15.0`), `boa_engine` (`0.22.0`), `mozjs` (`0.29.2`), `v8` (`158.1.0` — excluded for Chromium-free policy), `quinn` (`0.11.12`), `h3` (`0.0.9`), `image` (`0.25.10`), `symphonia` (`0.6.1`).
- Report: [COMPATIBILITY-GAP-ANALYSIS.md](COMPATIBILITY-GAP-ANALYSIS.md).

## 3. POC Results (Isolated in Scratch Outside Git Repo)
- **POC A1 (`servo = "0.9.0"` on `x86_64-pc-windows-gnu`):** **FAIL (`exit 101`)** after locking `748` packages; `glslopt v0.1.14` conflicts with MinGW UCRT `time.h` (`timespec_get`). Proves source builds on Windows require `x86_64-pc-windows-msvc` + LLVM/Clang.
- **POC A2 (Official `servoshell.exe` `v0.9.0`, SHA-256 verified):** `105.41 MB` exe / `275.88 MB` extracted across `91` DLLs (>130 MB FFmpeg/GStreamer; includes EOL OpenSSL 1.1.x `libcrypto-1_1-x64.dll`/`libssl-1_1-x64.dll`). Rendered `google.com` pixel-perfectly, `example.com` (RTL/SVG/CJK), `facebook.com` login (photo+UI; QR blank, 1 font error), `index.html` (3-col CSS Grid), `media_heavy.html` (SVG shapes; minor `<text>` drop), and `js_heavy.html` (`19–27 ms`). `github.com`/`youtube.com` headers rendered; bodies incomplete at `-x` exit (`IntersectionObserver is not defined`, missing `AV1` GStreamer plugin, `GStreamer-CRITICAL`).
- **POC B (`target\release\helix.exe` `0fbe421`):** `32.86 MB`, `28/28 self-check`, fast DOM init (`1–3 ms`), crisp Chrome UI, **but** CSS Grid collapsed to 1 column, all inline `<svg>` missing, `js_heavy.html` took `149 ms` (QuickJS-NG), and `facebook.com` hit `48` CSP/JS errors.
- **POC C (`html5ever 0.40.1` + `taffy 0.17.0` on GNU):** **PASS** (`48` packages, `38.90 s` release build, `1.97 MB` exe, 3-col Grid `235 µs`).
- Report: [POC-RESULTS.md](POC-RESULTS.md).

## 4. Measured Benchmarks (`Helix` vs `Servo v0.9.0` vs `Brave 159.1.101.67`)
- **Idle `about:blank` Private Commit is nearly identical:** Servo `1-proc` **`224.82 MB`** (`183.54 MB` WS) | Servo `-M` `228.06 MB` | Helix `228.16 MB` (`232.30 MB` WS, **`27.89 MB` GPU**) | Brave `228.46 MB` (`379.96 MB` WS, `69.89 MB` GPU).
- **JS `js_heavy.html` (60k obj + sort):** Servo SpiderMonkey JIT **`19–27 ms`** vs Helix QuickJS-NG **`149 ms`** (`5.5×–7.8×` faster).
- **Multi-Tab Scaling Proof:** Brave `10 tabs` in 1 shared window used **`1,145.02 MB` WS / `532.93 MB` Private / `60.50 MB` GPU** (`+29.3 MB` private/tab). Separate OS windows (`10×`) blew up memory to **`2,439.01 MB`** (Helix, free OS RAM down to `268.1 MB`) and **`2,814.11 MB` / `1,146.91 MB` GPU** (Servo).
- **Confounding factors & harness:** [BENCHMARK-RESULTS.md](BENCHMARK-RESULTS.md) & [`tools/phase12_bench.ps1`](../../tools/phase12_bench.ps1).

## 5. Selected Architecture (Weighted Score)
- **Option A — Servo `v0.9.0`+ LTS + Helix Shell/Sandbox:** **`7.45 / 10`** (**Selected**)
- Option C — Controlled Hybrid (`Blitz`/`Stylo`/`Taffy`/`html5ever`): `6.23 / 10`
- Option B — Helix Custom + Selective Reuse: `5.93 / 10`
- Option D — Ladybird (`LibWeb`/`LibJS`): `5.70 / 10`
- Full breakdown: [ENGINE-COMPARISON.md](ENGINE-COMPARISON.md), [MEMORY-ARCHITECTURE-ANALYSIS.md](MEMORY-ARCHITECTURE-ANALYSIS.md), and **`ADR-0041`** in [ENGINEERING_DECISIONS.md](../../ENGINEERING_DECISIONS.md).

## 6. Helix Components to Keep vs Replace (Starting Phase 13.1)
- **Keep & Strengthen:** `helix-core`, `helix-window` (`winit 0.30`), `helix-browser`, Chrome UI/tabs/bookmarks/history (`helix-runtime`), **`helix-sandbox`** (closes Servo's Windows unsandboxed gap!), **`helix-security`** (policy oracle), **`helix-ipc`**.
- **Replace / Archive (only after Phase 13.1 parity):** `helix-html`, `helix-dom`, `helix-events`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`, `helix-gpu` (slim/retire if shell shares WebRender), `helix-js`, `helix-js-bindings`, `helix-js-runtime`, `helix-network`.

## 7. Remaining Risks
- Windows MSVC + LLVM toolchain migration & `748`-crate compile cost.
- Servo Windows `gaol` sandbox is disabled (`Process::Unsandboxed`) until wrapped by `helix-sandbox` + `AppContainer`.
- Official Servo Windows bundle includes >130 MB FFmpeg/GStreamer DLLs and EOL OpenSSL 1.1.x DLLs.
- Missing upstream pieces on tested sites: `IntersectionObserver`, AV1 decoding, complete Service Workers, HTTP/3.

## 8. Phase 13 Roadmap
Detailed go/no-go milestones (`13.0`–`13.6`) in [PHASE-13-ROADMAP.md](PHASE-13-ROADMAP.md).
