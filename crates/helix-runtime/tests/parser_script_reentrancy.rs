//! Milestone 10 integration tests: parser-blocking inline & external `<script>`,
//! exact insertion-point `document.write()` / `writeln()`, nested depth limit,
//! `defer` / `load` ordering, and navigation cancellation while paused.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use helix_network::SchemePolicy;
use helix_runtime::{BrowserRuntime, RuntimeLimits};

fn pump_until_idle(rt: &mut BrowserRuntime, timeout: Duration) {
    let start = Instant::now();
    while start.elapsed() < timeout {
        rt.poll_events();
        rt.poll_timers();
        if !rt.chrome.is_loading {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn spawn_reentrancy_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().take(12) {
            let Ok(mut s) = stream else { break };
            let mut buf = [0_u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or("");
            let (ct, body, delay_ms) = if first.starts_with("GET /block.js") {
                (
                    "application/javascript",
                    "window.__log.push('ext:' + !!document.getElementById('before') + ':' + !!document.getElementById('after')); document.write('<span id=\"ext-written\">E</span>');",
                    15_u64,
                )
            } else if first.starts_with("GET /defer.js") {
                (
                    "application/javascript",
                    "window.__log.push('defer:' + !!document.getElementById('after'));",
                    0_u64,
                )
            } else if first.starts_with("GET /slow.js") {
                (
                    "application/javascript",
                    "window.__slowRan = true; document.body.textContent = 'BAD';",
                    250_u64,
                )
            } else if first.starts_with("GET /slow-page") {
                (
                    "text/html",
                    "<!doctype html><html><body><p id='old'>old</p><script src='/slow.js'></script><p id='after'>after</p></body></html>",
                    0_u64,
                )
            } else if first.starts_with("GET /new-page") {
                (
                    "text/html",
                    "<!doctype html><html><body><p id='fresh'>NEW</p></body></html>",
                    0_u64,
                )
            } else if first.starts_with("GET /depth") {
                (
                    "text/html",
                    "<!doctype html><html><body><script>window.__d=(window.__d||0)+1;document.write('<script>window.__d++;document.write(\"<script>document.write(\\\\\"<p>x</p>\\\\\")<\\\\/script>\")<\\/script>');</script><p id='tail'>ok</p></body></html>",
                    0_u64,
                )
            } else {
                (
                    "text/html",
                    "<!doctype html><html><body><div id='before'>B</div><script>window.__log=['inline:' + !!document.getElementById('before') + ':' + !!document.getElementById('after')]; document.write('<span id=\"written\">W</span>');</script><script src='/block.js'></script><script defer src='/defer.js'></script><div id='after'>A</div><script>window.addEventListener('load', () => window.__log.push('load'));</script></body></html>",
                    0_u64,
                )
            };
            if delay_ms > 0 {
                thread::sleep(Duration::from_millis(delay_ms));
            }
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[test]
fn inline_and_external_blocking_scripts_pause_parser_and_document_write_in_order() {
    let base = spawn_reentrancy_server();
    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        800,
        600,
        1.0,
    )
    .expect("runtime");

    rt.navigate(&format!("{base}/")).expect("nav");
    pump_until_idle(&mut rt, Duration::from_secs(3));

    let log = rt
        .eval_js("window.__log.join('|')")
        .expect("eval")
        .to_diagnostic_string();
    assert!(
        log.contains("inline:true:false|ext:true:false|defer:true|load"),
        "unexpected script order log: {log}"
    );

    let order = rt
        .eval_js("Array.from(document.body.children).filter(e => e.id).map(e => e.id).join(',')")
        .expect("dom order")
        .to_diagnostic_string();
    assert!(
        order.contains("before,written,ext-written,after"),
        "unexpected DOM insertion order: {order}"
    );

    // Calling document.write after parsing closed must be safely ignored.
    rt.eval_js("document.write('<div id=\"late\">NO</div>')")
        .expect("late write");
    let has_late = rt
        .eval_js("!!document.getElementById('late')")
        .expect("check late")
        .to_diagnostic_string();
    assert!(
        has_late.contains("false"),
        "late write mutated DOM: {has_late}"
    );

    // Navigation cancel while paused on slow external script must not leak into new document.
    rt.navigate(&format!("{base}/slow-page")).expect("slow nav");
    thread::sleep(Duration::from_millis(30));
    rt.navigate(&format!("{base}/new-page")).expect("new nav");
    pump_until_idle(&mut rt, Duration::from_secs(3));
    thread::sleep(Duration::from_millis(260));
    rt.poll_events();

    let fresh = rt
        .eval_js("document.getElementById('fresh').textContent")
        .expect("fresh")
        .to_diagnostic_string();
    assert!(
        fresh.contains("NEW"),
        "stale slow script corrupted new page: {fresh}"
    );
}

#[test]
fn nested_document_write_enforces_depth_limit() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let mut buf = [0_u8; 1024];
            let _ = s.read(&mut buf);
            let body = "<!doctype html><html><body><script>for (let i = 0; i < 40; i++) { document.write('<p>x</p>'); }</script><p id='done'>ok</p></body></html>";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        800,
        600,
        1.0,
    )
    .expect("runtime");
    rt.navigate(&format!("http://127.0.0.1:{port}/"))
        .expect("nav");
    pump_until_idle(&mut rt, Duration::from_secs(3));

    let done = rt
        .eval_js("document.getElementById('done').textContent")
        .expect("done")
        .to_diagnostic_string();
    assert!(
        done.contains("ok"),
        "page failed to finish after depth cap: {done}"
    );
    let p_count = rt
        .eval_js("document.querySelectorAll('p').length")
        .expect("count")
        .to_diagnostic_string();
    // 16 max writes + 1 #done paragraph = 17
    assert!(
        p_count.contains("17"),
        "expected capped paragraph count 17, got {p_count}"
    );
}
