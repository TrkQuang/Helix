# Helix Engine — Phase 8 Final Report
## Interactive Browser Runtime & Navigation

- **Date**: 2026-12-23
- **Branch**: `feature/phase-8-runtime` (branched from `feature/phase-7-gpu` at `171cd5d`)
- **Toolchain**: `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu`), WinLibs GCC 16.2.0, `.cargo/config.toml` `jobs = 2`
- **Unsafe Code Policy**: `#![forbid(unsafe_code)]` enforced across **every** workspace crate (including all 3 new crates)
- **External Browser Engines**: **Zero** (no Chromium, Blink, CEF, WebKit, Gecko, Servo, or WebView)

---

## 1. Visual Verification — Live Browser Window

Screenshot captured from a real `winit 0.30.13` OS window (`1536×1050` physical, `scale_factor=1.50`) rendering `examples/phase8_showcase/` over local HTTP via `AMD Radeon(TM) Graphics` (`Bgra8Unorm` non-sRGB swapchain):

![Helix Engine Phase 8 Browser Window](helix_phase8_browser_window.png)

- Isolated Browser Chrome toolbar (`<`, `>`, `R`, address bar displaying `http://127.0.0.1:53503/`, `Go`) fenced strictly above Web Content.
- Hero card, 3-column Flexbox metric grid with colored top borders, Parley/Swash Unicode typography (`HTML → GPU`), translucent `opacity: 0.72` compositing layer (zero dark fringes or double-gamma washout), and clipped nested `overflow: auto` container.

---

## 2. Architecture & Crate Decomposition

Three new `#![forbid(unsafe_code)]` crates were added (ADR-0024):

| Crate | Purpose | Direct External Deps |
|-------|---------|----------------------|
| `crates/helix-network` | WHATWG URL wrapper, `FileAccessPolicy`/`SchemePolicy`, MIME parser, pure-`std` HTTP/1.1 client, `rustls` TLS 1.2/1.3, bounded worker-pool `ResourceLoader` | `url 2.5.9`, `rustls 0.23.49` (`ring`, `std`, `tls12`), `rustls-pki-types 1.16.0`, `webpki-roots 1.0.12` (dev: `rcgen 0.14.12`) |
| `crates/helix-runtime` | `DocumentSession` lifecycle machine, `SessionHistory`, `<link rel="stylesheet">` discovery, DPI `BrowserViewport`, reverse paint-order hit testing, zero-relayout scrolling, `FrameScheduler`, isolated Browser Chrome UI, `BrowserRuntime` (zero `wgpu`, zero `winit`) | *(none — local Helix crates only)* |
| `crates/helix-window` | `winit 0.30.13` `ApplicationHandler<WakeEvent>` with `ControlFlow::Wait`, `WindowPresenter` (`wgpu 31` `SurfaceManager` + pure-CPU `softbuffer 0.4.8` fallback), `input_map` | `winit 0.30.13`, `softbuffer 0.4.8` |

Extensions to existing crates:
- `crates/helix-paint`: added backwards-compatible `build_stacking_tree_with_scrolls` (generic `<S: BuildHasher>`), `DisplayListBuilder::with_scroll_offsets`, and fixed `BeginLayer` parent transform composition (`translate(-ox, -oy).then(prev_parent_tx)`).
- `crates/helix-gpu`: added `GpuContext::from_instance_for_surface`, `recover_for_surface`, `SurfaceManager` (`0×0` minimize guard, non-sRGB `Bgra8Unorm`/`Rgba8Unorm` preference, `SurfaceStats`, `PresentStatus`), `GpuRenderer::new_with_surface`, `recover_device_for_surface`, and direct swapchain `present_display_list` (using `wgpu 31`'s `queue.present(surface_tex)`, zero readback stall).
- `crates/helix-browser`: added `open` and `navigate` CLI commands, updated `info`/`version`/`help`, expanded `self-check` from 14/14 to **17/17 checks**.

---

## 3. Windowing, Event Loop & Presentation

- **`winit 0.30.13` (`ControlFlow::Wait`)**: no busy polling loop; background network workers wake the UI thread via `EventLoopProxy<WakeEvent>::send_event(WakeEvent::NetworkReady)`.
- **Drop safety**: `HelixWindowApp` declares `presenter` **before** `window` so GPU/softbuffer surfaces always drop before `Arc<Window>`.
- **Minimize / Resize / DPI**: `0×0` sizes skip swapchain reconfiguration; `ScaleFactorChanged` updates `BrowserViewport` and triggers `LayoutAndPaint`.
- **Backend policy**:
  - `--backend gpu`: strict `wgpu` presentation (errors on failure; never silently falls back).
  - `--backend auto`: prefers GPU swapchain presentation; falls back to `softbuffer` CPU with recorded `fallback_reason`.
  - `--backend cpu`: pure `SoftwareRasterizer` → `softbuffer` (zero `wgpu` initialization).

---

## 4. Navigation, Networking, Input, Scroll & Chrome UI

- **Lifecycle state machine**: `Created → Loading → Parsing → Styling → Layout → Painting → Presented` (plus terminal `Failed`/`Cancelled`) with validated transitions.
- **Stale navigation immunity**: every navigation allocates a unique `NavigationId` and `CancellationSource`. Superseded navigations are cancelled and late `FetchEvent`s are discarded.
- **HTTP/1.1 & TLS**: `GET`/`HEAD`, `Content-Length`, `Transfer-Encoding: chunked` (overflow-safe), EOF-delimited bodies, bounded redirects (`301/302/303/307/308`), timeouts, cooperative cancellation, mandatory `rustls` + `webpki-roots` certificate & hostname verification.
- **Session history**: bounded `Back` / `Forward` / `Reload` with saved scroll positions and titles.
- **Input & hit testing**: physical ↔ logical ↔ content viewport ↔ document mapping; reverse CSS 2.2 Appendix E paint-order hit testing enforcing rectangular & rounded clips (`rounded_rect_sdf`), skipping `visibility: hidden`, resolving `<a href>` links and nearest scrollable ancestors; DOM events dispatched via `helix-events`.
- **Scrolling**: root document scroll uses `FrameUpdateKind::CompositeOnly` (**0 relayout, 0 restyle, 0 DisplayList rebuild**); nested container scroll uses `FrameUpdateKind::PaintOnly` (**0 relayout, 0 restyle**).
- **Browser Chrome UI**: independent `BrowserChromeState` (Back, Forward, Reload/Stop, editable address bar with caret/focus, Go, loading progress bar, HTML-escaped error pages), fenced strictly above Web Content.

---

## 5. Security Model & Resource Limits

- `FileAccessPolicy::Disabled` by default; explicit opt-in via `--allow-file-root <dir>` enforces canonicalization + `starts_with` path-traversal rejection.
- Remote `http(s)` documents are forbidden from redirecting to or loading `<link rel="stylesheet">` from `file://` or unsafe schemes (`javascript:`, `data:`, etc.).
- Default `NetworkLimits`: `max_response_bytes = 16 MiB`, `max_document_bytes = 8 MiB`, `max_css_bytes = 4 MiB`, `max_header_bytes = 64 KiB`, `max_headers = 256`, `max_redirects = 10`, `max_concurrent_requests = 4`, `max_pending_tasks = 64`, `max_resources_per_document = 64`, `max_memory_budget_bytes = 32 MiB`, connect `10 s`, read `15 s`, total `30 s`.
- Default `RuntimeLimits`: aggregates DOM/CSS/Layout/Paint/Network limits plus `max_navigation_history = 100`, `max_stylesheets_per_document = 32`, `max_pending_ui_events = 512`, `max_image_dimensions = 8192×8192`.

---

## 6. Release Benchmarks (Measured, Real Hardware)

Host: Windows, `rustc 1.100.1`, `AMD Radeon(TM) Graphics` (DX12), `examples/phase8_showcase/` (`html=2,797 B`, `css=2,688 B`, `total=5,485 B`).

### `runtime_bench` (`cargo run --release -p helix-runtime --example runtime_bench`)
| Metric | Value |
|--------|------:|
| Cold local HTTP load + parse + style + layout + paint | **40.81 ms** |
| CPU composite raster (`1024×700`, `2,144,834` raster ops) | **118.00 ms** |
| Root document scroll (`CompositeOnly`, 50 iters, clamped) | **0.000 ms** (`relayouts=0`, `restyles=0`) |
| Viewport resize (`LayoutAndPaint`, 20 iters) | **5.82 ms** avg |
| Full restyle + layout + paint (10 iters) | **5.09 ms** avg |
| Idle frame skip | `true` (`idle_skips=51`) |
| Memory footprint (`DisplayList` / Box / Frag arenas) | `78,140 B` / `23,360 B` / `83,056 B` (`73` boxes, `358` frags) |

### `window_bench` (`cargo run --release -p helix-window --example window_bench`)
| Metric | GPU (`Bgra8Unorm`, `AMD Radeon`) | CPU (`softbuffer`) |
|--------|---------------------------------:|-------------------:|
| Window + presenter init | `2,083.18 ms` | `0.77 ms` |
| First presented frame (`1536×1050`, `1.5×` DPI) | `479.04 ms` | `131.68 ms` |
| Steady-state present (avg, **zero readback**) | **18.16 ms** (20 iters) | `131.14 ms` (5 iters) |
| Resize + present (`1536×1050 → 1280×800`) | **53.62 ms** | — |
| Scroll + present (`relayouts=0`) | **18.28 ms** | — |
| Idle frames over 500 ms (`ControlFlow::Wait`) | **0** | — |

### CLI `open` Smoke Tests (`file://` with `--allow-file-root`)
- `--backend gpu`: `AMD Radeon(TM) Graphics`, `Bgra8Unorm`, `frames=2`, `init_ms=1,868.46`, `first_frame_ms=2,785.76 ms`.
- `--backend cpu`: `softbuffer`, `frames=3`, `init_ms=226.68`, `first_frame_ms=301.24 ms`.

### Live Public HTTPS Smoke Test
- `helix navigate https://example.com --backend auto`: **HTTP 200 OK**, `title='Example Domain'`, `error_page=false`, GPU-rendered `800×600`.
- Visual inspection caught that dark slate `clear_color` obscured `example.com`'s default black text (when no `background-color` is specified); fixed to `Color::WHITE` per CSS canvas defaults.

---

## 7. Final Quality Gates (Clean `feature/phase-8-runtime`)

- `cargo fmt --all -- --check` — **EXIT 0**
- `cargo clippy --workspace --all-targets -- -D warnings` — **EXIT 0** (0 warnings across all 13 crates)
- `cargo test --workspace` — **EXIT 0** (**257 passed, 0 failed, 0 ignored**; zero regressions across Phases 1–7, +38 new Phase 8 tests)

## 8. Known Limitations

- No JavaScript runtime (`<script>`, dynamic DOM, `window.fetch`, SPAs → Phase 9+).
- HTTP/1.1 `Connection: close` only (no HTTP/2, HTTP/3, keep-alive pooling, gzip/br decompression, cookies, HTTP cache).
- No image decoding (`<img>`), `@font-face`, `@import`, `@media`/`@supports` evaluation.
- Same-document `#fragment` anchor scrolling and `hashchange` are not yet implemented.
- Single-tab minimalist Chrome UI (no tabs, bookmarks, selection, clipboard).
- No full Same-Origin Policy or multi-process renderer sandbox yet (Phase 11+).

---

## 8. Documentation & Git Commits

Supporting docs:
- [runtime-analysis.md](../research/runtime-analysis.md)
- [navigation-analysis.md](../research/navigation-analysis.md)
- [runtime-architecture.md](../architecture/runtime-architecture.md)
- [runtime-conformance.md](../testing/runtime-conformance.md)
- `ENGINEERING_DECISIONS.md` (ADR-0024–ADR-0028)

Commits on `feature/phase-8-runtime`:
- `79a0a40` — `docs,feat(helix-paint,helix-gpu): add Phase 8.0 docs/ADRs, scroll stacking helper, and BeginLayer transform fix`
- `2fa8423` — `feat(helix-network): implement URL, security policies, HTTP/1.1 + rustls TLS, and bounded ResourceLoader (Phase 8.4-8.5, 8.10)`
- `1841bed` — `feat(helix-gpu): add SurfaceManager and direct swapchain window presentation (Phase 8.2)`
- `708ce7e` — `feat(helix-runtime): implement lifecycle, history, hit testing, scrolling, scheduler, and isolated Chrome UI (Phase 8.3-8.10)`
- `902a64e` — `feat(helix-window,helix-browser): add winit event loop, GPU/softbuffer presentation, and open/navigate CLI (Phase 8.1-8.2, 8.9)`
- Milestone 5 (current commit) — benchmarks, screenshot, conformance report, `PHASE-8-REPORT.md`, canvas white clear fix, and workspace doc updates.
