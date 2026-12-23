# W3C CSS Specifications Notes

- **Access Date**: 2026-12-23
- **Sources**:
  - `https://www.w3.org/Style/CSS/`
  - `https://www.w3.org/TR/css-syntax-3/`
  - `https://www.w3.org/TR/selectors-4/`
  - `https://www.w3.org/TR/css-cascade-4/`
  - `https://www.w3.org/TR/css-flexbox-1/`
  - `https://www.w3.org/TR/css-grid-1/`
  - `https://www.w3.org/TR/css-grid-2/`
- **Inspection Scope**: Official specification status summaries and module scopes.

## Status Summary (as of 2026-12-23)

| Module | Specification Status | Key Capabilities |
|--------|---------------------|------------------|
| **CSS Syntax Level 3** (`css-syntax-3`) | Candidate Recommendation Draft | Input preprocessing, CSS tokenizer, component values, rule/declaration parsing, deterministic error recovery |
| **Selectors Level 4** (`selectors-4`) | Working Draft (updated Jan 2026) | Complex selector lists, `:is()`, `:where()`, `:not()`, relational `:has()`, state pseudo-classes (`:user-valid`, `:modal`, `:defined`) |
| **Cascade & Inheritance Level 4** (`css-cascade-4`) | Candidate Recommendation Snapshot (Jan 2022) | Origin/importance/specificity sorting, inheritance, `initial`/`inherit`/`unset`/`revert`, `@import supports()` |
| **Flexbox Level 1** (`css-flexbox-1`) | Candidate Recommendation Draft (Oct 2025) | One-dimensional flex formatting context, main/cross axes, flex-grow/shrink/basis, alignment & wrapping |
| **Grid Levels 1 & 2** (`css-grid-1`, `css-grid-2`) | Candidate Recommendation Draft (Mar 2025) | Two-dimensional track sizing (`fr`, `minmax`, `auto`), explicit/auto placement, **subgrid** (Level 2) |
| **Grid Level 3** (`css-grid-3`) | Working Draft (Jan 2026) | Native masonry layout (deferred until post-core Grid compliance) |

## Architectural Pipeline for Helix (`helix-css` & `helix-style`, Phase 4)

1. **CSS Tokenizer (`helix-css`)**: Produces CSS Syntax Level 3 tokens (`Ident`, `Function`, `AtKeyword`, `Hash`, `String`, `Number`, `Percentage`, `Dimension`, delimiters, whitespace, comments) with `helix-core::diagnostics::Span`.
2. **Parser (`helix-css`)**: Parses stylesheets, qualified rules, at-rules (`@media`, `@supports`, `@layer`), declaration lists, and selector ASTs—skipping invalid constructs cleanly without panicking.
3. **Selector Matching (`helix-style`)**: Right-to-left matching against `helix-dom` arena nodes; computes `(id, class/attr/pseudo-class, type)` specificity tuple (zero specificity for `:where()`, max argument specificity for `:is()`/`:not()`).
4. **Cascade & Computed Values (`helix-style`)**: Resolves origin (UA, author, inline), `!important`, specificity, source order, inheritance, CSS custom properties (`--*`), and relative units (`em`, `rem`, `%`, `vw`/`vh`).
5. **Layout Integration (`helix-layout`, Phase 5)**: Consumes immutable `ComputedStyle` structs for box model, block, inline, flex, and grid layout algorithms.

## Testing Strategy

- Unit tests for tokenizer edge cases, escapes, and error recovery.
- WPT-aligned selector matching and cascade conflict test fixtures.
- Pixel/geometry reftests for Flexbox and Grid sizing algorithms in Phase 5–6.
