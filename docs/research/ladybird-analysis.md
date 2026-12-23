# Ladybird Browser Engine Analysis

- **Access Date**: 2026-12-23
- **Sources**:
  - `https://github.com/LadybirdBrowser/ladybird`
- **Inspection Scope**: Official repository documentation and architectural summaries (not a full local source-code audit).

## Role in Helix Engine

**Architectural reference only.** Helix shares Ladybird's philosophy of building an independent, standards-first browser from scratch, implemented in Rust instead of C++.

## Core Library Decomposition

- **LibWeb**: Core web rendering engine implementing HTML, DOM, CSS, SVG, layout, and painting.
- **LibJS**: Independent ECMAScript engine featuring lexer, parser, AST, bytecode compiler, interpreter, custom garbage collector, and an evolving optimizing JIT pipeline.
- **LibGfx**: Low-level 2D graphics, text rendering, and image decoding library.
- **LibHTTP / Network Stack**: Isolated HTTP networking separated from page rendering.
- **LibCore & LibIPC**: Cross-platform OS abstractions, event loops, and typed IPC serialization.
- **Supporting Libraries**: `LibWasm`, `LibCrypto` / `LibTLS`, and `LibMedia`.

## Multi-Process & Sandbox Architecture

Ladybird isolates untrusted content and parsers behind strict process boundaries orchestrated by a central **Hub** process (`ladybird-hub`), because sandboxed workers cannot spawn child processes themselves:

- **UI Process (`ladybird`)**: Window chrome, tabs, toolbars, and user interaction.
- **WebContent (`ladybird-render`)**: Runs `LibWeb` and `LibJS` per top-level site / cross-site frame (site isolation).
- **Compositor (`ladybird-gpu`)**: Aggregates scenes and communicates with the GPU so UI/hover/animations stay responsive even when a page's main JS thread stalls.
- **RequestServer (`ladybird-net`)**: Out-of-process HTTP/DNS fetching scoped per session and top-level site.
- **ImageDecoder (`ladybird-image`)**: Parses untrusted image formats outside the rendering engine to neutralize historical memory-corruption attack surfaces.
- **Media / Audio / Video Servers**: On-demand helper processes for media decoding and audio routing.

OS sandboxing leverages native primitives: Linux (`seccomp`, `Landlock`) and macOS (`Seatbelt`).

## Takeaways for Helix Engine

1. **Adopt conceptually**: Incremental, WPT-driven standards development; clean `WebContent` / `RequestServer` / `ImageDecoder` / `Compositor` process isolation (Phase 11); independent JS bytecode VM (`helix-js`, Phase 8).
2. **Diverge deliberately**: Rust gives Helix compile-time memory safety and thread-safety guarantees in the parser, DOM, CSS, layout, and VM layers from day one—complementing, rather than replacing, OS process sandboxing.
