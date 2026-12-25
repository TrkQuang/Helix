# Phase 13.5 Milestone 13.5.1 — Frame Lifecycle & Rendering Synchronization Report

- **Date:** 2026-12-25
- **Branch:** `feature/phase-13.5-rendering-completeness`
- **Status:** **PASS (100/100 stress verified, `servo_sync=100`, `fallback=0`)**

## 1. Root Cause of Phase 13.4 Blank/Incomplete Screenshots
Phase 13.4's headless runner (`crates/helix-servo-shell/src/window.rs`) invoked `shell.paint_active_to_rgba()` immediately upon `LoadStatus::Complete`, without waiting for `WebViewDelegate::notify_new_frame_ready()` or Servo's compositor commit. As a result, screenshots could be read back before external stylesheets, images, fonts, or `onload` DOM mutations were uploaded to WebRender and composited.

During stress-testing Servo `0.9.0`'s own 3-phase `WebView::take_screenshot()` pipeline, we also identified and patched **two upstream Servo `0.9.0` synchronization races**:

1. **`servo-constellation-0.9.0/constellation_webview.rs` (`NoLongerActive` empty-map race):**
   When a swapped-out pipeline replied `ScreenshotReadinessResponse::NoLongerActive`, `.retain(...)` removed it from `pipeline_states`. When `pipeline_states` became empty, Constellation sent `PaintMessage::ScreenshotReadinessReponse(webview_id, {})`. In `servo-paint-0.9.0/screenshot.rs`, `pipelines.iter().all(...)` evaluated vacuously to `true` on an empty map, immediately resolving the screenshot against `clear_background()` white `(255, 255, 255)`.
   - **Fix:** Keep requests in `ScreenshotRequestState::Pending` when `pipeline_states.is_empty()` or `has_pending_change` is true, and immediately re-query replacement pipelines from `constellation.rs` once pending changes clear.
2. **`servo-paint-0.9.0/painter.rs` & `screenshot.rs` (unrendered scene race):**
   `PaintMessage::UpdateEpoch` and `PaintMessage::SendDisplayList` upload a display list transaction without calling `generate_frame()`, leaving `pending_frames == 0`. If `ScreenshotReadinessReponse` arrives before `PaintMessage::GenerateFrame`, `ScreenshotTaker` can read back the framebuffer before WebRender composites the uploaded display list.
   - **Fix:** Track `has_unrendered_scene: Cell<bool>` on `Painter` (set on `set_frame_tree_for_webview` and `handle_new_display_list`, cleared on `generate_frame`). Block `maybe_take_screenshots()` while `has_unrendered_scene` is true, and flush via `flush_unrendered_scene_for_screenshot()` inside `Painter::render(&mut self)` before capture.

## 2. Explicit Per-Tab Frame State Machine
Added `FrameLifecycleState` and generation counters in `crates/helix-servo-shell/src/types.rs` and `src/tabs.rs`:

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Navigating : open_tab / navigate / reload / go_back / go_forward (gen += 1)
    Navigating --> WaitingForPaint : LoadStatus::Complete (no FrameReady for gen)
    Navigating --> FrameCommitted : FrameReady (frame_ready_gen = gen)
    WaitingForPaint --> FrameCommitted : FrameReady (frame_ready_gen = gen)
    FrameCommitted --> Presented : take_screenshot / present (frame_ready_gen >= gen)
    Presented --> Navigating : next navigation (gen += 1)
    WaitingForPaint --> TimedOut : capture timeout without committed frame
    Navigating --> Crashed : notify_crashed
    WaitingForPaint --> Crashed : notify_crashed
```

Key invariants:
- `navigation_generation` increments monotonically on `open_tab`, `navigate`, `go_back`, `go_forward`, and `reload`.
- `mark_frame_presented()` refuses to transition unless `frame_ready_generation >= navigation_generation`.
- `DelegateState::frame_ready_dirty` separates real engine `notify_new_frame_ready()` events from synthetic `dirty_frame` flags set by window resize/visibility changes.
- `ServoShell::capture_active_screenshot()` drives `WebView::take_screenshot()` by pumping `poll()` and `paint_active_only()` (so `Painter::paint()` executes `maybe_take_screenshots()` without fixed `sleep(1000)` hacks). Only on timeout, and strictly if a frame was already committed for the active `navigation_generation`, does it return `"frame_ready_fallback"`.
- Headless CLI (`--screenshot`) emits `SCREENSHOT_META={"source":...,"capture_ms":...,"width":...,"height":...,"navigation_generation":...,"frame_state":...}` and fails closed on genuine timeout/crash instead of silently writing blank PNGs.

## 3. Verification Results (`tests/frame_lifecycle.rs`, MSVC `1.99.1`)
Command:
`rustup run 1.99.1-x86_64-pc-windows-msvc cargo test --features servo-engine --test frame_lifecycle -- --test-threads=1 --nocapture`

| Test | Result | Key Evidence |
|---|---|---|
| `frame_lifecycle_tracks_generation_and_transitions` | PASS | Full state transitions, gen bump, sticky `TimedOut`/`Crashed` |
| `frame_lifecycle_rejects_closed_tab_navigation_and_events` | PASS | Tombstoned tab rejects `begin_navigation` & stale `FrameReady` |
| `cli_multiprocess_appcontainer_synchronized_screenshot` | PASS | Real `helix-servo.exe -M` AppContainer, `source="servo_take_screenshot"`, `capture_ms=44ms`, `480x278`, exact green PNG + red `onload` mutation |
| `live_servo_frame_sync_and_100_iteration_stress` | PASS | Static CSS+PNG (`103ms`, `top=(16,185,129)`, `bot=(220,38,38)`), dynamic `onload` mutation, rapid nav (`committed_url=.../red`, `(225,29,72)`, `28ms`) + sequential `/blue`, multi-tab shared-context switch (zero bleed), **100/100 stress loop** |

### 100-Iteration Stress Test Metrics
- **Iterations:** `100 / 100 PASS`
- **`servo_take_screenshot` hits:** `100`
- **`frame_ready_fallback` hits:** `0`
- **Average capture latency:** `26.8 ms`
- **Maximum capture latency:** `41 ms`
- **Total 100-navigation+capture runtime:** `5,123 ms`
- **Blank/white frames:** `0`
- **Crashes / timeouts:** `0`

## 4. Test Infrastructure Note
During debugging, a non-deterministic `SendRequest` error page (`"Could not load the requested page: client error (SendRequest)"`) appeared in ~1/30 rapid requests against the local test HTTP server. Root cause: Windows Winsock inherits `nonblocking = true` from a non-blocking `TcpListener`, causing accepted `TcpStream` reads to return `WouldBlock` and close the socket while `hyper` pooled it. Fixing the test server to call `stream.set_nonblocking(false)` and support HTTP/1.1 keep-alive resolved 100% of spurious errors.

## 5. Remaining Known Limitations
- Servo `0.9.0`'s `Opts` singleton (`servo-config-0.9.0/opts.rs:279`) allows only one in-process `ServoBuilder` per OS process.
- When multiple `WebView::load()` calls are issued back-to-back before the first commits, Servo `0.9.0`'s Constellation may commit the earlier in-flight URL; Helix's screenshot always accurately reflects the committed URL rather than a blank or stale prior frame.
- `servo-paint-0.9.0` and `servo-constellation-0.9.0` patches are maintained cleanly under `crates/helix-servo-shell/patches/` with unified `.diff` files.
