//! Integration tests for Phase 9 JS runtime embedded in `helix-runtime`:
//! script ordering (inline + external + defer), 404/network diagnostics, module boundary,
//! remote->file:// script block, repeated navigation realm isolation, and cancellation.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use helix_js::JsValue;
use helix_js_runtime::JsDiagnosticKind;
use helix_network::SchemePolicy;
use helix_runtime::{BrowserRuntime, RuntimeLimits};

fn spawn_site<F>(max_conns: usize, handler: F) -> String
where
    F: Fn(&str, &mut std::net::TcpStream) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    thread::spawn(move || {
        for _ in 0..max_conns {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let h = Arc::clone(&handler);
            thread::spawn(move || {
                let mut buf = [0_u8; 4096];
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                h(&req, &mut stream);
            });
        }
    });
    format!("http://127.0.0.1:{}", addr.port())
}

fn req_path(req: &str) -> &str {
    req.lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/")
}

fn http_ok(content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn executes_classic_and_defer_scripts_in_order_and_isolates_module_and_errors() {
    let base = spawn_site(8, |req, s| {
        let resp = match req_path(req) {
            "/" => http_ok(
                "text/html",
                r#"<!doctype html><html><head>
                    <title>JS Page</title>
                    <script>globalThis.order = ['inline1'];</script>
                    <script src="/defer.js" defer></script>
                    <script src="/ext.js"></script>
                    <script src="/missing.js"></script>
                    <script src="file:///C:/secret.js"></script>
                    <script type="module">globalThis.order.push('MODULE_BAD');</script>
                    <script>globalThis.order.push('inline2'); Promise.resolve().then(() => console.log('micro'));</script>
                </head><body>ok</body></html>"#,
            ),
            "/ext.js" => http_ok("text/javascript", "globalThis.order.push('ext');"),
            "/defer.js" => http_ok("application/javascript", "globalThis.order.push('defer');"),
            "/missing.js" => String::from("HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\n\r\nnope"),
            "/page2" => http_ok(
                "text/html",
                "<!doctype html><html><head><title>Page 2</title><script>globalThis.fresh = (typeof order === 'undefined');</script></head><body>2</body></html>",
            ),
            _ => String::from("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"),
        };
        let _ = s.write_all(resp.as_bytes());
    });

    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        800,
        600,
        1.0,
    )
    .unwrap();

    let out = rt.navigate_blocking(&format!("{base}/")).unwrap();
    assert_eq!(out.title, "JS Page");
    assert_eq!(out.scripts_executed, 4);
    assert_eq!(
        rt.eval_js("order.join(',')").unwrap(),
        JsValue::String(String::from("inline1,ext,inline2,defer"))
    );
    assert!(rt.js_console_logs().iter().any(|e| e.message == "micro"));
    let diags = rt.js_diagnostics();
    assert!(diags
        .iter()
        .any(|d| d.kind == JsDiagnosticKind::UnsupportedFeature));
    assert!(diags
        .iter()
        .any(|d| d.kind == JsDiagnosticKind::NetworkError));

    // Navigating away must produce a completely fresh realm with zero leaked globals.
    let out2 = rt.navigate_blocking(&format!("{base}/page2")).unwrap();
    assert_eq!(out2.title, "Page 2");
    assert_eq!(rt.eval_js("fresh").unwrap(), JsValue::Bool(true));
    assert_eq!(rt.js_console_logs(), []);
}

#[test]
fn repeated_navigation_keeps_realms_isolated_and_handles_stale_cancel() {
    let base = spawn_site(14, |req, s| match req_path(req) {
        "/slow" => {
            thread::sleep(Duration::from_millis(250));
            let _ = s.write_all(
                http_ok(
                    "text/html",
                    "<html><script>console.log('STALE');</script><body>slow</body></html>",
                )
                .as_bytes(),
            );
        }
        p if p.starts_with("/n/") => {
            let n = p.trim_start_matches("/n/");
            let _ = s.write_all(
                http_ok(
                    "text/html",
                    &format!(
                        "<html><script>globalThis.tag = '{n}'; console.log('page-{n}');</script><body>{n}</body></html>"
                    ),
                )
                .as_bytes(),
            );
        }
        _ => {}
    });

    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        640,
        480,
        1.0,
    )
    .unwrap();

    // Start slow nav, immediately supersede with 10 sequential navigations.
    let _slow = rt.navigate(&format!("{base}/slow")).unwrap();
    for i in 0..10 {
        let _ = rt.navigate_blocking(&format!("{base}/n/{i}")).unwrap();
        assert_eq!(rt.eval_js("tag").unwrap(), JsValue::String(i.to_string()));
    }
    thread::sleep(Duration::from_millis(320));
    rt.poll_events();
    assert_eq!(
        rt.eval_js("tag").unwrap(),
        JsValue::String(String::from("9"))
    );
    assert!(!rt.js_console_logs().iter().any(|e| e.message == "STALE"));
}
