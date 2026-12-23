# Phase 9 — Repository & JavaScript Engine Baseline Audit

- **Access / Audit Date**: `2026-12-23`
- **Repository**: `https://github.com/TrkQuang/Helix`
- **Working Copy**: `c:\Users\shuut\Documents\HelixEngine`
- **Phase 9 Branch**: `feature/phase-9-javascript` (branched from `main` at `5feabef`, with prerequisite UI redesign commit `4a76d34`)

## 1. Git Branch & Ancestry Audit

| Check | Result |
|---|---|
| `main` HEAD | `5feabef` (`Merge pull request #2 from TrkQuang/feature/phase-8-runtime`) |
| `feature/phase-6-paint` | `d0a1387` (merge-base with `main`: `d0a1387`, **fully merged**) |
| `origin/feature/phase-7-gpu` | `171cd5d` (merge-base with `main`: `171cd5d`, **fully merged** via PR #1 `98730c4`) |
| `origin/feature/phase-8-runtime` | `d3dc8d6` (merge-base with `main`: `d3dc8d6`, **fully merged** via PR #2 `5feabef`) |
| Uncommitted work before Phase 9 | Modern dark Chrome UI & New Tab Page redesign (9 files, preserved on `feature/phase-9-javascript` as prerequisite commit `4a76d34`; `main` untouched at `5feabef`) |
| History rewrites / pushes | **None** — no rebase, reset, cherry-pick, force-push, push, or merge performed |

## 2. Host Toolchain & Hardware

- **OS**: Windows (`x86_64`)
- **CPU / RAM**: 12th Gen Intel Core i5-12500H, 7.63 GB RAM (`.cargo/config.toml` caps `jobs = 2`)
- **Rust**: `rustc 1.100.1 (2026-11-25)`, `cargo 1.100.1 (2026-11-05)`
- **Target**: `stable-x86_64-pc-windows-gnu`
- **C Compiler**: WinLibs MinGW-W64 `gcc 16.2.0` (`x86_64-ucrt-posix-seh`)

## 3. Existing Workspace Crates (13 crates, all `#![forbid(unsafe_code)]`)

1. `helix-core` — Arenas, interning, geometry, colors, security origins, diagnostics, limits (0 external deps)
2. `helix-html` — WHATWG HTML tokenizer & tree builder (0 external deps)
3. `helix-events` — EventTarget, capture/target/bubble dispatch (0 external deps)
4. `helix-dom` — Arena DOM tree, mutations, TreeSink (0 external deps)
5. `helix-css` — CSS Syntax 3, Selectors 4, property registry (0 external deps)
6. `helix-style` — Cascade 5, Bloom-filtered matcher, computed styles, custom properties (0 external deps)
7. `helix-layout` — BoxTree, FragmentTree, BFC, IFC, Flexbox 1, positioning, incremental layout (0 external deps)
8. `helix-paint` — StackingContextTree, DisplayList, CPU rasterizer (`parley 0.14`, `swash 0.2`, `png 0.18`)
9. `helix-gpu` — `wgpu 31` hardware pipelines, glyph atlas, `SurfaceManager` (`wgpu 31`)
10. `helix-network` — URL, security policies, HTTP/1.1 + `rustls` TLS, worker pool (`url 2`, `rustls 0.23`, `rustls-pki-types 1`, `webpki-roots 1`)
11. `helix-runtime` — Lifecycle, history, hit testing, scrolling, `FrameScheduler`, Chrome UI (0 external deps)
12. `helix-window` — `winit 0.30` frameless window, GPU/`softbuffer 0.4` presentation
13. `helix-browser` — CLI & app entrypoint (`open`, `navigate`, `render`, `eval-js` planned)

## 4. Phase 8 Runtime Interfaces Audited for Phase 9

- `helix-runtime::lifecycle::DocumentSession`: holds `nav_id: NavigationId`, `document_id: Option<DocumentId>`, `url: HelixUrl`, `origin: SecurityOrigin`, `cancel: CancellationSource`, `state: DocumentLifecycleState`. Ideal anchor for 1-to-1 `DocumentJsRuntime` ownership and cancellation.
- `helix-runtime::runtime::ActiveDocumentData`: holds `doc: Document`, `html_url`, `stylesheet_sources`, `pending_css`, `styles`, `layout`, `content_display_list`. Will own `js_runtime: Option<DocumentJsRuntime>` and `pending_scripts`.
- `helix-network::loader::ResourceKind`: currently has `Document`, `Stylesheet`, `Font`, `Image`, `Other` — needs additive `ResourceKind::Script` and `NetworkLimits::max_script_bytes`.
- `helix-network::mime::MimeType`: currently checks `is_html`, `is_css`, `is_plain_text` — needs additive `is_javascript` and `.js`/`.mjs` extension mapping.
- `helix-network::security::validate_subresource_url`: already enforces blocking remote `http(s)` → `file://` and unsafe schemes; external `<script src>` must reuse it verbatim.
- `helix-window::app`: uses `ControlFlow::Wait` + `EventLoopProxy<WakeEvent>` — microtask checkpoints run strictly on the main runtime thread after script execution, never on `helix-network` worker threads.
