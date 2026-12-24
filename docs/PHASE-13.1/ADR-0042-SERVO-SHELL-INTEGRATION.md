# ADR-0042: `helix-servo-shell` Isolation Layer & Shared `SoftwareRenderingContext` Strategy (Phase 13.1)

- **Date:** `2026-12-24`
- **Status:** Accepted
- **Supersedes / Refines:** Extends `ADR-0041` (Phase 12 Servo adoption decision) with concrete Phase 13.1 crate boundaries, toolchain gating, rendering-context choice, and `unsafe` policy.

## Context

Phase 13.0-R1 proved that `servo = "=0.9.0"` compiles, links, and executes HTTPS fetches on Windows via `1.99.1-x86_64-pc-windows-msvc` with zero GStreamer and zero OpenSSL 1.1.x DLLs, while Helix's existing 19-crate workspace builds and passes `318` tests on `stable-x86_64-pc-windows-gnu` under `#![forbid(unsafe_code)]`.

Integrating Servo directly across `helix-window`, `helix-runtime`, and `helix-browser` would:
1. Break GNU toolchain builds due to `glslopt v0.1.14` MinGW UCRT `timespec_get` conflicts.
2. Leak Servo's `!Send`/`!Sync` types (`Rc<ServoInner>`, `WebView`, `WebViewDelegate`) throughout the workspace.
3. Risk `HWND` swapchain collisions between `WindowRenderingContext` and Helix's `softbuffer`/`wgpu` presenter.
4. Violate `#![forbid(unsafe_code)]` if `surfman::declare_surfman!()` were invoked blindly.

## Decision

1. **Dedicated Isolation Crate (`crates/helix-servo-shell`):**
   - Create `crates/helix-servo-shell` with `#![forbid(unsafe_code)]`.
   - It is the **only** crate allowed to depend on `servo = "=0.9.0"`.
   - All public types (`ServoShell`, `ServoTab`, `ServoTabId`, `ServoShellConfig`, `ServoNavigationRequest`, `ServoNavigationState`, `ServoTabEvent`, `ServoShellError`, `ShellMetricsSnapshot`) are Helix-owned.
2. **Standalone Sub-Workspace + Optional Feature Gate (`servo-engine`):**
   - During implementation, Cargo resolved an irreconcilable `2.x` conflict inside a single workspace: `servo = "=0.9.0"` (`mozjs_sys v153.8.0-0` → `icu_capi = "=2.1.2"`) requires `icu_normalizer ~2.1.1`, while `helix-paint` (`parley = "0.14"`) requires `icu_normalizer ^2.4.0`.
   - Therefore, `crates/helix-servo-shell` is isolated as its own **standalone Cargo sub-workspace** (`[workspace]` + `exclude = ["crates/helix-servo-shell"]` in root `Cargo.toml`) producing `helix-servo.exe`, reusing `helix-core`, `helix-network`, `helix-security`, and `helix-sandbox` with a self-contained `#![forbid(unsafe_code)]` dark modern Chrome UI (`chrome.rs` + `png`) and **zero** legacy engine dependencies (`helix-paint`, `helix-runtime`, `parley`).
   - `helix-browser` (`helix open --engine servo`) dispatches cleanly to `helix-servo.exe` while keeping root `Cargo.lock` and all 19 legacy crates 100% untouched.
   - Feature set pinned to verified zero-GStreamer / zero-OpenSSL-1.1.x profile:
     `servo = { version = "=0.9.0", default-features = false, features = ["aws-lc-rs", "bundled", "js_jit", "harfrust"], optional = true }`.
   - GNU builds remain 100% green across both the 19-crate root workspace and `helix-servo-shell`'s non-engine unit tests.
   - MSVC builds with `--target x86_64-pc-windows-msvc --features servo-engine` compile and run the real Servo-backed `helix-servo.exe`.
3. **Single Shared `SoftwareRenderingContext` Composited Below Helix Chrome UI:**
   - One `Servo` instance + one `Rc<SoftwareRenderingContext>` shared across all `WebView` tabs inside **one** frameless `winit 0.30` window owned by Helix.
   - Helix rasterizes its Chrome UI (`helix-runtime::chrome_render`) and blits the active `WebView`'s `read_to_image()` RGBA8 buffer directly into the content rectangle, presenting via `softbuffer`.
   - Do **not** invoke `surfman::declare_surfman!()` in Phase 13.1 (emits `#[no_mangle]`/`static mut` unsafe exports unnecessary for `SoftwareRenderingContext`).
4. **Honest Navigation & Security Boundary:**
   - Enforce `helix_network::SchemePolicy::browser_default()` inside `WebViewDelegate::request_navigation` and shell-side `navigate()`.
   - Implement best-effort `Stop` via `load_web_resource` interception cancellation (since `servo 0.9.0` lacks `WebView::stop()`).
   - Keep `G7` (Windows `AppContainer` content-process sandbox) explicitly **open** and scheduled for Phase 13.2.
5. **Preserve Legacy Engine Crates:**
   - Do **not** archive or delete any of the 19 existing Helix crates in Phase 13.1; retain `--engine legacy` fallback in `helix open` for comparison and regression safety.

## Consequences

- **Positive:** Zero Servo leakage, zero `unsafe` in `helix-servo-shell`, zero GStreamer/OpenSSL 1.1.x DLLs, zero `HWND` swapchain conflict, preserved GNU CI/test workflow, and 100% Helix-owned Chrome UI & tab/security policy.
- **Negative / Trade-offs:** Software GL + RGBA readback (`SoftwareRenderingContext::read_to_image`) has higher CPU cost than hardware GPU composition; hardware `WindowRenderingContext` / `OffscreenRenderingContext` integration is deferred to Phase 13.2+ once Chrome UI GL compositing is planned. `Stop` is best-effort via resource interception rather than native constellation abort.
