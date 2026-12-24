# Helix Engine Roadmap

Every phase requires objective, measurable acceptance criteria. Compiling alone never qualifies a phase as complete.

| Phase | Title | Primary Crates | Status |
|-------|-------|----------------|--------|
| 0 | Research & Architecture | `docs/`, root docs | **Completed** |
| 1 | Workspace & Core Infrastructure | `helix-core`, `helix-browser` | **Completed** |
| 2 | HTML Parser | `helix-html` | **Completed (Baseline)** |
| 3 | DOM Implementation & Events | `helix-dom`, `helix-events` | **Completed (Baseline)** |
| 4 | CSS Parser & Styling | `helix-css`, `helix-style` | **Completed (Baseline)** |
| 5 | Layout Engine | `helix-layout` | **Completed (Baseline)** |
| 6 | Software Rendering Pipeline | `helix-paint` | **Completed (Baseline)** |
| 7 | GPU Acceleration | `helix-gpu` | **Completed (Baseline)** |
| 8 | Interactive Browser Runtime & Navigation | `helix-network`, `helix-runtime`, `helix-window`, `helix-gpu`, `helix-browser` | **Completed (Baseline)** |
| 9 | JavaScript Engine & Runtime Integration | `helix-js`, `helix-js-bindings`, `helix-js-runtime`, `helix-runtime`, `helix-browser` | **Completed (Baseline)** |
| 10 | DOM–JavaScript Integration & Web APIs | `helix-js`, `helix-js-bindings`, `helix-js-runtime`, `helix-html`, `helix-dom`, `helix-layout`, `helix-network`, `helix-runtime`, `helix-window`, `helix-browser` | **Completed (Baseline)** |
| 11 | Browser Security, Origin Isolation & Process Architecture | `helix-security`, `helix-ipc`, `helix-sandbox`, `helix-network`, `helix-js-runtime`, `helix-runtime`, `helix-browser` | **Completed (Baseline)** |
| 12 | Engine Architecture Evaluation & Proof of Concept | `docs/phase-12/`, `tools/phase12_bench.ps1`, `benchmarks/phase12-fixtures/` | **Completed (ADR-0041)** |
| 13 | Servo LTS Integration, Helix Shell & Windows Sandbox | `helix-window`, `helix-sandbox`, `helix-security`, `servo` LTS | Planned |

---

## Phase 0 — Research & Architecture (`Completed`)
- **Scope**: Environment audit, Servo/Ladybird/Chromium architectural analyses, WHATWG/W3C/ECMA-262 specification notes, Rust crate & license evaluation, architecture diagram, ADRs, risk register, testing strategy.
- **Acceptance Criteria**:
  - All 7 research documents in `docs/research/` cite official URLs and access date `2026-12-23`, distinguishing doc study from source inspection.
  - `ARCHITECTURE.md`, `ROADMAP.md`, `ENGINEERING_DECISIONS.md`, `PERFORMANCE.md`, `docs/architecture/risk-register.md`, and `docs/testing/strategy.md` exist and align internally.

## Phase 1 — Workspace & Core Infrastructure (`Completed`)
- **Scope**: Git repo, Rust GNU toolchain setup, Cargo workspace configuration (`.cargo/config.toml`, `rustfmt.toml`, `.gitignore`), `helix-core` pure-`std` primitives, `helix-browser` Phase 1 CLI, and reproducible core microbenchmark.
- **Acceptance Criteria**:
  - Rust toolchain operational with `rustc`, `cargo`, `rustfmt`, and `clippy`.
  - `helix-core` implements safe (`#![forbid(unsafe_code)]`), zero-dependency: `Arena<T>`/`Index`, `StringInterner`/`Atom`, `Point`/`Size`/`Rect`/`EdgeSizes`, `Color`, `SourcePos`/`Span`/`Diagnostic`/`DiagnosticSink`, `ResourceLimits`, `SecurityOrigin`/`OriginGenerator`, `HelixError`.
  - `helix-browser` (`helix`) supports `--version`, `info`, `self-check`, `--help`, and returns non-zero on unknown commands.
  - `cargo fmt --all -- --check` exits 0.
  - `cargo clippy --workspace --all-targets -- -D warnings` exits 0 with 0 warnings.
  - `cargo test --workspace` exits 0 with 0 failures (covering normal paths and all edge cases in the unit/integration suites).
  - Reproducible release microbenchmark executed and actual baseline recorded in `PERFORMANCE.md`.

## Phase 2 — HTML Parser (`Completed — Baseline with Documented Gaps`)
- **Target Crate**: `helix-html`
- **Scope**: Independent WHATWG §13.2 tokenizer (all core states + 2,231 named entities + numeric/Win-1252 refs + RCDATA/RAWTEXT/ScriptData double-escape + CDATA), `TreeSink` trait + arena-backed `HtmlDocument`, tree builder (insertion modes, implicit closing, foster parenting, adoption agency, basic SVG/MathML foreign content), error recovery, deterministic fuzzing, resource limits, CLI `parse-html`, and release microbenchmarks.
- **Measured Acceptance Evidence (`2026-12-23`)**:
  - Zero `unsafe`, zero regex, zero third-party runtime dependencies in `helix-html`.
  - Tokenizer (`html5lib-tests`, 14 `.test` files): **6,788 passed / 25 failed / 7 skipped (99.6%)** — all 25 failures are `<?` draft processing-instruction proposal entries in `test3.test`.
  - Tree construction (WPT `html/syntax/parsing`, 62 `.dat` files): **1,358 passed / 395 failed / 206 skipped (`#document-fragment`) / 14 skipped (`#script-on`) (77.5%)**.
  - Fuzzing & limits: 5,000 deterministic malformed HTML inputs with zero panics and valid tree invariants; all 5 limits (`max_input_bytes`, `max_tokens`, `max_dom_depth`, `max_dom_nodes`, `max_diagnostics`) enforced.
  - Release benchmark recorded in `PERFORMANCE.md` (13.7–18.1 MB/s tokenize, 8.2–10.1 MB/s parse on normal HTML).
  - Known gaps explicitly documented in [docs/implementation/html-parser.md](docs/implementation/html-parser.md) (fragment parsing, `<template>` content fragment, PI draft, full MathML/SVG tables, `#script-on`, byte encoding sniffing).

## Phase 3 — DOM Implementation & Events (`Completed — Baseline with Documented Gaps`)
- **Target Crates**: `helix-dom`, `helix-events`
- **Scope**: Intrusive arena `Document`, `Element`, `Text`, `Comment`, `DocumentType`, `DocumentFragment`, inert `<template>.content`, attributes/namespaces, pre-insertion/pre-replacement validity, cloning/adoption/cross-document import, `normalize`, O(1)-space traversal & queries, direct `helix_html::TreeSink` integration, §13.4 HTML fragment parsing, and WHATWG §2 `Event`/`EventTargetState`/dispatch algorithm.
- **Measured Acceptance Evidence (`2026-12-23`)**:
  - Zero `unsafe`, zero third-party runtime dependencies in both `helix-dom` and `helix-events`.
  - WPT `#document-fragment` suite: **127 passed / 79 failed (61.7%)** across 206 official cases (`tests_innerHTML_1.dat` 68/81, `tests6.dat` 13/13, `tests4.dat` 8/9).
  - WPT `template.dat` via `helix-dom`: **83/123 (67.5%)** (up from 2/123 in Phase 2).
  - DOM Events conformance: **6/6 passed**; HTML<->DOM integration: **3/3 passed**; Regressions: **2/2 passed**; Deterministic mutation/fragment/event fuzzer: **2,500 ops** with zero panics and valid tree invariants.
  - Known gaps explicitly documented in [docs/implementation/dom-and-events.md](docs/implementation/dom-and-events.md).

## Phase 4 — CSS Parser & Styling (`Completed — Baseline with Documented Gaps`)
- **Target Crates**: `helix-css`, `helix-style`
- **Scope**: DOM-free CSS Syntax Level 3 tokenizer & parser (component values, declarations, `!important`, preserved known/unknown at-rules), Selectors Level 4 AST/specificity & indexed right-to-left matcher + counting ancestor Bloom filter, CSS Color Level 4 (148 named colors, hex, legacy/modern `rgb`/`rgba`/`hsl`/`hsla`), 41 longhand properties + 12 shorthands, CSS Cascade Level 5 (`@layer` normal vs reversed `!important`, inline precedence, `revert`/`revert-layer`), Custom Properties Level 1 (`var()`, fallback, DFS cycles, IACVT, expansion caps), `Rc<InheritedStyle>` sharing, HTML UA stylesheet, and `StyleResolver` DOM integration + CLI (`parse-css`, `inspect-dom`, `compute-style`).
- **Measured Acceptance Evidence (`2026-12-23`)**:
  - Zero `unsafe`, zero regex, zero third-party runtime dependencies in both `helix-css` and `helix-style`.
  - WPT CSS conformance (`tests/fixtures/wpt-css/`, 22 unmodified files at `7ac20d36f2ea5ee9eecc9c6d3f8232bf57b4d191`): 5/5 directly evaluable fixture files pass (17/17 assertions, including 9/9 `layer-important.html` and `rem-unit-root-element.html` after bug fix); 22/22 parse & style with zero panics. Details in [docs/testing/css-conformance.md](docs/testing/css-conformance.md).
  - Fuzzing & limits: all 8 `CssLimits` verified; 2,500 deterministic CSS fuzz inputs + adversarial custom-property/selector/DOM cases pass with zero panics.
  - Release benchmarks in `PERFORMANCE.md`: `AncestorBloomFilter` rejected 59,202/63,171 (93.7%) candidates for a **7.35× speedup** (`42.09 ms → 5.73 ms` on 1,085 elements), with **96.1%** `Rc<InheritedStyle>` sharing.
  - Known gaps explicitly documented in [docs/implementation/css-engine.md](docs/implementation/css-engine.md) and [docs/implementation/style-computation.md](docs/implementation/style-computation.md).

## Phase 5 — Layout Engine (`Completed — Baseline with Documented Gaps`)
- **Target Crate**: `helix-layout`
- **Scope**: Decoupled `BoxTree` and multi-fragment `FragmentTree`, CSS 2.2 §10 box model, BFC + §8.3.1 margin collapsing, IFC + CSS Text 3 whitespace/wrapping + `TextMeasurer` trait (`FixedMetricsTextMeasurer`; `parley` selected for Phase 6), intrinsic sizing (`min-content`/`max-content`) + bounded `IntrinsicCache`, CSS Flexbox Level 1 §9 (axes, `order`, wrap, §9.7 freeze loop, §9.8 definite stretched cross size, `align-*`/`justify-content`/`gap`/auto margins), `static`/`relative`/`absolute`/`fixed` positioning, `z-index`, `overflow` (`clip_rect` + `scrollable_overflow`), `LayoutInvalidator` + in-place `relayout_incremental`, all 8 `LayoutLimits`, CLI (`layout`, `inspect-layout`, 11/11 `self-check`).
- **Measured Acceptance Evidence (`2026-12-23`)**:
  - Zero `unsafe`, zero regex, zero third-party runtime dependencies in `helix-layout`.
  - WPT layout conformance (`tests/fixtures/wpt-layout/`, 24 unmodified files at `7ac20d36f2ea5ee9eecc9c6d3f8232bf57b4d191`): **6 passed (3 geometry + 3 crash stability) / 0 failed / 12 skipped (unimplemented) / 6 skipped (requires browser integration)**; **24/24** parse+style+layout with zero panics and finite coordinates. Details in [docs/testing/layout-conformance.md](docs/testing/layout-conformance.md).
  - Fuzzing & limits: all 8 `LayoutLimits` verified; 240 randomized fuzz cases + 400-level deep nesting pass safely with zero panics or non-finite geometry.
  - Release benchmarks in `PERFORMANCE.md`: `nested_1000_box_doc` (1,243 boxes / 2,043 fragments) completes in **2.33 ms** (beating the `< 4 ms` Phase 5 target!); clean `relayout_incremental` runs in **0.53 ms (4.4× faster)** with `nodes_recalculated = 0`.
  - Known gaps (CSS Grid, Table, floats, real OpenType/BiDi shaping, `{ib}` splitting, `position: sticky`, sub-root partial splicing, XHTML CDATA) explicitly documented in [docs/implementation/layout-engine.md](docs/implementation/layout-engine.md).

## Phase 6 — Software Rendering Pipeline (`Completed — Baseline with Documented Gaps`)
- **Target Crate**: `helix-paint` (zero DOM dependency; `#![forbid(unsafe_code)]`)
- **Scope**: Backend-agnostic immutable `DisplayList`, 7-phase CSS 2.2 Appendix E `StackingContextTree`, `ClipStack` (rectangular + rounded) & `Transform2D` stack, Porter-Duff `source-over` blending, offscreen `opacity` layers, 4-side mitered borders + `border-radius` (rare-data in `helix-css`/`helix-style`), CPU `SoftwareRasterizer`, `parley 0.14` + `swash 0.2` unified text shaping/rasterization (`FixedMetricsBitmapShaper` fallback), `png 0.18` codec, independent analytical pixel-diff suite, CLI (`render`, `inspect-paint`, 13/13 `self-check`).
- **Measured Acceptance Evidence (`2026-12-23`)**:
  - Independent analytical pixel-diff oracle: **5/5 exact matches** (caught & fixed nested out-of-flow layout bug in `helix-layout/src/layout/positioned.rs`).
  - WPT paint fixtures (`tests/fixtures/wpt-paint/`, 16 unmodified files at `4d11e98842aed5ad29f5a248b56a1d8bdf3e0561`): **4 pass / 0 fail / 7 skip (unsupported) / 5 skip (browser integration)**; **16/16** render valid decodable PNGs. Details in [docs/testing/paint-conformance.md](docs/testing/paint-conformance.md).
  - Fuzzing & limits: all 10 `PaintLimits` verified; 200 randomized HTML+CSS→PNG fuzz cases + NaN/Inf/u32::MAX overflow pass with zero panics.
  - Release benchmarks in `PERFORMANCE.md`: `stage_stacking_tree` **1.15 µs**, `stage_display_list_build` **2.86 µs**, `1_small_page` **6.52 ms (18.4 Mpx/s)**, `6_large_surface_720p` **57.50 ms (16.0 Mpx/s)**.
  - Full report: [docs/phase-6/PHASE-6-REPORT.md](docs/phase-6/PHASE-6-REPORT.md).

## Phase 7 — GPU Acceleration (`Completed — Baseline with Documented Gaps`)
- **Target Crate**: `helix-gpu` (`wgpu 31.0.1`, `#![forbid(unsafe_code)]`, zero DOM dependency, zero extra runtime crates)
- **Scope**: Adapter discovery & scoring (`Auto` prefers integrated GPU; `HighPerformance`/`LowPower`/`SoftwareFallback`), device/queue lifecycle & recovery, `GpuMemoryBudget`, `BufferPool`, `OffscreenTargetPool`, `PipelineCache`, 4 WGSL pipelines (`rect`, `border` storage-buffered 9 styles, `glyph`, `layer`), scissor-first clipping + 32-slot rounded clip uniform table, `R8Unorm` shelf-packed `GlyphAtlas` (reusing `ParleyTextShaper`), 256-B aligned readback & un-premultiply, explicit CPU/GPU/Auto fallback (`PaintBackendEngine`), CLI (`gpu-info`, `render --backend cpu|gpu|auto --adapter ...`, 14/14 `self-check`).
- **Measured Acceptance Evidence (`2026-12-23`, AMD Ryzen 5 4600H + AMD Radeon iGPU + NVIDIA GTX 1650)**:
  - Real hardware parity (`crates/helix-gpu/tests/cpu_gpu_parity.rs`): **11/11 test functions (12 scenes) PASS** — exact `0` diff on solid colors/sharp rects/clips/fixed text; `max_diff=1` on Parley text/alpha/layers; `13 / 256,000` (`0.0051%`) on full Phase 6 showcase (`docs/phase-7/helix_phase7_gpu_showcase.png`). Details in [docs/testing/gpu-conformance.md](docs/testing/gpu-conformance.md).
  - Fuzzing & limits: all 13 `GpuLimits` verified; 200 randomized malformed `DisplayList` fuzz cases + invalid dimensions pass with zero panics.
  - Release benchmarks in `PERFORMANCE.md`: `720p` **4.83 ms** (10.6× vs CPU), `1080p` **10.11 ms** (13.6× vs CPU), `1440p` **12.57 ms** (17.9× vs CPU), 24-deep clipping **1.17 ms** (57.8× vs CPU), 1,200 rects **2.09 ms** (1 draw call), 99.58% pipeline cache hit rate, 99.57% glyph atlas hit rate.
  - Full report: [docs/phase-7/PHASE-7-REPORT.md](docs/phase-7/PHASE-7-REPORT.md).

## Phase 8 — Interactive Browser Runtime & Navigation (`Completed — Baseline with Documented Gaps`)
- **Crates**: `helix-network`, `helix-runtime`, `helix-window`, extended `helix-gpu` & `helix-browser` (all `#![forbid(unsafe_code)]`)
- **Scope**: `winit 0.30.13` (`ControlFlow::Wait`), `wgpu 31` `SurfaceManager` direct swapchain presentation, pure-CPU `softbuffer 0.4.8` fallback, URL/scheme/`file://` sandbox, HTTP/1.1 + `rustls`/`ring`/`webpki-roots` TLS 1.2/1.3, bounded worker pool, document lifecycle machine, stale-navigation cancellation, session history, `<link rel="stylesheet">`, DPI viewport, paint-order hit testing, zero-relayout scrolling (`CompositeOnly` / `PaintOnly`), `FrameScheduler`, isolated Browser Chrome UI, `open`/`navigate` CLI, 17/17 `self-check`.
- **Measured Acceptance Evidence (`2026-12-23`)**:
  - `helix-network`: **18/18 passed** (incl. local `rustls`+`rcgen` CA & hostname rejection + 600 fuzz inputs); live `https://example.com` smoke test returned HTTP 200 OK.
  - `helix-runtime`: **14/14 passed** (incl. stale cancel, nested overflow scroll, `CompositeOnly` zero-relayout scroll, hostile URL error pages, input/resize fuzz).
  - `helix-window` + `helix-browser`: **19/19 passed**; live `1536×1050` (`1.5×` DPI) window screenshot captured and visually verified at [docs/phase-8/helix_phase8_browser_window.png](docs/phase-8/helix_phase8_browser_window.png).
  - Release benchmarks in `PERFORMANCE.md`: `18.16 ms` steady-state direct GPU present vs `131.14 ms` CPU `softbuffer` (7.2× faster), **0** idle frames in `ControlFlow::Wait`.
  - Full report: [docs/phase-8/PHASE-8-REPORT.md](docs/phase-8/PHASE-8-REPORT.md).

## Phase 9 — JavaScript Engine & Runtime Integration (`Completed — Baseline with Documented Gaps`)
- **Crates**: `helix-js`, `helix-js-bindings`, `helix-js-runtime` (all `#![forbid(unsafe_code)]`; `rquickjs 0.15.0` QuickJS-NG isolated strictly in `helix-js`)
- **Scope**: Engine-agnostic `JsRealm`, hard heap/stack caps + dual preemptive timeout & `AtomicBool` interrupt handler, Rust↔JS conversions, generational `Arena` host handles, `HostEnvironmentInstaller` hook, cycle-safe bounded `console`, HTML `<script>` discovery/mode (`ClassicInline`, `ClassicExternal`, `ClassicDefer`, `ClassicAsync`, `Module` boundary), `MicrotaskScheduler`, `DocumentJsRuntime` bound 1-to-1 to `DocumentSession`, CLI (`eval-js`, `--js-debug`, 20/20 `self-check`).
- **Measured Acceptance Evidence (`2026-12-23`)**:
  - Official TC39 Test262 subset (`tests/fixtures/test262/`, 45 unmodified files at `3bdf15a6e251c469fea90cc613486b84272785a7`): **42 pass / 0 fail / 3 skip** (caught & fixed `EvalOptions::strict = false` for classic scripts).
  - Fuzz & limits: all 10 `JsRuntimeLimits`, infinite loops, unbounded Promise spin, OOM, stack overflow, cross-thread cancel, 220 malformed fuzz cases, 50× context recycle, and 10× repeated navigation isolation pass cleanly.
  - Release benchmarks: `engine_init = 239.44 µs`, `idle_js_heap = 99,212 B`, `microtask_drain_2k = 0.46 ms`, `repeated_nav_20x_heap_delta = 0 B`.
  - Full report: [docs/phase-9/PHASE-9-REPORT.md](docs/phase-9/PHASE-9-REPORT.md).

## Phase 10 — DOM–JavaScript Integration & Web APIs (`Completed — Baseline with Documented Gaps`)
- **Crates Extended:** `helix-js`, `helix-js-bindings`, `helix-js-runtime`, `helix-html`, `helix-dom`, `helix-layout`, `helix-network`, `helix-runtime`, `helix-window`, `helix-browser` (all `#![forbid(unsafe_code)]`; `rquickjs` isolated strictly inside `helix-js`).
- **Scope:** Web IDL binding foundation, live `helix-dom` bindings (`Node`, `Element`, `Document`, `Text`, `Comment`, `DocumentFragment`, `DocumentType`, `classList`, `attributes`, `innerHTML`, `querySelector`/`All`, `matches`, `closest`), `WeakRef` + `FinalizationRegistry` wrapper identity cache, DOM Events (`capture`/`target`/`bubble`/`once`/`passive`/`signal`, native input→JS→`preventDefault`), `Window`/`Location`/`Navigator` wired to `NavigationController`, CSSOM (`element.style`, `getComputedStyle`, `StyleAndPaint` invalidation), timers (`setTimeout`/`setInterval`/`queueMicrotask` on `winit` `ControlFlow::WaitUntil`), `MutationObserver`, Fetch subset (`GET`/`POST`, `Headers`/`Request`/`Response`, `AbortController`, forbidden headers, CORS/SOP gate), and `IncrementalHtmlParser` with parser-blocking `<script>` + `document.write()` / `writeln()`.
- **Measured Acceptance Evidence (`2026-12-24`):**
  - Official WPT subset (`tests/fixtures/wpt-dom/`, 14 unmodified files at `d32bff2f9521a06f27e1b4b357b652933a99c503`): **351 pass / 129 fail / 0 skip / 4 file_errors**. Details in [docs/testing/web-api-conformance.md](docs/testing/web-api-conformance.md).
  - Interactive showcase rendered & visually verified at [docs/phase-10/helix_phase10_showcase.png](docs/phase-10/helix_phase10_showcase.png) (`960×720`, `51,425 bytes`, `386` display items, live Counter/CSSOM/Cards/MutationObserver/Async/Fetch/Abort/document.write).
  - Release benchmarks in `PERFORMANCE.md`: `wrapper_identity_cache_hit = 1.46 µs/op`, `setAttribute = 1.39 µs/op`, `setTimeout = 1.61 µs/op`, `idle_js_heap = 283,901 B (~277 KiB)`, `DomHostState = 976 B`, `DocumentJsRuntime = 584 B`.
  - Full report: [docs/phase-10/PHASE-10-REPORT.md](docs/phase-10/PHASE-10-REPORT.md).

## Phase 10 — Networking & Fetch (`Planned`)
- **Target Crates**: `helix-network`, `helix-fetch`, `helix-storage`
- **Scope**: WHATWG URL integration, async HTTP/1.1 & HTTP/2 (`tokio` + `hyper` + `rustls`), HTTP/3 evaluation (`quinn`/`h3`), redirects, gzip/br/zstd decompression, HTTP cache, cookies, `localStorage` (`rusqlite` candidate), Fetch API lifecycle.
- **Acceptance Criteria**:
  - Loads live HTTPS pages end-to-end with verified TLS certificates.
  - Passes local loopback integration tests for redirects, status codes, streaming bodies, compression, and caching.

## Phase 11 — Browser Security, Origin Isolation & Process Architecture (`Completed — Baseline with Documented Gaps`)
- **Crates:** Added `helix-security` (`#![forbid(unsafe_code)]`), `helix-ipc` (`#![forbid(unsafe_code)]`), and `helix-sandbox` (`#![deny(unsafe_code)]`, audited Win32 FFI only — ADR-0040); extended `helix-network`, `helix-js-runtime`, `helix-runtime`, and `helix-browser` (`renderer-worker`, 28/28 `self-check`).
- **Scope:** Origin/Site (schemeful same-site, curated PSL), Secure Contexts, `about:blank` origin inheritance, `file://` opaque isolation, `BlobUrlRegistry`, PNA (incl. IPv4-mapped IPv6 `::ffff:*`), Mixed Content & `upgrade-insecure-requests`, full CORS (`OPTIONS` preflight, `PreflightCache`, `credentials: include`, `Access-Control-Expose-Headers`, `Set-Cookie` stripping, redirect `Origin: null` tainting, userinfo block), CSP Level 3 (`ring::digest` SHA-256/384/512, nonce, `eval`/`Function` gate, `Report-Only`, `<meta http-equiv>`), zero-`serde` `HLXI` v1 framed IPC + `BrokerCapabilityGate`, Windows Job Object (`KILL_ON_JOB_CLOSE`, `ActiveProcessLimit=1`, `ProcessMemoryLimit`, UI restrictions) + `SetProcessMitigationPolicy`, and out-of-process `helix renderer-worker` with real OS crash recovery.
- **Full report:** [docs/phase-11/PHASE-11-REPORT.md](docs/phase-11/PHASE-11-REPORT.md).

## Phase 11–13 — Follow-up Work (`Planned`)
- **Deferred from Phase 11:** Windows `AppContainer` profile provisioning, full Mozilla PSL ingestion, tab-per-process compositing in `helix open`, separate Network Service OS process, HTTP/2/3 & `helix-storage`.

## Phase 12 — Engine Architecture Evaluation & Proof of Concept (`Completed — ADR-0041`)
- **Scope:** Repository & Git forensic audit, 11-domain web compatibility gap analysis (6 real-world sites), isolated POCs (`servo 0.9.0` GNU source probe, official Windows `servoshell.exe v0.9.0` runtime, Helix Phase 11, `html5ever + taffy`), reproducible 14-metric benchmark (`Helix` vs `Servo v0.9.0` vs `Brave 159.1.101.67`), 15-dimension memory architecture audit, weighted engine comparison, **`ADR-0041`**, and Phase 13 transition roadmap.
- **Decision (`ADR-0041`):** Adopt **Servo (`libservo` LTS)** (`7.45 / 10`) as the single Chromium-free web engine inside the **Helix Shell + `helix-sandbox`**, gated on Phase 13.0 Windows MSVC/LLVM source build & 10-tab shared-GPU RAM verification.
- **Full report:** [docs/phase-12/PHASE-12-REPORT.md](docs/phase-12/PHASE-12-REPORT.md) | [docs/phase-12/PHASE-13-ROADMAP.md](docs/phase-12/PHASE-13-ROADMAP.md).

## Phase 13 — Servo LTS Integration, Helix Shell & Windows Sandbox (`Planned`)
- **Scope:** Go/no-go MSVC+LLVM toolchain gate & 10-tab single-GPU RAM check (`<= 800 MB`), `libservo` multi-tab shell (`helix-window` + `chrome_ui`), Windows `AppContainer` sandbox wrapping Servo content processes (closing Servo's verified Windows `Process::Unsandboxed` gap), EOL OpenSSL 1.1.x removal, low-RAM tab suspension, and WPT/real-site regression suite. See [docs/phase-12/PHASE-13-ROADMAP.md](docs/phase-12/PHASE-13-ROADMAP.md).
