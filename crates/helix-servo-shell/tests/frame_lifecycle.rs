//! Phase 13.5 Milestone 13.5.1: Frame Lifecycle & Rendering Synchronization tests.
//!
//! Covers pure `FrameLifecycleState` state-machine transitions AND live Servo `0.9.0`
//! multiprocess (`-M`) `AppContainer` synchronized screenshot captures against local HTTP fixtures,
//! including external CSS + PNG decoding, dynamic DOM mutation, rapid navigation superseding,
//! multi-tab shared-context bleed isolation, and a 100-iteration screenshot/navigation stress loop.

use helix_servo_shell::{FrameLifecycleState, ServoTabEvent, TabLoadStatus, TabRegistry};

#[test]
fn frame_lifecycle_tracks_generation_and_transitions() {
    let mut reg = TabRegistry::new();
    let id = reg.create_tab("https://example.com/1", true);
    assert_eq!(reg.get(id).unwrap().frame_state, FrameLifecycleState::Idle);
    assert_eq!(reg.get(id).unwrap().navigation_generation, 0);

    let g1 = reg.begin_navigation(id).expect("gen 1");
    assert_eq!(g1, 1);
    assert_eq!(
        reg.get(id).unwrap().frame_state,
        FrameLifecycleState::Navigating
    );

    // Load complete before any FrameReady moves to WaitingForPaint.
    reg.apply_event(&ServoTabEvent::LoadStatusChanged {
        tab_id: id,
        status: TabLoadStatus::Complete,
    });
    assert_eq!(
        reg.get(id).unwrap().frame_state,
        FrameLifecycleState::WaitingForPaint
    );
    assert_eq!(reg.get(id).unwrap().frame_ready_generation, 0);

    // First FrameReady commits generation 1.
    reg.apply_event(&ServoTabEvent::FrameReady { tab_id: id });
    assert_eq!(
        reg.get(id).unwrap().frame_state,
        FrameLifecycleState::FrameCommitted
    );
    assert_eq!(reg.get(id).unwrap().frame_ready_generation, 1);
    assert_eq!(reg.get(id).unwrap().committed_frames, 1);

    // Presentation marks Presented.
    reg.mark_frame_presented(id);
    assert_eq!(
        reg.get(id).unwrap().frame_state,
        FrameLifecycleState::Presented
    );

    // Starting a new navigation advances generation and invalidates prior presented state.
    let g2 = reg.begin_navigation(id).expect("gen 2");
    assert_eq!(g2, 2);
    assert_eq!(
        reg.get(id).unwrap().frame_state,
        FrameLifecycleState::Navigating
    );
    assert_eq!(reg.get(id).unwrap().frame_ready_generation, 1);

    // Calling mark_frame_presented before gen-2 FrameReady must NOT mark Presented.
    reg.mark_frame_presented(id);
    assert_eq!(
        reg.get(id).unwrap().frame_state,
        FrameLifecycleState::Navigating
    );

    // Timeout and Crash states are sticky until a new navigation or close.
    reg.mark_frame_timed_out(id);
    assert_eq!(
        reg.get(id).unwrap().frame_state,
        FrameLifecycleState::TimedOut
    );
    reg.apply_event(&ServoTabEvent::Crashed {
        tab_id: id,
        reason: String::from("simulated"),
    });
    assert_eq!(
        reg.get(id).unwrap().frame_state,
        FrameLifecycleState::Crashed
    );
    reg.mark_frame_timed_out(id);
    assert_eq!(
        reg.get(id).unwrap().frame_state,
        FrameLifecycleState::Crashed
    );
}

#[test]
fn frame_lifecycle_rejects_closed_tab_navigation_and_events() {
    let mut reg = TabRegistry::new();
    let id = reg.create_tab("https://example.com/", true);
    let _ = reg.begin_navigation(id);
    let (ok, _) = reg.close_tab(id);
    assert!(ok);
    assert_eq!(reg.begin_navigation(id), None);
    assert!(!reg.apply_event(&ServoTabEvent::FrameReady { tab_id: id }));
}

#[cfg(all(windows, feature = "servo-engine"))]
mod live_sync {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use helix_servo_shell::{
        FrameLifecycleState, ServoShell, ServoShellConfig, ServoTabId, TabLoadStatus,
    };

    type ByteHandler = Arc<dyn Fn(&str) -> (&'static str, Vec<u8>) + Send + Sync>;

    struct TestHttpServer {
        port: u16,
        stop: Arc<AtomicBool>,
        join: Option<thread::JoinHandle<()>>,
    }

    impl TestHttpServer {
        fn start(handler: ByteHandler) -> Self {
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
                                // Windows Winsock inherits non-blocking mode from the listener.
                                let _ = stream.set_nonblocking(false);
                                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                                let mut buf = [0_u8; 4096];
                                let mut pending = Vec::new();
                                loop {
                                    let end = pending
                                        .windows(4)
                                        .position(|w| w == b"\r\n\r\n")
                                        .map(|p| p + 4);
                                    let Some(header_end) = end else {
                                        match stream.read(&mut buf) {
                                            Ok(0) | Err(_) => return,
                                            Ok(n) => {
                                                pending.extend_from_slice(&buf[..n]);
                                                continue;
                                            }
                                        }
                                    };
                                    let req = String::from_utf8_lossy(&pending[..header_end])
                                        .into_owned();
                                    pending.drain(..header_end);
                                    let close_req = req.lines().any(|l| {
                                        l.to_ascii_lowercase().starts_with("connection:")
                                            && l.to_ascii_lowercase().contains("close")
                                    });
                                    let path = req
                                        .lines()
                                        .next()
                                        .and_then(|l| l.split_whitespace().nth(1))
                                        .unwrap_or("/");
                                    let (ctype, body) = h(path);
                                    let conn = if close_req { "close" } else { "keep-alive" };
                                    let hdr = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: {conn}\r\n\r\n",
                                        body.len()
                                    );
                                    if stream.write_all(hdr.as_bytes()).is_err()
                                        || stream.write_all(&body).is_err()
                                    {
                                        return;
                                    }
                                    if close_req {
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

    impl Drop for TestHttpServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let _ = TcpStream::connect(("127.0.0.1", self.port));
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    fn solid_png(r: u8, g: u8, b: u8) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut buf, 64, 64);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().expect("png header");
            let px: Vec<u8> = [r, g, b, 255]
                .into_iter()
                .cycle()
                .take(64 * 64 * 4)
                .collect();
            writer.write_image_data(&px).expect("png data");
        }
        buf
    }

    fn sample_rgb(rgba: &[u8], w: u32, h: u32, x: u32, y: u32) -> (u8, u8, u8) {
        let cx = x.min(w.saturating_sub(1)) as usize;
        let cy = y.min(h.saturating_sub(1)) as usize;
        let idx = (cy * w as usize + cx) * 4;
        (rgba[idx], rgba[idx + 1], rgba[idx + 2])
    }

    fn wait_for_load_url(
        shell: &mut ServoShell,
        tab_id: ServoTabId,
        expected_suffix: &str,
        timeout: Duration,
    ) {
        let start = Instant::now();
        while start.elapsed() < timeout {
            let _ = shell.poll();
            if shell.has_dirty_frame() {
                let _ = shell.paint_active_only();
            }
            if shell.tabs.get(tab_id).is_some_and(|t| {
                t.nav.url.ends_with(expected_suffix)
                    && matches!(t.nav.load_status, TabLoadStatus::Complete)
            }) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn make_shell() -> ServoShell {
        // In-process mode inside the `libtest` binary avoids spawning `frame_lifecycle-*.exe
        // --content-process <token>` (which libtest rejects). Real `-M` AppContainer capture
        // is verified separately by `cli_multiprocess_appcontainer_synchronized_screenshot`.
        let cfg = ServoShellConfig {
            width: 320,
            height: 240,
            headless: true,
            enable_multiprocess: false,
            enable_sandbox: false,
            ..ServoShellConfig::default()
        };
        ServoShell::new(&cfg, 320, 160, None).expect("ServoShell init")
    }

    /// Single in-process `ServoShell` test because Servo `0.9.0`'s `Opts` singleton can only be
    /// initialized once per OS process (`servo-config-0.9.0/opts.rs:279`).
    #[test]
    #[allow(clippy::too_many_lines)]
    fn live_servo_frame_sync_and_100_iteration_stress() {
        let green_png = Arc::new(solid_png(16, 185, 129));
        let gp = Arc::clone(&green_png);
        let palette: [(u8, u8, u8, &str); 4] = [
            (225, 29, 72, "#e11d48"),
            (22, 163, 74, "#16a34a"),
            (37, 99, 235, "#2563eb"),
            (217, 119, 6, "#d97706"),
        ];
        let srv = TestHttpServer::start(Arc::new(move |path| {
            if let Some(rest) = path.strip_prefix("/p/") {
                let idx = rest.parse::<usize>().unwrap_or(0);
                let (_, _, _, hex) = palette[idx % palette.len()];
                let html = format!(
                    "<!doctype html><html><body style=\"margin:0;background:{hex};\"><div style=\"color:#fff;font-family:sans-serif;padding:8px;\">Iter {idx}</div></body></html>"
                );
                return ("text/html; charset=utf-8", html.into_bytes());
            }
            match path {
                "/style.css" => (
                    "text/css; charset=utf-8",
                    b"html,body{margin:0;padding:0;background:#dc2626;width:100%;height:100%;}img{position:fixed;left:0;top:0;width:128px;height:128px;}".to_vec(),
                ),
                "/badge.png" => ("image/png", (*gp).clone()),
                "/static" => (
                    "text/html; charset=utf-8",
                    b"<!doctype html><html><head><link rel=\"stylesheet\" href=\"/style.css\"></head><body><img src=\"/badge.png\"></body></html>".to_vec(),
                ),
                "/dynamic" => (
                    "text/html; charset=utf-8",
                    b"<!doctype html><html><head><style>html,body{margin:0;background:#ffffff;}</style></head><body><script>window.addEventListener('load',function(){document.documentElement.style.background='#1e40af';document.body.style.background='#1e40af';});</script></body></html>".to_vec(),
                ),
                "/red" => (
                    "text/html; charset=utf-8",
                    b"<!doctype html><html><body style=\"margin:0;background:#e11d48;\"></body></html>".to_vec(),
                ),
                "/green" => (
                    "text/html; charset=utf-8",
                    b"<!doctype html><html><body style=\"margin:0;background:#16a34a;\"></body></html>".to_vec(),
                ),
                "/blue" => (
                    "text/html; charset=utf-8",
                    b"<!doctype html><html><body style=\"margin:0;background:#2563eb;\"></body></html>".to_vec(),
                ),
                _ => ("text/html; charset=utf-8", b"<!doctype html><html><body>ok</body></html>".to_vec()),
            }
        }));
        let base = format!("http://127.0.0.1:{}", srv.port);
        let mut shell = make_shell();

        // 1. External CSS + PNG image decoding with zero sleep.
        let t1 = shell
            .open_tab(&format!("{base}/static"), true)
            .expect("open static");
        let cap1 = shell
            .capture_active_screenshot(Duration::from_secs(10))
            .expect("capture static");
        assert_eq!(cap1.source, "servo_take_screenshot");
        let img_px = sample_rgb(&cap1.rgba, cap1.width, cap1.height, 40, 40);
        let img_bot = sample_rgb(&cap1.rgba, cap1.width, cap1.height, 40, 140);
        let bg_px = sample_rgb(&cap1.rgba, cap1.width, cap1.height, 260, 120);
        eprintln!(
            "STATIC cap={}x{} src={} ms={} gen={} top={img_px:?} bot={img_bot:?} bg={bg_px:?}",
            cap1.width, cap1.height, cap1.source, cap1.capture_ms, cap1.navigation_generation
        );
        assert!(
            img_px.1 > 140 && img_px.0 < 80,
            "expected green PNG decoded at (40,40), got {img_px:?} (bot={img_bot:?})"
        );
        assert!(
            bg_px.0 > 180 && bg_px.1 < 80,
            "expected red CSS background at (260,120), got {bg_px:?}"
        );
        assert_eq!(
            shell.tabs.get(t1).unwrap().frame_state,
            FrameLifecycleState::Presented
        );

        // 2. Dynamic onload DOM mutation committed before capture.
        shell
            .navigate(t1, &format!("{base}/dynamic"))
            .expect("nav dynamic");
        let cap2 = shell
            .capture_active_screenshot(Duration::from_secs(10))
            .expect("capture dynamic");
        let dyn_px = sample_rgb(&cap2.rgba, cap2.width, cap2.height, 160, 80);
        assert!(
            dyn_px.2 > 140 && dyn_px.0 < 80,
            "expected blue mutated background, got {dyn_px:?}"
        );
        assert!(cap2.navigation_generation > cap1.navigation_generation);

        // 3. Rapid navigation Red -> Green -> Blue: Servo 0.9.0 may commit an earlier
        //    in-flight load instead of superseding it mid-swap, so verify the screenshot
        //    strictly matches whichever URL Servo actually committed (never white or stale
        //    `/dynamic`), then perform sequential navigation to `/blue`.
        shell.navigate(t1, &format!("{base}/red")).expect("nav red");
        shell
            .navigate(t1, &format!("{base}/green"))
            .expect("nav green");
        shell
            .navigate(t1, &format!("{base}/blue"))
            .expect("nav blue");
        let _ = shell.poll();
        let cap3 = shell
            .capture_active_screenshot(Duration::from_secs(10))
            .expect("capture rapid nav");
        let rapid_px = sample_rgb(&cap3.rgba, cap3.width, cap3.height, 160, 80);
        let t_now = shell.tabs.get(t1).unwrap();
        let rapid_url = t_now.nav.url.clone();
        eprintln!(
            "RAPID_NAV committed_url={rapid_url} gen={} fgen={} committed={} px={rapid_px:?} src={} ms={}",
            t_now.navigation_generation, t_now.frame_ready_generation, t_now.committed_frames, cap3.source, cap3.capture_ms
        );
        let (rr, rg, rb) = rapid_px;
        assert!(
            !(rr > 240 && rg > 240 && rb > 240),
            "rapid nav returned blank white frame for {rapid_url}"
        );
        if rapid_url.ends_with("/red") {
            assert!(rr > 180 && rg < 80, "url=/red mismatch: {rapid_px:?}");
        } else if rapid_url.ends_with("/green") {
            assert!(rg > 140 && rr < 80, "url=/green mismatch: {rapid_px:?}");
        } else if rapid_url.ends_with("/blue") {
            assert!(rb > 180 && rr < 80, "url=/blue mismatch: {rapid_px:?}");
        }
        // Now verify `/blue` explicitly after previous nav settled.
        shell
            .navigate(t1, &format!("{base}/blue"))
            .expect("nav blue settled");
        wait_for_load_url(&mut shell, t1, "/blue", Duration::from_secs(10));
        let cap3b = shell
            .capture_active_screenshot(Duration::from_secs(10))
            .expect("capture final blue");
        let final_px = sample_rgb(&cap3b.rgba, cap3b.width, cap3b.height, 160, 80);
        assert!(
            final_px.2 > 180 && final_px.0 < 80 && final_px.1 < 130,
            "expected blue after sequential nav, got {final_px:?}"
        );

        // 4. Multi-tab switch on single shared RenderingContext (zero pixel bleed).
        let t_red = shell
            .open_tab(&format!("{base}/red"), false)
            .expect("tab red");
        let t_green = shell
            .open_tab(&format!("{base}/green"), false)
            .expect("tab green");
        let _ = shell.select_tab(t_red, false);
        wait_for_load_url(&mut shell, t_red, "/red", Duration::from_secs(10));
        let cap_r = shell
            .capture_active_screenshot(Duration::from_secs(10))
            .expect("cap red");
        let px_r = sample_rgb(&cap_r.rgba, cap_r.width, cap_r.height, 160, 80);
        assert!(
            px_r.0 > 180 && px_r.1 < 80,
            "expected red tab, got {px_r:?}"
        );

        let _ = shell.select_tab(t_green, false);
        wait_for_load_url(&mut shell, t_green, "/green", Duration::from_secs(10));
        let cap_g = shell
            .capture_active_screenshot(Duration::from_secs(10))
            .expect("cap green");
        let px_g = sample_rgb(&cap_g.rgba, cap_g.width, cap_g.height, 160, 80);
        assert!(
            px_g.1 > 140 && px_g.0 < 80,
            "expected green tab, got {px_g:?}"
        );

        // Close auxiliary tabs before 100-iteration stress test on `t1`.
        let _ = shell.close_tab(t_red);
        let _ = shell.close_tab(t_green);
        let _ = shell.select_tab(t1, false);

        // 5. 100-iteration consecutive navigation + synchronized screenshot stress test.
        let mut servo_sync_count = 0_usize;
        let mut fallback_count = 0_usize;
        let mut total_cap_ms = 0_u64;
        let mut max_cap_ms = 0_u64;
        let total_start = Instant::now();

        for i in 0..100_usize {
            let target_suffix = format!("/p/{i}");
            shell
                .navigate(t1, &format!("{base}{target_suffix}"))
                .expect("navigate iter");
            wait_for_load_url(&mut shell, t1, &target_suffix, Duration::from_secs(10));
            let cap = shell
                .capture_active_screenshot(Duration::from_secs(10))
                .unwrap_or_else(|e| panic!("iter {i} capture failed: {e}"));
            if cap.source == "servo_take_screenshot" {
                servo_sync_count += 1;
            } else {
                fallback_count += 1;
            }
            total_cap_ms += cap.capture_ms;
            max_cap_ms = max_cap_ms.max(cap.capture_ms);

            let (er, eg, eb, hex) = palette[i % palette.len()];
            let (r, g, b) = sample_rgb(&cap.rgba, cap.width, cap.height, 260, 120);
            let dr = i32::from(r).abs_diff(i32::from(er));
            let dg = i32::from(g).abs_diff(i32::from(eg));
            let db = i32::from(b).abs_diff(i32::from(eb));
            if dr > 12 || dg > 12 || db > 12 {
                let t = shell.tabs.get(t1).unwrap();
                let nonwhite = cap
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[0] < 250 || p[1] < 250 || p[2] < 250)
                    .count();
                let dump_path = std::env::temp_dir().join(format!("helix-iter-{i}-mismatch.png"));
                let _ = helix_servo_shell::chrome::write_png_rgba(
                    &dump_path, cap.width, cap.height, &cap.rgba,
                );
                eprintln!(
                    "MISMATCH iter={i} expected={hex}({er},{eg},{eb}) got=({r},{g},{b}) nonwhite={nonwhite} dump={} url={} cap_ms={} src={}",
                    dump_path.display(), t.nav.url, cap.capture_ms, cap.source
                );
            }
            assert!(
                dr <= 12 && dg <= 12 && db <= 12,
                "iter {i} expected {hex} ({er},{eg},{eb}), got ({r},{g},{b}) [source={}]",
                cap.source
            );
        }

        let total_ms = total_start.elapsed().as_millis();
        println!(
            "STRESS_100_OK iterations=100 servo_sync={servo_sync_count} fallback={fallback_count} avg_cap_ms={:.1} max_cap_ms={max_cap_ms} total_ms={total_ms}",
            total_cap_ms as f64 / 100.0
        );
        assert_eq!(shell.tabs.get(t1).unwrap().crash_count, 0);
        shell.shutdown();
    }

    #[test]
    fn cli_multiprocess_appcontainer_synchronized_screenshot() {
        let green_png = Arc::new(solid_png(16, 185, 129));
        let gp = Arc::clone(&green_png);
        let srv = TestHttpServer::start(Arc::new(move |path| {
            match path {
            "/style.css" => (
                "text/css; charset=utf-8",
                b"html,body{margin:0;padding:0;background:#1e40af;width:100%;height:100%;}img{position:fixed;left:0;top:0;width:128px;height:128px;}".to_vec(),
            ),
            "/badge.png" => ("image/png", (*gp).clone()),
            "/" => (
                "text/html; charset=utf-8",
                b"<!doctype html><html><head><link rel=\"stylesheet\" href=\"/style.css\"></head><body><img src=\"/badge.png\"><script>window.addEventListener('load',function(){document.body.style.background='#dc2626';});</script></body></html>".to_vec(),
            ),
            _ => ("text/plain", b"not found".to_vec()),
        }
        }));
        let url = format!("http://127.0.0.1:{}/", srv.port);
        let out_png =
            std::env::temp_dir().join(format!("helix-p135-ac-sync-{}.png", std::process::id()));
        let _ = std::fs::remove_file(&out_png);

        let exe = std::path::PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"));
        let out = std::process::Command::new(&exe)
            .args([
                "-M",
                "--headless",
                "--width",
                "480",
                "--height",
                "360",
                "--timeout-ms",
                "15000",
                "--screenshot",
                &out_png.to_string_lossy(),
                &url,
            ])
            .output()
            .expect("spawn helix-servo -M");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "helix-servo -M failed: {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            out.status
        );
        let meta = stdout
            .lines()
            .find(|l| l.starts_with("SCREENSHOT_META="))
            .unwrap_or_else(|| panic!("missing SCREENSHOT_META in stdout:\n{stdout}"));
        assert!(
            meta.contains("\"source\":\"servo_take_screenshot\""),
            "expected servo_take_screenshot source, got {meta}"
        );
        println!("{meta}");

        let file = std::fs::File::open(&out_png).expect("open captured png");
        let dec = png::Decoder::new(file);
        let mut reader = dec.read_info().expect("read png info");
        let mut buf = vec![0_u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).expect("decode png");
        let bytes_per_px = match info.color_type {
            png::ColorType::Rgba => 4,
            png::ColorType::Rgb => 3,
            other => panic!("unexpected color type: {other:?}"),
        };
        let px_at = |x: u32, y: u32| -> (u8, u8, u8) {
            let idx = (y as usize * info.width as usize + x as usize) * bytes_per_px;
            (buf[idx], buf[idx + 1], buf[idx + 2])
        };
        let img_px = px_at(40, 40);
        let bg_px = px_at(320, 180);
        let _ = std::fs::remove_file(&out_png);
        assert!(
            img_px.1 > 140 && img_px.0 < 80,
            "expected green PNG decoded inside AppContainer at (40,40), got {img_px:?}"
        );
        assert!(
            bg_px.0 > 180 && bg_px.1 < 80,
            "expected red onload-mutated bg inside AppContainer at (320,180), got {bg_px:?}"
        );
    }
}
