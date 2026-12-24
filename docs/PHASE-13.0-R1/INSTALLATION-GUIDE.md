# Helix Browser — Phase 13.0-R1 Windows MSVC Installation Guide

- **Date:** `2026-12-24`
- **Milestone:** `13.0-R1.2`
- **References:** [ENVIRONMENT-AUDIT.md](ENVIRONMENT-AUDIT.md), [../phase-13.0/WINDOWS-TOOLCHAIN-REPORT.md](../phase-13.0/WINDOWS-TOOLCHAIN-REPORT.md), [../phase-13.0/PHASE-13.0-REPORT.md](../phase-13.0/PHASE-13.0-REPORT.md), `ADR-0006`, `ADR-0041`.
- **Why User Action Is Required:** Current session runs as `WEINDEV\shuut` with **`IsAdmin = False`**. Per Phase 13.0-R1 policy, the agent will **not** attempt to elevate or run Administrator installers automatically.

---

## 1. Minimal Component Checklist (No Duplicate Installs)

| Component | Status | Action Required | Approximate Disk Impact | Reason |
|---|---|---|---|---|
| `git.exe` / `python.exe` (3.13) | Already installed | **Keep (skip)** | `0` | Present on `PATH` |
| `cmake.exe` / `ninja.exe` (WinLibs MinGW64) | Already installed | **Keep (skip)** | `0` | Present on `PATH` (avoid duplicate installs) |
| `stable-x86_64-pc-windows-gnu` | Already installed | **Keep (skip)** | `0` | Preserves existing Helix Phase 1–11 GNU build |
| **Visual Studio Build Tools 2022** (`MSVC v143` x64/x86) | Missing | **Install (Admin)** | `~3.0 GB` | Required `cl.exe`, `link.exe`, `lib.exe`, C/C++ runtime for `glslopt` / `webrender` / `servo` |
| **Windows 11 SDK** (`22621`) | Missing | **Install (Admin)** | `~1.5 GB` | Required `rc.exe`, Win32 headers, import libraries (`kernel32.lib`, etc.) |
| **C++ ATL** (`VC.ATL`) | Missing | **Install (Admin)** | `~0.1 GB` | Optional precaution if `mozjs_sys` falls back to source build (`windows.configure:208–281`) |
| **LLVM** (`LLVM.LLVM`) | Missing | **Install (Admin)** | `~0.7 GB` | Required `libclang.dll`, `clang.exe`, `clang-cl.exe` for `bindgen` / `mozjs_sys` |
| **Rust MSVC host toolchain** (`1.99.1-x86_64-pc-windows-msvc`) | Missing (only std target added) | **Install (Normal User)** | `~1.2 GB` | Matches `servo v0.9.0` `rust-toolchain.toml` (`channel = "1.99.1"`) without overwriting GNU default |

Total estimated footprint: **`~6.5 GB`** (host `C:` currently has **`244.82 GB` free**).

> [!IMPORTANT]
> **NTFS 8.3 Short Filenames Policy — DO NOT Enable Proactively!**
> Source inspection of `mozjs_sys-153.8.0-0/build.rs:78–99` proved SpiderMonkey downloads a **prebuilt static archive by default**. The `GetShortPathNameW` (8.3 short name) check in `util.configure:116–145` executes **ONLY** if `MOZJS_FROM_SOURCE=1` or archive download fails. Therefore, **do NOT run `fsutil behavior set disable8dot3 0` now**; it is kept strictly as a conditional fallback in Section 4.

---

## 2. Step A — Commands Requiring **Administrator** PowerShell

Open **PowerShell as Administrator** (Start → search `PowerShell` → *Run as administrator*) and run:

```powershell
# 1. Visual Studio Build Tools 2022 (MSVC v143 + Windows 11 SDK + C++ ATL)
winget install --id Microsoft.VisualStudio.2022.BuildTools --exact `
  --override "--wait --passive --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.VC.ATL --add Microsoft.VisualStudio.Component.Windows11SDK.22621"

# 2. LLVM (provides clang.exe, clang-cl.exe, libclang.dll for bindgen/mozjs_sys)
winget install --id LLVM.LLVM --exact
```

*Security impact:* Official Microsoft & LLVM signed packages via `winget`. Does **not** disable Windows Defender, UAC, SmartScreen, or alter NTFS settings.

---

## 3. Step B — Commands for **Normal User** PowerShell (NO Admin Needed)

After Step A completes, open a **normal PowerShell window** and run:

```powershell
# Add Servo v0.9.0 pinned Rust MSVC host toolchain WITHOUT changing your GNU default!
rustup toolchain install 1.99.1-x86_64-pc-windows-msvc --profile default
```

*(Note: Once installed, tell the assistant so Milestones `13.0-R1.3` through `13.0-R1.8` can verify `VsDevCmd.bat` / `cl.exe` / `link.exe` / `libclang.dll`, compile a minimal C++ probe, investigate `glslopt` under MSVC, and execute the full Servo `0.9.0` MSVC build proof.)*

---

## 4. Conditional Fallback ONLY (Do NOT Run Unless Prebuilt `mozjs_sys` Archive Fails)

Only if Milestone `13.0-R1.5` proves `mozjs_sys` fails to fetch its prebuilt archive and falls back to `MOZJS_FROM_SOURCE` with `GetShortPathName returned a long path name`:
```powershell
# Administrator PowerShell — ONLY if explicitly needed after R1.5 diagnostic
fsutil behavior set disable8dot3 0
```
*(Note: Changing `disable8dot3` only affects newly created directories/files; existing folders require reinstall or `fsutil file setshortname`.)*

---

## 5. Rollback / Uninstall Instructions

Every step above is cleanly reversible:
```powershell
# Normal user PowerShell:
rustup toolchain uninstall 1.99.1-x86_64-pc-windows-msvc

# Administrator PowerShell:
winget uninstall --id LLVM.LLVM --exact
winget uninstall --id Microsoft.VisualStudio.2022.BuildTools --exact
```
Your existing `stable-x86_64-pc-windows-gnu` toolchain, WinLibs MinGW64 (`gcc`/`cmake`/`ninja`), Git, Python, and Helix production crates remain completely untouched.
