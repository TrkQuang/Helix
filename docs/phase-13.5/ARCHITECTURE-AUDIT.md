# Phase 13.5 Architecture Audit — Helix Browser

- **Date:** 2026-12-25
- **Branch:** `feature/phase-13.5-rendering-completeness`
- **Base Commit:** `bf8e443` (`feature/phase-13.4-web-compatibility`)
- **Engine:** `servo = "=0.9.0"` (`default-features = false`, features: `aws-lc-rs`, `bundled`, `js_jit`, `harfrust`, `multiprocess`)
- **Host / Toolchain:** Windows 11 x64 (`i5-12500H`, `7.63 GB` RAM), MSVC `rustup run 1.99.1-x86_64-pc-windows-msvc` (`CARGO_BUILD_JOBS=2`), GNU default `1.100.1` for root workspace.

## Classification Legend
- **Implemented & Verified:** Code exists and is backed by automated tests or live measurements from Phase 13.2–13.4.
- **Implemented (Unverified):** Code exists in source, but lacks Phase 13.5 end-to-end verification.
- **Not Implemented:** No Helix or shell implementation exists yet.
- **Upstream Servo `0.9.0` Limitation:** Absent or disabled in pinned `servo = "=0.9.0"` without a backend/upstream patch.
- **Defect Requiring Fix:** Concrete bug identified with exact `file:line` citation.
- **Regression Risk:** Area requiring explicit Phase 13.5 monitoring/regression checks.

---

## 1. Browser Shell (`crates/helix-servo-shell`)

| Subsystem | Status | Evidence / Exact Location |
|---|---|---|
| Single-window `winit` + `softbuffer` shell | Implemented & Verified | `src/window.rs` (`HelixServoWindowApp`), frameless chrome, HiDPI scaling |
| Multi-tab registry & tombstone stale-event guard | Implemented & Verified | `src/tabs.rs` (`TabRegistry`, `destroyed_ids`) |
| Navigation controller & history mirror | Implemented & Verified | `src/engine.rs` (`navigate`, `go_back`, `go_forward`, `reload`, `stop`) |
| Input router (chrome vs web content) | Implemented & Verified | `src/input.rs` (`route_pointer`, `route_key_down`, browser shortcuts) |
| Headless screenshot pipeline | **Defect Requiring Fix** | `src/window.rs:970-975` calls `shell.paint_active_to_rgba()` immediately upon `LoadStatus::Complete`, without waiting for `notify_new_frame_ready()` or Servo's `WebView::take_screenshot()` commit pipeline. Causes blank/incomplete captures on `iana.org`, `discord.com`, `google.com`, `github.com`. |
| Frame lifecycle state machine | **Not Implemented** | `src/types.rs` tracks only `TabLoadStatus` (`Idle`/`Started`/`HeadParsed`/`Complete`/`Failed`); no per-tab `FrameLifecycleState`, `navigation_generation`, or `frame_ready_generation`. |
| CLI diagnostic flags (`--probe-js`, `--trace-resources`) | Implemented & Verified | `src/main.rs:64-72`, used by `wpt_compat` and `origin_isolation_sop` |
| Private browsing CLI (`--private`) | **Not Implemented** | `src/main.rs` has no `--private` flag; `constellation.rs:3380,3625` hardcodes `let is_private = false;`. |
| `--help` completeness | **Defect Requiring Fix** | `src/main.rs:36-46` omits `--lifecycle-test`, `--trace-resources`, `--probe-js` (and upcoming `--private`). |
| Error handling & crash reporting | Implemented (Unverified under 100x stress) | `src/engine.rs` `notify_crashed` emits `ServoTabEvent::Crashed`, sets `TabLoadStatus::Failed`. Needs integration with `FrameLifecycleState::Crashed`. |
| `#![forbid(unsafe_code)]` safety boundary | Implemented & Verified | `src/lib.rs:7`, `src/main.rs:3`, `Cargo.toml:49` |
| Downloads UI / file picker | Not Implemented | `ServoTabEvent::DownloadUnsupported` placeholder type only (`src/types.rs:286-291`). |

---

## 2. Servo `0.9.0` Integration

| Subsystem | Status | Evidence / Exact Location |
|---|---|---|
| Single `Servo` + shared `SoftwareRenderingContext` | Implemented & Verified | `src/engine.rs:584-650`, reused across tabs and `window.open` popups |
| `WebView::take_screenshot(rect, callback)` | **Implemented in Upstream (Unused by Helix)** | `servo-0.9.0/webview.rs:779`; backed by 3-phase `ScreenshotTaker` in `servo-paint-0.9.0/screenshot.rs` (`ConstellationRequest` → `WaitingOnPipelineDisplayLists` → `WaitingOnFrame` → `Painter::paint()` line 450). **Pitfall:** embedder MUST pump `wv.paint()` on `notify_new_frame_ready()` / `dirty_frame` so `maybe_take_screenshots()` actually executes. |
| `WebViewDelegate` callbacks | Implemented & Verified | `src/engine.rs` (`HelixWebViewDelegate`: URL, title, load status, history, cursor, frame ready, close, crash, navigation gate, popups, console) |
| `WebViewBuilder` private browsing setter | **Upstream Servo `0.9.0` Limitation** | `servo-0.9.0/webview.rs` `WebViewBuilder` has no `.private(...)` setter even though `servo.rs:1083-1095` creates separate `private_resource_threads` / `private_storage_threads`. Requires small surgical `servo-constellation` patch (`set_default_private_browsing`). |
| Web API prefs enabled (Phase 13.4) | Implemented & Verified | `src/engine.rs:527-534`: `IntersectionObserver`, `adoptedStyleSheets`, `FontFace`, `VisualViewport`, `IndexedDB`, `aspect-ratio`, `@container`, `backdrop-filter`. |
| Media backend (`servo-media-dummy`) | **Upstream Servo `0.9.0` Limitation** | `servo-0.9.0/Cargo.toml` exposes only `servo-media-dummy` (active) and optional `media-gstreamer` (`gstreamer = "0.25"`). GStreamer SDK is not installed on host (`C:\gstreamer` absent, `GSTREAMER_1_0_ROOT_MSVC_X86_64` empty). No Windows Media Foundation or FFmpeg backend exists in Servo `0.9.0`. |
| Animation scheduling / `animating()` | Implemented (Unverified in headless capture) | `window.rs` polls every `16ms` in interactive mode; `run_headless` does not currently wait on `FrameReady` or pump `wv.paint()`. |
| JS `requestIdleCallback`, `checkVisibility()` | Upstream Servo `0.9.0` Limitation | Absent in `servo = "=0.9.0"` WebIDLs. |
| `js_mem_gc_compacting_enabled` | Intentionally Disabled (Upstream Bug) | Kept `false` per Servo `#47577` (`src/engine.rs:507`). |

---

## 3. Network & Resource Loading (`servo-net-0.9.0`)

| Subsystem | Status | Evidence / Exact Location |
|---|---|---|
| Happy Eyeballs (RFC 8305) | **Defect Requiring Fix** | `servo-net-0.9.0/connector.rs:56` explicitly sets `inner.set_happy_eyeballs_timeout(None);` (`hyper-util` default is `Some(300ms)`). Causes slow/failed dual-stack fallbacks when IPv6 is unreachable/blackholed. |
| HTTP/1.1 & HTTP/2 | Implemented (Unverified in Phase 13.5 test suite) | `servo-net-0.9.0/connector.rs:43,674-675` enables both HTTP/1.1 and HTTP/2 (`ALPN_H2`, `http2_max_header_list_size = 64 KiB`). WebSocket TLS uses `http/1.1` ALPN (`http_loader.rs:2252`). |
| TLS (`rustls` + `aws-lc-rs`) | Implemented & Verified | Installed once via `ensure_crypto_provider()` (`src/engine.rs:304-309`). |
| Content-Encoding compression | Implemented (Unverified in automated tests) | `servo-net-0.9.0/http_loader.rs:229` sends `Accept-Encoding: gzip, deflate, br, zstd`. |
| Range requests (`206 Partial Content`) | Implemented (Unverified in automated tests) | `servo-net-0.9.0/http_loader.rs:1561-1564,1725-1727` handles `Range` + `range_requested` flag. |
| Resource cancellation (`stop()`) | Implemented (Unverified under active stream) | `src/engine.rs:274-292` cancels via `load.intercept(...).cancel()` inside `load_web_resource`. |
| DNS / Redirects / Streaming / Keep-alive | Implemented (Unverified in Phase 13.5 test suite) | Handled by `servo-net-0.9.0` + `hyper-util`; covered in Phase 13.5 Milestone `13.5.4`. |
| HTTP/3 (QUIC) | Upstream Servo `0.9.0` Limitation | Not enabled in `servo-net-0.9.0`. |

---

## 4. Security & Isolation

| Subsystem | Status | Evidence / Exact Location |
|---|---|---|
| Zero-capability Windows `AppContainer` (`-M`) | Implemented & Verified | `src/engine.rs:365-457` + `crates/helix-sandbox` (`IsAppContainer=True`, `IL=Low 0x1000`, `Caps=0`, `InJob=True`, fail-closed post-spawn token inspection). |
| `ProcessSiteKey` schemeful+port isolation | Implemented & Verified | `patches/servo-constellation-0.9.0/constellation.rs` keys both `site_event_loops` and `BrowsingContextGroup::event_loops` by `(is_private, scheme, eTLD+1 site_host, port)` strictly for `http`/`https` tuple origins. |
| Windows Job Object ceiling | Implemented & Verified | `src/engine.rs:403`: `512 MiB` for shared same-site renderers; `helix-security` default remains `256 MiB`. |
| Exact-SID Named Pipe ACL + Broker-Pull IPC | Implemented & Verified | `patches/ipc-channel-0.23.2/src/platform/windows/mod.rs` (`D:(A;;GA;;;OW)(A;;GRGW;;;{sid})S:(ML;;NW;;;LW)`, rejects wildcard `S-1-15-2-1`, uses `\\.\pipe\LOCAL\` inside AppContainer). |
| Stale IOCP completion double-panic fix | Implemented & Verified | `patches/ipc-channel-0.23.2/src/platform/windows/mod.rs` loops past removed keys in `fetch_iocp_result` instead of panicking. |
| Navigation scheme policy gate | Implemented & Verified | `src/security.rs` blocks `javascript:`, `vbscript:`, `data:text/html`, and disallowed `file://` roots. |
| Private browsing storage isolation | **Not Implemented (Needs Patch + Test)** | `servo-0.9.0` allocates separate `private_resource_threads` and `private_storage_threads`, but `constellation.rs:3380,3625` hardcodes `is_private = false`. |
| COOP / COEP / CORP / `Origin-Agent-Cluster` | Upstream Servo `0.9.0` Limitation | To be probed explicitly in Milestone `13.5.3` (`WEB-API-MATRIX.md`). |
| Crash recovery & renderer teardown | Implemented & Verified (Regression Risk) | `sandbox_crash_recovery` + `ipc-channel` stale-IOCP fix; must re-verify after Phase 13.5 changes. |

---

## 5. Memory & Resource Management

| Subsystem | Status | Evidence / Exact Location |
|---|---|---|
| Same-site renderer process reuse | Implemented & Verified | `patches/servo-constellation-0.9.0/constellation.rs` (`SAME_SITE_PROCESS_REUSE = true`) |
| 8 GB host Servo thread/GC prefs | Implemented & Verified | `src/engine.rs:505-541` (`layout_threads: 2`, `workers_max: 2`, incremental + per-zone GC) |
| Background tab throttling | Implemented & Verified | `src/engine.rs` calls `wv.hide()` and `wv.set_focused(false)` on non-active tabs |
| Cache reclamation on close-all | Implemented & Verified | `src/engine.rs:856-874` calls `network_manager().clear_cache()` + `shrink_to_fit()` |
| Bounded delegate event queue | Implemented & Verified | `src/engine.rs:73-74` (`MAX_PENDING_EVENTS = 4096`, `MAX_DESTROYED_TRACKED = 512`) |
| `PROCESS_MEMORY_COUNTERS_EX2` profiler | Implemented & Verified | `src/memory_profiler.rs` separates `private_bytes`, `working_set_private_bytes`, `working_set_shared_bytes` |
| Release build optimization | Implemented & Verified | `Cargo.toml:61-68`: `opt-level = 3`, `strip = "symbols"`, `lto = "thin"`, `codegen-units = 4`, `panic = "unwind"` |
| Manual `force_gc()` trigger | Upstream Servo `0.9.0` Limitation | Not exposed on `servo::Servo` or `servo::WebView`. |
| Tab discarding (suspend/restore inactive tabs) | Not Implemented | Deferred beyond Phase 13.5. |
| GPU memory reporting | Honest `None` | `SoftwareRenderingContext` uses CPU/software GL readback; `gpu_memory_bytes` reported as `None`. |
| Long-running soak stability | **Regression Risk** | Phase 13.4 had no multi-minute continuous navigation+screenshot soak; added in Milestone `13.5.6`. |

---

## Summary of Actionable Phase 13.5 Fixes
1. **P0 (Milestone 13.5.1):** Implement explicit per-tab `FrameLifecycleState` + `navigation_generation` and synchronized `WebView::take_screenshot()` (with `wv.paint()` pump and safe `frame_ready_fallback`) to eliminate blank/partial headless screenshots.
2. **P1 (Milestone 13.5.4):** Restore RFC 8305 Happy Eyeballs (`Some(Duration::from_millis(300))`) in `servo-net-0.9.0/connector.rs:56` and validate compression, ranges, redirects, streaming, and cancellation.
3. **P1 (Milestone 13.5.8):** Wire `--private` CLI flag through `servo-constellation-0.9.0` (`DEFAULT_PRIVATE_BROWSING`), update `--help`, and verify cookie/storage isolation.
4. **P1 (Milestones 13.5.2, 13.5.3, 13.5.5):** Measure 8 real-world websites visually (including YouTube), expand WPT behavioral API tests, and document honest media/codec architecture options.
5. **P1 (Milestones 13.5.6, 13.5.7, 13.5.9, 13.5.10):** Full Release build, memory/CPU regression vs 13.3/13.4/Brave, 5-minute soak test, security regression, CI gates, and 21-section report.
