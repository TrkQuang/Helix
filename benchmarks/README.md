# Benchmarks

Pure-`std` release microbenchmarks live inside their owning crates to keep core crates dependency-free:

- **Phase 1 (`helix-core`)**: `cargo run --release --example core_bench -p helix-core`
- **Phase 2 (`helix-html`)**: `cargo run --release --example html_bench -p helix-html`
- **Phase 3 (`helix-dom` & `helix-events`)**: `cargo run --release --example dom_bench -p helix-dom`
- **Phase 4 (`helix-css`)**: `cargo run --release --example css_bench -p helix-css`
- **Phase 4 (`helix-style`)**: `cargo run --release --example style_bench -p helix-style`
- **Phase 5 (`helix-layout`)**: `cargo run --release --example layout_bench -p helix-layout`
- **Phase 6 (`helix-paint`)**: `cargo run --release --example paint_bench -p helix-paint`
- **Phase 7 (`helix-gpu`)**: `cargo run --release --example gpu_bench -p helix-gpu` (supports optional `high-power` / `low-power` / `software` arg)
- **Phase 8 (`helix-runtime`)**: `cargo run --release --example runtime_bench -p helix-runtime`
- **Phase 8 (`helix-window`)**: `cargo run --release --example window_bench -p helix-window` (opens a real OS window; captures `docs/phase-8/helix_phase8_browser_window.png`)
- **Phase 9 (`helix-js-runtime`)**: `cargo run --release --example js_bench -p helix-js-runtime`
- **Phase 10 (`helix-js-runtime`)**: `cargo run --release --example dom_js_bench -p helix-js-runtime`
- **Phase 10 showcase (`helix-browser`)**: `cargo run --example phase10_showcase -p helix-browser` (saves `docs/phase-10/helix_phase10_showcase.png`)
- **Phase 11 (`helix-sandbox`)**: `cargo build --release -p helix-browser; cargo run --release --example security_perf_bench -p helix-sandbox` (measures Origin/Site, CORS, CSP SHA-256, IPC framing, out-of-process `renderer-worker` startup/roundtrip, and OS `GetProcessMemoryInfo`)

Recorded baseline results are tracked in [../PERFORMANCE.md](../PERFORMANCE.md). Statistical benchmarking via `criterion` remains optional for deeper regression analysis.
