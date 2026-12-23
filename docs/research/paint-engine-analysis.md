# Paint Engine Specification Audit & Analysis (Phase 6.0)

- **Access Date**: `2026-12-23`
- **Target Crate**: `crates/helix-paint`
- **Safety Policy**: `#![forbid(unsafe_code)]`, zero regex, zero embedded browser engines.

## 1. Official Specifications Reviewed

| Specification | URL | Key Sections Applied in Phase 6 |
| --- | --- | --- |
| CSS 2.2 Visual Formatting Model | https://www.w3.org/TR/CSS22/visuren.html | §9.9 Layered presentation, stacking contexts, `z-index` |
| CSS 2.2 Appendix E: Elaborate description of Stacking Contexts | https://www.w3.org/TR/CSS22/zindex.html | 7-phase deterministic paint order per stacking context |
| CSS Backgrounds and Borders Level 3 | https://www.w3.org/TR/css-backgrounds-3/ | §2.11.2 root canvas background propagation, §3–4 borders & mitered corners, §5.1 `border-radius` grammar, §5.5 overlapping corner curve reduction |
| CSS Color Level 4 | https://www.w3.org/TR/css-color-4/ | sRGBA straight-alpha representation and compositing semantics |
| CSS Overflow Level 3 | https://www.w3.org/TR/css-overflow-3/ | Padding-box clipping for `overflow: hidden | clip | auto | scroll` |
| CSS Positioned Layout Level 3 | https://www.w3.org/TR/css-position-3/ | Painting order for `position: relative | absolute | fixed` (`auto` vs integer `z-index`) |
| CSS Compositing and Blending Level 1 | https://www.w3.org/TR/compositing-1/ | §3.2 Porter-Duff `source-over` alpha compositing, group opacity isolation (`BeginLayer`/`EndLayer`) |
| CSS Transforms Level 1 | https://www.w3.org/TR/css-transforms-1/ | Architectural hooks (`Transform2D`, `PushTransform`/`PopTransform`, `TransformStack`) — CSS `transform` property parsing deferred |
| CSS Masking Level 1 | https://www.w3.org/TR/css-masking-1/ | Future extension hook noted in Display List architecture — not implemented in Phase 6 |

## 2. Audit of `helix-layout` Inputs (`BoxTree` & `FragmentTree`)

Phase 5 produces two immutable arena-backed trees with zero DOM mutation required by Paint:
- **Available on `Fragment`**: `box_id`, `dom_node`, `kind` (`Box`, `Line`, `Text { text, baseline }`, `Anonymous`), `geometry: BoxGeometry`, `clip_rect: Option<Rect>`, `scrollable_overflow: Rect`, `z_index: Option<i32>`, `background_color`, `color`, intrusive parent/child/sibling handles.
- **Available on `LayoutBox` (via `fragment.box_id`)**: full `ComputedStyle` (`border_width[4]`, `border_style[4]`, `border_color[4]`, `opacity`, `visibility`, `position`, `z_index`, `font_family`, `font_size`, `font_weight`, `overflow_x/y`, and Phase 6's new `border_radius`).
- **Coordinate System Contract**: Every `Fragment`'s `geometry.content_rect`, `padding_rect()`, `border_rect()`, and `clip_rect` are expressed in its **parent fragment's content-box coordinate space**. Accumulating `parent_abs_content_origin` during tree traversal avoids double-adding `child.geometry.content_rect.origin`.

### Gaps Identified & Addressed Additively in Phase 6.0
1. **`border-radius`**: Missing from `helix-css` & `helix-style`. Added via rare-data `Option<Box<[[ComputedLengthPercentage; 2]; 4]>>` (ADR-0017) with zero bloat to non-rounded elements.
2. **Font-Family Awareness on `TextMeasurer`**: `TextStyleKey` carried `font_size`/`font_weight`/`line_height`/`white_space`, not `font_family`. Added backwards-compatible default methods `font_metrics_with_family` and `measure_advance_with_family` on `helix_layout::TextMeasurer` (ADR-0018) so `ParleyTextShaper` measures and renders with identical fonts.
3. **Zero-DOM Coupling**: `helix-paint` reads only `(&BoxTree, &FragmentTree)` (or `&LayoutOutput`) — zero dependency on `helix-dom`, `helix-html`, or `helix-events` (ADR-0016).

## 3. Dependency Evaluation (Crates.io, `2026-12-23`)

| Crate | Version | License | MSRV | Role | Decision |
| --- | --- | --- | --- | --- | --- |
| `parley` | `0.14.0` | `Apache-2.0 OR MIT` | `1.96` | Rich text layout, font matching (`fontique`), shaping (`harfrust`/`skrifa`), BiDi/line breaking | **Adopted (isolated in `helix-paint::text`)** |
| `swash` | `0.2.11` | `Apache-2.0 OR MIT` | N/A | Pure-Rust glyph outline scaling & anti-aliased rasterization | **Adopted (isolated in `helix-paint::text`)** |
| `png` | `0.18.1` | `MIT OR Apache-2.0` | `1.73` | Pure-Rust PNG encoding/decoding (OSS-Fuzz tested) | **Adopted (isolated in `helix-paint::png_codec`)** |
| `tiny-skia` | `0.12.0` | `BSD-3-Clause` | — | 2D software path rasterizer | **Rejected** — Helix implements its own minimal, transparent, `#![forbid(unsafe_code)]` CPU rasterizer directly from CSS geometry specs (ADR-0019). |
| `cosmic-text` | `0.19.0` | `MIT` | — | Alternative text shaper | **Deferred** — `parley` was already selected in ADR-0014 for Linebender/web inline alignment. |

All three adopted crates are permissively licensed (`MIT OR Apache-2.0`), pure Rust, compatible with `rustc 1.100.1`, and encapsulated behind Helix-owned traits/adapters so they can be swapped without modifying callers.

## 4. Phase 6 Scope vs Deferred Features

### Implemented in Phase 6
- Immutable backend-agnostic `DisplayList` with deterministic `PaintCommand`s and debug formatter.
- `StackingContextTree` and 7-phase CSS 2.2 Appendix E painting order (`z-index`, `opacity < 1.0`, root canvas background propagation, `visibility: hidden` + visible descendant override).
- Rectangular and rounded-rectangle nested clip stack with intersection and clip-bounds culling.
- `Transform2D` (translate + scale) stack and coordinate conversion pipeline.
- Solid backgrounds, alpha compositing (Porter-Duff `source-over`), group opacity offscreen layers (`BeginLayer`/`EndLayer`).
- 4-side mitered borders (`solid`, `dashed`, `dotted`, `double`, `groove`, `ridge`, `inset`, `outset`, `none`/`hidden`) and `border-radius` (circular & elliptical, CSS §5.5 scaling).
- Pure-Rust CPU `SoftwareRasterizer` with overflow-checked `PixelBuffer`, NaN/Inf/huge-coord safety, and all 10 `PaintLimits`.
- `ParleyTextShaper` (`parley 0.14` + `swash 0.2`) unified with `helix_layout::TextMeasurer`, plus deterministic `FixedMetricsBitmapShaper` fallback.
- Headless PNG export (`png 0.18`), `helix render` & `helix inspect-paint` CLI, independent analytical pixel-diff oracle, WPT fixtures, fuzzing, and release benchmarks.

### Deferred Beyond Phase 6
- GPU acceleration & compositor (`wgpu`, Phase 7 `helix-gpu`).
- CSS `background-image`, gradients (`linear-gradient`/`radial-gradient`), `box-shadow`, `outline`, `filter`, `mix-blend-mode`, CSS `mask`/`clip-path`.
- CSS `transform` property parsing & full 3×3 / 4×4 matrix rendering (only `Transform2D` translate/scale infrastructure exists).
- Full Unicode BiDi inline layout reordering inside `helix-layout` IFC (Parley supports BiDi internally per run, but Helix's line breaker does not yet emit BiDi-reordered runs).
- Webfont (`@font-face`) loading, `text-decoration`, `letter-spacing`, `word-spacing`, color emoji (COLR/CBDT bitmaps), and subpixel LCD text AA.
- Floats painting bucket (present in `StackingContext`, empty until float layout lands).
- Replaced elements (`<img>`, `<canvas>`, `<video>`, `<svg>`), form controls, interactive window display (`winit` + `softbuffer`).
