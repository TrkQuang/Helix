# Upstream Test Fixtures Provenance

- **Access Date**: 2026-12-23
- **Tokenizer Tests (`tokenizer/*.test`)**:
  - Upstream: `https://github.com/html5lib/html5lib-tests`
  - Commit: `c5495c539ca8a79c3c5107f5f14010bcff9a35d5`
  - License: MIT (see `LICENSE`)
  - Files: 14 `.test` JSON files (~1,608.4 KB)
- **Tree Construction Tests (`tree-construction/*.dat`)**:
  - Upstream: `https://github.com/web-platform-tests/wpt` (`html/syntax/parsing`) — upstream `html5lib-tests` README points tree-construction tests exclusively here.
  - Commit: `7ac20d36f2ea5ee9eecc9c6d3f8232bf57b4d191`
  - License: WPT / BSD-3-Clause (see `tree-construction/WPT_LICENSE.md`)
  - Files: 62 `.dat` files (~468.8 KB)

Upstream fixture files are vendored unmodified and never altered to force tests to pass.
