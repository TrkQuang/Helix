# Helix Engine Performance Log

## Philosophy

1. **Measure before optimizing**: Every performance claim must be backed by reproducible command output recorded in this document.
2. **No fabricated numbers**: Targets and projections are labeled explicitly as *Targets*, never as measurements.
3. **Safety first**: Do not introduce `unsafe` optimizations unless profiling demonstrates a genuine bottleneck and safety invariants are documented and tested.

## Development Host Environment

Measured on `2026-12-23`:
- **OS**: Windows (PowerShell 5.1)
- **CPU**: 12th Gen Intel(R) Core(TM) i5-12500H (12 cores / 16 logical processors)
- **RAM**: 7.63 GB total visible (~0.72 GB free at initial audit)
- **Disk**: 253.57 GB free on `C:`
- **C Compiler**: MinGW-W64 GCC 16.2.0 (`x86_64-w64-mingw32`, Brecht Sanders WinLibs UCRT)
- **Cargo Build Parallelism**: `[build] jobs = 2` (`.cargo/config.toml`)
- **Rust Toolchain**: *Pending recording after Step 1 toolchain verification*

## Future Phase Performance Targets (Not Measurements)

These are engineering aspirations to guide benchmarking once the respective subsystems exist:
- **HTML parsing (`helix-html`)**: > 50 MB/s single-threaded on typical documents (Phase 2+).
- **CSS selector matching (`helix-style`)**: < 2 ms for 1,000 nodes / 500 rules (Phase 4+).
- **Layout (`helix-layout`)**: < 4 ms full pass for 1,000-box document (Phase 5+).
- **Frame pacing (`helix-gpu`)**: < 16.6 ms (60 fps) on representative static/scroll scenes (Phase 7+).

## How to Run the Phase 1 Benchmark

```powershell
cargo run --release --example core_bench -p helix-core
```

Future phases (starting Phase 2) will evaluate `criterion` for statistical regression benchmarks in `benchmarks/`.

## Measured Phase 1 Baseline

*Status: Pending execution in Step 6. Actual command output will be recorded verbatim here.*
