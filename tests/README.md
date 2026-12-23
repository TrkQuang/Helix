# Tests

- **Phase 1**: Unit tests live beside modules in `crates/helix-core/src/` and `crates/helix-browser/src/`. CLI integration tests live in `crates/helix-browser/tests/cli_integration.rs`.
- **Phase 2 (`helix-html`)**:
  - Unit tests in `crates/helix-html/src/` (`entities`, `document`, `tokenizer`, `tree_builder`).
  - Official conformance harness: `cargo test -p helix-html --test html5lib_conformance -- --nocapture` (uses vendored unmodified fixtures in `tests/fixtures/html5lib-tests/`).
  - Deterministic mutation fuzzing & resource limits: `crates/helix-html/tests/fuzz_and_limits.rs`.
  - Bug regression tests: `crates/helix-html/tests/regressions.rs`.

Run all workspace tests with:

```powershell
cargo test --workspace
```
