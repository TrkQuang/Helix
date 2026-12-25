# Phase 13.4 — Security Regression Report (Milestone 13.4.9)

**Date:** 2026-12-25  
**Branch:** `feature/phase-13.4-web-compatibility`  
**Binary Verified:** Phase 13.4 MSVC Release `helix-servo.exe` (`114,396,672 B` = `109.10 MB`, `35` OS/CRT DLLs, **`0` forbidden DLLs**)

---

## 1. Live Windows `AppContainer` Kernel Token Audit (10 Tabs / 3 Origins)

Verified via `tools/verify_appcontainer_token.ps1 -ProcessName helix-servo` on the live Phase 13.4 Release binary:

```text
PID=11576 IsAppContainer=True  SID=S-1-15-2-3234087023-3376082933-1835728596-1930259276-2869053961-1721710277-4283226158 Integrity=Low (0x1000)    Caps=0 EnabledPrivs=[SeChangeNotifyPrivilege] InJob=True StrictHandle=True  NoChildProc=True  Handles=306
PID=13036 IsAppContainer=True  SID=S-1-15-2-3234087023-3376082933-1835728596-1930259276-2869053961-1721710277-4283226158 Integrity=Low (0x1000)    Caps=0 EnabledPrivs=[SeChangeNotifyPrivilege] InJob=True StrictHandle=True  NoChildProc=True  Handles=305
PID=13592 IsAppContainer=True  SID=S-1-15-2-3234087023-3376082933-1835728596-1930259276-2869053961-1721710277-4283226158 Integrity=Low (0x1000)    Caps=0 EnabledPrivs=[SeChangeNotifyPrivilege] InJob=True StrictHandle=True  NoChildProc=True  Handles=341
PID=18920 IsAppContainer=False SID=none                                                                                   Integrity=Medium (0x2000) Caps=0 EnabledPrivs=[SeChangeNotifyPrivilege] InJob=True StrictHandle=False NoChildProc=False Handles=999
HELIX_LEFTOVER_AFTER=0
```

- **3 / 3 renderers** strictly confined to zero-capability `AppContainer`, `Low IL (0x1000)`, `Caps=0`, `InJob=True`, `StrictHandle=True`, `NoChildProc=True`.
- Browser process remains outside `AppContainer` (`Medium IL 0x2000`).
- Zero orphan `helix-servo.exe` processes after shutdown (`HELIX_LEFTOVER_AFTER=0`).

---

## 2. Automated Sandbox, IPC, Origin Isolation & SOP Regression Suites

| Suite | Result | Verified Guarantees |
|---|---|---|
| `helix-sandbox::appcontainer_negative` | **2/2 PASS** (`2.28s`) | Fail-closed missing exe; `AppContainer` denies unauthorized FS, pipe, network, child process; allows scoped temp only |
| `helix-sandbox::appcontainer_profile_and_token` | **4/4 PASS** (`0.05s`) | Invalid profile names rejected; Browser not in `AppContainer`; refuses profile deletion while child alive; real child token verified |
| `helix-sandbox::detailed_memory_profiler` | **1/1 PASS** (`0.01s`) | Exact Win11 `PROCESS_MEMORY_COUNTERS_EX2` metrics |
| `helix-sandbox::windows_sandbox_enforcement` | **1/1 PASS** (`0.00s`) | Job Object honest enforcement reporting |
| `helix-servo-shell::sandbox_crash_recovery` | **1/1 PASS** (`23.88s`) | External `taskkill /F /PID 6332` on live renderer left Browser + sibling alive, **`HELIX_LEFTOVER=0`** |
| `helix-servo-shell::origin_isolation_sop` | **4/4 PASS** (`29.72s`) | Same-origin reuse (1 proc), cross-port/localhost (3 procs), cross-scheme `http://` vs `https://` (2 procs), SOP DOM/parent/top/`postMessage`/storage/cookie/sandbox/`data:`/`blob:` |
| `helix-servo-shell::wpt_compat::wpt_cors_csp_and_referrer_enforcement` | **PASS** | Simple CORS allowed, no-ACAO cross-origin blocked, `OPTIONS` preflight verified, `CSP script-src 'none'` blocked inline, `Referrer-Policy: no-referrer` stripped `Referer`, `isSecureContext === true` |
| Runaway `576 MiB` JS alloc vs `512 MiB` Job cap | **PASS** | `SpiderMonkey` caught OS commit ceiling (`out of memory`); Browser + sibling `SIBLING_OK` survived; `LEFTOVER=0` |

---

## 3. Rust Memory-Safety Boundary & Dependency Audit

- **`#![forbid(unsafe_code)]`** verified in:
  - `crates/helix-servo-shell/src/lib.rs:7`
  - `crates/helix-servo-shell/src/main.rs:3`
  - `crates/helix-servo-shell/src/bin/memory_benchmark.rs:7`
  - All 18 safe workspace crates.
- Win32 FFI remains exclusively inside `crates/helix-sandbox` (`unsafe_code = "deny"`, ADR-0040).
- Zero forbidden runtime DLLs (`gstreamer`, `avcodec`, `avformat`, `libssl`, `libcrypto`, `chromium`, `cef`, `webview2`, `electron`) in Phase 13.4 Release binary.
- Zero unsandboxed fallback paths introduced; `ipc-channel-0.23.2` exact-SID named pipe DACL and Broker-Pull authentication untouched (only added stale-IOCP skip loop in `fetch_iocp_result`).

---

## 4. Remaining Security Limitations (Honest)

1. `Cross-Origin-Opener-Policy` (COOP) and `Origin-Agent-Cluster` headers are not implemented in Servo `0.9.0`.
2. Private-vs-public process isolation key `(is_private, ProcessSiteKey)` is enforced in `constellation.rs`, but `helix-servo.exe` lacks a `--private` CLI flag for end-to-end automated private-window testing.
3. Same-site subdomains sharing scheme and port (`https://a.example.com` & `https://b.example.com`) continue to share one process for `document.domain` compatibility and 8GB RAM efficiency.
