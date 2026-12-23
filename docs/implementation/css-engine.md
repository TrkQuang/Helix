# Phase 4 Implementation — `helix-css`

Independent, `#![forbid(unsafe_code)]`, zero-external-dependency, zero-regex, DOM-free CSS engine crate.

## Module Architecture

| Module | Files | Responsibility |
|--------|-------|----------------|
| `limits` | `src/limits.rs` | `CssLimits` enforcing all 8 resource ceilings (`max_stylesheet_bytes`, `max_tokens`, `max_rules`, `max_declarations`, `max_selector_depth`, `max_function_depth`, `max_nesting_depth`, `max_diagnostics`). |
| `tokenizer` | `src/tokenizer/{token,escape,tokenizer,mod}.rs` | Pull-based CSS Syntax Level 3 §4.3 tokenizer, §4.3.7 escape decoding (null/surrogate/`>0x10FFFF` -> `U+FFFD`), CDO/CDC, bad-string, bad-url, unclosed comments, source spans/positions, bounded `DiagnosticSink`. |
| `parser` | `src/parser/{component_value,declaration,at_rule,rule,stylesheet,mod}.rs` | Component values, simple blocks, functions, declaration lists (including `!important`, custom properties `--*` preserving trailing whitespace, and `parse_declaration_list` for inline `style=""`), qualified rules, and preserved known/unknown at-rules (`@media`, `@supports`, `@font-face`, `@import`, `@keyframes`, `@layer`, `@container`, `@namespace`, `@charset`, `Unknown`). |
| `selectors` | `src/selectors/{specificity,pseudo_class,selector,parser,mod}.rs` | Selectors Level 4 AST, `An+B` microsyntax (including `of S`), strict and forgiving selector-list parsers propagating `max_selector_depth` even inside `:is()`/`:where()`, and exact specificity calculation. |
| `values` | `src/values/{numeric,named_colors,color,token_value,mod}.rs` | Length/percentage units (`px`, `em`, `rem`, `pt`, `cm`, `mm`, `in`, `vw`, `vh`, `vmin`, `vmax`), CSS Color Level 4 (3/4/6/8-hex, 148 static sorted named colors via binary search, `transparent`, `currentcolor`, legacy comma & modern space+slash `rgb()`/`rgba()`/`hsl()`/`hsla()`), `CssUrl`, `CssWideKeyword`. |
| `properties` | `src/properties/{property_id,declaration_value,registry,mod}.rs` | 41 longhand `PropertyId`s covering all 23 foundational properties, 12 `ShorthandId` expansions, typed `SpecifiedValue`, `var()` pending-substitution detection, strict invalid-value rejection. |

## Deferred Features

- Conditional evaluation of `@media`, `@supports`, and `@container` (parsed & preserved only).
- `@import` network fetching (Phase 10 `helix-fetch`).
- `@font-face` font loading & `@keyframes` animation interpolation.
- CSS color spaces beyond sRGB/HSL (`oklch`, `oklab`, `lab`, `lch`, `color-mix`).
- CSS math functions (`calc()`, `min()`, `max()`, `clamp()`).
- Pseudo-elements (`::before`, `::after`) layout generation.
