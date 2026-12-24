# Helix Engine Phase 11 Memory & Performance Report

- **Date:** `2026-12-24`
- **Branch:** `feature/phase-11-security-isolation`
- **Command:** `cargo run --release -p helix-sandbox --example security_perf_bench`
- **Build:** `cargo build --release -p helix-browser` (finished in `4m 47s` with `[build] jobs = 2`; benchmark binary compiled in `14.33s`)
- **Toolchain:** `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu`), Windows PowerShell 5.1

> [!NOTE]
> All numbers below are direct, single-run `--release` measurements from `security_perf_bench.exe` on this host. No statistical outlier filtering, no fabricated metrics, and no unmeasured Chromium side-by-side claims are included. `GlobalAlloc` heap hook counts remain omitted in `#![forbid(unsafe_code)]` crates.

## 1. Security, CORS, CSP & IPC Microbenchmarks (`--release`)

| Benchmark | Iterations | Total Time | Per-Op Latency | Notes |
|---|---:|---:|---:|---|
| `is_same_site` (schemeful + curated PSL) | 10,000 pairs | `14.171 ms` | `1.42 us/op` | `hits=10000` |
| CORS preflight + `PreflightCache` + header filter | 5,000 | `5.558 ms` | `1.11 us/op` | Includes cache lookup & `ACEH` filtering |
| CSP parse + `ring::digest` SHA-256 check | 2,000 | `1.783 ms` | `0.89 us/op` | Hardware/ring SHA-256; zero custom crypto |
| `HLXI` v1 IPC encode + decode (`64 B`) | 1,000 | `0.773 ms` | `0.77 us/op` | Full framing + strict bounds check |
| `HLXI` v1 IPC encode + decode (`4 KiB`) | 1,000 | `1.413 ms` | `1.41 us/op` | Full framing + strict bounds check |
| `HLXI` v1 IPC encode + decode (`64 KiB`) | 1,000 | `95.345 ms` | `95.35 us/op` | Notable hotspot — see Section 4 |

## 2. Out-of-Process Sandboxed Worker Latency (`--release`)

Live subprocess spawned via `helix.exe renderer-worker` (PID `5080`), isolated with:
`win-job+strict-handles+no-child` (`job=true`, `mem_cap=true`, `no_child=true`, `ui_restrict=true`, `restricted_token_probe=true`, **`appcontainer=false (deferred)`**).

| Operation | Measured Latency | Notes |
|---|---:|---|
| Worker spawn + IPC handshake (cold) | `1,568.39 ms` | Full OS process launch of monolithic `helix.exe` + Job Object attach + pipe handshake |
| IPC `Ping` / `Pong` round-trip (100x avg) | `17.91 us` | Anonymous OS pipe round-trip |
| IPC `InitDocument` (HTML/DOM/CSP setup) | `4.30 ms` | First document initialization inside isolated worker |
| IPC `EvalJs` (script evaluation) | `0.11 ms` | Execution inside worker QuickJS-NG runtime |

## 3. Windows OS Process Memory Footprint (`GetProcessMemoryInfo`)

| Process State | Working Set (`WorkingSetSize`) | Private Commit (`PagefileUsage`) | Delta vs Idle Worker |
|---|---:|---:|---:|
| Broker (`security_perf_bench` host) | `12,263,424 B` (`11.70 MiB`) | `2,359,296 B` (`2.25 MiB`) | — |
| Sandboxed `renderer-worker` (idle) | `14,221,312 B` (`13.56 MiB`) | `2,920,448 B` (`2.79 MiB`) | baseline |
| Sandboxed `renderer-worker` (after DOM + JS) | `16,510,976 B` (`15.75 MiB`) | `3,555,328 B` (`3.39 MiB`) | `+2.19 MiB` WS / `+0.60 MiB` private |

### Multi-Process RAM Overhead Analysis
- Each isolated `renderer-worker` incurs **`2.79 MiB` private commit** when idle and **`3.39 MiB` private commit** after initializing a document with DOM + QuickJS-NG + CSP enforcement.
- Working set (`13.56 MiB`–`15.75 MiB`) is higher than private commit primarily because mapped executable/DLL pages are counted in working set (shared across processes using the same `helix.exe` image on Windows).
- Compared to Phase 9/10 QuickJS-only in-process heap measurements (`~99 KiB` idle JS / `~286 KiB` DOM+JS heap), the OS process + Rust runtime + std/DLL overhead adds **`~2.5 MiB`–`3.0 MiB` private commit per isolated worker**.
- **Unmeasured in Phase 11:** Dedicated GPU memory for out-of-process GPU compositing (`helix-gpu` remains in-process during interactive `helix open`), network service subprocess memory, and live multi-tab RSS scaling under heavy real-world websites.

## 4. Measured Bottlenecks & Optimization Roadmap

1. **64 KiB IPC encode/decode (`95.35 us/op`, ~670 MB/s single-pass equivalent including framing):** Investigate per-byte validation/copying vs slice-based `copy_from_slice` and checksum/codec implementation in `crates/helix-ipc`.
2. **Cold worker spawn + handshake (`1,568.39 ms`):** Measured against the full monolithic `helix.exe` binary (which links `wgpu`, `parley`, `winit`, and `rquickjs`). A dedicated lightweight `helix-renderer` binary or warm spare-worker pool (Phase 12+) is expected to reduce tab launch latency substantially.
3. **`is_same_site` (`1.42 us/op`):** Fine for navigation/subresource checks; if profiling shows it hot on high-fanout pages, cache registrable domain directly on `Origin`.
4. **Full `helix open` multi-process migration:** Interactive window tabs still render in-process in Phase 11 while `helix renderer-worker` proves real OS isolation and crash recovery. Moving tabs onto pooled sandboxed workers (with shared memory / GPU frame presentation) should be measured once integrated.
