# Phase 8 Runtime, Networking & Window Conformance Report

- **Date**: 2026-12-23
- **Branch**: `feature/phase-8-runtime`
- **Toolchain**: `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu`), WinLibs GCC 16.2.0
- **GPU Host**: `AMD Radeon(TM) Graphics` (DX12, selected by `Auto`), `NVIDIA GeForce GTX 1650` (DX12/Vulkan/GL)

## 1. Crate Test Suites Summary

| Crate | Suite | Passed | Failed | Notes |
|-------|-------|-------:|-------:|-------|
| `helix-network` | Unit tests (`src/`) | 12 | 0 | Cancel, limits, HTTP head/chunked, MIME, URL/origin, security, `file://` traversal, TLS config |
| `helix-network` | `tests/fuzz_and_limits.rs` | 2 | 0 | 300 malformed URL/MIME fuzz inputs + 300 malformed HTTP/chunked fuzz inputs + all `NetworkLimits` |
| `helix-network` | `tests/local_http_tls.rs` | 4 | 0 | Local HTTP/1.1, chunked, redirects/loops, remote→`file://` block, 404/500, timeout, cancel, concurrent wakeup, real `rustls`+`rcgen` HTTPS CA + hostname verification |
| `helix-runtime` | Unit tests (`src/`) | 9 | 0 | Lifecycle transitions, history stack/cap, DPI viewport/scroll clamp, `FrameScheduler`, link discovery, `InputState`, reverse paint-order hit testing, Chrome editing & HTML escaping |
| `helix-runtime` | `tests/fuzz_and_limits.rs` | 3 | 0 | Hostile URL error pages, 100-iteration input/resize/scroll fuzz (incl. `0x0`), `RuntimeLimits` |
| `helix-runtime` | `tests/runtime_navigation.rs` | 2 | 0 | Multi-CSS + 404 resilience, nested overflow scroll (`PaintOnly`), root doc scroll (`CompositeOnly`, 0 relayouts), `<a href>` click, redirects, stale navigation discard |
| `helix-window` | Unit tests (`src/`) | 2 | 0 | `winit` key/modifier/wheel inversion mapping, `RGBA8 → 0x00RRGGBB` conversion |
| `helix-browser` | Unit + CLI integration | 17 | 0 | 10 unit + 7 CLI integration incl. 17/17 `self-check` and `navigate about:blank` / blocked `javascript:` |

## 2. Security & Limit Enforcement Matrix

| Control | Test Coverage | Status |
|---------|---------------|--------|
| Mandatory TLS 1.2/1.3 cert verification | `https_verifies_ca_and_hostname_strictly` (untrusted CA rejected, matching CA accepted) | Verified |
| TLS hostname SAN check | `https_verifies_ca_and_hostname_strictly` (`wrong.example.test` rejected) | Verified |
| Unsafe scheme rejection (`javascript:`, `data:`, `file://` default) | `security::tests::*`, `hostile_urls_and_blocked_schemes_render_safe_error_pages` | Verified |
| `file://` path-traversal guard (`../`) | `security::tests::file_policy_blocks_path_traversal` | Verified |
| Remote HTTP → `file://` redirect/subresource block | `http_redirects_loop_limit_and_security_block` | Verified |
| Bounded redirect hops | `max_redirects = 3` stops `/loop` | Verified |
| Body/header/CSS/document size limits | `http_oversized_timeout_cancel_and_concurrent_wakeup`, `all_network_limits_are_enforced` | Verified |
| Request timeout & cooperative cancel | `http_oversized_timeout_cancel_and_concurrent_wakeup` | Verified |
| Stale navigation isolation (`NavigationId`) | `stale_navigation_response_never_overwrites_newer_document` | Verified |
| HTML-escaped error pages | `address_bar_editing_and_error_page_escape_html` | Verified |
| Chrome UI / Web Content clip isolation | Hard `PushClip` fence + visual verification on `helix_phase8_browser_window.png` | Verified |

## 3. Real-World Smoke Tests

### 3.1 Local Showcase Interactive Window (`helix open`)
- `file:///.../examples/phase8_showcase/index.html` with `--allow-file-root`
  - `--backend gpu`: `AMD Radeon(TM) Graphics`, `Bgra8Unorm`, `frames=2`, `init_ms=1868.46`, `first_frame_ms=2785.76 ms`.
  - `--backend cpu` (`softbuffer`): `frames=3`, `init_ms=226.68`, `first_frame_ms=301.24 ms`.
- Local HTTP showcase via `window_bench` (`1536×1050`, `scale_factor=1.50`): visually inspected at [helix_phase8_browser_window.png](../phase-8/helix_phase8_browser_window.png) — Chrome UI, Flexbox cards, rounded borders, `opacity: 0.72` compositing layer, Parley text, and nested overflow clipping all render cleanly with no double-gamma washout.

### 3.2 Public HTTPS Smoke Test (`https://example.com`)
- Command: `helix navigate https://example.com --output target/example_com_smoke.png --backend auto`
- Result: `status=Some(200) title='Example Domain' stylesheets=0 css_errors=0 error_page=false`, `Rendered 800x600 (14,986 bytes) backend=Gpu`.
- **Visual observation & fix**: Inside the initial run, `CompositeFrame.clear_color` was dark slate `#0f172a`, causing `example.com`'s default black text (no explicit `background-color` on `<body>`) to render dark-on-dark. Fixed `CompositeFrame.clear_color` to `Color::WHITE` per CSS canvas defaults (while Chrome paints its own dark slate toolbar). Known real-world limitations on `example.com` also remain: missing CSS centering/layout features (`vh`, `@media`, etc.) and no JavaScript execution.

## 4. Known Honest Limitations
- No JavaScript engine (`<script>`, dynamic DOM, `window.fetch`, SPAs deferred to Phase 9+).
- HTTP/1.1 only (`Connection: close`, no keep-alive pool, HTTP/2, HTTP/3, gzip/br decompression, cookies, HTTP cache).
- No image decoding (`<img>`), `@font-face`, `@import`, or `@media` / `@supports` evaluation yet.
- Same-document `#fragment` scrolling is detected and skipped safely; anchor scrolling and `hashchange` are not yet implemented.
- Exact source-order interleaving of `<link rel="stylesheet">` and inline `<style>` tags is approximated (linked author sheets apply before `<style>` elements).
- Single-tab Chrome UI (minimalist custom toolbar, no tabs/bookmarks/text selection/clipboard).
- No full Same-Origin Policy or multi-process renderer sandbox yet (planned Phase 11+).
