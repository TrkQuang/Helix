# Phase 13.4 — IntersectionObserver Report (Milestone 13.4.4)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.4-web-compatibility`  
**Implementation Used:** Upstream Servo `0.9.0` (`servo-script-0.9.0/dom/intersectionobserver/intersectionobserver.rs`, 1,180 lines + `intersectionobserverentry.rs`, wired into `Document` rendering updates). **Zero fake JS shims.**  
**Change:** Enabled `dom_intersection_observer_enabled: true` in `crates/helix-servo-shell/src/engine.rs`.

---

## 1. Automated WPT-Aligned Behavioral Results (`wpt_compat::wpt_intersection_observer_behavior`)

Executed under `helix-servo.exe -M` with zero-capability Windows `AppContainer` (`docs/phase-13.4/data/wpt-results.txt`):

```json
{
  "defined": true,
  "synErr": "SyntaxError",
  "rngErr": "RangeError",
  "initialSeen": true,
  "initialIntersecting": true,
  "initialRatio": 1,
  "hasRects": true,
  "hasTime": true,
  "farSeen": true,
  "farIntersecting": false,
  "rootSeen": true,
  "rootIntersecting": false,
  "takeRecordsLen": 0,
  "unobsOk": true,
  "discOk": true
}
```

| Requirement | Status | Evidence |
|---|---|---|
| `IntersectionObserver` / `IntersectionObserverEntry` exposed | **PASS** | `defined: true` |
| `rootMargin` invalid value throws `SyntaxError` | **PASS** | `synErr: "SyntaxError"` |
| `threshold` out of range (`1.5`) throws `RangeError` | **PASS** | `rngErr: "RangeError"` |
| `observe()` initial delivery & scheduling | **PASS** | `initialSeen: true`, `hasTime: true` |
| `isIntersecting` / `intersectionRatio` (in-viewport & off-screen) | **PASS** | In-view `true / 1`, off-screen `farIntersecting: false` |
| `boundingClientRect` / `intersectionRect` / `rootBounds` | **PASS** | `hasRects: true` |
| Explicit scrollable container `root` + `rootMargin` | **PASS** | `rootSeen: true`, `rootIntersecting: false` |
| `takeRecords()` / `unobserve()` / `disconnect()` | **PASS** | `takeRecordsLen: 0`, `unobsOk: true`, `discOk: true` |
| Real-world impact (`https://github.com/`) | **PASS** | Eliminated 3× `ReferenceError`, load reached **`complete` in `6,733 ms`** (vs stuck `head_parsed` >28s!) |

---

## 2. Honest Upstream Servo `0.9.0` Limitations (`intersectionobserver.rs`)

From direct source audit of `servo-script-0.9.0/dom/intersectionobserver/intersectionobserver.rs`:
1. **Cross-process iframe roots (`lines 553, 565, 765, 1046`):** Cannot traverse cross-`ScriptThread` ancestor documents; `rootBounds` nulling for cross-origin-domain targets is marked `TODO`.
2. **Visibility algorithm (`line 698`):** `trackVisibility` / `isVisible` is currently hardcoded `false` (`TODO: Implement visibility algorithm`).
3. **Transform & `overflow: clip` precision (`lines 506, 524, 537, 1016, 1056, 1064, 1102`):** Uses simplified offset accumulation instead of full matrix composition (`#35767`); `clip-path` and independent x/y `overflow: clip` are pending upstream.
4. **Result:** Meets all core WPT behavior needed by modern websites (including GitHub) with zero crashes and zero fake shims; upstream v2 visibility/cross-origin edge cases remain documented for future Servo upgrades.
