# Phase 13.2 — Security & Regression Report (Milestone 13.2.12)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.2-windows-appcontainer`  
**Toolchains:** Rust GNU `1.100.1` (root 19-crate workspace + `helix-servo-shell` non-engine) and Rust MSVC `1.99.1-x86_64-pc-windows-msvc` (`helix-servo-shell --features servo-engine`)  
**Policy:** Zero concurrent GNU/MSVC builds; zero skipped/disabled tests; zero `unsafe` in `helix-servo-shell` or original 18 safe crates.

---

## 1. Root GNU Workspace (19 Crates)

| Check | Exact Command | Result |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **PASS** |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS (0 warnings)** |
| Tests | `cargo test --workspace` | **PASS (324 passed, 0 failed, 0 ignored)** |
| Self-check | `cargo run --bin helix -- self-check` | **PASS (28/28)** |

Notable security tests verified inside the 324 passing root tests:
- `crates/helix-sandbox/tests/appcontainer_profile_and_token.rs`: **4/4 PASS**
- `crates/helix-sandbox/tests/appcontainer_negative.rs`: **2/2 PASS** (11/11 negative security checks inside real zero-cap `AppContainer`)
- `crates/helix-sandbox/tests/windows_sandbox_enforcement.rs`: **1/1 PASS**
- `crates/helix-browser/tests/multiprocess_isolation.rs`: **1/1 PASS**

---

## 2. `helix-servo-shell` GNU (Standalone Sub-Workspace, No `servo-engine`)

| Check | Exact Command | Result |
|---|---|---|
| Lint | `cargo clippy --manifest-path crates/helix-servo-shell/Cargo.toml --all-targets -- -D warnings` | **PASS (0 warnings)** |
| Tests | `cargo test --manifest-path crates/helix-servo-shell/Cargo.toml` | **PASS (11 passed, 0 failed, 0 ignored)** |

---

## 3. `helix-servo-shell` MSVC `1.99.1` (`--features servo-engine`)

| Check | Exact Command | Result |
|---|---|---|
| Lint | `run_msvc.cmd clippy --features servo-engine --target x86_64-pc-windows-msvc --all-targets -- -D warnings` | **PASS (0 warnings)** |
| Tests | `run_msvc.cmd test --features servo-engine --target x86_64-pc-windows-msvc -- --test-threads=1` | **PASS (13 passed, 0 failed, 0 ignored)** |
| Unit tests | `helix_servo_shell` lib | **9/9 PASS** |
| Stress tests | `tests/lifecycle_stress.rs` (incl. `live_servo_stress_tabs_resize_invalid_urls_and_shutdown`) | **3/3 PASS (1.53s)** |
| Crash recovery | `tests/sandbox_crash_recovery.rs` (`taskkill /F /PID 9544`) | **1/1 PASS (26.40s)** |
| DLL audit | `dumpbin /dependents ...\helix-servo.exe` | **35 OS/CRT DLLs, 0 forbidden DLLs** |
| Cleanup | `Get-Process -Name helix-servo` | **0 leftover processes** |

---

## 4. Minor Lints Resolved During Regression

- `crates/helix-sandbox/src/bin/sandbox_probe.rs:129`: removed redundant `.write(true)` before `.append(true)` (`clippy::ineffective_open_options`).
- `crates/helix-sandbox/tests/appcontainer_negative.rs`: fixed `clippy::too_many_lines`, `clippy::map_unwrap_or`, `clippy::assert_is_empty`, and `clippy::used_underscore_binding`.
- `crates/helix-servo-shell/tests/sandbox_crash_recovery.rs:85`: replaced `assert!(insp.capability_sids.is_empty())` with `assert_eq!(insp.capability_sids, [] as [String; 0])` (`clippy::assert_is_empty`).
