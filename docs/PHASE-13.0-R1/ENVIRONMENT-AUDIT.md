# Helix Browser — Phase 13.0-R1 Environment Forensics Audit

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-13.0-r1-msvc-recovery` (branched cleanly from `feature/phase-13.0-servo-windows-gate` @ `4f47586225edc5f8031daa29a71aef7e0dcb3f71`)
- **Milestone:** `13.0-R1.1` (Read-only forensics — zero installs, zero system changes, zero production edits)
- **Working Tree Note:** Existing unrelated 1-line UTF-8 BOM-only modification on `tools/phase13_bench.ps1` (`M tools/phase13_bench.ps1`, untouched and excluded from R1 commits).

---

## 1. Operating System & User Privileges

| Item | Verified Value |
|---|---|
| **OS Edition** | Microsoft Windows 11 Home Single Language |
| **Version / Build** | `10.0.26300` / Build `26300` |
| **Architecture** | `64-bit` (`x86_64`) |
| **User Identity** | `WEINDEV\shuut` |
| **Administrator Elevation** | **`False`** (`IsAdmin = False`) |
| **Free Disk (`C:`)** | `244.82 GB` (verified in Phase 13.0) |

---

## 2. Rust Toolchain (`rustup` / `rustc` / `cargo`)

| Item | Verified Value |
|---|---|
| **`rustup`** | `1.29.3 (edbc831ce 2026-11-02)` |
| **`rustc`** | `1.100.1 (20ddd0171 2026-11-25)` |
| **`cargo`** | `1.100.1 (3acc79c0c 2026-11-05)` |
| **Active / Default Toolchain** | `stable-x86_64-pc-windows-gnu` |
| **Installed Targets** | `x86_64-pc-windows-gnu`, `x86_64-pc-windows-msvc` *(std target only; host MSVC toolchain NOT installed)* |

---

## 3. Binary Lookup Matrix (PATH + Off-PATH Disk Scan)

Classification distinguishes **missing file everywhere**, **exists off-PATH**, **exists via MinGW64**, or **missing component**.

| Tool | On `PATH` | Off-PATH Disk Scan | Classification |
|---|---|---|---|
| `cl.exe` | `NONE` | `NONE` | **Không tìm thấy file** (chưa cài VS Build Tools / MSVC v143) |
| `link.exe` | `NONE` | `NONE` | **Không tìm thấy file** (chưa cài MSVC linker) |
| `lib.exe` | `NONE` | `NONE` | **Không tìm thấy file** (chưa cài MSVC archiver) |
| `rc.exe` | `NONE` | `NONE` | **Không tìm thấy file** (chưa cài Windows SDK) |
| `clang.exe` | `NONE` | `NONE` | **Không tìm thấy file** (chưa cài LLVM) |
| `clang-cl.exe` | `NONE` | `NONE` | **Không tìm thấy file** (chưa cài LLVM) |
| `libclang.dll` | `NONE` | `NONE` | **Không tìm thấy file** (chưa cài LLVM / `bindgen`) |
| `vswhere.exe` | `NONE` | `NONE` | **Không tìm thấy file** (chưa cài Visual Studio Installer) |
| `uv.exe` | `NONE` | `NONE` | **Không tìm thấy file** (chỉ cần nếu chạy `./mach` của Servo) |
| `cmake.exe` | WinLibs MinGW64 `...\mingw64\bin\cmake.exe` | Same | **Tồn tại trên PATH (MinGW64 WinLibs)** — không cần cài trùng |
| `ninja.exe` | WinLibs MinGW64 `...\mingw64\bin\ninja.exe` | Same | **Tồn tại trên PATH (MinGW64 WinLibs)** — không cần cài trùng |
| `git.exe` | `%LOCALAPPDATA%\Programs\Git\cmd\git.exe` | — | **Tồn tại trên PATH** — không cần cài trùng |
| `python.exe` | `%LOCALAPPDATA%\Programs\Python\Python313\python.exe` | — | **Tồn tại trên PATH** — không cần cài trùng |

---

## 4. Registry & Standard Disk Root Forensics

### Registry Probes (All 7 Missing)
- `HKLM:\SOFTWARE\Microsoft\VisualStudio\SxS\VS7` → **MISSING**
- `HKLM:\SOFTWARE\WOW6432Node\Microsoft\VisualStudio\SxS\VS7` → **MISSING**
- `HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots` → **MISSING**
- `HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows Kits\Installed Roots` → **MISSING**
- `HKLM:\SOFTWARE\LLVM\LLVM` → **MISSING**
- `HKLM:\SOFTWARE\WOW6432Node\LLVM\LLVM` → **MISSING**
- `HKCU:\SOFTWARE\LLVM\LLVM` → **MISSING**

### Standard Disk Roots
- `C:\Program Files\Microsoft Visual Studio` → `False`
- `C:\Program Files (x86)\Microsoft Visual Studio` → `False`
- `C:\Program Files (x86)\Windows Kits` → `False`
- `C:\Program Files\Windows Kits` → `False`
- `C:\Program Files\LLVM` → `False`
- `C:\Program Files (x86)\LLVM` → `False`
- `C:\Users\shuut\AppData\Local\Programs\LLVM` → `False`
- `C:\BuildTools` → `False`
- `C:\VisualStudio` → `False`
- `C:\Users\shuut\AppData\Local\Microsoft\WinGet\Packages` → `True` (contains WinLibs MinGW64 GCC/CMake/Ninja only)

**Forensic Conclusion:** This is **NOT** a misconfigured `PATH` issue. Visual Studio Build Tools 2022, MSVC v143, ATL, Windows 10/11 SDK, and LLVM/`libclang.dll` are genuinely **absent from both disk and registry**.

---

## 5. Build Environment Variables Snapshot

| Variable | Current Value |
|---|---|
| `CC`, `CXX`, `CFLAGS`, `CXXFLAGS` | `<unset>` |
| `LIBCLANG_PATH`, `LLVM_CONFIG_PATH` | `<unset>` |
| `WindowsSdkDir`, `VCINSTALLDIR`, `VCToolsInstallDir` | `<unset>` |
| `INCLUDE`, `LIB` | `<unset>` |
| `RUSTUP_HOME`, `CARGO_HOME` | `<unset>` |
| `CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER`, `RUSTFLAGS` | `<unset>` |
| `PATH` contains `mingw` | **`True`** |
| `PATH` contains `Visual Studio` / `MSVC` / `Windows Kits` | **`False`** |
| `PATH` contains `LLVM` | **`False`** |

---

## 6. Source-Verified Dependency Pre-Findings (`glslopt` & `mozjs_sys`)

Inspected directly in Cargo registry cache (`%USERPROFILE%\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\`):

1. **`glslopt v0.1.14` (`[build-dependencies]` of `webrender v0.70.1` ← `servo v0.9.0`):**
   - `build.rs:14–19` defines `_USE_MATH_DEFINES` on `cfg!(target_os = "windows")` and omits `HAVE_TIMESPEC_GET`.
   - `glsl-optimizer/include/c11/threads_win32.h:643` defines `static inline int timespec_get(...)` when `HAVE_TIMESPEC_GET` is unset, colliding with MinGW UCRT `time.h:252` (`int __CRTDECL timespec_get(...)`) whenever Cargo executes build scripts on the `x86_64-pc-windows-gnu` host.
   - Full MSVC compilation verification will run in Milestone `13.0-R1.4` once MSVC is installed.
2. **`mozjs_sys-153.8.0-0` (SpiderMonkey bindings):**
   - `build.rs:78–99` **downloads a prebuilt SpiderMonkey static library archive by default** when `MOZJS_FROM_SOURCE` is unset.
   - `mozjs/build/moz.configure/windows.configure:208–281` (`atlmfc\include`, `atlmfc\lib`) and `util.configure:116–145` (`GetShortPathNameW` / NTFS 8.3 short filenames) are **ONLY invoked if `MOZJS_FROM_SOURCE=1` or prebuilt-archive download fails**!
   - Therefore, system-wide NTFS `disable8dot3` **must NOT** be changed proactively (see [INSTALLATION-GUIDE.md](INSTALLATION-GUIDE.md)).
