# HELIX ENGINE

> **Independent by architecture. Rust by design. Standards by discipline.**

Helix Engine is an independent, standards-oriented, modular browser engine written primarily in Rust. It is engineered as a long-term systems project with custom parsing, DOM, styling, layout, rendering, and runtime subsystems—never as a WebView wrapper or repackaged existing engine.

## Independence Policy

**Forbidden:**
- Embedding Chromium, Blink, CEF, Electron, WebKit, Gecko, or Servo as a runtime rendering backend.
- Copying existing browser engines wholesale and renaming them.
- Hidden browser-engine fallbacks or mock rendering presented as real rendering.

**Allowed:**
- Studying open-source browser engines (Servo, Ladybird, Gecko, Chromium) as architectural references.
- Reusing well-maintained, license-compatible standalone Rust libraries (evaluated individually in [docs/research/rust-dependencies.md](docs/research/rust-dependencies.md)).
- Implementing web standards independently against official WHATWG, W3C, and TC39 specifications.

## Current Project Status

| Phase | Scope | Status |
|-------|-------|--------|
| **Phase 0** | Research, architecture, ADRs, risk register, test strategy | Complete |
| **Phase 1** | Cargo workspace, `helix-core` primitives, `helix-browser` CLI, baseline benchmark | Complete |
| **Phase 2** | `helix-html` independent tokenizer, entities, `TreeSink`, tree builder, `html5lib-tests`, fuzzing, baseline bench | Complete (Baseline) |
| **Phase 3–13** | DOM, CSS, Style, Layout, Paint, GPU, JS VM, Fetch, Security, WPT, Perf | Planned |

See [ROADMAP.md](ROADMAP.md) for measurable acceptance criteria across all 14 phases.

## Current Workspace Layout

```text
HelixEngine/
├── .cargo/config.toml            # Bounded parallelism (jobs = 2) for 8 GB RAM host
├── Cargo.toml                    # Workspace manifest & lint policy
├── rustfmt.toml                  # Formatting rules
├── README.md
├── ARCHITECTURE.md
├── ROADMAP.md
├── ENGINEERING_DECISIONS.md
├── PERFORMANCE.md
├── crates/
│   ├── helix-core/               # Zero-dependency safe Rust core primitives
│   ├── helix-html/               # Independent WHATWG §13.2 tokenizer & tree builder
│   └── helix-browser/            # CLI shell (`helix`) with `self-check` & `parse-html`
├── benchmarks/                   # Benchmark documentation & harness notes
├── examples/                     # Future runnable examples
├── tests/                        # Workspace & future conformance suite notes
├── tools/                        # Future developer & spec-sync tooling
└── docs/
    ├── architecture/
    ├── implementation/
    ├── performance/
    ├── research/
    └── testing/
```

Crates for Phases 2–13 (`helix-html`, `helix-dom`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`, `helix-gpu`, `helix-js`, `helix-network`, `helix-fetch`, `helix-events`, `helix-storage`, `helix-security`) are created incrementally when their phase begins (see ADR-0001 in [ENGINEERING_DECISIONS.md](ENGINEERING_DECISIONS.md)).

## Development Commands

```powershell
# Format check
cargo fmt --all -- --check

# Lint (warnings denied)
cargo clippy --workspace --all-targets -- -D warnings

# Run all workspace tests
cargo test --workspace

# Run Phase 1 & 2 CLI commands
cargo run --bin helix -- --version
cargo run --bin helix -- info
cargo run --bin helix -- self-check
cargo run --bin helix -- parse-html "<!DOCTYPE html><p>Hello &amp; <b>world</b>"

# Run release microbenchmarks
cargo run --release --example core_bench -p helix-core
cargo run --release --example html_bench -p helix-html
```

## Documentation Index

- [ARCHITECTURE.md](ARCHITECTURE.md) — Pipeline, crate dependency DAG, invariants, and process model
- [ROADMAP.md](ROADMAP.md) — Phases 0–13 with measurable acceptance criteria
- [ENGINEERING_DECISIONS.md](ENGINEERING_DECISIONS.md) — Architecture Decision Records (ADR-0001–ADR-0006)
- [PERFORMANCE.md](PERFORMANCE.md) — Host hardware, methodology, budgets, and measured baseline
- [docs/implementation/html-parser.md](docs/implementation/html-parser.md) — Phase 2 `helix-html` design, `TreeSink` contract, conformance, and gaps
- [docs/architecture/risk-register.md](docs/architecture/risk-register.md) — Critical technical risks & mitigations
- [docs/testing/strategy.md](docs/testing/strategy.md) — Testing, conformance (WPT/Test262), and fuzzing strategy
- [docs/research/servo-analysis.md](docs/research/servo-analysis.md)
- [docs/research/ladybird-analysis.md](docs/research/ladybird-analysis.md)
- [docs/research/chromium-architecture.md](docs/research/chromium-architecture.md)
- [docs/research/html-standard.md](docs/research/html-standard.md)
- [docs/research/css-standard.md](docs/research/css-standard.md)
- [docs/research/javascript-standard.md](docs/research/javascript-standard.md)
- [docs/research/rust-dependencies.md](docs/research/rust-dependencies.md)
