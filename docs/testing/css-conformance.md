# CSS Conformance Report — Phase 4 (`helix-css` & `helix-style`)

- **Date**: `2026-12-23`
- **Upstream Repository**: https://github.com/web-platform-tests/wpt
- **Exact Commit SHA**: `7ac20d36f2ea5ee9eecc9c6d3f8232bf57b4d191`
- **License**: 3-Clause BSD License / W3C Test Suite License
- **Fixture Directory**: `tests/fixtures/wpt-css/` (22 unmodified files across 5 suites)
- **Test Harness**: `cargo test -p helix-style --test wpt_css_conformance`

## Summary by Category

| Category | Count | Details |
|----------|-------|---------|
| **1. Pass (Direct Rust Assertions)** | 5 fixture files (17 sub-assertions) | `css-vars-custom-property-case-sensitive-001.html` (4 divs), `css-vars-custom-property-inheritance.html` (2 divs), `layer-important.html` (all 9 cases: A1, B1, C1, D1, D2, D3, D4, E1, E2), `rem-unit-root-element.html` (font-size/margin/padding/line-height), `important-vs-inline-001.html` (static + inline override). |
| **2. Fail** | 0 *(after fixing `rem-unit-root-element` bug caught during WPT audit!)* | See Regression Fix note below. |
| **3. Skip — Unimplemented CSS Feature** | 3 fixture files | `css/css-values/attr-all-types.html` (`attr()` typed substitution deferred), `css/css-cascade/all-prop-revert-layer.html` & `all-prop-initial-color.html` (`all` shorthand deferred). All 22 files still parse & style without panic. |
| **4. Skip — Requires Browser JS / CSSOM / Layout Runtime** | 14 fixture files | Files relying on `testharness.js` DOM mutations, `getComputedStyle()` layout serialization, external `<link rel="stylesheet">`, or crash-only browser harnesses. |
| **5. Known Upstream Ambiguity** | 0 | None flagged in this vendored batch. |

> **Honesty Note**: Helix does **not** claim full WPT CSS conformance. WPT contains thousands of tests relying on JS/CSSOM/layout rendering (`testharness.js` and pixel reftests), which require Phases 5–9 (`helix-layout`, `helix-paint`, `helix-js`). All 22 vendored files are additionally verified to parse and run through `StyleResolver::compute_document` with zero panics.

## Per-Suite Breakdown

### `css/css-syntax/` (4 files)
| File | Status | Reason |
|------|--------|--------|
| `input-preprocessing.html` | Skip (Requires JS) | Runs `testharness.js` CSSOM assertions; parses cleanly with zero panics. |
| `escaped-eof.html` | Skip (Requires JS) | Runs `testharness.js` CSSOM assertions; parses cleanly with zero panics. |
| `declarations-trim-whitespace.html` | Skip (Requires JS) | Runs `testharness.js` CSSOM assertions; parses cleanly with zero panics. |
| `missing-semicolon.html` | Skip (Requires external `<link>`) | Loads `support/missing-semicolon.css` (no HTTP/file fetcher in Phase 4). |

### `css/selectors/` (4 files)
| File | Status | Reason |
|------|--------|--------|
| `has-basic.html` | Skip (Requires JS) | Uses `testharness.js` + `querySelector`; parses cleanly. |
| `has-specificity.html` | Skip (Requires JS) | Uses `testharness.js`; parses cleanly. |
| `child-indexed-pseudo-class.html` | Skip (Requires JS) | Uses `testharness.js`; parses cleanly. |
| `attribute-selector-escape.html` | Skip (Requires JS) | Uses `testharness.js`; parses cleanly. |

### `css/css-cascade/` (5 files)
| File | Status | Reason |
|------|--------|--------|
| `layer-important.html` | **PASS (9/9 cases)** | All 9 CSS cases (A1, B1, C1, D1, D2, D3, D4, E1, E2) verified directly in Rust. |
| `important-vs-inline-001.html` | **PASS (static + inline)** | `!important` beats inline `style="opacity: 0.75"`. |
| `layer-basic.html` | Skip (Requires JS) | Dynamic style-element harness; parses cleanly. |
| `all-prop-revert-layer.html` | Skip (Unimplemented) | `all` shorthand not yet in `ShorthandId`; parses cleanly. |
| `all-prop-initial-color.html` | Skip (Unimplemented) | `all` shorthand not yet in `ShorthandId`; parses cleanly. |

### `css/css-variables/` (5 files)
| File | Status | Reason |
|------|--------|--------|
| `css-vars-custom-property-case-sensitive-001.html` | **PASS (4/4 divs)** | All 4 `<div>` elements compute `rgb(0, 128, 0)` directly from the unmodified WPT file. |
| `css-vars-custom-property-inheritance.html` | **PASS (2/2 divs)** | Both `.color1` and `.color2` compute `rgb(0, 128, 0)`. |
| `variable-cycles.html` | Skip (Requires JS) | Uses `testharness.js`; unit-tested equivalent cycles in `helix-style`. |
| `variable-invalid-recovery.html` | Skip (Requires JS) | Uses `testharness.js`; unit-tested IACVT in `helix-style`. |
| `long-variable-reference-crash.html` | Skip (Requires JS) | Browser crash test; parses cleanly without panic. |

### `css/css-values/` (4 files)
| File | Status | Reason |
|------|--------|--------|
| `rem-unit-root-element.html` | **PASS (after bug fix)** | Fixed root `rem` resolution bug (see below). |
| `absolute-length-units-001.html` | Skip (Requires JS/Layout) | Layout box measurement test; parses cleanly. |
| `viewport-units-compute.html` | Skip (Requires JS) | `testharness.js` assertions; parses cleanly. |
| `attr-all-types.html` | Skip (Unimplemented) | CSS `attr()` typed function not yet implemented; parses cleanly. |

## Real Spec Bug Caught & Fixed During WPT Audit

While auditing `css/css-values/rem-unit-root-element.html`:
- **Bug**: On `:root { font-size: 50px; margin-left: 2rem; padding-top: 2rem; line-height: 2rem; }`, `helix-style` initially evaluated `2rem` against the initial `16px` instead of `:root`'s own computed `50px` (`32px` instead of `100px`).
- **Fix**: Added `compute_style_with_root_flag(..., is_root_elem: bool)` in `crates/helix-style/src/inheritance/inherit.rs` so non-`font-size` properties on the root element use the root element's own computed `font-size` as the `rem` base per CSS Values 4 §6.1.1, while `font-size: 3rem` itself uses the initial `16px`.
