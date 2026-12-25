# Phase 13.4 — Navigation & Network Investigation: GitHub & IANA (Milestone 13.4.3)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.4-web-compatibility`  
**Raw Data:** `docs/phase-13.4/data/github-trace.txt`, `docs/phase-13.4/data/iana-repro-5x.txt`

---

## 1. `https://github.com/` — Root Cause Found & Fixed

### Before Enabling `IntersectionObserver`
- **Phase 13.3 & Phase 13.4 Baseline (`-M` and in-process):**
  - `curl.exe` baseline: `HTTP/1.1 200 OK`, IP `20.205.243.166`, body `532,655 B`, DNS `0.017s`, TCP `0.089s`, TLS `0.157s`, total `0.231s` (network transport was completely healthy).
  - Servo `0.9.0`: stalled at **`status=head_parsed`** past **28,039 ms** (`first_render_ms=28039`), logging:
    ```text
    [tab-1 console.error] Error at https://github.githubassets.com/assets/96683-4e0d0bbb3a2d927d.js:139:7689 IntersectionObserver is not defined
    [tab-1 console.error] Error at https://github.githubassets.com/assets/96683-4e0d0bbb3a2d927d.js:139:7689 IntersectionObserver is not defined
    [tab-1 console.error] Error at https://github.githubassets.com/assets/96683-4e0d0bbb3a2d927d.js:139:7689 IntersectionObserver is not defined
    ```

### Root Cause
Missing **`IntersectionObserver`** (`dom_intersection_observer_enabled = false` in `servo-config-0.9.0/prefs.rs:483`) caused GitHub's asset bundle `96683-4e0d0bbb3a2d927d.js` to throw uncaught `ReferenceError`s during startup, blocking its load-completion lifecycle.

### After Enabling `dom_intersection_observer_enabled = true` (Milestone 13.4.4)
- **Live `--trace-resources` Run (`docs/phase-13.4/data/github-trace.txt`, 215 trace events):**
  - `[TRACE +5269ms]` fetched `chunk-46319-0e2e78a88737b41d.js`
  - `[TRACE +6506ms]` fetched `favicon.ico`
  - **`[TRACE +7181ms] tab-4 status=complete`**, **`first_render_ms = 6,733 ms`**!
  - **Zero** `IntersectionObserver is not defined` console errors!
- No arbitrary timeout workaround was used; activating Servo's real layout-integrated `IntersectionObserver` resolved the issue directly.

---

## 2. `https://www.iana.org/domains/reserved` — 17/17 Repeat Audit

Phase 13.2 previously recorded hangs on `https://www.iana.org/domains/reserved` under `-M` (both with AppContainer and with `--no-sandbox-dev-only`). In Phase 13.4 we executed a systematic 17-run matrix (`docs/phase-13.4/data/iana-repro-5x.txt`):

| Binary / Mode | Runs | Result | `first_render_ms` Range | Wall Time Range |
|---|---:|---|---|---|
| Phase 13.3 Release `-M` AppContainer | 5 | **5/5 `complete`** | `347–468 ms` | `4,245–4,336 ms` |
| Phase 13.3 Release in-process | 5 | **5/5 `complete`** | `266–494 ms` | `2,189–2,378 ms` |
| Phase 13.2 Baseline `-M` AppContainer | 5 | **5/5 `complete`** | `636–1,087 ms` | `4,223–6,677 ms` |
| Phase 13.3 Release 5-tab `-M` AppContainer (incl. IANA) | 1 | **1/1 `complete`** (all 5 tabs) | `2,936 ms` | `3,467 ms` |
| Phase 13.3 Release 1-tab `-M --no-sandbox-dev-only` | 1 | **1/1 `complete`** | `380 ms` | `2,093 ms` |
| `https://www.iana.org/domains/example` redirect `-M` | 1 | **1/1 `complete`** → `/help/example-domains` | `1,890 ms` | `2,340 ms` |

- `curl.exe -4`: `200`, `104.18.24.232`, `8,673 B`, `0.107s`.
- `curl.exe -6`: `200`, `2606:4700::6812:18e8`, `8,673 B`, `0.086s`.
- `LEFTOVER=0` across all 18 runs.

### Root Cause Assessment of Prior Phase 13.2 Hang
1. **Network-layer fragility identified in source:** `servo-net-0.9.0/connector.rs:56` sets `inner.set_happy_eyeballs_timeout(None)` while `www.iana.org` serves dual-stack Cloudflare `A` + `AAAA` records. If IPv6 transiently stalls on a local ISP, Hyper waits the full `network_connection_timeout = 15s` per address rather than racing IPv4/IPv6.
2. **Pre-fix Constellation shutdown race:** Phase 13.2's earlier `5tab_NoSandbox` hang occurred before commit `c35177e` added bounded 2s shutdown handling in `constellation.rs`.
3. **Current Verdict:** `iana.org/domains/reserved` does **not** currently reproduce as a deterministic hang (**17/17 + redirect = 18/18 clean completions**).

---

## 3. Additional Transport Findings (`servo-net-0.9.0/connector.rs`)

- **TLS:** `rustls` + `aws-lc-rs` + `rustls-platform-verifier` (Windows certificate store, strict verification enabled).
- **HTTP/2:** Enabled via `enable_http2()` + `ALPN_H2` (`h2`), `http2_max_header_list_size = 64 KiB`, `pool_max_idle_per_host = 6`.
- **No artificial timeout hack:** `network_connection_timeout = 15s` left untouched.
- **Note:** `network_max_content_length` defaults to `5 MiB` (`prefs.rs:619`), unchanged.
