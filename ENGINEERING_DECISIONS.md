# Engineering Decisions (ADRs)

Each significant architectural decision is recorded using the standard template below.

---

## ADR-0001: Modular Cargo Workspace & Incremental Crate Creation

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: The target architecture specifies 15 crates. Creating 14 empty stub crates in Phase 1 adds workspace noise, slows Cargo metadata/compile checks, and invites placeholder code.
- **Relevant Specification**: N/A (repository architecture).
- **Reference Implementation**: Modular crate layout inspired by Servo's component crates and Ladybird's library separation (`LibWeb`, `LibJS`, `LibGfx`, `LibHTTP`).
- **Available Approaches**:
  1. Generate all 15 crates immediately with empty `lib.rs` files.
  2. Start with `helix-core` and `helix-browser` in Phase 1, creating each remaining crate only when its phase begins.
- **Selected Approach**: Option 2 — Incremental crate creation.
- **Reasons**: Keeps builds fast on an 8 GB RAM host, ensures every crate in `Cargo.toml` contains real tested code, and allows refining crate boundaries from Phase 2–11 learnings.
- **Trade-offs**: Workspace `Cargo.toml` evolves over time rather than being frozen upfront.
- **Testing Requirements**: Every newly added crate must join CI `cargo fmt`, `cargo clippy -- -D warnings`, and `cargo test --workspace` on the commit that introduces it.

---

## ADR-0002: Generational Arena (`Arena<T>` + `Index`) for DOM and Tree Storage

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: DOM, style, and layout trees are mutated cyclic graphs (parent/child/sibling pointers). Naive `Rc<RefCell<Node>>` causes heap fragmentation, runtime borrow panics, and reference-cycle memory leaks; plain `Vec` indices risk ABA stale-index bugs after slot reuse.
- **Relevant Specification**: WHATWG DOM Living Standard (`https://dom.spec.whatwg.org/`).
- **Reference Implementation**: Generational arena design pattern widely used in safe Rust graph/engine code (see `slotmap` / `generational-arena` ecosystem concepts).
- **Available Approaches**:
  1. `Rc<RefCell<Node>>` with `Weak` parent pointers.
  2. Plain `Vec<Option<Node>>` addressed by `usize`.
  3. Custom pure-`std` generational arena (`Index { slot: u32, generation: u32 }`) with retired slots on `u32::MAX`.
  4. Third-party `slotmap` crate.
- **Selected Approach**: Option 3 — Custom zero-dependency generational arena in `helix-core::arena`.
- **Reasons**: Compact 8-byte `Copy` keys, contiguous cache-friendly memory, compile-time borrow clarity via `&Arena`/`&mut Arena`, safe `get2_mut` via `split_at_mut` (zero `unsafe`), ABA safety via generation counter + permanent retirement at `u32::MAX`, and zero external dependencies in `helix-core`.
- **Trade-offs**: All mutations must hold `&mut Arena<T>`, and callers must handle `Option`/`Result` when accessing potentially removed handles or reaching `u32::MAX` slots.
- **Testing Requirements**: Unit tests for insert/get/remove/clear, double-remove, stale handle after slot reuse, `get2_mut` aliasing/stale checks, and generation retirement at `u32::MAX`.

---

## ADR-0003: Zero-Engine-Embedding Policy & Standalone Dependency Evaluation Criteria

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Helix must remain an independent browser engine while avoiding unnecessary reinvention of solved low-level platform infrastructure (GPU abstraction, TLS, async I/O, font shaping).
- **Relevant Specification**: Helix Engine Master Prompt Sections 3–4.
- **Reference Implementation**: Ladybird and Servo reuse focused system/graphics libraries while keeping browser-engine logic independent.
- **Available Approaches**:
  1. Zero third-party crates anywhere in the entire browser (including TLS and Vulkan/DX12).
  2. Embed an existing browser engine (Chromium/WebKit/Gecko/Servo).
  3. Strict boundary: independent core engine algorithms; carefully vetted standalone libraries only for OS/GPU/TLS/crypto/text-shaping infrastructure.
- **Selected Approach**: Option 3.
- **Reasons**: Writing TLS or raw cross-platform GPU backends from scratch delays core engine progress and increases security risk. Conversely, embedding any existing browser engine violates Helix's core mission. Every candidate dependency is audited for maintenance, license (`MIT`/`Apache-2.0`/`BSD` preferred; `MPL-2.0` flagged for review), security, compile cost, and API stability in `docs/research/rust-dependencies.md`.
- **Trade-offs**: Requires ongoing dependency discipline and auditing in each phase.
- **Testing Requirements**: Document every newly added dependency in `docs/research/rust-dependencies.md` with version, license, justification, and phase.

---

## ADR-0004: Independent HTML5 and CSS3 Parsers vs Direct Crate Reuse

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: High-quality Rust crates `html5ever` (MIT/Apache-2.0) and `cssparser` (MPL-2.0) exist on crates.io. Should Helix adopt them or implement its own WHATWG/W3C parsers?
- **Relevant Specification**: WHATWG HTML Living Standard §13.2 (`https://html.spec.whatwg.org/`); W3C CSS Syntax Level 3 (`https://www.w3.org/TR/css-syntax-3/`).
- **Reference Implementation**: Servo uses `html5ever` and `cssparser`; Ladybird implements independent C++ parsers validated by WPT/html5lib-tests.
- **Available Approaches**:
  1. Adopt `html5ever` and `cssparser` as runtime dependencies.
  2. Implement independent `helix-html` and `helix-css` parsers directly against official specifications, using `html5lib-tests` and WPT as conformance oracles.
- **Selected Approach**: Option 2.
- **Reasons**: Directly fulfills Helix's core independence mandate, integrates natively with `helix-core`'s generational arena, `StringInterner`, `Span`/`DiagnosticSink`, and `ResourceLimits`, and avoids pulling `MPL-2.0` (`cssparser`) or Servo-coupled crate trees into core engine layers.
- **Trade-offs**: Significantly higher implementation effort to reach full edge-case parity with `html5ever` and `cssparser`. Mitigated by incremental spec implementation, fuzzing, and conformance test suites.
- **Testing Requirements**: Track exact pass rates against `html5lib-tests` (Phase 2) and CSS syntax/selector WPT suites (Phase 4), plus fuzz testing.

---

## ADR-0005: Display-List Decoupling — Software Rasterizer First, `wgpu` Second

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Starting directly with GPU shaders/surfaces makes layout and paint correctness hard to debug and requires heavy compile-time/GPU dependencies before the engine can draw a single rectangle.
- **Relevant Specification**: CSS Painting / Stacking Contexts; WebGPU target reference (`https://www.w3.org/TR/webgpu/`).
- **Reference Implementation**: Servo's display-list / WebRender split and Chromium's RenderingNG paint records / Viz split.
- **Available Approaches**:
  1. Immediate-mode `wgpu` rendering directly inside layout.
  2. Emit an immutable display list in `helix-paint`, implement a deterministic headless software rasterizer first (Phase 6), then add a `wgpu` compositor backend consuming the same display list (Phase 7).
- **Selected Approach**: Option 2.
- **Reasons**: Enables fast deterministic CI/headless pixel reftests without requiring a GPU driver, separates layout correctness from shader bugs, and enforces clean renderer boundaries early.
- **Trade-offs**: Software rasterizer has lower peak throughput than GPU until Phase 7 lands.
- **Testing Requirements**: Phase 7 GPU renders must be validated against Phase 6 software reference renders within a documented pixel-diff tolerance.

---

## ADR-0006: Windows `x86_64-pc-windows-gnu` Toolchain & Bounded Cargo Parallelism

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: The primary Windows development host has 12C/16T CPU, 7.63 GB RAM (often <1.5 GB free), no Visual Studio/MSVC Build Tools installed, and WinLibs MinGW-W64 (`gcc.exe` 16.2.0 `x86_64-w64-mingw32`) already available.
- **Relevant Specification**: N/A (build environment).
- **Reference Implementation**: Official `rustup` Windows GNU toolchain.
- **Available Approaches**:
  1. Require installing multi-GB Visual Studio C++ Build Tools for `x86_64-pc-windows-msvc`.
  2. Use `x86_64-pc-windows-gnu` with `.cargo/config.toml` setting `[build] jobs = 2`.
- **Selected Approach**: Option 2.
- **Reasons**: Works immediately without heavy MSVC downloads, uses the installed MinGW toolchain, and caps concurrent `rustc` memory usage to prevent OOM thrashing on 8 GB RAM.
- **Trade-offs**: Some Windows-specific crates later (e.g., MSVC-only SDK bindings) may require re-evaluating MSVC or verifying GNU support during Phase 7/10/11.
- **Testing Requirements**: `cargo check`, `cargo test`, `cargo clippy`, and `--release` benchmark must all build and execute cleanly under this toolchain configuration.

---

## ADR-0007: `TreeSink` Trait Decoupling & Static WHATWG Entity Table in `helix-html`

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: `helix-html` (Phase 2) must build complete DOM trees before `helix-dom` (Phase 3) exists, without later rewriting the tree builder or introducing regex/heavy external dependencies.
- **Relevant Specification**: WHATWG HTML Living Standard §13.2 (`https://html.spec.whatwg.org/`), `https://html.spec.whatwg.org/entities.json`.
- **Reference Implementation**: Trait-sink decoupling inspired conceptually by `html5ever`'s `TreeSink` design, implemented independently on top of `helix-core::Arena`.
- **Available Approaches**:
  1. Hardcode `TreeBuilder` directly against `HtmlDocument` and refactor in Phase 3.
  2. Define a minimal `TreeSink` trait in `helix-html` implemented by `HtmlDocument` (Phase 2) and later `helix-dom::Document` (Phase 3), with a generated static sorted slice (`entities_table.rs`) for binary-search entity decoding.
- **Selected Approach**: Option 2.
- **Reasons**: Zero runtime dependencies, zero `unsafe`, zero regex, zero double-buffering of DOM trees in Phase 3, and O(log N) allocation-free named-entity lookup.
- **Trade-offs**: Adds a static generated source file (`entities_table.rs`, ~2,231 rows) maintained via `tools/generate_entities.py`.
- **Testing Requirements**: `HtmlDocument` implements `TreeSink` with full invariant checking and passes unit tests, 5,000-input deterministic fuzzing, resource-limit tests, and official `html5lib-tests` + WPT `.dat` conformance suites.

---

## ADR-0008: Intrusive Arena Links & Side-Table `EventTargetState` in `helix-dom`

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Storing `Vec<NodeId>` per DOM node causes one heap allocation per element/parent and adds memory overhead; embedding `EventTargetState` inside every `Node` bloats text/comment/leaf nodes that never register listeners.
- **Relevant Specification**: WHATWG DOM §4 (`https://dom.spec.whatwg.org/`).
- **Available Approaches**:
  1. `Vec<NodeId>` children + inline listener vec inside `Node`.
  2. Intrusive doubly-linked sibling pointers (`parent`, `first_child`, `last_child`, `prev_sibling`, `next_sibling`) inside `helix-core::Arena<Node>`, plus lazy `HashMap<NodeId, EventTargetState>` side table on `Document`.
- **Selected Approach**: Option 2.
- **Reasons**: Eliminates per-node child `Vec` allocations, enables O(1)-space preorder traversal, zero bytes for listener-less nodes, and measured a **+59.8% speedup** parsing the same 98.6 KB structured HTML document (`11.5 ms` → `7.2 ms`, `8.2 MB/s` → `13.1 MB/s`).
- **Trade-offs**: Higher care required when maintaining symmetric doubly-linked sibling pointers (mitigated by `validate_invariants()` and 2,500-op deterministic fuzzing).
- **Testing Requirements**: Unit tests, invariant validator across every live node, self-insertion regression test, and mutation fuzzer.

---

## ADR-0009: Acyclic `helix-dom -> helix-html` Dependency Direction

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Early diagrams envisioned `helix-html` depending on `helix-dom`, which conflicts with Phase 2 shipping `helix-html` independently via `TreeSink` and `helix-dom` exposing `Document::parse_html` / `parse_html_fragment` directly.
- **Selected Approach**: `helix-core` ← `{helix-events, helix-html}` ← `helix-dom` ← `helix-browser` (strictly acyclic).
- **Reasons**: Keeps `helix-html` usable standalone without pulling in DOM events or full mutation validation, while letting `helix-dom` implement `TreeSink` directly with zero wrapper boilerplate.
- **Trade-offs**: `helix-dom` depends on `helix-html` for `Namespace`, `QuirksMode`, `TreeSink`, and fragment parsing.
- **Testing Requirements**: Verified across `cargo test --workspace` with zero cyclic dependencies.

---

## ADR-0010: Separate `helix-css` and `helix-style` Crates with Zero External Dependencies

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Mixing DOM traversal/style resolution into the CSS parser creates unnecessary coupling, prevents standalone stylesheet inspection/parsing, and risks pulling heavy or copyleft (`MPL-2.0`) crates (`cssparser`, `selectors`, `lightningcss`) into core engine layers.
- **Relevant Specification**: W3C CSS Syntax Level 3 (`https://www.w3.org/TR/css-syntax-3/`), CSS Cascade Level 5 (`https://www.w3.org/TR/css-cascade-5/`).
- **Available Approaches**:
  1. Single monolithic `helix-css` crate depending on `helix-dom`.
  2. Adopt `cssparser` / `selectors` (`MPL-2.0`).
  3. Split into DOM-free `helix-css` (syntax, tokenizer, parser, selector AST/specificity, values, property registry) and DOM-coupled `helix-style` (matching, cascade, variables, computed styles, DOM resolver), both pure `std` + local crates under `#![forbid(unsafe_code)]`.
- **Selected Approach**: Option 3.
- **Reasons**: Keeps dependency graph strictly acyclic (`helix-core -> helix-css`, `{helix-core, helix-css, helix-dom, helix-html} -> helix-style`), honors ADR-0004 independence goals, compiles quickly on an 8 GB RAM host, and enforces native `CssLimits` and `DiagnosticSink` throughout.
- **Trade-offs**: Higher implementation effort to match full CSS Syntax/Selectors/Color/Variables edge cases without third-party crates.
- **Testing Requirements**: Unit/TDD tests per module, WPT CSS conformance runner (`docs/testing/css-conformance.md`), and fuzz/resource-limit suites in both crates.

---

## ADR-0011: Typed `PropertyId` Registry, Split `Rc<InheritedStyle>` Storage, and Token-Level Custom Properties

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Storing CSS values as untyped strings wastes RAM, complicates cascade/shorthand expansion, and causes fragile `var()` string-replacement bugs. Conversely, cloning all inherited properties on every DOM element increases memory usage unnecessarily.
- **Relevant Specification**: W3C CSS Cascade Level 5, CSS Custom Properties Level 1 (`https://www.w3.org/TR/css-variables-1/`).
- **Available Approaches**:
  1. Flat `HashMap<String, String>` per element.
  2. Typed `PropertyId` longhand enum + `ShorthandId` expansion + token-preserving custom properties (`Vec<ComponentValue>`) + split `ComputedStyle { inherited: Rc<InheritedStyle>, reset: ResetStyle }`.
- **Selected Approach**: Option 2.
- **Reasons**: Elements that do not modify any inherited or custom property share `Rc::clone(&parent.inherited)` in O(1) time and zero extra allocation. Token-level `var()` preserves whitespace/escape semantics and handles cycle detection + IACVT (`unset` without rolling back) cleanly.
- **Trade-offs**: Single-threaded `Rc` will need migration to `Arc` if parallel styling is added in a later optimization phase.
- **Testing Requirements**: Tests for shorthand expansion, inheritance sharing counter (`StyleStats::inherited_style_shares`), cycle detection, fallback evaluation, IACVT, and billion-laughs token caps.

---

## ADR-0012: Right-to-Left Selector Matching, Rule Hash Index, and Benchmarked Ancestor Bloom Filter

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Testing every stylesheet rule against every DOM element scales as O(elements × rules), which degrades rapidly on large real-world documents.
- **Relevant Specification**: W3C Selectors Level 4 (`https://www.w3.org/TR/selectors-4/`).
- **Reference Implementation**: Conceptual patterns from Servo Stylo and modern browser engines (documented in `docs/research/css-engine-analysis.md`).
- **Selected Approach**: Right-to-left selector matching paired with a rightmost-key `RuleIndex` (ID, class, tag, universal buckets) and a toggleable fixed-size counting `AncestorBloomFilter` (zero heap allocation during traversal).
- **Reasons**: Avoids unnecessary DOM ancestor walks and skips irrelevant rules immediately. Making the Bloom filter toggleable on `StyleResolver` allows objective before/after benchmarking on identical workloads.
- **Trade-offs**: Adds modest rule-indexing work during stylesheet preparation and small fixed Bloom filter state per document walk.
- **Testing Requirements**: Equivalence tests asserting `RuleIndex` + Bloom filter produce identical matches to brute-force matching, zero-false-negative Bloom filter tests, and release benchmarks comparing Bloom OFF vs ON.

---

## ADR-0013: Separated `BoxTree` and `FragmentTree` Arenas with Intrusive Links

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Coupling layout calculations directly to DOM nodes breaks CSS semantics (`display: none`, anonymous boxes, flex item blockification, split inline elements across wrapped lines) and forces Phase 6 Paint to read mutable layout state.
- **Relevant Specification**: CSS 2.2 Visual Formatting Model (`https://www.w3.org/TR/CSS22/visuren.html`), CSS Fragmentation Level 3 (`https://www.w3.org/TR/css-break-3/`).
- **Reference Implementation**: Conceptual separation from Servo Layout 2020 (`BoxTree` → `FragmentTree`) and Ladybird LibWeb (`Layout::Node` → `Paintable`).
- **Selected Approach**: Two contiguous `helix_core::Arena` trees (`BoxTree` and `FragmentTree`) using intrusive doubly-linked sibling pointers (zero per-node child `Vec` heap allocation). `FragmentTree` supports multiple `Fragment`s referencing a single `BoxId` (e.g., an inline `<span>` wrapped across multiple lines) and exposes an immutable Paint-ready API.
- **Trade-offs**: Requires maintaining two distinct tree arenas, offset by cleaner invariants, incremental subtree reuse, and zero DOM coupling during painting.
- **Testing Requirements**: Unit tests for `display: none` skipping, anonymous block generation, flex blockification, multi-fragment wrapped inlines, and full geometry invariants.

---

## ADR-0014: Pluggable `TextMeasurer` Abstraction & `parley` Selected for Phase 6

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Real Unicode text shaping (HarfBuzz/`harfrust`, `ICU4X`, font fallback) brings heavy compile/RAM cost on a 7.63 GB host, while writing a naive shaping engine violates engineering standards.
- **Relevant Specification**: CSS Inline Layout Level 3, CSS Text Level 3.
- **Available Approaches**:
  1. Adopt `cosmic-text` immediately in Phase 5.
  2. Adopt `parley` immediately in Phase 5.
  3. Define a pluggable `TextMeasurer` trait in `helix-layout` with deterministic headless metrics (`FixedMetricsTextMeasurer`) for Phase 5, and integrate `parley` in Phase 6 (`helix-paint`).
- **Selected Approach**: Option 3 (`parley` as Phase 6 candidate).
- **Reasons**: Keeps Phase 5 zero-external-dep, deterministic, and fast-compiling while designing the exact boundary needed for `parley` (selected over `cosmic-text` for richer web-like inline-box ergonomics and `ICU4X` alignment).
- **Trade-offs**: Phase 5 does not perform real font loading, kerning, BiDi, or complex-script shaping — explicitly documented as deferred to Phase 6.
- **Testing Requirements**: Trait-based IFC/whitespace/line-wrap tests covering all `white-space` modes and forced breaks.

---

## ADR-0015: Additive Layout Properties with Boxed Rare-Data Storage in `helix-style::ResetStyle`

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Phase 5 needs Flexbox (`flex-*`, `order`, `justify-content`, `align-*`, `gap`), positioning (`top`/`right`/`bottom`/`left`/`inset`/`z-index`), and `vertical-align` computed values without bloating every non-flex, static DOM element's `ResetStyle`.
- **Selected Approach**: Add rare-data `Option<Box<FlexStyle>>` and `Option<Box<[ComputedLengthPercentageAuto; 4]>>` fields plus `z_index: Option<i32>` and `vertical_align: ComputedVerticalAlign` to `ResetStyle`, with ergonomic accessors returning CSS initial values when `None`.
- **Reasons**: Preserves compact memory footprint for typical block/inline elements (`Option<Box<T>>` is 8 bytes when absent) and keeps all Phase 1–4 APIs 100% backwards-compatible.
- **Trade-offs**: Elements that explicitly set flex or inset properties pay one small boxed allocation.
- **Testing Requirements**: Unit tests for all new longhands, shorthands (`flex`, `flex-flow`, `gap`, `inset`), and default accessor values.

---

## ADR-0016: Backend-Agnostic Immutable `DisplayList` and Zero-DOM-Dependency `helix-paint`

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Phase 6 must turn layout output into pixels on CPU today and support GPU rendering (`wgpu`) in Phase 7 without coupling painting logic to DOM internals or layout algorithms.
- **Relevant Specification**: CSS 2.2 §9.9 & Appendix E (Stacking Contexts / Painting Order).
- **Selected Approach**: Create `crates/helix-paint` consuming strictly `(&helix_layout::BoxTree, &helix_layout::FragmentTree)` (no dependency on `helix-dom`, `helix-html`, or `helix-events`). Build a deterministic `StackingContextTree` and emit an owned, immutable `DisplayList` of `PaintCommand`s consumable by both Phase 6's CPU `SoftwareRasterizer` and Phase 7's `wgpu` backend.
- **Reasons**: Enforces clean layer separation, prevents DOM-lifetime leaks or dangling references, enables deterministic command inspection (`inspect-paint`), and avoids rebuilding paint logic for GPU acceleration.
- **Trade-offs**: Text runs and font family vectors are copied into `DisplayList` so it remains self-contained and immutable after layout is dropped.
- **Testing Requirements**: Display list ordering tests covering all 7 Appendix E phases, stacking context isolation, `opacity` layers, `visibility: hidden`, and clip culling.

---

## ADR-0017: Rare-Data `border-radius` Storage in `helix-css` and `helix-style`

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: CSS Backgrounds & Borders Level 3 rounded corners are required by Phase 6 painting, but adding 8 `ComputedLengthPercentage` fields directly inline would bloat `ResetStyle` for every rectangular element.
- **Relevant Specification**: CSS Backgrounds and Borders Level 3 §5.1 (`border-radius`) & §5.5 (Corner Overlap).
- **Selected Approach**: Add `PropertyId::{BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius}` and `ShorthandId::BorderRadius` (supporting 1–4 horizontal values and optional `/ 1–4` vertical values, rejecting negatives) in `helix-css`, and store `pub border_radius: Option<Box<[[ComputedLengthPercentage; 2]; 4]>>` in `helix-style::ResetStyle` with `ComputedStyle::border_radius()` returning `&ZERO_BORDER_RADIUS` when `None`.
- **Reasons**: Keeps `ResetStyle` compact (`Option<Box<T>>` is 8 bytes when absent) and maintains 100% backward compatibility for Phases 1–5.
- **Trade-offs**: Elements specifying `border-radius` allocate one small boxed 64-byte array.
- **Testing Requirements**: Unit tests for 1–4 value shorthand expansion, elliptical `/` syntax, negative rejection, percentage & `em`/`rem` resolution, and CSS-wide keywords.

---

## ADR-0018: Adopting `parley 0.14` + `swash 0.2` Behind Isolated Adapter & Unified `TextMeasurer`

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Layout measurement and Paint glyph rendering must agree on glyph advances, font metrics, and line heights, while supporting real OpenType shaping, kerning, ligatures, font fallback, and Unicode text without leaking third-party types across the workspace.
- **Relevant Specification**: CSS Inline Layout Level 3, CSS Text Level 3.
- **Available Approaches**:
  1. Keep only `FixedMetricsTextMeasurer` bitmap text (no real shaping).
  2. Expose `parley` types across `helix-layout` and `helix-paint`.
  3. Add backwards-compatible default methods (`font_metrics_with_family`, `measure_advance_with_family`) to `helix_layout::TextMeasurer`, and encapsulate `parley = "0.14"` + `swash = "0.2"` inside `helix-paint::text::ParleyTextShaper` implementing both `helix_layout::TextMeasurer` and `helix_paint::TextShaper`.
- **Selected Approach**: Option 3, while retaining `FixedMetricsBitmapShaper` for deterministic font-independent unit testing.
- **Reasons**: Both `parley` (`0.14.0`, MSRV `1.96`) and `swash` (`0.2.11`) are dual-licensed `Apache-2.0 OR MIT`, pure Rust, and actively maintained. Keeping them behind `ParleyTextShaper` prevents ecosystem lock-in and guarantees Layout and Paint use the exact same font matching and shaping pipeline.
- **Trade-offs**: Increases initial compile time and dependency count for `helix-paint`; full Unicode BiDi reordering across split inline runs remains future work.
- **Testing Requirements**: Advance-width consistency test between `TextMeasurer` and `TextShaper`, plus real anti-aliased ASCII/Unicode glyph pixel tests.

---

## ADR-0019: Independent Pure-Rust CPU Software Rasterizer and Encapsulated `png 0.18` Codec

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Phase 6 requires a real, `#![forbid(unsafe_code)]`, deterministic CPU software rasterizer and headless PNG exporter without relying on external browser engines or unsafe global allocators.
- **Relevant Specification**: CSS Backgrounds and Borders Level 3, CSS Compositing and Blending Level 1, PNG (ISO/IEC 15948).
- **Available Approaches**:
  1. Adopt `tiny-skia` (`0.12.0`, `BSD-3-Clause`) for 2D rasterization.
  2. Build an independent pure-Rust `#![forbid(unsafe_code)]` CPU rasterizer inside `helix-paint::raster`, and adopt `png = "0.18"` (`MIT OR Apache-2.0`) strictly inside `helix-paint::png_codec`.
- **Selected Approach**: Option 2.
- **Reasons**: CSS boxes, rounded-rectangle SDF masks, diagonal mitered 4-side borders, clip stacks, and Porter-Duff `source-over` compositing are compact, deterministic, and directly auditable against W3C specs. `png 0.18` provides mature, OSS-Fuzz-hardened pure-Rust DEFLATE/CRC32/PNG coding without reinventing compression.
- **Trade-offs**: General-purpose Bézier path rasterization (needed later for `<svg>` / `clip-path`) is deferred until required.
- **Testing Requirements**: Exact pixel boundary tests, nested clip tests, Porter-Duff alpha tests, opacity group layer tests, rounded-rect & 4-color mitered border tests, PNG lossless round-trip tests, and analytical reference pixel-diff tests.

---

## ADR-0020: Adopting `wgpu 31` Encapsulated Inside `helix-gpu` with Zero Extra Runtime Dependencies

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Phase 7 requires a real, cross-platform, hardware-accelerated GPU rendering backend capable of running headless on Windows (DX12 / Vulkan) and future desktop/web targets without violating `#![forbid(unsafe_code)]`, introducing browser-engine dependencies, or bloating the dependency graph with helper crates (`pollster`, `bytemuck`).
- **Relevant Specification**: W3C WebGPU (`https://www.w3.org/TR/webgpu/`), WGSL (`https://www.w3.org/TR/WGSL/`).
- **Available Approaches**:
  1. Direct raw Vulkan/DX12 bindings (high maintenance, extensive `unsafe`).
  2. Adopt `wgpu = "31"` plus `pollster` and `bytemuck`.
  3. Adopt `wgpu = "31"` (`MIT OR Apache-2.0`, MSRV `1.87.0`) strictly inside `crates/helix-gpu`, paired with a tiny pure-`std` `block_on` (`std::task::Wake` + `thread::park`) and explicit little-endian `ByteWriter` serialization (zero `unsafe`, zero extra crates).
- **Selected Approach**: Option 3.
- **Reasons**: Keeps `wgpu` completely isolated behind `helix-gpu`, preserves `#![forbid(unsafe_code)]` across the entire workspace, compiles cleanly on `x86_64-pc-windows-gnu` (WinLibs provides `libd3d12.a`, `libdxgi.a`, `libd3dcompiler.a`), and avoids unnecessary third-party crates.
- **Trade-offs**: `wgpu` increases compile time and initial download size; explicit `ByteWriter` packing requires keeping Rust field order strictly synchronized with WGSL struct layouts (verified by layout unit tests).
- **Testing Requirements**: Unit tests for byte layout & `block_on`, real hardware adapter/device initialization tests, and strict zero-`wgpu` leakage across Phase 1–6 crates.

---

## ADR-0021: Multi-Adapter Selection Policy (`Auto` Prefers Integrated GPU) & Device-Loss Recovery

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Modern laptops frequently expose both an integrated GPU (low power, unified memory, lower wake overhead) and a discrete GPU (higher peak throughput, higher power/wakeup cost), or only a software adapter. Hardcoding `HighPerformance` wastes battery and can cause longer startup on light browser workloads.
- **Selected Approach**: Expose `AdapterPreference::{Auto, HighPerformance, LowPower, SoftwareFallback}` and `BackendPreference::{All, Vulkan, Dx12, Metal, Gl}`. Default `Auto` prefers a capable `IntegratedGpu` over `DiscreteGpu` (filtering out adapters lacking `rgba8_unorm_renderable`). `GpuContext` attaches non-panicking `set_device_lost_callback` and `on_uncaptured_error` hooks and exposes `recover()` to rebuild device, queue, and pools cleanly.
- **Reasons**: Matches browser power/memory efficiency goals while allowing users and benchmarks to explicitly opt into discrete GPU (`--adapter high-power`) or software fallback (`--adapter software`).
- **Trade-offs**: Integrated GPUs have lower peak raster fill rate than discrete GPUs on extreme workloads.
- **Testing Requirements**: Pure unit tests covering all 4 selection policies, backend tie-breaking, missing renderability filtering, and real dual-GPU enumeration verification on host hardware.

---

## ADR-0022: Premultiplied-Alpha `Rgba8Unorm` GPU Targets & Un-premultiply Readback for CPU Parity

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: `helix-paint::SoftwareRasterizer` composites straight-alpha RGBA8 pixels using Porter-Duff `source-over`, whereas hardware blending on GPUs operates cleanly and associatively in premultiplied alpha—especially across intermediate offscreen opacity layers.
- **Relevant Specification**: CSS Compositing and Blending Level 1 §3.2 (`https://www.w3.org/TR/compositing-1/`).
- **Selected Approach**: All GPU render targets and offscreen compositing layers use `Rgba8Unorm` storing premultiplied alpha with `wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING`. WGSL shaders emit `vec4(rgb * a, a)`. `readback.rs` un-premultiplies back to straight-alpha RGBA8 when producing a `PixelBuffer`.
- **Reasons**: Eliminates dark-fringe interpolation bugs, makes nested offscreen layer compositing algebraically equivalent to straight-alpha Porter-Duff `source-over`, and keeps `helix-paint::PixelBuffer` format unchanged.
- **Trade-offs**: 8-bit quantization of intermediate premultiplied pixels can introduce `±1..2` LSB rounding differences vs floating-point CPU math on translucent overlaps.
- **Testing Requirements**: CPU/GPU parity tests verifying exact match (`tol = 0`) on opaque solid colors/rectangles and tight bounded tolerances (`tol = 2..3`) on translucent blending, rounded corners, borders, layers, and text.

---

## ADR-0023: Instanced GPU Batching, Scissor-First Clipping & Content-Hashed `R8Unorm` Glyph Atlas

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Drawing one WebGPU draw call per DOM primitive or allocating an offscreen texture per clip region creates severe CPU/GPU overhead, while CSS border instances exceed WebGPU's 16-attribute vertex limit if packed as vertex attributes.
- **Selected Approach**:
  1. Compile `DisplayList` into coalesced instanced batches across 4 WGSL pipelines: `rect.wgsl`, `border.wgsl` (read-only storage buffer indexed by `@builtin(instance_index)`), `glyph.wgsl`, and `layer.wgsl`.
  2. Use hardware `set_scissor_rect` for rectangular clips with zero offscreen textures; store rounded clips in a 32-slot uniform table evaluated inside fragment shaders.
  3. Pack `ShapedGlyphBitmap` alpha masks from `helix-paint::TextShaper` into a content-hashed `R8Unorm` shelf-packed `GlyphAtlas` with 1-px transparent gutters and safe batch-flush reset on overflow.
- **Reasons**: Maximizes GPU batching efficiency, guarantees compatibility with WebGPU minimum vertex attribute limits across DX12/Vulkan/Metal, avoids unnecessary offscreen allocations, and reuses `ParleyTextShaper` identically to Phase 6.
- **Trade-offs**: Rounded clip depth within a single frame is capped by the 32-slot uniform table (falling back to safe flush/limit check when exceeded); very large glyphs exceeding atlas dimensions are skipped with diagnostics rather than panicking.
- **Testing Requirements**: Batch coalescing unit tests, glyph atlas shelf packing/hit/reset tests, oversized glyph safety test, and multi-frame leak/reuse tests.

---

## ADR-0024: Phase 8 Crate Decomposition (`helix-network`, `helix-runtime`, `helix-window`)

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Turning Helix from a headless rendering pipeline into an interactive windowed browser requires networking, TLS, navigation lifecycle, input handling, scrolling, Chrome UI, OS windowing, and swapchain presentation. Placing all of this inside `helix-browser` would create a monolithic crate and leak `wgpu`/`winit` dependencies across headless tests.
- **Selected Approach**: Introduce three strictly separated workspace crates:
  1. `crates/helix-network`: URL handling, security policies, HTTP/1.1 + `rustls` TLS client, bounded worker pool (`helix-core` only).
  2. `crates/helix-runtime`: document lifecycle, session history, CSS link loader, viewport/DPI math, paint-order hit testing, scrolling, `FrameScheduler`, isolated Browser Chrome UI (zero `wgpu`, zero `winit`).
  3. `crates/helix-window`: `winit 0.30` event loop, `wgpu 31` `SurfaceManager` presentation, and `softbuffer 0.4` CPU fallback.
  `helix-browser` remains a thin CLI/app entrypoint.
- **Reasons**: Keeps every layer independently testable without a display server or GPU, preserves Phase 1–7 boundaries, and enforces `#![forbid(unsafe_code)]` across all new crates.
- **Trade-offs**: Adds three workspace crates and small adapter traits (`WakeEvent` callback, `InputEvent` mapping).
- **Testing Requirements**: Unit/integration tests run headlessly in `helix-network` and `helix-runtime`; windowing/presentation tests live in `helix-window`.

---

## ADR-0025: Bounded Worker-Pool HTTP/1.1 Client with `rustls` (`ring`), `webpki-roots`, and `url`

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Phase 8 needs non-blocking HTTP/HTTPS navigation and external CSS loading with real TLS certificate verification on `x86_64-pc-windows-gnu` (WinLibs MinGW) without pulling in an oversized async runtime (`tokio`/`hyper`) or disabling certificate checks.
- **Available Approaches**:
  1. `tokio` + `hyper` + `aws-lc-rs` (heavy compile graph; `aws-lc-rs` is historically fragile on Windows GNU toolchains).
  2. Pure `std::net::TcpStream` HTTP/1.1 client + `rustls = "0.23"` (`default-features = false, features = ["ring", "std", "tls12"]`) + `rustls-pki-types = "1"` + `webpki-roots = "1"` + `url = "2"` executed on a bounded `std::thread` worker pool.
- **Selected Approach**: Option 2, with `rcgen = "0.14"` (`ring`) as a dev-dependency for local HTTPS certificate-verification tests.
- **Reasons**: All crates are dual-licensed `MIT`/`Apache-2.0`/`ISC`, avoid OpenSSL C dependencies, avoid `tokio` runtime overhead on an 8 GB RAM host, enforce strict TLS 1.2/1.3 cert/hostname verification via Mozilla root CAs, and support cooperative cancellation plus bounded concurrency/memory.
- **Trade-offs**: HTTP/2, HTTP/3, keep-alive pooling, and gzip/brotli decompression are deferred to a later networking phase (Phase 10+).
- **Testing Requirements**: Local HTTP server tests (HTML/CSS, chunked, redirects, loops, 404/500, timeout, cancellation, concurrency), local `rustls`+`rcgen` HTTPS tests (valid CA pass, untrusted self-signed reject, wrong hostname reject), and 500+ malformed URL/HTTP fuzz cases.

---

## ADR-0026: `winit 0.30` (`ControlFlow::Wait`), Non-sRGB `wgpu 31` Surface & `softbuffer 0.4` Fallback

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Interactive presentation requires low idle CPU usage, accurate color output without double-gamma bugs, zero-readback GPU frame presentation, and an independent CPU window fallback when no GPU is available or `--backend cpu` is selected.
- **Selected Approach**:
  1. Use `winit = "0.30"` (`ApplicationHandler<WakeEvent>`) running under `ControlFlow::Wait` with `EventLoopProxy` wakeup from background network workers.
  2. Extend `helix-gpu` with `SurfaceManager` (preferring non-sRGB `Bgra8Unorm`/`Rgba8Unorm` to match existing WGSL sRGB outputs) and `GpuRenderer::present_display_list` (root pass renders directly into `SurfaceTexture` while child opacity layers render into pooled `Rgba8Unorm` textures).
  3. Implement CPU window fallback using `softbuffer = "0.4"` fed directly by `helix-paint::SoftwareRasterizer` (zero `wgpu` dependency).
  4. Never silently fall back when `--backend gpu` is explicitly requested; fall back only in `--backend auto`.
- **Reasons**: Avoids busy-loop CPU burn, eliminates GPU→CPU readback stall during live browsing, fixes `0×0` minimize crashes, and guarantees safe drop order (`presenter` declared before `window`).
- **Trade-offs**: On non-sRGB swapchains, blending happens in sRGB-encoded space (matching the Phase 6 CPU rasterizer and Phase 7 offscreen parity baseline).
- **Testing Requirements**: Surface format selection unit tests, `0×0` resize guard tests, mixed-format pipeline cache tests, real window GPU presentation smoke test + screenshot, and idle CPU measurement.

---

## ADR-0027: Paint-Order Hit Testing, Zero-Relayout Scrolling, `FrameScheduler` & `BeginLayer` Transform Fix

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Scrolling must not re-run full style/layout passes on every wheel event; hit testing must agree with CSS 2.2 Appendix E paint order and clipping; and opacity layers (`BeginLayer`) previously discarded `prev_tx` transforms when pushed, which would misalign scrolled or DPI-scaled layers.
- **Selected Approach**:
  1. Add `build_stacking_tree_with_scrolls` in `helix-paint` and `DisplayListBuilder::with_scroll_offsets` to offset container contents while keeping overflow clips fixed.
  2. Fix `BeginLayer` in both `helix-paint/src/raster/rasterizer.rs` and `helix-gpu/src/compositor/batch.rs` to compose `Transform2D::translate(-ox, -oy).then(prev_tx.current())`.
  3. Implement `hit_test_document` walking `build_stacking_tree_with_scrolls` in reverse paint order with rectangular and rounded-rect SDF clip checks.
  4. Implement `FrameScheduler` coalescing `None < CompositeOnly < PaintOnly < LayoutAndPaint < FullStyleAndLayout`.
- **Reasons**: Ensures pixel-accurate hit testing and scrolled opacity-layer compositing with minimal CPU work per scroll/hover frame.
- **Trade-offs**: Scroll updates still rebuild the `DisplayList` (fast CPU pass); GPU-only scroll layer transform caching is a future optimization.
- **Testing Requirements**: Unit tests for `BeginLayer` under scroll/scale transforms in both `helix-paint` and `helix-gpu`, reverse paint-order hit-testing tests (z-index, rounded clip, nested overflow, `visibility: hidden`), and zero-relayout scroll verification.

---

## ADR-0028: Isolated Browser Chrome UI & Defense-in-Depth Security Limits

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Browser navigation controls (address bar, Back/Forward, Reload/Stop, error display) must remain responsive and tamper-proof even when web content fails to load, overflows its viewport, or contains hostile HTML/CSS.
- **Selected Approach**: Render Browser Chrome directly from `BrowserChromeState` (independent of website `Document`/`DOM`) above a hard `PushClip` boundary separating Web Content (`y >= chrome_height`). Enforce explicit `NetworkLimits` and `RuntimeLimits` across every fetch, redirect, stylesheet, history stack, and UI event queue. Restrict `file://` via `FileAccessPolicy` (`Disabled` by default, canonicalized `AllowedRoots` when explicitly opted in) and forbid remote `http(s)` pages from loading or redirecting to `file://` or unsafe schemes.
- **Reasons**: Prevents URL spoofing/UI overwrite via document CSS/overflow, prevents path traversal and redirect loops, and enforces strict resource budgets.
- **Trade-offs**: Browser Chrome styling is minimalist/fixed-layout (no tabs, bookmarks, or native OS controls in Phase 8). Full Same-Origin Policy process isolation awaits Phase 11+.
- **Testing Requirements**: Chrome/Content clip isolation tests, address-bar editing & shortcut tests, `file://` path-traversal rejection, remote-to-`file://` redirect rejection, and HTML-escaped error page tests.

---

## ADR-0029: Selecting QuickJS-NG (`rquickjs 0.15`) Isolated Inside `helix-js`

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Phase 9 requires embedding a real ECMAScript engine into Helix with strong execution limits (hard heap ceiling, hard stack limit, preemptive timeout and cross-thread navigation cancellation), low RAM footprint, fast startup, Promise job control, and clean builds on `x86_64-pc-windows-gnu`.
- **Available Approaches**:
  1. `v8 158.1.0` (`rusty_v8`): blocked on `x86_64-pc-windows-gnu` (MSVC-only), 30–50+ MB binary overhead, tens of MB baseline RAM per Isolate.
  2. `boa_engine 0.22.0`: pure Rust, ~94–96.6% Test262, but lacks hard JS heap ceiling in `boa_gc` and wall-clock / external `AtomicBool` interrupt callback, and carries heavy default ICU/Temporal dependencies.
  3. `rquickjs 0.15.0` (QuickJS-NG, `MIT`, MSRV `1.87`, prebuilt bindings for `x86_64-pc-windows-gnu`, `default-features = false, features = ["std", "array-buffer"]`, **without** `rust-alloc`).
- **Selected Approach**: Option 3, strictly encapsulated inside `crates/helix-js` with zero `rquickjs` types leaked into the workspace.
- **Reasons**: Hard `set_memory_limit` (requires default libc allocator, NOT `rust-alloc`), hard `set_max_stack_size`, exact `memory_usage()` telemetry, true periodic VM interrupt callback (`set_interrupt_handler`), sub-millisecond startup, KB-scale per-realm memory, native Promise job draining, and ~98% core Test262 compliance.
- **Trade-offs**: QuickJS-NG is a C library (no compile-time Rust safety inside the VM itself) and has no optimizing JIT. Mitigated by `#![forbid(unsafe_code)]` across all Helix crates, strict resource caps, zero privileged host APIs, and full engine encapsulation so Boa or a native Helix VM can be evaluated later.
- **Testing Requirements**: ECMAScript language & built-in tests, Test262 subset conformance, hard heap OOM / stack overflow / infinite-loop interrupt tests, and clean `x86_64-pc-windows-gnu` build verification.

---

## ADR-0030: Three-Crate JavaScript Separation (`helix-js`, `helix-js-bindings`, `helix-js-runtime`)

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Mixing the raw ECMAScript VM, Rust↔JS host object marshaling, console diagnostics, `<script>` discovery, and microtask scheduling into `helix-runtime` would tightly couple browser lifecycle code to one JS engine and blur the boundary between ECMAScript and Web APIs.
- **Selected Approach**: Split into three `#![forbid(unsafe_code)]` crates:
  1. `helix-js`: engine-agnostic VM wrapper (`JsRealm`, `JsValue`, `JsError`, `JsRuntimeLimits`, `JsMemoryUsage`).
  2. `helix-js-bindings`: value conversions, generational `helix_core::Arena`-backed `HostObjectRegistry`, `HostFunctionRegistry`, `HostEnvironmentInstaller` trait (for Phase 10 DOM/Web APIs), and cycle-safe bounded `console`.
  3. `helix-js-runtime`: `DocumentJsRuntime` (1-to-1 with `DocumentSession`), `<script>` discovery/classification, `MicrotaskScheduler`, categorized `JsDiagnostic`s, and clean `dispose()`.
- **Reasons**: Keeps engine internals replaceable, prevents dangling Rust handles via generational arena validation, and prepares a stable Phase 10 DOM binding surface.
- **Trade-offs**: Slight crate coordination overhead across three small crates.
- **Testing Requirements**: Binding round-trip tests, stale-handle use-after-dispose tests, circular `console.log` tests, and repeated navigation isolation tests.

---

## ADR-0031: Dual Preemptive Execution Limits & Bounded Microtask Checkpoints

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Untrusted scripts can trigger infinite loops (`while (true) {}`), uncatchable `try/catch` spins, stack overflows, excessive allocations, or infinite Promise chains (`function loop(){ Promise.resolve().then(loop); }`).
- **Selected Approach**:
  1. Configure QuickJS-NG hard heap (`max_heap_bytes`, default `16 MiB`) and hard stack (`max_stack_bytes`, default `512 KiB`) limits on every `JsRealm`.
  2. Install a single `set_interrupt_handler` checking both `cancelled: Arc<AtomicBool>` (navigation cancel / `stop()` / tab close) and `deadline_ns: Arc<AtomicU64>` (monotonic wall-clock execution timeout, default `500 ms` per script/checkpoint).
  3. Drain Promise jobs in bounded single steps via `MicrotaskScheduler` enforcing `max_microtask_queue_size` (default `10,000` jobs/checkpoint), `max_execution_ms`, and cancellation.
- **Reasons**: Blocks infinite loops even inside `try/catch`, prevents UI-thread hangs, and guarantees stale scripts abort cleanly on navigation.
- **Trade-offs**: Interrupt checks occur at VM loop/call checkpoints, not inside long-running native Rust host callbacks (which must remain bounded themselves).
- **Testing Requirements**: Unit/security tests for `while(true){}`, `for(;;){}`, `try{while(true){}}catch{}`, deep recursion, OOM allocation, unbounded Promise chain, and cross-thread `AtomicBool` cancellation.

---

## ADR-0032: Script Loading Pipeline, `Module` Boundary & Non-Reentrant Parser Scope

- **Date**: 2026-12-23
- **Status**: Accepted
- **Problem**: Real HTML documents contain inline classic, external classic, `defer`, `async`, and `type="module"` `<script>` elements, and HTML parsing has bidirectional coupling with `document.write()` in full browsers.
- **Selected Approach**:
  1. Extend `helix-network` with `ResourceKind::Script`, `NetworkLimits::max_script_bytes` (default `4 MiB`), and `MimeType::is_javascript()`.
  2. Classify `<script>` elements in `helix-js-runtime::script_loader` per HTML Standard §4.12.1.1 into `ClassicInline`, `ClassicExternal`, `ClassicDefer`, `ClassicAsync`, and `Module`.
  3. Execute scripts **exclusively** on the main runtime thread in deterministic order (blocking classic inline/external in document order, then `defer`, `async` as arrived) with a microtask checkpoint after each script.
  4. Never execute `type="module"` as classic — report `JsDiagnosticKind::UnsupportedFeature` at the module extension boundary.
  5. Document explicitly that `helix-html` parser re-entrancy (`document.write()`) is deferred to Phase 10 DOM integration.
- **Reasons**: Delivers safe, spec-aligned script classification and ordering without faking module semantics or risking worker-thread JS execution.
- **Trade-offs**: Scripts run after initial HTML parse rather than suspending the tokenizer mid-stream; `document.write()` is not yet supported.
- **Testing Requirements**: Script discovery & MIME tests, classic vs `defer` execution order test, 404/network error diagnostic test, `type="module"` non-execution test, and remote→`file://` script security block test.

---

## ADR-0033: Shared `Rc<RefCell<Document>>` Single-Source-of-Truth DOM Bridge & Granular Rendering Invalidation

- **Date**: `2026-12-24`
- **Status**: Accepted
- **Problem**: Phase 9's `DocumentJsRuntime` had no live access to `helix_dom::Document`. Copying the DOM into JS objects would violate the single-source-of-truth requirement and desync rendering.
- **Selected Approach**: Store `Document` inside `Rc<RefCell<Document>>` shared between `ActiveDocumentData` (`helix-runtime`) and `DomHostState` (`helix-js-runtime`). Keep `BrowserRuntime::document(&self) -> Option<std::cell::Ref<'_, Document>>` for backward compatibility. Track granular `DomInvalidationFlags` (`style`, `layout`, `paint`, `title`, `stylesheets`) and add `FrameUpdateKind::StyleAndPaint` alongside cached parsed `Vec<Stylesheet>` so paint-only inline style mutations avoid reparsing stylesheets or unnecessarily re-running layout.
- **Reasons**: Zero DOM duplication, zero `unsafe`, minimal churn on existing Phase 8–9 callers, and accurate incremental rendering invalidation.
- **Trade-offs**: Runtime borrow discipline requires every bridge closure to drop `RefCell` borrows strictly before returning to JS.
- **Testing Requirements**: DOM mutation visibility tests from both JS and Rust, paint-only vs layout invalidation tests, and repeated navigation borrow safety tests.

---

## ADR-0034: Private Bootstrap Hooks, Generational Arena Handles, and `WeakRef`/`FinalizationRegistry` Wrapper Identity

- **Date**: `2026-12-24`
- **Status**: Accepted
- **Problem**: Exposing internal Rust bridge callbacks on `globalThis` pollutes the web namespace, and creating a new JS wrapper per `querySelector` breaks object identity (`document.body === document.querySelector("body")`) and leaks memory if cached strongly.
- **Selected Approach**: Add `JsRealm::install_host_bootstrap` and `JsRealm::invoke_hook` backed by a private `Option<Persistent<Object<'static>>>` dropped strictly **before** `Context` and `Runtime`. Back every host object with generational `HostObjectRegistry` handles (`(slot << 32) | generation`), interned per `(HostObjectTag, target_id)`. Cache JS wrappers in `Map<keyStr, WeakRef<wrapper>>` paired with `FinalizationRegistry` notifying Rust on GC reclamation.
- **Reasons**: Zero `__helix_*` globals on `window`, exact DOM wrapper identity, GC-reclaimable caches, and safe use-after-dispose rejection on document teardown.
- **Trade-offs**: Slight indirection through the private JS bootstrap object; requires strict drop ordering in `JsRealm::dispose()`.
- **Testing Requirements**: Identity equality tests, expando persistence, zero leaked globals test, GC collection stress test, and post-dispose stale handle rejection tests.

---

## ADR-0035: Unified Event Loop Integration for Timers, Microtasks, MutationObserver & Native Input

- **Date**: `2026-12-24`
- **Status**: Accepted
- **Problem**: Running separate event loops or per-timer OS threads causes race conditions, stale callbacks after navigation, and inconsistent ordering between `Promise.then`, `queueMicrotask`, `MutationObserver`, `setTimeout`, and native input events.
- **Selected Approach**: Keep `helix-window`'s single `winit 0.30` event loop, switching `about_to_wait` to `ControlFlow::WaitUntil(deadline)` when `BrowserRuntime::next_timer_deadline()` is `Some`. Store timers in per-document `TimerQueue` (HTML §8.6 4ms clamp for nesting > 5). Deliver `MutationObserver` records strictly at microtask checkpoints. Dispatch both JS `dispatchEvent` and native input events through step-based `helix_events::EventTargetState` bridge calls so JS callbacks never re-enter `ctx.with()` or hold `RefCell` borrows.
- **Reasons**: Deterministic HTML §8.1 task/microtask ordering, zero per-timer threads, automatic cleanup on navigation/disposal, and unified event propagation.
- **Trade-offs**: Timer precision depends on OS/event-loop wake latency (same as desktop browsers).
- **Testing Requirements**: Ordering tests (`sync` → `Promise`/`queueMicrotask`/`MutationObserver` → `setTimeout(0)`), nested timer clamping, cancellation on navigation, capture/target/bubble + `once` + `passive` + `preventDefault` native click integration tests.

---

## ADR-0036: Fail-Closed Fetch Subset & Resumable `IncrementalHtmlParser` (`document.write`)

- **Date**: `2026-12-24`
- **Status**: Accepted
- **Problem**: Web pages expect `fetch()` (including `POST` and `AbortController`) and parser-blocking `<script>` / `document.write()` semantics, without compromising security (SOP/CORS, `file://` isolation) or allowing runaway HTML/script re-entrancy.
- **Selected Approach**:
  1. Extend `helix-network` with `HttpMethod::Post`, `ResourceKind::Fetch`, header/body validation (rejecting forbidden headers), and explicit SOP/CORS gating: Same-Origin allowed; Cross-Origin requires `Access-Control-Allow-Origin` matching `*` or serialized document origin; no automatic cookies; `file://` blocked from `http(s)`/`about:blank`. Execute requests strictly on the existing worker pool and resolve JS Promises on the main thread.
  2. Convert `helix-html::Tokenizer` input to `Cow<'a, str>` and add `IncrementalHtmlParser<S>` + `SharedDocSink` so inline classic scripts execute at the exact parse position, `document.write()` splices directly at tokenizer cursor `pos` (bounded by `max_document_write_depth = 16` and `max_input_bytes`), and external parser-blocking scripts pause/resume cleanly or abort on navigation.
- **Reasons**: Real interactive web behavior with fail-closed security and zero fake DOM appending.
- **Trade-offs**: Full cookie jar, streaming bodies, and `document.open()` replacement remain deferred to later phases.
- **Testing Requirements**: GET/POST/JSON/`ArrayBuffer` fetch tests, `AbortController` pre-abort and in-flight abort tests, SOP/CORS allow & reject tests, `document.write()` insertion-point ordering tests, nested depth cap tests, and navigation cancellation during paused external script load.

---

## ADR-0037: Independent `helix-security` Crate for Origin/Site, CORS, CSP (via `ring`), PNA & Mixed Content

- **Date**: `2026-12-24`
- **Status**: Accepted
- **Problem**: Security policy logic (origin/site matching, CORS preflight/ACEH/credentials/redirects, CSP Level 3 hashing/enforcement, Private Network Access IP checks, Mixed Content, renderer capabilities) was scattered or absent across `helix-network` and `helix-runtime`.
- **Selected Approach**: Create zero-`unsafe` (`#![forbid(unsafe_code)]`), zero-regex `crates/helix-security` depending only on `helix-core`, `url = "2"`, and `ring = "0.17"` (already in `Cargo.lock`, zero custom cryptography). Keep `helix-security` independent of DOM/JS/network transport so both broker and renderer worker can enforce identical policies.
- **Reasons**: Single auditable source of truth for security decisions, zero new crypto dependencies, clean acyclic DAG.
- **Trade-offs**: `registrable_domain` uses a curated multi-label PSL subset until full PSL ingestion is justified.
- **Testing Requirements**: Unit/conformance tests for opaque/`about:blank`/`blob:`/`file://`, schemeful same-site, IPv4-mapped IPv6 PNA checks, CORS preflight/ACEH/credentials/redirect tainting, CSP nonce/SHA-256/eval/report-only, and vendored WPT security fixtures.

---

## ADR-0038: Zero-Unsafe Hand-Audited Binary IPC Protocol (`helix-ipc`, `HLXI` v1)

- **Date**: `2026-12-24`
- **Status**: Accepted
- **Problem**: Adding a general-purpose reflection/deserialization framework (`serde`/`bincode`) increases supply-chain and parser-DoS surface when reading untrusted messages from a compromised renderer process.
- **Selected Approach**: Implement a minimal, explicit little-endian framed binary protocol (`HLXI` magic, `u16` version 1, `u32` length prefix) inside `#![forbid(unsafe_code)]` `crates/helix-ipc`. Validate magic, version, and `length <= IpcLimits::max_message_bytes` strictly **before** allocating any buffer, forbid trailing bytes, bound headers/strings/bodies, and enforce `CorrelationTracker` + `BrokerCapabilityGate`.
- **Reasons**: Tiny attack surface, zero extra dependencies, immune to `u32::MAX` length-prefix OOM attacks, and trivial to fuzz deterministically.
- **Trade-offs**: Adding new IPC message fields requires updating explicit encoder/decoder arms.
- **Testing Requirements**: Roundtrip tests for all variants, malformed/truncated/trailing/huge-length rejection tests, 1,000-case deterministic byte fuzzer, and capability denial tests.

---

## ADR-0039: Brokered Out-of-Process `helix renderer-worker` with Crash Recovery

- **Date**: `2026-12-24`
- **Status**: Accepted
- **Problem**: In single-process mode, any renderer hang, memory spike, or compromise shares the OS process with user chrome, network sockets, and filesystem privileges.
- **Selected Approach**: Add a `helix renderer-worker` subcommand (keeping `#![forbid(unsafe_code)]` in `helix-browser`) communicating exclusively over piped `stdin`/`stdout` via `helix-ipc`, managed by `RendererProcessHost` in `helix-sandbox`. The worker never creates `ResourceLoader`, opens sockets, or reads files; every fetch goes through `BrokerCapabilityGate`. Detect crashes on EOF/exit and support clean `recover()`.
- **Reasons**: Establishes real OS process isolation, verifiable PID separation, and crash resilience without bloating the interactive window with premature multi-process GPU texture sharing on 8 GB hosts.
- **Trade-offs**: Full tab-per-process compositing for the interactive `winit` window remains a follow-up milestone.
- **Testing Requirements**: Live spawn test (`worker_pid != browser_pid`), HTML/JS IPC roundtrip, unauthorized `file://` fetch denial at broker, real OS process kill + `recover()` verification, and release OS memory comparison.

---

## ADR-0040: Isolated `crates/helix-sandbox` (`#![deny(unsafe_code)]`) for Windows OS-Level Sandbox

- **Date**: `2026-12-24`
- **Status**: Accepted
- **Problem**: Enforcing Windows OS-level Job Objects, `SetProcessMitigationPolicy`, `CreateRestrictedToken`, and `GetProcessMemoryInfo` requires Win32 FFI (`windows-sys 0.61.2`), which cannot run under `#![forbid(unsafe_code)]`.
- **Selected Approach**: Isolate **all** Win32 FFI inside a single dedicated crate `crates/helix-sandbox` configured with `unsafe_code = "deny"`, using `#[allow(unsafe_code)]` with explicit `// SAFETY:` comments solely around minimal audited Win32 calls wrapped in RAII `OwnedHandle`. Keep all 18 other workspace crates strictly `#![forbid(unsafe_code)]`. Report every active/inactive mitigation truthfully in `SandboxEnforcementReport` (explicitly marking `appcontainer_active: false`).
- **Reasons**: Preserves maximum memory safety across the entire engine while delivering real, OS-enforced Job Object limits (memory cap, `ActiveProcessLimit = 1`, `KILL_ON_JOB_CLOSE`, UI restrictions) and process mitigations on Windows.
- **Trade-offs**: Full Windows AppContainer profile provisioning (kernel ACLs for network/filesystem + inherited pipe SIDs) is documented honestly as deferred rather than faked.
- **Testing Requirements**: Real Windows OS enforcement test proving child-process spawn fails inside the sandbox Job Object, handle cleanup tests, and honest `SandboxEnforcementReport` verification.

---

## ADR-0041: Phase 12 Architectural Decision — Adopt Servo (`libservo` LTS) as Single Web Engine Inside Helix Shell (Gated on Windows MSVC Toolchain Migration & Windows Sandbox Hardening)

- **Date**: `2026-12-24`
- **Status**: Accepted (Conditional on Phase 13.0 Go/No-Go Gate)
- **Evidence Base**: [docs/phase-12/PHASE-12-REPORT.md](docs/phase-12/PHASE-12-REPORT.md), [docs/phase-12/ENGINE-COMPARISON.md](docs/phase-12/ENGINE-COMPARISON.md), [docs/phase-12/COMPATIBILITY-GAP-ANALYSIS.md](docs/phase-12/COMPATIBILITY-GAP-ANALYSIS.md), [docs/phase-12/POC-RESULTS.md](docs/phase-12/POC-RESULTS.md), [docs/phase-12/BENCHMARK-RESULTS.md](docs/phase-12/BENCHMARK-RESULTS.md), [docs/phase-12/MEMORY-ARCHITECTURE-ANALYSIS.md](docs/phase-12/MEMORY-ARCHITECTURE-ANALYSIS.md).
- **Problem**: After 11 phases (~58,458 `src` LOC across 19 crates, `318` passing tests), Helix Engine still lacks ~70–80% of the web-platform surface required by real websites (CSS Grid, Transforms/Animations, SVG, image/video/audio codecs, MSE, Cookies, `localStorage`/`IndexedDB`, HTTP/2+3/Brotli, ES Modules, JIT JS, WebSockets, Web Workers, Service Workers, WebRTC, Form UI, Accessibility). Empirical Phase 12 comparison scored **Option A (Servo `v0.9.0`+ LTS + Helix Shell/Sandbox) = `7.45 / 10`**, **Option C (Controlled Hybrid) = `6.23 / 10`**, **Option B (Helix Custom) = `5.93 / 10`**, and **Option D (Ladybird) = `5.70 / 10`**.
- **Supersedes (in Phase 13 only, after parity gate)**: `ADR-0003` (zero-engine-embedding policy) is superseded *specifically* to allow embedding Rust-native `servo` (`MPL-2.0`, 100% Chromium-free). No existing Helix crate is deleted in Phase 12.

### Explicit Answers to the Ten Mandatory Architectural Questions

1. **Continue the custom Helix engine as primary web engine?**
   **No.** Continuing alone requires multi-year engineering across CSS Grid/Animations, SVG, media codecs, storage, networking, WebRTC, 500+ WebIDLs, and a JIT JS compiler while QuickJS-NG measured `5.5×–7.8×` slower than SpiderMonkey JIT (`149 ms` vs `19–27 ms` on `js_heavy.html`).
2. **Adopt Servo?**
   **Yes — `servo` crate (`v0.9.0`+ LTS line, `MPL-2.0`)**, gated on **Phase 13.0** proving clean `x86_64-pc-windows-msvc` + LLVM source builds and a single-shared-GPU multi-tab RAM benchmark rivaling Brave (`~+30 MB/tab` private commit).
3. **Which Helix crates will be replaced/archived (ONLY after Phase 13.1 parity)?**
   `helix-html`, `helix-dom`, `helix-events`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`, `helix-js`, `helix-js-bindings`, `helix-js-runtime`, `helix-network`, and `helix-gpu` (slimmed or retired once Chrome UI renders via the single shared `wgpu`/WebRender context).
4. **Which Helix crates should be kept & strengthened?**
   `helix-core`, `helix-window` (`winit 0.30` directly matches `servo/examples/winit_minimal.rs`), `helix-browser`, shell/chrome/tabs/bookmarks/history modules from `helix-runtime`, **`helix-sandbox`** (closes Servo's verified Windows `Process::Unsandboxed` gap!), **`helix-security`** (shell navigation/PNA/Origin policy oracle), and **`helix-ipc`** (broker/service control channel).
5. **Can existing UI, navigation, and browser shell be reused?**
   **Yes.** `helix-window` already runs `winit 0.30`, and `helix-runtime::chrome_ui` owns tab bars, omnibox, bookmarks, history, search resolution, and error pages cleanly separated from web-content rendering.
6. **Which JavaScript engine is most suitable?**
   **SpiderMonkey via Servo's `mozjs` (`js_jit` feature, `MPL-2.0`)** — 100% Chromium-free, full ES Modules + WASM, verified **`19–27 ms`** vs QuickJS-NG **`149 ms`**. V8 is rejected to maintain the strict Chromium-free guarantee.
7. **How should process & sandbox architecture be designed?**
   One shared browser shell + GPU/compositor process (avoiding the measured `10×` VRAM/RAM blowup from separate GPU contexts per window), plus site-grouped content processes wrapped with **Helix's `helix-sandbox`** (Windows Job Objects + `SetProcessMitigationPolicy` + Phase 13 `AppContainer` provisioning) — because Servo `v0.9.0`'s `components/constellation/sandboxing.rs` disables `gaol` on Windows and spawns `Process::Unsandboxed`. Also remove or upgrade EOL OpenSSL 1.1.x DLLs (`libcrypto-1_1-x64.dll` / `libssl-1_1-x64.dll`) found in Servo's GStreamer Windows bundle.
8. **How do we avoid duplicate DOM / CSS / Layout / Rendering?**
   Strict single-engine boundary: every browser tab maps 1-to-1 to a single `servo::WebView` attached to the shared `RenderingContext`. Zero Helix DOM, CSS, Layout, Paint, or JS objects are created for web documents. Legacy engine crates are moved out of the production dependency graph once Phase 13.1 passes parity.
9. **How do we guarantee 100% Chromium-free?**
   Zero Chromium, Blink, CEF, WebView2, Electron, or V8 anywhere in the dependency graph. Verified licenses: `servo`/`stylo`/`webrender`/`mozjs` (`MPL-2.0`), `html5ever`/`parley`/`rustls`/`quinn`/`image` (`MIT OR Apache-2.0`), `taffy`/`rquickjs`/`h3` (`MIT`).
10. **What is the realistic roadmap to modern web compatibility?**
    See [docs/phase-12/PHASE-13-ROADMAP.md](docs/phase-12/PHASE-13-ROADMAP.md): Phase 13.0 (Windows MSVC+LLVM build & multi-tab RAM go/no-go gate) → 13.1 (`libservo` multi-tab Helix shell + retire duplicate crates) → 13.2 (Windows `AppContainer` sandbox wrapping Servo content procs & OpenSSL 1.1.x cleanup) → 13.3 (low-RAM budgets & 3-state tab suspension) → 13.4 (upstream/shell compatibility: `IntersectionObserver`, AV1/modern codecs, HTTP/3, Service Workers) → 13.5 (WPT & real-site regression suite across Google, GitHub, Facebook, YouTube, Discord, Gmail).

- **Trade-offs & Open Risks**:
  - Switching Windows builds from `x86_64-pc-windows-gnu` to `x86_64-pc-windows-msvc` + LLVM/Clang increases toolchain setup and compile cost (`748` locked crates in `servo 0.9.0`).
  - Official Servo Windows zip ships `275.88 MB` (>130 MB FFmpeg/GStreamer DLLs + EOL OpenSSL 1.1.x); Phase 13 must trim optional media features or replace the GStreamer bundle cleanly.
  - Upstream `servo` LTS APIs still evolve between major versions, requiring disciplined upgrade checkpoints.
- **Revisit / Fallback Trigger**: If Phase 13.0 fails to build cleanly with MSVC+LLVM on Windows or fails to stay within `1.5×` Brave's 10-tab Private Commit (`<= 800 MB`) in single-shared-GPU mode, re-evaluate Option C (`Stylo` + `Taffy` + `html5ever` + selective crates) via a new ADR.

---

## ADR-0042: `helix-servo-shell` Isolation Layer & Shared `SoftwareRenderingContext` Strategy (Phase 13.1)

- **Date**: `2026-12-24`
- **Status**: Accepted
- **Full Decision Record**: [docs/PHASE-13.1/ADR-0042-SERVO-SHELL-INTEGRATION.md](docs/PHASE-13.1/ADR-0042-SERVO-SHELL-INTEGRATION.md) and [docs/PHASE-13.1/ARCHITECTURE.md](docs/PHASE-13.1/ARCHITECTURE.md).
- **Summary**: Isolates pinned `servo = "=0.9.0"` (`default-features = false`, `aws-lc-rs`, `bundled`, `js_jit`, `harfrust`, zero GStreamer/OpenSSL 1.1.x) behind optional Cargo feature `servo-engine` in new `#![forbid(unsafe_code)]` crate `crates/helix-servo-shell`. Uses **one** shared `Rc<SoftwareRenderingContext>` across all `WebView` tabs, composited cleanly beneath Helix's owned `chrome_ui` inside a single `winit 0.30` / `softbuffer` window (avoiding `HWND` swapchain collision and avoiding `surfman::declare_surfman!()` unsafe statics). Preserves all 19 existing Helix crates and `--engine legacy` during Phase 13.1; `G7` (Windows `AppContainer`) remains explicitly open for Phase 13.2.

---

## ADR-0043: Windows AppContainer Content-Process Isolation via `helix-sandbox` & Minimal Local Servo/IPC Patches (Phase 13.2)

- **Date**: `2026-12-24`
- **Status**: Accepted
- **Full Decision Record**: [docs/PHASE-13.2/ADR-0043-WINDOWS-APPCONTAINER.md](docs/PHASE-13.2/ADR-0043-WINDOWS-APPCONTAINER.md) and [docs/PHASE-13.2/SECURITY-ARCHITECTURE-AUDIT.md](docs/PHASE-13.2/SECURITY-ARCHITECTURE-AUDIT.md).
- **Summary**: Implements genuine Windows AppContainer content-process isolation (`CapabilityCount = 0`, `Low` integrity `0x1000`, `STARTUPINFOEXW` + `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES` + explicit `HANDLE_LIST` + `CREATE_SUSPENDED` → Job Object → `ResumeThread`) exclusively inside `crates/helix-sandbox` (`#![deny(unsafe_code)]`), keeping `#![forbid(unsafe_code)]` across `helix-servo-shell` and all 18 other crates. Uses two minimal, tracked local `[patch.crates-io]` patches in `crates/helix-servo-shell/patches/` (`servo-constellation-0.9.0` for `ContentProcessSpawner` hook; `ipc-channel-0.23.2` for exact-SID pipe DACLs, transferred receiver PID tracking, and `GetNamedPipeClientProcessId`-verified Broker-Pull handle transfer). Fail-closed: zero unsandboxed fallback in production multiprocess mode.
