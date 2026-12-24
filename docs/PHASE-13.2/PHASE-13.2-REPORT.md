# Phase 13.2 — Final Report: Windows AppContainer & Renderer Process Isolation (Milestone 13.2.13)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.2-windows-appcontainer` (branched from verified Phase 13.1 commit `7c0b6dd`)  
**Engine:** Servo `=0.9.0` (unchanged; zero Chromium/CEF/WebView2)  
**Host:** Windows 11 Build `26300`, non-admin (`IsAdmin = False`), MSVC `1.99.1`, LLVM `23.1.7`, GNU `1.100.1`  
**Git Remote Status:** Local branch ONLY — **zero push, zero merge, zero PR.**

---

## 1. Gate Evaluation (`G7-A` .. `G7-H`)

| Gate | Requirement | Measured Evidence | Verdict |
|---|---|---|---|
| **G7-A** | Real Windows `AppContainer` profile & `STARTUPINFOEXW` spawn (not restricted token / Job-only) | `crates/helix-sandbox/src/{appcontainer,spawner,token_inspect}.rs`, `tools/verify_appcontainer_token.ps1`: live Servo content `PID=4816` shows `TokenIsAppContainer=True`, exact SID `S-1-15-2-3234087023-3376082933-1835728596-1930259276-2869053961-1721710277-4283226158`, `Low (0x1000)`, `Caps=0`, `InJob=True` | **PASS** |
| **G7-B** | Zero broad capabilities & zero dangerous privileges (no `internetClient`, no `ALL APPLICATION PACKAGES`) | `CapabilityCount=0`, `EnabledPrivs=[SeChangeNotifyPrivilege]` (standard OS default; 0 dangerous privs); `ipc-channel` rejects `S-1-15-2-1`; RX-only ACL on exe | **PASS** |
| **G7-C** | Kernel-level isolation proved by negative security tests | `appcontainer_negative.rs` + `sandbox_probe.rs`: 11/11 checks PASS (read user canary DENIED, list Desktop DENIED, write `C:\Users\Public` DENIED, scoped temp ALLOWED, default-DACL pipe DENIED, TCP `1.1.1.1:443` DENIED, TCP loopback DENIED, `OpenProcess` Browser DENIED, spawn `cmd.exe` DENIED, modify self exe DENIED, missing exe fail-closed ERROR) | **PASS** |
| **G7-D** | Fail-closed spawner & authenticated IPC (no silent unsandboxed fallback) | `servo-constellation-0.9.0.diff` + `ipc-channel-0.23.2.diff` (`IPC-SECURITY-REPORT.md`): exact-SID SDDL + Low Mandatory Label + `\\.\pipe\LOCAL\` namespace + `GetNamedPipeClientProcessId`-verified Broker-Pull OOB handle transfer; `ServoShell::new` & `HelixAppContainerSpawner` abort/terminate on any verification failure | **PASS** |
| **G7-E** | Real multiprocess HTTPS browsing, TLS validation & multi-tab scaling | `https://example.com/` (`complete`, `"Example Domain"`), `http://example.com/` (`complete`), `file://` (`failed`), `nonexistent.invalid.helix.test` (`"Error loading page"`), `https://expired.badssl.com/` (`"Certificate error"`), 10 real HTTPS tabs (`10/10 complete`, `sandbox_verified_count=10`, exact 1:1 `10 tabs → 10 children`, zero duplicate `about:blank` spawns) | **PASS** |
| **G7-F** | Process hardening, crash containment & clean teardown (0 orphans) | `apply_renderer_self_hardening()` verified live (`StrictHandle=True`, `NoChildProc=True`); bounded 2s Constellation shutdown patch fixes post-crash hang; `sandbox_crash_recovery.rs` PASS 1/1 (`taskkill /F /PID 9544` → Browser & sibling survive, `0` orphans); `LEFTOVER=0` across all suites | **PASS** |
| **G7-G** | Acceptable security overhead & transparent memory reporting | `MEMORY-OVERHEAD-REPORT.md`: `AppContainer` adds only **+0.33 MB to +2.86 MB (0.10%–0.64%)** `Private Bytes` vs unsandboxed `-M` across 1–10 tabs (`425.86 MB` light / `446.98 MB` mixed `Private Bytes`, well under 800 MB). Naive summed `WorkingSet64` hits `846.82–871.21 MB` due to 11x double-counting shared exe/DLL pages in `debug=0` dev builds | **PASS (with G5 note)** |
| **G7-H** | Zero regressions, clean `#![forbid(unsafe_code)]` boundary & clean DLL audit | `SECURITY-REGRESSION-REPORT.md`: Root GNU `324/324` + `self-check 28/28` + `helix-servo-shell` GNU `11/11` + MSVC `13/13`, 0 clippy warnings across all targets; `dumpbin /dependents`: `35` OS/CRT DLLs, **0 forbidden DLLs** (no GStreamer/FFmpeg/OpenSSL 1.1.x/Chromium/WebView2) | **PASS** |

---

## 2. Final Verdict

- **G7 (Windows AppContainer Gate): `GO`** — Genuine kernel-enforced zero-capability Windows `AppContainer` isolation is live, verified independently via Win32 P/Invoke, negative-tested, crash-contained, and regression-clean with virtually zero `Private Bytes` overhead (+0.32%–0.64%).
- **Overall Helix Product Readiness: `CONDITIONAL GO`** — Remaining items belong strictly to Phase 13.3+ (not weakened or hidden here):
  1. **G5 (Memory / Process Pooling):** 10-tab `-M` creates 10 child processes; release-mode binary shrinking and site/process pooling will reduce summed `WorkingSet64` (`846–871 MB` in `debug=0` dev builds) and per-tab private overhead.
  2. **G6 (Media Backend):** No GStreamer/FFmpeg backend yet (audio/video codecs incomplete).
  3. **Upstream Servo `0.9.0 -M` Site Compatibility:** `https://www.iana.org/domains/reserved` hangs identically with and without `AppContainer` (`--no-sandbox-dev-only`), tracked honestly as an upstream Servo `0.9.0 -M` limitation.
  4. **Full Web-Platform Compatibility:** Complex SPAs still require ongoing Phase 13.3+ Servo updates and validation.

---

## 3. Local Commits on `feature/phase-13.2-windows-appcontainer`

- `8011744` — `docs(phase-13.2): add security architecture audit, Windows API research, and ADR-0043 (Milestones 13.2.0-13.2.1)`
- `225f23a` — `feat(helix-sandbox): add Windows AppContainerProfile, STARTUPINFOEXW secure spawner, and independent token inspector (Milestones 13.2.2-13.2.3)`
- `c35177e` — `feat(phase-13.2): wire Servo AppContainer spawner, Broker-Pull IPC, negative tests, verifier, and crash recovery (Milestones 13.2.4-13.2.10)`
- *(Final commit follows immediately with `bench-results.json`, `MEMORY-OVERHEAD-REPORT.md`, `SECURITY-REGRESSION-REPORT.md`, `PHASE-13.2-REPORT.md`, and 3 clippy cleanup lines.)*

---

## 4. Deliverables Index

- [SECURITY-ARCHITECTURE-AUDIT.md](SECURITY-ARCHITECTURE-AUDIT.md)
- [ADR-0043-WINDOWS-APPCONTAINER.md](ADR-0043-WINDOWS-APPCONTAINER.md)
- [WINDOWS-API-RESEARCH.md](WINDOWS-API-RESEARCH.md)
- [SERVO-SPAWNER-INTEGRATION.md](SERVO-SPAWNER-INTEGRATION.md)
- [IPC-SECURITY-REPORT.md](IPC-SECURITY-REPORT.md)
- [SANDBOX-VERIFICATION-REPORT.md](SANDBOX-VERIFICATION-REPORT.md)
- [SECURITY-NEGATIVE-TESTS.md](SECURITY-NEGATIVE-TESTS.md)
- [MEMORY-OVERHEAD-REPORT.md](MEMORY-OVERHEAD-REPORT.md)
- [SECURITY-REGRESSION-REPORT.md](SECURITY-REGRESSION-REPORT.md)
- [bench-results.json](bench-results.json)
- `crates/helix-servo-shell/patches/servo-constellation-0.9.0.diff`
- `crates/helix-servo-shell/patches/ipc-channel-0.23.2.diff`
- `tools/verify_appcontainer_token.ps1`
- `tools/phase13_2_bench.ps1`

---

## 5. Rollback Instructions

1. Code rollback: `git checkout feature/phase-13.1-servo-shell-integration` (or `git revert` the Phase 13.2 commits on `feature/phase-13.2-windows-appcontainer`). Zero files in the 18 original safe crates were altered; `crates/helix-servo-shell` remains excluded from the root Cargo workspace.
2. OS cleanup (only after all `helix-servo.exe` processes exit): revoke explicit RX ACL from `helix-servo.exe` via `AppContainerProfile::revoke_path_acl`, delete the `Helix.WebContent.Renderer.v1` profile via `AppContainerProfile::try_delete_profile()`, and remove `%LOCALAPPDATA%\Helix\Sandbox`.

---

## 6. Phase 13.3 Boundary

Not started in Phase 13.2: release-mode packaging/stripping, process-per-site pooling, aggressive RAM optimization (`G5`), media codec backend (`G6`), interactive UI redesign, Servo version upgrade, or pushing/merging to `main`.
