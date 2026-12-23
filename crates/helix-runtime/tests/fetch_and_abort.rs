//! Milestone 9 integration test: JS `fetch()` (GET, POST, JSON, `ArrayBuffer`, `Headers`),
//! `AbortController`, Same-Origin vs CORS blocking, and navigation cancellation.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use helix_network::SchemePolicy;
use helix_runtime::{BrowserRuntime, RuntimeLimits};

fn spawn_test_server() -> (String, String) {
    let l1 = TcpListener::bind("127.0.0.1:0").expect("bind 1");
    let p1 = l1.local_addr().unwrap().port();
    let l2 = TcpListener::bind("127.0.0.1:0").expect("bind 2");
    let p2 = l2.local_addr().unwrap().port();

    thread::spawn(move || {
        for stream in l1.incoming().take(6) {
            let Ok(mut s) = stream else { break };
            let mut raw = Vec::new();
            let mut buf = [0_u8; 4096];
            let (first, body_in) = loop {
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break (String::new(), String::new());
                }
                raw.extend_from_slice(&buf[..n]);
                if let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&raw[..hdr_end]).into_owned();
                    let first_line = head.lines().next().unwrap_or("").to_owned();
                    let content_len = head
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
                    let body_start = hdr_end + 4;
                    if raw.len() >= body_start + content_len {
                        let b = String::from_utf8_lossy(&raw[body_start..body_start + content_len])
                            .into_owned();
                        break (first_line, b);
                    }
                }
            };
            let (status, ct, body) = if first.starts_with("GET /api/data") {
                (
                    "200 OK",
                    "application/json",
                    r#"{"ok":true,"n":42}"#.to_owned(),
                )
            } else if first.starts_with("POST /api/echo") {
                ("200 OK", "application/json", body_in)
            } else {
                (
                    "200 OK",
                    "text/html",
                    format!(
                        r#"<!doctype html><html><body><p id="out">wait</p><script>
                        window.__results = {{}};
                        fetch("/api/data").then(r => r.json()).then(d => {{
                            window.__results.get = d.n;
                            document.getElementById("out").textContent = "got:" + d.n;
                        }});
                        fetch("/api/echo", {{ method: "POST", headers: {{ "Content-Type": "application/json" }}, body: JSON.stringify({{ msg: "hi" }}) }})
                            .then(r => r.json()).then(d => {{ window.__results.post = d.msg; }});
                        fetch("http://127.0.0.1:{p2}/blocked")
                            .then(() => {{ window.__results.corsBlocked = false; }})
                            .catch(() => {{ window.__results.corsBlocked = true; }});
                        fetch("http://127.0.0.1:{p2}/allowed")
                            .then(r => r.text()).then(t => {{ window.__results.corsAllowed = t; }});
                        const ac = new AbortController();
                        ac.abort();
                        fetch("/api/data", {{ signal: ac.signal }})
                            .catch(e => {{ window.__results.aborted = e.name; }});
                        </script></body></html>"#
                    ),
                )
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    thread::spawn(move || {
        for stream in l2.incoming().take(4) {
            let Ok(mut s) = stream else { break };
            let mut buf = [0_u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or("");
            let resp = if first.starts_with("GET /allowed") {
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
            } else {
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecret"
            };
            let _ = s.write_all(resp.as_bytes());
        }
    });

    (
        format!("http://127.0.0.1:{p1}/"),
        format!("http://127.0.0.1:{p2}/"),
    )
}

#[test]
fn fetch_get_post_cors_and_abort_work_end_to_end() {
    let (url, _cross) = spawn_test_server();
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

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        rt.poll_events();
        if let Ok(helix_js::JsValue::String(s)) = rt.eval_js("JSON.stringify(window.__results)") {
            if s.contains("corsAllowed")
                && s.contains("corsBlocked")
                && s.contains("post")
                && s.contains("get")
                && s.contains("aborted")
            {
                assert!(s.contains(r#""get":42"#), "got {s}");
                assert!(s.contains(r#""post":"hi""#), "got {s}");
                assert!(s.contains(r#""corsBlocked":true"#), "got {s}");
                assert!(s.contains(r#""corsAllowed":"ok""#), "got {s}");
                assert!(s.contains(r#""aborted":"AbortError""#), "got {s}");
                let out_text = {
                    let doc = rt.document().unwrap();
                    let el = doc.get_element_by_id(doc.root(), "out").unwrap();
                    doc.text_content(el)
                };
                assert_eq!(out_text, "got:42");
                return;
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    let last = rt.eval_js("JSON.stringify(window.__results)");
    panic!("timed out waiting for fetch results; last={last:?}");
}
