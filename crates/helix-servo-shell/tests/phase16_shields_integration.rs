//! Phase 16 integration tests for native Helix Shields CLI parsing, Servo `load_web_resource`
//! network interception, redirect blocking, cosmetic CSS injection, per-site allowlisting,
//! and private-mode zero-write guarantees.

use std::path::PathBuf;

use helix_servo_shell::types::{format_help_text, parse_cli_args, CliAction, ServoShellConfig};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn shields_cli_defaults_and_help_text() {
    let cfg = ServoShellConfig::default();
    assert!(cfg.shields_enabled);
    assert_eq!(cfg.shields_extra_lists, Vec::<std::path::PathBuf>::new());
    assert_eq!(cfg.shields_allow_hosts, Vec::<String>::new());

    let help = format_help_text();
    for flag in ["--disable-shields", "--shields-list", "--shields-allow"] {
        assert!(help.contains(flag), "help missing {flag}: {help}");
    }
}

#[test]
fn shields_cli_parses_disable_and_repeatable_lists_and_allow() {
    let Ok(CliAction::Run(cfg)) = parse_cli_args(&args(&[
        "--disable-shields",
        "--shields-list",
        "rules/a.txt",
        "--shields-list=rules/b.txt",
        "--shields-allow",
        "example.com",
        "--shields-allow=docs.example.org",
    ])) else {
        panic!("expected CliAction::Run");
    };

    assert!(!cfg.shields_enabled);
    assert_eq!(
        cfg.shields_extra_lists,
        vec![PathBuf::from("rules/a.txt"), PathBuf::from("rules/b.txt")]
    );
    assert_eq!(
        cfg.shields_allow_hosts,
        vec![
            String::from("example.com"),
            String::from("docs.example.org"),
        ]
    );
}

#[test]
fn shields_cli_rejects_empty_or_missing_values() {
    for bad in [
        &["--shields-list"][..],
        &["--shields-list", "   "][..],
        &["--shields-list="][..],
        &["--shields-allow"][..],
        &["--shields-allow", "   "][..],
        &["--shields-allow="][..],
    ] {
        assert!(
            parse_cli_args(&args(bad)).is_err(),
            "expected error for {bad:?}"
        );
    }
}

#[cfg(feature = "servo-engine")]
mod live_shields {
    use std::fs;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use helix_servo_shell::{
        ServoShell, ServoShellConfig, ServoTabEvent, ServoTabId, TabLoadStatus,
    };

    enum HttpReply {
        Ok(&'static str, Vec<u8>),
        Redirect(String),
        NotFound,
    }

    type Handler = Arc<dyn Fn(&str) -> HttpReply + Send + Sync>;

    struct TestHttpServer {
        port: u16,
        stop: Arc<AtomicBool>,
        join: Option<thread::JoinHandle<()>>,
    }

    impl TestHttpServer {
        fn start(handler: Handler) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
            listener.set_nonblocking(true).expect("set_nonblocking");
            let port = listener.local_addr().expect("local_addr").port();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = Arc::clone(&stop);

            let join = thread::spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let h = Arc::clone(&handler);
                            let _ = thread::spawn(move || handle_conn(stream, &*h));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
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

    fn handle_conn(mut stream: TcpStream, handler: &dyn Fn(&str) -> HttpReply) {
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
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or("/");
        let path_only = path.split('?').next().unwrap_or(path);

        let reply = handler(path_only);
        match reply {
            HttpReply::Ok(ct, body) => {
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
            }
            HttpReply::Redirect(location) => {
                let header = format!(
                    "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(header.as_bytes());
            }
            HttpReply::NotFound => {
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        }
    }

    fn tiny_png() -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer
            .write_image_data(&[16, 185, 129, 255])
            .expect("png data");
        drop(writer);
        out
    }

    fn unique_tmp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("helix_p16_shields_{label}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create tmp dir");
        dir
    }

    fn wait_and_collect_blocks(
        shell: &mut ServoShell,
        tab_id: ServoTabId,
        timeout: Duration,
        extra_settle: Duration,
    ) -> Vec<ServoTabEvent> {
        let mut blocked = Vec::new();
        let start = Instant::now();
        let mut completed_at: Option<Instant> = None;

        while start.elapsed() < timeout {
            for ev in shell.poll() {
                if let ServoTabEvent::ShieldsBlocked { tab_id: ev_tab, .. } = &ev {
                    if *ev_tab == tab_id {
                        blocked.push(ev);
                    }
                }
            }
            if shell.has_dirty_frame() {
                let _ = shell.paint_active_only();
            }
            let is_complete = shell
                .tabs
                .get(tab_id)
                .is_some_and(|t| matches!(t.nav.load_status, TabLoadStatus::Complete));
            if is_complete {
                let done_time = *completed_at.get_or_insert_with(Instant::now);
                if done_time.elapsed() >= extra_settle {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(12));
        }

        blocked
    }

    /// Single in-process `ServoShell` test because Servo `0.9.0`'s `Opts` singleton can only be
    /// initialized once per OS process.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn live_servo_shields_end_to_end() {
        let tmp_dir = unique_tmp_dir("e2e");
        let profile_dir = tmp_dir.join("profile");
        let rules_path = tmp_dir.join("extra_rules.txt");

        let ad_hits = Arc::new(AtomicUsize::new(0));
        let ad_hits_srv = Arc::clone(&ad_hits);
        let ad_png = Arc::new(tiny_png());
        let ad_png_srv = Arc::clone(&ad_png);
        let ad_srv = TestHttpServer::start(Arc::new(move |path| match path {
            "/ad-script.js" => {
                ad_hits_srv.fetch_add(1, Ordering::SeqCst);
                HttpReply::Ok(
                    "application/javascript; charset=utf-8",
                    b"window.__adLoaded = true;".to_vec(),
                )
            }
            "/ad-pixel.png" => {
                ad_hits_srv.fetch_add(1, Ordering::SeqCst);
                HttpReply::Ok("image/png", (*ad_png_srv).clone())
            }
            "/ad-track.json" => {
                ad_hits_srv.fetch_add(1, Ordering::SeqCst);
                HttpReply::Ok("application/json", b"{\"tracked\":true}".to_vec())
            }
            "/redir-ad.js" => {
                ad_hits_srv.fetch_add(1, Ordering::SeqCst);
                HttpReply::Ok(
                    "application/javascript; charset=utf-8",
                    b"window.__redirAdLoaded = true;".to_vec(),
                )
            }
            _ => HttpReply::NotFound,
        }));
        let ad_port = ad_srv.port;

        let fp_script_hits = Arc::new(AtomicUsize::new(0));
        let fp_img_hits = Arc::new(AtomicUsize::new(0));
        let fp_fetch_hits = Arc::new(AtomicUsize::new(0));
        let redir_src_hits = Arc::new(AtomicUsize::new(0));

        let fp_script_srv = Arc::clone(&fp_script_hits);
        let fp_img_srv = Arc::clone(&fp_img_hits);
        let fp_fetch_srv = Arc::clone(&fp_fetch_hits);
        let redir_src_srv = Arc::clone(&redir_src_hits);
        let fp_png = Arc::new(tiny_png());
        let fp_png_srv = Arc::clone(&fp_png);

        let page_html = format!(
            "<!doctype html><html><head><title>Shields E2E</title></head>\
             <body>\
             <div class=\"helix-ad-slot\" id=\"ad-box\">AD</div>\
             <div class=\"helix-real-content\" id=\"real-box\">REAL</div>\
             <script src=\"/fp-script.js\"></script>\
             <img src=\"/fp-image.png\">\
             <script src=\"http://127.0.0.1:{ad_port}/ad-script.js\"></script>\
             <img src=\"http://127.0.0.1:{ad_port}/ad-pixel.png\">\
             <script src=\"/redir-to-ad\"></script>\
             <script>\
               fetch('/fp-data.json').catch(function(){{}});\
               fetch('http://127.0.0.1:{ad_port}/ad-track.json').catch(function(){{}});\
             </script>\
             </body></html>"
        );
        let page_bytes = Arc::new(page_html.into_bytes());
        let page_srv = Arc::clone(&page_bytes);

        let fp_srv = TestHttpServer::start(Arc::new(move |path| match path {
            "/page.html" => HttpReply::Ok("text/html; charset=utf-8", (*page_srv).clone()),
            "/fp-script.js" => {
                fp_script_srv.fetch_add(1, Ordering::SeqCst);
                HttpReply::Ok(
                    "application/javascript; charset=utf-8",
                    b"window.__fpLoaded = true;".to_vec(),
                )
            }
            "/fp-image.png" => {
                fp_img_srv.fetch_add(1, Ordering::SeqCst);
                HttpReply::Ok("image/png", (*fp_png_srv).clone())
            }
            "/fp-data.json" => {
                fp_fetch_srv.fetch_add(1, Ordering::SeqCst);
                HttpReply::Ok("application/json", b"{\"ok\":true}".to_vec())
            }
            "/redir-to-ad" => {
                redir_src_srv.fetch_add(1, Ordering::SeqCst);
                HttpReply::Redirect(format!("http://127.0.0.1:{ad_port}/redir-ad.js"))
            }
            _ => HttpReply::NotFound,
        }));
        let page_url = format!("http://127.0.0.1:{}/page.html", fp_srv.port);

        let rules_content = format!(
            "! Helix Phase 16 Shields integration test rules\n\
             |http://127.0.0.1:{ad_port}/ad-script.js\n\
             |http://127.0.0.1:{ad_port}/ad-pixel.png\n\
             |http://127.0.0.1:{ad_port}/ad-track.json\n\
             |http://127.0.0.1:{ad_port}/redir-ad.js\n\
             127.0.0.1##.helix-ad-slot\n"
        );
        fs::write(&rules_path, rules_content).expect("write extra_rules.txt");

        let cfg = ServoShellConfig {
            width: 640,
            height: 480,
            headless: true,
            enable_multiprocess: false,
            enable_sandbox: false,
            private_browsing: true,
            user_data_dir: Some(profile_dir.clone()),
            shields_enabled: true,
            shields_extra_lists: vec![rules_path],
            ..ServoShellConfig::default()
        };
        let mut shell = ServoShell::new(&cfg, 640, 400, None).expect("ServoShell init");

        // Phase A: Shields active — blocked requests must NEVER reach ad_srv.
        let tab_id = shell.open_tab(&page_url, true).expect("open_tab");
        let blocked_events = wait_and_collect_blocks(
            &mut shell,
            tab_id,
            Duration::from_secs(15),
            Duration::from_millis(600),
        );

        assert_eq!(
            ad_hits.load(Ordering::SeqCst),
            0,
            "blocked ad/tracker/redirect requests must never reach ad HTTP server"
        );
        assert!(
            fp_script_hits.load(Ordering::SeqCst) > 0,
            "first-party script must load"
        );
        assert!(
            fp_img_hits.load(Ordering::SeqCst) > 0,
            "first-party image must load"
        );
        assert!(
            fp_fetch_hits.load(Ordering::SeqCst) > 0,
            "first-party fetch must load"
        );
        assert!(
            redir_src_hits.load(Ordering::SeqCst) > 0,
            "first-party redirect source should have been requested"
        );
        assert!(
            blocked_events.len() >= 4,
            "expected >= 4 ShieldsBlocked events (script, image, fetch, redirect), got {}",
            blocked_events.len()
        );
        assert_eq!(
            shell.tab_blocked_count(tab_id),
            blocked_events.len() as u64,
            "tab_blocked_count must match ShieldsBlocked events"
        );

        let probe_a = shell
            .evaluate_active_js(
                "JSON.stringify({fp:!!window.__fpLoaded,ad:!!window.__adLoaded,redirAd:!!window.__redirAdLoaded,style:!!document.getElementById('helix-shields-cosmetic'),adDisp:getComputedStyle(document.getElementById('ad-box')).display,realDisp:getComputedStyle(document.getElementById('real-box')).display})",
                Duration::from_secs(5),
            )
            .expect("probe_a JS");
        assert!(probe_a.contains("\"fp\":true"), "probe_a={probe_a}");
        assert!(probe_a.contains("\"ad\":false"), "probe_a={probe_a}");
        assert!(probe_a.contains("\"redirAd\":false"), "probe_a={probe_a}");
        assert!(probe_a.contains("\"style\":true"), "probe_a={probe_a}");
        assert!(probe_a.contains("\"adDisp\":\"none\""), "probe_a={probe_a}");
        assert!(
            !probe_a.contains("\"realDisp\":\"none\""),
            "probe_a={probe_a}"
        );

        let stats_json = shell.shields_stats_json();
        assert!(
            stats_json.contains("\"blocked_requests\":"),
            "stats={stats_json}"
        );
        assert!(
            stats_json.contains("\"cosmetic_injections\":"),
            "stats={stats_json}"
        );
        assert!(shell.shields().stats_snapshot().cosmetic_injections >= 1);

        // Phase B: Allowlist 127.0.0.1 in memory — previously blocked requests now succeed,
        // cosmetic stylesheet is not injected, and tab_blocked_count resets to 0.
        let allow_res = shell.shields().set_site_allowlisted("127.0.0.1", true);
        assert!(allow_res.is_ok(), "allowlist update failed: {allow_res:?}");

        let _ = shell
            .navigate(tab_id, &page_url)
            .expect("navigate allowlisted");
        let blocked_after = wait_and_collect_blocks(
            &mut shell,
            tab_id,
            Duration::from_secs(15),
            Duration::from_millis(600),
        );
        assert!(
            blocked_after.is_empty(),
            "allowlisted host should not emit ShieldsBlocked events: {blocked_after:?}"
        );
        assert_eq!(shell.tab_blocked_count(tab_id), 0);
        assert!(
            ad_hits.load(Ordering::SeqCst) > 0,
            "allowlisted host must allow third-origin ad/tracker requests through"
        );

        let probe_b = shell
            .evaluate_active_js(
                "JSON.stringify({style:!!document.getElementById('helix-shields-cosmetic')})",
                Duration::from_secs(5),
            )
            .expect("probe_b JS");
        assert!(probe_b.contains("\"style\":false"), "probe_b={probe_b}");

        shell.shutdown();

        // Phase C: Private mode must leave zero shields_config.cfg or bottles/ files on disk.
        assert!(
            !profile_dir.join("shields_config.cfg").exists(),
            "private mode must not write shields_config.cfg"
        );
        assert!(
            !profile_dir.join("bottles").exists(),
            "private mode must not create bottles/"
        );

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
