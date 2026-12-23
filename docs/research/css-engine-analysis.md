# CSS Engine & Style Computation — Research & Architecture Analysis

- **Date**: 2026-12-23
- **Phase**: Phase 4 (`helix-css` & `helix-style`)
- **Scope**: Specification audit, architectural evaluation, data representations, security/resource limits, and test strategy.

## 1. Authoritative Specifications Audited

| Specification | Official URL | Version / Track | Access Date | Scope in Phase 4 |
|---------------|--------------|-----------------|-------------|------------------|
| CSS Syntax Module Level 3 | https://www.w3.org/TR/css-syntax-3/ | W3C CRD / Living | 2026-12-23 | Preprocessing, tokenizer (§4.3), escapes (§4.3.7), component values, qualified rules, at-rules, declarations (§5.3–5.4), error recovery |
| CSS Cascading and Inheritance Level 5 | https://www.w3.org/TR/css-cascade-5/ | W3C CR | 2026-12-23 | Origin & importance sorting (§6.1), `@layer` normal vs reversed `!important` ordering, inline style precedence, `initial`/`inherit`/`unset`/`revert`/`revert-layer`, shorthand/longhand reset |
| Selectors Level 4 | https://www.w3.org/TR/selectors-4/ | W3C WD | 2026-12-23 | Universal/type/ID/class/attribute selectors (`=`, `~=`, `|=`, `^=`, `$=`, `*=`, `i`/`s`), combinators, `:root`, `:empty`, `:first-child`, `:last-child`, `:only-child`, `:nth-child(An+B [of S])`, `:nth-of-type`, `:not()`, `:is()`, `:where()`, `:has()`, forgiving selector lists, specificity |
| CSS Values and Units Level 4 | https://www.w3.org/TR/css-values-4/ | W3C CR | 2026-12-23 | Length units (`px`, `em`, `rem`, `pt`, `cm`, `mm`, `in`, `vw`, `vh`, `vmin`, `vmax`), percentages, URLs, numeric parsing |
| CSS Color Module Level 4 | https://www.w3.org/TR/css-color-4/ | W3C CR | 2026-12-23 | 3/4/6/8-digit hex, 148 named colors, `transparent`, `currentcolor`, legacy comma and modern space+slash `rgb()`/`rgba()`/`hsl()`/`hsla()` |
| CSS Custom Properties Level 1 | https://www.w3.org/TR/css-variables-1/ | W3C CR | 2026-12-23 | `--*` declarations, `var()` fallback substitution, inheritance, DFS cycle detection, guaranteed-invalid, invalid at computed-value time (IACVT) |
| CSS Style Attributes | https://www.w3.org/TR/css-style-attr/ | W3C Rec | 2026-12-23 | Inline `style=""` declaration-list parsing and origin/inline precedence |
| WHATWG DOM Standard | https://dom.spec.whatwg.org/ | Living Standard | 2026-12-23 | Live DOM tree access, namespaces, attributes, element traversal without DOM cloning |
| Web Platform Tests (WPT) | https://github.com/web-platform-tests/wpt | Official Test Suite | 2026-12-23 | Conformance fixtures across `css/css-syntax`, `css/selectors`, `css/css-cascade`, `css/css-variables`, `css/css-values` |

## 2. Reference Engine Architectural Patterns

> **Scope honesty note**: The summaries below are based on public architecture documentation and design literature for Servo/Stylo and Ladybird, **not** a line-by-line source code audit. No source code from either engine is copied into Helix.

### Servo Stylo
- **Key patterns studied**:
  - Right-to-left selector matching against DOM elements.
  - Rule hash indexing keyed by the rightmost compound selector's ID, class, or tag name to avoid testing every stylesheet rule against every element.
  - Counting ancestor Bloom filter enabling O(1) rejection of descendant selectors whose ancestor identifiers do not appear along the current element's ancestor chain.
  - Partitioning computed style into grouped **inherited** and **reset (non-inherited)** structs so elements that do not alter inherited properties share the parent's immutable struct via reference counting (`Arc`/`Rc`).
  - Selector invalidation hints mapping attribute/class/ID/state changes to affected rules for incremental restyle.

### Ladybird CSS
- **Key patterns studied**:
  - Clean separation between syntax parsing/CSS value AST and DOM-coupled style computation (`StyleComputer`).
  - Independent specification-driven implementation validated directly against WPT suites rather than wrapping another browser engine.
  - Token-preserving representation for custom properties so `var()` substitution happens on structured tokens rather than fragile string concatenation.

## 3. Proposed Helix Phase 4 Architecture

### Acyclic Crate Split
```text
helix-core (L0, pure std)
   ↑
   ├── helix-events (L1, pure std)
   ├── helix-css    (L1, helix-core only — ZERO DOM dependency)
   └── helix-html   (L2, helix-core)
          ↑
       helix-dom    (L3, helix-core, helix-events, helix-html)
          ↑
       helix-style  (L4, helix-core, helix-css, helix-dom, helix-html)
          ↑
       helix-browser (CLI shell)
```

### `crates/helix-css`
DOM-independent CSS representation and parsing:
1. `limits.rs` — `CssLimits` enforcing all 8 defensive ceilings (`max_stylesheet_bytes`, `max_tokens`, `max_rules`, `max_declarations`, `max_selector_depth`, `max_function_depth`, `max_nesting_depth`, `max_diagnostics`).
2. `tokenizer/` — Pull-based CSS Syntax Level 3 tokenizer (zero regex, source spans/positions, bounded diagnostics, strict escape decoding and null/surrogate replacement).
3. `parser/` — Component values, simple blocks, functions, declaration lists (with `!important`, custom properties `--*`, inline `style=""` entry point), qualified rules, preserved at-rules (`@media`, `@supports`, `@font-face`, `@import`, `@keyframes`, `@layer`, `@container`, `@namespace`, `@charset`, and unknown at-rules), and error recovery.
4. `selectors/` — Selectors Level 4 AST, strict and forgiving selector-list parsers, `An+B` microsyntax (including optional `of S`), exact specificity calculation (`:where()` = 0, `:is()`/`:not()`/`:has()` = max argument specificity, `:nth-child(An+B of S)` = `(0,1,0)` + max `S`).
5. `values/` — `Length`, `LengthPercentage`, `LengthPercentageAuto`, CSS Color Level 4 (`CssColor` with 148 static named colors via binary search, hex, `rgb`/`rgba`, `hsl`/`hsla`, `transparent`, `currentcolor`), `CssUrl`, `CssWideKeyword`.
6. `properties/` — Typed `PropertyId` enum covering all 23 foundational properties expanded to longhands, `ShorthandId` expansion, `PropertyRegistry` metadata (`inherited`, initial value, parser), and strict rejection of invalid value syntax.

### `crates/helix-style`
DOM-coupled style resolution:
1. `matching/` — `ElementStateProvider` trait (no faked interactive states), counting `AncestorBloomFilter` (fixed stack-inline array, zero heap allocations during walk), right-to-left selector matcher respecting HTML vs SVG/MathML namespaces, rightmost-key `RuleIndex` (ID/class/tag/universal buckets), and `InvalidationSet` groundwork.
2. `cascade/` — CSS Cascade Level 5 sorting (`UaNormal < UserNormal < AuthorNormal < AuthorImportant < UserImportant < UaImportant`, element-attached inline styles, `@layer` registration with normal ascending vs `!important` descending order and layered `!important` overriding unlayered `!important` per Cascade 5, specificity, source order). Retains candidate lists per `PropertyId` so `revert` and `revert-layer` genuinely roll back origins/layers.
3. `variables/` — Token-level custom properties (`--*`), cascade integration, DFS cycle detection marking cycle participants guaranteed-invalid, nested `var(--a, fallback)` expansion with depth and expanded-token caps, and exact IACVT (`unset` without rolling back to earlier rules).
4. `computed/` & `inheritance/` — `InheritedStyle` wrapped in `Rc` (shared with parent when unchanged) + `ResetStyle` (non-inherited properties), `font-size` resolved first for `em`/`rem`, `color` resolved before `currentColor` consumers, and a minimal standards-oriented HTML UA stylesheet (`ua.rs`).
5. `resolver.rs` — `StyleResolver` reading connected HTML `<style>` elements (ignoring inert `<template>.content`), author/user/UA stylesheets, and inline `style=""` attributes directly from `helix_dom::Document` without cloning the DOM. Returns `ComputedStyleMap` tagged with `DocumentId` to prevent cross-document `NodeId` confusion.

## 4. Dependency Evaluation

| Candidate | License | Decision | Rationale |
|-----------|---------|----------|-----------|
| `cssparser` | `MPL-2.0` | **Rejected** | Copyleft-file license + Helix independence mandate (ADR-0004). |
| `selectors` | `MPL-2.0` | **Rejected** | Tightly coupled to Servo/Stylo trait surface and MPL-2.0. |
| `lightningcss` | `MPL-2.0` | **Rejected** | Heavy build/deps + MPL-2.0; designed as bundler/minifier rather than engine runtime. |
| `phf` | `MIT` | **Not needed** | Static sorted slice + `binary_search_by` achieves O(log 148) named-color lookup with zero macro/proc-macro compile overhead. |
| Pure `std` + `helix-core` | `MIT OR Apache-2.0` | **Selected** | Zero external runtime deps, fast builds within 7.63 GB RAM, full control over resource limits, diagnostics, and `#![forbid(unsafe_code)]`. |

## 5. Key Trade-Offs

- **Zero external deps vs development speed**: Implementing CSS Syntax 3, Selectors 4, Cascade 5, Color 4, and Variables 1 directly takes more code and requires thorough conformance testing, but guarantees full architectural ownership and clean integration with `helix-core`.
- **Single-threaded `Rc` vs `Arc`**: `helix-style` currently runs single-threaded per document, so `Rc<InheritedStyle>` avoids atomic refcount overhead while preserving the option to move to `Arc` if parallel styling is introduced later.
- **Preserved raw at-rules vs full evaluation**: Phase 4 preserves `@media`, `@supports`, `@font-face`, `@import`, `@keyframes`, `@container`, `@namespace`, `@charset`, and unknown at-rules in the AST without falsely claiming to evaluate layout/viewport/font-loading semantics that depend on Phases 5–10.
- **Exact allocation counting deferred**: Under `#![forbid(unsafe_code)]`, a custom `GlobalAlloc` cannot be registered. Benchmarks measure real throughput, latency, `ns/op`, DOM nodes, candidate counts, Bloom rejections, `Rc` share ratio, and exact `std::mem::size_of` struct footprints.

## 6. Deferred / Unsupported Features in Phase 4

- Media query evaluation (`@media`) and feature queries (`@supports`), container queries (`@container`) — parsed and preserved, not conditionally evaluated.
- `@import` network fetching (depends on Phase 10 `helix-fetch`).
- `@font-face` loading and metrics (depends on Phase 5–6 text subsystem).
- `@keyframes` animation interpolation and CSS Transitions.
- CSS Nesting rule desugaring, Shadow DOM (`::part`, `:host`, `::slotted`), pseudo-elements (`::before`, `::after`) layout generation.
- Full CSS Color 4 wide-gamut spaces (`oklch()`, `oklab()`, `lab()`, `lch()`, `color-mix()`, `color()`).
- CSS math functions (`calc()`, `min()`, `max()`, `clamp()`).
- CSS Grid / Flexbox properties (Phase 5 `helix-layout`).
- Full browser-JS/CSSOM WPT test harness (`getComputedStyle` requires layout & JS).

## 7. Technical Risks & Mitigations

1. **Pathological CSS DoS (nested blocks/functions, billion-laughs `var()`, deep selector lists)**: Mitigated by all 8 `CssLimits` plus `max_var_depth`, `max_expanded_tokens`, and iterative/depth-bounded DOM walk.
2. **Cascade 5 `!important` + `@layer` inversion bugs**: Mitigated by explicit `CascadePriority` `Ord` tests and verification against WPT `css/css-cascade/` fixtures.
3. **Cross-document `NodeId` confusion**: Mitigated by storing `DocumentId` in `ComputedStyleMap` and validating `doc.id() == self.document_id` on `get()`.
4. **Build memory pressure (7.63 GB RAM host)**: Mitigated by zero external dependencies, small modular files, and `[build] jobs = 2`.
