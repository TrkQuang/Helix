# Chromium Architecture Analysis

- **Access Date**: 2026-12-23
- **Sources**:
  - `https://chromium.googlesource.com/chromium/src/`
  - `https://www.chromium.org/developers/design-documents/multi-process-architecture/`
  - `https://www.chromium.org/Home/chromium-security/site-isolation/`
  - `https://developer.chrome.com/blog/renderingng/`
- **Inspection Scope**: Official Chromium design documentation and RenderingNG guides (not a full local source-code audit).

## Role in Helix Engine

**Architectural and security reference only.** Helix must never embed Chromium, Blink, CEF, or Electron.

## Key Architectural Pillars

### 1. Multi-Process Separation
- **Browser Process**: High-privilege coordinator owning UI, tabs, storage, and process brokering.
- **Renderer Processes**: Sandboxed processes running untrusted web content with no direct access to disk, network, or hardware.
- **Utility / Network / GPU Processes**: Dedicated services separating privilege domains and containing crashes.

### 2. Blink & RenderingNG Pipeline
- **Blink** (in Renderer Process) parses HTML/CSS, manages DOM, executes JS (via V8), computes styles/layout, and emits paint records.
- **Compositor Thread (`cc`)** organizes layer trees and handles smooth scrolling/animations decoupled from main-thread JS stalls.
- **Viz (Display Compositor)** aggregates frames across tabs, browser UI, and out-of-process iframes (OOPIFs) and submits them to the GPU/OS display.

### 3. Sandboxing & IPC (Mojo)
- Renderer processes drop OS privileges using platform sandboxes (Windows AppContainer/Job objects, Linux namespaces/`seccomp-bpf`, macOS Seatbelt).
- All communication crosses strict, validated IPC boundaries (Mojo) mediated by privileged processes.

### 4. Site Isolation & Out-of-Process Iframes (OOPIFs)
- Documents from distinct sites never share a renderer process—mitigating Same-Origin Policy logic bugs and speculative-execution side channels (e.g., Spectre).
- Cross-site `<iframe>` subtrees execute in separate renderer processes and are stitched visually by Viz.

## Takeaways for Helix Engine

1. **First-class Security Origins**: `helix-core::origin::SecurityOrigin` models tuple origins and unique opaque origins from Phase 1 so later DOM/Fetch/IPC layers never retrofit origin semantics.
2. **Display-List / Compositor Split**: Mirror RenderingNG's separation between layout, paint records (`helix-paint`), and frame aggregation/compositing (`helix-gpu`).
3. **Phase 11 Site Isolation**: Plan renderer process boundaries around sites rather than tabs only, and keep all untrusted parsing (HTML, CSS, images, JS) outside privileged broker processes.
4. **Defensive Resource Limits**: Enforce explicit depth/node/size ceilings (`helix-core::limits::ResourceLimits`) against hostile payloads before IPC/sandbox infrastructure exists.
