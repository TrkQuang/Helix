# Helix Engine — Phase 13.0 Repository Forensic Audit

- **Date:** `2026-12-24`
- **Audit Branch:** `feature/phase-13.0-servo-windows-gate` (created cleanly from `feature/phase-12-engine-evaluation` @ `935f87bb5a576118a9841eaebec2d9513879497b`)
- **Working Tree Before Branch:** Clean (zero uncommitted modifications, zero unfinished work)
- **Production Workspace Policy:** **STRICTLY READ-ONLY** — zero edits to `crates/`, root `Cargo.toml`, or `Cargo.lock` throughout Phase 13.0.

---

## 1. Verified Facts

### Git State & Ancestry
- **HEAD before branch:** `935f87bb5a576118a9841eaebec2d9513879497b` (`docs(phase-12): add MEMORY-ARCHITECTURE-ANALYSIS, ENGINE-COMPARISON, PHASE-13-ROADMAP, PHASE-12-REPORT, and ADR-0041`)
- **`935f87b` ancestor of `HEAD`:** `True`
- Prior phase ancestry (inherited from Phase 12 audit `b338ace`): `feature/phase-6-paint` (`d0a1387`), `origin/feature/phase-7-gpu` (`171cd5d`), `origin/feature/phase-8-runtime` (`d3dc8d6`), `feature/phase-9-javascript` (`e84e7ef`), `feature/phase-10-dom-webapis` (`c9b9494`), `main` (`9df60c5`), `feature/phase-11-security-isolation` (`0fbe421`).
- **Phase 12 baseline verification:** `cargo fmt --all -- --check` PASS, `cargo clippy --workspace --all-targets -- -D warnings` PASS, `self-check` `28/28 PASS`, `cargo test --workspace` **`318 passed; 0 failed; 0 ignored`**.

### Selected Servo Version (from Phase 12 `ADR-0041`)
- **Repository:** `https://github.com/servo/servo` (`MPL-2.0`)
- **Release Tag:** `v0.9.0` (`2026-12-11T09:38:23Z`)
- **crates.io Crate:** `servo = "0.9.0"` (`rust-version = 1.88.0`, 82 direct deps)
- **Official Windows Binary:** `servoshell.exe` (`Version: Servo 0.9.0-d3c09dcb1`, `105.41 MB` exe, `275.88 MB` extracted, `91` DLLs, SHA-256 `138a9150ede0c7a0fd14c0fb2ba51742c02939d1a14600763a4fe58046722c57`)
- **Observed `main` HEAD at Phase 12 audit:** `62dfa84295`

### Preserved Phase 12 Scratch Artifacts (Untouched)
Path: `C:\Users\shuut\.gemini\antigravity\brain\4bb51d1a-fae9-4740-91e0-2e3881b4c9d1\scratch\phase12-poc\`
- `servo-x86_64-windows-msvc.zip` + `.sha256`
- `servo-v0.9.0\servo\servoshell.exe` (read-only runtime reference)
- `poc-servo-embed\` (Phase 12 GNU build failure probe)
- `poc-selective-reuse\` (Phase 12 `html5ever + taffy` POC)
- `bench_results.json` and all Phase 12 PNG captures (`servo_*.png`, `helix_*.png`)

### New Isolated Phase 13.0 Scratch Directory
- `C:\Users\shuut\.gemini\antigravity\brain\4bb51d1a-fae9-4740-91e0-2e3881b4c9d1\scratch\phase13.0-servo-gate\`

### Host Environment Baseline (Target Spec Match)
- **OS:** Windows 11 Home Single Language `10.0.26300` Build `26300`
- **CPU:** 12th Gen Intel(R) Core(TM) i5-12500H (`12C / 16T`)
- **RAM:** `8 GB` DDR4-3200 single-channel Samsung (`7,812.9 MB` visible)
- **GPUs:** NVIDIA GeForce RTX 3050 Laptop (`4,095 MB`, driver `32.0.16.1091`) + Intel(R) UHD Graphics (`2,048 MB`, driver `32.0.101.6790`)
- **Free Disk (`C:`):** `244.82 GB`
- **Elevation:** **`IS_ADMIN = False`** (non-elevated session)
- **Rust:** `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu`)
- **Missing Windows MSVC/LLVM Tools:** `cl.exe`, `clang.exe`, `link.exe`, `lld-link.exe`, `dumpbin.exe`, Visual Studio Build Tools, Windows SDK 10/11, and LLVM are **all absent**. `winget` is available (`Microsoft.VisualStudio.2022.BuildTools` `17.14.47`, `LLVM.LLVM` `23.1.7`).

---

## 2. Experimental Observations
- Phase 12 did **not** test true single-window multi-tab Servo (`servoshell.exe` was run as 10 independent OS windows). Phase 13.0 resolves that gap using `--webdriver` (`POST /session/{id}/window/new` `{"type":"tab"}`).
- `fsutil 8dot3name query C:` returned `Error 5: Access is denied` because this session is non-elevated.

## 3. Hypotheses
- `servoshell.exe --webdriver` can drive 10 true in-window tabs sharing a single `RenderingContext` so we can measure real multi-tab RAM scaling honestly against Brave `159.1.101.67`.
- `cargo check --target x86_64-pc-windows-msvc` on `servo 0.9.0` will fail locally due to missing MSVC `cl.exe`/`link.exe`/ATL/Windows SDK/`libclang.dll`.

## 4. Unresolved Questions (Addressed in Milestones 13.0.1–13.0.8)
1. Does `servoshell.exe` `-M` (multiprocess) support WebDriver multi-tab cleanly on Windows?
2. What is the exact Private Bytes / Working Set / GPU Dedicated / GPU Shared footprint for 1, 2, 5, and 10 real in-window tabs vs Brave?
3. Is `libcrypto-1_1-x64.dll` / `libssl-1_1-x64.dll` loaded at runtime during normal browsing, or only for WebRTC/DTLS?
4. What exact Windows token integrity, Job Object, and AppContainer status does a live Servo `-M` `--content-process` carry?
