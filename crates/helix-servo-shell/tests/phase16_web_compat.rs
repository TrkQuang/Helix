//! Phase 16 WP B: Expanded web compatibility & `bottles/` CWD-isolation integration test.
//!
//! Runs against the real `helix-servo.exe -M` binary inside Windows `AppContainer`
//! using a local HTTP/1.1 server (`127.0.0.1:0`) and `--probe-js`. Probes every Phase 16
//! API honestly (`PASS` vs `UNSUPPORTED` vs `FAIL`) with zero fake JS shims, and runs
//! inside an isolated temporary `current_dir` to verify zero `bottles/` CWD leakage.

#![cfg(all(feature = "servo-engine", windows))]
#![forbid(unsafe_code)]

mod phase16_web_compat {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    struct RawResp {
        head: String,
        body: Vec<u8>,
    }

    type Handler = Arc<dyn Fn(&str, &str) -> RawResp + Send + Sync>;

    struct CompatServer {
        port: u16,
        stop: Arc<AtomicBool>,
        join: Option<thread::JoinHandle<()>>,
    }

    impl CompatServer {
        fn start(handler: Handler) -> Result<Self, String> {
            let listener =
                TcpListener::bind("127.0.0.1:0").map_err(|e| format!("bind failed: {e}"))?;
            listener
                .set_nonblocking(true)
                .map_err(|e| format!("set_nonblocking failed: {e}"))?;
            let port = listener
                .local_addr()
                .map_err(|e| format!("local_addr failed: {e}"))?
                .port();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = Arc::clone(&stop);
            let join = thread::spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let h = Arc::clone(&handler);
                            thread::spawn(move || {
                                let _ = stream.set_nonblocking(false);
                                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                                let mut buf = [0_u8; 8192];
                                let Ok(n) = stream.read(&mut buf) else {
                                    return;
                                };
                                if n == 0 {
                                    return;
                                }
                                let raw = String::from_utf8_lossy(&buf[..n]);
                                let first = raw.lines().next().unwrap_or("");
                                let mut parts = first.split_whitespace();
                                let method = parts.next().unwrap_or("GET");
                                let path = parts.next().unwrap_or("/");
                                let resp = h(method, path);
                                let _ = stream.write_all(resp.head.as_bytes());
                                let _ = stream.write_all(&resp.body);
                            });
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Ok(Self {
                port,
                stop,
                join: Some(join),
            })
        }
    }

    impl Drop for CompatServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let _ = TcpStream::connect(("127.0.0.1", self.port));
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn create(prefix: &str) -> Result<Self, String> {
            let ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
            let dir = std::env::temp_dir().join(format!("{prefix}-{}-{ns}", std::process::id()));
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("failed to create temp dir {}: {e}", dir.display()))?;
            Ok(Self(dir))
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn response(status: &str, content_type: &str, body: &str) -> RawResp {
        let bytes = body.as_bytes().to_vec();
        RawResp {
            head: format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                bytes.len()
            ),
            body: bytes,
        }
    }

    fn run_probe(cwd: &Path, extra_args: &[&str], url: &str) -> Result<String, String> {
        let exe = PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"));
        let mut cmd = Command::new(&exe);
        cmd.current_dir(cwd).args([
            "-M",
            "--headless",
            "--width",
            "1280",
            "--height",
            "800",
            "--timeout-ms",
            "25000",
            "--auto-close-ms",
            "4500",
            "--probe-js",
            "JSON.stringify(window.__compat16)",
        ]);
        cmd.args(extra_args).arg(url);
        let out = cmd
            .output()
            .map_err(|e| format!("failed to spawn helix-servo: {e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        if !out.status.success() {
            return Err(format!(
                "helix-servo failed for {url}: {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
                out.status
            ));
        }
        stdout
            .lines()
            .find_map(|l| l.strip_prefix("PROBE_JSON=").map(ToOwned::to_owned))
            .ok_or_else(|| format!("missing PROBE_JSON line\nstdout:\n{stdout}\nstderr:\n{stderr}"))
    }

    #[allow(clippy::too_many_lines)]
    fn compat_html() -> &'static str {
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Helix Phase 16 Web Compat Probe</title>
<style>
  :root { --cq-pass: rgb(16, 185, 129); }
  body { margin: 0; font-family: sans-serif; }
  #flex { display: flex; gap: 8px; width: 208px; }
  #flex > div { flex: 1; height: 20px; }
  #grid { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; width: 208px; }
  #grid > div { height: 20px; }
  #sticky { position: sticky; top: 8px; }
  #xform { width: 40px; height: 40px; transform: translateX(24px) scale(1); }
  @keyframes hxPulse { from { opacity: 0.5; } to { opacity: 1; } }
  #anim { animation: hxPulse 0.25s linear 1; }
  #cqHost { container-type: inline-size; width: 320px; }
  #cqTarget { color: rgb(220, 38, 38); }
  @container (min-width: 200px) { #cqTarget { color: var(--cq-pass); } }
  #mqBox { color: rgb(220, 38, 38); }
  @media (min-width: 600px) { #mqBox { color: rgb(37, 99, 235); } }
  #flt { filter: blur(2px); }
  #bflt { backdrop-filter: blur(4px); }
  #tfill { -webkit-text-fill-color: rgb(5, 150, 105); }
  .sel-card { color: rgb(10, 20, 30); }
</style>
</head>
<body>
  <div id="malformed"><p><b>recover</div>
  <form id="hxForm">
    <input id="hxInput" name="q" type="text" required value="helix16">
    <select id="hxSelect" name="mode"><option value="compat" selected>Compat</option></select>
    <textarea id="hxArea" name="note">ok</textarea>
  </form>
  <template id="hxTpl"><span class="tpl-inner">TPL_OK</span></template>
  <div id="shadowHost"></div>
  <iframe id="hxFrame" src="/iframe.html" width="120" height="40"></iframe>
  <svg id="hxSvg" width="40" height="40" viewBox="0 0 40 40">
    <rect id="hxRect" x="4" y="4" width="32" height="32" fill="#10b981"></rect>
  </svg>
  <canvas id="hxCanvas2d" width="16" height="16"></canvas>
  <canvas id="hxCanvasGl" width="16" height="16"></canvas>
  <div id="flex"><div>A</div><div>B</div></div>
  <div id="grid"><div>1</div><div>2</div></div>
  <div id="sticky">S</div>
  <div id="xform">X</div>
  <div id="anim">M</div>
  <div id="cqHost"><div id="cqTarget">CQ</div></div>
  <div id="mqBox">MQ</div>
  <div id="flt">F</div>
  <div id="bflt">BF</div>
  <div id="tfill">TF</div>
  <div id="selWrap">
    <div class="sel-card has-kid"><span class="kid">K</span></div>
    <div class="sel-card plain">P</div>
  </div>
  <div id="mutTarget"></div>
  <div id="ioBox" style="width:40px;height:40px;background:#0ea5e9;"></div>
  <div id="evParent"><button id="evBtn" type="button">Go</button></div>

  <script type="module">
    import { esmVal } from '/mod.js';
    window.__compat16 = window.__compat16 || { html: {}, css: {}, js: {}, apis: {} };
    window.__compat16.js.esModules = (esmVal === 'ESM_OK') ? 'PASS' : 'FAIL:' + String(esmVal);
    try {
      const dyn = await import('/dyn.js');
      window.__compat16.js.dynamicImport = (dyn.dynVal === 'DYN_OK') ? 'PASS' : 'FAIL:' + String(dyn.dynVal);
    } catch (e) {
      window.__compat16.js.dynamicImport = 'FAIL:' + e.name + ':' + e.message;
    }
  </script>

  <script>
    window.__compat16 = window.__compat16 || { html: {}, css: {}, js: {}, apis: {} };
    const C = window.__compat16;
    function safe(fn) {
      try { return fn(); } catch (e) { return 'FAIL:' + e.name + ':' + e.message; }
    }

    // HTML
    C.html.malformedRecovery = safe(() => {
      const m = document.getElementById('malformed');
      return (m && m.querySelector('p') && m.querySelector('b') && m.textContent.trim() === 'recover') ? 'PASS' : 'FAIL';
    });
    C.html.forms = safe(() => {
      const form = document.getElementById('hxForm');
      const fd = new FormData(form);
      return (form.checkValidity() && fd.get('q') === 'helix16' && fd.get('mode') === 'compat' && fd.get('note') === 'ok') ? 'PASS' : 'FAIL';
    });
    C.html.template = safe(() => {
      const t = document.getElementById('hxTpl');
      const n = t && t.content ? t.content.querySelector('.tpl-inner') : null;
      return (n && n.textContent === 'TPL_OK') ? 'PASS' : 'FAIL';
    });
    C.html.customElements = safe(() => {
      class HxEl16 extends HTMLElement { connectedCallback() { this.dataset.ok = '1'; } }
      customElements.define('hx-compat-16', HxEl16);
      const el = document.createElement('hx-compat-16');
      document.body.appendChild(el);
      return el.dataset.ok === '1' ? 'PASS' : 'FAIL';
    });
    C.html.shadowDom = safe(() => {
      const host = document.getElementById('shadowHost');
      const sr = host.attachShadow({ mode: 'open' });
      sr.innerHTML = '<span>SR</span><slot></slot>';
      return (host.shadowRoot === sr && sr.querySelector('slot') !== null) ? 'PASS' : 'FAIL';
    });
    C.html.svg = safe(() => {
      const r = document.getElementById('hxSvg').getBoundingClientRect();
      return (r.width === 40 && r.height === 40) ? 'PASS' : 'FAIL:' + r.width + 'x' + r.height;
    });
    C.html.canvas2d = safe(() => {
      const ctx = document.getElementById('hxCanvas2d').getContext('2d');
      if (!ctx) return 'UNSUPPORTED:no-2d-context';
      ctx.fillStyle = 'rgb(16, 185, 129)';
      ctx.fillRect(0, 0, 16, 16);
      const px = ctx.getImageData(4, 4, 1, 1).data;
      return (px[0] === 16 && px[1] === 185 && px[2] === 129 && px[3] === 255) ? 'PASS' : 'FAIL';
    });

    // CSS
    C.css.flexbox = safe(() => {
      const k = document.querySelectorAll('#flex > div');
      const dx = Math.round(k[1].getBoundingClientRect().left - k[0].getBoundingClientRect().left);
      return (dx >= 100 && dx <= 116) ? 'PASS' : 'FAIL:dx=' + dx;
    });
    C.css.grid = safe(() => {
      const k = document.querySelectorAll('#grid > div');
      const dx = Math.round(k[1].getBoundingClientRect().left - k[0].getBoundingClientRect().left);
      return (dx >= 100 && dx <= 116) ? 'PASS' : 'FAIL:dx=' + dx;
    });
    C.css.sticky = safe(() => getComputedStyle(document.getElementById('sticky')).position === 'sticky' ? 'PASS' : 'UNSUPPORTED');
    C.css.transforms = safe(() => {
      const t = getComputedStyle(document.getElementById('xform')).transform;
      return (t && t !== 'none' && t.indexOf('24') !== -1) ? 'PASS' : 'FAIL:' + String(t);
    });
    C.css.animations = safe(() => getComputedStyle(document.getElementById('anim')).animationName === 'hxPulse' ? 'PASS' : 'UNSUPPORTED');
    C.css.filter = safe(() => {
      const f = getComputedStyle(document.getElementById('flt')).filter;
      return (f && f.indexOf('blur') !== -1) ? 'PASS' : 'UNSUPPORTED:' + String(f);
    });
    C.css.backdropFilter = safe(() => {
      const bf = getComputedStyle(document.getElementById('bflt')).backdropFilter;
      return (bf && bf.indexOf('blur') !== -1) ? 'PASS' : 'UNSUPPORTED:' + String(bf);
    });
    C.css.webkitTextFillColor = safe(() => {
      const tf = getComputedStyle(document.getElementById('tfill')).webkitTextFillColor;
      return (tf === 'rgb(5, 150, 105)') ? 'PASS' : 'UNSUPPORTED:' + String(tf);
    });
    C.css.hasSelector = (() => {
      try {
        return document.querySelectorAll('#selWrap .sel-card:has(.kid)').length === 1 ? 'PASS' : 'FAIL';
      } catch (e) {
        return 'UNSUPPORTED:' + e.name;
      }
    })();
    C.css.containerQueries = safe(() => {
      const c = getComputedStyle(document.getElementById('cqTarget')).color;
      return (c === 'rgb(16, 185, 129)') ? 'PASS' : 'UNSUPPORTED:color=' + c;
    });

    // JS & Observers
    C.js.intersectionObserver = 'PENDING';
    C.js.resizeObserver = 'PENDING';
    C.js.requestIdleCallback = (typeof window.requestIdleCallback === 'function') ? 'PASS' : 'UNSUPPORTED:missing';
    C.js.webAnimations = safe(() => {
      if (typeof Element.prototype.animate !== 'function') return 'UNSUPPORTED:missing';
      const a = document.getElementById('anim').animate([{ opacity: 0 }, { opacity: 1 }], { duration: 100 });
      return (a && typeof a.cancel === 'function') ? 'PASS' : 'FAIL';
    });
    safe(() => {
      if (typeof IntersectionObserver !== 'function') { C.js.intersectionObserver = 'UNSUPPORTED'; return; }
      const io = new IntersectionObserver((es) => {
        if (es.length > 0 && es[0].isIntersecting === true) { C.js.intersectionObserver = 'PASS'; io.disconnect(); }
      });
      io.observe(document.getElementById('ioBox'));
    });
    safe(() => {
      if (typeof ResizeObserver !== 'function') { C.js.resizeObserver = 'UNSUPPORTED'; return; }
      const ro = new ResizeObserver((es) => {
        if (es.length > 0 && Math.round(es[0].contentRect.width) === 40) { C.js.resizeObserver = 'PASS'; ro.disconnect(); }
      });
      ro.observe(document.getElementById('ioBox'));
    });

    // Phase 16 Web APIs
    C.apis.secureContext = Boolean(window.isSecureContext);
    C.apis.fetch = 'PENDING';
    C.apis.streams = 'PENDING';
    C.apis.indexedDB = 'PENDING';
    C.apis.broadcastChannel = 'PENDING';
    C.apis.cacheApi = 'PENDING';
    C.apis.serviceWorker = 'PENDING';
    C.apis.webCrypto = 'PENDING';
    C.apis.webAssembly = 'PENDING';

    C.apis.localStorage = safe(() => {
      localStorage.setItem('hx_p16', 'ok');
      return localStorage.getItem('hx_p16') === 'ok' ? 'PASS' : 'FAIL';
    });
    C.apis.sessionStorage = safe(() => {
      sessionStorage.setItem('hx_p16_s', 'ok');
      return sessionStorage.getItem('hx_p16_s') === 'ok' ? 'PASS' : 'FAIL';
    });

    fetch('/api/fetch.json')
      .then((r) => r.json())
      .then((d) => { C.apis.fetch = (d.ok === true && d.phase === 16) ? 'PASS' : 'FAIL'; })
      .catch((e) => { C.apis.fetch = 'FAIL:' + e.name; });

    (async () => {
      try {
        const resp = await fetch('/api/stream');
        const r = resp.body.getReader();
        const dec = new TextDecoder();
        let txt = '';
        while (true) {
          const step = await r.read();
          if (step.done) break;
          txt += dec.decode(step.value, { stream: true });
        }
        C.apis.streams = (txt === 'STREAM16_OK') ? 'PASS' : 'FAIL:' + txt;
      } catch (e) {
        C.apis.streams = 'FAIL:' + e.name;
      }
    })();

    safe(() => {
      if (typeof indexedDB === 'undefined') { C.apis.indexedDB = 'UNSUPPORTED'; return; }
      const req = indexedDB.open('hx_p16_db', 1);
      req.onupgradeneeded = (e) => { e.target.result.createObjectStore('kv'); };
      req.onsuccess = (e) => {
        const db = e.target.result;
        const tx = db.transaction('kv', 'readwrite');
        tx.objectStore('kv').put('idb16_ok', 'k');
        tx.oncomplete = () => {
          const tx2 = db.transaction('kv', 'readonly');
          const g = tx2.objectStore('kv').get('k');
          g.onsuccess = () => { C.apis.indexedDB = (g.result === 'idb16_ok') ? 'PASS' : 'FAIL'; db.close(); };
          g.onerror = () => { C.apis.indexedDB = 'FAIL:get'; db.close(); };
        };
        tx.onerror = () => { C.apis.indexedDB = 'FAIL:tx'; db.close(); };
      };
      req.onerror = (e) => { C.apis.indexedDB = 'FAIL:open-' + String(e.target.error); };
    });

    safe(() => {
      if (typeof BroadcastChannel !== 'function') { C.apis.broadcastChannel = 'UNSUPPORTED:missing'; return; }
      const bc1 = new BroadcastChannel('hx-p16-chan');
      const bc2 = new BroadcastChannel('hx-p16-chan');
      bc2.onmessage = (ev) => {
        C.apis.broadcastChannel = (ev.data === 'BC_OK') ? 'PASS' : 'FAIL:' + String(ev.data);
        bc1.close();
        bc2.close();
      };
      bc1.postMessage('BC_OK');
    });

    (async () => {
      if (typeof caches === 'undefined') { C.apis.cacheApi = 'UNSUPPORTED:missing'; return; }
      try {
        const cache = await caches.open('hx-p16-cache');
        await cache.put('/cached-item', new Response('CACHE_OK'));
        const hit = await cache.match('/cached-item');
        const txt = hit ? await hit.text() : '';
        C.apis.cacheApi = (txt === 'CACHE_OK') ? 'PASS' : 'FAIL:' + txt;
      } catch (e) {
        C.apis.cacheApi = 'FAIL:' + e.name + ':' + e.message;
      }
    })();

    (async () => {
      if (!('serviceWorker' in navigator) || !navigator.serviceWorker) {
        C.apis.serviceWorker = 'UNSUPPORTED:missing';
        return;
      }
      try {
        const reg = await navigator.serviceWorker.register('/sw.js');
        C.apis.serviceWorker = (reg && typeof reg.unregister === 'function') ? 'PASS' : 'FAIL:bad-reg';
        if (reg && reg.unregister) await reg.unregister();
      } catch (e) {
        C.apis.serviceWorker = 'FAIL:' + e.name + ':' + e.message;
      }
    })();

    safe(() => {
      if (typeof crypto === 'undefined' || !crypto.subtle) {
        C.apis.webCrypto = 'UNSUPPORTED:no-crypto-subtle';
        return;
      }
      crypto.subtle.digest('SHA-256', new TextEncoder().encode('helix16'))
        .then((buf) => { C.apis.webCrypto = (buf.byteLength === 32) ? 'PASS' : 'FAIL:len=' + buf.byteLength; })
        .catch((e) => { C.apis.webCrypto = 'FAIL:' + e.name + ':' + e.message; });
    });

    C.apis.webgl = safe(() => {
      const cv = document.getElementById('hxCanvasGl');
      if (cv.getContext('webgl2')) return 'PASS:webgl2';
      if (cv.getContext('webgl') || cv.getContext('experimental-webgl')) return 'PASS:webgl1';
      return 'UNSUPPORTED:no-webgl-context';
    });

    (async () => {
      if (typeof WebAssembly === 'undefined' || typeof WebAssembly.instantiate !== 'function') {
        C.apis.webAssembly = 'UNSUPPORTED:missing';
        return;
      }
      try {
        // Minimal valid WASM module: (module (func (export "add") (param i32 i32) (result i32) local.get 0 local.get 1 i32.add))
        const wasmBytes = new Uint8Array([
          0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
          0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f,
          0x03, 0x02, 0x01, 0x00,
          0x07, 0x07, 0x01, 0x03, 0x61, 0x64, 0x64, 0x00, 0x00,
          0x0a, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b
        ]);
        const res = await WebAssembly.instantiate(wasmBytes);
        C.apis.webAssembly = (res.instance.exports.add(19, 23) === 42) ? 'PASS' : 'FAIL:wrong-sum';
      } catch (e) {
        C.apis.webAssembly = 'FAIL:' + e.name + ':' + e.message;
      }
    })();

    C.apis.mediaSource = (typeof window.MediaSource === 'function' && typeof window.SourceBuffer === 'function')
      ? 'PASS'
      : 'UNSUPPORTED:missing';
  </script>
</body>
</html>"##
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn phase16_web_compat_and_bottles_isolation() -> Result<(), String> {
        let srv = CompatServer::start(Arc::new(|_method, path| match path {
            "/mod.js" => response(
                "200 OK",
                "application/javascript; charset=utf-8",
                "export const esmVal = 'ESM_OK';",
            ),
            "/dyn.js" => response(
                "200 OK",
                "application/javascript; charset=utf-8",
                "export const dynVal = 'DYN_OK';",
            ),
            "/sw.js" => response(
                "200 OK",
                "application/javascript; charset=utf-8",
                "self.addEventListener('install', () => {});",
            ),
            "/iframe.html" => response(
                "200 OK",
                "text/html; charset=utf-8",
                "<!doctype html><body><p id='if-p'>IFRAME_OK</p></body>",
            ),
            "/api/fetch.json" => response(
                "200 OK",
                "application/json; charset=utf-8",
                r#"{"ok":true,"phase":16}"#,
            ),
            "/api/stream" => response("200 OK", "text/plain; charset=utf-8", "STREAM16_OK"),
            _ => response("200 OK", "text/html; charset=utf-8", compat_html()),
        }))?;

        let url = format!("http://127.0.0.1:{}/", srv.port);

        // 1. Private mode inside isolated CWD must NOT create `bottles/` in CWD.
        let private_cwd = TempDirGuard::create("hx16-compat-priv-cwd")?;
        let json = run_probe(private_cwd.path(), &["--private"], &url)?;
        println!("PHASE16_COMPAT_JSON={json}");
        assert!(
            !private_cwd.path().join("bottles").exists(),
            "private mode leaked bottles/ into CWD: {}",
            private_cwd.path().display()
        );

        // 2. Normal mode with explicit `--user-data-dir` must put Servo storage under user_data_dir,
        //    NOT in CWD.
        let normal_cwd = TempDirGuard::create("hx16-compat-norm-cwd")?;
        let user_data = TempDirGuard::create("hx16-compat-userdata")?;
        let ud_str = user_data.path().to_string_lossy().into_owned();
        let json_norm = run_probe(normal_cwd.path(), &["--user-data-dir", &ud_str], &url)?;
        println!("PHASE16_COMPAT_NORMAL_JSON={json_norm}");
        assert!(
            !normal_cwd.path().join("bottles").exists(),
            "normal mode with --user-data-dir leaked bottles/ into CWD: {}",
            normal_cwd.path().display()
        );
        assert!(
            user_data.path().join("servo-profile").exists(),
            "expected <user_data_dir>/servo-profile to be created"
        );

        assert!(
            json.starts_with('{') && json.ends_with('}'),
            "invalid JSON: {json}"
        );
        for required_key in [
            "\"hasSelector\":",
            "\"containerQueries\":",
            "\"webCrypto\":",
            "\"requestIdleCallback\":",
            "\"resizeObserver\":",
            "\"intersectionObserver\":",
            "\"broadcastChannel\":",
            "\"cacheApi\":",
            "\"serviceWorker\":",
            "\"webgl\":",
            "\"webAssembly\":",
            "\"mediaSource\":",
            "\"webAnimations\":",
            "\"webkitTextFillColor\":",
            "\"indexedDB\":",
            "\"localStorage\":",
            "\"fetch\":",
            "\"streams\":",
        ] {
            assert!(
                json.contains(required_key),
                "missing {required_key} in {json}"
            );
        }

        // Baseline APIs guaranteed on Servo 0.9.0 with Phase 16 prefs.
        // Upstream-unavailable APIs (:has(), @container, crypto.subtle, requestIdleCallback,
        // WebGL, MSE) are recorded honestly in PHASE16_COMPAT_JSON without fake assertions.
        for baseline_pass in [
            "\"malformedRecovery\":\"PASS\"",
            "\"forms\":\"PASS\"",
            "\"template\":\"PASS\"",
            "\"customElements\":\"PASS\"",
            "\"shadowDom\":\"PASS\"",
            "\"svg\":\"PASS\"",
            "\"canvas2d\":\"PASS\"",
            "\"flexbox\":\"PASS\"",
            "\"grid\":\"PASS\"",
            "\"sticky\":\"PASS\"",
            "\"transforms\":\"PASS\"",
            "\"animations\":\"PASS\"",
            "\"filter\":\"PASS\"",
            "\"backdropFilter\":\"PASS\"",
            "\"webkitTextFillColor\":\"PASS\"",
            "\"esModules\":\"PASS\"",
            "\"dynamicImport\":\"PASS\"",
            "\"intersectionObserver\":\"PASS\"",
            "\"resizeObserver\":\"PASS\"",
            "\"fetch\":\"PASS\"",
            "\"streams\":\"PASS\"",
            "\"localStorage\":\"PASS\"",
            "\"sessionStorage\":\"PASS\"",
            "\"indexedDB\":\"PASS\"",
            "\"webAssembly\":\"PASS\"",
        ] {
            assert!(
                json.contains(baseline_pass),
                "baseline compatibility assertion failed: {baseline_pass}\nPHASE16_COMPAT_JSON={json}"
            );
        }

        Ok(())
    }
}
