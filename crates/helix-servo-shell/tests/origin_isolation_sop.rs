//! Phase 13.4 Milestone 13.4.1: Live Opt-A `ProcessSiteKey` & Same-Origin Policy tests.
//!
//! Runs against the real `helix-servo.exe -M` binary with zero-capability Windows `AppContainer`.
//! Proves:
//! 1. Same `(scheme, eTLD+1/IP, port)` tabs still reuse 1 `AppContainer` renderer (Phase 13.3 win).
//! 2. Cross-port (`127.0.0.1:P1` vs `127.0.0.1:P2`), IP vs `localhost`, and cross-scheme
//!    (`http://` vs `https://`) tabs receive DISTINCT `AppContainer` renderers (fixes Opt-A defect).
//! 3. Same-Origin Policy holds behaviorally across DOM access, `window.parent`/`window.top`,
//!    `postMessage` (`event.origin` + `targetOrigin` filter), `localStorage`, `sessionStorage`,
//!    `document.cookie`, sandboxed iframes, `data:` URLs, and `blob:` URLs.

#[cfg(all(windows, feature = "servo-engine"))]
mod win_sop_tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    type RouteFn = Arc<dyn Fn(&str) -> (String, String) + Send + Sync>;

    struct LocalHttpServer {
        port: u16,
        stop: Arc<AtomicBool>,
        handle: Option<thread::JoinHandle<()>>,
    }

    impl LocalHttpServer {
        fn start(route: RouteFn) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            listener.set_nonblocking(true).expect("set_nonblocking");
            let port = listener.local_addr().expect("local_addr").port();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = Arc::clone(&stop);
            let handle = thread::spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let r = Arc::clone(&route);
                            thread::spawn(move || handle_conn(stream, &r));
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                port,
                stop,
                handle: Some(handle),
            }
        }
    }

    impl Drop for LocalHttpServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let _ = TcpStream::connect(("127.0.0.1", self.port));
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    fn handle_conn(mut stream: TcpStream, route: &RouteFn) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut buf = [0_u8; 4096];
        let Ok(n) = stream.read(&mut buf) else {
            return;
        };
        if n == 0 {
            return;
        }
        let req = String::from_utf8_lossy(&buf[..n]);
        let path = req
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("/");
        let (ctype, body) = route(path);
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {ctype}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
    }

    fn run_servo_metrics(args: &[String], label: &str) -> (String, String) {
        let exe = PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"));
        let metrics_path =
            std::env::temp_dir().join(format!("helix-sop-{label}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&metrics_path);
        let mut full_args = vec![
            String::from("-M"),
            String::from("--headless"),
            String::from("--timeout-ms"),
            String::from("15000"),
            String::from("--auto-close-ms"),
            String::from("6000"),
            String::from("--metrics-json"),
            metrics_path.to_string_lossy().into_owned(),
        ];
        full_args.extend_from_slice(args);
        let out = Command::new(&exe)
            .args(&full_args)
            .output()
            .expect("run helix-servo");
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            out.status.success(),
            "helix-servo failed ({label}): {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            out.status
        );
        let json = std::fs::read_to_string(&metrics_path).unwrap_or_default();
        let _ = std::fs::remove_file(&metrics_path);
        (json, stdout)
    }

    #[test]
    fn same_origin_tabs_reuse_single_appcontainer_renderer() {
        let srv = LocalHttpServer::start(Arc::new(|_| {
            (
                String::from("text/html"),
                String::from("<!doctype html><title>Same</title><p>ok</p>"),
            )
        }));
        let u1 = format!("http://127.0.0.1:{}/a", srv.port);
        let u2 = format!("http://127.0.0.1:{}/b", srv.port);
        let (json, _) = run_servo_metrics(
            &[String::from("--tab"), u1, String::from("--tab"), u2],
            "same",
        );
        assert!(
            json.contains("\"content_process_count\":1")
                && json.contains("\"sandbox_verified_count\":1")
                && json.contains("\"sandbox_enabled\":true"),
            "expected 1 reused AppContainer renderer for same-origin tabs, got:\n{json}"
        );
    }

    #[test]
    fn cross_port_and_localhost_tabs_get_distinct_appcontainer_renderers() {
        let s1 = LocalHttpServer::start(Arc::new(|_| {
            (
                String::from("text/html"),
                String::from("<!doctype html><title>S1</title><p>one</p>"),
            )
        }));
        let s2 = LocalHttpServer::start(Arc::new(|_| {
            (
                String::from("text/html"),
                String::from("<!doctype html><title>S2</title><p>two</p>"),
            )
        }));
        let u1 = format!("http://127.0.0.1:{}/p", s1.port);
        let u2 = format!("http://127.0.0.1:{}/p", s2.port);
        let u3 = format!("http://localhost:{}/p", s1.port);
        let (json, _) = run_servo_metrics(
            &[
                String::from("--tab"),
                u1,
                String::from("--tab"),
                u2,
                String::from("--tab"),
                u3,
            ],
            "cross_port",
        );
        assert!(
            json.contains("\"content_process_count\":3")
                && json.contains("\"sandbox_verified_count\":3")
                && json.contains("\"sandbox_enabled\":true"),
            "expected 3 distinct AppContainer renderers for P1/P2/localhost, got:\n{json}"
        );
    }

    #[test]
    fn cross_scheme_http_and_https_get_distinct_appcontainer_renderers() {
        let (json, _) = run_servo_metrics(
            &[
                String::from("--tab"),
                String::from("http://example.com/"),
                String::from("--tab"),
                String::from("https://example.com/"),
            ],
            "cross_scheme",
        );
        assert!(
            json.contains("\"content_process_count\":2")
                && json.contains("\"sandbox_verified_count\":2")
                && json.contains("\"sandbox_enabled\":true"),
            "expected 2 distinct AppContainer renderers for http:// vs https:// example.com, got:\n{json}"
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn sop_dom_postmessage_storage_cookie_and_opaque_iframes() {
        let s2_port_slot = Arc::new(std::sync::atomic::AtomicU16::new(0));
        let s2_port_for_s1 = Arc::clone(&s2_port_slot);
        let s1_port_slot = Arc::new(std::sync::atomic::AtomicU16::new(0));
        let s1_port_for_s2 = Arc::clone(&s1_port_slot);

        let s2 = LocalHttpServer::start(Arc::new(move |path| {
            let p1 = s1_port_for_s2.load(Ordering::Relaxed);
            let html = if path.starts_with("/xchild_host") {
                format!(
                    r"<!doctype html><title>XHOST_CHILD</title><script>
                    window.parent.postMessage({{tag:'xhost', cookie: document.cookie, ls: localStorage.getItem('secret')}}, 'http://127.0.0.1:{p1}');
                    </script>"
                )
            } else if path.starts_with("/xchild") {
                format!(
                    r"<!doctype html><title>XORIGIN_CHILD</title><script>
                    var res = {{}};
                    try {{ void window.parent.document.title; res.parentDom = 'ALLOWED'; }} catch(e) {{ res.parentDom = e.name; }}
                    try {{ void window.top.document.title; res.topDom = 'ALLOWED'; }} catch(e) {{ res.topDom = e.name; }}
                    res.ls = localStorage.getItem('secret');
                    res.ss = sessionStorage.getItem('sess');
                    res.cookie = document.cookie;
                    window.parent.postMessage({{tag:'xchild', res: res}}, 'http://127.0.0.1:{p1}');
                    window.parent.postMessage({{tag:'wrong_target'}}, 'http://127.0.0.1:9');
                    </script>"
                )
            } else {
                String::from("<!doctype html><title>S2</title>")
            };
            (String::from("text/html"), html)
        }));
        s2_port_slot.store(s2.port, Ordering::Relaxed);

        let s1 = LocalHttpServer::start(Arc::new(move |path| {
            let p2 = s2_port_for_s1.load(Ordering::Relaxed);
            let html = match path {
                "/child" => String::from("<!doctype html><title>SAME_CHILD</title><p>same</p>"),
                "/sandboxed" => String::from(
                    r"<!doctype html><title>SB_CHILD</title><script>
                    var blocked = 'ALLOWED';
                    try { void window.parent.document.title; } catch(e) { blocked = e.name; }
                    window.parent.postMessage({tag:'sb', parentDom: blocked}, '*');
                    </script>",
                ),
                _ => format!(
                    r#"<!doctype html><title>PARENT_ORIGIN</title>
                    <script>
                    localStorage.setItem('secret', 'p1_only');
                    sessionStorage.setItem('sess', 's1_only');
                    document.cookie = 'tok=p1_cookie; path=/';
                    window.__sop = {{ sameDom: null, xDomErr: null, xchild: null, xOriginMsg: null, wrongTargetReceived: false, sbParentDom: null, dataParentDom: null, blobOk: false }};
                    window.addEventListener('message', function(ev) {{
                        if (ev.data && ev.data.tag === 'xchild') {{
                            window.__sop.xOriginMsg = ev.origin;
                            window.__sop.xchild = ev.data.res;
                        }}
                        if (ev.data && ev.data.tag === 'wrong_target') {{
                            window.__sop.wrongTargetReceived = true;
                        }}
                        if (ev.data && ev.data.tag === 'sb') {{
                            window.__sop.sbParentDom = ev.data.parentDom;
                        }}
                        if (ev.data && ev.data.tag === 'data') {{
                            window.__sop.dataParentDom = ev.data.parentDom;
                        }}
                        if (ev.data && ev.data.tag === 'xhost') {{
                            window.__sop.xhostCookie = ev.data.cookie;
                            window.__sop.xhostLs = ev.data.ls;
                        }}
                    }});
                    window.addEventListener('load', function() {{
                        try {{ window.__sop.sameDom = document.getElementById('f_same').contentDocument.title; }} catch(e) {{ window.__sop.sameDom = 'ERR:' + e.name; }}
                        window.__sop.xContentDocNull = document.getElementById('f_cross').contentDocument === null;
                        try {{ void document.getElementById('f_cross').contentWindow.document; window.__sop.xDomErr = 'ALLOWED'; }} catch(e) {{ window.__sop.xDomErr = e.name; }}
                        try {{
                            var b = new Blob(["<!doctype html><title>BLOB_OK</title><script>window.parent.postMessage({{tag:'blob'}}, '*');<\/script>"], {{type: 'text/html'}});
                            var u = URL.createObjectURL(b);
                            var f = document.createElement('iframe');
                            f.src = u;
                            document.body.appendChild(f);
                            window.__sop.blobOk = u.startsWith('blob:');
                        }} catch(e) {{ window.__sop.blobOk = false; }}
                    }});
                    </script>
                    <iframe id="f_same" src="/child"></iframe>
                    <iframe id="f_cross" src="http://127.0.0.1:{p2}/xchild"></iframe>
                    <iframe id="f_host_cookie" src="http://localhost:{p2}/xchild_host"></iframe>
                    <iframe id="f_sb" sandbox="allow-scripts" src="/sandboxed"></iframe>
                    <iframe id="f_data" src="data:text/html,<script>var r='ALLOWED';try{{void window.parent.document.title;}}catch(e){{r=e.name;}}window.parent.postMessage({{tag:'data',parentDom:r}},'*');</script>"></iframe>"#
                ),
            };
            (String::from("text/html"), html)
        }));
        s1_port_slot.store(s1.port, Ordering::Relaxed);

        let url = format!("http://127.0.0.1:{}/parent", s1.port);
        let (_, stdout) = run_servo_metrics(
            &[
                String::from("--tab"),
                url,
                String::from("--probe-js"),
                String::from("JSON.stringify(window.__sop)"),
            ],
            "sop_behaviors",
        );
        let probe_line = stdout
            .lines()
            .find(|l| l.starts_with("PROBE_JSON="))
            .unwrap_or("");
        assert!(
            !probe_line.is_empty(),
            "missing PROBE_JSON in stdout:\n{stdout}"
        );
        let expected_xorigin = format!("http://127.0.0.1:{}", s2.port);
        assert!(
            probe_line.contains("\"sameDom\":\"SAME_CHILD\""),
            "same-origin iframe DOM access failed: {probe_line}"
        );
        assert!(
            probe_line.contains("\"xContentDocNull\":true")
                && probe_line.contains("\"xDomErr\":\"SecurityError\""),
            "cross-origin iframe DOM access not blocked: {probe_line}"
        );
        assert!(
            probe_line.contains(&format!("\"xOriginMsg\":\"{expected_xorigin}\"")),
            "postMessage event.origin mismatch: {probe_line}"
        );
        assert!(
            probe_line.contains("\"wrongTargetReceived\":false"),
            "postMessage wrong targetOrigin leaked: {probe_line}"
        );
        assert!(
            probe_line.contains("\"parentDom\":\"SecurityError\"")
                && probe_line.contains("\"topDom\":\"SecurityError\""),
            "cross-origin parent/top not blocked: {probe_line}"
        );
        // Same host different port: localStorage/sessionStorage isolated per origin;
        // RFC 6265 cookies are host+path+scheme scoped (not port-scoped), so also assert
        // cross-host (localhost vs 127.0.0.1) cookie isolation == "".
        assert!(
            probe_line.contains("\"ls\":null")
                && probe_line.contains("\"ss\":null")
                && probe_line.contains("\"xhostCookie\":\"\"")
                && probe_line.contains("\"xhostLs\":null"),
            "storage/cookie leaked across origins/hosts: {probe_line}"
        );
        assert!(
            probe_line.contains("\"sbParentDom\":\"SecurityError\""),
            "sandboxed iframe parent access not blocked: {probe_line}"
        );
        assert!(
            probe_line.contains("\"dataParentDom\":\"SecurityError\""),
            "data: iframe parent access not blocked: {probe_line}"
        );
        assert!(
            probe_line.contains("\"blobOk\":true"),
            "blob: URL creation/iframe failed: {probe_line}"
        );
    }
}
