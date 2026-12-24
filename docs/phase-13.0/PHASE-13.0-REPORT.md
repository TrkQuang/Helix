# Helix Engine — Phase 13.0 Final Go/No-Go Report
## Servo Windows Toolchain, Multi-Tab Architecture & Memory Gate

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-13.0-servo-windows-gate` (from Phase 12 `935f87b`)
- **Production Workspace Integrity:** **100% UNTOUCHED** — zero edits to `crates/`, `Cargo.toml`, or `Cargo.lock`; zero Phase 12 scratch overwrites; no push/merge/PR; Phase 13.1 not started.

---

## 1. Formal GO / NO-GO Decision

# **VERDICT: `NO-GO (CONDITIONAL — BLOCKED ON G1 MSVC BUILD VERIFICATION)`**

Per the Phase 13.0 Go/No-Go criteria, **GO requires `G1 PASS`, `G2 PASS`, `G3 PASS`, `G4 PASS`, and `G7 PASS` (or credible blocked release plan)**. Because this non-elevated Windows host lacks VS 2022 Build Tools (MSVC v143 + ATL), Windows SDK, LLVM (`libclang.dll`), and admin rights for 8.3 short paths, **`G1` cannot pass today**, so migration (`Phase 13.1`) must **wait** until `G1` + `G2` pass on an MSVC-equipped environment.

**Important positive finding:** Servo's **multi-tab architecture itself (`G3`, `G4`) PASSED empirically** — 10 true in-window tabs ran cleanly with `errs=0`, beating Brave's Working Set (`309–479 MB` vs `867–980 MB`) and beating the `<= 800 MB` Private Bytes target on light/mixed/JS workloads in single-process mode (`517–577 MB`).

---

## 2. Gate-by-Gate Evidence Matrix

| Gate | Requirement | Status | Key Evidence |
|---|---|---|---|
| **G1** | Reproducible MSVC build | **`FAIL`** *(Environmental)* | GNU host & `--target x86_64-pc-windows-msvc` both exit `101` on `glslopt v0.1.14` (`timespec_get`); VS 2022/ATL/WinSDK/LLVM/Admin absent ([WINDOWS-TOOLCHAIN-REPORT.md](WINDOWS-TOOLCHAIN-REPORT.md)) |
| **G2** | Feasible `libservo` embedding | **`CONDITIONAL`** | Complete `servo 0.9.0` API verified (`ServoBuilder`/`WebView`/`WebViewDelegate`/`winit 0.30`); 9-step POC written; compile blocked on `G1` ([LIBSERVO-EMBEDDING-REPORT.md](LIBSERVO-EMBEDDING-REPORT.md)) |
| **G3** | Viable shared multi-tab architecture | **`PASS`** | Native `WebViewCollection` sharing 1 `RenderingContext`; live WebDriver test opened 10 independent tabs in 1 window (`errs=0`, switch `2.8–15.8 ms`, clean `10→1` close) ([MULTI-TAB-POC-RESULTS.md](MULTI-TAB-POC-RESULTS.md)) |
| **G4** | Reproducible memory benchmark | **`PASS`** | Full 15-scenario run across Servo `1P`/`-M`, Brave `159.1.101.67`, Helix `0fbe421`, `N=5` startup, and 4 live HTTPS sites ([PHASE-13.0-BENCHMARK-REPORT.md](PHASE-13.0-BENCHMARK-REPORT.md)) |
| **G5** | Acceptable memory behavior (`10 tabs <= 800 MB`) | **`CONDITIONAL`** | `1P`: **`517.50–576.54 MB`** (light/mixed/JS **PASS**), `media` **`805.46 MB`** (`+5.5 MB`). **`-M`: `1,080.89–1,524.89 MB` (`21–22` procs — FAIL)**; single `github.com` tab = **`823.48 MB`**. Needs stripping GStreamer + fixing 2-proc/tab + tab suspension |
| **G6** | Dependency distribution manageable | **`CONDITIONAL`** | Official zip `275.88 MB` / `91` DLLs: **`86` DLLs (`161.9 MB`, `96.2%`) are optional GStreamer/FFmpeg/GLib/OpenSSL-1.1.x**; live `-M` child loads **EOL OpenSSL 1.1.x + `avcodec-59.dll` (92.73 MB)** even on `example.com`! Omitting `media-gstreamer` shrinks dist to `~114 MB` ([SERVO-WINDOWS-DISTRIBUTION-AUDIT.md](SERVO-WINDOWS-DISTRIBUTION-AUDIT.md)) |
| **G7** | Windows sandbox architecture feasible | **`CONDITIONAL`** | Live Win32 audit proved Servo `-M` child runs **`Medium (0x2000)`**, `is_app_container=false`, `is_token_restricted=false`. Solvable via `helix-sandbox` + minimal upstream `ContentProcessSpawner` hook — **hard blocker before any public release** ([WINDOWS-SANDBOX-FEASIBILITY.md](WINDOWS-SANDBOX-FEASIBILITY.md)) |

---

## 3. Summary of Key Measurements
- **Startup (`N=5` warm median / P95):** Servo headless **`219.2 / 235.1 ms`** (cold `256.3 ms`) vs Helix window est. `1,598.5 / 1,644.4 ms` (cold `2,124.1 ms`).
- **10-Tab Mixed (`1` window):** Brave **`458.42 MB` Priv / `904.10 MB` WS / `77.47 MB` GPU** | Servo `1P` **`517.50 MB` Priv / `309.16 MB` WS / `153.71 MB` GPU** | Servo `-M` **`1,080.89 MB` Priv / `1,763.80 MB` WS / `119.65 MB` GPU** (`21` procs).
- **Reclamation (`10 → 1` tab, 5s settle):** Servo `-M` killed 18–20 of 20 child procs and reclaimed **`707–1,089 MB` Private**; Servo `1P` reclaimed **`186–362 MB`**.
- **JS Heavy (`60k` obj + sort):** Servo `1P` **`40 ms`** / `-M` **`33 ms`** (Phase 12 Helix QuickJS-NG = `149 ms`).

---

## 4. Remaining Blockers & Fallback Strategy
1. **Immediate Blocker (`G1`):** Install VS 2022 Build Tools (`VC.Tools.x86.x64`, `VC.ATL`, `Windows11SDK`), `LLVM.LLVM`, and enable 8.3 short filenames (elevated). Re-run `poc-libservo-embed`.
2. **Pre-Release Security Blocker (`G7`):** Patch `servo-constellation::sandboxing` with `ContentProcessSpawner` and wrap content processes with Windows `AppContainer` + Job Object + mitigations.
3. **Pre-Release Supply-Chain & RAM Blocker (`G5`/`G6`):** Disable `media-gstreamer` in content processes (eliminates EOL OpenSSL 1.1.x + `avcodec-59.dll`), fix 2-proc-per-tab spawning, add image-cache cap & tab suspension.
4. **Fallback if `G1` fails after MSVC install:** Pivot back to Phase 12 Option C (`Stylo` + `Taffy` + `html5ever` + selective crates) via a new ADR.

## 5. Companion Reports (All in `docs/phase-13.0/`)
- [phase-13.0-audit.md](phase-13.0-audit.md) | [WINDOWS-TOOLCHAIN-REPORT.md](WINDOWS-TOOLCHAIN-REPORT.md) | [LIBSERVO-EMBEDDING-REPORT.md](LIBSERVO-EMBEDDING-REPORT.md) | [MULTI-TAB-ARCHITECTURE-ANALYSIS.md](MULTI-TAB-ARCHITECTURE-ANALYSIS.md) | [MULTI-TAB-POC-RESULTS.md](MULTI-TAB-POC-RESULTS.md) | [PHASE-13.0-BENCHMARK-REPORT.md](PHASE-13.0-BENCHMARK-REPORT.md) | [SERVO-WINDOWS-DISTRIBUTION-AUDIT.md](SERVO-WINDOWS-DISTRIBUTION-AUDIT.md) | [WINDOWS-SANDBOX-FEASIBILITY.md](WINDOWS-SANDBOX-FEASIBILITY.md) | [PHASE-13.1-IMPLEMENTATION-PLAN.md](PHASE-13.1-IMPLEMENTATION-PLAN.md)
