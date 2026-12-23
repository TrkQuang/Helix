# Phase 4 Implementation — `helix-style`

Independent, `#![forbid(unsafe_code)]`, zero-external-dependency style matching, cascade, custom properties, and computed style engine operating directly on `helix_dom::Document`.

## Module Architecture

| Module | Files | Responsibility |
|--------|-------|----------------|
| `matching` | `src/matching/{state,bloom,matcher,index,invalidation,mod}.rs` | `ElementStateProvider` trait (no faked interactive states), 64-slot counting `AncestorBloomFilter` (zero heap allocation during walk), right-to-left Selectors Level 4 matcher respecting HTML vs SVG/MathML namespaces, rightmost-key `RuleIndex` (ID/class/tag/universal buckets), and `InvalidationSet` groundwork. |
| `cascade` | `src/cascade/{origin,layer,entry,cascade,mod}.rs` | W3C CSS Cascade Level 5 sorting (`UaNormal < UserNormal < AuthorNormal < AuthorImportant < UserImportant < UaImportant`, element-attached inline styles, `@layer` ascending normal vs descending `!important` with layered `!important` beating unlayered `!important`, specificity, source order) and candidate rollback for `revert` / `revert-layer`. |
| `variables` | `src/variables/{custom_properties,mod}.rs` | Token-level `CustomPropertyMap` (`Rc`-wrapped), inheritance, DFS cycle detection marking cycle participants `GuaranteedInvalid`, nested `var(--name, fallback)` evaluation, `MAX_VAR_DEPTH = 32`, `MAX_EXPANDED_TOKENS = 4096`. |
| `computed` | `src/computed/{length,style,mod}.rs` | `Viewport`, `ComputedSize`, `ComputedLengthPercentage[Auto]`, `ComputedLineHeight`, `InheritedStyle` (`Rc`-shared when unchanged), `ResetStyle`, `ComputedStyle`. |
| `inheritance` | `src/inheritance/{inherit,mod}.rs` | Resolves custom properties -> `font-size` (parent-relative `em`) -> `color` (`currentColor` anchor) -> remaining properties; exact IACVT (`unset` without rolling back to earlier cascaded rules); border width zeroed for `none`/`hidden` styles. |
| `ua` | `src/ua.rs` | Minimal standards-oriented HTML User-Agent stylesheet (`display: none` for `head`/`style`/`script`/`template`, block elements, `h1`–`h6`, `b`/`strong`, `pre`, tables, list items). |
| `resolver` & `diagnostics` | `src/{resolver,diagnostics}.rs` | `StyleResolver` with explicit non-recursive stack traversal bounded by `max_dom_depth`, connected HTML `<style>` collection (skipping inert `<template>.content`), inline `style=""` parsing, `ComputedStyleMap` tagged with `DocumentId` to prevent cross-document `NodeId` leakage, and `StyleStats`. |

## CLI Integration (`helix-browser`)

- `helix parse-css "<css>"` — parses rules, at-rules, selectors, specificity, declarations, and diagnostics.
- `helix inspect-dom "<html>"` — inspects tree, element count, `<style>` elements, and inline `style=""` count.
- `helix compute-style "<html>" "<css>"` — resolves and prints computed styles and `StyleStats`.
- `helix self-check` — upgraded to verify 9 end-to-end checks across Phases 1–4.
