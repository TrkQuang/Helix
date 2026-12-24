# Helix Browser — Phase 13.2 Milestone 13.2.1: Windows Security API Research

- **Date:** `2026-12-24`
- **Target OS:** Windows 11 x64 (`10.0.26300.0`)
- **Bindings Verified:** `windows-sys = "0.61.2"` (`crates/helix-sandbox`), `windows = "0.62"` (`ipc-channel-0.23.2`)

---

## 1. Selected Win32 APIs (Audit Matrix)

| Category | API | Why Needed | Security Implications | Ownership / Cleanup | Failure Modes & Win11 Notes |
|---|---|---|---|---|---|
| **AppContainer** | `CreateAppContainerProfile` (`userenv.dll`) | Creates persistent named profile `"Helix.WebContent.Renderer.v1"` and returns its SID. | Stable low-privilege identity (`S-1-15-2-...`); never per-tab permanent profile sprawl. | `OwnedSid` freed via `FreeSid`. | Returns `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)` (`0x8007_00B7`) when profile exists → fall back to `DeriveAppContainerSidFromAppContainerName`. |
| **AppContainer** | `DeriveAppContainerSidFromAppContainerName` (`userenv.dll`) | Resolves existing profile SID deterministically across sessions. | Ensures exact same SID without recreating profile ACLs. | `OwnedSid` freed via `FreeSid`. | Fails on invalid profile name or malformed chars (`E_INVALIDARG`). |
| **AppContainer** | `DeleteAppContainerProfile` (`userenv.dll`) | Reversible profile removal / test cleanup. | Guarded by active-child `AtomicUsize` counter; refuses deletion while live processes exist. | Stateless call. | Fails if name empty or profile missing. |
| **AppContainer** | `SECURITY_CAPABILITIES` + `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES` | Attaches AppContainer SID and exact capability list (`CapabilityCount = 0`) at process creation. | Kernel enforces AppContainer token from instruction #0 (no post-spawn race window!). | Backing SID memory must outlive `CreateProcessW`. | `UpdateProcThreadAttribute` fails if buffer misaligned or count wrong. |
| **Process** | `STARTUPINFOEXW`, `InitializeProcThreadAttributeList`, `UpdateProcThreadAttribute`, `DeleteProcThreadAttributeList` | Supplies kernel-enforced attribute list (`SECURITY_CAPABILITIES` + optional `HANDLE_LIST`). | Prevents blanket handle leaks and enforces AppContainer atomically. | `Vec<u64>` guarantees 8-byte alignment; RAII calls `DeleteProcThreadAttributeList`. | Two-call sizing pattern (first call returns `ERROR_INSUFFICIENT_BUFFER` with exact `size`). |
| **Process** | `CreateProcessW` (`EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT`) | Launches content process suspended inside AppContainer with minimal explicit environment. | Process cannot execute any user code before Job Object assignment succeeds. | `PROCESS_INFORMATION.{hProcess, hThread}` immediately wrapped in `OwnedHandle`. | Terminates immediately on Job assignment failure (fail-closed). |
| **Process** | `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` | Restricts inherited handles strictly to explicit allowlist. | Zero accidental inheritance of browser files, tokens, or IPC pipes. | Empty allowlist sets `bInheritHandles = FALSE`. | Every handle in list must be inheritable (`HANDLE_FLAG_INHERIT`). |
| **Process** | `AssignProcessToJobObject`, `ResumeThread`, `TerminateProcess`, `WaitForSingleObject`, `GetExitCodeProcess` | Binds memory/UI/no-child limits before execution; manages crash/exit lifecycle. | `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` prevents orphan renderers on browser crash. | `OwnedHandle` closes exactly once. | Works on Windows 11 nested jobs cleanly. |
| **Token Inspect** | `OpenProcess`, `OpenProcessToken`, `GetTokenInformation`, `IsProcessInJob`, `GetProcessMitigationPolicy`, `GetProcessHandleCount` | Independently verifies `TokenIsAppContainer`, `TokenAppContainerSid`, `TokenIntegrityLevel`, `TokenCapabilities`, `TokenPrivileges`, `TokenGroups`, `TokenIsRestricted`, Job membership, mitigations, and handle count. | Ground-truth kernel verification (never trusts app self-reports). | `OwnedHandle` + `LocalFree` for `ConvertSidToStringSidW` buffers. | Requires `PROCESS_QUERY_LIMITED_INFORMATION` + `TOKEN_QUERY`. |
| **ACL / Filesystem** | `GetNamedSecurityInfoW`, `SetEntriesInAclW`, `SetNamedSecurityInfoW`, `ConvertStringSecurityDescriptorToSecurityDescriptorW` | Grants exact AppContainer SID RX-only on executable and RW on scoped `temp`/`cache` dirs; restricts named-pipe DACL to owner + exact AppContainer SID. | Never grants `Everyone`, `Users`, or `ALL APPLICATION PACKAGES` (`S-1-15-2-1`). | `LocalFree` frees returned ACL / security descriptor buffers. | Reversible via `REVOKE_ACCESS` helper. |
| **IPC Security** | `GetNamedPipeClientProcessId` | Authenticates the actual kernel client PID behind a Broker-Pull OOB handle transfer message. | Blocks spoofed `target_process_id` attacks from a compromised renderer. | Stateless handle query. | Windows Vista+ supported, active in Windows 11 Build `26300`. |

## 2. APIs Explicitly NOT Used

- `CreateProcessWithTokenW` / `CreateProcessWithLogonW` — unnecessary; `CreateProcessW` + `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES` creates AppContainer tokens directly and atomically.
- `AdjustTokenPrivileges` — content processes must never acquire elevated privileges.
- `ALL APPLICATION PACKAGES` (`S-1-15-2-1`) ACL grants — overly broad (allows unrelated UWP/AppContainer apps); always bind the exact `Helix.WebContent.Renderer.v1` SID.
- `internetClient` / `privateNetworkClientServer` capabilities — unnecessary for Servo content processes because Servo's `net` subsystem runs in the Browser process.
