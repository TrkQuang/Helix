# Phase 8 Runtime & Interactive Browser Analysis

- **Date**: 2026-12-23
- **Branch**: `feature/phase-8-runtime` (based on Phase 7 `171cd5d`)
- **Scope**: Windowing, Event Loop, GPU Surface Presentation, CPU Window Fallback, Document Lifecycle, Input/Hit-Testing, Scrolling, Viewport/DPI, Frame Scheduling, and Browser Chrome UI.

## 1. Existing Engine Baseline (Phases 1–7)

| Crate | Role | Phase 8 Integration |
|-------|------|---------------------|
| `helix-core` | Arena, interner, geometry, colors, `SecurityOrigin`, limits, diagnostics | Shared across all new crates; zero changes required |
| `helix-html` | WHATWG tokenizer & tree builder | Consumed by `helix-runtime` during `Parsing` state |
| `helix-events` | Capture/target/bubble event engine | Drives DOM event dispatch for pointer & keyboard inputs |
| `helix-dom` | Arena DOM + side-table event listeners | Owned per `DocumentSession`; queried for `<style>`, `<link>`, `<title>`, `<a href>` |
| `helix-css` | CSS Syntax Level 3 tokenizer/parser, Selectors 4 | Parses inline/embedded/external stylesheets |
| `helix-style` | Cascade Level 5, custom properties, `ElementStateProvider` | Computes styles with live `:hover` / `:active` / `:focus` / `:visited` |
| `helix-layout` | BoxTree, FragmentTree, BFC/IFC/Flex/Positioned, `LayoutInvalidator` | Drives geometry, viewport resize, and overflow bounds |
| `helix-paint` | `DisplayList`, stacking contexts, Parley/Swash shaping, CPU rasterizer | Extended with non-breaking `build_stacking_tree_with_scrolls` & `BeginLayer` transform fix |
| `helix-gpu` | `wgpu 31.0.1` adapter/device/resource pools/pipelines/atlas | Extended with `SurfaceManager` and direct swapchain presentation |
| `helix-browser` | CLI shell | Extended with `open [url]` and `navigate <url>` commands |

## 2. Standards & Technology Analysis

### 2.1 Windowing & Event Loop (`winit 0.30.13`)
- Uses `ApplicationHandler<WakeEvent>` with `EventLoop::with_user_event()`.
- Runs under `ControlFlow::Wait` by default so an idle window consumes near-zero CPU (no busy polling loop).
- Background network workers wake the UI event loop via `EventLoopProxy<WakeEvent>::send_event(WakeEvent::NetworkReady)`.
- Handles logical vs. physical pixel sizes via `ScaleFactorChanged`, minimize/restore (`0×0` inner size skips swapchain reconfiguration), resize, keyboard/text/modifier/mouse/wheel events, and close requests.

### 2.2 Presentation Backends (`wgpu 31.0.1` & `softbuffer 0.4.8`)
- `wgpu 31.0.1` implements `raw-window-handle 0.6` and accepts `Arc<winit::window::Window>` (`SurfaceTarget<'static>`) so `Surface<'static>` outlives local scopes cleanly.
- Format selection strongly prefers non-sRGB `Bgra8Unorm` / `Rgba8Unorm` because Helix WGSL shaders output sRGB-encoded values directly; selecting `*Srgb` would apply double gamma encoding.
- `SurfaceManager` handles `Outdated`, `Lost`, `Timeout`, `Occluded`, and `Validation` outcomes explicitly, and coordinates with `GpuContext::recover()`.
- Pure-CPU fallback uses `softbuffer 0.4.8` (supports `raw-window-handle 0.6`) fed by `helix-paint::SoftwareRasterizer`, requiring zero `wgpu` initialization.
- Policy enforcement:
  - `--backend gpu`: strict hardware/WebGPU presentation; returns an error instead of silently falling back.
  - `--backend auto`: prefers GPU presentation and falls back to CPU `softbuffer` with an explicit diagnostic reason.
  - `--backend cpu`: always uses `SoftwareRasterizer` + `softbuffer`.

### 2.3 Viewport, DPI & Coordinate Spaces
Four explicit coordinate spaces prevent DPI bugs:
1. **Window physical pixels**: raw `winit` pointer/window dimensions (`PhysicalSize<u32>`, `PhysicalPosition<f64>`).
2. **Window logical CSS pixels**: `physical / scale_factor`.
3. **Web content viewport pixels**: logical pixels offset below the isolated Browser Chrome toolbar (`y - chrome_height`).
4. **Document CSS pixels**: content viewport pixels offset by `document_scroll` (plus ancestor container scroll offsets for nested `overflow: scroll|auto`).

### 2.4 Hit Testing & Zero-Relayout Scrolling
- Hit testing walks `build_stacking_tree_with_scrolls` in **reverse** CSS 2.2 Appendix E paint order (top-most stacking context & painted fragment first), enforcing enclosing rectangular and rounded clips (`rounded_rect_sdf`) and skipping `visibility: hidden`.
- Scrolling updates `document_scroll` / `container_scrolls` offsets clamped to `scrollable_overflow` bounds and emits `FrameUpdateKind::PaintOnly`, rebuilding only the `DisplayList` without re-running style computation or layout.
- Root-level transforms for `DisplayList` rendering compose inside `BeginLayer` so opacity layers placed inside scrolled or DPI-scaled containers preserve exact alignment.

### 2.5 Frame Scheduling
- `FrameScheduler` tracks the highest pending dirty level:
  `None < CompositeOnly < PaintOnly < LayoutAndPaint < FullStyleAndLayout`.
- Multiple invalidations within one event burst coalesce into a single redraw request.
- Idle frames return `FrameUpdateKind::None` and perform zero layout, paint, or GPU submission work.

## 3. Feature Scope Classification

| Category | Features |
|----------|----------|
| **Implemented in Phase 8** | Interactive `winit` window (`ControlFlow::Wait`), `wgpu 31` direct surface presentation, `softbuffer` CPU fallback, non-blocking bounded HTTP/1.1 + TLS 1.2/1.3 (`rustls` + `ring` + `webpki-roots`), `about:blank` & sandboxed `file://`, redirects, `<link rel="stylesheet">`, document lifecycle state machine, stale-navigation cancellation, session history (`Back`/`Forward`/`Reload`), pointer/keyboard/wheel input, paint-order hit testing, `<a href>` click navigation, zero-relayout scrolling (document & nested overflow), DPI scaling, `FrameScheduler`, isolated Browser Chrome UI (address bar, Go, Back, Forward, Reload/Stop, loading indicator, error page), `NetworkLimits` & `RuntimeLimits`. |
| **Needs JavaScript Engine (Phase 9+)** | `<script>` execution, `window.fetch` / `XMLHttpRequest`, JS event handlers (`onclick`, `addEventListener` from script), dynamic DOM mutations, `history.pushState` / `popstate`, `requestAnimationFrame`, single-page apps. |
| **Needs Further Spec Work** | HTTP/2 & HTTP/3, cookies & persistent storage, Content-Encoding (`gzip`/`br`), `@import` / `@font-face` / `@media` evaluation, image decoding & `<img>` rendering, form controls & submission, text selection/clipboard, same-document `#fragment` scrolling, smooth/momentum scrolling, full WHATWG Fetch CORS & MIME sniffing, full Same-Origin Policy process isolation. |
| **Deferred to Later Phases** | Multi-tab UI, bookmarks/history persistence, extensions, DevTools protocol, sandboxing / multi-process renderer isolation, accessibility tree, audio/video media. |
