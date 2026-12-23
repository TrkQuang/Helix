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
  - `helix-browser`: 10 unit tests + 7 CLI integration tests (incl. 20/20 `self-check` and `navigate`).
- **Phase 9 (`helix-js`, `helix-js-bindings`, `helix-js-runtime`, `helix-runtime`)**:
  - `helix-js`: `tests/ecmascript_core.rs` (5 tests) + `tests/test262_conformance.rs` (45 unmodified vendored TC39 Test262 files in `tests/fixtures/test262/` — 42 pass / 0 fail / 3 skip).
  - `helix-js-bindings`: `tests/bindings_and_console.rs` (4 tests: conversions, host calls/exceptions, generational handle limits/disposal, cycle-safe `console`).
  - `helix-js-runtime`: `tests/runtime_lifecycle.rs` (3 tests) + `tests/fuzz_and_security.rs` (3 tests: all 10 `JsRuntimeLimits`, infinite loops/Promise spin/OOM/stack overflow, 220 fuzz cases, 50× context recycle, cross-thread cancel).
  - `helix-runtime`: `tests/js_integration.rs` (2 tests: classic/defer order, module boundary, 404/remote→`file://` script blocks, 10× repeated navigation isolation, stale cancel).
- **Phase 10 (DOM–JS & Web APIs)**:
  - `helix-js-bindings`: `tests/webidl_foundation.rs` (Web IDL conversions, `DOMException`, generational handle interning).
  - `helix-html`: `tests/incremental_parser.rs` (2 tests: pause at `</script>`, cursor splice, `<template><script>`, byte cap, cancel).
  - `helix-network`: `tests/fetch_post_and_cors.rs` (1 test: POST echo, forbidden headers, `file://` block, CORS allow/reject).
  - `helix-js-runtime`: `dom_wrappers_identity` (2), `dom_manipulation_and_queries` (2), `dom_events_js` (2), `window_location_navigator` (1), `cssom_and_invalidation` (1), `timers_and_event_loop` (2), `mutation_observer` (2), `phase10_fuzz_and_limits` (2), `wpt_dom_conformance` (14 unmodified vendored WPT files in `tests/fixtures/wpt-dom/` — 351 pass / 129 fail / 0 skip / 4 file_errors).
  - `helix-runtime`: `js_dom_events_integration` (1), `fetch_and_abort` (1), `parser_script_reentrancy` (2), `real_website_integration` (1).
- **Phase 11 (Security, Origin Isolation, IPC & Process Sandbox)**:
  - `helix-security`: `origin_and_network_security` (4), `cors_conformance` (2), `csp_conformance` (1), `wpt_security_conformance` (8 verbatim unmodified official WPT files in `tests/fixtures/wpt-security/`).
  - `helix-runtime`: `cors_preflight_and_credentials` (1), `csp_and_mixed_content` (1).
  - `helix-ipc`: `ipc_protocol_and_fuzz` (3 tests incl. 1,000 randomized malformed frames & `u32::MAX` pre-allocation check).
  - `helix-sandbox`: `windows_sandbox_enforcement` (1 test verifying live Job Object + `GetProcessMemoryInfo`).
  - `helix-browser`: `multiprocess_isolation` (1 test spawning live `helix.exe renderer-worker`, verifying PID separation, CSP `eval()` block, `BrokerCapabilityGate` `file://` block, OS kill, and `recover()`).

Run all workspace tests with:

```powershell
cargo test --workspace
```
