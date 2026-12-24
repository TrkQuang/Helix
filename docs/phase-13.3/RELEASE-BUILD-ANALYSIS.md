# Phase 13.3 — Release Build Analysis (Milestone 13.3.7)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.3-memory-engineering`  
**Toolchain:** `rustc 1.99.1-x86_64-pc-windows-msvc`, VS 2022 Build Tools `17.14.38010.16`, LLVM `23.1.7`  
**Host:** `i5-12500H`, `7.63 GB` RAM, Windows 11 Build `26300`

---

## 1. `[profile.release]` Configuration (`crates/helix-servo-shell/Cargo.toml`)

```toml
[profile.release]
opt-level = 3
debug = false
strip = "symbols"
lto = "thin"
codegen-units = 4
panic = "unwind"
```

- **`panic = "unwind"` preserved:** Servo installs custom panic hooks (`should_panic_hook_suppress_termination`) to keep the browser alive when a single sub-thread panics.
- **`lto = "thin"` + `codegen-units = 4` + `CARGO_BUILD_JOBS = 2`:** completed cleanly on the 7.63 GB RAM laptop with **zero OOM / `LNK1102`** (`44m 09s` cold release build).
- **`[profile.dev]` untouched:** development workflow remains fast and separate.

---

## 2. Binary & PE Section Comparison (`dumpbin /dependents`)

| Metric | Phase 13.2 Dev (`debug=0`) | Phase 13.3 Release (`thin LTO`, stripped) | Delta |
|---|---:|---:|---:|
| **Executable size** | `185,191,936` B (`176.61 MB`) | **`114,387,456` B (`109.09 MB`)** | **−38.2% (−67.52 MB)** |
| **`.text` (code)** | `0x7AF3000` (`122.95 MB`) | **`0x4455000` (`68.33 MB`)** | **−44.4%** |
| **`.rdata`** | `0x20E1000` (`32.88 MB`) | **`0x1916000` (`25.09 MB`)** | **−23.7%** |
| **`.rodata`** | `0xC49000` (`12.29 MB`) | `0xC49000` (`12.29 MB`) | 0.0% |
| **`.pdata`** | `0x760000` (`7.38 MB`) | **`0x2DB000` (`2.86 MB`)** | **−61.2%** |
| **`.data`** | `0x95000` (`0.58 MB`) | **`0x38000` (`0.22 MB`)** | **−62.4%** |
| **`.reloc`** | `0x93000` (`0.57 MB`) | **`0x5E000` (`0.37 MB`)** | **−36.0%** |
| **Imported DLLs** | `35` (OS/CRT only) | **`35` (OS/CRT only)** | **0 forbidden DLLs** |

### Comparison vs Brave Stable (`159.1.101.68`)
- `brave.exe`: `4.51 MB` stub + `chrome.dll`: **`327.74 MB`** (`343,663,184 B`) = **`332.25 MB`** core engine.
- Helix Phase 13.3 Release (`helix-servo.exe`, self-contained): **`109.09 MB`** (**−67.2%** smaller!).

---

## 3. Security Verification on Release Binary

Live check via `tools/verify_appcontainer_token.ps1` (10 tabs across 3 origins):
```text
PID=4976  IsAppContainer=True  SID=S-1-15-2-3234087023-... Integrity=Low (0x1000) Caps=0 EnabledPrivs=[SeChangeNotifyPrivilege] InJob=True StrictHandle=True NoChildProc=True Handles=305
PID=6180  IsAppContainer=True  SID=S-1-15-2-3234087023-... Integrity=Low (0x1000) Caps=0 EnabledPrivs=[SeChangeNotifyPrivilege] InJob=True StrictHandle=True NoChildProc=True Handles=341
PID=20924 IsAppContainer=False SID=none                    Integrity=Medium (0x2000) Caps=0 EnabledPrivs=[SeChangeNotifyPrivilege] InJob=True StrictHandle=False NoChildProc=False Handles=938
PID=21352 IsAppContainer=True  SID=S-1-15-2-3234087023-... Integrity=Low (0x1000) Caps=0 EnabledPrivs=[SeChangeNotifyPrivilege] InJob=True StrictHandle=True NoChildProc=True Handles=305
LEFTOVER=0
```
Every renderer runs inside zero-capability `AppContainer` (`3` renderers for `10` tabs across `3` origins).
