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
