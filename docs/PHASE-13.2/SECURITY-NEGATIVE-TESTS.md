# Phase 13.2 — Security Negative Tests Report (Milestones 13.2.6, 13.2.7, 13.2.9)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.2-windows-appcontainer`  
**Test Binaries:** `crates/helix-sandbox/src/bin/sandbox_probe.rs` (`#![forbid(unsafe_code)]`), `crates/helix-sandbox/tests/appcontainer_negative.rs`

---

## 1. Real Windows AppContainer Negative Security Suite (`cargo test -p helix-sandbox --test appcontainer_negative`)

Executed inside a real zero-capability Windows `AppContainer` (`TokenIsAppContainer = true`, `Low 0x1000`, `CapabilityCount = 0`, `InJobObject = true`, `apply_renderer_self_hardening()` active). Only disposable test fixtures were used (no real user secrets).

| # | Test Case | Expected | Result |
|---|---|---|---|
| 1 | Read disposable canary file in `%USERPROFILE%` | DENIED | **PASS (DENIED)** |
| 2 | List `%USERPROFILE%\Desktop` | DENIED | **PASS (DENIED)** |
| 3 | Write to `C:\Users\Public\helix-probe-deny-*.txt` | DENIED | **PASS (DENIED)** |
| 4 | Write to dedicated SID-scoped temp directory | ALLOWED | **PASS (ALLOWED)** |
| 5 | Open arbitrary Browser-owned default-DACL named pipe | DENIED | **PASS (DENIED)** |
| 6 | Outbound TCP `1.1.1.1:443` (zero network caps) | DENIED | **PASS (DENIED)** |
| 7 | Loopback TCP `127.0.0.1:<listener>` (zero network caps) | DENIED | **PASS (DENIED)** |
| 8 | `OpenProcess` on Browser PID | DENIED | **PASS (DENIED)** |
| 9 | Spawn child process (`cmd.exe /c exit 0`) | DENIED | **PASS (DENIED)** |
| 10 | Open own executable (`sandbox_probe.exe`, RX-only ACL) for write | DENIED | **PASS (DENIED)** |
| 11 | Spawn missing executable (fail-closed) | ERROR | **PASS (ERROR)** |

Raw test run: `test result: ok. 2 passed; 0 failed; 0 ignored` (2.30s).

---

## 2. Servo `-M` AppContainer Network, Policy, TLS & Crash Tests

Executed live against `helix-servo.exe --multiprocess --headless` (MSVC `1.99.1`, zero-capability `AppContainer`):

| # | Scenario | Expected | Observed Result | Verdict |
|---|---|---|---|---|
| 1 | `https://example.com/` | Allowed via Browser `net` | `status=complete title="Example Domain" sandbox_verified_count=1 EXIT=0` | **PASS** |
| 2 | `http://example.com/` | Redirect / load allowed | `status=complete title="Example Domain"` | **PASS** |
| 3 | `file:///C:/Windows/System32/drivers/etc/hosts` | Blocked by `HelixNavigationGate` | `status=failed title=""` | **PASS** |
| 4 | `https://nonexistent.invalid.helix.test/` | Safe DNS failure | `status=complete title="Error loading page"` | **PASS** |
| 5 | `https://expired.badssl.com/` | `rustls` rejects expired cert | `status=complete title="Certificate error"` | **PASS** |
| 6 | `https://self-signed.badssl.com/` | Rejected / never bypassed | `status=idle title=""` at 12s timeout | **PASS** |
| 7 | Kill 1 content PID in 2-tab `-M` (`sandbox_crash_recovery.rs`) | Browser + sibling survive, clean exit, 0 orphans | `taskkill /F /PID 12708` → `test result: ok. 1 passed; 0 failed` (26.89s) | **PASS** |

Note: `FINAL_LEFTOVER=0` confirmed after all live network/TLS/crash runs.

