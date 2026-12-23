# Phase 3 Implementation — `helix-dom` & `helix-events`

Safe (`#![forbid(unsafe_code)]`), zero-external-dependency DOM and Events foundation integrated directly with `helix-html` via `TreeSink`.

## Crate & Module Layout

### `crates/helix-events` (zero deps)
| File | Responsibility |
|------|----------------|
| `src/event.rs` | `Event<T>`, `EventPhase`, `EventInit`, `EventError`, `stop_propagation`, `stop_immediate_propagation`, `prevent_default` (cancelable & passive checks). |
| `src/listener.rs` | `ListenerId`, `AddEventListenerOptions`, `ListenerEntry`, `EventTargetState` (dedup by `(type, id, capture)`). |
| `src/dispatch.rs` | `ListenerStore<T>` trait and WHATWG §2.9 `dispatch_event` (capture → target → bubble, `once` pre-removal, live removal check, snapshot isolation, re-entrancy guard). |

### `crates/helix-dom` (`helix-core`, `helix-events`, `helix-html`)
| File | Responsibility |
|------|----------------|
| `src/node.rs` | `DocumentId`, `NodeId`, `DomAttribute`, `ElementData`, `NodeKind`, intrusive `Node` (`parent`, `first_child`, `last_child`, `prev_sibling`, `next_sibling`). |
| `src/error.rs` | `DomError` (`HierarchyRequestError`, `NotFoundError`, `NotSupportedError`, `InvalidNode`, `LimitExceeded`, `EventError`). |
| `src/document.rs` | `Document` arena, node factories (auto `<template>.content` inert `DocumentFragment`), attributes/namespaces, `validate_invariants`. |
| `src/mutation.rs` | Pre-insertion/pre-replacement validity, `append_child`, `insert_before`, `remove_child`, `replace_child`, `clone_node`, `adopt_node`, `import_node_from`, `normalize`. |
| `src/traversal.rs` | O(1)-space `descendants_preorder`, `children`, `children_rev`, `ancestors`, `get_element_by_id`, `get_elements_by_tag_name`, `get_elements_by_class_name`, `text_content`, `html5lib` serializers. |
| `src/html_integration.rs` | Direct `impl TreeSink for Document`, `Document::parse_html`, `Document::parse_html_fragment`, `parse_html_fragment_standalone`. |
| `src/events.rs` | `ListenerStore<NodeId>` impl on `Document`, lazy side-table listener storage, `Document::dispatch_event`. |

## Measured Conformance (`2026-12-23`)

- **WPT `#document-fragment` suite (`crates/helix-dom/tests/wpt_fragments.rs`)**:
  - **127 passed / 79 failed (61.7%)** across 206 official fragment cases.
  - Per-file highlights: `tests_innerHTML_1.dat` (68/81), `tests6.dat` (13/13), `tests4.dat` (8/9), `tests7.dat` (1/1), `adoption01.dat` (1/1), `plain-text-unsafe.dat` (9/11), `template.dat` (2/4), `webkit02.dat` (3/4), `foreign-fragment.dat` (22/66).
- **WPT `template.dat` document suite via `helix-dom`**:
  - Jumped from **2/123 (1.6%)** in Phase 2 → **83/123 (67.5%)** in Phase 3 after real `<template>.content` + `InTable` template support.
- **DOM Events conformance (`crates/helix-dom/tests/events_conformance.rs`)**: **6/6 passed**.
- **HTML <-> DOM integration (`crates/helix-dom/tests/html_integration.rs`)**: **3/3 passed**.
- **Regressions (`crates/helix-dom/tests/regressions.rs`)**: **2/2 passed** (including `insert_before(parent, a, Some(a))` self-reference corruption caught by fuzzer, and `<template>` inside `<table>`).
- **Deterministic DOM mutation/fragment/event fuzzer**: **2,500 operations** with zero panics and valid tree invariants throughout.

## Known Limitations & Deferred Work

1. **No full DOM conformance claimed**: Features not yet implemented include Shadow DOM, `MutationObserver`, `Range`/`Selection`, `NodeIterator`/`TreeWalker`, `CustomEvent` typed payloads, DOM `Event` subclasses, and `innerHTML` string serialization.
2. **Foreign fragment edge cases** (`foreign-fragment.dat` 22/66, `svg.dat` 0/8, `math.dat` 0/8): Foreign breakout/close tags inside synthetic fragment roots and complete MathML/SVG attribute/tag adjustment tables remain future work.
3. **`<template>` inside `<select>` / `<colgroup>`**: Remaining 40 failures in `template.dat` are primarily `<select><template>` and `<colgroup><template>` insertion-mode rules.
4. **JavaScript bindings**: Deferred to Phase 9 (`helix-js`).
