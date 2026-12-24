# Phase 13.2 — Servo Spawner Integration Report (Milestone 13.2.4)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.2-windows-appcontainer`  
**Servo Version:** `=0.9.0` (unchanged)  
**Toolchain:** `rustc 1.99.1-x86_64-pc-windows-msvc` / VS 2022 Build Tools `17.14.38010.16` / LLVM `23.1.7`

---

## 1. Local Reproducible Patches (Zero New External Crates)

| Crate | Patch Diff | Purpose |
|---|---|---|
| `servo-constellation 0.9.0` | `crates/helix-servo-shell/patches/servo-constellation-0.9.0.diff` | Adds `SandboxedProcessHandle`, `ContentProcessSpawner`, `set_content_process_spawner()`, `Process::CustomSandboxed` (fail-closed: never falls back to unsandboxed spawn when registered); adds 2s bounded shutdown timeout in `Constellation::handle_request()` so a hard-killed content process cannot deadlock Browser teardown (resolving upstream `TODO` at `constellation.rs:2782`). |
| `ipc-channel 0.23.2` | `crates/helix-servo-shell/patches/ipc-channel-0.23.2.diff` | Adds `set_windows_pipe_appcontainer_sid(Option<String>)` (exact-SID SDDL `D:(A;;GA;;;OW)(A;;GRGW;;;<sid>)S:(ML;;NW;;;LW)`, rejects `S-1-15-2-1`), `set_windows_use_local_pipe_namespace(bool)` (routes child-created pipes to `\\.\pipe\LOCAL\` / `AppContainerNamedObjects\<SID>`), `TRANSFERRED_RECEIVER_PID`/`TRANSFERRED_SENDER_PIDS`, and `GetNamedPipeClientProcessId`-verified Broker-Pull OOB handle transfer. Enables `Win32_Security_Authorization` on already-locked `windows 0.62`. |

`crates/helix-servo-shell` retains `#![forbid(unsafe_code)]`. All Win32 FFI resides exclusively in `crates/helix-sandbox` (`#![deny(unsafe_code)]`) and the minimal `ipc-channel` patch.

---

## 2. Binary DLL Audit (`dumpbin /dependents`)

Target: `crates/helix-servo-shell/target/x86_64-pc-windows-msvc/debug/helix-servo.exe`

- Total imported DLLs: **35** (Windows OS system DLLs + MSVC CRT / `api-ms-win-crt-*` only).
- **Forbidden DLLs:** **0** (no GStreamer, no FFmpeg, no OpenSSL 1.1.x, no Chromium/CEF/WebView2).

---

## 3. Live `-M` AppContainer Process Topology (1 Tab vs 10 Tabs)

Because `helix-servo-shell` passes target URLs directly to `WebViewBuilder::url(...)` instead of loading `about:blank` first, the Phase 13.1 duplicate `about:blank` child-process spawn is eliminated:

| Scenario | Tabs | WebViews | Shared `RenderingContext` | Content PIDs Spawned | `sandbox_verified_count` | Result |
|---|---:|---:|---:|---:|---:|---|
| `https://example.com/` | 1 | 1 | 1 | 1 (`[17696]`) | 1 | `complete` (`"Example Domain"`), `init_ms=571.22`, `first_render_ms=588`, `EXIT=0` |
| 10 real HTTPS tabs (3 origins: `example.com`, `example.org`, `example.net`) | 10 | 10 | 1 | 10 | 10 | 10/10 `complete` (`"Example Domain"`), `init_ms=1506.95`, `first_render_ms=718`, `EXIT=0` |

Browser process private memory at 10-tab exit was `264.26 MB` (`143.51 MB` WS). Full **Browser + all content processes** sums are recorded in `MEMORY-OVERHEAD-REPORT.md`.

---

## 4. Fail-Closed Guarantees

1. `ServoShell::new` refuses `enable_multiprocess && !enable_sandbox && !allow_unsandboxed_dev_only`.
2. `opts.sandbox` stays `false` solely to bypass Servo `0.9.0`'s panicking Windows `gaol` path (`servo.rs:1532`); Helix enforces Windows `AppContainer` via `HelixAppContainerSpawner` and child-side `apply_renderer_self_hardening()` before `servo::run_content_process(token)`.
3. Immediately after spawning each child, `HelixAppContainerSpawner` calls `inspect_sandbox()` and **terminates the child + returns `Err`** if `is_app_container != true`, SID mismatches, integrity `!= Low (0x1000)`, capabilities non-empty, or `in_job_object != true`.
4. `servo-constellation::spawn_multiprocess` never falls back to `Command::new().spawn()` when a spawner is registered.
5. `handle.terminate()` runs immediately if `server.accept()` or `sender.send(content)` fails after child creation.

---

## 5. Known Upstream Servo `0.9.0` `-M` Site Compatibility Note

- `https://www.iana.org/domains/reserved` hangs under Servo `0.9.0 -M` **both with AppContainer and with `--no-sandbox-dev-only`** (`exited=False leftover=2` on `5tab_NoSandbox` and `1tab IANA_EXITED=False`), confirming it is an upstream Servo `0.9.0` multiprocess issue unrelated to `AppContainer` sandboxing.
- `sandbox_crash_recovery.rs` and `phase13_2_bench.ps1` therefore use `https://example.org/` instead, and `iana.org` is tracked honestly as a site compatibility limitation.
