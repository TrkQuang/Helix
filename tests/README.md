# Tests

- **Phase 1**: Unit tests live beside modules in `crates/helix-core/src/` and `crates/helix-browser/src/`. CLI integration tests live in `crates/helix-browser/tests/cli_integration.rs`.
- **Phase 2 (`helix-html`)**:
  - Unit tests in `crates/helix-html/src/` (`entities`, `document`, `tokenizer`, `tree_builder`).
  - Official conformance harness: `cargo test -p helix-html --test html5lib_conformance -- --nocapture` (uses vendored unmodified fixtures in `tests/fixtures/html5lib-tests/`).
  - Deterministic mutation fuzzing & resource limits: `crates/helix-html/tests/fuzz_and_limits.rs`.
  - Bug regression tests: `crates/helix-html/tests/regressions.rs`.
- **Phase 3 (`helix-dom` & `helix-events`)**:
  - Unit tests in `crates/helix-events/src/` and `crates/helix-dom/src/`.
  - WPT `#document-fragment` & `template.dat` suites: `cargo test -p helix-dom --test wpt_fragments -- --nocapture`.
  - DOM Events conformance: `crates/helix-dom/tests/events_conformance.rs`.
  - HTML <-> DOM integration: `crates/helix-dom/tests/html_integration.rs`.
  - Mutation/fragment/event fuzzing & regressions: `crates/helix-dom/tests/fuzz_and_invariants.rs`, `regressions.rs`.
- **Phase 4 (`helix-css` & `helix-style`)**:
  - Unit tests in `crates/helix-css/src/` (`tokenizer`, `parser`, `selectors`, `values`, `properties`) and `crates/helix-style/src/` (`matching`, `cascade`, `inheritance`).
  - DOM <-> Style integration tests: `crates/helix-style/tests/dom_integration.rs`.
  - WPT CSS conformance harness (22 unmodified vendored files in `tests/fixtures/wpt-css/`): `cargo test -p helix-style --test wpt_css_conformance`.
  - Security limits (all 8 `CssLimits`) & fuzzing: `crates/helix-css/tests/fuzz_and_limits.rs`, `crates/helix-style/tests/fuzz_and_limits.rs`.
- **Phase 5 (`helix-layout`)**:
  - Unit tests in `crates/helix-layout/src/` (`fragment_tree`, `layout::margin_collapse`, `text::whitespace`).
  - Core layout integration suites: `box_tree_and_model.rs`, `bfc_and_ifc.rs`, `flexbox.rs`, `positioning_and_incremental.rs`.
  - WPT Layout conformance harness (24 unmodified vendored files in `tests/fixtures/wpt-layout/`): `cargo test -p helix-layout --test wpt_layout_conformance`.
  - Security limits (all 8 `LayoutLimits`) & deterministic fuzzing (240 cases + 400-deep nesting): `crates/helix-layout/tests/fuzz_and_limits.rs`.
- **Phase 6 (`helix-paint`)**:
  - DisplayList & stacking contexts: `crates/helix-paint/tests/display_list_and_stacking.rs`.
  - Rasterizer, clipping, transforms, borders & PNG codec: `crates/helix-paint/tests/raster_and_borders.rs`.
  - Parley 0.14 + Swash 0.2 text shaping & fallback: `crates/helix-paint/tests/text_shaping.rs`.
  - Independent analytical pixel-diff & 16 vendored WPT paint fixtures (`tests/fixtures/wpt-paint/`): `crates/helix-paint/tests/pixel_diff_conformance.rs`.
  - Security limits (all 10 `PaintLimits`), NaN/Inf/overflow & 200-case HTML+CSS→PNG fuzz: `crates/helix-paint/tests/fuzz_and_limits.rs`.
- **Phase 7 (`helix-gpu`)**:
  - Unit tests in `crates/helix-gpu/src/` (20 tests: adapter scoring, `block_on`, limits/alignment, budget, buffer pool, shelf packer, byte layouts, surface states/format preference, batch coalescing, scissor clipping, `BeginLayer` parent transform composition).
  - Hardware GPU integration & fallback contract: `crates/helix-gpu/tests/gpu_integration.rs`.
  - CPU vs GPU parity suite (11 test functions / 12 measured scenes incl. Phase 6 showcase): `crates/helix-gpu/tests/cpu_gpu_parity.rs`.
  - Security limits (all 13 `GpuLimits`), invalid dimensions & 200-case malformed `DisplayList` fuzz: `crates/helix-gpu/tests/fuzz_and_limits.rs`.
- **Phase 8 (`helix-network`, `helix-runtime`, `helix-window`, `helix-browser`)**:
  - `helix-network`: 12 unit tests + `tests/local_http_tls.rs` (4 integration tests incl. local `rustls`+`rcgen` HTTPS CA/hostname verification) + `tests/fuzz_and_limits.rs` (2 tests: 600 fuzz inputs + all `NetworkLimits`).
  - `helix-runtime`: 9 unit tests + `tests/runtime_navigation.rs` (2 integration tests: multi-CSS, 404 resilience, `<a href>` click, nested overflow + `CompositeOnly` zero-relayout scroll, stale cancel) + `tests/fuzz_and_limits.rs` (3 tests: hostile URL error pages, input/resize/scroll fuzz, `RuntimeLimits`).
  - `helix-window`: 2 unit tests (`input_map`, `rgba8_to_xrgb32`).
  - `helix-browser`: 10 unit tests + 7 CLI integration tests (incl. 17/17 `self-check` and `navigate`).

Run all workspace tests with:

```powershell
cargo test --workspace
```
