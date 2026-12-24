# Helix Browser — Phase 13.1 Milestone 13.1.0: Repository & Servo `0.9.0` API Revalidation

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-13.1-servo-shell-integration` (branched from verified Phase 13.0-R1 commit `74bcd8e2b9cb024306be899dda763734b2b5350a`)
- **Pinned Engine Crate:** `servo = "=0.9.0"` (source verified directly from Cargo registry cache at `%USERPROFILE%\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\servo-0.9.0`)

---

## 1. Repository & Git Ancestry Verification

| Item | Verified Value |
|---|---|
| Starting commit (`HEAD` before branch) | `74bcd8e2b9cb024306be899dda763734b2b5350a` (`docs(phase-13.0-r1): add MSVC validation, glslopt investigation, dependency reduction, and CONDITIONAL GO report (Milestones R1.3-R1.8)`) |
| Ancestry chain | `0fbe421` (Phase 11) → `935f87b` (Phase 12 / ADR-0041) → `4f47586` (Phase 13.0) → `74bcd8e` (Phase 13.0-R1) |
| New branch | `feature/phase-13.1-servo-shell-integration` |
| Working tree note | Pre-existing 1-line UTF-8 BOM-only diff in `tools/phase13_bench.ps1` (untouched, excluded from Phase 13.1 commits) |
| Workspace crate count (baseline) | 19 crates (`helix-core`, `helix-html`, `helix-events`, `helix-dom`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`, `helix-gpu`, `helix-network`, `helix-security`, `helix-ipc`, `helix-sandbox`, `helix-js`, `helix-js-bindings`, `helix-js-runtime`, `helix-runtime`, `helix-window`, `helix-browser`) |
| Root workspace lints | `unsafe_code = "forbid"`, `missing_docs = "warn"`, `clippy::all = "warn"`, `clippy::pedantic = "warn"` |

## 2. Prior Verified Baseline (Phase 13.0-R1)

From `docs/PHASE-13.0-R1/PHASE-13.0-R1-REPORT.md` and `docs/PHASE-13.0-R1/MSVC-VALIDATION-REPORT.md`:

- **MSVC Toolchain:** VS 2022 Build Tools `17.14.38010.16` (MSVC `14.44.35207` / `cl.exe 19.44.35230`, `link.exe 14.44.35230.0`, C++ ATL `atlbase.h`), Windows 11 SDK `10.0.22621.0`, LLVM `23.1.7` (`clang.exe`, `clang-cl.exe`, `libclang.dll`, `lld-link.exe`), Rust `1.99.1-x86_64-pc-windows-msvc`.
- **Default GNU Host Preserved:** `stable-x86_64-pc-windows-gnu` (`rustc 1.100.1`).
- **POC Source Verified:** `scratch\phase13.0-r1-msvc\poc-servo-msvc\src\main.rs` (`80` lines) uses:
  - `rustls::crypto::aws_lc_rs::default_provider().install_default()`
  - `SoftwareRenderingContext::new(PhysicalSize::new(800, 600))`
  - `ServoBuilder::default().build()`
  - `WebViewBuilder::new(&servo, rc.clone()).url(parsed).delegate(delegate.clone()).build()`
  - `servo.spin_event_loop()` loop waiting for `WebViewDelegate::notify_load_status_changed(..., LoadStatus::Complete)`
  - `webview.paint(); rc.present();`
  - Direct DLL imports verified: `30` OS/CRT DLLs, `0` sidecar DLLs, `0` GStreamer, `0` FFmpeg, `0` OpenSSL 1.1.x EOL.
- **Verified Feature Set (zero GStreamer / zero OpenSSL 1.1.x):**
  `servo = { version = "=0.9.0", default-features = false, features = ["aws-lc-rs", "bundled", "js_jit", "harfrust"] }`
  *(Note: `default` features in `servo 0.9.0` also include `clipboard`, `default_tooling` (`devtools`), and `multiprocess`. We explicitly control `multiprocess` only when needed and keep `media-gstreamer` off.)*

## 3. Exact Servo `0.9.0` Public API Inventory (Source-Verified)

### 3.1 `servo::ServoBuilder` & `servo::Servo` (`servo-0.9.0/servo.rs`)
- `Servo(Rc<ServoInner>)` — **`!Send` / `!Sync`**, main-thread affine.
- `ServoBuilder`: `opts(Opts)`, `preferences(Preferences)`, `event_loop_waker(Box<dyn EventLoopWaker>)`, `protocol_registry(ProtocolRegistry)`, `build() -> Servo`.
- `Servo`: `delegate()`, `set_delegate(Rc<dyn ServoDelegate>)`, `spin_event_loop()`, `setup_logging()`, `create_memory_report(GenericCallback<MemoryReportResult>)`, `set_preference(&str, PrefValue)`, `network_manager()`, `site_data_manager()`, `#[cfg(feature = "multiprocess")] run_content_process(String)`.

### 3.2 `servo::WebViewBuilder` & `servo::WebView` (`servo-0.9.0/webview.rs`)
- `WebViewBuilder::new(&Servo, Rc<dyn RenderingContext>)` with `.delegate(Rc<dyn WebViewDelegate>)`, `.url(Url)`, `.hidpi_scale_factor(...)`, `.user_content_manager(...)`, `.clipboard_delegate(...)`, `.gamepad_delegate(...)`, `.geolocation_delegate(...)`, `.build() -> WebView`.
- `WebView` methods verified in source:
  - Identity / state: `id() -> WebViewId`, `rendering_context() -> Rc<dyn RenderingContext>`, `load_status() -> LoadStatus`, `url() -> Option<Url>`, `status_text() -> Option<String>`, `page_title() -> Option<String>`, `favicon()`, `focused() -> bool`, `cursor() -> Cursor`, `animating() -> bool`, `size() -> DeviceSize`.
  - Visibility / viewport: `show()`, `hide()`, `resize(PhysicalSize<u32>)`, `set_hidpi_scale_factor(...)`, `set_focused(bool)`, `notify_theme_change(Theme)`, `set_page_zoom(f32)`, `page_zoom() -> f32`.
  - Navigation: `load(Url)`, `load_request(UrlRequest)`, `reload()`, `can_go_back() -> bool`, `go_back(usize) -> TraversalId`, `can_go_forward() -> bool`, `go_forward(usize) -> TraversalId`, `clear_session_history()`.
  - Input & rendering: `notify_scroll_event(Scroll, WebViewPoint)`, `notify_input_event(InputEvent) -> InputEventId`, `paint()`, `evaluate_javascript(script, callback)`, `take_screenshot(Option<WebViewRect>, callback)`.
- **Verified Gap — NO `WebView::stop()` method:** `servo 0.9.0` does **not** expose `stop()` on `WebView`. Best-effort cancellation in Phase 13.1 must track a per-tab `stop_requested` flag and cancel pending HTTP loads in `WebViewDelegate::load_web_resource` via `load.intercept(WebResourceResponse::new(url)).cancel()`.

### 3.3 `servo::WebViewDelegate` (`servo-0.9.0/webview_delegate.rs`)
Verified callbacks:
- `notify_url_changed(&self, WebView, Url)` *(checked in delegate trait)*
- `notify_page_title_changed(&self, WebView, Option<String>)`
- `notify_load_status_changed(&self, WebView, LoadStatus)`
- `notify_history_changed(&self, WebView, Vec<Url>, usize)`
- `notify_traversal_complete(&self, WebView, TraversalId)`
- `notify_cursor_changed(&self, WebView, Cursor)`
- `notify_new_frame_ready(&self, WebView)`
- `notify_closed(&self, WebView)`
- `notify_crashed(&self, WebView, String, Option<String>)`
- `notify_input_event_handled(&self, WebView, InputEventId, InputEventResult)`
- `request_navigation(&self, WebView, NavigationRequest)` — `NavigationRequest::allow(self)` / `deny(self)`
- `request_create_new(&self, WebView, CreateNewWebViewRequest)` — note: caller must retain the returned `WebView` or it drops immediately
- `load_web_resource(&self, WebView, WebResourceLoad)` — `intercept(WebResourceResponse) -> InterceptedWebResourceLoad` (`send_body_data`, `finish`, `cancel`)
- `show_console_message(&self, WebView, ConsoleLogLevel, String)`

### 3.4 `RenderingContext` Implementations (`servo-paint-api-0.9.0/rendering_context.rs`)
- **`RenderingContext` trait:** `prepare_for_rendering()`, `read_to_image(DeviceIntRect) -> Option<RgbaImage>`, `size() -> PhysicalSize<u32>`, `resize(PhysicalSize<u32>)`, `present()`, `make_current() -> Result<(), Error>`, `gleam_gl_api()`, `glow_gl_api()`, `create_texture(...)`, `destroy_texture(...)`, `connection()`, `refresh_driver()`, `adapter()`.
- **`SoftwareRenderingContext`:** Uses `surfman` software adapter + `SwapChain`. Renders offscreen (no `HWND` ownership!) and supports `read_to_image(DeviceIntRect) -> Option<RgbaImage>` (with automatic Y-flip to top-down RGBA8). Multiple `WebView`s can share a single `Rc<SoftwareRenderingContext>` while switching via `hide()`/`show()`/`paint()`.
- **`WindowRenderingContext`:** Binds an OpenGL/ANGLE swapchain directly to an `HWND` (`SurfaceType::Widget`). Using it simultaneously with `softbuffer` or `wgpu` on the same `HWND` would cause conflicting swapchain ownership unless Helix's Chrome UI itself is rendered via OpenGL/WebRender into the same context.
- **`OffscreenRenderingContext`:** Requires a parent `Rc<WindowRenderingContext>` and renders into a GL `Framebuffer`. Useful for a future GPU-composited Phase 13.2 shell.

### 3.5 `surfman::declare_surfman!()` Audit (`surfman-0.14.0/src/macros.rs`)
Exact expansion on Windows:
```rust
#[cfg(target_os = "windows")]
#[link_section = ".drectve"]
#[no_mangle]
pub static _SURFMAN_LINK_ARGS: [u8; 74] =
    *b" /export:NvOptimusEnablement /export:AmdPowerXpressRequestHighPerformance ";
#[cfg(target_os = "windows")]
#[no_mangle]
pub static mut NvOptimusEnablement: i32 = 1;
#[cfg(target_os = "windows")]
#[no_mangle]
pub static mut AmdPowerXpressRequestHighPerformance: i32 = 1;
```
**Decision:** Do **NOT** invoke `declare_surfman!()` in Phase 13.1:
1. It emits `#[no_mangle]`, `#[link_section = ".drectve"]`, and `pub static mut`, which requires `unsafe` attributes/globals incompatible with workspace `#![forbid(unsafe_code)]`.
2. It only selects discrete NVIDIA/AMD GPUs for hardware OpenGL (`WindowRenderingContext`); Phase 13.1 uses `SoftwareRenderingContext` with zero `unsafe`.

### 3.6 Input & Event Types (`servo-embedder-traits-0.9.0/input_events.rs` & `lib.rs`)
- `InputEvent`: `EditingAction(ClipboardAction)`, `Ime(ImeEvent)`, `Keyboard(KeyboardEvent)`, `MouseButton(MouseButtonEvent)`, `MouseLeftViewport(MouseLeftViewportEvent)`, `MouseMove(MouseMoveEvent)`, `Touch(TouchEvent)`, `Wheel(WheelEvent)`.
- `KeyboardEvent::new_without_event(state, key, code, location, modifiers, repeat, is_composing)`
- `MouseButtonEvent::new(MouseButtonAction, MouseButton, WebViewPoint)`
- `MouseMoveEvent::new(WebViewPoint)`
- `WheelEvent::new(WheelDelta { x, y, z, mode: WheelMode }, WebViewPoint, Modifiers)`
- `ImeEvent::{Composition(CompositionEvent), Commit(String), Dismissed}`
- `Scroll::{Delta(WebViewVector), Start, End}`
- `EventLoopWaker: 'static + Send + Sync` (`clone_box`, `wake`).

### 3.7 Constellation Multiprocess & Sandboxing (`servo-constellation-0.9.0`)
- `event_loop.rs:106-113`: Only spawns a child OS process when `cfg!(feature = "multiprocess") && opts::get().multiprocess` is true. Default `ServoBuilder::default()` runs in-process (threads).
- `constellation.rs:955-985, 3475-3525`: Each new top-level `WebView` starts on `about:blank` (where `registered_domain_name` is `None`). Navigating to an HTTP(S) origin later resolves `Some(registered_domain_name)` and calls `EventLoop::spawn(self, is_private)` for a **second** event loop while the initial `about:blank` history entry can keep the first event loop alive — explaining the 2-child-process-per-tab observation in Phase 13.0 `-M` mode.
- `sandboxing.rs:157-180, 258-270`: On Windows, `spawn_multiprocess` unconditionally wraps children in `Process::Unsandboxed(child)` with `--content-process <token>` and `ipc_channel::ipc::IpcOneShotServer`. There is **no public `ContentProcessSpawner` trait** in `servo 0.9.0`.

## 4. Existing Helix Subsystems Audited for Reuse

| Crate | Reusable Assets |
|---|---|
| `helix-window` | `winit 0.30` frameless window, `softbuffer 0.4`, DPI scaling, resize-edge detection, `WindowCommand` |
| `helix-runtime` | `chrome_ui` (`BrowserChromeState`, `ChromeAction`, `ChromeHitTarget`, `TabUiInfo`, `BookmarkItem`, `ShortcutItem`, `ActiveOverlay`, `SidebarTab`, `resolve_omnibox_or_search`, `build_error_page_html`), `chrome_render` (`build_chrome_display_list`, `build_new_tab_display_list`) |
| `helix-paint` | `PixelBuffer`, `SoftwareRasterizer`, `ParleyTextShaper`, `encode_png` |
| `helix-network` | `HelixUrl`, `SchemePolicy`, `FileAccessPolicy` |
| `helix-security` | Origin/Site/PNA/CORS/CSP policy types |
| `helix-sandbox` | **`query_current_process_memory()` / `query_child_process_memory()`** (`ProcessMemorySnapshot`), Windows Job Object & mitigation infrastructure for Phase 13.2 |
| `helix-ipc` | Typed framed IPC protocol (`HLXI` v1) reference for Phase 13.2 |
| `helix-browser` | CLI entrypoint (`cmd_open`, `self-check`, `parse_window_or_nav_flags`) |

## 5. Compatibility & Version Check
- `winit = "0.30"`, `softbuffer = "0.4"`, `url = "2"` are already present in Helix's workspace.
- No existing crate under `crates/` is deleted or archived in Phase 13.1.
