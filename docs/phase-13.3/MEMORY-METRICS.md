# Phase 13.3 — Memory Metrics & Profiling Methodology (Milestone 13.3.1)

**Date:** 2026-12-24  
**Implementation:**
- Win32 backend: `crates/helix-sandbox/src/windows_sandbox.rs` (`query_process_memory_detailed`, `enumerate_child_pids`)
- Safe shell profiler: `crates/helix-servo-shell/src/memory_profiler.rs` (`#![forbid(unsafe_code)]`)
- Benchmark harness: `crates/helix-servo-shell/src/bin/memory_benchmark.rs` (`#![forbid(unsafe_code)]`)

---

## 1. Exact Windows APIs Used

| Metric | Win32 API | Notes |
|---|---|---|
| `private_bytes` (`PrivateUsage`) | `GetProcessMemoryInfo` (`PROCESS_MEMORY_COUNTERS_EX2`) | Unshared committed charge backed by RAM or pagefile. |
| `working_set_bytes` (`WorkingSetSize`) | `GetProcessMemoryInfo` (`PROCESS_MEMORY_COUNTERS_EX2`) | Total resident pages in this process (shared + private). |
| `working_set_private_bytes` (`PrivateWorkingSetSize`) | `GetProcessMemoryInfo` (`PROCESS_MEMORY_COUNTERS_EX2`) | **Exact kernel unshared resident RAM** (same column as Task Manager "Memory (active private working set)"). Verified supported on Windows 11 Build `26300`. |
| `working_set_shared_bytes` | Derived: `WorkingSetSize - PrivateWorkingSetSize` | Read-only shared DLL/EXE/section pages mapped into the process. |
| `shared_commit_bytes` (`SharedCommitUsage`) | `PROCESS_MEMORY_COUNTERS_EX2` | Shared commit charge. |
| `handle_count` | `GetProcessHandleCount` | Live kernel handles. |
| `thread_count` & child PIDs | `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` | Exact parent→child process tree & OS thread count. |
| `cpu_user_ms` / `cpu_kernel_ms` | `GetProcessTimes` | Cumulative CPU time (100ns ticks → ms). |
| `is_app_container` | `helix_sandbox::inspect_process_sandbox` | Live kernel token check (`TokenIsAppContainer`). |

Fallback: if `PROCESS_MEMORY_COUNTERS_EX2` fails on older Windows builds, `query_process_memory_detailed` falls back cleanly to `PROCESS_MEMORY_COUNTERS_EX` (`exact_private_ws = false`).

---

## 2. Why Naive `SUM(WorkingSetSize)` Misleads on Multi-Process Browsers

In a multi-process browser with 1 Browser + 10 Renderer processes:
- `helix-servo.exe` (and OS DLLs like `ntdll.dll`, `kernel32.dll`, `d3d11.dll`, `opengl32.dll`) are mapped **read-only once** in physical RAM and shared across all 11 processes.
- Summing `WorkingSetSize` across 11 processes counts those shared pages **11 times**!
- **True physical RAM pressure** is best represented by:
  - `SUM(working_set_private_bytes)` + one copy of shared image/DLL pages (`max_ws_shared_bytes` as upper-bound proxy), and
  - `SUM(private_bytes)` for total unshared committed memory.

We report `total_private_bytes`, `total_ws_private_bytes`, `max_ws_shared_bytes`, AND legacy `total_ws_sum_bytes` side-by-side in every benchmark CSV/JSON so nothing is hidden.
