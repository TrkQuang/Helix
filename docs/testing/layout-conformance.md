# Layout Engine Conformance Report (Phase 5)

> **Disclaimer**: Helix Engine **does NOT claim full CSS Layout conformance**. This report documents exact results against a vendored subset of 24 unmodified upstream WPT fixtures (plus Helix's internal unit, integration, fuzz, and resource-limit suites).

## Fixture Provenance

- **Repository**: `https://github.com/web-platform-tests/wpt`
- **Commit SHA**: `7ac20d36f2ea5ee9eecc9c6d3f8232bf57b4d191`
- **License**: W3C 3-Clause BSD License
- **Access Date**: `2026-12-23`
- **Local Path**: `tests/fixtures/wpt-layout/` (see [`SOURCE.md`](../../tests/fixtures/wpt-layout/SOURCE.md))
- **Modification Policy**: Zero edits to any upstream fixture file.

## Summary Counts (24 Vendored WPT Fixtures)

| Classification | Count | Meaning |
| --- | ---: | --- |
| **Pass (Direct Geometry / Crash Assertion)** | **6** | Verified by automated Rust assertions in `crates/helix-layout/tests/wpt_layout_conformance.rs` (3 geometry + 3 crash stability tests). |
| **Fail** | **0** | No unexpected failures among supported assertions. |
| **Skip (Unimplemented Feature)** | **12** | Require subsystems deferred past Phase 5 (XHTML `<![CDATA[` parsing, CSS floats, BiDi inline box splitting, block-inside-inline `{ib}` split, `::before`/`::after`, `margin-inline`, `min-width: min-content` keyword, `ch` units, `box-shadow`). |
| **Skip (Requires Browser Integration)** | **6** | Require JS `testharness.js` / `checkLayout` / pixel reftest comparison / Ahem webfont loading / replaced form controls. |
| **All-24 Stability Gate (Parse + Style + Layout)** | **24 / 24** | Zero panics, zero infinite loops, finite coordinates across every fixture. |

## Per-Fixture Classification

### `css/CSS2/box/` (3)
| Fixture | Classification | Notes |
| --- | --- | --- |
| `ltr-basic.xht` | Skip (Unimplemented) | XHTML `<![CDATA[` `<style>` block & BiDi box model; stability PASS. |
| `negative-margin-inline-001.html` | Skip (Unimplemented) | Uses `margin-inline` logical property & `ch` unit; stability PASS. |
| `negative-margin-end-inline-block-no-wrap.html` | Skip (Requires Browser Integration) | Visual reftest requiring monospace font metrics & pixel comparison; stability PASS. |

### `css/CSS2/visuren/` (4)
| Fixture | Classification | Notes |
| --- | --- | --- |
| `emptyspan-1.html` | Skip (Unimplemented) | Block-inside-inline splitting (`{ib}` split); stability PASS. |
| `percent-height-1.html` | Skip (Unimplemented) | Block-inside-inline percentage height resolution; stability PASS. |
| `position-absolute-008a.xht` | Skip (Unimplemented) | XHTML `<![CDATA[` + `float: right` -> `none` interaction; stability PASS. |
| `position-absolute-percentage-inherit-001.xht` | Skip (Unimplemented) | XHTML `<![CDATA[` + reftest; stability PASS. |

### `css/css-flexbox/` (4)
| Fixture | Classification | Notes |
| --- | --- | --- |
| `flex-grow-001.xht` | Skip (Unimplemented) | XHTML `<![CDATA[` inside `<style>` is treated as raw text by HTML5 parser (no XML/XHTML parser yet); stability PASS. |
| `flex-grow-002.html` | **Pass** | Verified `#container=100px`, `#test1=60px` (`flex-grow:1`), `#test2=20px @ x=60`, `#test3=20px @ x=80` (initial `flex-grow:0`). |
| `flex-wrap-002.html` | Skip (Requires Browser Integration) | Visual reftest verifying transparent overflow layering over green backdrop; stability PASS. |
| `justify-content-001.htm` | **Pass** | Verified `#flexbox=300px`, children centered at `x=74px` and `x=150px`, stretched `height=100px`. |

### `css/css-inline/` (3)
| Fixture | Classification | Notes |
| --- | --- | --- |
| `atomic-inline-intrinsic-size-001.html` | Skip (Requires Browser Integration) | Requires `testharness.js` / `checkLayout`, `<canvas>`, and Ahem font; stability PASS. |
| `empty-span-size-001.html` | Skip (Requires Browser Integration) | Reftest (`reftest-wait`) with `<input>` replaced elements; stability PASS. |
| `empty-text-node-001.html` | Skip (Unimplemented) | Uses `::before` / `::after` pseudo-elements; stability PASS. |

### `css/css-sizing/` (4)
| Fixture | Classification | Notes |
| --- | --- | --- |
| `box-sizing-border-box-001.xht` | Skip (Unimplemented) | XHTML `<![CDATA[` + `float: left`; stability PASS. |
| `box-sizing-content-box-001.xht` | Skip (Unimplemented) | XHTML `<![CDATA[` + `float: left`; stability PASS. |
| `min-content-min-width-000.html` | Skip (Unimplemented) | `min-width: min-content` keyword value not yet parsed in `helix-css`; stability PASS. |
| `min-content-negative-margin-crash.html` | **Pass** | Crash test completes safely with finite geometry (no panic / overflow). |

### `css/css-text/` (3)
| Fixture | Classification | Notes |
| --- | --- | --- |
| `inheritance.html` | Skip (Requires Browser Integration) | Requires JS `testharness.js` & `inheritance-testcommon.js`; stability PASS. |
| `removing-collapsible-crash.html` | **Pass** | Malformed HTML + extreme negative `word-spacing` completes safely with finite geometry. |
| `white-space/break-spaces-001.html` | Skip (Requires Browser Integration) | Requires `/fonts/ahem.css` webfont + `ch` unit + pixel reftest; stability PASS. |

### `css/css-overflow/` (3)
| Fixture | Classification | Notes |
| --- | --- | --- |
| `clip-001.html` | **Pass** | Verified `#target` is `100x100`, `clip_rect.is_some()`, `#fill` preserves `5000px` height. |
| `overflow-clip-001-crash.html` | **Pass** | Crash test completes safely (JS `getSelection()` ignored headlessly). |
| `overflow-clip-content-visual-overflow.html` | Skip (Unimplemented) | Uses `box-shadow` visual overflow & `will-change: transform`; stability PASS. |

## Gaps & Real Findings Discovered During Phase 5

1. **XHTML `<![CDATA[` Stylesheets**: Five vendored WPT `.xht` fixtures wrap CSS in `<![CDATA[...]]>`. HTML5 parsing (correctly per WHATWG §13.2.5.6) treats `<style>` content as raw text, so Helix's HTML5-only parser does not strip CDATA markers. Adding an optional XML/XHTML parser is a future compatibility item.
2. **Flexbox Level 1 §9.8 Definite Stretched Cross Size** (Fixed in Phase 5): Caught by `nested_flex_column_and_percentage_basis`; single-line row flex containers with definite cross size now propagate stretched content height as definite via `layout_box_with_height`.
3. **Inter-Block Collapsible Whitespace & `TextRun` Style Isolation** (Fixed in Phase 5): Caught by `positioning_relative_absolute_fixed_and_z_index`; collapsible whitespace text nodes between block siblings are now skipped per CSS 2.2 §9.2.2.1, and `TextRun` boxes receive `anonymous_style_from` (inheriting only inheritable properties) instead of cloning parent `height`/`padding`/`border`.
4. **Honest Incremental Reuse Telemetry** (Fixed in Phase 5): Removed fallback sibling-count inflation so `LayoutStats::nodes_reused` strictly reports fragments actually cloned/reused without recalculation.
