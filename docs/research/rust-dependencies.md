# Rust Dependencies & Licensing Evaluation

- **Access Date**: 2026-12-23
- **Sources**: Official crates.io metadata queried on `2026-12-23`.
- **Policy**: `helix-core` and `helix-browser` have **zero third-party dependencies in Phase 1**. Core browser algorithms (HTML parser, DOM, CSS parser, style cascade, layout, JS VM) are implemented independently (see ADR-0003 & ADR-0004).

## Evaluation Criteria

Every candidate crate is evaluated on:
1. Maintenance status & ecosystem adoption.
2. License compatibility (`MIT`, `Apache-2.0`, `BSD-3-Clause`, `ISC` preferred; `MPL-2.0` flagged for explicit review).
3. Security posture & `unsafe` footprint.
4. Compilation cost & memory overhead (critical on 8 GB RAM host).
5. Alignment with Helix's independence goals.

## Candidate Dependency Matrix

| Crate | Observed Version | License | Architectural Role | Helix Classification | Notes / Rationale |
|-------|------------------|---------|--------------------|----------------------|-------------------|
| `wgpu` | `31.0.x` | `MIT OR Apache-2.0` | Cross-platform GPU abstraction (WebGPU/Vulkan/DX12/Metal/GLES) | **Adopted (Phase 7, isolated in `helix-gpu`)** | Encapsulated strictly inside `helix-gpu` (ADR-0020); MSRV `1.87.0`; no extra runtime crates (`pollster`/`bytemuck`). |
| `rquickjs` | `0.15.0` | `MIT` | Safe Rust bindings to QuickJS-NG ECMAScript engine | **Adopted (Phase 9, isolated in `helix-js`)** | `default-features = false, features = ["std", "array-buffer"]` (no `rust-alloc`); prebuilt `x86_64-pc-windows-gnu` bindings; hard heap/stack/interrupt caps (ADR-0029). |
| `boa_engine` | `0.22.0` | `Unlicense OR MIT` | Pure-Rust ECMAScript VM | **Alternative (Rejected Phase 9)** | No hard JS heap limit in `boa_gc` and no wall-clock/external `AtomicBool` interrupt callback; heavy ICU/Temporal dep tree (ADR-0029). |
| `v8` | `158.1.0` | `MIT` | Rust bindings to Google V8 (`rusty_v8`) | **Rejected (Phase 9)** | No official `x86_64-pc-windows-gnu` support (MSVC-only); 30–50+ MB binary overhead; tens of MB baseline RAM per Isolate (ADR-0029). |
| `tiny-skia` | `0.12.0` | `BSD-3-Clause` | Pure-Rust 2D software path rasterizer | **Rejected (Phase 6)** | Helix implements an independent `#![forbid(unsafe_code)]` CPU software rasterizer directly against CSS geometry specs (ADR-0019). |
| `cosmic-text` | `0.19.0` | `MIT` | Pure-Rust text shaping, BiDi, font fallback, layout | **Alternative (Deferred)** | Editor/terminal oriented (`fontdb`/`ttf-parser`/`harfrust`/`swash`); `parley` preferred for web inline boxes (ADR-0014, ADR-0018). |
| `parley` | `0.14.0` | `MIT OR Apache-2.0` | Rich text layout & shaping (`fontique`/`skrifa`/`harfrust`/`ICU4X`) | **Adopted (Phase 6 — `helix-paint`)** | Encapsulated behind `ParleyTextShaper` adapter (ADR-0018); MSRV `1.96`, compatible with `rustc 1.100.1`. |
| `swash` | `0.2.11` | `MIT OR Apache-2.0` | Pure-Rust glyph outline scaling & anti-aliased rasterization | **Adopted (Phase 6 — `helix-paint`)** | Encapsulated inside `ParleyTextShaper` to rasterize shaped glyphs to alpha coverage masks (ADR-0018). |
| `png` | `0.18.1` | `MIT OR Apache-2.0` | Pure-Rust PNG encoder & decoder (image-rs, OSS-Fuzz tested) | **Adopted (Phase 6 — `helix-paint`)** | Encapsulated inside `helix-paint::png_codec` for headless PNG export & round-trip decoding (ADR-0019); MSRV `1.73`. |
| `winit` | `0.30.13` | `Apache-2.0` | Cross-platform windowing & input events | **Adopted (Phase 8 — `helix-window`)** | Standard Rust windowing layer (`ApplicationHandler`, `ControlFlow::Wait`, `raw-window-handle 0.6`) isolated in `helix-window` (ADR-0026). |
| `softbuffer` | `0.4.8` | `MIT OR Apache-2.0` | Zero-GPU framebuffer presentation to `winit` windows | **Adopted (Phase 8 — `helix-window`)** | Pure-CPU fallback presenter fed by `SoftwareRasterizer` with zero `wgpu` dependency (ADR-0026). |
| `tokio` | `1.54.2` | `MIT` | Async I/O runtime | **Deferred (Phase 10+)** | Phase 8 uses a bounded `std::thread` worker pool to minimize compile cost & memory overhead (ADR-0025). |
| `hyper` | `1.13.1` | `MIT` | HTTP/1.1 & HTTP/2 protocol implementation | **Deferred (Phase 10+)** | Phase 8 uses a small independent HTTP/1.1 client over `TcpStream` + `rustls` (ADR-0025). |
| `rustls` | `0.23.x` stable | `Apache-2.0 OR ISC OR MIT` | Memory-safe TLS 1.2/1.3 | **Adopted (Phase 8 — `helix-network`)** | Configured with `default-features = false, features = ["ring", "std", "tls12"]` for clean `x86_64-pc-windows-gnu` builds (ADR-0025). |
| `rustls-pki-types` | `1.x` | `MIT OR Apache-2.0` | Shared X.509/ServerName types for `rustls` | **Adopted (Phase 8 — `helix-network`)** | Zero-logic PKI type definitions required by `rustls 0.23` (ADR-0025). |
| `webpki-roots` | `1.x` | `CDLA-Permissive-2.0` | Mozilla root CA trust bundle | **Adopted (Phase 8 — `helix-network`)** | Cross-platform root CA verification with zero OpenSSL dependency (ADR-0025). |
| `rcgen` | `0.14.x` | `MIT OR Apache-2.0` | Local test certificate generation | **Dev-only (Phase 8 — `helix-network`)** | Configured with `default-features = false, features = ["ring"]` for real local HTTPS verification tests. |
| `quinn` | `0.11.12` | `MIT OR Apache-2.0` | QUIC transport implementation | **Candidate (Phase 10+)** | For HTTP/3 support once HTTP/1.1 & HTTP/2 are stable. |
| `h3` | `0.0.7` / `0.0.8` | `MIT` | Async HTTP/3 over QUIC | **Deferred (Phase 10+)** | Pre-1.0 / experimental; re-evaluate stability when implementing HTTP/3. |
| `url` | `2.5.9` | `MIT OR Apache-2.0` | WHATWG URL parsing | **Adopted (Phase 8 — `helix-network`)** | Battle-tested WHATWG URL parsing, normalization, and relative resolution (ADR-0025). |
| `rusqlite` | `0.44.0` | `MIT` | SQLite bindings | **Candidate (Phase 10+)** | Cookie jar, history, and persistent storage (`helix-storage`). Check GNU bundling before adoption. |
| `ipc-channel` | `0.23.2` | `MIT OR Apache-2.0` | OS-level typed IPC channels (Servo ecosystem) | **Candidate (Phase 11)** | Evaluate Windows backend maturity vs named pipes / custom framed IPC. |
| `criterion` | `0.8.2` | `MIT OR Apache-2.0` | Statistical benchmarking harness (dev-dep only) | **Candidate (Phase 2)** | Dev-only dependency for parser/layout throughput benchmarks; Phase 1 uses pure `std` timing. |
| `html5ever` | `0.39.0` | `MIT OR Apache-2.0` | Servo HTML5 parser | **Reference Only** | Per ADR-0004, Helix builds an independent `helix-html` parser directly from WHATWG spec. |
| `cssparser` | `~0.34.0` | `MPL-2.0` | Servo CSS tokenizer/parser | **Reference Only (Rejected for Core)** | Per ADR-0004/ADR-0010 + MPL-2.0 review, Helix builds independent `helix-css`. |
| `selectors` | `~0.25.0` | `MPL-2.0` | Servo/Stylo selector matching crate | **Reference Only (Rejected for Core)** | Per ADR-0010, coupled to Stylo trait model + MPL-2.0; Helix builds independent selectors & matcher. |
| `lightningcss` | `~1.x` | `MPL-2.0` | CSS parser/bundler/minifier | **Reference Only (Rejected for Core)** | Heavy dependency tree + MPL-2.0; built for bundling/minification rather than browser engine runtime. |
| `phf` | `0.11.x` | `MIT` | Compile-time perfect hash maps | **Not Adopted** | Static sorted slice + `binary_search_by` provides O(log 148) CSS named-color lookup with zero proc-macro cost. |
| `stylo` | *(workspace)* | `MPL-2.0` | Gecko/Servo CSS style engine | **Reference Only (Rejected)** | Tightly coupled engine subsystem; violates Helix independence goals. |
| `taffy` | `0.4.x`+ | `MIT` | Standalone Flexbox/Grid layout library | **Reference Only (Rejected for Core)** | Layout engine is a core Helix subsystem (`helix-layout`) implemented independently. |

## Current Active Dependencies (Phase 6)

| Crate | External Dependencies |
|-------|-----------------------|
| `helix-core` | **None** (pure `std`) |
| `helix-events` | **None** (pure `std`) |
| `helix-html` | **None** (pure `std` + local `helix-core`) |
| `helix-dom` | **None** (pure `std` + local `helix-core`, `helix-events`, `helix-html`) |
| `helix-css` | **None** (pure `std` + local `helix-core`) |
| `helix-style` | **None** (pure `std` + local `helix-core`, `helix-css`, `helix-dom`, `helix-html`) |
| `helix-layout` | **None** (pure `std` + local `helix-core`, `helix-css`, `helix-dom`, `helix-html`, `helix-style`) |
| `helix-paint` | `parley = "0.14"`, `swash = "0.2"`, `png = "0.18"` (+ local `helix-core`, `helix-css`, `helix-style`, `helix-layout`) |
| `helix-browser` | **None** directly (+ local `helix-core`, `helix-events`, `helix-html`, `helix-dom`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`) |

## Vendored Test Fixtures (Non-Runtime)

| Fixture Suite | Upstream / Commit | License | Location |
|---------------|-------------------|---------|----------|
| `html5lib-tests` (tokenizer `.test`, 14 files) | `https://github.com/html5lib/html5lib-tests` (`c5495c539ca8a79c3c5107f5f14010bcff9a35d5`) | MIT | `tests/fixtures/html5lib-tests/tokenizer/` |
| WPT `html/syntax/parsing` (`.dat`, 62 files) | `https://github.com/web-platform-tests/wpt` (`7ac20d36f2ea5ee9eecc9c6d3f8232bf57b4d191`) | WPT / BSD-3-Clause | `tests/fixtures/html5lib-tests/tree-construction/` |
