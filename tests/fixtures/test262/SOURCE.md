# Vendored TC39 Test262 Subset

- **Upstream Repository**: `https://github.com/tc39/test262`
- **Commit Hash**: `3bdf15a6e251c469fea90cc613486b84272785a7`
- **License**: BSD-3-Clause (TC39 Test262)
- **Access Date**: `2026-12-23`
- **Count**: `45` unmodified `.js` test files across 15 directories:
  - `test/language/statements/{let,const,class}`
  - `test/language/expressions/{arrow-function,template-literal}`
  - `test/built-ins/{Promise/resolve,Array/prototype/map,Object/defineProperty,JSON/parse,Map/prototype/set,Set/prototype/add,Symbol,BigInt,RegExp/prototype/test,TypedArray}`

All upstream files are preserved byte-for-byte without modification. Helix uses a lightweight Rust/JS harness in `crates/helix-js/tests/test262_conformance.rs` and classifies any test relying on unimplemented harness helpers as **Skip** (never counted as Pass).
