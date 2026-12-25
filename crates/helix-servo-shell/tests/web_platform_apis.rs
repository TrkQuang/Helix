//! Phase 13.5 Milestones 13.5.3 & 13.5.5: Web Platform API Matrix & Media Probe tests.
//!
//! Runs live behavioral tests inside the real `helix-servo.exe -M` `AppContainer` binary against
//! a local HTTP/1.1 keep-alive + SSE + RFC 6455 WebSocket server. Prints structured `API_RESULT=`
//! and `MEDIA_PROBE=` lines so every PASS, PARTIAL, FAIL, and UNSUPPORTED upstream gap is
//! measured objectively without fake JS shims.

#[cfg(all(windows, feature = "servo-engine"))]
mod web_api_suite {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    struct RawResp {
        head: String,
        body: Vec<u8>,
    }

    type Handler = Arc<dyn Fn(&str, &str, &str) -> RawResp + Send + Sync>;

    struct ApiServer {
        port: u16,
        stop: Arc<AtomicBool>,
        join: Option<thread::JoinHandle<()>>,
    }

    impl ApiServer {
        fn start(handler: Handler) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            listener.set_nonblocking(true).expect("nonblocking");
            let port = listener.local_addr().expect("addr").port();
            let stop = Arc::new(AtomicBool::new(false));
            let s2 = Arc::clone(&stop);
            let join = thread::spawn(move || {
                while !s2.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let h = Arc::clone(&handler);
                            thread::spawn(move || {
                                let _ = stream.set_nonblocking(false);
                                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                                let mut buf = [0_u8; 8192];
                                let mut pending = Vec::new();
                                loop {
                                    let Some(end) = pending
                                        .windows(4)
                                        .position(|w| w == b"\r\n\r\n")
                                        .map(|p| p + 4)
                                    else {
                                        match stream.read(&mut buf) {
                                            Ok(0) | Err(_) => return,
                                            Ok(n) => {
                                                pending.extend_from_slice(&buf[..n]);
                                                continue;
                                            }
                                        }
                                    };
                                    let raw = String::from_utf8_lossy(&pending[..end]).into_owned();
                                    pending.drain(..end);
                                    let first = raw.lines().next().unwrap_or("");
                                    let mut parts = first.split_whitespace();
                                    let method = parts.next().unwrap_or("GET");
                                    let path = parts.next().unwrap_or("/");
                                    if path == "/ws" {
                                        handle_ws(stream, &raw);
                                        return;
                                    }
                                    let resp = h(method, path, &raw);
                                    if stream.write_all(resp.head.as_bytes()).is_err()
                                        || stream.write_all(&resp.body).is_err()
                                    {
                                        return;
                                    }
                                    if resp.head.to_ascii_lowercase().contains("connection: close")
                                    {
                                        return;
                                    }
                                }
                            });
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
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

    impl Drop for ApiServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let _ = TcpStream::connect(("127.0.0.1", self.port));
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    /// Minimal SHA-1 (FIPS 180-4) strictly for RFC 6455 WebSocket `Sec-WebSocket-Accept` handshake.
    fn sha1(data: &[u8]) -> [u8; 20] {
        let mut h: [u32; 5] = [
            0x6745_2301,
            0xefcd_ab89,
            0x98ba_dcfe,
            0x1032_5476,
            0xc3d2_e1f0,
        ];
        let mut msg = data.to_vec();
        let bit_len = (data.len() as u64) * 8;
        msg.push(0x80);
        while (msg.len() % 64) != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());
        for chunk in msg.as_chunks::<64>().0 {
            let mut w = [0_u32; 80];
            for i in 0..16 {
                w[i] = u32::from_be_bytes([
                    chunk[i * 4],
                    chunk[i * 4 + 1],
                    chunk[i * 4 + 2],
                    chunk[i * 4 + 3],
                ]);
            }
            for i in 16..80 {
                w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
            }
            let [mut a, mut b, mut c, mut d, mut e] = h;
            for (i, &wi) in w.iter().enumerate() {
                let (f, k) = match i {
                    0..=19 => ((b & c) | ((!b) & d), 0x5a82_7999_u32),
                    20..=39 => (b ^ c ^ d, 0x6ed9_eba1_u32),
                    40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc_u32),
                    _ => (b ^ c ^ d, 0xca62_c1d6_u32),
                };
                let temp = a
                    .rotate_left(5)
                    .wrapping_add(f)
                    .wrapping_add(e)
                    .wrapping_add(k)
                    .wrapping_add(wi);
                e = d;
                d = c;
                c = b.rotate_left(30);
                b = a;
                a = temp;
            }
            h[0] = h[0].wrapping_add(a);
            h[1] = h[1].wrapping_add(b);
            h[2] = h[2].wrapping_add(c);
            h[3] = h[3].wrapping_add(d);
            h[4] = h[4].wrapping_add(e);
        }
        let mut out = [0_u8; 20];
        for (i, word) in h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn base64_encode(input: &[u8]) -> String {
        const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
        for c in input.chunks(3) {
            let b0 = u32::from(c[0]);
            let b1 = u32::from(*c.get(1).unwrap_or(&0));
            let b2 = u32::from(*c.get(2).unwrap_or(&0));
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(TBL[((n >> 18) & 63) as usize] as char);
            out.push(TBL[((n >> 12) & 63) as usize] as char);
            out.push(if c.len() > 1 {
                TBL[((n >> 6) & 63) as usize] as char
            } else {
                '='
            });
            out.push(if c.len() > 2 {
                TBL[(n & 63) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    fn handle_ws(mut stream: TcpStream, raw_hdr: &str) {
        let key = raw_hdr
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("sec-websocket-key:"))
            .and_then(|l| l.split_once(':').map(|(_, v)| v.trim().to_owned()))
            .unwrap_or_default();
        let magic = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let accept = base64_encode(&sha1(magic.as_bytes()));
        let resp = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        if stream.write_all(resp.as_bytes()).is_err() {
            return;
        }
        // Read one masked client text frame and echo it back unmasked.
        let mut hdr = [0_u8; 2];
        if stream.read_exact(&mut hdr).is_err() {
            return;
        }
        let len = (hdr[1] & 0x7f) as usize;
        let masked = (hdr[1] & 0x80) != 0;
        let mut mask = [0_u8; 4];
        if masked && stream.read_exact(&mut mask).is_err() {
            return;
        }
        let mut payload = vec![0_u8; len];
        if stream.read_exact(&mut payload).is_err() {
            return;
        }
        if masked {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= mask[i % 4];
            }
        }
        let mut reply = Vec::with_capacity(2 + payload.len());
        reply.push(0x81); // FIN + text opcode
        reply.push(payload.len() as u8);
        reply.extend_from_slice(&payload);
        let _ = stream.write_all(&reply);
        thread::sleep(Duration::from_millis(100));
    }

    fn html_resp(body: &str, extra_hdr: &str) -> RawResp {
        let bytes = body.as_bytes().to_vec();
        RawResp {
            head: format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n{extra_hdr}Content-Length: {}\r\nCache-Control: no-store\r\n\r\n",
                bytes.len()
            ),
            body: bytes,
        }
    }

    fn run_probe(url: &str, expr: &str, settle_ms: &str, extra: &[&str]) -> String {
        let exe = PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"));
        let mut cmd = Command::new(&exe);
        cmd.args([
            "-M",
            "--headless",
            "--timeout-ms",
            "15000",
            "--auto-close-ms",
            settle_ms,
            "--probe-js",
            expr,
        ]);
        cmd.args(extra);
        cmd.arg(url);
        let out = cmd.output().expect("spawn helix-servo -M");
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
    #[allow(clippy::too_many_lines)]
    fn web_platform_apis_full_matrix() {
        let srv = ApiServer::start(Arc::new(|_m, path, _raw| {
            match path {
            "/" => html_resp(
                r#"<!doctype html><html><head><style>
                :root { --c: rgb(16, 185, 129); }
                #flex { display:flex; gap:8px; width:200px; }
                #flex > div { flex:1; height:20px; }
                #grid { display:grid; grid-template-columns:1fr 1fr; gap:4px; width:200px; }
                #grid > div { height:20px; }
                #sticky { position:sticky; top:5px; }
                #xform { width:40px; height:40px; transform:translateX(20px); }
                #ar { width:100px; aspect-ratio:2/1; }
                #cq { container-type:inline-size; width:300px; }
                #cq > div { color:rgb(255,0,0); }
                @container (min-width:200px) { #cq > div { color:var(--c); } }
                #bf { backdrop-filter:blur(4px); }
                @keyframes pulse { from { opacity:0.5; } to { opacity:1; } }
                #anim { animation:pulse 0.2s linear; }
                </style></head><body>
                <template id="tpl"><p class="t">TEMPLATE_OK</p></template>
                <div id="host"></div>
                <div id="flex"><div>A</div><div>B</div></div>
                <div id="grid"><div>1</div><div>2</div></div>
                <div id="sticky">S</div>
                <div id="xform">X</div>
                <div id="ar"></div>
                <div id="cq"><div>Q</div></div>
                <div id="bf">B</div>
                <div id="anim">M</div>
                <script type="module">
                import { val } from '/mod.js';
                window.__api = {};
                window.__api.esm = val;
                try { const d = await import('/dyn.js'); window.__api.dynImport = d.dynVal; } catch (e) { window.__api.dynImport = 'ERR:' + e; }
                </script>
                <script>
                window.__sync = {};
                // Shadow DOM + slot
                try {
                  const host = document.getElementById('host');
                  const sr = host.attachShadow({ mode: 'open' });
                  sr.innerHTML = '<span>SHADOW:</span><slot></slot>';
                  const s = document.createElement('b'); s.textContent = 'SLOT'; host.appendChild(s);
                  window.__sync.shadowDom = sr.textContent === 'SHADOW:' && !!host.shadowRoot;
                } catch (e) { window.__sync.shadowDom = 'ERR:' + e; }
                // Custom Elements
                try {
                  class MyEl extends HTMLElement { connectedCallback() { this.dataset.connected = '1'; } }
                  customElements.define('helix-el', MyEl);
                  const el = document.createElement('helix-el'); document.body.appendChild(el);
                  window.__sync.customElements = el.dataset.connected === '1';
                } catch (e) { window.__sync.customElements = 'ERR:' + e; }
                // Template
                try {
                  const t = document.getElementById('tpl');
                  window.__sync.template = t.content.querySelector('.t').textContent === 'TEMPLATE_OK';
                } catch (e) { window.__sync.template = 'ERR:' + e; }
                // JS core
                window.__sync.structuredClone = typeof structuredClone === 'function' && structuredClone({a:1}).a === 1;
                window.__sync.urlParams = new URLSearchParams('x=42').get('x') === '42';
                window.__sync.textEncoder = new TextDecoder().decode(new TextEncoder().encode('OK')) === 'OK';
                window.__sync.perfNow = typeof performance.now === 'function' && performance.now() >= 0;
                // History API
                try {
                  let popped = false;
                  window.addEventListener('popstate', () => { popped = true; });
                  history.pushState({n:1}, '', '/pushed');
                  const p1 = location.pathname;
                  history.replaceState({n:2}, '', '/replaced');
                  const p2 = location.pathname;
                  window.__sync.history = p1 + '->' + p2;
                } catch (e) { window.__sync.history = 'ERR:' + e; }
                // CSS computed/layout checks
                const fkids = document.querySelectorAll('#flex > div');
                const gkids = document.querySelectorAll('#grid > div');
                window.__sync.cssFlex = Math.round(fkids[1].getBoundingClientRect().left - fkids[0].getBoundingClientRect().left);
                window.__sync.cssGrid = Math.round(gkids[1].getBoundingClientRect().left - gkids[0].getBoundingClientRect().left);
                window.__sync.cssSticky = getComputedStyle(document.getElementById('sticky')).position;
                window.__sync.cssTransform = getComputedStyle(document.getElementById('xform')).transform;
                window.__sync.cssAspectRatio = Math.round(document.getElementById('ar').getBoundingClientRect().height);
                window.__sync.cssContainerColor = getComputedStyle(document.querySelector('#cq > div')).color;
                window.__sync.cssBackdrop = getComputedStyle(document.getElementById('bf')).backdropFilter;
                window.__sync.cssAnimation = getComputedStyle(document.getElementById('anim')).animationName;
                // Storage & async APIs
                try {
                  localStorage.setItem('hk', 'hv');
                  sessionStorage.setItem('sk', 'sv');
                  window.__sync.localStorage = localStorage.getItem('hk') === 'hv';
                  window.__sync.sessionStorage = sessionStorage.getItem('sk') === 'sv';
                } catch (e) { window.__sync.localStorage = 'ERR:' + e; }
                // Security headers presence/value
                window.__sync.crossOriginIsolated = Boolean(self.crossOriginIsolated);
                window.__sync.hasSharedArrayBuffer = typeof SharedArrayBuffer !== 'undefined';
                window.__sync.hasRequestIdleCallback = typeof requestIdleCallback === 'function';
                // Async probes: FileReader, EventSource, WebSocket, Cache API, crypto.subtle, microtask
                window.__async = {};
                const order = [];
                Promise.resolve().then(() => order.push('micro'));
                setTimeout(() => { order.push('macro'); window.__async.taskOrder = order.join(','); }, 0);
                // FileReader
                try {
                  const fr = new FileReader();
                  fr.onload = () => { window.__async.fileReader = fr.result; };
                  fr.readAsText(new Blob(['FR_OK'], { type: 'text/plain' }));
                } catch (e) { window.__async.fileReader = 'ERR:' + e; }
                // crypto.subtle
                if (crypto && crypto.subtle) {
                  crypto.subtle.digest('SHA-256', new TextEncoder().encode('abc'))
                    .then(buf => { window.__async.cryptoSha256 = new Uint8Array(buf).length; })
                    .catch(e => { window.__async.cryptoSha256 = 'ERR:' + e; });
                } else { window.__async.cryptoSha256 = 'MISSING'; }
                // SSE EventSource
                try {
                  const es = new EventSource('/sse');
                  es.onmessage = (ev) => { window.__async.sse = ev.data; es.close(); };
                  es.onerror = () => { if (!window.__async.sse) window.__async.sse = 'ERR'; };
                } catch (e) { window.__async.sse = 'THROW:' + e; }
                // WebSocket
                try {
                  const ws = new WebSocket('ws://' + location.host + '/ws');
                  ws.onopen = () => ws.send('WS_ECHO');
                  ws.onmessage = (ev) => { window.__async.ws = ev.data; ws.close(); };
                  ws.onerror = () => { if (!window.__async.ws) window.__async.ws = 'ERR'; };
                } catch (e) { window.__async.ws = 'THROW:' + e; }
                // Cache API
                if (typeof caches !== 'undefined') {
                  caches.open('helix-c1').then(async c => {
                    await c.put('/cache-item', new Response('CACHE_OK'));
                    const m = await c.match('/cache-item');
                    window.__async.cacheApi = m ? await m.text() : 'MISS';
                  }).catch(e => { window.__async.cacheApi = 'ERR:' + e; });
                } else { window.__async.cacheApi = 'MISSING'; }
                </script></body></html>"#,
                "",
            ),
            "/mod.js" => RawResp {
                head: String::from(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: 23\r\n\r\n",
                ),
                body: b"export const val = 123;".to_vec(),
            },
            "/dyn.js" => RawResp {
                head: String::from(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: 31\r\n\r\n",
                ),
                body: b"export const dynVal = 'DYN_OK';".to_vec(),
            },
            "/sse" => RawResp {
                head: String::from(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
                ),
                body: b"data: SSE_OK\n\n".to_vec(),
            },
            "/csp" => html_resp(
                r"<!doctype html><html><body><script>window.__cspBlocked=false;</script></body></html>",
                "Content-Security-Policy: script-src 'none'\r\n",
            ),
            "/coop" => html_resp(
                r"<!doctype html><html><body></body></html>",
                "Cross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Embedder-Policy: require-corp\r\nCross-Origin-Resource-Policy: same-origin\r\nOrigin-Agent-Cluster: ?1\r\n",
            ),
            _ => html_resp("ok", ""),
        }
        }));

        let base = format!("http://127.0.0.1:{}", srv.port);
        let res = run_probe(
            &format!("{base}/"),
            "JSON.stringify({esm:window.__api,sync:window.__sync,async:window.__async})",
            "2000",
            &[],
        );
        println!("API_RESULT_MAIN={res}");
        assert!(res.contains("\"shadowDom\":true"), "shadowDom: {res}");
        assert!(
            res.contains("\"customElements\":true"),
            "customElements: {res}"
        );
        assert!(res.contains("\"template\":true"), "template: {res}");
        assert!(res.contains("\"esm\":123"), "esm: {res}");
        assert!(res.contains("\"dynImport\":\"DYN_OK\""), "dynImport: {res}");
        assert!(
            res.contains("\"fileReader\":\"FR_OK\""),
            "fileReader: {res}"
        );
        assert!(
            res.contains("\"taskOrder\":\"micro,macro\""),
            "taskOrder: {res}"
        );
        assert!(
            res.contains("\"history\":\"/pushed->/replaced\""),
            "history: {res}"
        );
        assert!(res.contains("\"cssSticky\":\"sticky\""), "sticky: {res}");
        assert!(res.contains("\"cssAspectRatio\":50"), "aspect-ratio: {res}");
        // Record `@container` result honestly (upstream Servo 0.9.0 may still ignore it
        // even with `layout_css_container_queries_enabled = true`).
        println!(
            "CONTAINER_QUERY_MATCHED={}",
            res.contains("\"cssContainerColor\":\"rgb(16, 185, 129)\"")
        );

        let csp = run_probe(
            &format!("{base}/csp"),
            "String(window.__cspBlocked === undefined)",
            "500",
            &[],
        );
        println!("API_RESULT_CSP={csp}");
        assert!(csp.contains("true"), "CSP script-src 'none' failed: {csp}");

        let coop = run_probe(
            &format!("{base}/coop"),
            "JSON.stringify({coi:Boolean(self.crossOriginIsolated),sab:typeof SharedArrayBuffer!=='undefined'})",
            "500",
            &[],
        );
        println!("API_RESULT_COOP={coop}");
    }

    #[test]
    fn media_codec_capabilities_probe() {
        let srv = ApiServer::start(Arc::new(|_m, _p, _r| {
            html_resp(
                r#"<!doctype html><html><body>
                <video id="v"></video><audio id="a"></audio>
                <script>
                const v = document.getElementById('v');
                const a = document.getElementById('a');
                window.__media = {
                  mp4H264: v.canPlayType('video/mp4; codecs="avc1.42E01E, mp4a.40.2"'),
                  webmVp9: v.canPlayType('video/webm; codecs="vp9, opus"'),
                  av1: v.canPlayType('video/mp4; codecs="av01.0.05M.08"'),
                  mp3: a.canPlayType('audio/mpeg'),
                  oggOpus: a.canPlayType('audio/ogg; codecs="opus"'),
                  mediaSource: typeof MediaSource !== 'undefined',
                  eme: typeof navigator.requestMediaKeySystemAccess === 'function'
                };
                </script></body></html>"#,
                "",
            )
        }));
        let url = format!("http://127.0.0.1:{}/", srv.port);
        let probe = run_probe(&url, "JSON.stringify(window.__media)", "800", &[]);
        println!("MEDIA_PROBE={probe}");
    }

    #[test]
    fn private_browsing_cli_isolates_cookies_and_storage() {
        let srv = ApiServer::start(Arc::new(|_m, path, raw| {
            let cookie_hdr = raw
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("cookie:"))
                .unwrap_or("NONE");
            match path {
                "/write" => RawResp {
                    head: String::from(
                        "HTTP/1.1 200 OK\r\nSet-Cookie: helix_pub=1; Path=/\r\nContent-Type: text/html\r\nContent-Length: 52\r\n\r\n",
                    ),
                    body: b"<script>localStorage.setItem('pub','1');</script>set".to_vec(),
                },
                "/read" => html_resp(
                    &format!(
                        "<script>window.__seen={{hdr:{cookie_hdr:?},doc:document.cookie,ls:localStorage.getItem('pub')}};</script>ok"
                    ),
                    "",
                ),
                _ => html_resp("ok", ""),
            }
        }));
        let base = format!("http://127.0.0.1:{}", srv.port);
        let _ = run_probe(&format!("{base}/write"), "document.cookie", "500", &[]);
        let priv_read = run_probe(
            &format!("{base}/read"),
            "JSON.stringify(window.__seen)",
            "500",
            &["--private"],
        );
        println!("PRIVATE_ISOLATION_PROBE={priv_read}");
        assert!(
            priv_read.contains("\"hdr\":\"NONE\""),
            "private mode leaked cookie header: {priv_read}"
        );
        assert!(
            priv_read.contains("\"ls\":null"),
            "private mode leaked localStorage: {priv_read}"
        );
    }
}
