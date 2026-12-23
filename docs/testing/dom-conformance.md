# DOM Conformance Report (Phase 10)

- **Date:** `2026-12-24`
- **Upstream WPT Commit:** `d32bff2f9521a06f27e1b4b357b652933a99c503` (BSD-3-Clause, verbatim unmodified copies in [tests/fixtures/wpt-dom/](../../tests/fixtures/wpt-dom/SOURCE.md))
- **Harness:** `crates/helix-js-runtime/tests/wpt_dom_conformance.rs` (minimal faithful `testharness.js` shim; never counts `Skip` or failures as `Pass`)

## Official WPT `dom/nodes/` Results

| Fixture File | Pass | Fail | Skip | File Error | Notes |
|---|---:|---:|---:|---:|---|
| `dom/nodes/Element-classlist.html` | 270 | 14 | 0 | true | Indexed `classList[i]` getter & assigning `el.classList = ...` setter unimplemented |
| `dom/nodes/Node-cloneNode.html` | 53 | 82 | 0 | false | Typed HTML subclasses (`HTMLAnchorElement`, `HTMLAreaElement`, etc.) not yet registered |
| `dom/nodes/Node-appendChild.html` | 5 | 6 | 0 | false | Shim checked legacy `HIERARCHY_REQUEST_ERR` name instead of modern `HierarchyRequestError` |
| `dom/nodes/Node-contains.html` | 0 | 0 | 0 | true | Upstream test relies on extra helper/DOM features unsupported by minimal shim |
| `dom/nodes/Element-matches.html` | 0 | 1 | 0 | false | Async helper API mismatch in minimal harness |
| `dom/nodes/Document-createElement.html` | 0 | 0 | 0 | false | Relies on upstream WPT helper scripts (`../common/`) not vendored |
| **Subtotal (`dom/nodes/`)** | **328** | **103** | **0** | **2** | Honest unmodified run |

## Helix Integration & Regression Tests (`helix-js-runtime` + `helix-dom` + `helix-runtime`)

- `helix-dom`: 19 tests passing (`events_conformance`, `fuzz_and_invariants`, `html_integration`, `regressions`, `wpt_fragments`, unit tests).
- `helix-js-runtime`: `dom_wrappers_identity` (2/2), `dom_manipulation_and_queries` (2/2), `mutation_observer` (2/2), `phase10_fuzz_and_limits` (2/2).
- `helix-runtime`: `parser_script_reentrancy` (2/2), `real_website_integration` (1/1).
- Key verified semantics:
  - Wrapper identity: `document.body === document.querySelector("body")`, `WeakRef` + `FinalizationRegistry` reclamation, zero leaked `__helix_*` globals.
  - Generational handle checks & `InvalidStateError` on stale/disposed handles.
  - Live `innerHTML` backed by `helix_dom::parse_html_fragment_standalone`.
  - Incremental `document.write()` / `writeln()` spliced at exact tokenizer cursor with `max_document_write_depth = 16`.
  - `MutationObserver`: `childList`, `attributes`, `characterData`, `subtree`, `attributeFilter`, `*OldValue`, microtask delivery, `takeRecords()`, `disconnect()`, and `max_mutation_records` cap.

## Known Gaps (Not Yet Implemented)
- Typed element subclasses (`HTMLAnchorElement`, `HTMLInputElement`, `HTMLCanvasElement`, etc.).
- Indexed proxy / setter on `DOMTokenList` (`classList[0]`).
- Shadow DOM, Custom Elements, `Range`, `Selection`, `TreeWalker`, `NodeIterator`.
- Named property access on `document` / `window` (`window.someId`).
