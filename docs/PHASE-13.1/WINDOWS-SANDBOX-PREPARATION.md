# Helix Browser — Phase 13.1 Milestone 13.1.9: Windows Sandbox Preparation (Phase 13.2 Plan)

- **Date:** `2026-12-24`
- **Status:** **PREPARATION ONLY — Gate `G7` IS NOT SOLVED in Phase 13.1.**
- **Audited Sources:**
  - `servo-constellation-0.9.0/sandboxing.rs` (lines 1–300)
  - `servo-constellation-0.9.0/event_loop.rs` (lines 1–219)
  - `servo-constellation-0.9.0/process_manager.rs` (lines 1–81)
  - `crates/helix-sandbox/src/windows_sandbox.rs` (lines 1–307, ADR-0040)

---

## 1. Current Security Reality (Honest Baseline)

- In **`servo = "=0.9.0"`**, `sandboxing.rs:157-180` on Windows unconditionally calls `process::Command::new(path_to_self)` and returns `Process::Unsandboxed(child)`.
- `content_process_sandbox_profile()` (`sandboxing.rs:141-144`) logs `"Sandboxed multiprocess is not supported on this platform."` and exits `1` on Windows because `gaol` lacks a Windows backend.
- In Phase 13.1, default `helix-servo.exe` runs `multiprocess = false` (in-process script threads for memory/startup predictability while `G7` is open). Passing `--multiprocess` / `-M` spawns **unsandboxed** `Medium (0x2000)` child processes.
- Therefore, **untrusted public browsing is NOT sandbox-hardened until Phase 13.2 completes Windows `AppContainer` + Job Object integration.**

---

## 2. `ContentProcessSpawner` Integration Point

`servo 0.9.0` does **not** expose a public `ContentProcessSpawner` trait on `ServoBuilder` or `Constellation`. Phase 13.2 requires **one** of two clean mechanisms (no silent hacks):

1. **Preferred (Minimal Upstream PR / Maintained Patch):**
   Add a trait in `servo-constellation`:
   ```rust
   pub trait ContentProcessSpawner: Send + Sync {
       fn spawn_content_process(
           &self,
           executable: &Path,
           args: &[OsString],
           env: &[(OsString, OsString)],
       ) -> std::io::Result<SpawnedProcess>;
   }
   ```
   Pass it via `ServoBuilder::content_process_spawner(...)` into `InitialConstellationState` so `sandboxing::spawn_multiprocess` invokes Helix's Windows spawner instead of `Command::new(path_to_self).spawn()`.
2. **Existing Helix Reuse:**
   Implement `ContentProcessSpawner` inside `crates/helix-sandbox` (the **sole** crate permitted audited `unsafe` Win32 FFI under `ADR-0040`), keeping `#![forbid(unsafe_code)]` intact on `helix-servo-shell`.

---

## 3. Process Creation Lifecycle (Verified from `sandboxing.rs` & `event_loop.rs`)

1. `Constellation` calls `EventLoop::spawn(self, is_private)` (`event_loop.rs:53`).
2. When `opts::get().multiprocess == true`, `EventLoop::spawn_in_process` creates two IPC channels (`background_hang_monitor`, `lifeline`) and packs `UnprivilegedContent::ScriptEventLoop(NewScriptEventLoopProcessInfo { ... })`.
3. `sandboxing::spawn_multiprocess` creates `IpcOneShotServer::<IpcSender<UnprivilegedContent>>::new()`, returning `(server, token)`.
4. `setup_common` (`sandboxing.rs:258-269`) sets:
   - Required CLI arguments: `--content-process <token>`
   - Inherited environment variables: `RUST_BACKTRACE`, `RUST_LOG` (nothing else explicitly copied by Servo!)
5. Parent calls `server.accept()`, receives the child's `IpcSender<UnprivilegedContent>`, and sends `content`.
6. Parent registers `(lifeline_receiver, Process)` in `ProcessManager`.
7. Child entrypoint detects `--content-process <token>` and calls `servo::run_content_process(token)` (**must** be wired into `helix-servo/src/main.rs` before enabling `-M` in production!).

---

## 4. Handle & Environment Inheritance

- **Environment:** Pass a stripped minimal environment (`SystemRoot`, `WINDIR`, `RUST_BACKTRACE`, `RUST_LOG`, and explicit `TEMP`/`TMP` only if required). Do **not** inherit arbitrary user credentials, tokens, or `PATH` entries.
- **Handles:** Create processes with `bInheritHandles = TRUE` **ONLY** combined with `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` (explicit allowlist of any IPC pipe handles). Never allow blanket handle inheritance.
- **Note on `ipc-channel` on Windows:** Audit whether `ipc_channel`'s Windows backend uses named pipes (no handle inheritance needed) or inheritable handles during `IpcOneShotServer::accept()` before applying `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`.

---

## 5. Windows `AppContainer` Requirements & Capabilities

| Setting | Target Value for Content Processes |
|---|---|
| Profile SID | Dedicated per-browser `CreateAppContainerProfile("Helix.WebContent", ...)` (or low-privilege derived SID) |
| Integrity Level | `Low` / `AppContainer` (`is_app_container == true` verified via `GetTokenInformation(TokenIsAppContainer)`) |
| `SECURITY_CAPABILITIES` | `Capabilities = NULL`, `CapabilityCount = 0` (**zero** `internetClient`, **zero** `privateNetworkClientServer`, **zero** `removableStorage`, **zero** `documentsLibrary`) |
| Job Object (`helix-sandbox`) | `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, `JOB_OBJECT_LIMIT_ACTIVE_PROCESS = 1`, `JOB_OBJECT_LIMIT_PROCESS_MEMORY` (configurable budget), `JOBOBJECT_BASIC_UI_RESTRICTIONS` |
| Process Mitigations | `ProcessStrictHandleCheckPolicy`, `ProcessChildProcessPolicy` (`NoChildProcessCreation`), `ProcessImageLoadPolicy` (prefer system/signed DLLs, block remote images) |
| `bInheritHandles` | Restricted via `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` |

---

## 6. Filesystem & Network Restrictions

- **Filesystem:** `AppContainer` denies access to user profile directories (`Desktop`, `Documents`, `Downloads`, `%APPDATA%`, SSH keys, browser profiles) by default. Grant **read-only** RX ACL strictly to the Helix installation directory (`helix-servo.exe` + required resources) and Windows Fonts (`%WINDIR%\Fonts`). **Zero** write access outside a scoped temp directory if strictly required.
- **Network:** With `CapabilityCount = 0` (no `internetClient` / `internetClientServer` / `privateNetworkClientServer`), Windows Filtering Platform blocks content processes from opening arbitrary TCP/UDP sockets directly. All fetches remain brokered through the privileged browser/network process over IPC (`ResourceThreads` in Servo).
- **Important Caveat:** Do **not** grant `internetClient` to content processes as a shortcut — verify that Servo's `net` thread remains strictly in the browser process.

---

## 7. Failure & Crash Recovery

- `ProcessManager` monitors the `lifeline_receiver` channel (`process_manager.rs:58-79`).
- When a content process crashes or is killed by Job Object OOM:
  1. `Constellation` removes the process and notifies `WebViewDelegate::notify_crashed(webview, reason, backtrace)`.
  2. `helix-servo-shell` marks the affected tab as `TabLoadStatus::Failed("renderer crashed: ...")`, increments `crash_count`, keeps the Helix window and all other tabs alive, and offers reload recovery without losing tab history.
- Phase 13.2 must also verify `wait()` on Windows sandboxed `Process::Sandboxed(pid)` (currently a `TODO` stub in `process_manager.rs:30-33`).

---

## 8. Phase 13.2 Implementation Checklist

1. Wire `--content-process <token>` → `servo::run_content_process(token)` in `helix-servo/src/main.rs` (plus `apply_renderer_self_hardening()` immediately before JS executes).
2. Add minimal `ContentProcessSpawner` hook to `servo-constellation` (upstream PR or tracked minimal patch with ADR).
3. Extend `crates/helix-sandbox` with `CreateAppContainerProfile`, `UpdateProcThreadAttribute(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES | PROC_THREAD_ATTRIBUTE_HANDLE_LIST)`, and `CreateProcessW(EXTENDED_STARTUPINFO_PRESENT)`.
4. Add automated security tests proving inside a live spawned content process:
   - `GetTokenInformation(TokenIsAppContainer) == true`.
   - Direct file read of `%USERPROFILE%\Documents` fails (`ACCESS_DENIED`).
   - Direct outbound TCP socket creation fails.
   - Child process spawn fails (`NoChildProcessCreation`).
   - Kill-on-job-close terminates orphaned workers when the browser exits.
5. Do **not** run content processes elevated; abort startup if unexpectedly running with `Administrator` integrity in production mode.
