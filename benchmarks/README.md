# Benchmarks

The Phase 1 pure-`std` microbenchmark lives in `crates/helix-core/examples/core_bench.rs` to keep `helix-core` completely dependency-free.

Run in release mode:

```powershell
cargo run --release --example core_bench -p helix-core
```

Recorded baseline results are tracked in [../PERFORMANCE.md](../PERFORMANCE.md). Statistical benchmarking via `criterion` is planned starting in Phase 2 (`helix-html`).
