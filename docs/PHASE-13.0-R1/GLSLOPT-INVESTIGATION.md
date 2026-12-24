# Helix Browser — Phase 13.0-R1 `glslopt v0.1.14` Investigation

- **Date:** `2026-12-24`
- **Milestone:** `13.0-R1.4`
- **Status:** **RESOLVED WITH ZERO SOURCE PATCHES** (pure host-toolchain mismatch; compiles cleanly under MSVC `cl.exe 19.44.35230`)

---

## 1. Exact Dependency Chain
Verified via `cargo tree -i glslopt` against `servo = "0.9.0"`:
```text
poc-servo-msvc v0.1.0
└── servo v0.9.0
    └── webrender v0.70.1
        └── [build-dependencies] glslopt v0.1.14
```
Because `glslopt` is a **`[build-dependencies]`** crate of `webrender`, Cargo compiles its C/C++ Mesa GLSL optimizer using the **HOST** C/C++ compiler — even if `--target x86_64-pc-windows-msvc` is passed from a `x86_64-pc-windows-gnu` host!

## 2. Exact Root Cause (No Patch Needed)
In `%USERPROFILE%\.cargo\registry\src\...\glslopt-0.1.14\build.rs:14–19`:
```rust
if cfg!(target_os = "windows") {
    build.define("_USE_MATH_DEFINES", None);
} else {
    build.define("HAVE_PTHREAD", None);
    build.define("HAVE_TIMESPEC_GET", None);
}
```
And in `glsl-optimizer/include/c11/threads_win32.h:643`:
```c
#ifndef HAVE_TIMESPEC_GET
static inline int
timespec_get(struct timespec *ts, int base) { ... }
#endif
```
- **Under MinGW64 UCRT (`gcc.exe` 16.2.0, `x86_64-pc-windows-gnu` host):** `time.h:252` declares `int __CRTDECL timespec_get(...)` (non-static), causing a hard compile error: `static declaration of 'timespec_get' follows non-static declaration`.
- **Under MSVC (`cl.exe 19.44.35230`, `x86_64-pc-windows-msvc` host):** Microsoft's MSVC + UCRT handles `threads_win32.h` cleanly without error — zero dependency patch required!

## 3. Verification Proof (`-vv` Build Log)
- **Command (inside `VsDevCmd.bat -arch=x64 -host_arch=x64`):**
  `cargo +1.99.1-x86_64-pc-windows-msvc run -vv -j 2 --manifest-path ...\glslopt-msvc-probe\Cargo.toml`
- **Occurrences of `gcc.exe` in entire `-vv` log:** **`0`** (zero MinGW fallback!)
- **Result:** `glslopt v0.1.14` native C/C++ build script and `libglslopt-9e0032e8f4122164.rlib` **compiled cleanly with 0 errors**. After fixing the probe's enum casing (`Target::OpenGles30`), `cargo +1.99.1-x86_64-pc-windows-msvc run` linked and executed cleanly:
  ```text
  GLSLOPT_MSVC_PROBE_OK ctx=0xe7eecff950
  ```

## 4. Classification & Patch Policy
- **Classification:** **Toolchain mismatch** (host was GNU instead of MSVC), **not** an unbuildable dependency.
- **Patches applied to `glslopt`:** **NONE.**
- **Upstream note:** If someone ever needs `glslopt` on modern MinGW64 UCRT hosts, `build.rs` would need `-DHAVE_TIMESPEC_GET` when targeting UCRT; unnecessary on Servo's supported `x86_64-pc-windows-msvc` host toolchain.
