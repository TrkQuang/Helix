# Helix Engine Security Threat Model (Phase 11)

- **Date:** `2026-12-24`

## 1. Threat Actors & Attack Surfaces
1. **Malicious Web Content (Untrusted HTML/CSS/JS):** Attempts XSS, cross-origin data theft via `fetch()`, CSP bypass (`eval()`, inline script), credentialed CORS abuse, `file://` exfiltration, or DoS via infinite loops / memory exhaustion / huge DOM / `document.write()` loops.
2. **Malicious / Redirecting Origin Server:** Attempts HTTP→`file://` redirects, userinfo URL spoofing (`https://good.test@evil.test`), cross-origin redirect origin-confusion, CRLF header injection, oversized responses, or DNS rebinding to `127.0.0.1` / `169.254.169.254` / `192.168.x.x`.
3. **Network MITM:** Attempts TLS downgrade, forged certificate, or active mixed-content injection into HTTPS pages.
4. **Compromised Renderer Worker:** Sends malformed `helix-ipc` frames (bad magic, `u32::MAX` length prefix OOM, unknown tags, trailing bytes), requests unauthorized `file://` or cross-origin resources, or attempts to spawn child processes / escape memory bounds.

## 2. Trust Boundaries & Mitigations

| Boundary | Enforcement Mechanism (Phase 11) |
|---|---|
| Web JS ↔ Browser Network | `validate_js_fetch_request`, forbidden header list, CORS preflight/credentials/ACEH filtering, `Origin: null` redirect tainting, `Set-Cookie` stripping |
| Document ↔ Local Filesystem | `FileAccessPolicy::Disabled` by default, canonicalized root check, remote/`about:blank`→`file://` hard block |
| Public Origin ↔ Private Network | `helix_security::address_space::validate_ip_access` invoked on every resolved `SocketAddr` right before `TcpStream::connect_timeout` (handles IPv4-mapped IPv6 `::ffff:x.x.x.x`) |
| HTTPS ↔ HTTP Transport | `rustls 0.23` + `webpki-roots`, strict hostname/CA validation, Mixed Content blocking & `upgrade-insecure-requests` |
| Untrusted Markup/Script ↔ Document | CSP Level 3 enforcing & report-only policies, `ring::digest` SHA-256/384/512, nonce checks, `eval`/`Function` gate |
| Renderer Worker ↔ Browser Broker | Zero-unsafe `helix-ipc` binary framing with pre-allocation bounds checks, correlation IDs, `BrokerCapabilityGate` |
| Renderer Worker ↔ Host OS | Windows Job Object (`ActiveProcessLimit=1`, `ProcessMemoryLimit`, `KILL_ON_JOB_CLOSE`, UI restrictions), `SetProcessMitigationPolicy` (`ProcessStrictHandleCheckPolicy`, `NoChildProcessCreation`) |

## 3. Residual Risks & Honest Limitations
- **AppContainer / Low-Integrity Full Token Drop:** Full Windows AppContainer profile provisioning and restricting filesystem/WinSock at the OS kernel ACL level require additional platform setup and are honestly reported as `appcontainer_active: false` in `SandboxEnforcementReport`.
- **Single-Process Interactive Window:** The interactive `winit` browser window (`helix open`) still hosts its primary rendering tab in-process during Phase 11 while the brokered out-of-process `helix renderer-worker` establishes and validates the IPC, OS sandbox, and crash-recovery architecture. Full tab-per-process compositing is planned as a subsequent milestone.
- **Public Suffix List:** `registrable_domain` uses a curated PSL subset rather than the full Mozilla PSL database.
- **DNS TOCTOU:** Checking `SocketAddr` immediately before `TcpStream::connect_timeout` prevents DNS rebinding on connect; a dedicated async resolver cache is deferred.
- **Spectre / Side-Channel Mitigations:** Not implemented in Phase 11.
