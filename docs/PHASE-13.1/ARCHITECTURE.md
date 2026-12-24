# Helix Browser — Phase 13.1 Architecture: `helix-servo-shell`

- **Date:** `2026-12-24`
- **Status:** Accepted (Phase 13.1 Design Baseline)
- **Companion ADR:** [ADR-0042-SERVO-SHELL-INTEGRATION.md](ADR-0042-SERVO-SHELL-INTEGRATION.md)
- **API Verification:** [API-REVALIDATION.md](API-REVALIDATION.md)

---

## 1. Crate Boundary & Dual-Toolchain Strategy

`crates/helix-servo-shell` is the **sole** crate in the Helix workspace permitted to depend on `servo = "=0.9.0"`. Zero Servo, Surfman, SpiderMonkey, or WebRender types are re-exported or leaked into any other Helix crate.

```text
Helix Application (helix-browser)
  ├── CLI (`helix open --engine servo|legacy`, `--tab`, `--headless`, `--metrics-json`)
  ├── Legacy Engine Path (helix-window + helix-runtime + Phases 1–11, preserved intact)
  └── Servo Shell Path (helix-servo-shell, `#![forbid(unsafe_code)]`)
        ├── Public Helix-Owned API (`types.rs`):
        │     ServoTabId, ServoShellConfig, ServoNavigationRequest,
        │     NavigationDecision, ServoNavigationState, ServoTab,
        │     ServoTabEvent, ServoShellError, TabLoadStatus, ShellRunReport
        ├── Security Gate (`security.rs`):
        │     HelixNavigationGate -> wraps `helix_security` / `helix_network::SchemePolicy`
        ├── Multi-Tab Registry (`tabs.rs`):
        │     TabRegistry (ordered tabs, active tab, independent history mirror,
        │                  destroyed-tab tombstone set against stale events)
        ├── Input & Event Router (`input.rs`):
        │     FocusTarget (BrowserChrome | WebContent), keyboard shortcuts,
        │     strict UI-vs-web-content routing & coordinate translation
        ├── Resource Observability (`metrics.rs`):
        │     ShellMetricsSnapshot + `helix_sandbox::query_current_process_memory()`
        ├── Servo Engine Backend (`engine.rs`, #[cfg(feature = "servo-engine")]):
        │     SharedRenderingSurface (1 Rc<SoftwareRenderingContext>),
        │     HelixEventLoopWaker, HelixWebViewDelegate, ServoEngineBackend
        └── Window & Headless Runners (`window.rs`):
              run_servo_browser_window()  (1 winit window + Helix Chrome UI + softbuffer)
              run_servo_headless()        (no display, multi-tab & lifecycle stress harness)
```

### Dual-Toolchain & Isolated Sub-Workspace Strategy
- **Empirical Dependency Finding:** `servo = "=0.9.0"` (`mozjs_sys v153.8.0-0` → `icu_capi = "=2.1.2"`) pins **`icu_normalizer ~2.1.1`** (plus `icu_collections 2.1.1`, `icu_properties 2.1.2`, `icu_segmenter 2.1.2`), whereas the root workspace's `helix-paint` (`parley = "0.14"`) requires **`icu_normalizer ^2.4.0`**. Because Cargo unifies `2.x.y` versions across an entire workspace even for optional features, `crates/helix-servo-shell` is configured as a **standalone Cargo sub-workspace** (`[workspace]` inside `crates/helix-servo-shell/Cargo.toml`, `exclude = ["crates/helix-servo-shell"]` in root `Cargo.toml`).
- **Benefits:**
  1. Zero changes to `helix-paint` or any of the 19 original Helix crates, and zero root `Cargo.lock` churn.
  2. Zero legacy HTML/DOM/CSS/Layout/Paint/JS crates linked into `helix-servo.exe` (only `helix-core`, `helix-network`, `helix-security`, `helix-sandbox` + self-contained dark modern `chrome.rs` + `png`).
  3. Root GNU workspace (`stable-x86_64-pc-windows-gnu`) stays 100% green (`cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `helix self-check 28/28`).
  4. `helix-servo-shell` compiles and tests its pure Rust logic on GNU *and* builds `helix-servo.exe` powered by real `servo = "=0.9.0"` on `1.99.1-x86_64-pc-windows-msvc --features servo-engine --target x86_64-pc-windows-msvc`.
  5. `helix open --engine servo` in `crates/helix-browser` seamlessly delegates to sibling/built `helix-servo.exe`, while `--engine legacy` retains the original custom engine path intact.

## 2. Public Helix-Owned Interfaces

| Type | Responsibility |
|---|---|
| `ServoTabId(u64)` | Monotonic unique tab handle; never reused after close |
| `ServoShellConfig` | Window size, DPI scale, initial tab URLs, headless flag, auto-close timeout, screenshot path, metrics JSON path, `enable_multiprocess`, `SchemePolicy` |
| `ServoNavigationRequest` | Proposed URL, tab ID, user-initiated flag, redirect flag |
| `NavigationDecision` | `Allow` or `Deny(String)` produced by `HelixNavigationGate` |
| `TabLoadStatus` | `Idle`, `Started`, `HeadParsed`, `Complete`, `Failed(String)` |
| `ServoNavigationState` | Current URL, title, load status, `can_go_back`, `can_go_forward`, history entries & index, last error, `is_internal_page` |
| `ServoTab` | Tab metadata: ID, navigation state, focus/visibility, creation time, first-render latency, crash count, destroyed flag |
| `ServoTabEvent` | Normalized engine-to-shell events (`UrlChanged`, `TitleChanged`, `LoadStatusChanged`, `HistoryChanged`, `FrameReady`, `NavigationDenied`, `NewTabRequested`, `Closed`, `Crashed`, `ConsoleMessage`, `DownloadUnsupported`) |
| `ServoShellError` | Typed error enum (invalid URL, policy denied, engine unavailable, window/surface error, timeout, tab not found) |
| `ShellMetricsSnapshot` | Private Bytes, Working Set, peak Working Set, GPU memory (`Option<u64>` with reason), `webview_count`, `tab_count`, `content_process_count`, `rendering_context_count`, `image_cache_bytes: Option<u64>`, `first_render_ms`, `frames_presented`, `tabs_created`, `tabs_closed` |
| `ShellRunReport` | Final snapshot of tabs (titles, URLs, statuses), metrics, console lines, frame count, screenshot path, exit status |

## 3. Single-Window Compositing & Shared `RenderingContext`

### Chosen Design: Shared `SoftwareRenderingContext` + Helix Chrome UI in One `softbuffer` Window
1. Helix creates **one** frameless `winit 0.30` window owned exclusively by Helix.
2. Helix owns `BrowserChromeState` (tab strip, back/forward/reload/stop, omnibox, bookmarks bar, shields/menu/settings overlays, docked sidebar, and internal `helix://newtab` / error pages).
3. Top region `[0, chrome_phys_h)` is rendered by `helix_runtime::build_chrome_display_list` + `helix_paint::SoftwareRasterizer`.
4. Content region `[chrome_phys_h, window_height)` is backed by **exactly ONE `Rc<servo::SoftwareRenderingContext>`** shared across ALL `WebView` tabs (`rendering_context_count == 1`).
5. On tab switch:
   - Old active `WebView` calls `hide()` and `set_focused(false)`.
   - New active `WebView` calls `show()`, `resize(content_size)`, and `set_focused(focus == WebContent)`.
   - On paint, active `WebView` calls `paint()`, reads top-down RGBA8 via `RenderingContext::read_to_image(rect)`, and blits directly into Helix's single `PixelBuffer` below `chrome_phys_h` (avoiding any overlapping sidebar rect), then presents via `softbuffer`.
6. **Why NOT `WindowRenderingContext` in Phase 13.1:**
   - `WindowRenderingContext` claims exclusive `HWND` OpenGL/ANGLE swapchain ownership, which collides with `softbuffer` or `wgpu` on the same `HWND`.
   - Sharing a single `WindowRenderingContext` with Helix Chrome UI requires re-implementing Helix's Chrome UI renderer in raw OpenGL/WebRender textures and resolving `declare_surfman!()`'s `unsafe` static exports — deferred to Phase 13.2/13.3 GPU acceleration once G5/G7 are prioritized.
   - `SoftwareRenderingContext` guarantees zero `HWND` collision, zero `unsafe`, zero ANGLE/GStreamer DLLs, and deterministic RGBA readback for both interactive display and headless screenshots.

## 4. Navigation, Security Policy & Stop Semantics

- Every top-level navigation and delegate `request_navigation` passes through `HelixNavigationGate` (`helix_network::SchemePolicy::browser_default()`):
  - Allows `http:`, `https:`, `about:blank`, and Helix internal `helix://newtab`.
  - Blocks `javascript:`, `vbscript:`, `file:` (unless explicitly enabled), and malformed/unknown schemes.
- **Honest `Stop` implementation:** `servo 0.9.0` lacks `WebView::stop()`. Calling `stop(tab_id)` sets a per-tab `stop_requested` flag; `WebViewDelegate::load_web_resource` cancels subsequent resource requests for that tab via `load.intercept(WebResourceResponse::new(url)).cancel()` and emits `TabLoadStatus::Idle`. Documented as best-effort cancellation.

## 5. Event & Focus Separation Invariants

1. Coordinates in `[0, chrome_phys_h)`, inside an active overlay popover, or inside the docked right sidebar route **strictly** to Helix Chrome UI (`FocusTarget::BrowserChrome`) and never leak to Servo.
2. Browser shortcuts (`Ctrl+T`, `Ctrl+W`, `Ctrl+Tab`, `Ctrl+Shift+Tab`, `Ctrl+1..9`, `Ctrl+L`, `Alt+D`, `Alt+Left`, `Alt+Right`, `F5`, `Ctrl+R`, `Escape`) are intercepted by Helix before reaching web content.
3. Typing while the omnibox is focused never dispatches `KeyboardEvent` to Servo.
4. Clicking inside the web content viewport switches focus to `FocusTarget::WebContent`, unfocuses the omnibox, translates coordinates by `(x, y - chrome_phys_h)`, and forwards the event to the active `WebView`.
5. Switching tabs preserves focus cleanly and clears stale hover/cursor state on the deactivated tab.

## 6. Resource Lifecycle & Deterministic Shutdown

- Every `WebView` is tracked in `ServoEngineBackend` by `ServoTabId`.
- Closing a tab immediately records its ID in `destroyed_tabs` (tombstone set), removes the `WebView` handle (dropping Servo's `Rc<RefCell<WebViewInner>>`), and suppresses any in-flight delegate callbacks for that tab.
- `shutdown()` explicitly clears and drops **all** `WebView` handles, calls `spin_event_loop()` once to drain pending closes, drops the `Servo` instance, and finally drops the shared `SoftwareRenderingContext`.
- Unsafe code: **0 lines** (`#![forbid(unsafe_code)]`).
