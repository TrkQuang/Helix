# Helix Browser — Phase 13.1 Final Report
## Helix Servo Shell Integration (`servo = "=0.9.0"`)

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-13.1-servo-shell-integration` (branched from verified Phase 13.0-R1 commit `74bcd8e`)
- **Git Policy:** No push, no merge, no PR, no history rewrite. All 19 original Helix crates preserved intact.

---

# **FINAL VERDICT: `CONDITIONAL`**

Core single-window, multi-tab Helix-over-Servo integration **WORKS END-TO-END** (`helix-servo.exe` + `helix.exe open --engine servo`), compiled with zero source patches, zero `unsafe` in `helix-servo-shell`, zero GStreamer/FFmpeg/OpenSSL 1.1.x DLLs, zero Chromium/WebView2/CEF, and zero regressions across the 19-crate root workspace.

The verdict is **`CONDITIONAL`** (not unconditional `PASS`) because **4 pre-release items remain open** for Phase 13.2+:
1. **`G7` (Security — Open Hard Blocker):** Windows `AppContainer` content-process sandbox is prepared/documented, not yet implemented (`1P` default; `-M` spawns unsandboxed `Medium` children).
2. **`G5` (RAM — Conditional):** `10`-tab `1P` memory comfortably meets `<= 800 MB` (`346–401 MB` Private), but sandboxed multiprocess (`-M`) + heavy SPAs (Facebook `685 MB`/tab, GitHub `823 MB`/tab in Phase 13.0) remain unresolved.
3. **`G6` (Media — Conditional):** `media-gstreamer` omitted (eliminates EOL OpenSSL 1.1.x & `162 MB` DLL bloat), so video/audio playback is not available yet.
4. **Compatibility & UX polish:** YouTube (`FAIL` skeleton), GitHub hero (`IntersectionObserver` missing), `run_headless` fast-page screenshot race, and 5×7 ASCII bitmap font in `chrome.rs`.

---

## 1. Architecture
- Created standalone Cargo sub-workspace [crates/helix-servo-shell](../../crates/helix-servo-shell) (`[workspace]` + `exclude = ["crates/helix-servo-shell"]` in root [Cargo.toml](../../Cargo.toml)), resolving the verified `icu_normalizer ~2.1.1` (`mozjs_sys v153.8.0-0` / `icu_capi = "=2.1.2"`) vs `icu_normalizer ^2.4.0` (`parley = "0.14"` in `helix-paint`) Cargo conflict without modifying `helix-paint` or root `Cargo.lock`.
- Zero Servo, Surfman, SpiderMonkey, or WebRender types leak outside `crates/helix-servo-shell/src/engine.rs`.
- Public Helix-owned types: `ServoTabId`, `ServoShellConfig`, `ServoNavigationRequest`, `NavigationDecision`, `ServoNavigationState`, `ServoTab`, `ServoTabEvent`, `ServoShellError`, `ShellMetricsSnapshot`, `ShellRunReport`, `TabRegistry`, `HelixNavigationGate`, `FocusTarget`, `BrowserShortcut`, `KeyRoute`, `PointerRoute`.
- Full design: [ARCHITECTURE.md](ARCHITECTURE.md), [ADR-0042-SERVO-SHELL-INTEGRATION.md](ADR-0042-SERVO-SHELL-INTEGRATION.md).

## 2. API Verification
Source-verified against pinned `servo = "=0.9.0"` in [API-REVALIDATION.md](API-REVALIDATION.md):
- `Servo(Rc<ServoInner>)` and `WebView` are `!Send`/`!Sync` (main-thread affine).
- **No `WebView::stop()` method** exists in `0.9.0` → implemented best-effort cancellation via `WebViewDelegate::load_web_resource` intercept + `cancel()`.
- **`surfman::declare_surfman!()`** expands on Windows to `#[no_mangle]`, `#[link_section = ".drectve"]`, and `pub static mut` → **deliberately omitted** to preserve `#![forbid(unsafe_code)]` (unnecessary for `SoftwareRenderingContext`).
- No public `ContentProcessSpawner` hook exists in `servo-constellation 0.9.0`.

## 3. Integration Changes
- **Added:** `crates/helix-servo-shell/` (`Cargo.toml`, `Cargo.lock`, `src/{lib,types,security,tabs,input,metrics,chrome,engine,window,main}.rs`, `tests/lifecycle_stress.rs`).
- **Modified (minimal):**
  - Root `Cargo.toml`: added `exclude = ["crates/helix-servo-shell"]` (19 members preserved).
  - `crates/helix-browser/src/lib.rs`: added `--engine servo|legacy`, `--tab`, `--headless`, `--multiprocess`, `--metrics-json`, `--timeout-ms` delegation to sibling/built `helix-servo.exe` (preserves `VERSION_LINE` & `28/28` self-check).
  - `ENGINEERING_DECISIONS.md`: appended `ADR-0042`.
- **Unchanged:** Zero lines changed across all 18 other crates under `crates/`.
- **PE Import Audit (`dumpbin /dependents helix-servo.exe`):** `175.77 MB` unoptimized dev (`debug=0`), `34` direct Windows OS / VC++ CRT DLLs, **`FORBIDDEN_DLLS=0`** (zero GStreamer, FFmpeg, OpenSSL 1.1.x, Chromium, WebView2, CEF).

## 4. `RenderingContext` Design
- **One** `Servo` instance + **one** shared `Rc<SoftwareRenderingContext>` shared across ALL `WebView` tabs (`rendering_context_count == 1`).
- Helix owns the single frameless `winit 0.30` window, dark modern Chrome UI (`chrome.rs`), and `softbuffer 0.4` surface; active `WebView` calls `paint()` → `read_to_image()` RGBA8 blit strictly beneath `chrome_height_phys()`.
- Avoids `WindowRenderingContext` `HWND` swapchain collisions and keeps zero `unsafe` in `helix-servo-shell`.

## 5. Multi-Tab Results (Single Window, `contexts = 1`)
Verified live via `helix-servo.exe` with visual PNG checks:
- **`1` tab (`example.com`):** `status=complete`, `title="Example Domain"`, `contexts=1`, `frames=12`, `329.86 MB` Private / `242.71 MB` WS. Visually verified in `example_window.png` (Helix Chrome + SVG + English, Arabic RTL, CJK, French, Cyrillic, Spanish).
- **`2` tabs (`example.com`, `iana.org`):** `2/2 complete`, distinct titles, `contexts=1`, `frames=33`, `364.47 MB` Private / `296.56 MB` WS.
- **`5` mixed tabs (`example.com`, `iana.org`, `about:blank`, `helix://newtab`, `example.com/?t=5`):** `4` `WebView`s (NTP stays lightweight), `contexts=1`, `frames=114`, `349.23 MB` Private / `245.93 MB` WS.
- **`10` HTTPS tabs (`example.com/?t=1..9`, `iana.org`):** `10/10 complete`, `10` `WebView`s, `contexts=1`, `frames=186`, **`390.10 MB` Private / `268.34 MB` WS**. Visually verified in `tabs_10_window.png`.
- **CLI delegation (`helix.exe open --engine servo`):** `DELEGATE_EXIT=0`, `title="Example Domain"`, `contexts=1`.

## 6. Input & Event Routing
Implemented & unit-tested in `crates/helix-servo-shell/src/input.rs`:
- Browser shortcuts (`Ctrl+T`, `Ctrl+W`, `Ctrl+Tab`, `Ctrl+Shift+Tab`, `Ctrl+1..9`, `Ctrl+L`, `Alt+D`, `Alt+Left`, `Alt+Right`, `F5`, `Ctrl+R`, `Escape`) intercepted before reaching Servo.
- Pointer events above `chrome_height_phys()`, inside overlays/sidebars, or on `helix://newtab` route strictly to `PointerRoute::Chrome`; content clicks translate coordinates by `(x, y - chrome_height_phys)` and shift focus to `FocusTarget::WebContent`.
- Typing in the Omnibox stays isolated from web content; tab switches preserve focus cleanly.
- Forwarded Servo `0.9.0` events: `MouseMove`, `MouseButton`, `MouseLeftViewport`, `Wheel`, `Keyboard`, `Ime::Commit`.

## 7. Navigation Integration
- **Implemented:** Omnibox URL/search resolution, Back/Forward/Reload, best-effort Stop (`load_web_resource` cancel), page title, loading state, per-tab session history mirror, new/close tab, HTTPS green indicator, `HelixNavigationGate` (`SchemePolicy::browser_default()` blocking `javascript:`, `vbscript:`, `data:text/html`, `file:`, malformed URLs).
- **Not yet implemented (honestly declared):** File downloads (`DownloadUnsupported` event placeholder), permission prompt UI, cookie/storage management UI, HTTP auth prompt UI, bookmarks/history persistence UI inside `helix-servo.exe`.

## 8. Memory Measurements
Full report: [MEMORY-OBSERVABILITY-REPORT.md](MEMORY-OBSERVABILITY-REPORT.md) (harness: [tools/phase13_1_bench.ps1](../../tools/phase13_1_bench.ps1)).

| Scenario (`1P`, `contexts = 1`) | Tabs | Private MB | WS MB | First Render (ms) | Settled |
|---|---:|---:|---:|---:|---:|
| `1p_1_idle` | `1` | `187.33` | `132.83` | `84` | `1/1` |
| `1p_2_idle` | `2` | `178.55` | `119.18` | `58` | `2/2` |
| `1p_5_idle` | `5` | `223.48` | `147.01` | `67` | `5/5` |
| `1p_10_idle` | `10` | `271.89` | `164.43` | `102` | `10/10` |
| `1p_10_light` | `10` | **`346.55`** | **`211.05`** | `791` | `10/10` |
| `1p_10_mixed` | `10` | **`354.10`** | **`221.22`** | `825` | `10/10` |
| `1p_10_js_heavy` | `10` | **`401.02`** | **`297.82`** | `753` | `10/10` |
| `1p_10_media_heavy` | `10` | **`350.14`** | **`209.61`** | `822` | `10/10` |

- **2-child-process-per-tab root cause verified:** `servo-constellation-0.9.0/constellation.rs:955-985, 3475-3525` spawns Process #1 for initial `about:blank` (`registered_domain_name == None`), then Process #2 upon HTTP(S) navigation while `about:blank` retains its `Rc<EventLoop>`.
- **Honest telemetry gaps:** `gpu_memory_bytes: null` (CPU GL readback), `image_cache_bytes: null` (not exposed by Servo `0.9.0`).

## 9. Compatibility Results (7 Real Websites)
Full visual inspection report: [COMPATIBILITY-SMOKE-TEST.md](COMPATIBILITY-SMOKE-TEST.md).

| Site | Verdict | Notes |
|---|---|---|
| `example.com` | **`PASS`** | Perfect in interactive window (`example_window.png`); fast-page capture race in `--headless` noted |
| Google Search | **`PARTIAL`** | Clean Vietnamese UI & search pill; wordmark missing in single-frame capture |
| GitHub | **`PARTIAL`** | Header/stripe render; **hero blank** (`IntersectionObserver is not defined` 3×, timeout at `head_parsed`) |
| YouTube | **`FAIL`** | Skeleton placeholders only; JS error + `media-gstreamer` disabled |
| Facebook | **`PARTIAL`** | Sharp login UI & photo; QR box blank + `ErrorUtils` error (`685 MB` Private) |
| Discord | **`PARTIAL`** | Clean nav, headline, body, robot asset; hero visuals incomplete |
| Gmail | **`PARTIAL`** | Sharp Google Sign-In redirect UI & focused caret; authenticated inbox not tested |

## 10. Stability Results
Full report: [STABILITY-REPORT.md](STABILITY-REPORT.md).
- MSVC (`--features servo-engine`): **`12 passed; 0 failed`** (`9` unit + `3` stress including live 10-tab Servo create/switch/resize-to-0x0/invalid-URL/unreachable-HTTPS/close-all/shutdown in `1.77s`).
- GNU (`helix-servo-shell` default): **`11 passed; 0 failed`**, `fmt` clean, `clippy --all-targets -- -D warnings` clean.
- Root 19-crate GNU workspace: `fmt` clean, `clippy --workspace --all-targets -- -D warnings` clean, `self-check` **`28/28`**, `cargo test --workspace` **exit `0`** (all suites passed).

## 11. Security Limitations
- **`G7` (Windows `AppContainer`) is NOT solved in Phase 13.1.** Default execution is `1P` (in-process threads) and `--multiprocess` spawns unsandboxed `Medium` child processes (`servo-constellation-0.9.0/sandboxing.rs:157-180`).
- Full Phase 13.2 preparation plan documented in [WINDOWS-SANDBOX-PREPARATION.md](WINDOWS-SANDBOX-PREPARATION.md).
- Positive controls active today: `HelixNavigationGate` blocks dangerous/local schemes, zero EOL OpenSSL 1.1.x DLLs, `#![forbid(unsafe_code)]` across `helix-servo-shell`.

## 12. Performance Comparison (`10` Tabs, Equivalent Metrics)

| Workload | Phase 13.1 `helix-servo` (`1P`, no GStreamer, SW GL) | Phase 13.0 Servo `1P` (with GStreamer) | Phase 13.0 Servo `-M` | Brave `159.1.101.67` (`16` procs, sandboxed, codecs) |
|---|---:|---:|---:|---:|
| `10× light` | **`346.55` / `211.05`** MB | `541.04` / `326.63` MB | `1,160.23` / `1,773.72` MB | `427.42` / `867.38` MB |
| `10× mixed` | **`354.10` / `221.22`** MB | `517.50` / `309.16` MB | `1,080.89` / `1,763.80` MB | `458.42` / `904.10` MB |
| `10× js_heavy` | **`401.02` / `297.82`** MB | `576.54` / `376.58` MB | `1,192.32` / `1,873.25` MB | `519.64` / `979.91` MB |
| `10× media_heavy` | **`350.14` / `209.61`** MB | `805.46` / `478.80` MB | `1,524.89` / `2,061.04` MB | `509.54` / `939.80` MB |

*(Confounding note: `helix-servo` `1P` lacks multi-process sandboxing and video codecs, so this does NOT claim apples-to-apples superiority over Brave yet; it DOES prove trimming `media-gstreamer` saved `~163–195 MB` Private Bytes on Servo `1P`.)*

## 13. Remaining Risks
1. **`G7`:** Unsandboxed Windows content processes (`-M`) / single-process (`1P`) blast radius.
2. **`G5`:** Multiprocess `-M` RAM overhead & single heavy SPAs (`475–685 MB`/tab).
3. **`G6`:** Disabled video/audio codecs (need Windows MediaFoundation or OpenSSL-3 GStreamer helper).
4. **CPU readback:** `SoftwareRenderingContext::read_to_image` is slower than hardware GPU composition for 60 fps scrolling/animations.
5. **Chrome UI font:** `chrome.rs` uses a built-in 5×7 ASCII bitmap font (Vietnamese diacritics such as `"Thẻ mới"` do not render crisply in the tab strip yet).
6. **Pre-existing dirty file:** `tools/phase13_bench.ps1` retains a 1-line UTF-8 BOM-only diff from before Phase 13.1 (left untouched).

## 14. Git Commits (`feature/phase-13.1-servo-shell-integration`)
- `0493701` — Milestone 13.1.0: `API-REVALIDATION.md`
- `3063cd7` — Milestone 13.1.1: `ARCHITECTURE.md`, `ADR-0042-SERVO-SHELL-INTEGRATION.md`, `ENGINEERING_DECISIONS.md`
- `a6c95c0` — Milestones 13.1.2–13.1.6: standalone `crates/helix-servo-shell`, `helix-browser` CLI delegation, root `Cargo.toml` exclude
- `5487586` — Milestone 13.1.8: `tests/lifecycle_stress.rs`, `STABILITY-REPORT.md`
- `92c01d1` — Milestone 13.1.9: `WINDOWS-SANDBOX-PREPARATION.md`
- `4aa8d85` — Milestone 13.1.7: `tools/phase13_1_bench.ps1`, `MEMORY-OBSERVABILITY-REPORT.md`
- *(plus Milestone 13.1.10 `COMPATIBILITY-SMOKE-TEST.md` and this final `PHASE-13.1-REPORT.md` commit)*

## 15. Recommended Next Phase — **Phase 13.2**
1. **Security (`G7`):** Wire `--content-process <token>` in `helix-servo/src/main.rs`, add minimal `ContentProcessSpawner` hook to `servo-constellation`, and launch Windows content processes inside `helix-sandbox` `AppContainer` + Job Object + `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` (`TokenIsAppContainer == true` verified).
2. **Memory (`G5`):** Re-benchmark `-M` without `media-gstreamer`, eliminate `about:blank` → HTTP double-process spawning, cap decoded image cache (`128 MB`), and add 3-state tab suspension.
3. **Media & GPU (`G6`):** Evaluate Windows MediaFoundation helper (zero OpenSSL 1.1.x) and optional hardware `WindowRenderingContext`/`OffscreenRenderingContext` composition with TrueType Chrome UI text (fixing Vietnamese glyphs).
4. **Quality fixes:** Fix `run_headless` screenshot wait-for-`FrameReady`, evaluate upstream Servo `IntersectionObserver` progress for GitHub compatibility, and plan release LTO binary-size measurement.
