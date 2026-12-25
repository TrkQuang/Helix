//! Phase 13.4 Milestones 13.4.4, 13.4.5 & 13.4.7: WPT-aligned behavioral Web API suite.
//!
//! Runs against the real `helix-servo.exe -M` binary inside zero-capability Windows `AppContainer`
//! using local multi-origin HTTP servers and `--probe-js`. Prints exact `WPT_RESULT=` lines so
//! every pass, fail, and unsupported upstream spec gap is objectively captured.

#[cfg(all(windows, feature = "servo-engine"))]
mod wpt_suite {
    use std::fmt::Write as _;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    type Handler = Arc<
        dyn Fn(&str, &str, &str) -> (u16, String, Vec<(&'static str, String)>, String)
            + Send
            + Sync,
    >;

    struct HttpSrv {
        port: u16,
        stop: Arc<AtomicBool>,
        join: Option<thread::JoinHandle<()>>,
    }

    impl HttpSrv {
        fn start(handler: Handler) -> Self {
            let l = TcpListener::bind("127.0.0.1:0").expect("bind");
            l.set_nonblocking(true).expect("nonblocking");
            let port = l.local_addr().expect("addr").port();
            let stop = Arc::new(AtomicBool::new(false));
            let s2 = Arc::clone(&stop);
            let join = thread::spawn(move || {
                while !s2.load(Ordering::Relaxed) {
                    match l.accept() {
                        Ok((mut st, _)) => {
                            let h = Arc::clone(&handler);
                            thread::spawn(move || {
                                let _ = st.set_nonblocking(false);
                                let _ = st.set_read_timeout(Some(Duration::from_secs(2)));
                                let mut buf = [0_u8; 8192];
                                let Ok(n) = st.read(&mut buf) else { return };
                                if n == 0 {
                                    return;
                                }
                                let raw = String::from_utf8_lossy(&buf[..n]).into_owned();
                                let first = raw.lines().next().unwrap_or("");
                                let mut parts = first.split_whitespace();
                                let method = parts.next().unwrap_or("GET");
                                let path = parts.next().unwrap_or("/");
                                let (status, ctype, hdrs, body) = h(method, path, &raw);
                                let mut resp = format!(
                                    "HTTP/1.1 {status} OK\r\nContent-Type: {ctype}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n",
                                    body.len()
                                );
                                for (k, v) in hdrs {
                                    let _ = write!(resp, "{k}: {v}\r\n");
                                }
                                resp.push_str("\r\n");
                                resp.push_str(&body);
                                let _ = st.write_all(resp.as_bytes());
                            });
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
                join: Some(join),
            }
        }
    }

    impl Drop for HttpSrv {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let _ = TcpStream::connect(("127.0.0.1", self.port));
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    fn run_probe(url: &str, expr: &str, settle_ms: &str) -> String {
        let exe = PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"));
        let out = Command::new(&exe)
            .args([
                "-M",
                "--headless",
                "--timeout-ms",
                "15000",
                "--auto-close-ms",
                settle_ms,
                "--probe-js",
                expr,
                url,
            ])
            .output()
            .expect("run helix-servo");
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            out.status.success(),
            "helix-servo failed for {url}: {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            out.status
        );
        stdout
            .lines()
            .find(|l| l.starts_with("PROBE_JSON="))
            .map_or_else(|| format!("MISSING_PROBE\n{stdout}"), ToOwned::to_owned)
    }

    #[test]
    fn wpt_intersection_observer_behavior() {
        let srv = HttpSrv::start(Arc::new(|_, _, _| {
            let html = r#"<!doctype html>
            <style>
              body { margin: 0; }
              #box { width: 100px; height: 100px; background: teal; }
              #far { width: 100px; height: 100px; margin-top: 3000px; background: red; }
              #scroller { width: 200px; height: 100px; overflow: auto; }
              #inner { width: 100px; height: 50px; margin-top: 400px; }
            </style>
            <div id="box"></div>
            <div id="scroller"><div id="inner"></div></div>
            <div id="far"></div>
            <script>
            window.__io = { defined: typeof IntersectionObserver === 'function', synErr: null, rngErr: null,
              initialSeen: false, initialIntersecting: null, initialRatio: null, hasRects: false, hasTime: false,
              farSeen: false, farIntersecting: null, rootSeen: false, rootIntersecting: null,
              takeRecordsLen: -1, unobsOk: false, discOk: false };
            try { new IntersectionObserver(function(){}, { rootMargin: 'bogus' }); } catch(e) { window.__io.synErr = e.name; }
            try { new IntersectionObserver(function(){}, { threshold: [1.5] }); } catch(e) { window.__io.rngErr = e.name; }
            var box = document.getElementById('box');
            var far = document.getElementById('far');
            var sc = document.getElementById('scroller');
            var inner = document.getElementById('inner');
            var io = new IntersectionObserver(function(entries, obs) {
              for (var e of entries) {
                if (e.target === box) {
                  window.__io.initialSeen = true;
                  window.__io.initialIntersecting = e.isIntersecting;
                  window.__io.initialRatio = e.intersectionRatio;
                  window.__io.hasRects = !!(e.boundingClientRect && e.intersectionRect && e.rootBounds);
                  window.__io.hasTime = typeof e.time === 'number';
                }
                if (e.target === far) {
                  window.__io.farSeen = true;
                  window.__io.farIntersecting = e.isIntersecting;
                }
              }
            }, { threshold: [0, 0.5, 1] });
            io.observe(box);
            io.observe(far);
            var ioRoot = new IntersectionObserver(function(entries) {
              if (entries.length > 0) {
                window.__io.rootSeen = true;
                window.__io.rootIntersecting = entries[0].isIntersecting;
              }
            }, { root: sc, rootMargin: '0px' });
            ioRoot.observe(inner);
            setTimeout(function() {
              var tr = io.takeRecords();
              window.__io.takeRecordsLen = tr.length;
              io.unobserve(far);
              io.disconnect();
              ioRoot.disconnect();
              window.__io.unobsOk = true;
              window.__io.discOk = true;
            }, 600);
            </script>"#;
            (200, String::from("text/html"), vec![], String::from(html))
        }));
        let url = format!("http://127.0.0.1:{}/io", srv.port);
        let probe = run_probe(&url, "JSON.stringify(window.__io)", "1500");
        println!("WPT_RESULT[IntersectionObserver]={probe}");
        assert!(probe.contains("\"defined\":true"), "{probe}");
        assert!(probe.contains("\"synErr\":\"SyntaxError\""), "{probe}");
        assert!(probe.contains("\"rngErr\":\"RangeError\""), "{probe}");
        assert!(probe.contains("\"initialSeen\":true"), "{probe}");
        assert!(probe.contains("\"initialIntersecting\":true"), "{probe}");
        assert!(probe.contains("\"hasRects\":true"), "{probe}");
        assert!(probe.contains("\"hasTime\":true"), "{probe}");
        assert!(probe.contains("\"farSeen\":true"), "{probe}");
        assert!(probe.contains("\"farIntersecting\":false"), "{probe}");
        assert!(probe.contains("\"rootSeen\":true"), "{probe}");
        assert!(probe.contains("\"rootIntersecting\":false"), "{probe}");
        assert!(probe.contains("\"takeRecordsLen\":0"), "{probe}");
        assert!(probe.contains("\"unobsOk\":true"), "{probe}");
        assert!(probe.contains("\"discOk\":true"), "{probe}");
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn wpt_dom_geometry_observers_scheduling_and_apis() {
        let srv = HttpSrv::start(Arc::new(|_, path, _| {
            if path == "/api/echo" {
                return (
                    200,
                    String::from("application/json"),
                    vec![],
                    String::from("{\"ok\":true,\"n\":42}"),
                );
            }
            let html = r#"<!doctype html>
            <style>#g { width: 120px; height: 60px; margin: 0; }</style>
            <div id="g"></div>
            <div id="m"></div>
            <div id="evParent"><button id="evChild">go</button></div>
            <script>
            window.__r = {};
            var g = document.getElementById('g');
            var rect = g.getBoundingClientRect();
            window.__r.visState = document.visibilityState;
            window.__r.hidden = document.hidden;
            window.__r.checkVis = typeof g.checkVisibility;
            window.__r.idleCb = typeof window.requestIdleCallback;
            window.__r.rectW = rect.width;
            window.__r.rectH = rect.height;
            window.__r.clientRects = g.getClientRects().length;
            window.__r.adoptedSS = 'adoptedStyleSheets' in document;
            window.__r.fontFace = typeof FontFace === 'function';
            window.__r.visualVp = 'visualViewport' in window && window.visualViewport !== null;
            window.__r.secureCtx = window.isSecureContext;
            window.__r.roFired = false;
            new ResizeObserver(function(es) {
              if (es.length > 0 && es[0].contentRect.width === 120) window.__r.roFired = true;
            }).observe(g);
            window.__r.moFired = false;
            new MutationObserver(function(ms) {
              if (ms.length > 0) window.__r.moFired = true;
            }).observe(document.getElementById('m'), { childList: true });
            document.getElementById('m').appendChild(document.createElement('span'));
            var order = [];
            setTimeout(function() { order.push('timer'); window.__r.order = order.join(','); }, 0);
            Promise.resolve().then(function() { order.push('micro'); });
            order.push('sync');
            window.__r.rafFired = false;
            requestAnimationFrame(function() { window.__r.rafFired = true; });
            var evOrder = [];
            var p = document.getElementById('evParent');
            var c = document.getElementById('evChild');
            p.addEventListener('click', function() { evOrder.push('cap'); }, true);
            c.addEventListener('click', function() { evOrder.push('tgt'); });
            p.addEventListener('click', function() { evOrder.push('bub'); });
            c.click();
            window.__r.evOrder = evOrder.join(',');
            var ac = new AbortController();
            var acCount = 0;
            c.addEventListener('x', function() { acCount++; }, { signal: ac.signal });
            ac.abort();
            c.dispatchEvent(new Event('x'));
            window.__r.abortOk = ac.signal.aborted && acCount === 0;
            var u = new URL('https://example.org/p?a=1&b=2');
            var fd = new FormData(); fd.append('k', 'v');
            var te = new TextEncoder().encode('hi');
            var td = new TextDecoder().decode(te);
            window.__r.urlOk = u.searchParams.get('a') === '1';
            window.__r.fdOk = fd.get('k') === 'v';
            window.__r.textOk = td === 'hi';
            window.__r.blobOk = new Blob(['ab']).size === 2;
            window.__r.fileOk = new File(['abc'], 'a.txt').name === 'a.txt';
            window.__r.wsType = typeof WebSocket;
            var mc = new MessageChannel();
            window.__r.mcOk = false;
            mc.port1.onmessage = function(e) { window.__r.mcOk = e.data === 'ping'; };
            mc.port2.postMessage('ping');
            window.__r.bcOk = false;
            var bc1 = new BroadcastChannel('wpt_bc');
            var bc2 = new BroadcastChannel('wpt_bc');
            bc1.onmessage = function(e) { window.__r.bcOk = e.data === 'hello'; };
            bc2.postMessage('hello');
            window.__r.fetchOk = false;
            fetch('/api/echo').then(function(r) { return r.json(); }).then(function(d) {
              window.__r.fetchOk = d.ok === true && d.n === 42;
            });
            </script>"#;
            (200, String::from("text/html"), vec![], String::from(html))
        }));
        let url = format!("http://127.0.0.1:{}/apis", srv.port);
        let probe = run_probe(&url, "JSON.stringify(window.__r)", "1500");
        println!("WPT_RESULT[CoreAPIs]={probe}");
        assert!(probe.contains("\"visState\":\"visible\""), "{probe}");
        assert!(probe.contains("\"hidden\":false"), "{probe}");
        assert!(probe.contains("\"rectW\":120"), "{probe}");
        assert!(probe.contains("\"rectH\":60"), "{probe}");
        assert!(probe.contains("\"clientRects\":1"), "{probe}");
        assert!(probe.contains("\"secureCtx\":true"), "{probe}");
        assert!(probe.contains("\"roFired\":true"), "{probe}");
        assert!(probe.contains("\"moFired\":true"), "{probe}");
        assert!(probe.contains("\"order\":\"sync,micro,timer\""), "{probe}");
        assert!(probe.contains("\"rafFired\":true"), "{probe}");
        assert!(probe.contains("\"evOrder\":\"cap,tgt,bub\""), "{probe}");
        assert!(probe.contains("\"abortOk\":true"), "{probe}");
        assert!(probe.contains("\"urlOk\":true"), "{probe}");
        assert!(probe.contains("\"fdOk\":true"), "{probe}");
        assert!(probe.contains("\"textOk\":true"), "{probe}");
        assert!(probe.contains("\"blobOk\":true"), "{probe}");
        assert!(probe.contains("\"fileOk\":true"), "{probe}");
        assert!(probe.contains("\"wsType\":\"function\""), "{probe}");
        assert!(probe.contains("\"mcOk\":true"), "{probe}");
        assert!(probe.contains("\"bcOk\":true"), "{probe}");
        assert!(probe.contains("\"fetchOk\":true"), "{probe}");
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn wpt_cors_csp_and_referrer_enforcement() {
        let seen_preflight = Arc::new(AtomicBool::new(false));
        let seen_pf_bg = Arc::clone(&seen_preflight);
        let last_referer = Arc::new(std::sync::Mutex::new(String::new()));
        let lr_bg = Arc::clone(&last_referer);

        let cross = HttpSrv::start(Arc::new(move |method, path, raw| {
            for line in raw.lines() {
                if line.to_ascii_lowercase().starts_with("referer:") {
                    if let Ok(mut g) = lr_bg.lock() {
                        *g = line.to_owned();
                    }
                }
            }
            if method == "OPTIONS" && path == "/preflight" {
                seen_pf_bg.store(true, Ordering::Relaxed);
                return (
                    204,
                    String::from("text/plain"),
                    vec![
                        ("Access-Control-Allow-Origin", String::from("*")),
                        ("Access-Control-Allow-Headers", String::from("X-Helix-Test")),
                        ("Access-Control-Allow-Methods", String::from("GET, OPTIONS")),
                    ],
                    String::new(),
                );
            }
            match path {
                "/no-cors" => (
                    200,
                    String::from("text/plain"),
                    vec![],
                    String::from("SECRET"),
                ),
                "/allow-cors" => (
                    200,
                    String::from("text/plain"),
                    vec![("Access-Control-Allow-Origin", String::from("*"))],
                    String::from("OPEN"),
                ),
                "/preflight" => (
                    200,
                    String::from("text/plain"),
                    vec![("Access-Control-Allow-Origin", String::from("*"))],
                    String::from("PF_OK"),
                ),
                _ => (404, String::from("text/plain"), vec![], String::new()),
            }
        }));
        let cp = cross.port;

        let main = HttpSrv::start(Arc::new(move |_, path, _| {
            if path == "/csp" {
                let html = r"<!doctype html><script>window.__cspInlineRan = true;</script>";
                return (
                    200,
                    String::from("text/html"),
                    vec![("Content-Security-Policy", String::from("script-src 'none'"))],
                    String::from(html),
                );
            }
            let html = format!(
                r"<!doctype html><script>
                window.__sec = {{ noCorsBlocked: false, allowCorsText: null, preflightText: null }};
                fetch('http://127.0.0.1:{cp}/no-cors').then(function() {{
                  window.__sec.noCorsBlocked = false;
                }}).catch(function() {{
                  window.__sec.noCorsBlocked = true;
                }});
                fetch('http://127.0.0.1:{cp}/allow-cors').then(function(r) {{ return r.text(); }}).then(function(t) {{
                  window.__sec.allowCorsText = t;
                }});
                fetch('http://127.0.0.1:{cp}/preflight', {{ headers: {{ 'X-Helix-Test': '1' }} }}).then(function(r) {{ return r.text(); }}).then(function(t) {{
                  window.__sec.preflightText = t;
                }});
                </script>"
            );
            (
                200,
                String::from("text/html"),
                vec![("Referrer-Policy", String::from("no-referrer"))],
                html,
            )
        }));

        let url = format!("http://127.0.0.1:{}/sec", main.port);
        let probe = run_probe(&url, "JSON.stringify(window.__sec)", "1500");
        println!("WPT_RESULT[CORS_Referrer]={probe}");
        assert!(probe.contains("\"noCorsBlocked\":true"), "{probe}");
        assert!(probe.contains("\"allowCorsText\":\"OPEN\""), "{probe}");
        assert!(probe.contains("\"preflightText\":\"PF_OK\""), "{probe}");
        assert!(
            seen_preflight.load(Ordering::Relaxed),
            "CORS preflight OPTIONS not sent"
        );
        assert!(
            last_referer.lock().expect("lock").is_empty(),
            "Referrer-Policy: no-referrer leaked Referer header"
        );

        let csp_url = format!("http://127.0.0.1:{}/csp", main.port);
        let csp_probe = run_probe(&csp_url, "String(!!window.__cspInlineRan)", "1000");
        println!("WPT_RESULT[CSP]={csp_probe}");
        assert!(
            csp_probe.contains("PROBE_JSON=false"),
            "CSP script-src 'none' failed: {csp_probe}"
        );
    }

    #[test]
    fn wpt_storage_and_indexeddb_under_appcontainer() {
        let srv = HttpSrv::start(Arc::new(|_, _, _| {
            let html = r"<!doctype html><script>
            window.__st = { ls: null, ss: null, idbType: typeof indexedDB, idbOpen: 'pending', idbErr: null };
            try { localStorage.setItem('k', 'v'); window.__st.ls = localStorage.getItem('k'); } catch(e) { window.__st.ls = 'ERR:' + e.name; }
            try { sessionStorage.setItem('s', 'w'); window.__st.ss = sessionStorage.getItem('s'); } catch(e) { window.__st.ss = 'ERR:' + e.name; }
            try {
              var req = indexedDB.open('helix_test_db', 1);
              req.onupgradeneeded = function(e) {
                var db = e.target.result;
                db.createObjectStore('kv');
              };
              req.onsuccess = function(e) {
                var db = e.target.result;
                var tx = db.transaction('kv', 'readwrite');
                tx.objectStore('kv').put('ok_val', 'k1');
                tx.oncomplete = function() {
                  var tx2 = db.transaction('kv', 'readonly');
                  var g = tx2.objectStore('kv').get('k1');
                  g.onsuccess = function() { window.__st.idbOpen = 'ok:' + g.result; db.close(); };
                  g.onerror = function() { window.__st.idbOpen = 'get_err'; };
                };
              };
              req.onerror = function(e) { window.__st.idbOpen = 'err'; window.__st.idbErr = String(e.target.error); };
            } catch(e) { window.__st.idbOpen = 'throw'; window.__st.idbErr = e.name + ':' + e.message; }
            </script>";
            (200, String::from("text/html"), vec![], String::from(html))
        }));
        let url = format!("http://127.0.0.1:{}/idb", srv.port);
        let probe = run_probe(&url, "JSON.stringify(window.__st)", "4000");
        println!("WPT_RESULT[Storage_IDB]={probe}");
        assert!(probe.contains("\"ls\":\"v\""), "{probe}");
        assert!(probe.contains("\"ss\":\"w\""), "{probe}");
        assert!(probe.contains("\"idbOpen\":\"ok:ok_val\""), "{probe}");
    }
}
