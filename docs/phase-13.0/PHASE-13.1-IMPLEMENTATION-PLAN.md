# Helix Engine — Phase 13.1 Implementation Plan (Draft — Blocked on Gate `G1`)

- **Date:** `2026-12-24`
- **Status:** **NOT STARTED — waiting for Gate `G1` (Windows MSVC + LLVM build verification) to pass and user sign-off.**
- **Target Architecture:** **Architecture A** — Single `servo` (`libservo` `v0.9.0`+ LTS) instance, `N` `WebView`s sharing one `RenderingContext`, embedded inside the existing Helix `winit 0.30` shell + `helix-sandbox` + `helix-security`.

## Mandatory Prerequisites Before Starting Phase 13.1
1. Install VS 2022 Build Tools (`VC.Tools.x86.x64`, `VC.ATL`, `Windows11SDK`), `LLVM.LLVM`, and enable 8.3 short filenames (elevated PowerShell — commands in [WINDOWS-TOOLCHAIN-REPORT.md](WINDOWS-TOOLCHAIN-REPORT.md)).
2. Verify `cargo +1.99.1-x86_64-pc-windows-msvc check --manifest-path ...\poc-libservo-embed\Cargo.toml` exits `0` (**Gate `G1` → PASS**).
3. Verify `poc-libservo-embed` runs all 9 lifecycle steps (init, window, HTTPS load, paint/present, input, resize/DPI, navigate, drop `WebView`, drop `Servo`) (**Gate `G2` → PASS**).
4. Re-measure `servo -M` *without* `media-gstreamer` (`default-features = false`) to verify per-content-process Private Bytes drops substantially from `~37–51 MB`.

## Phase 13.1 Architecture & Milestones (Zero Dual Engines)
1. **13.1.0 — Dedicated Shell Workspace Crate (`crates/helix-servo-shell` or feature-gated migration branch):**
   - Preserve legacy Phase 1–11 engine crates on an archive branch/tag (`archive/helix-native-engine-phase11`).
   - Add `servo = { version = "0.9.0", default-features = false, features = ["aws-lc-rs", "bundled", "js_jit", "multiprocess", "harfrust"] }` — **no `media-gstreamer` / no OpenSSL 1.1.x in core build**.
2. **13.1.1 — Single Shared Window + Tab Manager (`WebView` per Tab):**
   - Reuse `helix-window` (`winit 0.30`) and `helix-runtime::chrome_ui` (tab bar, omnibox, bookmarks, history, error pages).
   - Map every tab 1-to-1 to a `servo::WebView` attached to **one** shared `RenderingContext` (`OffscreenRenderingContext` composited behind Helix Chrome UI without GPU readback).
   - Zero Helix DOM/CSS/Layout/Paint/JS instantiated for web content.
3. **13.1.2 — Security Policy Gate (`helix-security`):**
   - Wire `WebViewDelegate::request_navigation` to `helix-security` (`Origin`, `file://` restriction, Mixed Content, PNA checks).
4. **13.1.3 — Windows Content-Process Sandbox (`helix-sandbox` + Minimal Upstream Patch):**
   - Introduce minimal `ContentProcessSpawner` hook in `servo-constellation::sandboxing` (replacing hardcoded `std::process::Command::new(current_exe()).spawn()` on Windows).
   - Spawn content processes suspended via `CreateProcessAsUserW` with **Windows `AppContainer`** (no `internetClient`, no user-dir ACLs) + `WindowsJobObject` + `SetProcessMitigationPolicy`.
   - **Release Blocker:** Automated Win32 audit test must assert `is_app_container == true`, child-spawn denied, and arbitrary user file read returns `ERROR_ACCESS_DENIED (5)`.
5. **13.1.4 — Low-RAM Guardrails (8 GB Target):**
   - Add 3-state tab lifecycle (`Active` → `Throttled` → `Suspended/Discarded` dropping `WebView`).
   - Hook Windows `CreateMemoryResourceNotification(LowMemoryResourceNotification)` + bounded decoded-image cache (`128 MB`).
   - Investigate and fix the `2` content-processes-per-tab behavior observed in `servo_mp_*.json`.
