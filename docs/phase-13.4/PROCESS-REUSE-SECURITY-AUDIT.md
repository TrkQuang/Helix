# Phase 13.4 — Opt-A Process Reuse Security Audit & Fix (Milestone 13.4.1)

**Date:** 2026-12-24  
**Branch:** `feature/phase-13.4-web-compatibility`  
**Patch:** `crates/helix-servo-shell/patches/servo-constellation-0.9.0/constellation.rs` + `.diff`  
**Live Test Suite:** `crates/helix-servo-shell/tests/origin_isolation_sop.rs`  
**Result:** **CRITICAL DEFECT FOUND & FIXED — 4/4 LIVE `-M` AppContainer SOP TESTS PASS**

---

## 1. Critical Defect Found in Phase 13.3 Opt-A

In Phase 13.3 (`c3e2c81`), `Constellation::site_event_loops` was keyed by `(is_private, Host)` where `Host` came from `net_traits::pub_domains::registered_domain_name(&load_data.url)` (`servo-net-traits-0.9.0/pub_domains.rs:197-205`):

```rust
pub fn registered_domain_name(url: &ServoUrl) -> Option<Host> {
    match url.origin() {
        ImmutableOrigin::Tuple(_, Host::Domain(domain), _) => {
            Some(Host::Domain(String::from(reg_suffix(&domain))))
        },
        ImmutableOrigin::Tuple(_, ip, _) => Some(ip),
        ImmutableOrigin::Opaque(_) => None,
    }
}
```

This **stripped both `scheme` and `port`** and **unwrapped `blob:` URLs** to their embedded origin's host! As a result:

1. `http://example.com` and `https://example.com` shared one renderer process (violating WHATWG Schemeful Site Isolation).
2. `https://example.com:443` and `https://example.com:8443`, as well as `http://127.0.0.1:P1` and `http://127.0.0.1:P2`, shared one renderer process.
3. `blob:https://example.com/...` and `blob:http://example.com/...` returned `Some(Host("example.com"))` and could enter `site_event_loops`.
4. `BrowsingContextGroup::event_loops` (`constellation.rs:277`) was also keyed by `Host` only, lacking scheme/port separation for cross-scheme or cross-port iframes inside a single tab.

---

## 2. Security Concept Distinctions & Servo `0.9.0` Coverage

| Concept | Definition | Servo `0.9.0` + Helix Status |
|---|---|---|
| **Origin** | `(scheme, host, port)` tuple or opaque nonce (RFC 6454 / HTML) | Enforced in `ScriptThread` SOP checks, storage, CORS, `postMessage` |
| **Site** | Historically `(eTLD+1)` or `(scheme, eTLD+1)` | `net_traits::pub_domains::Site` exists (`scheme + reg_suffix`) |
| **Schemeful Site** | `(scheme, registrable domain)` (`https://a.com` ≠ `http://a.com`) | Now enforced for process reuse via `ProcessSiteKey` |
| **Registrable Domain / eTLD+1** | Public Suffix List suffix + 1 label (`reg_suffix()`) | Implemented in `servo-net-traits-0.9.0/pub_domains.rs` |
| **Browsing Context** | Environment owning a `Document` / `Window` (tab or iframe) | `BrowsingContext` in `servo-constellation` |
| **Agent Cluster** | Set of same-site browsing contexts that can synchronously access each other (e.g. via `document.domain`) | Approximated by `EventLoop` per `ProcessSiteKey` |
| **Renderer Process** | OS process hosting one `ScriptThread` `EventLoop` under `-M` | Keyed by `(is_private, ProcessSiteKey)` |
| **AppContainer Boundary** | Windows kernel sandbox (`Low IL 0x1000`, `Caps=0`, `Job`, `StrictHandle`, `NoChildProc`) | Active on every renderer; **NOT** a substitute for Site Isolation (a shared renderer shares memory space among contexts inside it) |
| **COOP / Origin-Agent-Cluster** | HTTP headers forcing BCG swap / origin-keyed agent cluster | **UNSUPPORTED** in Servo `0.9.0` (zero hits in `servo-net` / `servo-constellation`) |

---

## 3. Fix Implemented: Strict `ProcessSiteKey`

Replaced `Host` with `ProcessSiteKey` in both `Constellation::site_event_loops` and `BrowsingContextGroup::event_loops`:

```rust
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ProcessSiteKey {
    scheme: String,  // Strictly "http" or "https"
    site_host: Host, // eTLD+1 registrable domain via reg_suffix() or exact IP
    port: u16,       // Effective port (80 / 443 / explicit)
}
```

### Policy Matrix (Enforced by `compute_process_site_key`)

| URL / Context | `ProcessSiteKey` | Cross-Tab Reuse? | Rationale |
|---|---|---|---|
| `https://example.com/` & `https://example.com/page2` | `("https", "example.com", 443)` | **YES** (same `is_private`) | Identical scheme, host, port |
| `https://example.com/` & `https://sub.example.com/` | `("https", "example.com", 443)` | **YES** (same `is_private`) | Same schemeful+port site (`document.domain`-compatible) |
| `https://example.com/` & `http://example.com/` | `https:443` ≠ `http:80` | **NO** | Cross-scheme isolated |
| `https://example.com/` & `https://example.com:8443/` | `:443` ≠ `:8443` | **NO** | Cross-port isolated |
| `http://127.0.0.1:P1/` & `http://127.0.0.1:P2/` | `:P1` ≠ `:P2` | **NO** | Localhost/IP services isolated per port |
| `http://127.0.0.1:P1/` & `http://localhost:P1/` | `127.0.0.1` ≠ `localhost` | **NO** | Distinct host origins |
| `https://example.com/` & `https://example.net/` | `example.com` ≠ `example.net` | **NO** | Cross-site isolated |
| Public tab vs Private tab | `is_private: false` ≠ `true` | **NO** | Included in `site_event_loops` tuple key |
| Sandboxed iframe (`SANDBOXED_ORIGIN_BROWSING_CONTEXT_FLAG`) | `None` | **NO** | Opaque origin, fresh process |
| `about:blank` / `about:srcdoc` | `None` | **NO** | Inherits parent/creator `EventLoop` per HTML spec only; never enters `site_event_loops` |
| `blob:https://example.com/...` / `blob:http://...` | `None` | **NO** | Scheme != `http`/`https`; never enters `site_event_loops` |
| `data:...` / `file:///...` / `javascript:...` | `None` | **NO** | Scheme != `http`/`https`; isolated |

---

## 4. Verification Results (Actual Runs)

### Live `-M` AppContainer Tests (`origin_isolation_sop.rs` — **4/4 PASS**)

| Test | Scenario | Verified Result |
|---|---|---|
| `same_origin_tabs_reuse_single_appcontainer_renderer` | 2 tabs on `http://127.0.0.1:P1/{a,b}` | **`content_process_count = 1`, `sandbox_verified_count = 1`** (reuse preserved!) |
| `cross_port_and_localhost_tabs_get_distinct_appcontainer_renderers` | `127.0.0.1:P1`, `127.0.0.1:P2`, `localhost:P1` | **`content_process_count = 3`, `sandbox_verified_count = 3`** (fixed!) |
| `cross_scheme_http_and_https_get_distinct_appcontainer_renderers` | `http://example.com/` & `https://example.com/` | **`content_process_count = 2`, `sandbox_verified_count = 2`** (fixed!) |
| `sop_dom_postmessage_storage_cookie_and_opaque_iframes` | Same/cross-origin/sandbox/`data:`/`blob:` iframes | **ALL PASS:** `sameDom="SAME_CHILD"`, `xContentDocNull=true`, `xDomErr="SecurityError"`, `parentDom="SecurityError"`, `topDom="SecurityError"`, `xOriginMsg="http://127.0.0.1:P2"`, `wrongTargetReceived=false`, `ls=null`, `ss=null`, `xhostCookie=""`, `xhostLs=null`, `sbParentDom="SecurityError"`, `dataParentDom="SecurityError"`, `blobOk=true` |

> **Honest RFC 6265 Cookie Note:** In `sop_dom_postmessage_storage_cookie_and_opaque_iframes`, `http://127.0.0.1:P2` observed `document.cookie="tok=p1_cookie"` set by `http://127.0.0.1:P1`. Per **RFC 6265 §1**, cookies are scoped by `(domain, path, secure)` and **not** by port — this is standard browser behavior (identical in Chrome/Firefox/Brave), while cross-host (`localhost:P2` vs `127.0.0.1:P1`) returned `document.cookie=""` (fully isolated).

---

## 5. Remaining Upstream Limitations

1. **COOP (`Cross-Origin-Opener-Policy`) and `Origin-Agent-Cluster`:** Not implemented in Servo `0.9.0`.
2. **Same-site subdomains (`https://a.example.com` & `https://b.example.com`):** Still share a process when scheme and port match to remain compatible with `document.domain` and keep 8GB RAM usage low; hardening to strict origin-per-process is tracked for a future opt-in mode.
3. **Private-tab CLI flag:** `is_private` isolation is enforced in `constellation.rs` key `(bool, ProcessSiteKey)`, though `helix-servo.exe` does not yet expose a `--private` CLI flag for end-to-end live private-window automation.
4. **BroadcastChannel cross-origin test:** Covered in `wpt_compat.rs` (Milestone `13.4.5`/`13.4.7`).
5. **Broker-side origin trust:** `Constellation` runs inside the privileged Browser process and computes `ProcessSiteKey` from `LoadData.url` and `creation_sandboxing_flag_set`, not from unvalidated renderer strings.
