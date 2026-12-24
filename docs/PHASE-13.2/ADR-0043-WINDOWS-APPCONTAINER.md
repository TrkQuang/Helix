# ADR-0043: Windows AppContainer Content-Process Isolation via `helix-sandbox` & Minimal Local Servo/IPC Patches

- **Date:** `2026-12-24`
- **Status:** Accepted (Phase 13.2)
- **Extends:** `ADR-0040` (sole Win32 FFI crate `helix-sandbox`), `ADR-0042` (`helix-servo-shell` sub-workspace)
- **Audit Evidence:** [SECURITY-ARCHITECTURE-AUDIT.md](SECURITY-ARCHITECTURE-AUDIT.md), [WINDOWS-API-RESEARCH.md](WINDOWS-API-RESEARCH.md)

## Context

In `servo = "=0.9.0"`, Windows multiprocess (`-M`) always spawns unsandboxed `Medium (0x2000)` child processes (`servo-constellation-0.9.0/sandboxing.rs:155-180`), and `ipc-channel-0.23.2` creates named pipes with default NULL DACLs while requiring `OpenProcess(PROCESS_DUP_HANDLE)` toward the Browser process — both incompatible with Windows AppContainer (`Low` / `S-1-15-2-...`).

## Decision

1. **Isolate all AppContainer Win32 FFI inside `crates/helix-sandbox` (`#![deny(unsafe_code)]`):**
   - `AppContainerProfile`: creates/reuses stable profile `"Helix.WebContent.Renderer.v1"` with **`CapabilityCount = 0`** (zero `internetClient`, zero `privateNetworkClientServer`), validates SID, tracks active child count to forbid premature profile deletion, and applies minimal explicit ACLs (RX-only on executable, RW only on dedicated scoped `temp`/`cache` dirs).
   - `AppContainerProcessSpawner`: spawns child processes via `STARTUPINFOEXW` + `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES` + optional `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` (zero blanket handle inheritance) + `CREATE_SUSPENDED` → `AssignProcessToJobObject` → `ResumeThread`. Fail-closed: terminates immediately if Job assignment fails.
   - `token_inspect`: independent `GetTokenInformation` / `IsProcessInJob` / `GetProcessMitigationPolicy` verifier.
   - Keep `#![forbid(unsafe_code)]` strictly intact across `helix-servo-shell` and all other 18 crates.

2. **Apply two minimal, tracked `[patch.crates-io]` patches solely inside `crates/helix-servo-shell/patches/`:**
   - **`servo-constellation-0.9.0`:** Add `SandboxedProcessHandle`, `ContentProcessSpawner`, and `set_content_process_spawner()` hook inside `sandboxing.rs` + `Process::CustomSandboxed` in `process_manager.rs`. **Fail-closed:** if a spawner is registered and fails, return `Err(IpcError::Io)` — never fall back to `Process::Unsandboxed`.
   - **`ipc-channel-0.23.2`:**
     - Allow explicit AppContainer SID on named-pipe DACLs (`D:(A;;GA;;;OW)(A;;GRGW;;;<sid>)`) via `set_windows_pipe_appcontainer_sid(sid)` — **only** the owning Browser user and the exact Helix AppContainer SID gain pipe access (never `ALL APPLICATION PACKAGES` / `S-1-15-2-1`!).
     - Track transferred `OsIpcReceiver` pipe IDs → target PIDs.
     - Add **Broker-Pull handle transfer**: when an AppContainer child cannot call `OpenProcess(PROCESS_DUP_HANDLE)` on the Medium Browser, it sets `pull_from_sender = true`; the Browser verifies `GetNamedPipeClientProcessId(pipe_handle) == oob.target_process_id` (anti-spoofing!) and atomically pulls handles with `DUPLICATE_CLOSE_SOURCE | DUPLICATE_SAME_ACCESS`.
   - Keep zero modifications to `servo-0.9.0` itself and zero modifications to root `Cargo.lock`.
   - Store unified `.diff` files alongside the patched crates for straightforward upstreaming, review, or removal on future Servo upgrades.

3. **Fail-Closed Multiprocess Policy:**
   - When `--multiprocess` / `-M` is enabled in `helix-servo.exe`, Windows AppContainer isolation is **ON by default**. Any profile, ACL, pipe-DACL, or spawn failure aborts launch rather than silently running unsandboxed.
   - `--no-sandbox-dev-only` exists solely for controlled Phase 13.2.11 overhead measurement and emits an explicit warning.

## Consequences

- **Positive:** Genuine Windows kernel AppContainer (`TokenIsAppContainer = TRUE`, `Low` integrity, `0` capabilities, `0` enabled privileges) around real Servo content processes; zero network sockets directly from renderers; zero Chromium/GStreamer/OpenSSL 1.1.x; minimal auditable diffs.
- **Negative / Trade-offs:** Maintaining two small local `[patch.crates-io]` crates until upstream Servo/ipc-channel accept similar hooks; multiprocess `-M` carries higher RAM than `1P` (quantified in `MEMORY-OVERHEAD-REPORT.md`).
- **Rollback:** Remove `[patch.crates-io]` from `crates/helix-servo-shell/Cargo.toml` and delete `crates/helix-servo-shell/patches/`; revert `crates/helix-sandbox` AppContainer modules if ever superseded.
