# Layout Engine Implementation (`helix-layout`)

## Overview

`crates/helix-layout` is Helix Engine's independent, `#![forbid(unsafe_code)]`, zero-third-party-runtime-dependency CSS Layout Engine implemented in Phase 5. It transforms a `helix_dom::Document` and `helix_style::ComputedStyleMap` into a geometric, Paint-ready `FragmentTree` via a decoupled `BoxTree`.

## Module Structure

```text
crates/helix-layout/src/
├── lib.rs                      # Crate root & public API surface
├── limits.rs                   # LayoutLimits (8 defensive ceilings) & LayoutStats
├── geometry.rs                 # BoxGeometry (content/padding/border/margin) & ContainingBlock
├── invalidation.rs             # DirtyFlags & LayoutInvalidator (ancestor propagation)
├── engine.rs                   # LayoutEngine, LayoutOutput, in-place relayout_incremental, formatters
├── box_tree/
│   ├── node.rs                 # BoxId, BoxKind, FormattingContextKind, LayoutBox
│   └── builder.rs              # Iterative BoxTree::build (display:none, anon blocks, flex blockification)
├── fragment_tree/
│   ├── fragment.rs             # FragmentId, FragmentKind, Fragment (color, bg, z_index, clip, overflow)
│   └── mod.rs                  # Intrusive Arena<Fragment> tree & multi-fragment queries
├── sizing/
│   └── intrinsic.rs            # IntrinsicSizes (min-content/max-content) & bounded IntrinsicCache
├── text/
│   ├── metrics.rs              # FontMetrics, TextStyleKey, TextMeasurer trait, FixedMetricsTextMeasurer
│   └── whitespace.rs           # CSS Text 3 whitespace collapsing & segmentation
└── layout/
    ├── box_model.rs            # CSS 2.2 §10 horizontal solver, borders/padding, box-sizing, min/max
    ├── margin_collapse.rs      # CSS 2.2 §8.3.1 CollapsibleMargin & BfcFloatExclusion hook
    ├── bfc.rs                  # Block Formatting Context solver (incl. stretched flex height §9.8)
    ├── ifc.rs                  # Inline Formatting Context (line boxes, wrapping, split inline fragments)
    ├── flex.rs                 # CSS Flexbox Level 1 §9 (order, wrap, §9.7 freeze loop, align/justify/gap)
    └── positioned.rs           # static/relative/absolute/fixed, containing block, z-index, clip & overflow
```

## Core Architectural Decisions

1. **Separated `BoxTree` and `FragmentTree`**: `BoxTree` never clones or mutates DOM nodes; `display: none` subtrees are excluded, mixed block+inline siblings are wrapped in anonymous block boxes (CSS 2.2 §9.2.1.1), and flex children are blockified (CSS Flexbox 1 §4). `FragmentTree` allows a single `BoxId` to own multiple `FragmentId`s (e.g., an inline `<span>` wrapped across line boxes).
2. **Intrusive Generational Arenas**: Both trees reuse `helix_core::Arena<T>` with `first_child`/`last_child`/`prev_sibling`/`next_sibling` links — zero per-node child `Vec` allocations and zero `Rc<RefCell<...>>` cycles.
3. **Anonymous Style Isolation for `TextRun`**: Text runs receive `anonymous_style_from(parent)` (sharing `Rc<InheritedStyle>`, resetting box properties) so parent `height`, `padding`, `border`, and `margin` never leak onto text runs. Collapsible inter-block whitespace nodes are skipped per CSS 2.2 §9.2.2.1.
4. **Definite Stretched Cross Size (Flexbox §9.8)**: Single-line row flex containers with a definite cross size propagate the stretched content height as definite into stretched items via `layout_box_with_height`.
5. **Pluggable `TextMeasurer` Contract**: Phase 5 ships deterministic `FixedMetricsTextMeasurer` (`advance_ratio = 0.6`, space `0.5×`, tab `2.0×`, ascent `0.8×`, descent `0.2×`, `normal` line-height `1.2×`). `parley` is evaluated in [`docs/research/layout-engine-analysis.md`](../research/layout-engine-analysis.md) as the Phase 6 real shaping backend.
6. **In-Place Incremental Relayout**: Because `Arena<LayoutBox>` is intentionally non-`Clone`, `LayoutEngine::relayout_incremental(&mut self, prev: &mut LayoutOutput, ...)` updates `prev` in place with zero `BoxTree` cloning. When the viewport matches and root is clean, the entire `FragmentTree` is reused (`nodes_recalculated = 0`).

## Phase 6 Paint Contract

`LayoutOutput::fragment_tree` exposes immutable read-only access to every `Fragment`:
- `geometry: BoxGeometry` (`content_rect`, `padding`, `border`, `margin`, `padding_rect()`, `border_rect()`, `margin_rect()`).
- `kind: FragmentKind` (`Box`, `Line`, `Text { text, baseline }`, `Anonymous`).
- `color: Color`, `background_color: Color`, `z_index: Option<i32>`.
- `clip_rect: Option<Rect>` (populated for `overflow: hidden | clip | auto | scroll`).
- `scrollable_overflow: Rect` (descendant overflow union bounds).

## Defensive Resource Limits (`LayoutLimits`)

All 8 ceilings return `Err(HelixError::LimitExceeded { resource, actual, limit })`:
- `max_layout_nodes` (default `500_000`)
- `max_fragments` (default `1_000_000`)
- `max_layout_depth` (default `256`)
- `max_layout_passes` (default `16`)
- `max_line_boxes` (default `100_000`)
- `max_text_runs` (default `500_000`)
- `max_intrinsic_iterations` (default `100_000`)
- `max_temporary_bytes` (default `32 MiB`)

## Memory Footprints (Release, 64-bit)

- `size_of::<LayoutBox>()` = `312 B`
- `size_of::<Fragment>()` = `232 B`
- `size_of::<BoxGeometry>()` = `64 B`
- `size_of::<IntrinsicSizes>()` = `8 B`

## Unsupported / Deferred Features

- Real OpenType shaping, kerning, ligatures, font fallback, and Unicode BiDi (planned for Phase 6 with `parley`).
- CSS Grid Levels 1–2, CSS Table layout, CSS Multi-column layout.
- CSS Floats placement and clearance (architectural hook `BfcFloatExclusion` only).
- Block-inside-inline (`{ib}`) splitting.
- `position: sticky`, stacking context compositing order, and interactive scrollbars.
- Sub-root partial fragment splicing during dirty incremental relayout (currently tracks dirty flags/ancestor propagation and avoids `BoxTree` rebuild; full clean-tree reuse is active).
- XHTML `<![CDATA[` stylesheet extraction, `::before`/`::after` pseudo-elements, `min-content`/`max-content` CSS sizing keywords, `ch` units, `margin-inline` logical properties, `box-shadow`.
