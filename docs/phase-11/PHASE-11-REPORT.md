# Helix Engine — Phase 11 Final Report
## Browser Security, Origin Isolation & Process Architecture

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-11-security-isolation`
- **Base Commit:** `9df60c50f0ae12ae11c003f5fc90090e9ef15630` (`main`, containing merged Phases 1–10)
- **Git Policy:** Committed cleanly per milestone on `feature/phase-11-security-isolation`. **Not pushed to GitHub; not merged into `main`; Phase 12 not started.**

---

## 1. Executive Summary

Phase 11 established a real, enforceable browser security, origin isolation, IPC, and Windows OS process-sandbox foundation across **19 workspace crates** (18 crates keeping `#![forbid(unsafe_code)]`; only `crates/helix-sandbox` uses `#![deny(unsafe_code)]` with audited Win32 FFI per ADR-0040).

All quality gates pass with fresh evidence:
- `cargo fmt --all -- --check`: **PASS** (exit 0)
- `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (0 warnings)
- `cargo run -p helix-browser -- self-check`: **PASS (`28/28`)**
- `cargo test --workspace`: **PASS (`318 passed; 0 failed; 0 ignored`)** across 101 test harnesses/doctests

---

## 2. Repository Audit & Milestone Commits

| Milestone | Commit | Deliverable |
|---|---|---|
| **M0** | `8598251` | Audit, security/process/IPC specs (`docs/phase-11/{phase-11-audit,SECURITY-ARCHITECTURE,SECURITY-THREAT-MODEL,PROCESS-ARCHITECTURE,IPC-PROTOCOL}.md`), and `ADR-0037`–`ADR-0040` in `ENGINEERING_DECISIONS.md` |
| **M1** | `9ba5c81` | `crates/helix-security` (`#![forbid(unsafe_code)]`): `Origin`, schemeful same-site, curated PSL, Secure Contexts, `about:blank` inheritance, `file://` opaque isolation, `BlobUrlRegistry`, IPv4-mapped IPv6 (`::ffff:*`) PNA checks, Mixed Content upgrade/block, `RendererCapabilities` |
| **M2–M3** | `1137a9d` | CORS preflight (`OPTIONS`), `PreflightCache` (`Access-Control-Max-Age` 600s clamp), `credentials: 'include'` wildcard rejection, `ACEH`/`Set-Cookie` filtering, `Vary: Origin`, redirect userinfo block & `Origin: null` tainting, PNA check in `connect_with_timeout`, `Headers` normalization/validation, `CSP Level 3` (`ring::digest` SHA-256, nonces, `'unsafe-eval'`, `upgrade-insecure-requests`, enforcing + `Report-Only`, `<meta>` rules, `CspViolation` recording, `eval()` hook) across `helix-security`, `helix-network`, `helix-js-runtime`, `helix-runtime` |
| **M4–M5** | `3fdefbd` | `crates/helix-ipc` (`#![forbid(unsafe_code)]`, `HLXI` v1 binary protocol, pre-allocation bounds checks, `CorrelationTracker`, `BrokerCapabilityGate`), `crates/helix-sandbox` (`windows-sys 0.61.2`, `WindowsJobObject`, `SetProcessMitigationPolicy`, `probe_restricted_token`, `GetProcessMemoryInfo`, `RendererProcessHost` + `recover`), `helix-browser` `renderer-worker` subcommand + `28/28 self-check` + `multiprocess_isolation` test |
| **M6** | `3fc7eae` | 8 verbatim unmodified WPT security fixtures (`d32bff2f9521a06f27e1b4b357b652933a99c503`, BSD-3-Clause), `wpt_security_conformance.rs`, and `crates/helix-sandbox/examples/security_perf_bench.rs` |
| **M7** | *(this commit)* | `SECURITY-TEST-REPORT.md`, `MEMORY-PERFORMANCE.md`, `PHASE-11-REPORT.md`, `PERFORMANCE.md`, and root documentation updates (`ARCHITECTURE.md`, `ROADMAP.md`, `README.md`, `benchmarks/README.md`, `tests/README.md`) |

---

## 3. Security Architecture & Implemented Controls

- **Origin & Site Isolation (`helix-security`):** Structured `Origin` (scheme/host/port + opaque origins), schemeful same-site via curated PSL, Secure Context determination, `about:blank` origin inheritance, `file://` opaque isolation, and `BlobUrlRegistry` origin association.
- **Same-Origin Policy & CORS (`helix-security`, `helix-network`, `helix-js-runtime`, `helix-runtime`):** Real `OPTIONS` preflight gating (denied preflight blocks `PUT`/non-simple requests from reaching the origin), `PreflightCache` with 600 s max-age clamp, credentialed wildcard rejection, `Access-Control-Expose-Headers` filtering, `Set-Cookie` stripping, `Vary: Origin`, redirect userinfo rejection, cross-origin redirect `Origin: null` tainting, and `Headers` whitespace normalization/validation.
- **Content Security Policy Level 3 (`helix-security`, `helix-runtime`, `helix-js-runtime`):** Parsing and live enforcement for `default-src`, `script-src`, `style-src`, `img-src`, `connect-src`, `font-src`, `object-src`, `base-uri`, `frame-ancestors`, `form-action`, `upgrade-insecure-requests`, nonces, `ring::digest` SHA-256 hashes (zero custom crypto), `'unsafe-eval'` (`eval()` throws `EvalError` when disallowed), enforcing vs `Report-Only`, `<meta http-equiv>` ignoring `frame-ancestors`/`report-uri`, and `CspViolation` tracking.
- **Network & Navigation Security:** Private Network Access (PNA) blocking including IPv4-mapped IPv6 (`::ffff:*`) checked directly at `connect_with_timeout`, Mixed Content upgrade/block, and `BrokerCapabilityGate` denying unauthorized `file://` access.
- **IPC Protocol (`helix-ipc`, `#![forbid(unsafe_code)]`):** Typed `HLXI` v1 binary framing with strict pre-allocation length bounds (rejects `u32::MAX` length prefix without allocating), bad magic/version/trailing-byte rejection, `CorrelationTracker`, capability validation, and 1,000-frame fuzz coverage with 0 panics.
- **OS-Level Sandbox & Process Isolation (`helix-sandbox`, `helix-browser`):** Real Win32 `WindowsJobObject` (`KILL_ON_JOB_CLOSE`, `ActiveProcessLimit=1`, `ProcessMemoryLimit`, `BasicUIRestrictions`), `SetProcessMitigationPolicy` (`ProcessStrictHandleCheckPolicy`, `ProcessChildProcessPolicy`), `probe_restricted_token()`, and `RendererProcessHost` spawning isolated `helix.exe renderer-worker` subprocesses with crash detection (`PeerDisconnected`) and automatic `recover()`.

---

## 4. Verification & WPT Security Results

Full details: [SECURITY-TEST-REPORT.md](SECURITY-TEST-REPORT.md).

- **Workspace Tests:** **`318 passed; 0 failed; 0 ignored`** (101 harnesses/doctests; 0 regressions from Phases 1–10).
- **Self-Check:** **`28/28 PASS`** (`cargo run -p helix-browser -- self-check`).
- **Clippy & Formatting:** `cargo fmt --all -- --check` **PASS**; `cargo clippy --workspace --all-targets -- -D warnings` **0 warnings**.
- **Official WPT Security Subset (`d32bff2f9521a06f27e1b4b357b652933a99c503`, BSD-3-Clause, 8 unmodified files):**
  - `PASS = 2` (`cors-basic.any.js`, `cors-no-preflight.any.js` — core invariants verified without WPT server)
  - `FAIL = 0`
  - `UNSUPPORTED = 0`
  - `TEST_INFRA_ERROR = 6` (require WPT substitution server; `connect-src-beacon-*` also note `navigator.sendBeacon` is unsupported)

---

## 5. Measured Performance & Memory Footprint (`--release`)

Full table and analysis: [MEMORY-PERFORMANCE.md](MEMORY-PERFORMANCE.md) and [../../PERFORMANCE.md](../../PERFORMANCE.md).

| Metric | Measured Value |
|---|---:|
| `is_same_site` (10k pairs) | `1.42 us/op` |
| CORS preflight + cache + filter (5k) | `1.11 us/op` |
| CSP parse + SHA-256 check (2k) | `0.89 us/op` |
| IPC enc+dec `64 B` / `4 KiB` / `64 KiB` | `0.77 us` / `1.41 us` / `95.35 us` |
| Worker spawn + handshake (cold) | `1,568.39 ms` |
| IPC `Ping`/`Pong` round-trip (100x avg) | `17.91 us` |
| IPC `InitDocument` / `EvalJs` | `4.30 ms` / `0.11 ms` |
| Broker OS RAM (WS / Private) | `11.70 MiB` / `2.25 MiB` |
| Worker idle OS RAM (WS / Private) | `13.56 MiB` / `2.79 MiB` |
| Worker after DOM+JS OS RAM (WS / Private) | `15.75 MiB` / `3.39 MiB` |

---

## 6. Honest Known Limitations & Deferred Scope

1. **Windows `AppContainer` is NOT active (`appcontainer_active: false`):** Current OS sandboxing enforces Job Objects (`KILL_ON_JOB_CLOSE`, `ActiveProcessLimit=1`, `ProcessMemoryLimit`, `BasicUIRestrictions`), `ProcessStrictHandleCheckPolicy`, `ProcessChildProcessPolicy`, and `probe_restricted_token()`. Full `AppContainer` SID/profile ACL provisioning is deferred.
2. **Interactive `helix open` still renders tabs in-process:** Multi-process isolation and crash recovery are live and verified via `helix renderer-worker` + `RendererProcessHost`, not yet wired into interactive tab rendering or an out-of-process GPU/Network service.
3. **IPC 64 KiB throughput & cold worker spawn latency:** `HLXI` v1 64 KiB enc+dec measured `95.35 us/op`, and cold spawn of the monolithic `helix.exe` binary took `1,568.39 ms` (motivation for a lightweight dedicated worker binary or spare-worker pool).
4. **Partial WPT live-server coverage:** 6/8 vendored WPT security fixtures are `TEST_INFRA_ERROR` due to lacking a live WPT substitution server (`navigator.sendBeacon` is also unimplemented).
5. **Non-Windows sandbox backends:** `crates/helix-sandbox/src/fallback.rs` provides a safe non-enforcing fallback on non-Windows targets (Linux namespaces/seccomp and macOS sandbox profiles deferred).
6. **Inherited Phase 10 notes:** Flex-column stretch edge case (`helix-layout`) and noisy `parley` ICU4X warnings on non-Latin scripts remain tracked as future work.

---

## 7. Recommended Next Phase (Not Started)

1. Wire interactive browser tabs in `helix-window` onto pooled `renderer-worker` processes (shared-memory/GPU frame transport + dedicated lightweight worker binary to eliminate the `1.57 s` monolithic spawn cost).
2. Complete Windows `AppContainer` profile provisioning and Linux seccomp/namespace sandbox backend.
3. Integrate a live WPT runner/substitution harness to execute the remaining 6 WPT security fixtures and expand Web Platform compatibility.
4. Optimize `HLXI` v1 64 KiB codec path and fix Phase 10 layout/ICU4X logging issues.
