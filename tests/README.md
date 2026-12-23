# Tests

- **Phase 1**: Unit tests live beside modules in `crates/helix-core/src/` and `crates/helix-browser/src/`. CLI integration tests live in `crates/helix-browser/tests/cli_integration.rs`.
- **Phase 2+**: Conformance test harnesses (`html5lib-tests`, WPT subsets, Test262 runner) will be added here as their corresponding engine crates are implemented.

Run all workspace tests with:

```powershell
cargo test --workspace
```
