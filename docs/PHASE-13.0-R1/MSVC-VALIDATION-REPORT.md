# Helix Browser — Phase 13.0-R1 MSVC Build Environment Validation Report

- **Date:** `2026-12-24`
- **Milestone:** `13.0-R1.3`
- **Status:** **PASS** (MSVC C/C++ compiler, linker, ATL, Windows 11 SDK, LLVM/`libclang.dll`, Rust `1.99.1-x86_64-pc-windows-msvc`, and `cc-rs` resolution all verified by real compilation, linking, and execution)

---

## 1. Installed Toolchain Inventory

| Component | Verified Version / Path |
|---|---|
| **Visual Studio Build Tools 2022** | `17.14.38010.16` — `C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools` |
| **`VsDevCmd.bat`** | `...\Common7\Tools\VsDevCmd.bat` (`-arch=x64 -host_arch=x64`) |
| **`cl.exe` (C/C++ Compiler)** | `Microsoft (R) C/C++ Optimizing Compiler Version 19.44.35230 for x64` |
| **`link.exe` (Linker)** | `Microsoft (R) Incremental Linker Version 14.44.35230.0` |
| **`lib.exe` (Archiver)** | `MSVC\14.44.35207\bin\Hostx64\x64\lib.exe` |
| **C++ ATL (`atlbase.h`)** | `MSVC\14.44.35207\atlmfc\include\atlbase.h` (verified present & compiled!) |
| **Windows 11 SDK** | `10.0.22621.0` (`rc.exe` at `C:\Program Files (x86)\Windows Kits\10\bin\10.0.22621.0\x64\rc.exe`) |
| **LLVM / Clang / `libclang.dll`** | `clang version 23.1.7` (`6532c21545b74e8dbc62183785d397da73e2442e`), `Target: x86_64-pc-windows-msvc` (`clang.exe`, `clang-cl.exe`, `libclang.dll`, `lld-link.exe` at `C:\Program Files\LLVM\bin`) |
| **`rustc` (MSVC host)** | `1.99.1 (58cf8f9c3 2026-10-13)`, `host: x86_64-pc-windows-msvc`, `LLVM 23.1.1` |
| **`cargo` (MSVC host)** | `1.99.1 (5f94df478 2026-08-27)` |
| **Existing GNU Default Preserved** | `stable-x86_64-pc-windows-gnu` (`rustc 1.100.1`, untouched) |
| **`cmake` / `ninja`** | `cmake 4.4.4`, `ninja 1.13.2` (WinLibs MinGW64; `CMAKE_GENERATOR=<unset>`) |

---

## 2. Independent Smoke Build & Execution Proof

### A. Standalone C++17 + ATL + WinSDK + `timespec_get` Probe
- **File:** `scratch\phase13.0-r1-msvc\cpp-smoke\main.cpp`
- **Command (inside `VsDevCmd.bat -arch=x64 -host_arch=x64`):**
  `cl /nologo /EHsc /std:c++17 main.cpp /link oleaut32.lib && main.exe`
- **Actual Output:**
  ```text
  CPP_SMOKE_OK pid=18156 timespec_rc=1 atl_len=12
  ```
- **Proves:** MSVC C++ compiler, Windows SDK headers/import libs, ATL (`CComBSTR` + `atlbase.h`), UCRT `timespec_get`, and `link.exe` all work end-to-end.

### B. Rust + `cc-rs` Native Compiler Resolution Probe
- **Crate:** `scratch\phase13.0-r1-msvc\rust-cc-smoke\` (`cc = "1"`, checks `#ifdef _MSC_VER`)
- **Command:** `cargo +1.99.1-x86_64-pc-windows-msvc run -vv`
- **Actual Output:**
  ```text
  RUST_CC_PROBE_MSC_VER=1944
  ```
- **Proves:** `cc-rs` resolves **MSVC `cl.exe 19.44`** (NOT MinGW `gcc.exe`) and links cleanly via `link.exe`.
