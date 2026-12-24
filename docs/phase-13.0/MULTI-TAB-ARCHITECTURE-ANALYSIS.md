# Helix Engine — Phase 13.0 Shared Multi-Tab Architecture Analysis

- **Date:** `2026-12-24`
- **Target:** Eliminate Phase 12's 10-window confounding factor and verify true single-window multi-tab resource sharing in **Servo `v0.9.0`**.

---

## 1. Verified Facts — Resource Sharing Matrix in Servo `v0.9.0`

| Resource | Arch A: **1 `Servo`, N `WebView`s** *(Recommended)* | Arch B: **Multiple `Servo` Instances** | Arch C: **1 `Servo` per Tab (Multi-Window)** |
|---|---|---|---|
| **Upstream Servo Support** | **Native** (`ports/servoshell/window.rs`: `WebViewCollection`) | **Discouraged / fragile** (global `ServoMedia`/logging/TLS hooks) | Works as separate processes (Phase 12 baseline) |
| **Browser / Shell Process** | `1` shared process | `1` (shared globals conflict) | `N` duplicate processes |
| **GPU / `RenderingContext`** | **`1` shared context** (zero per-tab VRAM multiply) | `1`–`M` (driver context contention) | **`N` contexts** (measured `1,146.9 MB` VRAM @ 10 windows!) |
| **Constellation / Network / Cookies** | `1` shared (`SiteDataManager`, `NetworkManager`) | Duplicated per instance | `N` isolated duplicates (breaks shared cookies/cache!) |
| **Image & Font Caches** | `1` shared (`servo-fonts`, `image_cache`) | Duplicated | `N` duplicates |
| **Renderer / Script Processes (`-M`)** | Site/pipeline-isolated child procs via `spawn_multiprocess` | Duplicated control threads | `N` full browser + engine stacks |
| **JS Runtime / DOM / Browsing Context** | **Isolated per pipeline/origin** | Isolated | Isolated |
| **IPC Channels & Shared Memory** | `ipc-channel` between Constellation & content procs | Multiple independent IPC meshes | None across tabs |
| **Crash Isolation** | Content crash in `-M` notifies `WebViewDelegate::notify_crashed` without killing shell | Partial (shell still shares process!) | Process-level (heavy RAM) |
| **Windows Sandbox Readiness** | Needs upstream `ContentProcessSpawner` hook (same for all!) | Worse (multiplies unsandboxed procs) | Same unsandboxed gap |
| **Implementation Complexity** | **Low–Medium** (matches `servoshell`) | High (global-state bugs) | Low, but **unacceptable RAM** |

---

## 2. Recommended Target Architecture (Mermaid)

```mermaid
flowchart TD
    Shell["Helix Shell Process (winit 0.30 + Chrome UI + Tabs + History)"]
    Policy["helix-security (Navigation / PNA / Origin Policy Oracle)"]
    Servo["Single Servo Instance (Constellation + Network + Storage + Font/Image Cache)"]
    GPU["Single Shared RenderingContext (WebRender / ANGLE)"]
    WV1["WebView Tab 1 (Active)"]
    WV2["WebView Tab 2 (Throttled Background)"]
    WV3["Tab 3 (Suspended: URL + Scroll State Only)"]
    CP1["Content Process A (Site A) — Target: helix-sandbox AppContainer"]
    CP2["Content Process B (Site B) — Target: helix-sandbox AppContainer"]

    Shell --> Policy
    Policy --> Servo
    Shell --> GPU
    Servo --> WV1
    Servo --> WV2
    Shell --> WV3
    WV1 --> GPU
    WV2 --> GPU
    Servo -->|"ipc-channel"| CP1
    Servo -->|"ipc-channel"| CP2
```

---

## 3. Verified Facts vs Observations vs Hypotheses
- **Verified fact:** `ServoShellWindow` (`ports/servoshell/window.rs`) holds `WebViewCollection` with a comment explicitly stating: *"Currently this is global because every `WebView` shares a `RenderingContext`."*
- **Experimental observation (Phase 12):** Launching 10 separate `servoshell.exe` windows (Arch C) consumed **`2,814.11 MB` Private Commit** and **`1,146.91 MB` Dedicated GPU VRAM** — proving Arch C is completely unviable on 8 GB laptops.
- **Hypothesis (tested in Milestone 13.0.4/13.0.5):** Under Arch A (`servoshell.exe --webdriver`), adding tabs 2–10 inside one window should keep GPU VRAM nearly flat and drastically reduce Private Bytes/tab compared to Arch C.
- **Unresolved question:** Whether `servoshell.exe -M` (multiprocess) supports WebDriver multi-tab cleanly on Windows without crashes or excessive per-process overhead.
