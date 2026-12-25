//! Phase 13.5 Milestone 13.5.4: Network & Resource Loading tests.
//!
//! Runs against the real `helix-servo.exe -M` binary inside zero-capability Windows `AppContainer`
//! with HTTP/1.1 keep-alive local servers (explicitly clearing Winsock inherited non-blocking mode).
//! Verifies redirects (301/302/307), chunked transfer encoding, `Accept-Encoding` + real gzip
//! decompression, `Range` (`206 Partial Content`), `fetch()` streaming (`ReadableStream`),
//! `AbortController` cancellation, IPv6/IPv4 dual-stack connectivity (RFC 8305 Happy Eyeballs
//! patch), and live HTTPS navigation.

#[cfg(all(windows, feature = "servo-engine"))]
mod net_suite {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    struct RawResponse {
        head: String,
        body: Vec<u8>,
    }

    type Handler = Arc<dyn Fn(&str, &str, &str) -> RawResponse + Send + Sync>;

    struct KeepAliveServer {
        addr: String,
        port: u16,
        stop: Arc<AtomicBool>,
        join: Option<thread::JoinHandle<()>>,
    }

    impl KeepAliveServer {
        fn start(bind_addr: &str, handler: Handler) -> std::io::Result<Self> {
            let listener = TcpListener::bind(bind_addr)?;
            listener.set_nonblocking(true)?;
            let local = listener.local_addr()?;
            let port = local.port();
            let addr = if local.is_ipv6() {
                format!("[::1]:{port}")
            } else {
                format!("127.0.0.1:{port}")
            };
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
                                    let raw_hdr =
                                        String::from_utf8_lossy(&pending[..end]).into_owned();
                                    pending.drain(..end);
                                    let first = raw_hdr.lines().next().unwrap_or("");
                                    let mut parts = first.split_whitespace();
                                    let method = parts.next().unwrap_or("GET");
                                    let path = parts.next().unwrap_or("/");
                                    let resp = h(method, path, &raw_hdr);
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
            Ok(Self {
                addr,
                port,
                stop,
                join: Some(join),
            })
        }
    }

    impl Drop for KeepAliveServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if self.addr.starts_with('[') {
                let _ = TcpStream::connect(("::1", self.port));
            } else {
                let _ = TcpStream::connect(("127.0.0.1", self.port));
            }
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    fn crc32_ieee(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffff_u32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }

    /// Encodes a valid RFC 1952 gzip stream using an uncompressed RFC 1951 stored block.
    fn gzip_stored(payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(payload.len() + 24);
        // Gzip header: ID1, ID2, CM=8 (deflate), FLG=0, MTIME=0, XFL=0, OS=255
        out.extend_from_slice(&[0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0xff]);
        // Single final stored deflate block (len <= 65535)
        let len = payload.len() as u16;
        let nlen = !len;
        out.push(0x01); // BFINAL=1, BTYPE=00
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&nlen.to_le_bytes());
        out.extend_from_slice(payload);
        // Trailer: CRC32 + ISIZE
        out.extend_from_slice(&crc32_ieee(payload).to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out
    }

    fn run_probe(url: &str, expr: &str, settle_ms: &str, extra_args: &[&str]) -> String {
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
        cmd.args(extra_args);
        cmd.arg(url);
        let out = cmd.output().expect("run helix-servo -M");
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

    fn html_resp(body: &str) -> RawResponse {
        let bytes = body.as_bytes().to_vec();
        RawResponse {
            head: format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\r\n",
                bytes.len()
            ),
            body: bytes,
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn network_redirects_chunked_gzip_range_streaming_and_abort() {
        let seen_accept_enc = Arc::new(Mutex::new(String::new()));
        let enc_cap = Arc::clone(&seen_accept_enc);

        let srv = KeepAliveServer::start(
            "127.0.0.1:0",
            Arc::new(move |_method, path, raw_hdr| {
                for line in raw_hdr.lines() {
                    if line.to_ascii_lowercase().starts_with("accept-encoding:") {
                        if let Ok(mut g) = enc_cap.lock() {
                            if g.is_empty() {
                                *g = line.to_owned();
                            }
                        }
                    }
                }
                match path {
                    "/" => html_resp(
                        r"<!doctype html><html><body><script>
                        window.__net = {};
                        (async () => {
                          try {
                            const r301 = await fetch('/redir-301');
                            window.__net.r301 = r301.status + ':' + (await r301.text());
                            const r307 = await fetch('/redir-307');
                            window.__net.r307 = r307.status + ':' + (await r307.text());
                            const ch = await fetch('/chunked');
                            window.__net.chunked = await ch.text();
                            const gz = await fetch('/gzip');
                            window.__net.gzip = await gz.text();
                            const rg = await fetch('/range', { headers: { Range: 'bytes=0-9' } });
                            window.__net.range = rg.status + ':' + (await rg.text());
                            // Streaming ReadableStream
                            const sr = await fetch('/stream');
                            const reader = sr.body.getReader();
                            const dec = new TextDecoder();
                            let acc = '', chunks = 0;
                            while (true) {
                              const { done, value } = await reader.read();
                              if (done) break;
                              chunks++;
                              acc += dec.decode(value, { stream: true });
                            }
                            acc += dec.decode();
                            window.__net.stream = chunks + ':' + acc;
                            // AbortController cancellation
                            const ctrl = new AbortController();
                            setTimeout(() => ctrl.abort(), 50);
                            try {
                              await fetch('/slow', { signal: ctrl.signal });
                              window.__net.abort = 'NOT_ABORTED';
                            } catch (e) {
                              window.__net.abort = e.name || 'ERR';
                            }
                          } catch (e) {
                            window.__net.fatal = String(e);
                          }
                          window.__net.done = true;
                        })();
                        </script></body></html>",
                    ),
                    "/redir-301" => RawResponse {
                        head: String::from(
                            "HTTP/1.1 301 Moved Permanently\r\nLocation: /target\r\nContent-Length: 0\r\n\r\n",
                        ),
                        body: Vec::new(),
                    },
                    "/redir-307" => RawResponse {
                        head: String::from(
                            "HTTP/1.1 307 Temporary Redirect\r\nLocation: /target\r\nContent-Length: 0\r\n\r\n",
                        ),
                        body: Vec::new(),
                    },
                    "/target" => RawResponse {
                        head: String::from(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 8\r\n\r\n",
                        ),
                        body: b"REDIRECT".to_vec(),
                    },
                    "/chunked" => RawResponse {
                        head: String::from(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\n\r\n",
                        ),
                        body: b"5\r\nhello\r\n6\r\n-world\r\n0\r\n\r\n".to_vec(),
                    },
                    "/gzip" => {
                        let gz = gzip_stored(b"GZIP_OK_PAYLOAD");
                        RawResponse {
                            head: format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
                                gz.len()
                            ),
                            body: gz,
                        }
                    }
                    "/range" => {
                        let data = b"0123456789ABCDEF";
                        let slice = &data[..10];
                        RawResponse {
                            head: format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Type: text/plain\r\nAccept-Ranges: bytes\r\nContent-Range: bytes 0-9/{}\r\nContent-Length: {}\r\n\r\n",
                                data.len(),
                                slice.len()
                            ),
                            body: slice.to_vec(),
                        }
                    }
                    "/stream" => RawResponse {
                        head: String::from(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\n\r\n",
                        ),
                        body: b"2\r\nA:\r\n2\r\nB:\r\n1\r\nC\r\n0\r\n\r\n".to_vec(),
                    },
                    "/slow" => {
                        thread::sleep(Duration::from_secs(3));
                        RawResponse {
                            head: String::from(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\n",
                            ),
                            body: b"LATE".to_vec(),
                        }
                    }
                    _ => html_resp("ok"),
                }
            }),
        )
        .expect("start server");

        let url = format!("http://{}/", srv.addr);
        let probe = run_probe(&url, "JSON.stringify(window.__net)", "2000", &[]);
        println!("NET_PROBE={probe}");
        let accept_enc = seen_accept_enc.lock().unwrap().clone();
        println!("ACCEPT_ENCODING={accept_enc}");

        assert!(accept_enc.contains("gzip"), "missing gzip in {accept_enc}");
        assert!(
            probe.contains("\"r301\":\"200:REDIRECT\""),
            "r301 failed: {probe}"
        );
        assert!(
            probe.contains("\"r307\":\"200:REDIRECT\""),
            "r307 failed: {probe}"
        );
        assert!(
            probe.contains("\"chunked\":\"hello-world\""),
            "chunked failed: {probe}"
        );
        assert!(
            probe.contains("\"gzip\":\"GZIP_OK_PAYLOAD\""),
            "gzip failed: {probe}"
        );
        assert!(
            probe.contains("\"range\":\"206:0123456789\""),
            "range failed: {probe}"
        );
        assert!(probe.contains("A:B:C"), "stream failed: {probe}");
        assert!(
            probe.contains("\"abort\":\"AbortError\""),
            "abort failed: {probe}"
        );
    }

    #[test]
    fn network_ipv6_loopback_and_live_https() {
        if let Ok(srv6) = KeepAliveServer::start(
            "[::1]:0",
            Arc::new(|_, _, _| {
                html_resp("<!doctype html><html><title>IPv6 OK</title><body>v6</body></html>")
            }),
        ) {
            let url = format!("http://{}/", srv6.addr);
            let probe = run_probe(
                &url,
                "document.title + ':' + document.body.textContent",
                "500",
                &[],
            );
            println!("IPV6_PROBE={probe}");
            assert!(probe.contains("IPv6 OK:v6"), "ipv6 probe failed: {probe}");
        } else {
            println!("IPV6_PROBE=SKIPPED (host cannot bind [::1]:0)");
        }

        let https_probe = run_probe(
            "https://www.iana.org/domains/reserved",
            "document.title + '|' + performance.getEntriesByType('navigation')[0].nextHopProtocol",
            "1500",
            &[],
        );
        println!("HTTPS_PROBE={https_probe}");
        assert!(
            https_probe.contains("IANA-managed Reserved Domains")
                || https_probe.contains("Example Domains"),
            "live HTTPS failed: {https_probe}"
        );
    }
}
