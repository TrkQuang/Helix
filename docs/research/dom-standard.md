# WHATWG DOM Living Standard Notes (Nodes, Mutations, & Events)

- **Access Date**: 2026-12-23
- **Sources**:
  - `https://dom.spec.whatwg.org/` (§2 Events, §4 Nodes & Tree Manipulation)
  - `https://html.spec.whatwg.org/` (§13.4 Parsing HTML fragments, `<template>` contents)
- **Inspection Scope**: Official specification algorithm summaries (not a full local WPT source audit).

## §4 Nodes, Pre-Insertion Validity & Templates

- **Pre-insertion validity (`HierarchyRequestError` / `NotFoundError`)**:
  - Parent must be `Document`, `DocumentFragment`, or `Element`.
  - Inserted node must not be a host-including inclusive ancestor of parent (including crossing `<template>` host links).
  - `Text` cannot be a direct child of `Document`; `DocumentType` requires a `Document` parent.
  - `Document` permits at most one `DocumentType` (preceding any element) and at most one root `Element` (following any doctype).
  - Reference child (if `Some`) must be a direct child of parent.
- **`DocumentFragment`**: Inserting a fragment transparently moves all its children to the target parent and empties the fragment.
- **`<template>.content`**: Owned by a distinct inert template document ID so contents remain inert and isolated from live document queries until cloned/adopted and inserted.
- **Self-insertion**: `insertBefore(parent, node, node)` keeps `node` in place by advancing the reference to `next_sibling(node)`.

## §2 Events Dispatch Algorithm

- **Event Path**: Built upward `[target, parent, ..., root]` (stopping at disconnected subtree or `DocumentFragment` root until Shadow DOM exists).
- **Three Phases**:
  1. **Capture** (`path[1..].rev()`): invokes listeners with `capture == true`.
  2. **At Target** (`path[0]`): invokes all matching listeners in registration order regardless of `capture`.
  3. **Bubble** (`path[1..]` if `bubbles == true`): invokes listeners with `capture == false`.
- **Propagation & Cancellation**:
  - `stopPropagation()` blocks subsequent targets while finishing remaining listeners on the current target.
  - `stopImmediatePropagation()` halts remaining listeners on the current target immediately.
  - `preventDefault()` sets `defaultPrevented` only when `cancelable && !in_passive_listener` (recording ignored attempts in passive mode).
  - `once: true` listeners are removed **before** invocation.
  - Listeners added during dispatch do not run in the same pass; listeners removed during dispatch are skipped.
  - Deduplication keys on `(event_type, listener_id, capture)`.
  - Re-entrant dispatch of an already active event fails with `AlreadyDispatching`.
