# Helix Browser — Phase 13.1 Milestone 13.1.8: Stability & Lifecycle Stress Report

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-13.1-servo-shell-integration`
- **Test File:** [crates/helix-servo-shell/tests/lifecycle_stress.rs](../../crates/helix-servo-shell/tests/lifecycle_stress.rs)
- **Unsafe Code Policy:** `#![forbid(unsafe_code)]` (`0` unsafe lines in `helix-servo-shell`)

---

## 1. Test Execution Summary

| Suite / Command | Toolchain | Result | Duration |
|---|---|---|---|
| `helix_servo_shell` unit tests (`input`, `metrics`, `security`, `tabs`) | `1.99.1-x86_64-pc-windows-msvc` (`--features servo-engine`) | **9 passed; 0 failed** | `0.00s` |
| `lifecycle_stress::stress_rapid_create_destroy_and_stale_events` | MSVC & GNU | **PASS** | `<0.01s` |
| `lifecycle_stress::stress_rapid_10_tab_switching_and_security_gate` | MSVC & GNU | **PASS** | `<0.01s` |
| `lifecycle_stress::live_servo::live_servo_stress_tabs_resize_invalid_urls_and_shutdown` | `1.99.1-x86_64-pc-windows-msvc` (`--features servo-engine`) | **PASS** | `1.77s` |
| `helix_servo_shell` bin unit tests (`helix-servo`) | MSVC | **0 tests (ok)** | `0.00s` |

Full MSVC test output: `TEST_MSVC_EXIT=0` (`12 passed; 0 failed; 0 ignored`).

## 2. Verified Stability Scenarios

| Scenario | Verified Behavior | Result |
|---|---|---|
| **Rapid create/destroy (`30` cycles)** | Created 30 tabs, closed 15 mid-flight, closed remaining 15; `total_created == 30`, `total_closed == 30`, `is_empty() == true` | **PASS** |
| **Stale-event suppression** | All 15 destroyed tabs rejected late `UrlChanged` / `TitleChanged` events via `destroyed_ids` tombstone set | **PASS** |
| **Rapid 10-tab switching (`100` cycles)** | `cycle_tab` alternating forward/backward in registry + `20` live Servo `hide()`/`show()` switches on ONE shared `SoftwareRenderingContext` | **PASS** |
| **Window/viewport resize edge cases** | Live Servo resized through `(640,480)` → `(1920,1080)` → `(0,0)` (clamped safely to `1x1`!) → `(1280,678)` with zero panic | **PASS** |
| **Invalid & blocked URLs** | `javascript:alert(1)`, `vbscript:msgbox(1)`, `data:text/html,<h1>x</h1>`, `file:///C:/Windows/win.ini`, `not a url`, `""` all returned `NavigationDecision::Deny(_)` | **PASS** |
| **Unreachable HTTPS domain** | `https://nonexistent.invalid/` polled 15 ticks without panicking or poisoning sibling tabs | **PASS** |
| **Close background, active, and all tabs** | Closed background tab (`ids[3]`), active tab (`ids[9]`), then all remaining tabs → `webview_count == 0`, `tabs.is_empty() == true` | **PASS** |
| **Deterministic shutdown** | `shutdown()` dropped all `WebView`s, spun event loop once, dropped `Servo` & `SoftwareRenderingContext` → `webview_count == 0`, `rendering_context_count == 0` | **PASS** |
| **Repeated startup** | Executed cleanly across 5+ separate `helix-servo.exe` invocations (1-tab window, delegated `helix.exe open --engine servo`, 2/5/10-tab windows, exit `0`) | **PASS** |

## 3. Observed Risks & Non-Covered Items

- **Thread affinity:** `Servo` and `WebView` are `!Send`/`!Sync`; all calls stay strictly on the main thread.
- **Repeated long-running soak (hours) & live renderer crash injection (`notify_crashed`):** Not executed in Phase 13.1; multi-process crash isolation requires Phase 13.2 `AppContainer` + `--content-process` entrypoint wiring.
- **Image/GPU cache memory growth under sustained browsing:** `servo 0.9.0` does not expose a public image-cache byte counter (`image_cache_bytes: null` in metrics JSON).
