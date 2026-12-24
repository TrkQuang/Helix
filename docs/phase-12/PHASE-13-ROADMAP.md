# Helix Engine — Phase 13 Roadmap (Transition to Servo LTS Core + Helix Shell & Windows Sandbox)

- **Date:** `2026-12-24`
- **Governing Decision:** `ADR-0041` (`ENGINEERING_DECISIONS.md`)
- **Precondition:** Phase 12 complete on `feature/phase-12-engine-evaluation`. **Do NOT start Phase 13 until user approves `ADR-0041` and Windows MSVC/LLVM toolchain setup.**

---

## Milestones & Measurable Go/No-Go Gates

### Phase 13.0 — Windows MSVC Toolchain & Shared-GPU Multi-Tab Go/No-Go Gate *(Evaluated 2026-12-24 → `NO-GO / BLOCKED ON G1`)*
- **Phase 13.0 Result:** See [docs/phase-13.0/PHASE-13.0-REPORT.md](../phase-13.0/PHASE-13.0-REPORT.md). `G3` (true in-window multi-tab) & `G4` (15-scenario benchmark) **PASS**; **`G1` FAIL** (VS 2022 Build Tools/ATL/WinSDK/LLVM/Admin absent on host); `G2`, `G5`, `G6`, `G7` **CONDITIONAL** (must strip `media-gstreamer` + EOL OpenSSL 1.1.x from content processes, pool same-origin processes to drop `-M` 10-tab Private Bytes from `1,081 MB` below `800 MB`, and add `ContentProcessSpawner` hook for Windows `AppContainer`).
- Install Visual Studio Build Tools (`x86_64-pc-windows-msvc`), LLVM/Clang (for `mozjs_sys`/`bindgen`), and `rustup target add x86_64-pc-windows-msvc`.
- Build minimal `servo = "0.9.0"` (or latest LTS) shell with `--no-default-features` + explicit feature set (`aws-lc-rs`, `bundled`, `js_jit`, `multiprocess`, `harfrust`, **no EOL OpenSSL 1.1.x**; evaluate optional `media-gstreamer` separately).
- **Mandatory Go/No-Go Gate:**
  - Clean compile on Windows 11 (`x86_64-pc-windows-msvc`).
  - Open **10 tabs inside 1 shared window** (`1` shared `RenderingContext` / GPU process).
  - Verify 10-tab Private Commit `<= 800 MB` (`<= 1.5×` Brave's measured `532.93 MB`) and GPU Dedicated Memory remains flat across tabs.
  - Verify `google.com`, `example.com`, `github.com`, `facebook.com` login, and `js_heavy.html` (`<= 30 ms`).
  - *Fallback:* If Go/No-Go fails, stop and revisit Option C (`Stylo` + `Taffy` + `html5ever`) via new ADR.

### Phase 13.1 — Single-Engine Helix Shell Integration (`helix-shell`)
- Connect `helix-window` (`winit 0.30`) + `helix-runtime::chrome_ui` (tab bar, omnibox, bookmarks, history, error pages) to `servo::ServoBuilder` + `WebViewBuilder` + `WebViewDelegate`.
- Enforce strict single-engine rule: **1 `WebView` per tab, zero Helix DOM/CSS/Layout/Paint/JS instantiated for web content.**
- Once shell parity passes all navigation/input/tab/history tests, move legacy Phase 1–10 engine crates (`helix-html`, `helix-dom`, `helix-events`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`, `helix-js*`, `helix-network`) to an archived reference branch/tag (never silently deleted without Git preservation).

### Phase 13.2 — Windows OS Sandbox Hardening & Supply-Chain Security
- Wrap Servo's multiprocess content worker spawn path on Windows with `helix-sandbox` (closing Servo `v0.9.0`'s verified `Process::Unsandboxed` gap in `components/constellation/sandboxing.rs`).
- Provision real **Windows `AppContainer`** SID/ACL profiles + Job Objects (`KILL_ON_JOB_CLOSE`, `ActiveProcessLimit=1`, `ProcessMemoryLimit`) + `SetProcessMitigationPolicy` (`appcontainer_active: true` verified via kernel test).
- Eliminate EOL OpenSSL 1.1.x DLLs (`libcrypto-1_1-x64.dll` / `libssl-1_1-x64.dll`) from any Windows media bundle; keep TLS 1.2/1.3 strictly on `rustls` (`aws-lc-rs` / `ring`).
- Wire `helix-security` as the shell navigation/PNA/Mixed Content policy gate before handing URLs to `WebView::load`.

### Phase 13.3 — Low-RAM Engine Profile (`8 GB` Single-Channel Windows Target)
- Implement 3-state tab lifecycle (`Active` → `Throttled Background` after 30 s → `Suspended/Discarded` after 10 min or memory pressure).
- Hook Windows `CreateMemoryResourceNotification(LowMemoryResourceNotification)` + `GlobalMemoryStatusEx` polling (`FreePhysicalMemory < 800 MB` triggers LRU eviction → discard oldest non-pinned tab).
- Set bounded subsystem caps (`128 MB` decoded image cache, `32 MB` glyph atlas, `32 MB` in-memory HTTP cache).
- Re-run `tools/phase12_bench.ps1` (updated for 10 true in-window tabs across Helix-Servo vs Brave vs Firefox).

### Phase 13.4 — Targeted Compatibility Closure & Modern Protocols
- Track/contribute upstream or patch LTS for the verified Phase 12 real-site blockers:
  - `IntersectionObserver` (blocked GitHub assets).
  - AV1 / modern media decoding via updated, OpenSSL-1.1-free media backend (YouTube/GitHub video).
  - `ErrorUtils` font-loading promise error on Facebook & SVG `<text>` omission seen on `media_heavy.html`.
  - Complete Service Worker fetch routing (Gmail/YouTube offline).
  - Optional HTTP/3 (`quinn` + `h3`) evaluation inside `servo-net`.

### Phase 13.5 — Automated WPT & Real-World Site Regression Suite
- Run reproducible CI tracking against:
  - Official WPT subsets (CORS, CSP, DOM, CSS Grid/Flexbox, HTML, Fetch).
  - Real-world smoke matrix (with wait-for-hydration instead of immediate `-x`): Google Search, GitHub, Facebook, YouTube, Discord, Gmail.
  - Zero site-specific hacks.

### Phase 13.6 — Release Engineering & Packaging
- Measure trimmed release installer/bundle size (target `< 120 MB` without bundled EOL DLLs; evaluate optional/on-demand media pack).
- Add crash reporter + clean auto-update signature verification (no silent unsigned binaries).
