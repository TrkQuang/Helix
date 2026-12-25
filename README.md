<p align="center">
  <img src="assets/logo/helix-icon-256.png" alt="Helix Engine Logo" width="128" height="128" />
</p>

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
| **Phase 3** | `helix-dom` intrusive arena DOM + `TreeSink` + fragments, `helix-events` dispatch, WPT fragments, fuzzing | Complete (Baseline) |
| **Phase 4** | `helix-css` (Syntax 3, Selectors 4, Color 4, Registry), `helix-style` (Matching, Bloom, Cascade 5, Variables 1, DOM resolver) | Complete (Baseline) |
| **Phase 5** | `helix-layout` (BoxTree, FragmentTree, BFC, IFC, Intrinsic Sizing, Flexbox Level 1, Positioning, Overflow, Incremental Layout) | Complete (Baseline) |
| **Phase 6** | `helix-paint` (DisplayList, CSS 2.2 Stacking Contexts, CPU Software Rasterizer, Borders/`border-radius`, Parley/Swash Text Shaping, Headless PNG) | Complete (Baseline) |
| **Phase 7** | `helix-gpu` (`wgpu 31` backend, adapter selection/recovery, resource pools/budget, 4 WGSL pipelines, glyph atlas, headless readback, CPU fallback) | Complete (Baseline) |
| **Phase 8** | `helix-network`, `helix-runtime`, `helix-window`, `SurfaceManager`, `open`/`navigate` CLI (interactive `winit` browser, HTTP/1.1 + `rustls` TLS, scrolling, hit testing, Chrome UI) | Complete (Baseline) |
| **Phase 9** | `helix-js`, `helix-js-bindings`, `helix-js-runtime` (`rquickjs 0.15` QuickJS-NG isolated, hard limits, interrupts, Test262 subset, Promise microtasks, `console`, `eval-js`/`--js-debug`) | Complete (Baseline) |
| **Phase 10** | DOM–JS & Web APIs (`Node`/`Element`/`Document`, `WeakRef` identity, DOM Events + native input, `Window`/`Location`/`Navigator`, CSSOM/`getComputedStyle`, Timers/`WaitUntil`, `MutationObserver`, Fetch/POST/CORS/`AbortController`, `IncrementalHtmlParser`/`document.write`, showcase PNG, WPT subset) | Complete (Baseline) |
| **Phase 11** | Security, Origin Isolation & Process Architecture (`helix-security`, `helix-ipc`, `helix-sandbox`, full CORS preflight/ACEH/credentials/PNA, CSP Level 3 + `ring` SHA-256/nonce/eval, Windows Job Object + mitigations, out-of-process `renderer-worker` + crash recovery, WPT security subset) | Complete (Baseline) |
| **Phase 12–13** | HTTP/2/3 & Storage, AppContainer/Multi-tab Isolation, WPT, Perf | Planned |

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
│   ├── helix-events/             # WHATWG DOM §2 Event, EventTargetState, dispatch
│   ├── helix-html/               # Independent WHATWG §13.2 tokenizer, §13.4 fragments & tree builder
│   ├── helix-dom/                # Intrusive arena DOM, <template>, TreeSink & Events integration
│   ├── helix-css/                # DOM-free CSS Syntax 3, Selectors 4, Color 4 & Property Registry
│   ├── helix-style/              # Matching, Bloom filter, Cascade 5, Variables 1 & StyleResolver
│   ├── helix-layout/             # Independent BoxTree, FragmentTree, BFC, IFC, Flexbox 1 & Positioning
│   ├── helix-paint/              # DisplayList, stacking contexts, CPU rasterizer, Parley/Swash & PNG export
│   ├── helix-gpu/                # wgpu 31 GPU backend, resource pools, WGSL pipelines, glyph atlas, readback & SurfaceManager
│   ├── helix-network/            # URL, security policies, HTTP/1.1 + rustls TLS & bounded ResourceLoader
│   ├── helix-runtime/            # Lifecycle, history, hit testing, scrolling, scheduler & isolated Chrome UI
│   ├── helix-window/             # winit 0.30 event loop, wgpu swapchain & softbuffer CPU fallback presenter
│   └── helix-browser/            # CLI shell (`open`, `navigate`, `self-check`, `parse-*`, `inspect-*`, `compute-style`, `layout`, `gpu-info`, `render`)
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

# Run CLI commands
cargo run --bin helix -- --version
cargo run --bin helix -- info
cargo run --bin helix -- self-check
cargo run --bin helix -- parse-html "<!DOCTYPE html><p>Hello &amp; <b>world</b>"
cargo run --bin helix -- parse-fragment tr "<td>A</td><td>B</td>"
cargo run --bin helix -- parse-css "div.card > p { color: #ff0088 !important; }"
cargo run --bin helix -- inspect-dom "<style>p{color:red}</style><p>Hi</p>"
cargo run --bin helix -- compute-style "<div id='a'><p class='hi'>Hi</p></div>" ":root { --c: #38bdf8; } .hi { color: var(--c); }"
cargo run --bin helix -- layout "<div id='f'><div id='a'>Hi</div><div id='b'>There</div></div>" "body{margin:0}#f{display:flex;width:200px}#a{flex:1}#b{flex:1}"
cargo run --bin helix -- inspect-layout "<div id='a'>Hello</div>" "body{margin:0}#a{width:120px;height:40px}"
cargo run --bin helix -- inspect-paint "<div id='a'>Hello</div>" "body{margin:0;background:#fff}#a{width:120px;height:40px;background:#38bdf8;border-radius:8px}" --width 200 --height 80
cargo run --bin helix -- gpu-info
cargo run --bin helix -- render "<div id='a'>Helix</div>" "body{margin:0;background:#0f172a}#a{width:120px;height:48px;background:#38bdf8;border-radius:8px;padding:8px}" --backend auto --output out.png --width 200 --height 100
cargo run --bin helix -- render --html-file tests/fixtures/paint/showcase.html --css-file tests/fixtures/paint/showcase.css --backend gpu --output gpu_showcase.png --width 640 --height 400

# Run release microbenchmarks
cargo run --release --example core_bench -p helix-core
cargo run --release --example html_bench -p helix-html
cargo run --release --example dom_bench -p helix-dom
cargo run --release --example css_bench -p helix-css
cargo run --release --example style_bench -p helix-style
cargo run --release --example layout_bench -p helix-layout
cargo run --release --example paint_bench -p helix-paint
cargo run --release --example gpu_bench -p helix-gpu
cargo run --release --example runtime_bench -p helix-runtime
cargo run --release --example window_bench -p helix-window
cargo run --bin helix -- open https://example.com --backend auto
cargo run --bin helix -- navigate about:blank
```

## Documentation Index

- [ARCHITECTURE.md](ARCHITECTURE.md) — Pipeline, crate dependency DAG, invariants, and process model
- [ROADMAP.md](ROADMAP.md) — Phases 0–13 with measurable acceptance criteria
- [ENGINEERING_DECISIONS.md](ENGINEERING_DECISIONS.md) — Architecture Decision Records (ADR-0001–ADR-0006)
- [PERFORMANCE.md](PERFORMANCE.md) — Host hardware, methodology, budgets, and measured baseline
- [docs/implementation/html-parser.md](docs/implementation/html-parser.md) — Phase 2 `helix-html` design, `TreeSink` contract, conformance, and gaps
- [docs/implementation/dom-and-events.md](docs/implementation/dom-and-events.md) — Phase 3 `helix-dom` & `helix-events` design, WPT fragment/template results, and gaps
- [docs/implementation/css-engine.md](docs/implementation/css-engine.md) — Phase 4 `helix-css` design & deferred features
- [docs/implementation/style-computation.md](docs/implementation/style-computation.md) — Phase 4 `helix-style` design & CLI commands
- [docs/research/css-engine-analysis.md](docs/research/css-engine-analysis.md) — Phase 4 specification audit & architecture analysis
- [docs/testing/css-conformance.md](docs/testing/css-conformance.md) — WPT CSS conformance report (22 vendored files)
- [docs/implementation/layout-engine.md](docs/implementation/layout-engine.md) — Phase 5 `helix-layout` design, Paint contract, limits & deferred features
- [docs/research/layout-engine-analysis.md](docs/research/layout-engine-analysis.md) — Phase 5 specification audit & `parley` vs `cosmic-text` evaluation
- [docs/testing/layout-conformance.md](docs/testing/layout-conformance.md) — WPT Layout conformance report (24 vendored files)
- [docs/phase-6/PHASE-6-REPORT.md](docs/phase-6/PHASE-6-REPORT.md) — Phase 6 final report (18 sections)
- [docs/research/paint-engine-analysis.md](docs/research/paint-engine-analysis.md) — Phase 6 spec audit & dependency review
- [docs/architecture/paint-architecture.md](docs/architecture/paint-architecture.md) — Backend-agnostic DisplayList & rasterizer design
- [docs/testing/paint-conformance.md](docs/testing/paint-conformance.md) — Independent pixel-diff & WPT Paint conformance (16 vendored files)
- [docs/phase-7/PHASE-7-REPORT.md](docs/phase-7/PHASE-7-REPORT.md) — Phase 7 GPU acceleration & compositing report
- [docs/phase-9/PHASE-9-REPORT.md](docs/phase-9/PHASE-9-REPORT.md) — Phase 9 JavaScript engine & runtime report (20 sections)
- [docs/research/javascript-engine-comparison.md](docs/research/javascript-engine-comparison.md) — 20-criteria JS engine comparison (QuickJS-NG vs Boa vs V8)
- [docs/research/javascript-engine-analysis.md](docs/research/javascript-engine-analysis.md) — QuickJS-NG architecture, limits & interrupt analysis
- [docs/architecture/javascript-runtime-architecture.md](docs/architecture/javascript-runtime-architecture.md) — 3-crate JS separation & lifecycle
- [docs/testing/javascript-conformance.md](docs/testing/javascript-conformance.md) — TC39 Test262 subset (45 files), limits & fuzz results
- [docs/performance/javascript-memory-report.md](docs/performance/javascript-memory-report.md) — Phase 9 JS memory domain report
- [docs/performance/javascript-benchmarks.md](docs/performance/javascript-benchmarks.md) — Phase 9 JS release benchmark report
- [docs/phase-8/PHASE-8-REPORT.md](docs/phase-8/PHASE-8-REPORT.md) — Phase 8 interactive browser runtime & navigation report
- [docs/research/runtime-analysis.md](docs/research/runtime-analysis.md) — Phase 8 runtime, windowing, viewport & scheduling analysis
- [docs/research/navigation-analysis.md](docs/research/navigation-analysis.md) — Phase 8 URL, HTTP/1.1, TLS, history & security analysis
- [docs/architecture/runtime-architecture.md](docs/architecture/runtime-architecture.md) — `helix-network` / `helix-runtime` / `helix-window` architecture
- [docs/testing/runtime-conformance.md](docs/testing/runtime-conformance.md) — Phase 8 security, integration, smoke-test & conformance report
- [docs/research/gpu-engine-analysis.md](docs/research/gpu-engine-analysis.md) — Phase 7 `wgpu 31` evaluation, alpha parity proof & sync/readback cost analysis
- [docs/architecture/gpu-architecture.md](docs/architecture/gpu-architecture.md) — `helix-gpu` architecture, batching pipelines & resource pools
- [docs/testing/gpu-conformance.md](docs/testing/gpu-conformance.md) — Real hardware CPU/GPU parity, 13 `GpuLimits` & fuzz results
- [docs/research/dom-standard.md](docs/research/dom-standard.md) — WHATWG DOM §4 & §2 Events notes
- [docs/architecture/risk-register.md](docs/architecture/risk-register.md) — Critical technical risks & mitigations
- [docs/testing/strategy.md](docs/testing/strategy.md) — Testing, conformance (WPT/Test262), and fuzzing strategy
- [docs/research/servo-analysis.md](docs/research/servo-analysis.md)
- [docs/research/ladybird-analysis.md](docs/research/ladybird-analysis.md)
- [docs/research/chromium-architecture.md](docs/research/chromium-architecture.md)
- [docs/research/html-standard.md](docs/research/html-standard.md)
- [docs/research/css-standard.md](docs/research/css-standard.md)
- [docs/research/javascript-standard.md](docs/research/javascript-standard.md)
- [docs/research/rust-dependencies.md](docs/research/rust-dependencies.md)
