# Phase 8 Browser Runtime Architecture

- **Date**: 2026-12-23
- **Branch**: `feature/phase-8-runtime`

## 1. Crate Dependency Graph

```text
helix-core
   ▲
   ├── helix-events ──► helix-dom ──► helix-style ──► helix-layout ──► helix-paint
   ├── helix-html ──────┘   │                                              ▲
   ├── helix-css ───────────┴──────────────────────────────────────────────┤
   ├── helix-network (url, rustls/ring, webpki-roots)                      │
   │        │                                                              │
   │        ▼                                                              │
   └── helix-runtime (orchestration, lifecycle, hit-test, scroll, UI) ─────┤
            │                                                              │
            │                         helix-gpu (wgpu 31, SurfaceManager) ─┘
            │                                  ▲
            └──────────► helix-window ─────────┘ (winit 0.30, softbuffer 0.4)
                              ▲
                        helix-browser (CLI: open, navigate, render, ...)
```

Strict boundary guarantees:
- `helix-network`: zero DOM, zero layout, zero GPU, zero windowing.
- `helix-runtime`: zero `wgpu`, zero `winit` — 100% headless-testable.
- `helix-gpu`: zero `winit`, zero DOM, zero networking — receives `SurfaceTarget<'static>` only through `GpuRenderer::new_with_surface`.
- `helix-paint`: remains backend-agnostic and keeps its independent CPU `SoftwareRasterizer`.

## 2. Threading & Wakeup Model

```text
┌──────────────────────────────┐        mpsc::Sender<FetchEvent>         ┌────────────────────────┐
│   UI / Event-Loop Thread     │ ◄────────────────────────────────────── │ Bounded Worker Pool    │
│  (winit ApplicationHandler)  │                                         │ (max_concurrent_reqs)  │
│  ControlFlow::Wait           │ ──► EventLoopProxy::send_event(Wake)    │                        │
│  - Window events             │                                         │ - TCP / rustls TLS     │
│  - BrowserRuntime::poll()    │ ──► work queue (max_pending_tasks) ───► │ - HTTP/1.1 read/parse  │
│  - FrameScheduler            │                                         │ - file:// sandbox read │
│  - GpuRenderer / softbuffer  │                                         │ - CancellationToken    │
└──────────────────────────────┘                                         └────────────────────────┘
```

- Zero blocking network I/O runs on the UI thread in interactive mode (`BrowserRuntime::navigate` enqueues tasks immediately).
- Worker threads exit cleanly when `ResourceLoader` drops.
- Bounded queue (`max_pending_tasks`) and bounded thread count (`max_concurrent_requests`) prevent unbounded thread or memory growth.

## 3. Document Lifecycle State Machine

```text
Created ──► Loading ──► Parsing ──► Styling ──► Layout ──► Painting ──► Presented
   │           │           │           │          │           │
   └───────────┴───────────┴───────────┴──────────┴───────────┴──► Failed(reason)
                                                               └──► Cancelled
```

All transitions are checked by `DocumentLifecycleState::can_transition_to`. Terminal states (`Failed`, `Cancelled`) reject further progress so stale tasks cannot resurrect a replaced session.

## 4. Browser Chrome vs. Web Content Isolation

- The root window is partitioned vertically into:
  - **Chrome Toolbar** (`0 .. chrome_height` in logical CSS px): Back, Forward, Reload/Stop, Address Bar (editable text + caret + focus), Go button, loading indicator. Driven exclusively by `BrowserChromeState`; website DOM/CSS can never access or mutate it.
  - **Web Content Viewport** (`chrome_height .. window_height`): rendered beneath a hard `PaintCommand::PushClip` covering strictly `[0, chrome_height, width, height - chrome_height]` and translated by `(0, chrome_height - document_scroll_y)` with DPI scale `Transform2D::scale(scale_factor, scale_factor)`.
- Shortcut routing checks Browser Chrome focus first: when the address bar is focused, typing and `Enter`/`Backspace`/`Arrow` keys edit the URL; otherwise keyboard events route to shortcuts (`Ctrl+L`, `Ctrl+R`, `F5`, `Alt+Left`, `Alt+Right`, `Escape`), page scrolling (`ArrowUp`/`Down`, `PageUp`/`PageDown`, `Home`/`End`, `Space`), and DOM event dispatch.

## 5. Defense-in-Depth Resource Limits

- `NetworkLimits`: response bytes (16 MiB), HTML doc bytes (8 MiB), CSS bytes (4 MiB), header bytes (64 KiB), header count (256), redirects (10), concurrent requests (4), pending tasks (64), connect timeout (10 s), read timeout (15 s), total timeout (30 s), resource count (64), in-flight memory budget (32 MiB).
- `RuntimeLimits`: embeds `ResourceLimits`, `CssLimits`, `LayoutLimits`, `PaintLimits`, `NetworkLimits`, plus `max_navigation_history` (100), `max_stylesheets_per_document` (32), `max_pending_ui_events` (512), `max_image_dimensions` (8192×8192).
- `GpuLimits` (Phase 7): enforced unchanged on all GPU textures, buffers, draw calls, layers, and readbacks.

## 6. Presentation & Recovery

- `WindowPresenter::Gpu` renders the root pass directly into `wgpu::SurfaceTexture` (using `surface_format`) and child opacity layers into pooled `Rgba8Unorm` offscreen textures, then calls `frame.present()` with **zero** CPU readback stall.
- `SurfaceManager` handles `Outdated` / `Lost` by reconfiguring the swapchain and returning `PresentStatus::ReconfiguredNeedsRedraw`; device-loss errors trigger `GpuRenderer::recover_device()` + surface reconfiguration.
- `WindowPresenter::Cpu` renders directly via `helix-paint::SoftwareRasterizer` into a `softbuffer::Surface` (`RGBA8` → `0x00RRGGBB`), completely independent of `wgpu`.
- Drop safety: in `HelixWindowApp`, `presenter` is declared **before** `window` so surfaces always drop before their backing `Arc<Window>`.
