# Helix Engine — Phase 13.0 Windows MSVC + LLVM Toolchain Report

- **Date:** `2026-12-24`
- **Target Version:** `servo = "0.9.0"` (`v0.9.0`, `rust-toolchain.toml` pins `channel = "1.99.1"`, MSRV `1.88.0`)
- **Isolated POC Path:** `scratch\phase13.0-servo-gate\poc-libservo-embed\`

---

## 1. Verified Facts — Official Servo `v0.9.0` Windows Build Prerequisites
From `https://raw.githubusercontent.com/servo/book/main/src/building/windows.md` and `servo/servo` `v0.9.0` `rust-toolchain.toml` & `ports/servoshell/Cargo.toml`:
1. **`rustup` default host:** `x86_64-pc-windows-msvc` (NOT `x86_64-pc-windows-gnu`).
2. **Rust channel:** `rust-toolchain.toml` pins `1.99.1` (components: `clippy`, `llvm-tools`, `rustc-dev`, `rustfmt`, `rust-src`).
3. **Visual Studio 2022 Build Tools (single VS version recommended):**
   - `Microsoft.VisualStudio.Component.VC.Tools.x86.x64` (MSVC v143)
   - `Microsoft.VisualStudio.Component.VC.ATL` (C++ ATL x86/x64)
   - `Microsoft.VisualStudio.Component.Windows10SDK` or `Windows11SDK` (`>= 10.0.19041.0`)
4. **LLVM / `libclang.dll`:** Required for `mozjs_sys` / `bindgen` (`LIBCLANG_PATH` pointing to 64-bit `clang.dll`/`libclang.dll`).
5. **Windows 8.3 short filenames enabled on build/SDK volume:** Required by SpiderMonkey (`mozjs` issue `#26010`; `fsutil behavior set disable8dot3 0` requires Administrator UAC before installing VS/WinSDK!).
6. **`uv`** (Python environment manager) and `.\mach bootstrap` / `.\mach build` for building `servoshell` directly.
7. **Feature isolation:** `ports/servoshell/Cargo.toml` defines `default = ["default_base", "media-gstreamer"]` — GStreamer is **optional** and can be omitted by targeting `default_base` or `servo` `--no-default-features`.

## 2. Verified Facts — Host Environment Audit
| Component | Status on This Host | Exact Detail |
|---|---|---|
| OS & Free Disk | Ready | Windows 11 Build `26300`, `244.82 GB` free on `C:` |
| RAM | **Tight Risk** | `8 GB` DDR4-3200 single-channel (`7,812.9 MB` visible; high swap risk linking `mozjs`) |
| Elevation | **Missing** | **`IS_ADMIN = False`** (blocks VS Build Tools install & `fsutil 8dot3name` query/config) |
| `x86_64-pc-windows-gnu` | Installed | `rustc 1.100.1`, WinLibs MinGW-W64 `gcc 16.2.0` |
| `x86_64-pc-windows-msvc` target | Added (user-space) | Added via `rustup target add x86_64-pc-windows-msvc` (default host untouched!) |
| VS 2022 Build Tools / `cl.exe` / `link.exe` | **MISSING** | Not found in PATH or `C:\Program Files (x86)\Microsoft Visual Studio` |
| Windows Kits / SDK 10/11 | **MISSING** | `C:\Program Files (x86)\Windows Kits\10` does not exist |
| LLVM / `clang.exe` / `libclang.dll` | **MISSING** | `C:\Program Files\LLVM` does not exist |
| `uv` | **MISSING** | Not installed |
| `winget` packages available | Verified | `Microsoft.VisualStudio.2022.BuildTools` (`17.14.47`), `LLVM.LLVM` (`23.1.7`) |

## 3. Experimental Observations — Real Build Attempts

### Attempt 1 (Phase 12 — GNU host, `servo = "0.9.0"`)
- **Command:** `cargo check --manifest-path ...\poc-servo-embed\Cargo.toml`
- **Exit Code:** `101` (`748` packages locked)
- **Root Cause:** `glslopt v0.1.14` (build-time C optimizer for `webrender`) failed under `gcc.exe` (`x86_64-w64-mingw32` UCRT):
  `glsl-optimizer/include/c11/threads_win32.h:643:1: error: static declaration of 'timespec_get' follows non-static declaration`

### Attempt 2 (Phase 13.0 — GNU host cross-targeting `--target x86_64-pc-windows-msvc`)
- **Command:** `cargo check --target x86_64-pc-windows-msvc --manifest-path ...\poc-libservo-embed\Cargo.toml`
- **Exit Code:** `101` (**`814` packages locked**, `4m 4s`)
- **Root Cause:** Host build-script dependency **`glslopt v0.1.14`** still compiles for the **host** (`gcc.exe` on `x86_64-pc-windows-gnu`), reproducing the exact `timespec_get` error before reaching `mozjs_sys` or target linking.
- **Classification:** **Environmental Blocker** (host lacks MSVC v143 + ATL + WinSDK + LLVM `libclang.dll` + elevated UAC for VS install & 8.3 short filenames). Not worked around via source patches or version downgrades.

## 4. Reproducible Elevated Setup Instructions (To Unblock Gate `G1`)
Run in an **Administrator PowerShell** session:
```powershell
# 1. Ensure 8.3 short names are enabled BEFORE installing VS/WinSDK (SpiderMonkey requirement)
fsutil behavior set disable8dot3 0

# 2. Install VS 2022 Build Tools with VC v143, ATL, and Win11 SDK
winget install --id Microsoft.VisualStudio.2022.BuildTools --exact `
  --override "--wait --passive --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.VC.ATL --add Microsoft.VisualStudio.Component.Windows11SDK.22621"

# 3. Install LLVM (libclang.dll for bindgen/mozjs_sys)
winget install --id LLVM.LLVM --exact

# 4. In a new normal shell: add MSVC host toolchain (keeping GNU available if needed)
rustup toolchain install 1.99.1-x86_64-pc-windows-msvc
cargo +1.99.1-x86_64-pc-windows-msvc check --manifest-path <path>\poc-libservo-embed\Cargo.toml
```

## 5. Gate `G1` Verdict: **`FAIL (Environmental Block — MSVC/LLVM/Admin Absent)`**
Both `libservo` library build and `servoshell` source build are blocked on this non-elevated host until MSVC v143 + ATL + WinSDK + LLVM are installed. Zero undocumented patches or version swaps were applied.

## 6. Hypotheses & Unresolved Questions
- **Hypothesis:** Installing the elevated prerequisites above will clear `glslopt`, `mozjs_sys`, and `aws-lc-rs` compilation.
- **Unresolved Question:** Peak RAM and build duration compiling `mozjs_sys` + `lld-link` on an `8 GB` single-channel laptop (may require `jobs = 1` or `2` to avoid paging thrash / OOM).
