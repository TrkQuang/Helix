//! Phase 15 WP B: Real-engine web compatibility matrix integration test.
//!
//! Runs against the real `helix-servo.exe -M` binary inside Windows `AppContainer`
//! using a local HTTP/1.1 server (`127.0.0.1:0`) and `--probe-js`. Covers HTML,
//! CSS, JS, and Web APIs and prints an objective `COMPAT_MATRIX_JSON={...}` line
//! without faking or shimming unsupported upstream Servo `0.9.0` capabilities.

#![cfg(all(feature = "servo-engine", windows))]
#![forbid(unsafe_code)]

mod phase15_web_compat {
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

    fn run_probe(url: &str, expr: &str, settle_ms: &str) -> Result<String, String> {
        let exe = PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"));
        let out = Command::new(&exe)
            .args([
                "-M",
                "--headless",
                "--private",
                "--width",
                "1280",
                "--height",
                "800",
                "--timeout-ms",
                "20000",
                "--auto-close-ms",
                settle_ms,
                "--probe-js",
                expr,
                url,
            ])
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
<title>Helix Phase 15 Web Compat Matrix</title>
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
  #respBox { width: 50vw; height: 10px; }
  .sel-card { color: rgb(10, 20, 30); }
</style>
</head>
<body>
  <!-- Malformed HTML recovery fixture (unclosed <p> and misnested <b>) -->
  <div id="malformed"><p><b>recover</div>
  <form id="hxForm">
    <input id="hxInput" name="q" type="text" required value="helix">
    <select id="hxSelect" name="mode"><option value="fast" selected>Fast</option></select>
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
  <div id="respBox"></div>
  <div id="selWrap">
    <div class="sel-card has-kid"><span class="kid">K</span></div>
    <div class="sel-card plain">P</div>
  </div>
  <div id="mutTarget"></div>
  <div id="ioBox" style="width:40px;height:40px;background:#0ea5e9;"></div>
  <div id="evParent"><button id="evBtn" type="button">Go</button></div>

  <script type="module">
    import { esmVal } from '/mod.js';
    window.__compat = window.__compat || { html: {}, css: {}, js: {}, apis: {} };
    window.__compat.js.esModules = (esmVal === 'ESM_OK') ? 'PASS' : 'FAIL:' + String(esmVal);
    try {
      const dyn = await import('/dyn.js');
      window.__compat.js.dynamicImport = (dyn.dynVal === 'DYN_OK') ? 'PASS' : 'FAIL:' + String(dyn.dynVal);
    } catch (e) {
      window.__compat.js.dynamicImport = 'FAIL:' + e.name + ':' + e.message;
    }
  </script>

  <script>
    window.__compat = window.__compat || { html: {}, css: {}, js: {}, apis: {} };
    const C = window.__compat;

    function safe(fn) {
      try { return fn(); } catch (e) { return 'ERR:' + e.name + ':' + e.message; }
    }

    // ---------------- HTML ----------------
    C.html.malformedRecovery = safe(() => {
      const m = document.getElementById('malformed');
      const ok = !!(m && m.querySelector('p') && m.querySelector('b') && m.textContent.trim() === 'recover');
      return ok ? 'PASS' : 'FAIL:' + (m ? m.innerHTML : 'missing');
    });

    C.html.forms = safe(() => {
      const form = document.getElementById('hxForm');
      const fd = new FormData(form);
      const valid = form.checkValidity();
      const ok = valid && fd.get('q') === 'helix' && fd.get('mode') === 'fast' && fd.get('note') === 'ok';
      return ok ? 'PASS' : 'FAIL:valid=' + valid + ',q=' + fd.get('q');
    });

    C.html.template = safe(() => {
      const t = document.getElementById('hxTpl');
      const node = t && t.content ? t.content.querySelector('.tpl-inner') : null;
      return (node && node.textContent === 'TPL_OK') ? 'PASS' : 'FAIL';
    });

    C.html.customElements = safe(() => {
      class HxEl extends HTMLElement {
        connectedCallback() { this.dataset.connected = 'yes'; }
      }
      customElements.define('hx-compat-el', HxEl);
      const el = document.createElement('hx-compat-el');
      document.body.appendChild(el);
      return el.dataset.connected === 'yes' ? 'PASS' : 'FAIL';
    });

    C.html.shadowDom = safe(() => {
      const host = document.getElementById('shadowHost');
      const sr = host.attachShadow({ mode: 'open' });
      sr.innerHTML = '<span>SR:</span><slot></slot>';
      const light = document.createElement('em');
      light.textContent = 'SL';
      host.appendChild(light);
      return (host.shadowRoot === sr && sr.querySelector('slot') !== null) ? 'PASS' : 'FAIL';
    });

    C.html.iframe = 'PENDING';
    const hxFrame = document.getElementById('hxFrame');
    function checkFrame() {
      C.html.iframe = safe(() => {
        const doc = hxFrame.contentDocument;
        const p = doc ? doc.getElementById('if-p') : null;
        return (p && p.textContent === 'IFRAME_OK') ? 'PASS' : 'FAIL:' + (p ? p.textContent : 'no-doc');
      });
    }
    hxFrame.addEventListener('load', checkFrame);

    C.html.svg = safe(() => {
      const svg = document.getElementById('hxSvg');
      const rect = document.getElementById('hxRect');
      const r = svg.getBoundingClientRect();
      return (svg && rect && r.width === 40 && r.height === 40) ? 'PASS' : 'FAIL:' + r.width + 'x' + r.height;
    });

    C.html.canvas2d = safe(() => {
      const cv = document.getElementById('hxCanvas2d');
      const ctx = cv.getContext('2d');
      if (!ctx) return 'UNSUPPORTED:no-2d-context';
      ctx.fillStyle = 'rgb(16, 185, 129)';
      ctx.fillRect(0, 0, 16, 16);
      const px = ctx.getImageData(4, 4, 1, 1).data;
      return (px[0] === 16 && px[1] === 185 && px[2] === 129 && px[3] === 255)
        ? 'PASS'
        : 'FAIL:rgba=' + Array.from(px).join(',');
    });

    // ---------------- CSS ----------------
    C.css.flexbox = safe(() => {
      const kids = document.querySelectorAll('#flex > div');
      const dx = Math.round(kids[1].getBoundingClientRect().left - kids[0].getBoundingClientRect().left);
      return (dx >= 100 && dx <= 116) ? 'PASS:dx=' + dx : 'FAIL:dx=' + dx;
    });

    C.css.grid = safe(() => {
      const kids = document.querySelectorAll('#grid > div');
      const dx = Math.round(kids[1].getBoundingClientRect().left - kids[0].getBoundingClientRect().left);
      return (dx >= 100 && dx <= 116) ? 'PASS:dx=' + dx : 'FAIL:dx=' + dx;
    });

    C.css.sticky = safe(() => {
      const pos = getComputedStyle(document.getElementById('sticky')).position;
      return pos === 'sticky' ? 'PASS' : 'UNSUPPORTED:' + pos;
    });

    C.css.transforms = safe(() => {
      const t = getComputedStyle(document.getElementById('xform')).transform;
      return (t && t !== 'none' && t.indexOf('24') !== -1) ? 'PASS:' + t : 'FAIL:' + String(t);
    });

    C.css.animations = safe(() => {
      const name = getComputedStyle(document.getElementById('anim')).animationName;
      return (name === 'hxPulse') ? 'PASS' : 'UNSUPPORTED:' + String(name);
    });

    C.css.containerQueries = safe(() => {
      const c = getComputedStyle(document.getElementById('cqTarget')).color;
      return (c === 'rgb(16, 185, 129)') ? 'PASS' : 'UNSUPPORTED:color=' + c;
    });

    C.css.mediaQueries = safe(() => {
      const mm = window.matchMedia('(min-width: 600px)').matches;
      const c = getComputedStyle(document.getElementById('mqBox')).color;
      return (mm && c === 'rgb(37, 99, 235)') ? 'PASS' : 'FAIL:mm=' + mm + ',color=' + c;
    });

    C.css.filter = safe(() => {
      const f = getComputedStyle(document.getElementById('flt')).filter;
      return (f && f.indexOf('blur') !== -1) ? 'PASS:' + f : 'UNSUPPORTED:' + String(f);
    });

    C.css.backdropFilter = safe(() => {
      const bf = getComputedStyle(document.getElementById('bflt')).backdropFilter;
      return (bf && bf.indexOf('blur') !== -1) ? 'PASS:' + bf : 'UNSUPPORTED:' + String(bf);
    });

    C.css.selectors = safe(() => {
      const res = { has: 'FAIL', is: 'FAIL', where: 'FAIL' };
      try { res.has = document.querySelectorAll('#selWrap .sel-card:has(.kid)').length === 1 ? 'PASS' : 'FAIL'; }
      catch (e) { res.has = 'UNSUPPORTED:' + e.name; }
      try { res.is = document.querySelectorAll('#selWrap :is(.has-kid, .plain)').length === 2 ? 'PASS' : 'FAIL'; }
      catch (e) { res.is = 'UNSUPPORTED:' + e.name; }
      try { res.where = document.querySelectorAll('#selWrap :where(.has-kid)').length === 1 ? 'PASS' : 'FAIL'; }
      catch (e) { res.where = 'UNSUPPORTED:' + e.name; }
      return res;
    });

    C.css.responsiveViewport = safe(() => {
      const rw = Math.round(document.getElementById('respBox').getBoundingClientRect().width);
      const expected = Math.round(window.innerWidth * 0.5);
      const ok = window.innerWidth > 0 && window.innerHeight > 0 && Math.abs(rw - expected) <= 4;
      return ok ? 'PASS:inner=' + window.innerWidth + 'x' + window.innerHeight + ',box=' + rw : 'FAIL:inner=' + window.innerWidth + ',box=' + rw;
    });

    // ---------------- JS ----------------
    C.js.promises = 'PENDING';
    C.js.asyncAwait = 'PENDING';
    C.js.timers = 'PENDING';
    C.js.mutationObserver = 'PENDING';
    C.js.intersectionObserver = 'PENDING';
    C.js.resizeObserver = 'PENDING';
    C.js.requestAnimationFrame = 'PENDING';
    C.js.webWorker = 'PENDING';

    Promise.all([Promise.resolve(10), Promise.resolve(32)])
      .then((vs) => { C.js.promises = (vs[0] + vs[1] === 42) ? 'PASS' : 'FAIL'; })
      .catch((e) => { C.js.promises = 'FAIL:' + e.name; });

    (async () => {
      try {
        const v = await Promise.resolve('ASYNC_OK');
        C.js.asyncAwait = (v === 'ASYNC_OK') ? 'PASS' : 'FAIL';
      } catch (e) {
        C.js.asyncAwait = 'FAIL:' + e.name;
      }
    })();

    safe(() => {
      let toDone = false;
      let ivTicks = 0;
      setTimeout(() => {
        toDone = true;
        if (ivTicks >= 1) C.js.timers = 'PASS';
      }, 20);
      const iv = setInterval(() => {
        ivTicks++;
        if (ivTicks >= 1) {
          clearInterval(iv);
          if (toDone) C.js.timers = 'PASS';
        }
      }, 15);
    });

    C.js.domEvents = safe(() => {
      const ord = [];
      const p = document.getElementById('evParent');
      const b = document.getElementById('evBtn');
      p.addEventListener('click', () => ord.push('cap'), true);
      b.addEventListener('click', () => ord.push('tgt'));
      p.addEventListener('click', () => ord.push('bub'));
      b.click();
      let ceOk = false;
      b.addEventListener('hx-custom', (ev) => { ceOk = ev.detail === 99; });
      b.dispatchEvent(new CustomEvent('hx-custom', { detail: 99 }));
      return (ord.join(',') === 'cap,tgt,bub' && ceOk) ? 'PASS' : 'FAIL:' + ord.join(',') + ',ce=' + ceOk;
    });

    safe(() => {
      new MutationObserver((ms) => {
        if (ms.length > 0) C.js.mutationObserver = 'PASS';
      }).observe(document.getElementById('mutTarget'), { childList: true });
      document.getElementById('mutTarget').appendChild(document.createElement('span'));
    });

    safe(() => {
      if (typeof IntersectionObserver !== 'function') {
        C.js.intersectionObserver = 'UNSUPPORTED';
        return;
      }
      const io = new IntersectionObserver((es) => {
        if (es.length > 0 && es[0].isIntersecting === true) {
          C.js.intersectionObserver = 'PASS';
          io.disconnect();
        }
      });
      io.observe(document.getElementById('ioBox'));
    });

    safe(() => {
      if (typeof ResizeObserver !== 'function') {
        C.js.resizeObserver = 'UNSUPPORTED';
        return;
      }
      const ro = new ResizeObserver((es) => {
        if (es.length > 0 && Math.round(es[0].contentRect.width) === 40) {
          C.js.resizeObserver = 'PASS';
          ro.disconnect();
        }
      });
      ro.observe(document.getElementById('ioBox'));
    });

    safe(() => {
      requestAnimationFrame((ts) => {
        C.js.requestAnimationFrame = (typeof ts === 'number') ? 'PASS' : 'FAIL';
      });
    });

    safe(() => {
      if (typeof Worker !== 'function') {
        C.js.webWorker = 'UNSUPPORTED:no-Worker';
        return;
      }
      const w = new Worker('/worker.js');
      w.onmessage = (ev) => {
        C.js.webWorker = (ev.data === 'WORKER_ECHO:ping') ? 'PASS' : 'FAIL:' + String(ev.data);
        w.terminate();
      };
      w.onerror = (ev) => {
        C.js.webWorker = 'UNSUPPORTED_OR_ERR:' + String(ev.message || 'error');
      };
      w.postMessage('ping');
    });

    // ---------------- Web APIs ----------------
    C.apis.secureContext = Boolean(window.isSecureContext);
    C.apis.fetch = 'PENDING';
    C.apis.streams = 'PENDING';
    C.apis.blob = 'PENDING';
    C.apis.fileReader = 'PENDING';
    C.apis.indexedDB = 'PENDING';
    C.apis.webCrypto = 'PENDING';

    fetch('/api/fetch.json')
      .then((r) => r.json())
      .then((d) => { C.apis.fetch = (d.ok === true && d.phase === 15) ? 'PASS' : 'FAIL'; })
      .catch((e) => { C.apis.fetch = 'FAIL:' + e.name; });

    (async () => {
      try {
        if (typeof ReadableStream !== 'function') {
          C.apis.streams = 'UNSUPPORTED:no-ReadableStream';
          return;
        }
        const manual = new ReadableStream({
          start(ctrl) {
            ctrl.enqueue('a');
            ctrl.enqueue('b');
            ctrl.close();
          }
        });
        const r1 = manual.getReader();
        const c1 = await r1.read();
        const c2 = await r1.read();
        const resp = await fetch('/api/stream');
        let bodyTxt = '';
        if (resp.body && typeof resp.body.getReader === 'function') {
          const r2 = resp.body.getReader();
          const dec = new TextDecoder();
          while (true) {
            const step = await r2.read();
            if (step.done) break;
            bodyTxt += dec.decode(step.value, { stream: true });
          }
        }
        C.apis.streams = (c1.value === 'a' && c2.value === 'b' && bodyTxt === 'STREAM_OK')
          ? 'PASS'
          : 'PARTIAL:manual=' + c1.value + c2.value + ',fetch=' + bodyTxt;
      } catch (e) {
        C.apis.streams = 'UNSUPPORTED_OR_ERR:' + e.name + ':' + e.message;
      }
    })();

    C.apis.url = safe(() => {
      const u = new URL('https://helix.example/search?q=rust&p=2');
      return (u.origin === 'https://helix.example' && u.searchParams.get('q') === 'rust' && u.searchParams.get('p') === '2')
        ? 'PASS'
        : 'FAIL';
    });

    safe(() => {
      const b = new Blob(['helix15'], { type: 'text/plain' });
      if (b.size !== 7) {
        C.apis.blob = 'FAIL:size=' + b.size;
        return;
      }
      if (typeof b.text === 'function') {
        b.text().then((t) => { C.apis.blob = (t === 'helix15') ? 'PASS' : 'FAIL:' + t; })
          .catch((e) => { C.apis.blob = 'FAIL:' + e.name; });
      } else {
        C.apis.blob = 'PARTIAL:no-blob-text';
      }
    });

    safe(() => {
      const fr = new FileReader();
      fr.onload = () => { C.apis.fileReader = (fr.result === 'FR_OK') ? 'PASS' : 'FAIL:' + String(fr.result); };
      fr.onerror = () => { C.apis.fileReader = 'FAIL:onerror'; };
      fr.readAsText(new Blob(['FR_OK'], { type: 'text/plain' }));
    });

    C.apis.localStorage = safe(() => {
      localStorage.setItem('hx_p15', 'ls_ok');
      return localStorage.getItem('hx_p15') === 'ls_ok' ? 'PASS' : 'FAIL';
    });

    C.apis.sessionStorage = safe(() => {
      sessionStorage.setItem('hx_p15_s', 'ss_ok');
      return sessionStorage.getItem('hx_p15_s') === 'ss_ok' ? 'PASS' : 'FAIL';
    });

    safe(() => {
      if (typeof indexedDB === 'undefined') {
        C.apis.indexedDB = 'UNSUPPORTED';
        return;
      }
      const req = indexedDB.open('hx_p15_db', 1);
      req.onupgradeneeded = (e) => { e.target.result.createObjectStore('kv'); };
      req.onsuccess = (e) => {
        const db = e.target.result;
        const tx = db.transaction('kv', 'readwrite');
        tx.objectStore('kv').put('idb_ok', 'k');
        tx.oncomplete = () => {
          const tx2 = db.transaction('kv', 'readonly');
          const g = tx2.objectStore('kv').get('k');
          g.onsuccess = () => {
            C.apis.indexedDB = (g.result === 'idb_ok') ? 'PASS' : 'FAIL:' + String(g.result);
            db.close();
          };
          g.onerror = () => { C.apis.indexedDB = 'FAIL:get-err'; db.close(); };
        };
        tx.onerror = () => { C.apis.indexedDB = 'FAIL:tx-err'; db.close(); };
      };
      req.onerror = (e) => { C.apis.indexedDB = 'FAIL:open-' + String(e.target.error); };
    });

    C.apis.history = safe(() => {
      history.pushState({ step: 1 }, '', '/compat-pushed');
      const p1 = location.pathname;
      history.replaceState({ step: 2 }, '', '/compat-replaced');
      const p2 = location.pathname;
      return (p1 === '/compat-pushed' && p2 === '/compat-replaced') ? 'PASS' : 'FAIL:' + p1 + '->' + p2;
    });

    safe(() => {
      if (typeof crypto === 'undefined' || !crypto.subtle) {
        C.apis.webCrypto = 'UNSUPPORTED:no-crypto-subtle';
        return;
      }
      const rnd = new Uint8Array(4);
      crypto.getRandomValues(rnd);
      crypto.subtle.digest('SHA-256', new TextEncoder().encode('helix'))
        .then((buf) => {
          C.apis.webCrypto = (buf.byteLength === 32) ? 'PASS' : 'FAIL:len=' + buf.byteLength;
        })
        .catch((e) => { C.apis.webCrypto = 'UNSUPPORTED_OR_ERR:' + e.name + ':' + e.message; });
    });

    C.apis.webgl = safe(() => {
      const cv = document.getElementById('hxCanvasGl');
      const gl2 = cv.getContext('webgl2');
      if (gl2) return 'PASS:webgl2';
      const gl1 = cv.getContext('webgl') || cv.getContext('experimental-webgl');
      if (gl1) return 'PASS:webgl1';
      return 'UNSUPPORTED:no-webgl-context';
    });
  </script>
</body>
</html>"##
    }

    #[test]
    fn phase15_web_compat_matrix() -> Result<(), String> {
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
            "/worker.js" => response(
                "200 OK",
                "application/javascript; charset=utf-8",
                "self.onmessage = function(e) { self.postMessage('WORKER_ECHO:' + e.data); };",
            ),
            "/iframe.html" => response(
                "200 OK",
                "text/html; charset=utf-8",
                "<!doctype html><body><p id='if-p'>IFRAME_OK</p></body>",
            ),
            "/api/fetch.json" => response(
                "200 OK",
                "application/json; charset=utf-8",
                r#"{"ok":true,"phase":15}"#,
            ),
            "/api/stream" => response("200 OK", "text/plain; charset=utf-8", "STREAM_OK"),
            _ => response("200 OK", "text/html; charset=utf-8", compat_html()),
        }))?;

        let url = format!("http://127.0.0.1:{}/", srv.port);
        let json = run_probe(&url, "JSON.stringify(window.__compat)", "3500")?;
        println!("COMPAT_MATRIX_JSON={json}");

        // Validate JSON envelope shape and core baseline capabilities already guaranteed on Servo 0.9.0.
        // Newer / upstream-sensitive features (containerQueries, backdropFilter, :has(), Web Workers,
        // Streams, Web Crypto, WebGL) are logged honestly in COMPAT_MATRIX_JSON without false failures.
        assert!(
            json.starts_with('{') && json.ends_with('}'),
            "invalid JSON: {json}"
        );
        for required_key in [
            "\"html\":{",
            "\"css\":{",
            "\"js\":{",
            "\"apis\":{",
            "\"malformedRecovery\":",
            "\"forms\":",
            "\"containerQueries\":",
            "\"backdropFilter\":",
            "\"webWorker\":",
            "\"streams\":",
            "\"webCrypto\":",
            "\"webgl\":",
        ] {
            assert!(
                json.contains(required_key),
                "missing {required_key} in {json}"
            );
        }

        for baseline_pass in [
            "\"malformedRecovery\":\"PASS\"",
            "\"forms\":\"PASS\"",
            "\"template\":\"PASS\"",
            "\"customElements\":\"PASS\"",
            "\"shadowDom\":\"PASS\"",
            "\"svg\":\"PASS\"",
            "\"canvas2d\":\"PASS\"",
            "\"sticky\":\"PASS\"",
            "\"esModules\":\"PASS\"",
            "\"dynamicImport\":\"PASS\"",
            "\"promises\":\"PASS\"",
            "\"asyncAwait\":\"PASS\"",
            "\"timers\":\"PASS\"",
            "\"domEvents\":\"PASS\"",
            "\"mutationObserver\":\"PASS\"",
            "\"intersectionObserver\":\"PASS\"",
            "\"resizeObserver\":\"PASS\"",
            "\"requestAnimationFrame\":\"PASS\"",
            "\"fetch\":\"PASS\"",
            "\"url\":\"PASS\"",
            "\"fileReader\":\"PASS\"",
            "\"localStorage\":\"PASS\"",
            "\"sessionStorage\":\"PASS\"",
            "\"history\":\"PASS\"",
        ] {
            assert!(
                json.contains(baseline_pass),
                "baseline compatibility assertion failed: {baseline_pass}\nCOMPAT_MATRIX_JSON={json}"
            );
        }

        Ok(())
    }
}
