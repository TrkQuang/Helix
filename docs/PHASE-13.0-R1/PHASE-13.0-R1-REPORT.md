# Helix Browser — Phase 13.0-R1 Final Report
## MSVC Toolchain Recovery & Servo `0.9.0` Build Validation

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-13.0-r1-msvc-recovery` (branched from `feature/phase-13.0-servo-windows-gate` @ `4f47586`)
- **Production Workspace Integrity:** **`PROD_DIFF_LINES=0`** (zero edits to `crates/`, root `Cargo.toml`, or `Cargo.lock`; no push, no merge, no PR, Phase 13.1 **not** started).

---

## 1. Executive Summary

# **FINAL VERDICT: `CONDITIONAL GO`**

Blocker **`G1` (MSVC Build)** and **`G2` (`libservo` Embedding Build & Run)** are now **RESOLVED and PASS** with full empirical proof: **`servo = "=0.9.0"` compiled, linked, and executed a real HTTPS fetch (`https://example.com/` → `title="Example Domain"`, `status=Complete`, `elapsed_ms=540`, `RC=0`) on Windows 11 using MSVC `19.44.35230` + `link.exe` + LLVM `23.1.7` + Rust `1.99.1-x86_64-pc-windows-msvc` — with ZERO source patches, ZERO NTFS `disable8dot3` changes, ZERO GStreamer, and ZERO OpenSSL 1.1.x EOL DLLs.**

The decision is **`CONDITIONAL GO`** (not unconditional `GO`) because gates **`G5`**, **`G6`**, and **`G7`** still carry explicit, mandatory remediation conditions before public release (listed in Section 14).

| Gate | Phase 13.0 | Phase 13.0-R1 | Key Evidence |
|---|---|---|---|
| **G1** | `FAIL` | **`PASS`** | Full Servo `0.9.0` compile + MSVC `link.exe` + runnable `.exe` (`10m 51s`, `749` pkgs, `0` patches) |
| **G2** | `CONDITIONAL` | **`PASS`** | `poc-servo-msvc.exe` embedded `ServoBuilder`/`WebView`/`SoftwareRenderingContext` & loaded `https://example.com/` (`RC=0`) |
| **G3** | `PASS` | **`PASS`** | Inherited from Phase 13.0 (10 true in-window tabs, `errs=0`) |
| **G4** | `PASS` | **`PASS`** | Inherited from Phase 13.0 (15-scenario benchmark report) |
| **G5** | `CONDITIONAL` | **`CONDITIONAL`** | `-M` 10-tab RAM (`1,081–1,525 MB`) & single GitHub tab (`823 MB`) still require stripping GStreamer + pooling + tab suspension |
| **G6** | `CONDITIONAL` | **`CONDITIONAL`** | Core build verified with **`0` sidecar DLLs / `0` OpenSSL 1.1.x**; media replacement (MediaFoundation / OpenSSL-3 GStreamer) deferred |
| **G7** | `CONDITIONAL` | **`CONDITIONAL`** | Servo `-M` content proc still runs `Medium (0x2000)` without `AppContainer` until `ContentProcessSpawner` hook + `helix-sandbox` wrapping |

---

## 2. Initial Blocker
In Phase 13.0, both GNU host and `--target x86_64-pc-windows-msvc` cross-target failed at `glslopt v0.1.14` (`timespec_get` static vs non-static collision with MinGW UCRT `time.h:252`), because the host lacked VS 2022 Build Tools (MSVC v143), ATL, Windows SDK, LLVM (`libclang.dll`), and Rust MSVC host toolchain.

## 3. Environment Audit (`13.0-R1.1`)
Full forensic audit in [ENVIRONMENT-AUDIT.md](ENVIRONMENT-AUDIT.md) confirmed via 7 registry probes, 10 disk root scans, and PATH/off-PATH binary searches that MSVC/WinSDK/LLVM were genuinely absent (not a PATH issue), while `cmake`/`ninja` (WinLibs MinGW64), `git`, `python` 3.13, and `stable-x86_64-pc-windows-gnu` were already installed.

## 4. MSVC Installation (`13.0-R1.2`)
User completed elevated `winget` installation per [INSTALLATION-GUIDE.md](INSTALLATION-GUIDE.md) (keeping `stable-x86_64-pc-windows-gnu` intact and leaving NTFS `disable8dot3` untouched):
- **VS 2022 Build Tools `17.14.38010.16`** (MSVC `14.44.35207` / `cl.exe 19.44.35230`, `link.exe 14.44.35230.0`, C++ ATL `atlbase.h`)
- **Windows 11 SDK `10.0.22621.0`** (`rc.exe`)
- **LLVM `23.1.7`** (`clang.exe`, `clang-cl.exe`, `libclang.dll`, `lld-link.exe`)
- **Rust `1.99.1-x86_64-pc-windows-msvc`** (`rustc 1.99.1 (58cf8f9c3 2026-10-13)`)

## 5. Compiler & Linker Verification (`13.0-R1.3`)
Full evidence in [MSVC-VALIDATION-REPORT.md](MSVC-VALIDATION-REPORT.md):
- Standalone C++17 + ATL + WinSDK + `timespec_get`: **`CPP_SMOKE_OK pid=18156 timespec_rc=1 atl_len=12`**
- Rust `cc-rs` resolution probe: **`RUST_CC_PROBE_MSC_VER=1944`** (confirmed `cl.exe`, zero `gcc.exe`)

## 6. `glslopt` Investigation (`13.0-R1.4`)
Full analysis in [GLSLOPT-INVESTIGATION.md](GLSLOPT-INVESTIGATION.md):
- Dependency chain: `poc-servo-msvc` → `servo v0.9.0` → `webrender v0.70.1` → `[build-dependencies] glslopt v0.1.14`.
- Root cause was strictly host-toolchain mismatch (GNU vs MSVC). Zero `gcc.exe` calls occurred under MSVC.
- Fixed probe (`Target::OpenGles30`) compiled, linked, and ran cleanly: **`GLSLOPT_MSVC_PROBE_OK ctx=0xe7eecff950`** (**0 patches applied**).

## 7. Servo `0.9.0` MSVC Build, Link & Run Results (`13.0-R1.5`)
Isolated crate: `scratch\phase13.0-r1-msvc\poc-servo-msvc\` (`servo = "=0.9.0"`, `default-features = false`, `features = ["aws-lc-rs", "bundled", "js_jit", "harfrust"]`, `[profile.dev] debug = 0`, `-j 2`).

| Stage | Status | Evidence |
|---|---|---|
| Dependency resolution (`Cargo.lock`) | **PASS** | `749` locked packages |
| Native C/C++ build scripts (`glslopt`, `aws-lc-rs`, `mozjs_sys`) | **PASS** | `glslopt` compiled via `cl.exe`; `mozjs_sys 153.8.0-0` linked **prebuilt static archive** (`js_static`, `jsapi`, `jsglue`) — zero `disable8dot3` needed! |
| Rust compilation (`servo` + deps) | **PASS** | `Finished dev profile [unoptimized] target(s) in 10m 51s` |
| MSVC linking (`link.exe 14.44.35230.0`) | **PASS** | `poc-servo-msvc.exe` = `182,673,920 B` (`174.21 MB` unoptimized dev, `PE32+ AMD64 0x8664`) |
| Live HTTPS execution | **PASS** | `SERVO_MSVC_RUN url=https://example.com/ status=Complete title="Example Domain" elapsed_ms=540 loaded=true` (`RUN_RC=0`, `WALL_MS=3971.6`) |

*(Note: `surfman` printed a benign dev-time warning suggesting `declare_surfman!()` for NVIDIA/Intel Optimus GPU selection symbols; harmless here and easy to add in Phase 13.1. Also note a cosmetic `echo ... & LINK` typo in `run_r15_servo.cmd` before `cargo` ran; `cargo` itself exited `0`.)*

## 8. Native Dependency Audit & 9. Distribution Findings (`13.0-R1.6`)
Full report in [DEPENDENCY-REDUCTION-ANALYSIS.md](DEPENDENCY-REDUCTION-ANALYSIS.md):
- **`poc-servo-msvc.exe` PE Imports:** **`30` direct DLLs** — **100% Windows OS / VC++ CRT / D3D11 / OpenGL32 / Crypt32**, **`0` sidecar DLLs**, **`0` GStreamer/FFmpeg/GLib**, **`0` OpenSSL 1.1.x EOL** (`FORBIDDEN_MEDIA_OPENSSL_DLLS: []`).
- Compared to official `servoshell.exe` (`91` bundled DLLs = `168.28 MB`), omitting `media-gstreamer` eliminates **`~162 MB` (96.2%) of DLL bloat** and removes the EOL OpenSSL 1.1.x attack surface. Enabling `WindowRenderingContext` (ANGLE) will add `libGLESv2.dll`/`libEGL.dll` (`5.68 MB`).

## 10. Helix Production Workspace Regression Results (`13.0-R1.7`)
Executed fresh sequentially on untouched `stable-x86_64-pc-windows-gnu`:
- `cargo fmt --all -- --check`: **PASS** (exit 0)
- `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (0 warnings across all 19 crates)
- `cargo run -p helix-browser -- self-check`: **PASS (`28/28`)**
- `cargo test --workspace`: **PASS (`318 passed; 0 failed; 0 ignored` across 101 suites)**
- `git diff --stat 4f47586..HEAD -- crates/ Cargo.toml Cargo.lock`: **`0` lines changed**

## 11. Remaining Risks & Pre-Release Conditions
1. **G5 (RAM — Engineering):** Re-measure `servo -M` 10-tab Private Bytes *without* `media-gstreamer`, fix 2-content-process-per-tab spawning, add `128 MB` decoded-image cache cap & tab suspension.
2. **G6 (Media — Engineering/Security):** Replace disabled `media-gstreamer` via isolated Windows MediaFoundation helper or OpenSSL-3-linked GStreamer (never ship OpenSSL 1.1.x; audit FFmpeg GPL/patent flags).
3. **G7 (Sandbox — Security Hard Blocker):** Add minimal `ContentProcessSpawner` hook to `servo-constellation::sandboxing` and wrap Windows content processes with `helix-sandbox` (`AppContainer` + Job Object + mitigations).
4. **Minor notes:** Unoptimized `dev` build took `10m 51s` / `174.21 MB`; release binary size & LTO timing should be measured in Phase 13.1. `tools/phase13_bench.ps1` retains a pre-existing 1-line UTF-8 BOM-only diff (untouched).

## 12. Rollback Instructions
No production files or Cargo manifests were altered. To remove the newly installed MSVC/LLVM/Rust-MSVC tools at any time:
```powershell
rustup toolchain uninstall 1.99.1-x86_64-pc-windows-msvc
winget uninstall --id LLVM.LLVM --exact
winget uninstall --id Microsoft.VisualStudio.2022.BuildTools --exact
```

## 13. Evidence & Logs (Outside Git Repo)
- `scratch\phase13.0-r1-msvc\servo_msvc_build.log` (`613` lines, full build output)
- `scratch\phase13.0-r1-msvc\poc-servo-msvc\target\debug\poc-servo-msvc.exe` (`174.21 MB`)
- `scratch\phase13.0-r1-msvc\{cpp-smoke,rust-cc-smoke,glslopt-msvc-probe}\`
- Reports: [ENVIRONMENT-AUDIT.md](ENVIRONMENT-AUDIT.md), [INSTALLATION-GUIDE.md](INSTALLATION-GUIDE.md), [MSVC-VALIDATION-REPORT.md](MSVC-VALIDATION-REPORT.md), [GLSLOPT-INVESTIGATION.md](GLSLOPT-INVESTIGATION.md), [DEPENDENCY-REDUCTION-ANALYSIS.md](DEPENDENCY-REDUCTION-ANALYSIS.md)

## 14. Recommendation for Phase 13.1 (Not Started)
Approve transitioning to **Phase 13.1** under **`CONDITIONAL GO`** with these owners/gates:
1. **Architecture / Shell Integration (Helix Team):** Implement `helix-servo-shell` with `1` `servo` instance (`default-features = false`, `aws-lc-rs`, `bundled`, `js_jit`, `harfrust`, `multiprocess`) + `N` `WebView`s inside existing `helix-window` (`winit 0.30`) + `chrome_ui`; add `declare_surfman!()`; measure release binary size & `-M` RAM without GStreamer (**closes G5**).
2. **Security (Helix Security Owner):** Implement `ContentProcessSpawner` hook + Windows `AppContainer` (`is_app_container == true` verified) before any public release (**closes G7**).
3. **Media / Distribution (Platform Owner):** Isolate Windows MediaFoundation or OpenSSL-3 media helper (**closes G6**).

**Phase 13.1 has NOT been started.**
