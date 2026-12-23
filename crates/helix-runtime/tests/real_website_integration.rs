//! Milestone 11 end-to-end real-website integration test covering interactive counter/form DOM
//! mutation, dynamic CSS/`classList`/`getComputedStyle` repaint, event delegation +
//! `preventDefault`, timers + microtask ordering, `MutationObserver`, same-origin `fetch`
//! GET/POST + cross-origin CORS block, and parser-blocking script + `document.write`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use helix_network::SchemePolicy;
use helix_runtime::{BrowserRuntime, RuntimeLimits};

fn read_req(s: &mut std::net::TcpStream) -> (String, String) {
    let mut raw = Vec::new();
    let mut buf = [0_u8; 4096];
    loop {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return (String::new(), String::new());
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
                    String::from_utf8_lossy(&raw[start..start + clen]).into_owned(),
                );
            }
        }
    }
}

fn spawn_site() -> String {
    let l1 = TcpListener::bind("127.0.0.1:0").expect("bind site");
    let p1 = l1.local_addr().unwrap().port();
    let l2 = TcpListener::bind("127.0.0.1:0").expect("bind cross");
    let p2 = l2.local_addr().unwrap().port();

    thread::spawn(move || {
        for stream in l1.incoming().take(12) {
            let Ok(mut s) = stream else { break };
            let (first, body_in) = read_req(&mut s);
            let (ct, body) = if first.starts_with("GET /app.css") {
                (
                    "text/css",
                    String::from(".box{background-color:#112233;color:#ffffff}.box.hi{background-color:#cc3300}"),
                )
            } else if first.starts_with("GET /api/info") {
                ("application/json", String::from(r#"{"status":"ready"}"#))
            } else if first.starts_with("POST /api/save") {
                ("application/json", body_in)
            } else {
                (
                    "text/html",
                    format!(
                        r#"<!doctype html><html><head><link rel="stylesheet" href="/app.css"></head>
                        <body>
                          <div id="app" class="box">
                            <script>document.write("<span id='dw'>written</span>");</script>
                            <a id="navlink" href="http://127.0.0.1:{p2}/other">link</a>
                            <button id="btn">click</button>
                            <ul id="list"><li class="row">one</li></ul>
                          </div>
                          <script>
                            window.__state = {{ count: 0, mutations: 0, linkPrevented: false, order: [] }};
                            const app = document.getElementById("app");
                            const obs = new MutationObserver(recs => {{ window.__state.mutations += recs.length; }});
                            obs.observe(app, {{ childList: true, attributes: true, subtree: true }});
                            document.getElementById("btn").addEventListener("click", () => {{
                              window.__state.count++;
                              app.classList.toggle("hi");
                              window.__state.bg = getComputedStyle(app).getPropertyValue("background-color");
                            }});
                            document.getElementById("navlink").addEventListener("click", e => {{
                              e.preventDefault();
                              window.__state.linkPrevented = e.defaultPrevented;
                            }});
                            Promise.resolve().then(() => window.__state.order.push("p"));
                            queueMicrotask(() => window.__state.order.push("m"));
                            setTimeout(() => window.__state.order.push("t"), 5);
                            fetch("/api/info").then(r => r.json()).then(d => {{ window.__state.info = d.status; }});
                            fetch("/api/save", {{ method: "POST", body: JSON.stringify({{ v: 7 }}) }})
                              .then(r => r.json()).then(d => {{ window.__state.saved = d.v; }});
                            fetch("http://127.0.0.1:{p2}/secret")
                              .then(() => {{ window.__state.corsBlocked = false; }})
                              .catch(() => {{ window.__state.corsBlocked = true; }});
                          </script>
                        </body></html>"#
                    ),
                )
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    thread::spawn(move || {
        for stream in l2.incoming().take(4) {
            let Ok(mut s) = stream else { break };
            let _ = read_req(&mut s);
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnope";
            let _ = s.write_all(resp.as_bytes());
        }
    });

    format!("http://127.0.0.1:{p1}/")
}

#[test]
fn end_to_end_interactive_web_app_works_on_real_engine() {
    let url = spawn_site();
    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        960,
        720,
        1.0,
    )
    .expect("runtime");

    rt.navigate_blocking(&url).expect("navigate");

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        rt.poll_events();
        rt.poll_timers();
        if let Ok(helix_js::JsValue::Bool(true)) = rt.eval_js(
            "!!window.__state.info && window.__state.saved === 7 && window.__state.corsBlocked === true && window.__state.order.length === 3",
        ) {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }

    rt.eval_js(
        "document.getElementById('btn').dispatchEvent(new MouseEvent('click', { bubbles: true })); \
         document.getElementById('navlink').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })); \
         const li = document.createElement('li'); li.textContent = 'two'; document.getElementById('list').appendChild(li);",
    )
    .expect("interact");
    rt.poll_events();
    rt.poll_timers();

    let summary = rt
        .eval_js("JSON.stringify({ state: window.__state, dw: document.getElementById('dw').textContent, rows: document.querySelectorAll('#list li').length })")
        .expect("read summary")
        .to_diagnostic_string();

    assert!(summary.contains(r#""count":1"#), "bad count: {summary}");
    assert!(
        summary.contains(r#""linkPrevented":true"#),
        "bad preventDefault: {summary}"
    );
    assert!(
        summary.contains(r#""info":"ready""#),
        "bad fetch GET: {summary}"
    );
    assert!(
        summary.contains(r#""saved":7"#),
        "bad fetch POST: {summary}"
    );
    assert!(
        summary.contains(r#""corsBlocked":true"#),
        "bad CORS block: {summary}"
    );
    assert!(
        summary.contains(r#""order":["p","m","t"]"#),
        "bad async order: {summary}"
    );
    assert!(
        summary.contains(r#""dw":"written""#),
        "bad document.write: {summary}"
    );
    assert!(summary.contains(r#""rows":2"#), "bad DOM append: {summary}");
    assert!(
        summary.contains("rgb(204, 51, 0)"),
        "bad getComputedStyle after toggle: {summary}"
    );
}
