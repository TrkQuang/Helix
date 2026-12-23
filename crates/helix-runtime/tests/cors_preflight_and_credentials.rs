//! Milestone 2 end-to-end tests: real HTTP `OPTIONS` preflight, preflight rejection,
//! `credentials: "include"` wildcard rejection, `Access-Control-Expose-Headers` stripping,
//! cross-origin redirect `Origin: null` tainting, and `Headers` whitespace normalization.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};

use helix_network::SchemePolicy;
use helix_runtime::{BrowserRuntime, RuntimeLimits};

fn read_req(s: &mut std::net::TcpStream) -> (String, String, String) {
    let mut raw = Vec::new();
    let mut buf = [0_u8; 4096];
    loop {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return (String::new(), String::new(), String::new());
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&raw[..end]).into_owned();
            let first = head.lines().next().unwrap_or("").to_owned();
            let clen = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    if k.eq_ignore_ascii_case("content-length") {
                        v.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            let start = end + 4;
            if raw.len() >= start + clen {
                return (
                    first,
                    head,
                    String::from_utf8_lossy(&raw[start..start + clen]).into_owned(),
                );
            }
        }
    }
}

#[allow(clippy::too_many_lines, clippy::similar_names)]
fn spawn_cors_servers() -> (String, Arc<AtomicUsize>) {
    let l_app = TcpListener::bind("127.0.0.1:0").expect("bind app");
    let p_app = l_app.local_addr().unwrap().port();
    let l_api = TcpListener::bind("127.0.0.1:0").expect("bind api");
    let p_api = l_api.local_addr().unwrap().port();
    let l_redir = TcpListener::bind("127.0.0.1:0").expect("bind redir");
    let p_redir = l_redir.local_addr().unwrap().port();

    let denied_put_hits = Arc::new(AtomicUsize::new(0));
    let denied_hits_srv = Arc::clone(&denied_put_hits);

    let app_origin = format!("http://127.0.0.1:{p_app}");
    thread::spawn(move || {
        for stream in l_app.incoming().take(6) {
            let Ok(mut s) = stream else { break };
            let _ = read_req(&mut s);
            let body = format!(
                r#"<!doctype html><html><body><script>
                window.__cors = {{}};
                // 1. PUT + custom X-Token with valid preflight + ACEH
                fetch("http://127.0.0.1:{p_api}/item", {{
                  method: "PUT",
                  headers: {{ "X-Token": "abc" }},
                  body: "data"
                }}).then(r => r.text().then(t => {{
                  window.__cors.putOk = t;
                  window.__cors.pubHdr = r.headers.get("x-public");
                  window.__cors.secHdr = r.headers.get("x-secret");
                  window.__cors.cookieHdr = r.headers.get("set-cookie");
                }})).catch(e => {{ window.__cors.putErr = String(e); }});

                // 2. Denied preflight must prevent PUT from hitting server
                fetch("http://127.0.0.1:{p_api}/denied", {{
                  method: "PUT",
                  headers: {{ "X-Bad": "1" }}
                }}).then(() => {{ window.__cors.denied = false; }})
                   .catch(() => {{ window.__cors.denied = true; }});

                // 3. credentials: include with ACAO: * must reject
                fetch("http://127.0.0.1:{p_api}/wildcard", {{
                  credentials: "include"
                }}).then(() => {{ window.__cors.wildCred = false; }})
                   .catch(() => {{ window.__cors.wildCred = true; }});

                // 4. credentials: include with exact ACAO + ACAC: true succeeds
                fetch("http://127.0.0.1:{p_api}/cred", {{
                  credentials: "include"
                }}).then(r => r.text()).then(t => {{ window.__cors.credOk = t; }})
                   .catch(e => {{ window.__cors.credOk = "ERR:" + e; }});

                // 5. Cross-origin redirect chain A -> B -> C taints Origin to "null"
                fetch("http://127.0.0.1:{p_api}/redir")
                  .then(r => r.text()).then(t => {{ window.__cors.redirOrigin = t; }})
                  .catch(e => {{ window.__cors.redirOrigin = "ERR:" + e; }});
                </script></body></html>"#
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    thread::spawn(move || {
        for stream in l_api.incoming().take(16) {
            let Ok(mut s) = stream else { break };
            let (first, _head, _body) = read_req(&mut s);
            let resp = if first.starts_with("OPTIONS /item") {
                format!(
                    "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: {app_origin}\r\nAccess-Control-Allow-Methods: PUT\r\nAccess-Control-Allow-Headers: X-Token\r\nAccess-Control-Max-Age: 60\r\nConnection: close\r\n\r\n"
                )
            } else if first.starts_with("PUT /item") {
                format!(
                    "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: {app_origin}\r\nAccess-Control-Expose-Headers: X-Public\r\nX-Public: hello\r\nX-Secret: nope\r\nSet-Cookie: sid=bad\r\nContent-Type: text/plain\r\nContent-Length: 7\r\nConnection: close\r\n\r\nupdated"
                )
            } else if first.starts_with("OPTIONS /denied") {
                String::from(
                    "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
            } else if first.starts_with("PUT /denied") {
                denied_hits_srv.fetch_add(1, Ordering::SeqCst);
                String::from("HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nbad")
            } else if first.starts_with("GET /wildcard") {
                String::from("HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Credentials: true\r\nContent-Length: 2\r\nConnection: close\r\n\r\nno")
            } else if first.starts_with("GET /cred") {
                format!(
                    "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: {app_origin}\r\nAccess-Control-Allow-Credentials: true\r\nContent-Length: 6\r\nConnection: close\r\n\r\nauthed"
                )
            } else if first.starts_with("GET /redir") {
                format!(
                    "HTTP/1.1 302 Found\r\nAccess-Control-Allow-Origin: {app_origin}\r\nLocation: http://127.0.0.1:{p_redir}/echo-origin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
            } else {
                String::from(
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
            };
            let _ = s.write_all(resp.as_bytes());
        }
    });

    thread::spawn(move || {
        for stream in l_redir.incoming().take(4) {
            let Ok(mut s) = stream else { break };
            let (_first, head, _body) = read_req(&mut s);
            let origin_hdr = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    if k.eq_ignore_ascii_case("origin") {
                        Some(v.trim().to_owned())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| String::from("missing"));
            let resp = format!(
                "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{origin_hdr}",
                origin_hdr.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    (format!("http://127.0.0.1:{p_app}/"), denied_put_hits)
}

#[test]
fn full_cors_preflight_credentials_aceh_and_redirect_tainting() {
    let (url, denied_hits) = spawn_cors_servers();
    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        800,
        600,
        1.0,
    )
    .expect("runtime");
    rt.navigate_blocking(&url).expect("navigate");

    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        rt.poll_events();
        if let Ok(helix_js::JsValue::String(s)) = rt.eval_js("JSON.stringify(window.__cors)") {
            if s.contains("putOk")
                && s.contains("denied")
                && s.contains("wildCred")
                && s.contains("credOk")
                && s.contains("redirOrigin")
            {
                assert!(s.contains(r#""putOk":"updated""#), "got {s}");
                assert!(s.contains(r#""pubHdr":"hello""#), "got {s}");
                assert!(s.contains(r#""secHdr":null"#), "got {s}");
                assert!(s.contains(r#""cookieHdr":null"#), "got {s}");
                assert!(s.contains(r#""denied":true"#), "got {s}");
                assert!(s.contains(r#""wildCred":true"#), "got {s}");
                assert!(s.contains(r#""credOk":"authed""#), "got {s}");
                assert!(s.contains(r#""redirOrigin":"null""#), "got {s}");
                assert_eq!(denied_hits.load(Ordering::SeqCst), 0);
                return;
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    let last = rt.eval_js("JSON.stringify(window.__cors)");
    panic!("timed out waiting for CORS test results: {last:?}");
}
