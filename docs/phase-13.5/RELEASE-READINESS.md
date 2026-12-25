# Phase 13.5 Milestone 13.5.8 — CLI, Usability & Release Readiness Report

- **Date:** 2026-12-25
- **Branch:** `feature/phase-13.5-rendering-completeness`
- **Binary:** `crates/helix-servo-shell/target/release/helix-servo.exe`

## 1. Release Binary & DLL Audit
- **Size:** `114,426,880` bytes (**`109.13 MB`**), `+30,208 B` (`+0.026%`) vs Phase 13.4 (`109.10 MB`).
- **Build profile:** `opt-level = 3`, `strip = "symbols"`, `lto = "thin"`, `codegen-units = 4`, `panic = "unwind"` (MSVC `1.99.1-x86_64-pc-windows-msvc`).
- **Direct DLL imports (`dumpbin /dependents`):** **`35` OS/CRT DLLs** (listed in `docs/phase-13.5/data/release-dlls.txt`).
  - Chromium / CEF / WebView2 DLLs: **`0`**
  - GStreamer / FFmpeg DLLs: **`0`**
  - OpenSSL 1.1.x DLLs: **`0`** (uses `rustls` + `aws-lc-rs`)
- **Interactive Window Smoke Test:**
  `helix-servo.exe -M --auto-close-ms 3000 https://www.iana.org/domains/reserved`
  -> `exit=0`, `frames=27`, `init_ms=1022.35`, `elapsed_ms=4033.36`, `status=complete`, `title="IANA-managed Reserved Domains"`, `HELIX_LEFTOVER=0`.

## 2. CLI Surface & `--help` Verification
Verified verbatim from `helix-servo.exe --help`:
```text
helix-servo 0.1.0 (servo-engine=true)
Usage: helix-servo [url] [--tab <url>]... [--headless] [--multiprocess|-M]
       [--private] [--no-sandbox-dev-only] [--width W] [--height H]
       [--auto-close-ms MS] [--timeout-ms MS] [--screenshot <file.png>]
       [--metrics-json <file.json>] [--allow-file-root <dir>]
       [--lifecycle-test] [--trace-resources] [--probe-js <expr>]
```

- **`--private` (New in Phase 13.5):** Wired via `DEFAULT_PRIVATE_BROWSING` in `servo-constellation-0.9.0` to Servo's separate `private_resource_threads` and `private_storage_threads`. Live test `private_browsing_cli_isolates_cookies_and_storage` **PASS** (`{"hdr":"NONE","doc":"","ls":null}`).
- **`--screenshot` (Upgraded in Phase 13.5):** Emits `SCREENSHOT_META={...}` JSON with `source`, `capture_ms`, `width`, `height`, `navigation_generation`, and `frame_state`. Fails closed with `SCREENSHOT_ERR=` on genuine timeout/crash.
- **`--help`:** Fixed Phase 13.4 omission of `--lifecycle-test`, `--trace-resources`, and `--probe-js`.

## 3. Distribution & Usability Readiness

| Item | Status | Notes |
|---|---|---|
| Standalone single-exe distribution | **Ready (Internal/Alpha)** | `109.13 MB`, only OS/VC++ CRT DLLs required |
| MSVC VC++ Redistributable dependency | **Documented** | Links `MSVCP140.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll` |
| AppContainer setup on first launch | **Automatic** | `AppContainerProfile::ensure` creates & grants read access to `helix-servo.exe` |
| Private browsing (`--private`) | **Ready** | Verified cookie & `localStorage` isolation |
| Bookmarks / History / Settings UI polish | **Partial** | Core chrome shell functional; downloads UI, file picker, and full DevTools remain deferred |
| Media playback (`<video>`/`<audio>`/MSE/EME) | **Not Ready** | Blocked by upstream Servo `0.9.0` (`servo-media-dummy`) |
| Code signing / MSIX / Auto-updater | **Not Implemented** | Deferred beyond Phase 13.5 |
| Overall Packaging Verdict | **CONDITIONAL (Alpha Preview)** | Suitable for technical preview / testing; not yet consumer-release ready |
