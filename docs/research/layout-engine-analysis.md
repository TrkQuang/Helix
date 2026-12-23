# Layout Engine — Research & Architecture Analysis

- **Date**: `2026-12-23`
- **Phase**: Phase 5 (`crates/helix-layout`)
- **Scope**: Specification audit, reference engine study, text-shaping crate evaluation (`cosmic-text` vs `parley`), 12-subsystem layout architecture, memory design, trade-offs, and deferred scope.

## 1. Authoritative Specifications Audited

| Specification | Official URL | Version / Track | Access Date | Scope in Phase 5 |
|---------------|--------------|-----------------|-------------|------------------|
| CSS 2.2 Visual Formatting Model | https://www.w3.org/TR/CSS22/visuren.html | W3C WD | 2026-12-23 | Normal flow, containing blocks (§10.1), anonymous block boxes (§9.2.1.1), BFC/IFC establishment, positioning |
| CSS 2.2 Box Model | https://www.w3.org/TR/CSS22/box.html | W3C WD | 2026-12-23 | Content/padding/border/margin boxes, vertical margin collapsing (§8.3.1), self-collapsing blocks |
| CSS Display Module Level 3 | https://www.w3.org/TR/css-display-3/ | W3C CR | 2026-12-23 | `display: none`, outer/inner display types, blockification, formatting context generation |
| CSS Box Sizing Module Level 3 | https://www.w3.org/TR/css-sizing-3/ | W3C WD | 2026-12-23 | `content-box`/`border-box`, `min-content`/`max-content` intrinsic sizing, indefinite percentages |
| CSS Flexible Box Layout Level 1 | https://www.w3.org/TR/css-flexbox-1/ | W3C CR | 2026-12-23 | Flex axes, `order`, `flex-basis`, `min-width: auto` (§4.5), line wrapping (§9.3), Resolving Flexible Lengths (§9.7), cross sizing (§9.4), `justify-content`/`align-*`, `gap`, auto margins |
| CSS Inline Layout Module Level 3 | https://www.w3.org/TR/css-inline-3/ | W3C WD | 2026-12-23 | Line boxes, baseline metrics, `vertical-align` foundation |
| CSS Text Module Level 3 | https://www.w3.org/TR/css-text-3/ | W3C CR | 2026-12-23 | Whitespace collapsing (§4.1), forced breaks, soft wrap opportunities, `text-align` |
| CSS Overflow Module Level 3 | https://www.w3.org/TR/css-overflow-3/ | W3C WD | 2026-12-23 | `overflow: hidden`/`clip`/`scroll`/`auto` clip rects, scrollable overflow area geometry |
| CSS Positioned Layout Level 3 | https://www.w3.org/TR/css-position-3/ | W3C WD | 2026-12-23 | `static`/`relative`/`absolute`/`fixed`, inset constraints, containing block resolution |
| CSS Fragmentation Module Level 3 | https://www.w3.org/TR/css-break-3/ | W3C CR | 2026-12-23 | Multi-fragment representation for split inline boxes across line boxes |

## 2. Reference Engine Architectural Patterns

> **Scope honesty note**: Based on public architectural documentation and design literature for Servo Layout 2020 and Ladybird LibWeb, **not** a full line-by-line source audit. No source code is copied into Helix.

### Servo Layout 2020
- **Pipeline**: `Style Tree → Box Tree → Fragment Tree → Display List`.
- **Key patterns adopted conceptually**:
  - Strict separation between abstract **Box Tree** (models CSS formatting contexts, skips `display: none`, creates anonymous boxes) and concrete **Fragment Tree** (stores resolved geometry and natively supports one box splitting into multiple fragments across wrapped lines).
  - Immutable Fragment Tree snapshot designed to feed Paint directly without touching DOM or layout scratch state.

### Ladybird LibWeb
- **Pipeline**: `DOM / Style Tree → Layout::Node → Paintable`.
- **Key patterns adopted conceptually**:
  - Only layout objects that produce visual geometry emit paint-ready output nodes with finalized rectangles, clip rects, and overflow bounds.

## 3. Text Shaping & Measurement Evaluation: `cosmic-text` vs `parley`

| Criterion | `cosmic-text` | `parley` (Linebender) |
|-----------|---------------|-----------------------|
| **License** | `MIT OR Apache-2.0` | `MIT OR Apache-2.0` |
| **Font discovery & fallback** | `fontdb` | `fontique` |
| **Shaping engine** | `harfrust` (pure-Rust HarfBuzz port) | `harfrust` (pure-Rust HarfBuzz port) |
| **Font parsing** | `ttf-parser` | `skrifa` |
| **Internationalization** | `unicode-bidi` + internal helpers | `ICU4X` (strong Unicode/script conformance) |
| **Primary design target** | Multi-line editors, terminals, `glyphon` | Rich text, inline boxes, web-engine paragraphs (used with Taffy in Blitz) |
| **Compile & RAM cost** | Moderate–heavy | Heavy (`ICU4X` + `skrifa` + `harfrust`) |

### Decision (ADR-0014)
- **Phase 5 (`helix-layout`)**: Keep **zero third-party runtime dependencies** so builds remain fast and deterministic within the 7.63 GB RAM Windows host. Define a clean, pluggable **`TextMeasurer` trait** (`font_metrics`, `measure_advance`, `char_advance`) paired with a deterministic headless `FixedMetricsTextMeasurer` for reproducible tests, benchmarks, and WPT-style geometry verification.
- **Honesty**: Phase 5 does **not** claim full Unicode complex-script shaping, BiDi reordering, kerning, or font fallback.
- **Phase 6 (`helix-paint`)**: Adopt **`parley`** behind `TextMeasurer` (due to superior web-style inline-box/rich-text builder ergonomics and `ICU4X` alignment) when real glyph rasterization lands.

## 4. Phase 5 Architecture (12 Subsystems)

```text
helix-dom::Document + helix-style::ComputedStyleMap
                        │
                        ▼
               1. BoxTree Builder
    (skips display:none, anonymous block/flex boxes,
     formatting context classification, out-of-flow detection)
                        │
                        ▼
        2. Arena<LayoutBox> (intrusive sibling links)
                        │
          ┌─────────────┴─────────────┐
          ▼                           ▼
   3. Intrinsic Sizing         4. Formatting Contexts
   (min/max-content +          ├── Block (BFC + margin collapse +
    bounded cache)             │   anonymous blocks + float hook)
                               ├── Inline (IFC + whitespace +
                               │   TextMeasurer + line boxes +
                               │   split inline fragments)
                               └── Flex (Flexbox Level 1 §9:
                                   axes, order, flex-basis,
                                   min-width:auto, wrap, §9.7
                                   freeze loop, align/justify, gap)
                        │
                        ▼
          5. Positioning & Overflow
    (static, relative, absolute, fixed,
     clip_rect, scrollable_overflow)
                        │
                        ▼
         6. Arena<Fragment> (FragmentTree)
    (multi-fragment support, immutable Paint contract)
                        │
                        ▼
       7. Incremental Layout Foundation
    (DirtyFlags, LayoutInvalidator, subtree reuse)
```

### Memory & Safety Design
- **Rare-data boxing in `helix-style::ResetStyle`**: `flex: Option<Box<FlexStyle>>` and `insets: Option<Box<[ComputedLengthPercentageAuto; 4]>>` keep ordinary non-flex, non-positioned elements lightweight with zero heap allocations.
- **Intrusive doubly-linked arena links** on both `LayoutBox` and `Fragment` (matching `helix-dom`) — zero per-node child `Vec` heap allocations.
- **`Rc<InheritedStyle>` sharing** preserved untouched from `ComputedStyle`.
- **Bounded resource limits** (`LayoutLimits`): `max_layout_nodes`, `max_fragments`, `max_layout_depth`, `max_layout_passes`, `max_line_boxes`, `max_text_runs`, `max_intrinsic_iterations`, `max_temporary_bytes`.
- **No `unsafe`**: `#![forbid(unsafe_code)]` across the entire crate; exact `GlobalAlloc` hook counting is intentionally omitted rather than violating the workspace safety policy.

## 5. Deferred / Unsupported Features in Phase 5

- Real font file loading, glyph shaping, BiDi, ligatures, hyphenation, and Arabic/Indic complex scripts (deferred to Phase 6 `parley`).
- Full CSS Float placement and `clear` wrapping (structural `BfcFloatExclusion` hook included only).
- CSS Grid, CSS Table formatting algorithms, multi-column, and pagination fragmentation.
- `position: sticky` scroll-dependent clamping and interactive scrollbars/scrolling (geometry `clip_rect` and `scrollable_overflow` only).
- Writing modes (`vertical-rl`, `direction: rtl`) and `aspect-ratio` / replaced elements (`<img>`, `<canvas>`, `<video>`).
- Full browser-JS/pixel-reftest WPT execution (requires Phases 6–9).
