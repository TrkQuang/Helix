# Phase 13.2 — IPC Security Report (Milestone 13.2.5)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.2-windows-appcontainer`  
**Scope:** Patched `ipc-channel 0.23.2` (`crates/helix-servo-shell/patches/ipc-channel-0.23.2.diff`) + `servo-constellation 0.9.0` (`crates/helix-servo-shell/patches/servo-constellation-0.9.0.diff`)  
**Zero new external crates:** `windows 0.62` was already in `crates/helix-servo-shell/Cargo.lock`; only feature `"Win32_Security_Authorization"` was enabled.

---

## 1. Upstream Windows AppContainer IPC Blockers (Validated Against Source)

| # | Source Location | Upstream Behavior | Security / Runtime Failure Under AppContainer |
|---|---|---|---|
| 1 | `ipc-channel-0.23.2/src/platform/windows/mod.rs:154` | `CreateNamedPipeA(..., None)` uses default NULL `SECURITY_ATTRIBUTES`. | Low-IL `AppContainer` content process receives `ERROR_ACCESS_DENIED (5)` connecting to bootstrap/channel pipes. |
| 2 | `ipc-channel-0.23.2/src/platform/windows/mod.rs:273, 1349` | `OpenProcess(PROCESS_DUP_HANDLE, false, server_pid)` called by sender to push OOB handles. | `AppContainer` child cannot open Medium-IL Browser process (`ERROR_ACCESS_DENIED`). |
| 3 | `ipc-channel-0.23.2/src/platform/windows/mod.rs:1335-1352` | `GetNamedPipeServerProcessId` returns `browser_pid` for receivers created in Browser and transferred to Child. | Browser misroutes OOB handles to itself instead of the owning content process PID. |

---

## 2. Helix Security Design (Minimal Local Patch)

### 2.1 Exact-SID Named-Pipe Security Descriptor & `LOCAL` Namespace Isolation

- API: `ipc_channel::set_windows_pipe_appcontainer_sid(Option<String>) -> Result<(), String>`.
- **Hard rejection:** refuses `S-1-15-2-1` (`ALL APPLICATION PACKAGES`) and any SID not matching `^S-1-15-2-[0-9-]+$`.
- SDDL applied on every Browser `CreateNamedPipeA`:
  ```text
  D:(A;;GA;;;OW)(A;;GRGW;;;<exact-helix-sid>)S:(ML;;NW;;;LW)
  ```
  - **DACL:** Owner (`OW`) gets `GA`; **only** the exact Helix Renderer `AppContainer` SID gets `GRGW` (no read-control, no write-DAC, no other package SIDs).
  - **SACL:** Low Mandatory Label (`LW`) with `NW` allows the Low-IL `AppContainer` process to open the duplex pipe while preserving isolation from other `AppContainer` packages and Untrusted-IL callers.
  - Empirically verified on Windows 11 build 26300 as non-admin (`okSd=True errSd=0 srvValid=True errPipe=0`).
  - `bInheritHandle = false` on all created pipes (no accidental inheritance).
  - `PIPE_REJECT_REMOTE_CLIENTS` preserved (local-only IPC).
- **Content-process `\\.\pipe\LOCAL\` namespace (`set_windows_use_local_pipe_namespace(true)`):**
  - First live `-M` run proved Windows denies `CreateNamedPipeA("\\.\pipe\rust-ipc-...")` inside a zero-capability `AppContainer` (`servo.rs:1439` → `0x80070005 Access is denied`).
  - Empirical probe proved `CreateNamedPipeA("\\.\pipe\LOCAL\rust-ipc-...")` succeeds (`srv=OK cli_h=628 cli_err=0`) and maps into the kernel-isolated `AppContainerNamedObjects\<SID>` namespace.
  - `make_connect_pipe_name` keeps `IpcSender::connect(token)` pointed at the Browser's global `\\.\pipe\rust-ipc-<token>` bootstrap server (`IpcOneShotServer`), while all child-created channels stay isolated inside `AppContainerNamedObjects\<SID>`.

### 2.2 Transferred Receiver & Sender Ownership Tracking

- `get_pipe_name_key(HANDLE)` queries `GetFileInformationByHandleEx(FileNameInfo)` (verified returning `\rust-ipc-<uuid>`).
- `TRANSFERRED_RECEIVER_PID: Mutex<HashMap<String, u32>>` records `pipe_key -> child_pid` when Browser transfers an `OsIpcReceiver` to a child process, fixing `GetNamedPipeServerProcessId` returning `browser_pid`.
- `TRANSFERRED_SENDER_PIDS: Mutex<HashMap<String, HashSet<u32>>>` records `pipe_key -> {child_pid...}` when Browser transfers an `OsIpcSender` to a child process.

### 2.3 Authenticated Broker-Pull OOB Handle Transfer

- `OutOfBandMessage` adds `pull_from_sender: bool` (included in both `Serialize` and `Deserialize`).
- When a sender receives `ERROR_ACCESS_DENIED` on `OpenProcess(PROCESS_DUP_HANDLE, false, target_pid)`, it switches to `TargetProcess::BrokerPull`:
  - Sets `oob.pull_from_sender = true` and `oob.target_process_id = *CURRENT_PROCESS_ID`.
  - Duplicates shared-memory handles locally before listing them so Browser's `DUPLICATE_CLOSE_SOURCE` does not invalidate the child's active mapping.
  - Leaves transferred channel/big-data handles open in its handle table for the Browser to pull and close atomically.
- On receipt, `OutOfBandMessage::pull_handles_from_peer(pipe_handle)` **fails closed with `ERROR_ACCESS_DENIED`** unless `sender_pid` matches:
  1. `GetNamedPipeClientProcessId(pipe_handle) == sender_pid` (`sender_pid != current_pid`), OR
  2. `GetNamedPipeServerProcessId(pipe_handle) == sender_pid` (`sender_pid != current_pid`), OR
  3. `TRANSFERRED_SENDER_PIDS[pipe_key]` contains `sender_pid`.
- Once verified, Browser duplicates each listed handle using `DUPLICATE_CLOSE_SOURCE | DUPLICATE_SAME_ACCESS`.
- Spoofed `target_process_id` claims in untrusted messages are rejected before `OpenProcess` is ever called.

### 2.4 Handle Inheritance Policy

- `AppContainerProcessSpawner` sets `bInheritHandles = FALSE` when `inherited_handles` is empty (the default for Servo content processes).
- When non-empty, `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` restricts inheritance strictly to the explicit allowlist.

### 2.5 Fail-Closed Spawner Contract (`servo-constellation-0.9.0`)

- `servo_constellation::set_content_process_spawner` registers `HelixAppContainerSpawner`.
- When registered, `spawn_multiprocess` **never** falls back to `Command::new().spawn()`.
- Any spawn error returns `IpcError::Io(ErrorKind::PermissionDenied, err)`.
- Any `server.accept()` or `sender.send()` failure immediately invokes `handle.terminate()`.
