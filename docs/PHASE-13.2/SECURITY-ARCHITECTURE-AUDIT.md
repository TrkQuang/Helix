# Helix Browser — Phase 13.2 Milestone 13.2.0: Security Architecture Audit

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-13.2-windows-appcontainer` (from Phase 13.1 commit `7c0b6dd`)
- **Engine:** `servo = "=0.9.0"` (unchanged)
- **IPC Transport:** `ipc-channel = "0.23.2"` (audited directly from Cargo cache)
- **Host OS:** Windows 11 x64 (`Microsoft Windows NT 10.0.26300.0`), non-elevated (`IsAdmin = False`)

---

## 1. Exact 9-Stage Servo `0.9.0` Process Lifecycle (Source-Verified)

| Stage | Exact Location | Behavior |
|---|---|---|
| **1. Browser init** | `crates/helix-servo-shell/src/main.rs` | Parses CLI flags, installs `aws-lc-rs` crypto provider, runs as Medium (`0x2000`) non-elevated Browser process outside AppContainer. |
| **2. Servo init** | `servo-0.9.0/servo.rs` (`ServoBuilder::build`) | Starts `Paint`, `Net` (`new_resource_threads` — runs inside the **Browser process**!), `Storage`, `SystemFontService`, and `Constellation`. |
| **3. WebView creation** | `servo-constellation-0.9.0/constellation.rs:3475-3525` | `handle_new_top_level_browsing_context` inserts `ConstellationWebView` and calls `new_pipeline` with `LoadData::new_for_new_unrelated_webview(url)`. |
| **4. Content-process creation** | `servo-constellation-0.9.0/event_loop.rs:106-168` → `sandboxing.rs:155-180` | Only when `cfg!(feature = "multiprocess") && opts.multiprocess`. Creates `IpcOneShotServer`, spawns `env::current_exe()` with `--content-process <token>` and returns **`Process::Unsandboxed(child)`** on Windows. |
| **5. `about:blank` → HTTP(S)** | `constellation.rs:890-985` (`get_event_loop_for_new_pipeline`) | `about:blank` yields `registered_domain_name = None`, bypassing cache and spawning Process #1. Navigating to an HTTP(S) origin resolves `Some(host)`, misses the cache, and spawns Process #2 while `about:blank` can retain its `Rc<EventLoop>`. |
| **6. IPC initialization** | `servo-0.9.0/servo.rs:1438-1455` + `sandboxing.rs:162-177` | Child connects to `IpcSender::connect(token)`, sends its `UnprivilegedContent` sender, receives `NewScriptEventLoopProcessInfo` (including `constellation_to_script_receiver`, `script_to_constellation_sender`, `resource_threads`, `storage_threads`, `system_font_service`), initializes `opts`/`prefs`, and calls `create_sandbox()` (which **panics** on Windows if `opts.sandbox == true`!). |
| **7. Renderer termination** | `servo-constellation-0.9.0/process_manager.rs:58-79` | Monitors `lifeline_receiver`; on disconnect, removes process, unregisters memory reporter, and calls `process.wait()`. |
| **8. Renderer restart** | `crates/helix-servo-shell/src/engine.rs` | On `notify_crashed`, Helix marks the tab `TabLoadStatus::Failed`, increments `crash_count`, preserves sibling tabs, and enforces bounded restart using the **same** AppContainer policy. |
| **9. Browser shutdown** | `engine.rs::shutdown()` | Drops all `WebView`s, spins once, drops `Servo` & `SoftwareRenderingContext`, waits on all tracked child processes (zero orphans). |

---

## 2. Two Verified Upstream Windows AppContainer Blockers

### Blocker 1 — No `ContentProcessSpawner` Hook in `servo-constellation-0.9.0`
- `sandboxing.rs:155-180` unconditionally executes `std::process::Command::new(path_to_self).spawn()` and wraps the result in `Process::Unsandboxed(child)`.
- `sandboxing.rs:141-144` stubs `content_process_sandbox_profile()` to log an error and `process::exit(1)`.
- `servo-0.9.0/servo.rs:1532-1534` panics unconditionally on Windows if `opts.sandbox == true`.
- **Conclusion:** Passing `opts.sandbox = true` cannot work without a hook. A minimal, surgical patch to `servo-constellation-0.9.0` adding `ContentProcessSpawner` + `SandboxedProcessHandle` + `set_content_process_spawner` lets Helix keep `opts.sandbox = false` for Servo's `gaol` path while enforcing genuine Windows **AppContainer** at process creation (`STARTUPINFOEXW`) plus self-hardening (`apply_renderer_self_hardening()`) before `servo::run_content_process(token)`.

### Blocker 2 — `ipc-channel-0.23.2` Windows Transport Incompatible with AppContainer
Direct inspection of `ipc-channel-0.23.2/src/platform/windows/mod.rs` revealed **three** kernel-level incompatibilities:
1. **NULL pipe DACL (`line 154`):** `CreateNamedPipeA(..., None)` creates pipes with the default creator DACL. A `Low` / `AppContainer` (`S-1-15-2-...`) client receives **`ERROR_ACCESS_DENIED (5)`** on `CreateFileA`.
2. **Child → Browser `OpenProcess(PROCESS_DUP_HANDLE)` (`lines 273, 1349`):** `OsIpcSender::send` and `OutOfBandMessage::recover_handles` call `OpenProcess(PROCESS_DUP_HANDLE, false, server_pid)`. Windows strictly forbids an AppContainer process from opening a handle with `PROCESS_DUP_HANDLE` to a Medium Browser process.
3. **Transferred receiver PID confusion (`lines 1335-1352`):** When Browser sends a transferred `OsIpcReceiver` (such as `constellation_to_script_receiver`) to Child, `GetNamedPipeServerProcessId` still returns `browser_pid` (the original creator) rather than `child_pid`.

---

## 3. Why Zero-Network AppContainer (`CapabilityCount = 0`) Is Viable

Verified from `servo-0.9.0/servo.rs` and `servo-constellation-0.9.0/event_loop.rs`:
- All HTTP/HTTPS/DNS/TLS networking (`net::resource_thread::new_resource_threads`) executes in the **Browser process** outside the AppContainer.
- Content processes receive only serialized `ResourceThreads` IPC senders (`GenericSender`), so **content processes do NOT need `internetClient`, `internetClientServer`, or `privateNetworkClientServer`**.
- **Security win:** Setting `CapabilityCount = 0` ensures Windows Filtering Platform blocks compromised renderers from making direct TCP/UDP/LAN/localhost connections while normal HTTPS browsing through Servo continues seamlessly.

---

## 4. Duplicate Child-Process Finding (`-M` Mode)

- Reconfirmed in `constellation.rs:890-985, 3475-3525`:
  - `WebViewBuilder::url(target)` passes the destination directly into `LoadData::new_for_new_unrelated_webview(url)`, avoiding an unnecessary `about:blank` step on initial creation!
  - Opening `about:blank` first and then calling `webview.load(https_url)` **does** spawn two event-loop processes (`registered_domain_name = None` → `Some(host)`).
  - Phase 13.2 keeps direct `WebViewBuilder::url(parsed)` (from Phase 13.1 `ensure_webview_for_tab`) and measures exact 1-tab and 10-tab child-process counts in `SERVO-SPAWNER-INTEGRATION.md` and `MEMORY-OVERHEAD-REPORT.md`.

---

## 5. Existing Helix Security Assets Reused

| Crate | Policy | Reused For |
|---|---|---|
| `helix-sandbox` | `#![deny(unsafe_code)]` (sole Win32 FFI crate, ADR-0040) | `WindowsJobObject`, `apply_renderer_self_hardening()`, `query_current_process_memory()`, extended with `AppContainerProfile`, `AppContainerProcessSpawner`, and `inspect_process_sandbox()`. |
| `helix-security` | `#![forbid(unsafe_code)]` | Origin/Site, CORS, CSP, PNA, `RendererCapabilities`. |
| `helix-ipc` | `#![forbid(unsafe_code)]` | `BrokerCapabilityGate`, framed `HLXI` v1 reference & IPC negative tests. |
| `helix-servo-shell` | `#![forbid(unsafe_code)]` | Standalone sub-workspace hosting `helix-servo.exe` and the two tracked local patches. |
