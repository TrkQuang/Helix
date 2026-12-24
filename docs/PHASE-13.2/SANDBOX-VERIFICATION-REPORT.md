# Phase 13.2 — Independent Sandbox Verification Report (Milestone 13.2.8)

**Date:** 2026-12-24  
**Verifier Script:** `tools/verify_appcontainer_token.ps1` (independent Win32 P/Invoke calling `OpenProcess`, `OpenProcessToken`, `GetTokenInformation`, `LookupPrivilegeNameW`, `IsProcessInJob`, `GetProcessMitigationPolicy`, `GetProcessHandleCount`)  
**AppContainer Profile:** `Helix.WebContent.Renderer.v1`  
**Exact Package SID:** `S-1-15-2-3234087023-3376082933-1835728596-1930259276-2869053961-1721710277-4283226158`

---

## 1. Live Solo 1-Tab Verification (`helix-servo.exe --multiprocess --headless https://example.com/`)

Raw output from `tools/verify_appcontainer_token.ps1 -ProcessName helix-servo`:

```text
PID=4816 IsAppContainer=True SID=S-1-15-2-3234087023-3376082933-1835728596-1930259276-2869053961-1721710277-4283226158 Integrity=Low (0x1000) Caps=0 EnabledPrivs=[SeChangeNotifyPrivilege] InJob=True StrictHandle=True NoChildProc=True Handles=273
PID=10320 IsAppContainer=False SID=none Integrity=Medium (0x2000) Caps=0 EnabledPrivs=[SeChangeNotifyPrivilege] InJob=True StrictHandle=False NoChildProc=False Handles=859
SOLO_LEFTOVER=0
```

| Field | Browser (`PID=10320`) | Content Renderer (`PID=4816`) | Verdict |
|---|---|---|---|
| `TokenIsAppContainer` | `False` | **`True`** | **PASS** |
| `AppContainerSid` | `none` | Exact `S-1-15-2-3234087023-...` | **PASS** |
| `IntegrityLevel` | `Medium (0x2000)` | **`Low (0x1000)`** | **PASS** |
| `CapabilityCount` | `0` | **`0`** (zero network/fs caps) | **PASS** |
| `EnabledPrivileges` | `[SeChangeNotifyPrivilege]` | **`[SeChangeNotifyPrivilege]`** (0 dangerous privs) | **PASS** |
| `InJobObject` | `True` | **`True`** | **PASS** |
| `StrictHandleCheck` | `False` | **`True`** | **PASS** |
| `NoChildProcess` | `False` | **`True`** | **PASS** |
| Open Kernel Handles | `859` | **`273`** | **PASS** |
| Leftover Processes After Exit | — | **`0`** | **PASS** |

---

## 2. Privilege Transparency Note

On Windows 11 build `26300`, newly created `AppContainer` tokens receive **two** privileges from the OS kernel:
- `SeChangeNotifyPrivilege` (`attrs=0x3`, `SE_PRIVILEGE_ENABLED_BY_DEFAULT | SE_PRIVILEGE_ENABLED` — standard bypass-traverse-checking).
- `SeIncreaseWorkingSetPrivilege` (`attrs=0x0`, disabled).

No privileged or dangerous token privileges (`SeDebugPrivilege`, `SeImpersonatePrivilege`, `SeBackupPrivilege`, `SeAssignPrimaryTokenPrivilege`, etc.) are present or enabled.

---

## 3. Live 10-Tab Verification Summary

```json
"webview_count":10,"tab_count":10,"content_process_count":10,"rendering_context_count":1,
"multiprocess_enabled":true,"sandbox_enabled":true,"sandbox_verified_count":10,
"appcontainer_sid":"S-1-15-2-3234087023-3376082933-1835728596-1930259276-2869053961-1721710277-4283226158",
"content_process_pids":[1876,22288,21240,22524,8744,10492,21820,9128,8408,21976]
```

Every single spawned content process passed kernel `AppContainer`, exact SID, `Low (0x1000)`, `0` capabilities, and `InJobObject = true` checks before serving untrusted web content.
