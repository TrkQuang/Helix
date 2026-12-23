# Vendored Official Web Platform Tests (WPT) — Security Subset (CORS & CSP)

- **Upstream Repository:** https://github.com/web-platform-tests/wpt
- **Exact Commit Hash:** `d32bff2f9521a06f27e1b4b357b652933a99c503`
- **License:** BSD 3-Clause License (https://github.com/web-platform-tests/wpt/blob/master/LICENSE.md)
- **Access Date:** `2026-12-24`
- **Integrity Policy:** Verbatim, unmodified copies from the upstream commit above. Do NOT edit vendored fixtures to turn `FAIL`/`UNSUPPORTED` into `PASS`.

## Vendored Files (8)

- `fetch/api/cors/cors-basic.any.js`
- `fetch/api/cors/cors-expose-star.sub.any.js`
- `fetch/api/cors/cors-no-preflight.any.js`
- `fetch/api/cors/cors-origin.any.js`
- `content-security-policy/script-src/injected-inline-script-blocked.sub.html`
- `content-security-policy/script-src/scriptnonce-allowed.sub.html`
- `content-security-policy/connect-src/connect-src-beacon-allowed.sub.html`
- `content-security-policy/connect-src/connect-src-beacon-blocked.sub.html`

*Note:* `.sub.html` / `.sub.any.js` files require WPT's Python substitution server (`{{domains[...]}}`, `{{ports[...]}}`) and `navigator.sendBeacon` (unsupported in Phase 11). The Helix harness classifies those honestly as `UNSUPPORTED` / `TEST INFRASTRUCTURE ERROR` rather than pretending they pass.
