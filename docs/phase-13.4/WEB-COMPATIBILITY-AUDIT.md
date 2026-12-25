# Phase 13.4 — Complete Web Compatibility Audit (Milestone 13.4.0)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.4-web-compatibility` (from Phase 13.3 HEAD `2e5fb89`)  
**Engine:** Servo `=0.9.0` (multiprocess `-M`, zero-capability Windows `AppContainer`, `msvc 1.99.1`)  
**Hardware:** `12th Gen Intel(R) Core(TM) i5-12500H`, `7.63 GB` RAM, Windows 11 Build `26300`, `RTX 3050 Laptop / Intel UHD`

> **Classification Rule:** No feature is marked `SUPPORTED` merely because a type or WebIDL file exists in source. Features lacking live behavioral execution in this baseline audit are marked `NOT VERIFIED` until tested in Milestones `13.4.1–13.4.7`.

---

## 1. Architecture Diagram

```mermaid
flowchart TD
    Shell["Helix Browser Shell (helix-servo-shell, #![forbid(unsafe_code)])"]
    Nav["HelixNavigationGate (SchemePolicy, URL validation)"]
    Policy["Origin / Site Policy (Opt-A ProcessSiteKey — AUDIT TARGET)"]
    Const["Servo Constellation (servo-constellation-0.9.0 patch)"]
    Spawner["HelixAppContainerSpawner (AppContainer Low IL 0x1000, 0 Caps, Job Object)"]
    Renderer["Renderer Process (ScriptThread + DOM + Layout)"]
    DOM["DOM / HTML / Events (servo-script-0.9.0)"]
    JS["SpiderMonkey JS VM + Event Loop (mozjs)"]
    WebAPIs["Web APIs (Fetch, Observers, Storage, WebSocket)"]
    Render["Shared SoftwareRenderingContext (CPU WebRender readback)"]
    Net["Browser Network Stack (servo-net: hyper + rustls aws-lc-rs)"]

    Shell --> Nav
    Nav --> Policy
    Policy --> Const
    Const --> Spawner
    Spawner --> Renderer
    Renderer --> DOM
    DOM --> JS
    JS --> WebAPIs
    WebAPIs -->|"Exact-SID Named Pipe + Broker-Pull IPC"| Net
    Renderer -->|"DisplayList"| Render
    Render --> Shell
```

---

## 2. Baseline Compatibility Matrix (Pre-Phase 13.4 Fixes)

| Domain | Feature | Status | Evidence / Source Path |
|---|---|---|---|
| **HTML & DOM** | HTML5 parsing & DOM tree | `SUPPORTED` | Loads `example.com`, `iana.org`, `wikipedia.org`, `discord.com`, `google.com` |
| **HTML & DOM** | `getBoundingClientRect()` / `getClientRects()` | `NOT VERIFIED` | Present in `Element.webidl:103-105`; live test queued (`13.4.5`) |
| **HTML & DOM** | `Document.visibilityState` / `Document.hidden` / `visibilitychange` | `NOT VERIFIED` | Implemented in `servo-script-0.9.0/dom/document/document.rs:5532,7568,7573` |
| **HTML & DOM** | `Element.checkVisibility()` | `UNSUPPORTED` | Absent from `Element.webidl` and `servo-script-0.9.0`; observed missing on real sites |
| **CSS & Layout** | Core CSS / Flexbox / Grid / positioning | `PARTIALLY SUPPORTED` | Real sites render, but 8 CSS prefs default `false` (`aspect-ratio`, `backdrop-filter`, `columns`, `container-queries`, `ellipse-corners`, `font-variations`, `writing-mode`) |
| **CSS & Layout** | `dom_adoptedstylesheet_enabled` | `UNSUPPORTED` *(pref off)* | `servo-config-0.9.0/prefs.rs:453` defaults `false` |
| **CSS & Layout** | `dom_fontface_enabled` | `UNSUPPORTED` *(pref off)* | `servo-config-0.9.0/prefs.rs:471` defaults `false` |
| **CSS & Layout** | `dom_visual_viewport_enabled` | `UNSUPPORTED` *(pref off)* | `servo-config-0.9.0/prefs.rs:540` defaults `false` |
| **Observers** | `IntersectionObserver` / `IntersectionObserverEntry` | `UNSUPPORTED` *(pref off)* | Real 1,180-line impl exists (`intersectionobserver.rs`), but `dom_intersection_observer_enabled = false` (`prefs.rs:483`); causes `ReferenceError` on `github.com` |
| **Observers** | `ResizeObserver` | `NOT VERIFIED` | Present in `dom/resizeobserver/`; live test queued (`13.4.5`) |
| **Observers** | `MutationObserver` | `NOT VERIFIED` | Present in `MutationObserver.webidl`; live test queued (`13.4.5`) |
| **JS & Scheduling** | ECMAScript + JIT + Wasm | `SUPPORTED` | `js_baseline_jit`, `js_ion`, `js_wasm` enabled; `js_mem_gc_compacting_enabled = false` (Servo `#47577`) |
| **JS & Scheduling** | `requestIdleCallback` / `IdleDeadline` | `UNSUPPORTED` | Absent from `Window.webidl` and `webidls/` |
| **JS & Scheduling** | `requestAnimationFrame` / Timers / Promises | `NOT VERIFIED` | Live test queued (`13.4.5` & `13.4.7`) |
| **Network** | HTTPS / TLS 1.2 & 1.3 (`rustls` + `aws-lc-rs`) | `SUPPORTED` | Loads HTTPS sites; `dns`/`tcp`/`tls` verified via curl and Servo |
| **Network** | HTTP/2 (`ALPN_H2`) | `PARTIALLY SUPPORTED` | Configured in `servo-net-0.9.0/connector.rs:43,205`; `set_happy_eyeballs_timeout(None)` (`connector.rs:56`) |
| **Network** | `network_max_content_length` | `NOT VERIFIED` | Pref defaults `5 MiB` (`prefs.rs:619`) |
| **Network** | `https://www.iana.org/domains/reserved` (`-M`) | `PARTIALLY SUPPORTED` *(flaky vs prior report)* | Completed cleanly in Phase 13.4 repro (`2026-12-24`, `status=complete`, `first_render_ms=369 ms`, `AppContainer PID=16360`); redirect `/domains/example` also `complete` in `1.89 s`; Phase 13.2 observed hangs — requires 5× repeat audit (`13.4.3`) |
| **Network** | `https://github.com/` (`-M`) | `BROKEN` *(timeout at `head_parsed`)* | Reaches `head_parsed` at 28s (`first_render_ms=28039`), logs 3× `IntersectionObserver is not defined` console errors (`13.4.3`, `13.4.4`) |
| **Storage & Security** | `document.cookie` / `localStorage` / `sessionStorage` | `NOT VERIFIED` | Modules exist in `servo-net` / `servo-storage`; live SOP test queued (`13.4.1`) |
| **Storage & Security** | `IndexedDB` | `UNSUPPORTED` *(pref off)* | `dom_indexeddb_enabled = false` (`prefs.rs:482`) |
| **Storage & Security** | `CookieStore` / `Permissions` | `UNSUPPORTED` *(pref off)* | `dom_cookiestore_enabled = false`, `dom_permissions_enabled = false` |
| **Isolation** | **Opt-A Process Reuse Key** | **`BROKEN` (SECURITY DEFECT)** | `constellation.rs:577,1013` keys `site_event_loops` by `(bool, Host)` from `registered_domain_name()` — **strips scheme and port**, allowing `http://` + `https://`, `:80` + `:8443`, and `blob:` URLs to share one renderer! **Must fix in `13.4.1`.** |
| **Isolation** | `BrowsingContextGroup::event_loops` | **`PARTIALLY SUPPORTED` (SECURITY GAP)** | Keyed by `Host` only (`constellation.rs:277`), lacking scheme/port separation for cross-scheme/port iframes in one tab |
| **Isolation** | COOP (`Cross-Origin-Opener-Policy`) / `Origin-Agent-Cluster` | `UNSUPPORTED` | Zero hits in `servo-net-0.9.0` and `servo-constellation-0.9.0` |
| **Isolation** | Zero-capability Windows `AppContainer` (`-M`) | `SUPPORTED` | Verified `Low IL 0x1000`, `Caps=0`, `InJob`, `StrictHandle`, `NoChildProc` |
| **Stability** | Job Object Memory Limit (`256 MiB`) | `PARTIALLY SUPPORTED` | Hard-caps runaway renderers (`capability.rs:36`), but shared `google.com` renderer hit `4.78 MB` alloc cap and respawned (`13.4.2`) |
| **Media** | Audio / Video codecs | `UNSUPPORTED` | Dummy media backend (`G6` deferred) |

---

## 3. Priority Order for Phase 13.4

1. **P0 (Security — `13.4.1`):** Fix Opt-A `ProcessSiteKey` to strictly include `(scheme, site_host, port)` restricted to `http`/`https` tuple origins (excluding `blob:`, `data:`, `file:`, `about:blank`, `about:srcdoc`, sandboxed, opaque origins) AND update `BrowsingContextGroup::event_loops`. Verify with unit + live multi-origin SOP tests.
2. **P1 (Stability — `13.4.2`):** Measure peak commit under `256 MiB` Job Object across 8 workloads and right-size shared-site renderer budget without weakening containment.
3. **P1 (Navigation — `13.4.3`):** Root-cause `github.com` `head_parsed` stall and repeat-test `iana.org` with resource tracing.
4. **P1 (Web APIs — `13.4.4–13.4.5`):** Enable upstream `dom_intersection_observer_enabled` + evaluate safe CSS/DOM prefs (`adoptedstylesheet`, `fontface`, `visual_viewport`, `aspect_ratio`, `container_queries`, `backdrop_filter`, `indexeddb` under AppContainer).
5. **P2 (Validation — `13.4.6–13.4.10`):** Real-world 7-site suite, WPT-derived suite, performance & security regressions, GNU/MSVC quality gates.
