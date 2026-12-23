# Helix Engine Testing & Validation Strategy

## Guiding Principles

1. **Test-Driven Development (TDD)**: Write failing tests first for core engine logic, verify failure, implement minimal passing code, refactor cleanly.
2. **Real Behavior Over Mocks**: Assert on observable state, parsed trees, computed geometry, rendered pixels, and exit codes.
3. **Never Hide Failures**: Track known incompatibilities explicitly in test expectations; never silently skip or fabricate results.
4. **Fresh Verification Before Claims**: Every phase gate requires running the full workspace suite with exit code 0.

## Testing Pyramid by Subsystem

| Subsystem | Phase | Test Types | External Conformance / Fuzz Oracles |
|-----------|-------|------------|-------------------------------------|
| `helix-core` | 1 | Unit tests (normal + boundary/edge cases), CLI integration tests, microbenchmark | — |
| `helix-html` | 2 | Tokenizer & tree-builder unit tests, malformed HTML recovery, limit tests | `html5lib-tests` fixtures + `cargo-fuzz` |
| `helix-dom` / `helix-events` | 3 | Tree invariant checks (cycles, parent/sibling consistency), mutation/event bubbling tests | WPT `dom/nodes`, `dom/events` |
| `helix-css` / `helix-style` | 4 | Tokenizer error recovery, specificity tuples, cascade/inheritance conflicts, custom properties | WPT `css/css-syntax`, `css/selectors`, `css/css-cascade` |
| `helix-layout` | 5 | Box model, margin collapse, inline wrapping, flex & grid geometry assertions | WPT `css/CSS2`, `css/css-flexbox`, `css/css-grid` |
| `helix-paint` | 6 | Display list snapshots, deterministic PNG pixel-diff reftests | WPT visual reftests |
| `helix-gpu` | 7 | GPU-vs-software pixel tolerance diffs, clip/layer tests | Reftest suite |
| `helix-js` | 8 | Lexer/parser/bytecode/VM/GC unit & stress tests | **TC39 Test262** (`https://github.com/tc39/test262`) |
| DOM + JS Integration | 9 | Event loop ordering, `<script>` execution order, cross-heap GC cycle tests | WPT `html/webappapis` |
| `helix-network` / `helix-fetch` | 10 | Loopback HTTP server tests (redirects, status, compression, caching, TLS verification) | WPT `fetch` (selected subset) |
| `helix-security` / IPC | 11 | Same-origin, CORS preflight, CSP violation tests, IPC framing validation | WPT `cors`, `content-security-policy` + IPC fuzzing |

## Mandatory CI / Local Quality Gates

Run before every phase completion or merge:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Phase 1 Edge-Case Coverage Matrix

- **Arena (`helix-core::arena`)**: double removal, stale index reuse (ABA), `get2_mut` same-index aliasing, `get2_mut` stale index, slot retirement at generation `u32::MAX`.
- **StringInterner (`helix-core::intern`)**: empty string, repeated intern identity, ASCII case folding without mutating non-ASCII (`"É"`, `"Ω"`), unknown lookup/`Atom` resolve.
- **Geometry (`helix-core::geometry`)**: `Rect::is_empty` for zero/negative/NaN, touching vs overlapping intersections, union with empty rects, `inset` clamping to zero dimensions.
- **Color (`helix-core::color`)**: `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`, invalid lengths, invalid hex digits, multi-byte UTF-8 input (`#😀😀😀`) without panicking.
- **Diagnostics (`helix-core::diagnostics`)**: `Span::slice` inverted, out-of-bounds, and mid-UTF-8-codepoint (returns `None`), bounded `DiagnosticSink` cap and `dropped_count`/`total_count` accounting.
- **Limits & Origin (`helix-core::limits`, `helix-core::origin`)**: exact boundary (`actual == limit` allowed, `actual > limit` denied), distinct opaque origins never equal, cloned opaque origin equals itself, tuple case normalization & default port stripping (`:80`/`:443`), opaque serialization as `"null"`.
