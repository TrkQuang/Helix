//! Phase 10 interactive showcase runner.
//!
//! Serves `examples/phase10_showcase/` over a local HTTP server, loads the page into
//! the real `BrowserRuntime`, triggers real DOM events/clicks, waits for async `Promise`,
//! `queueMicrotask`, `setTimeout`, and `fetch` GET/POST/Abort operations, asserts live DOM
//! state updates, rasterizes a full page frame via `SoftwareRasterizer`, and saves PNG output
//! to `docs/phase-10/helix_phase10_showcase.png`.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use helix_network::SchemePolicy;
use helix_paint::{encode_png, PaintLimits, ParleyTextShaper, SoftwareRasterizer};
use helix_runtime::{BrowserRuntime, InputEvent, MouseButton, RuntimeLimits};

fn read_http_request(stream: &mut std::net::TcpStream) -> (String, String) {
    let mut raw = Vec::new();
    let mut buf = [0_u8; 4096];
    loop {
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return (String::new(), String::new());
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&raw[..hdr_end]).into_owned();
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
            let start = hdr_end + 4;
            if raw.len() >= start + clen {
                let body = String::from_utf8_lossy(&raw[start..start + clen]).into_owned();
                return (first, body);
            }
        }
    }
}

fn spawn_showcase_server() -> String {
    let html = fs::read_to_string("examples/phase10_showcase/index.html")
        .expect("read examples/phase10_showcase/index.html");
    let css = fs::read_to_string("examples/phase10_showcase/style.css")
        .expect("read examples/phase10_showcase/style.css");
    let js = fs::read_to_string("examples/phase10_showcase/app.js")
        .expect("read examples/phase10_showcase/app.js");

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind showcase server");
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().take(16) {
            let Ok(mut s) = stream else { break };
            let (first, req_body) = read_http_request(&mut s);
            let (ct, body) = if first.starts_with("GET /style.css") {
                ("text/css; charset=utf-8", css.clone())
            } else if first.starts_with("GET /app.js") {
                ("application/javascript; charset=utf-8", js.clone())
            } else if first.starts_with("GET /api/status") {
                (
                    "application/json",
                    String::from(r#"{"engine":"Helix","phase":"Phase 10"}"#),
                )
            } else if first.starts_with("POST /api/echo") {
                ("application/json", req_body)
            } else {
                ("text/html; charset=utf-8", html.clone())
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    format!("http://127.0.0.1:{port}/")
}

fn click_element(rt: &mut BrowserRuntime, x: f64, y: f64) {
    rt.handle_input(&InputEvent::PointerMove { x, y });
    rt.handle_input(&InputEvent::PointerDown {
        button: MouseButton::Left,
        x,
        y,
    });
    rt.handle_input(&InputEvent::PointerUp {
        button: MouseButton::Left,
        x,
        y,
    });
}

fn main() {
    let url = spawn_showcase_server();
    let width = 960_u32;
    let height = 720_u32;
    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        width,
        height,
        1.0,
    )
    .expect("create BrowserRuntime");

    rt.navigate_blocking(&url).expect("navigate showcase");

    // Wait for async timers (setTimeout 5ms) + fetch GET/POST/AbortController.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        rt.poll_events();
        rt.poll_timers();
        let ready = rt
            .eval_js(
                "document.getElementById('fetch-get-out').textContent.includes('Helix') && \
                 document.getElementById('fetch-post-out').textContent.includes('helix-js') && \
                 document.getElementById('fetch-abort-out').textContent.includes('AbortError') && \
                 document.getElementById('async-order').textContent.includes('timeout')",
            )
            .is_ok_and(|v| matches!(v, helix_js::JsValue::Bool(true)));
        if ready {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }

    // Exercise interactive DOM interactions via real JS clicks + real mouse hit-test click.
    rt.eval_js(
        "document.getElementById('btn-inc').dispatchEvent(new MouseEvent('click', { bubbles: true })); \
         document.getElementById('btn-inc').dispatchEvent(new MouseEvent('click', { bubbles: true })); \
         document.getElementById('btn-theme').dispatchEvent(new MouseEvent('click', { bubbles: true })); \
         document.getElementById('btn-add-card').dispatchEvent(new MouseEvent('click', { bubbles: true })); \
         document.getElementById('btn-add-card').dispatchEvent(new MouseEvent('click', { bubbles: true }));",
    )
    .expect("trigger showcase interactions");
    // Also exercise native pointer path safely.
    click_element(&mut rt, 120.0, 220.0);
    rt.poll_events();
    rt.poll_timers();

    let summary = rt
        .eval_js(
            "JSON.stringify({ \
                counter: document.getElementById('counter-value').textContent, \
                badge: document.getElementById('mutation-badge').textContent, \
                computed: document.getElementById('computed-readout').textContent, \
                cards: document.querySelectorAll('.card-item').length, \
                get: document.getElementById('fetch-get-out').textContent, \
                post: document.getElementById('fetch-post-out').textContent, \
                abort: document.getElementById('fetch-abort-out').textContent, \
                order: document.getElementById('async-order').textContent \
            })",
        )
        .expect("read showcase summary")
        .to_diagnostic_string();
    println!("SHOWCASE_STATE: {summary}");
    assert!(
        summary.contains(r#""cards":3"#),
        "unexpected state: {summary}"
    );
    assert!(summary.contains("Helix"), "missing GET result: {summary}");
    assert!(
        summary.contains("helix-js"),
        "missing POST result: {summary}"
    );
    assert!(
        summary.contains("AbortError"),
        "missing abort result: {summary}"
    );
    assert!(
        summary.contains("promise > microtask > timeout"),
        "bad async order: {summary}"
    );

    let frame = rt.prepare_composite_frame().expect("prepare frame");
    let dl = frame.display_list;
    let shaper = ParleyTextShaper::new();
    let (raster, _stats) = SoftwareRasterizer
        .rasterize(
            &dl,
            width,
            height,
            frame.clear_color,
            &shaper,
            PaintLimits::default(),
        )
        .expect("rasterize showcase");
    let png = encode_png(&raster).expect("encode png");

    let out_dir = Path::new("docs/phase-10");
    fs::create_dir_all(out_dir).expect("create docs/phase-10");
    let out_path = out_dir.join("helix_phase10_showcase.png");
    fs::write(&out_path, &png).expect("write showcase png");
    println!(
        "SHOWCASE_PNG: {} ({} bytes, {}x{}, display_items={})",
        out_path.display(),
        png.len(),
        width,
        height,
        dl.items().len()
    );
}
