# Helix Engine — Phase 13.0 `libservo` Embedding Feasibility Report

- **Date:** `2026-12-24`
- **Inspected Source:** `servo/servo` tag `v0.9.0` (`2026-12-11`, `components/servo/{lib.rs,servo.rs,webview.rs,webview_delegate.rs,servo_delegate.rs,javascript_evaluator.rs}`, `examples/winit_minimal.rs`)
- **Isolated POC:** `scratch\phase13.0-servo-gate\poc-libservo-embed\{Cargo.toml,src/main.rs}` (outside production workspace)

---

## 1. Verified Facts — 17-Point `libservo` Embedding Audit

| # | Embedding Dimension | Verified `servo 0.9.0` API / Behavior | Source Citation |
|---:|---|---|---|
| 1 | **Public embedding APIs** | `ServoBuilder`, `Servo`, `WebViewBuilder`, `WebView`, `WebViewDelegate`, `ServoDelegate`, `EventLoopWaker`, `RenderingContext`, `SiteDataManager`, `NetworkManager`, `UserContentManager` | `components/servo/lib.rs` |
| 2 | **Event loop requirements** | Pull/wake model: embedder supplies `EventLoopWaker::wake()` and calls `Servo::spin_event_loop()` on wakeup / after input or navigation | `lib.rs`, `examples/winit_minimal.rs` |
| 3 | **Window creation & lifecycle** | Embedder owns OS window completely (Servo creates no app window in library mode) | `winit_minimal.rs` |
| 4 | **`winit` integration** | First-class official example uses `winit 0.30` `ApplicationHandler` + `HasDisplayHandle`/`HasWindowHandle` — matches `helix-window` directly | `winit_minimal.rs` |
| 5 | **`WebView` creation** | `WebViewBuilder::new(&servo, rendering_context).url(u).hidpi_scale_factor(s).delegate(d).build()` | `webview.rs`, `winit_minimal.rs` |
| 6 | **Navigation APIs** | `load(Url)`, `load_request(UrlRequest)`, `reload()`, `go_back(n)`, `go_forward(n)`, `can_go_back()`, `can_go_forward()`, `clear_session_history()`, `request_navigation` delegate veto | `webview.rs`, `webview_delegate.rs` |
| 7 | **JavaScript execution** | `WebView::evaluate_javascript<T: ToString>(script, cb)` returning `Result<JSValue, JavaScriptEvaluationError>` asynchronously via `JavaScriptEvaluator` (`FxHashMap<JavaScriptEvaluationId, ...>`) | `webview.rs`, `javascript_evaluator.rs` |
| 8 | **Input event dispatch** | `notify_input_event(InputEvent) -> InputEventId`, `notify_scroll_event(Scroll, WebViewPoint)`, `notify_input_event_handled` delegate callback | `webview.rs`, `webview_delegate.rs` |
| 9 | **Resize & DPI handling** | `WebView::resize(PhysicalSize<u32>)`, `set_hidpi_scale_factor(Scale<f32, ...>)`, `set_page_zoom(f32)`, `adjust_pinch_zoom(...)` | `webview.rs` |
| 10 | **GPU surface ownership** | Built-in `WindowRenderingContext`, `OffscreenRenderingContext`, `SoftwareRenderingContext`, or custom `RenderingContext` trait; `paint()` + `present()` called by embedder | `lib.rs`, `webview.rs` |
| 11 | **Resource lifecycle** | `WebView` wraps `Rc<RefCell<WebViewInner>>`; dropping the last handle closes the `WebView` and notifies Constellation to free resources (`impl Drop for WebViewInner`) | `webview.rs` |
| 12 | **Error handling** | `ServoDelegate::notify_error(ServoError)`, `WebViewDelegate::notify_crashed(webview, reason, backtrace)`, `show_console_message` | `servo_delegate.rs`, `webview_delegate.rs` |
| 13 | **Shutdown & cleanup** | Drop all `WebView` handles first, then drop `Servo` (`impl Drop for ServoInner`) | `servo.rs`, `webview.rs` |
| 14 | **Thread affinity** | **Main-thread affine (`!Send`, `!Sync`):** `Servo(Rc<ServoInner>)`, `WebView(Rc<RefCell<WebViewInner>>)`. Background threads wake via `EventLoopWaker` | `servo.rs`, `webview.rs` |
| 15 | **Multiple `WebView` support** | **Yes.** `ServoShellWindow` stores `RefCell<WebViewCollection>` with multiple `WebView`s sharing **one** `RenderingContext` and **one** `Servo` instance | `ports/servoshell/window.rs` |
| 16 | **Multiple `Servo` instances** | **Not recommended / unsupported pattern:** `ServoInner` initializes process-global `ServoMedia::init_with_backend(...)`, `StyleThreadPool`, and global logging/TLS provider hooks | `components/servo/servo.rs` |
| 17 | **Single-`Servo` multi-context efficiency** | Native design: 1 Constellation + 1 Network/Storage/Font/Paint pipeline + N `WebView`s sharing 1 `RenderingContext` | `servo.rs`, `window.rs` |

---

## 2. Isolated 9-Step Embedding POC Status
- `poc-libservo-embed/src/main.rs` implements all 9 lifecycle steps (init `ServoBuilder`, create `winit` window + `WindowRenderingContext`, load `https://example.com`, paint/present, resize/DPI, input + second navigation to `https://www.google.com`, explicit `WebView` drop, clean `Servo` drop).
- **Build status on this host:** Blocked by `G1` (see [WINDOWS-TOOLCHAIN-REPORT.md](WINDOWS-TOOLCHAIN-REPORT.md)) — missing MSVC v143 + ATL + Windows SDK + LLVM (`libclang.dll`). Zero `libservo` API blockers were discovered.

## 3. Experimental Observations & Risks
- **Key Integration Risk — Chrome UI Compositing:** In `servoshell`, `egui` renders tab/address bars *into* the same `WindowRenderingContext` via `OffscreenRenderingContext` + `WebViewWidget`. For Helix, either Helix's `helix-runtime::chrome_render` composites over a shared surface using `OffscreenRenderingContext`, or renders the chrome via a thin GPU/GL/wgpu overlay — never two competing swapchain owners on one `HWND`!
- **API Churn Risk:** `servo` is pre-1.0 (`0.9.0`). Using Servo LTS branches reduces breaking-change churn.
- **No Content-Process Spawn Hook:** `ServoBuilder` exposes **no** callback to intercept Windows multiprocess child spawning (`components/constellation/sandboxing.rs`).

## 4. Hypotheses
- Once MSVC + LLVM are installed, `poc-libservo-embed` should compile cleanly with minimal or zero API tweaks against `servo 0.9.0`.

## 5. Unresolved Questions
1. Exact `wgpu` vs GL/ANGLE interop when compositing Helix's existing `helix-runtime::chrome_render` UI over `OffscreenRenderingContext` without extra GPU readback.
2. Whether `Servo::create_memory_report` exposes per-`WebView` JS heap breakdown accurately on Windows.
