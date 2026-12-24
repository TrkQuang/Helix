# Helix Engine — Phase 13.0 Windows Sandbox Feasibility Report

- **Date:** `2026-12-24`
- **Source Audited:** `servo/servo` `v0.9.0` `components/constellation/sandboxing.rs` & `process_manager.rs`
- **Live Test Tool:** `scratch\phase13.0-servo-gate\token_and_dll_audit.py` (Win32 `OpenProcessToken`, `GetTokenInformation`, `IsProcessInJob`, `IsTokenRestricted`)

---

## 1. Verified Facts — Upstream Servo `v0.9.0` Windows Process Model
In `components/constellation/sandboxing.rs`:
- `#[cfg(target_os = "windows")] pub fn content_process_sandbox_profile()` logs:
  `log::error!("Sandboxed multiprocess is not supported on this platform."); process::exit(1);`
- `#[cfg(target_os = "windows")] pub fn spawn_multiprocess()` **hardcodes**:
  `process::Command::new(env::current_exe()).spawn()` and returns **`Process::Unsandboxed(child)`**.
- **Critical Architectural Gap:** `ServoBuilder` exposes **NO embedder `ContentProcessSpawner` hook** to override how Windows content processes are created (`CreateProcessAsUserW` / `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES` / Job Object attach **cannot** be injected from outside Servo without patching upstream `servo-constellation`).

## 2. Experimental Observations — Live Win32 Token Audit of `servoshell.exe -M`
Running `servoshell.exe -M --temporary-storage --window-size=1024x640 https://example.com`:

| Process | PID | Integrity Level | `IsAppContainer` | `IsTokenRestricted` | `IsProcessInJob` | Loaded EOL OpenSSL 1.1.x? |
|---|---:|---|---|---|---|---|
| **Parent (`servoshell.exe`)** | `21596` | **`Medium (0x2000)`** | **`false`** | **`false`** | `true`¹ | No (11 core GStreamer DLLs) |
| **Child (`--content-process`)** | **`11488`** | **`Medium (0x2000)`** | **`false`** | **`false`** | `true`¹ | **YES (`libcrypto-1_1-x64.dll`, `libssl-1_1-x64.dll`, `avcodec-59.dll`, ...)** |

> ¹ `IsProcessInJob == true` is inherited from the parent host/agent process environment — `servo-constellation::sandboxing` creates **zero** Job Objects on Windows.

**Conclusion:** Having `crates/helix-sandbox` in our workspace does **NOT** sandbox Servo. Today, untrusted JavaScript/HTML/GStreamer inside Servo's `--content-process` runs at **full Medium Integrity user privilege** with zero AppContainer or restricted-token isolation.

---

## 3. Security Property Matrix

| Security Property | Upstream Servo `v0.9.0` (Windows) | Helix Phase 11 `helix-sandbox` (`renderer-worker`) | Required for Public Release |
|---|---|---|---|
| **Renderer cannot read arbitrary user files** | **VULNERABLE** (Medium IL, unrestricted token) | **UNVERIFIED / PARTIAL** (`AppContainer` deferred) | **`AppContainer` + zero user-dir ACLs** |
| **Renderer cannot access unrelated processes** | **VULNERABLE** (Medium IL) | **PARTIAL** (Job Object UI restrictions) | **`AppContainer` + Low/Untrusted IL + `StrictHandleCheck`** |
| **Renderer cannot spawn child processes** | **VULNERABLE** (no Job Object / mitigation policy) | **VERIFIED** (`ActiveProcessLimit=1` + `ProcessChildProcessPolicy`) | **Verified** via `helix-sandbox` |
| **Renderer cannot bypass network policy** | **VULNERABLE** (unrestricted winsock; no brokered gate) | **VERIFIED** at `helix-ipc` broker (`file://` / PNA gate) | **`AppContainer` (no `internetClient` cap!) + brokered fetch** |
| **IPC rejects unauthorized clients** | **UNVERIFIED** (`ipc-channel` named-pipe token ACLs not audited) | **VERIFIED** (`HLXI` v1 validation + `BrokerCapabilityGate`) | **Explicit pipe DACL / capability handshake** |
| **Browser shell holds least privilege** | **VULNERABLE** (single-process/parent shares user token) | **PARTIAL** (shell keeps normal user token) | **Separate broker/GPU/media/renderer privileges** |

---

## 4. Feasible Windows Sandbox Implementation Path (Gate `G7`)
A real, Chromium-grade Windows sandbox for Servo is **technically feasible**, using existing Helix `helix-sandbox` (`windows-sys 0.61.2`) primitives, **but requires one minimal upstream patch/PR to `servo-constellation::sandboxing`**:

1. **Inject `ContentProcessSpawner` Trait into `ServoBuilder` / `Constellation`:** Allows the embedder (Helix Shell) to spawn `--content-process <token>` instead of hardcoded `std::process::Command::new(current_exe()).spawn()`.
2. **Spawn Content Processes Suspended via `CreateProcessW` / `CreateProcessAsUserW`:**
   - Attach **`WindowsJobObject`** (`KILL_ON_JOB_CLOSE`, `ActiveProcessLimit=1`, `ProcessMemoryLimit`, `BasicUIRestrictions`).
   - Apply **`PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY`** (`ProcessChildProcessPolicy`, `ProcessStrictHandleCheckPolicy`, `ProcessImageLoadNoRemotePolicy`).
   - Attach **`PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`** with a dedicated **Windows `AppContainer`** SID (zero `internetClient`, zero filesystem caps beyond explicit read-only font/resource ACLs).
   - Resume child thread only after sandbox & Job attachment succeed.
3. **Eliminate EOL OpenSSL 1.1.x & GStreamer from Content Processes:** Strip `media-gstreamer` out of the script/content process (run media decoding in a separate sandboxed helper if enabled).
4. **Hard Blocking Condition Before Any Public Release:** Never ship Servo on Windows in `-M` mode without verifying via live Win32 token audit that `is_app_container == true`, `in_job_object == true`, child-spawn fails, and arbitrary user-file read returns `ERROR_ACCESS_DENIED (5)`.

## 5. Gate `G7` Verdict: **`CONDITIONAL`**
Technically feasible without rewriting Servo's core — **strictly gated** on adding a minimal `ContentProcessSpawner` hook (upstream PR or maintained LTS patch) plus full `AppContainer` implementation in `helix-sandbox` before any public release.
