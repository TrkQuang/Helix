# Benchmarks

Pure-`std` release microbenchmarks live inside their owning crates to keep core crates dependency-free:

- **Phase 1 (`helix-core`)**: `cargo run --release --example core_bench -p helix-core`
- **Phase 2 (`helix-html`)**: `cargo run --release --example html_bench -p helix-html`
- **Phase 3 (`helix-dom` & `helix-events`)**: `cargo run --release --example dom_bench -p helix-dom`

Recorded baseline results are tracked in [../PERFORMANCE.md](../PERFORMANCE.md). Statistical benchmarking via `criterion` remains optional for deeper regression analysis.
