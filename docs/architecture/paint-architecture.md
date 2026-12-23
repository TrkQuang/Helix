# Helix Paint Pipeline Architecture (`helix-paint`)

## 1. End-to-End Pipeline

```mermaid
flowchart LR
    Html["HTML"] --> Dom["helix-dom<br/>(Document)"]
    Css["CSS"] --> Style["helix-css + helix-style<br/>(ComputedStyleMap)"]
    Dom --> Style
    Dom --> Layout["helix-layout<br/>(BoxTree + FragmentTree)"]
    Style --> Layout
    Layout -->|"(&BoxTree, &FragmentTree)"| SC["StackingContextTree<br/>(CSS 2.2 Appendix E)"]
    SC --> DL["DisplayList<br/>(Immutable, Backend-Agnostic)"]
    DL --> Rast["SoftwareRasterizer<br/>(CPU RGBA PixelBuffer)"]
    DL -.->|"Phase 7"| Gpu["helix-gpu<br/>(wgpu Compositor)"]
    Rast --> Png["png_codec (png 0.18)<br/>(Headless PNG Bytes)"]
```

`helix-paint` has **zero dependency on `helix-dom`, `helix-html`, or `helix-events`**. All style, text, geometry, clipping, and stacking inputs come strictly from `(&BoxTree, &FragmentTree)`.

## 2. Stacking Context vs Stacking Order vs Paint Order vs Compositing Layer

| Concept | Definition in Helix |
| --- | --- |
| **Stacking Context** | Isolated tree node created by: root element, positioned element (`position != Static`) with explicit integer `z-index`, flex item with explicit integer `z-index`, or any element with `opacity < 1.0`. |
| **Stacking Order** | Relative ordering of sibling stacking contexts by `(z_index, tree_order)` — never raw DOM order alone. |
| **Paint Order** | Deterministic 7-phase CSS 2.2 Appendix E command emission order inside a single stacking context (background/border -> negative `z-index` children -> in-flow blocks -> floats bucket -> in-flow inlines -> `z-index: auto` positioned -> `z-index >= 0` children). |
| **Compositing Layer** | Offscreen RGBA surface allocated by `BeginLayer`/`EndLayer` (currently emitted when `opacity < 1.0`), composited back to parent surface via Porter-Duff `source-over` scaled by group opacity. |

## 3. Coordinate Space Contract

- Every `Fragment` stores `geometry` (`content_rect`, `padding`, `border`, `margin`) and `clip_rect` relative to its **parent fragment's content-box origin**.
- During `DisplayList` construction, `parent_origin` accumulates via `child_origin = parent_origin + child.geometry.content_rect.origin`.
- Any rectangle inside `child` (e.g., `child.geometry.border_rect()`, `child.geometry.padding_rect()`, `child.clip_rect`) is converted to absolute canvas coordinates by offsetting by **`parent_origin`** (NOT `child_origin`).
- `DisplayList` stores commands in **canvas CSS pixel coordinates** (or transform-local coordinates inside `PushTransform`/`PopTransform`).

## 4. Ownership, Lifetimes & Backend Independence

- `DisplayList` owns all `DisplayItem`s and `PaintCommand`s (`String` text runs, `Vec<String>` font families, `Rect`, `Color`, `BorderSpec`, `ClipRegion`, `Transform2D`). It borrows nothing from `BoxTree`, `FragmentTree`, or `Document` and is completely immutable once constructed.
- `SoftwareRasterizer` consumes `&DisplayList` and produces a standalone RGBA `PixelBuffer` + `PaintStats`.
- Phase 7 (`helix-gpu`) will consume the exact same `&DisplayList` without modifying `helix-layout` or `helix-paint`'s display list builder.

## 5. Defensive Limits (`PaintLimits`)

All 10 ceilings return `Err(HelixError::LimitExceeded { resource, actual, limit })`:
- `max_display_items` (default `500_000`)
- `max_stacking_depth` (default `128`)
- `max_clip_depth` (default `64`)
- `max_transform_depth` (default `64`)
- `max_image_width` (default `8_192`)
- `max_image_height` (default `8_192`)
- `max_pixels` (default `16_777_216`)
- `max_pixel_buffer_bytes` (default `64 MiB`)
- `max_temporary_bytes` (default `32 MiB`)
- `max_raster_ops` (default `100_000_000`)

## 6. Future Extension Hooks

- **Transforms**: `Transform2D` supports translation + scale; full affine/3D matrices (`CSS Transforms 1/2`) can extend `PaintCommand::PushTransform`.
- **Masking / Clip Paths**: `ClipRegion` is an extensible struct ready for future path/mask variants (`CSS Masking 1`).
- **Blend Modes**: `BeginLayer` can gain a `BlendMode` field for `CSS Compositing & Blending 1`.
