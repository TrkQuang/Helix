# Servo Browser Engine Analysis

- **Access Date**: 2026-12-23
- **Sources**:
  - `https://servo.org/`
  - `https://github.com/servo/servo`
- **Inspection Scope**: Official documentation, crate listings, and architectural summaries (not a full local source-code audit).

## Role in Helix Engine

**Architectural reference only.** Helix does NOT embed Servo as a rendering engine or runtime dependency (see `ENGINEERING_DECISIONS.md` ADR-0003).

## High-Level Architecture

Servo is a memory-safe, modular browser engine written in Rust, structured around explicit threads, processes, and message-passing concurrency:

- **Embedder / Main Process**: Owns application windows, input events, and the public embedding API (`ServoBuilder`, `WebView`). Hosts the Constellation and Compositor.
- **Constellation**: Central coordinator managing navigations, frame trees (`<iframe>`), web content process lifecycles, and geometry synchronization.
- **Script Thread(s)**: Hosts the JavaScript runtime (SpiderMonkey), DOM tree, web APIs, and event handlers inside web content boundaries.
- **Stylo (CSS Style Engine)**: Shared with Mozilla Gecko. Uses data parallelism (Rayon) for CSS selector matching and style computation, leveraging Rust's borrowing guarantees to avoid data races.
- **Layout Engine**: Generates box trees and geometry calculations with parallel traversals across flow units.
- **WebRender**: Display-list-based GPU-accelerated renderer and compositor (also used in Firefox). Layout emits high-level display lists; WebRender batches, culls, caches layers, and submits GPU draw calls via surface abstractions (`surfman`).
- **Networking & Storage Crates (`servo-net`, `servo-storage`)**: Isolated HTTP/HTTPS fetching, caching, cookies, and storage subsystems.

## Key Crate Organization Concepts

- Clear separation between coordination (`servo-constellation`), script/DOM (`servo-script`), layout (`servo-layout`), styling (`stylo`, `stylo_atoms`, `stylo_traits`), and graphics (`webrender`, `webrender_api`, `surfman`).
- Interned atoms decouple string representations across HTML/CSS subsystems.
- IPC (`ipc-channel`) separates untrusted content threads/processes from privileged UI/browser coordination.

## Takeaways for Helix Engine

1. **Adopt conceptually**: Strict acyclic crate separation, interned atoms (`helix-core::intern`), immutable display lists decoupling layout from GPU compositing, and message-passing boundaries between script/layout/compositor.
2. **Diverge deliberately**:
   - Helix implements its own HTML5 parser (`helix-html`), CSS3 parser/style engine (`helix-css`/`helix-style`), and independent Rust JavaScript VM (`helix-js`) instead of relying on SpiderMonkey or embedding Stylo/WebRender.
   - Start single-threaded for correctness and low RAM overhead, introducing Rayon-style parallelism only when profiles prove it beneficial.
