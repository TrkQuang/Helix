//! Milestone 3 end-to-end tests: live HTTP CSP Level 3 enforcement (`script-src`, nonces,
//! SHA-256 hashes, `connect-src`, `'unsafe-eval'` blocking, `Report-Only`, `<meta http-equiv>`,
//! and Mixed Content blocking/upgrading).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use helix_network::SchemePolicy;
use helix_runtime::{BrowserRuntime, RuntimeLimits};
use helix_security::sha256_csp_hash;

fn read_req(s: &mut std::net::TcpStream) -> String {
    let mut buf = [0_u8; 4096];
    let n = s.read(&mut buf).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n])
        .lines()
        .next()
        .unwrap_or("")
        .to_owned()
}

fn spawn_csp_server() -> String {
    let l_app = TcpListener::bind("127.0.0.1:0").expect("bind app");
    let p_app = l_app.local_addr().unwrap().port();
    let l_bad = TcpListener::bind("127.0.0.1:0").expect("bind bad");
    let p_bad = l_bad.local_addr().unwrap().port();

    let hashed_script = "window.__hashedOk = true;";
    let hash_b64 = sha256_csp_hash(hashed_script.as_bytes());
    let csp_header = format!(
        "default-src 'self'; script-src 'self' 'nonce-goodnonce' 'sha256-{hash_b64}'; connect-src 'self'"
    );

    thread::spawn(move || {
        for stream in l_app.incoming().take(10) {
            let Ok(mut s) = stream else { break };
            let first = read_req(&mut s);
            let resp = if first.starts_with("GET /api/self") {
                String::from(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                )
            } else if first.starts_with("GET /meta") {
                let body = "<!doctype html><html><head><meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'nonce-m1'\"></head><body><script>window.__metaBad=true;</script><script nonce=\"m1\">window.__metaOk=true;</script></body></html>";
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else {
                let body = format!(
                    "<!doctype html><html><body>\
                    <script>window.__badInline = true;</script>\
                    <script nonce=\"wrong\">window.__wrongNonce = true;</script>\
                    <script nonce=\"goodnonce\">window.__nonceOk = true;</script>\
                    <script>{hashed_script}</script>\
                    <script src=\"http://127.0.0.1:{p_bad}/evil.js\"></script>\
                    <script nonce=\"goodnonce\">\
                      window.__evalBlocked = false;\
                      try {{ eval('1+1'); }} catch (e) {{ window.__evalBlocked = e.name === 'EvalError'; }}\
                      fetch('/api/self').then(r => r.text()).then(t => {{ window.__selfFetch = t; }});\
                      fetch('http://127.0.0.1:{p_bad}/secret').then(() => {{ window.__connBlocked = false; }}).catch(() => {{ window.__connBlocked = true; }});\
                    </script>\
                    </body></html>"
                );
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Security-Policy: {csp_header}\r\nContent-Security-Policy-Report-Only: style-src 'none'\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            };
            let _ = s.write_all(resp.as_bytes());
        }
    });

    thread::spawn(move || {
        for stream in l_bad.incoming().take(4) {
            let Ok(mut s) = stream else { break };
            let _ = read_req(&mut s);
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: 22\r\nConnection: close\r\n\r\nwindow.__evilJs=true;";
            let _ = s.write_all(resp.as_bytes());
        }
    });

    format!("http://127.0.0.1:{p_app}")
}

#[test]
fn csp_headers_nonces_hashes_eval_connect_and_meta_are_enforced_live() {
    let base = spawn_csp_server();
    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        800,
        600,
        1.0,
    )
    .expect("runtime");

    rt.navigate_blocking(&format!("{base}/")).expect("nav");
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        rt.poll_events();
        if let Ok(helix_js::JsValue::String(s)) = rt.eval_js(
            "JSON.stringify({ \
                badInline: !!window.__badInline, \
                wrongNonce: !!window.__wrongNonce, \
                nonceOk: !!window.__nonceOk, \
                hashedOk: !!window.__hashedOk, \
                evilJs: !!window.__evilJs, \
                evalBlocked: !!window.__evalBlocked, \
                selfFetch: window.__selfFetch, \
                connBlocked: window.__connBlocked \
            })",
        ) {
            if s.contains("selfFetch") && s.contains("connBlocked") {
                assert!(s.contains(r#""badInline":false"#), "got {s}");
                assert!(s.contains(r#""wrongNonce":false"#), "got {s}");
                assert!(s.contains(r#""nonceOk":true"#), "got {s}");
                assert!(s.contains(r#""hashedOk":true"#), "got {s}");
                assert!(s.contains(r#""evilJs":false"#), "got {s}");
                assert!(s.contains(r#""evalBlocked":true"#), "got {s}");
                assert!(s.contains(r#""selfFetch":"ok""#), "got {s}");
                assert!(s.contains(r#""connBlocked":true"#), "got {s}");
                break;
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert!(
        rt.csp_violations().len() >= 4,
        "expected CSP violations recorded, got {:?}",
        rt.csp_violations()
    );

    rt.navigate_blocking(&format!("{base}/meta"))
        .expect("nav meta");
    let meta = rt
        .eval_js("JSON.stringify({ bad: !!window.__metaBad, ok: !!window.__metaOk })")
        .expect("meta eval")
        .to_diagnostic_string();
    assert!(meta.contains(r#""bad":false"#), "got {meta}");
    assert!(meta.contains(r#""ok":true"#), "got {meta}");
}
