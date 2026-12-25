# Phase 13.4 — Real-World 7-Site Compatibility Report (Milestone 13.4.6)

**Date:** 2026-12-25  
**Binary:** Phase 13.4 MSVC Release `helix-servo.exe` (`114,396,672 B` = `109.10 MB`, `FORBIDDEN_COUNT=0`)  
**Mode:** `-M` multi-process, zero-capability Windows `AppContainer`, `512 MiB` Job cap  
**Script:** `tools/phase13_4_compat.ps1`  
**Raw Data:** `docs/phase-13.4/data/real-world-compat.json` + `shot_*.png`  
**Leftover Processes:** `0`

> **Honesty Rule:** No site is marked `PASS` based on HTTP 200 or `LoadStatus::Complete` alone. Every screenshot was visually inspected alongside DOM/JS probe output.

---

## 1. Compatibility Matrix (7 Websites)

| Site | URL | Load Status | `first_render_ms` | `Private` | Console Errors | OOM | DOM Probe (`links` / `inputs` / `imgs` / `bodyTextLen`) | Visual Inspection (`shot_*.png`) | Honest Verdict |
|---|---|---|---:|---:|---:|---:|---|---|---|
| **Wikipedia** | `https://www.wikipedia.org/` | `complete` | `1,846 ms` | `282.98 MB` | `0` | `0` | `386 / 19 / 7 / 1,242` (`ready="complete"`) | Crisp globe, Latin/Arabic/Persian/Japanese/Chinese/Cyrillic fonts, search bar, language picker | **PASS** |
| **Google** | `https://www.google.com/` | `complete` | `849 ms` | `254.21 MB` | `0` | `0` | `21 / 11 / 7 / 253` (`ready="complete"`) | Search box, Vietnamese buttons, AI chip, footer crisp; **gap:** brand logo not yet painted at instant screenshot capture | **PARTIAL** |
| **GitHub** | `https://github.com/` | `complete` *(was `head_parsed` >28s!)* | `2,272 ms` | `369.60 MB` | `0` *(was 3× `IO` err!)* | `0` | `150 / 31 / 21 / 4,294` (`ready="interactive"`) | Top nav (`Products`, `Developers`, `Search`, `Sign in/up`) & cookie banner crisp; **gap:** main hero body blank at instant capture | **PARTIAL** |
| **Discord** | `https://discord.com/` | `complete` | `7,854 ms` | `250.36 MB` | `0` | `0` | `139 / 1 / 171 / 2,135` (`ready="loading"`) | DOM parsed (`scrollH=7305`), **gap:** blank white at instant headless `paint_active_to_rgba()` capture before hydration | **PARTIAL** |
| **Gmail (Landing)** | `https://workspace.google.com/intl/en-US/gmail/` | `complete` | `1,737 ms` | `287.82 MB` | `0` | `0` | `88 / 3 / 39 / 3,536` (`ready="interactive"`) | Clean hero typography, "Create an account", "For work", gradient icon; minor pill right-edge border artifact; real mailbox requires login | **PARTIAL** *(mailbox: `BLOCKED BY AUTHENTICATION`)* |
| **Facebook** | `https://www.facebook.com/` | `complete` | `4,998 ms` | `531.37 MB` | `0` | `0` | `34 / 4 / 1 / 514` (`ready="complete"`) | Split hero photo, Facebook logo, email/password form, buttons, Meta footer crisp; **gap:** QR code box blank white; feed requires account login | **BLOCKED BY AUTHENTICATION** *(login UI renders cleanly)* |
| **IANA** | `https://www.iana.org/domains/reserved` | `complete` | `1,208 ms` | `194.50 MB` | `0` | `0` | `60 / 0 / 1 / 2,483` (`ready="complete"`) | **Gap:** blank white at instant headless `paint_active_to_rgba()` capture despite full DOM (`scrollH=1451`) | **PARTIAL** *(18/18 navigation runs `complete`, zero hangs)* |

---

## 2. Web API Exposure Verified Live Across All 7 Sites

Every single site reported:
- `hasIO: true` (`IntersectionObserver`)
- `hasRO: true` (`ResizeObserver`)
- `hasVP: true` (`window.visualViewport`)
- `hasAdopted: true` (`document.adoptedStyleSheets`)
- `hasFontFace: true` (`FontFace`)
- `sandbox_verified: 1 / procs: 1` (zero-capability Windows `AppContainer`)
- `console_errors: 0`, `oom_events: 0`

---

## 3. Root-Cause Visual Capture Finding

In headless mode (`crates/helix-servo-shell/src/window.rs`), `paint_active_to_rgba()` calls `wv.paint()` + `rc.read_to_image()` immediately when `LoadStatus::Complete` fires, **without** waiting for Servo's compositor `FrameReady` commit after final layout/font/image decode (unlike `WebView::take_screenshot()`). That explains why `iana.org` and `discord.com` captured blank white frames and `google.com`/`github.com` captured partial first paints despite `console_errors = 0` and full DOM trees. Interactive window mode continues painting continuously on `FrameReady`.

---

## 4. Honest Summary

- **1 / 7 `PASS`:** Wikipedia
- **5 / 7 `PARTIAL`:** Google, GitHub *(huge jump from broken `head_parsed` >28s to `complete` in `2.27s`!)*, Discord, Gmail Workspace landing *(mailbox auth-gated)*, IANA *(no longer hangs!)*
- **1 / 7 `BLOCKED BY AUTHENTICATION`:** Facebook *(login screen renders cleanly except blank QR box; logged-in features not bypassed)*
- **0 / 7 `FAIL`**, **0 crashes**, **0 OOM**, **0 console errors**, **`LEFTOVER=0`**.
