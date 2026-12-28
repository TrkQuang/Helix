//! Phase 16.2 integration tests for native DevTools drawer and streaming Downloads backend.
//!
//! Uses real loopback `TcpListener` HTTP/1.1 servers (no mocks).
//! Covers: streaming progress & exact byte match, pause/resume (206 Range + If-Range),
//! 200 OK fallback restart, cancel temp cleanup, retry after failure, filename conflict
//! numbering, path traversal & dangerous URL sanitization, private mode zero TSV writes,
//! chunked transfer-encoding, Windows Mark-of-the-Web (`:Zone.Identifier`), and full
//! `DevToolsState` unit behavior (isolation, caps, JSON parsing, IME, layout/hit-testing).

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use helix_servo_shell::chrome::devtools::{
    parse_inline_style_edit, DevToolsAction, DevToolsConsoleLevel, DevToolsHitTarget,
    DevToolsInputFocus, DevToolsNetworkEntry, DevToolsNetworkStatus, DevToolsState, DevToolsTab,
    MAX_DEVTOOLS_CONSOLE_ENTRIES, MAX_DEVTOOLS_NETWORK_ENTRIES, MAX_DEVTOOLS_TABS,
};
use helix_servo_shell::chrome::{KeyCode, Modifiers};
use helix_servo_shell::downloads::{
    allocate_unique_path, parse_content_disposition_filename, validate_download_url,
    DownloadManager, TransferState,
};
use helix_servo_shell::user_data::DownloadsStore;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "helix_phase16_2_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        Self(make_temp_dir(label))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0_u8; 512];
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    loop {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 8192 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn parse_range_start(req: &str) -> Option<usize> {
    for line in req.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("range:") {
            let trimmed = rest.trim();
            if let Some(bytes) = trimmed.strip_prefix("bytes=") {
                let (start_s, _) = bytes.split_once('-')?;
                return start_s.trim().parse::<usize>().ok();
            }
        }
    }
    None
}

fn wait_until(
    mgr: &mut DownloadManager,
    id: u64,
    timeout: Duration,
    pred: impl Fn(TransferState) -> bool,
) -> TransferState {
    let start = Instant::now();
    while start.elapsed() < timeout {
        mgr.poll_updates();
        if let Some(rec) = mgr.get(id) {
            if pred(rec.state) {
                return rec.state;
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
    mgr.poll_updates();
    mgr.get(id).map_or(TransferState::Failed, |r| r.state)
}

fn deterministic_payload(len: usize) -> Vec<u8> {
    (0..len).map(|i| ((i * 37 + 13) % 251) as u8).collect()
}

#[test]
fn streaming_download_matches_exact_bytes_and_persists_tsv() {
    let tmp = TempDirGuard::new("stream_exact");
    let profile_dir = tmp.path().join("profile");
    let dl_dir = tmp.path().join("downloads");
    let payload = deterministic_payload(128 * 1024);
    let payload_srv = payload.clone();

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("local addr").port();
    let srv = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let _ = read_http_request(&mut stream);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
            payload_srv.len()
        );
        stream.write_all(head.as_bytes()).expect("write head");
        for chunk in payload_srv.chunks(16 * 1024) {
            stream.write_all(chunk).expect("write chunk");
            thread::sleep(Duration::from_millis(5));
        }
    });

    let mut mgr = DownloadManager::new(profile_dir.clone(), dl_dir, false);
    let url = format!("http://127.0.0.1:{port}/sample.bin");
    let id = mgr.start(&url).expect("start download");
    let state = wait_until(&mut mgr, id, Duration::from_secs(10), |s| {
        s == TransferState::Completed || s == TransferState::Failed
    });
    assert_eq!(state, TransferState::Completed);

    let rec = mgr.get(id).expect("record exists");
    assert_eq!(rec.bytes_received, payload.len() as u64);
    assert_eq!(rec.total_bytes, Some(payload.len() as u64));
    assert_eq!(rec.filename, "sample.bin");
    assert!(!rec.temp_path.exists(), "temp file must be finalized away");
    assert_eq!(fs::read(&rec.dest_path).expect("read output"), payload);

    // Verify TSV round-trips cleanly through user_data::DownloadsStore.
    let tsv = fs::read_to_string(profile_dir.join("downloads.tsv")).expect("downloads.tsv");
    let store = DownloadsStore::deserialize(&tsv);
    assert_eq!(store.len(), 1);
    assert_eq!(store.list()[0].filename, "sample.bin");
    assert!(!store.list()[0].dangerous_warning);

    #[cfg(windows)]
    {
        assert!(
            rec.motw_applied,
            "expected Windows MotW ADS to apply on NTFS"
        );
        let ads_path = format!("{}:Zone.Identifier", rec.dest_path.display());
        let ads = fs::read_to_string(ads_path).expect("read Zone.Identifier ADS");
        assert!(ads.contains("[ZoneTransfer]"));
        assert!(ads.contains("ZoneId=3"));
        assert!(ads.contains("HostUrl=http://127.0.0.1:"));
    }

    let _ = srv.join();
}

#[test]
fn pause_and_resume_with_206_range_and_if_range() {
    let tmp = TempDirGuard::new("pause_resume_206");
    let profile_dir = tmp.path().join("profile");
    let dl_dir = tmp.path().join("downloads");
    let payload = deterministic_payload(192 * 1024);
    let payload_srv = Arc::new(payload.clone());
    let saw_if_range = Arc::new(AtomicBool::new(false));
    let saw_if_range_srv = Arc::clone(&saw_if_range);
    let first_sent = Arc::new(AtomicBool::new(false));
    let first_sent_srv = Arc::clone(&first_sent);

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let srv = thread::spawn(move || {
        // Connection 1: send first half slowly so client pauses mid-stream.
        let (mut s1, _) = listener.accept().expect("accept 1");
        let _ = read_http_request(&mut s1);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"etag-42\"\r\nConnection: close\r\n\r\n",
            payload_srv.len()
        );
        let _ = s1.write_all(head.as_bytes());
        for (i, chunk) in payload_srv.chunks(8192).enumerate() {
            if s1.write_all(chunk).is_err() {
                break;
            }
            if i == 2 {
                first_sent_srv.store(true, Ordering::Release);
            }
            thread::sleep(Duration::from_millis(45));
        }

        // Connection 2: honor Range + verify If-Range header.
        let (mut s2, _) = listener.accept().expect("accept 2");
        let req2 = read_http_request(&mut s2);
        if req2.to_ascii_lowercase().contains("if-range: \"etag-42\"") {
            saw_if_range_srv.store(true, Ordering::Release);
        }
        let start = parse_range_start(&req2).unwrap_or(0).min(payload_srv.len());
        let tail = &payload_srv[start..];
        let head2 = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"etag-42\"\r\nConnection: close\r\n\r\n",
            payload_srv.len() - 1,
            payload_srv.len(),
            tail.len()
        );
        let _ = s2.write_all(head2.as_bytes());
        let _ = s2.write_all(tail);
    });

    let mut mgr = DownloadManager::new(profile_dir, dl_dir, false);
    let url = format!("http://127.0.0.1:{port}/partial.bin");
    let id = mgr.start(&url).expect("start");

    let start_wait = Instant::now();
    while !first_sent.load(Ordering::Acquire) && start_wait.elapsed() < Duration::from_secs(5) {
        mgr.poll_updates();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(mgr.pause(id), "pause must signal active worker");
    let paused = wait_until(&mut mgr, id, Duration::from_secs(5), |s| {
        s == TransferState::Paused
    });
    assert_eq!(paused, TransferState::Paused);

    let mid = mgr.get(id).expect("paused record");
    assert!(mid.bytes_received > 0 && mid.bytes_received < payload.len() as u64);
    assert!(
        mid.temp_path.exists(),
        "temp file must persist while paused"
    );
    assert!(mid.accept_ranges);

    assert!(mgr.resume(id), "resume paused download");
    let done = wait_until(&mut mgr, id, Duration::from_secs(10), |s| {
        s == TransferState::Completed || s == TransferState::Failed
    });
    assert_eq!(done, TransferState::Completed);
    assert!(
        saw_if_range.load(Ordering::Acquire),
        "expected If-Range header on resume"
    );

    let rec = mgr.get(id).expect("completed record");
    assert_eq!(fs::read(&rec.dest_path).expect("read"), payload);
    let _ = srv.join();
}

#[test]
fn resume_restarts_cleanly_when_server_replies_200_instead_of_206() {
    let tmp = TempDirGuard::new("resume_fallback_200");
    let profile_dir = tmp.path().join("profile");
    let dl_dir = tmp.path().join("downloads");
    let payload = deterministic_payload(96 * 1024);
    let payload_srv = Arc::new(payload.clone());
    let first_sent = Arc::new(AtomicBool::new(false));
    let first_sent_srv = Arc::clone(&first_sent);

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let srv = thread::spawn(move || {
        let (mut s1, _) = listener.accept().expect("accept 1");
        let _ = read_http_request(&mut s1);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
            payload_srv.len()
        );
        let _ = s1.write_all(head.as_bytes());
        for (i, chunk) in payload_srv.chunks(8192).enumerate() {
            if s1.write_all(chunk).is_err() {
                break;
            }
            if i == 1 {
                first_sent_srv.store(true, Ordering::Release);
            }
            thread::sleep(Duration::from_millis(45));
        }

        // Ignore Range and reply 200 OK with full payload.
        let (mut s2, _) = listener.accept().expect("accept 2");
        let _ = read_http_request(&mut s2);
        let head2 = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload_srv.len()
        );
        let _ = s2.write_all(head2.as_bytes());
        let _ = s2.write_all(&payload_srv);
    });

    let mut mgr = DownloadManager::new(profile_dir, dl_dir, false);
    let id = mgr
        .start(&format!("http://127.0.0.1:{port}/fallback.bin"))
        .expect("start");
    let start_wait = Instant::now();
    while !first_sent.load(Ordering::Acquire) && start_wait.elapsed() < Duration::from_secs(5) {
        mgr.poll_updates();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(mgr.pause(id));
    assert_eq!(
        wait_until(&mut mgr, id, Duration::from_secs(5), |s| s
            == TransferState::Paused),
        TransferState::Paused
    );
    assert!(mgr.resume(id));
    assert_eq!(
        wait_until(&mut mgr, id, Duration::from_secs(10), |s| {
            s == TransferState::Completed || s == TransferState::Failed
        }),
        TransferState::Completed
    );
    let rec = mgr.get(id).expect("record");
    assert_eq!(fs::read(&rec.dest_path).expect("read"), payload);
    let _ = srv.join();
}

#[test]
fn cancel_removes_temp_file_and_retry_recovers_from_failure() {
    let tmp = TempDirGuard::new("cancel_retry");
    let profile_dir = tmp.path().join("profile");
    let dl_dir = tmp.path().join("downloads");
    let payload = b"recovered-payload-bytes".to_vec();
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_srv = Arc::clone(&attempts);
    let payload_srv = payload.clone();

    // Server 1: slow stream for cancel test.
    let listener_cancel = TcpListener::bind("127.0.0.1:0").expect("bind cancel");
    let port_cancel = listener_cancel.local_addr().expect("addr").port();
    let srv_cancel = thread::spawn(move || {
        let (mut s, _) = listener_cancel.accept().expect("accept");
        let _ = read_http_request(&mut s);
        let _ =
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 524288\r\nConnection: close\r\n\r\n");
        let buf = [0xAB_u8; 4096];
        for _ in 0..128 {
            if s.write_all(&buf).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(30));
        }
    });

    // Server 2: 500 on attempt 1, 200 on attempt 2.
    let listener_retry = TcpListener::bind("127.0.0.1:0").expect("bind retry");
    let port_retry = listener_retry.local_addr().expect("addr").port();
    let srv_retry = thread::spawn(move || {
        for _ in 0..2 {
            let (mut s, _) = listener_retry.accept().expect("accept retry");
            let _ = read_http_request(&mut s);
            let n = attempts_srv.fetch_add(1, Ordering::AcqRel);
            if n == 0 {
                let _ = s.write_all(b"HTTP/1.1 500 Server Error\r\nContent-Length: 4\r\nConnection: close\r\n\r\nfail");
            } else {
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload_srv.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&payload_srv);
            }
        }
    });

    let mut mgr = DownloadManager::new(profile_dir, dl_dir, false);
    let cancel_id = mgr
        .start(&format!("http://127.0.0.1:{port_cancel}/big.bin"))
        .expect("start cancel");
    thread::sleep(Duration::from_millis(80));
    mgr.poll_updates();
    assert!(mgr.cancel(cancel_id));
    assert_eq!(
        wait_until(&mut mgr, cancel_id, Duration::from_secs(5), |s| s
            == TransferState::Cancelled),
        TransferState::Cancelled
    );
    let cancelled = mgr.get(cancel_id).expect("cancelled rec");
    assert!(
        !cancelled.temp_path.exists(),
        "cancel must delete .helixdownload"
    );
    assert!(!cancelled.dest_path.exists());

    let retry_id = mgr
        .start(&format!("http://127.0.0.1:{port_retry}/flaky.txt"))
        .expect("start retry");
    assert_eq!(
        wait_until(&mut mgr, retry_id, Duration::from_secs(5), |s| s
            == TransferState::Failed),
        TransferState::Failed
    );
    assert!(mgr.retry(retry_id));
    assert_eq!(
        wait_until(&mut mgr, retry_id, Duration::from_secs(5), |s| s
            == TransferState::Completed),
        TransferState::Completed
    );
    assert_eq!(
        fs::read(&mgr.get(retry_id).expect("rec").dest_path).expect("read"),
        payload
    );

    let _ = srv_cancel.join();
    let _ = srv_retry.join();
}

#[test]
fn chunked_transfer_encoding_and_conflict_numbering() {
    let tmp = TempDirGuard::new("chunked_conflict");
    let profile_dir = tmp.path().join("profile");
    let dl_dir = tmp.path().join("downloads");
    fs::create_dir_all(&dl_dir).expect("mkdir");
    fs::write(dl_dir.join("chunked.txt"), b"existing").expect("seed conflict");

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let srv = thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("accept");
        let _ = read_http_request(&mut s);
        let resp = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Transfer-Encoding: chunked\r\n",
            "Connection: close\r\n\r\n",
            "5\r\nHello\r\n",
            "7;ext=1\r\n, Helix\r\n",
            "0\r\n\r\n"
        );
        let _ = s.write_all(resp.as_bytes());
    });

    let mut mgr = DownloadManager::new(profile_dir, dl_dir.clone(), false);
    let id = mgr
        .start(&format!("http://127.0.0.1:{port}/chunked.txt"))
        .expect("start");
    assert_eq!(
        wait_until(&mut mgr, id, Duration::from_secs(5), |s| s
            == TransferState::Completed),
        TransferState::Completed
    );
    let rec = mgr.get(id).expect("record");
    assert_eq!(rec.filename, "chunked (1).txt");
    assert_eq!(
        fs::read_to_string(&rec.dest_path).expect("read"),
        "Hello, Helix"
    );
    let _ = srv.join();
}

#[test]
fn filename_sanitization_conflict_numbering_and_scheme_blocking() {
    let tmp = TempDirGuard::new("sanitize");
    assert!(validate_download_url("javascript:alert(1)").is_err());
    assert!(validate_download_url("data:text/html,<h1>x</h1>").is_err());
    assert!(validate_download_url("file:///C:/Windows/win.ini").is_err());
    assert!(validate_download_url("http://example.com/\0bad").is_err());
    assert!(validate_download_url("https://example.com/file.zip").is_ok());

    let parsed = parse_content_disposition_filename("attachment; filename=\"../../evil\0.exe\"")
        .expect("filename parsed");
    assert!(!parsed.contains('/'));
    assert!(!parsed.contains('\\'));
    assert!(!parsed.contains(".."));
    assert!(!parsed.contains('\0'));
    assert_eq!(parsed, "evil.exe");

    let (n0, p0) = allocate_unique_path(tmp.path(), "report.pdf").expect("slot 0");
    assert_eq!(n0, "report.pdf");
    fs::write(&p0, b"first").expect("seed");
    let (n1, _) = allocate_unique_path(tmp.path(), "report.pdf").expect("slot 1");
    assert_eq!(n1, "report (1).pdf");
}

#[test]
fn private_mode_writes_zero_tsv_files_to_disk() {
    let tmp = TempDirGuard::new("private_zero_tsv");
    let profile_dir = tmp.path().join("private_profile_must_not_exist");
    let dl_dir = tmp.path().join("downloads");

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let srv = thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("accept");
        let _ = read_http_request(&mut s);
        let _ = s
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nprivate");
    });

    let mut mgr = DownloadManager::new(profile_dir.clone(), dl_dir, true);
    let id = mgr
        .start(&format!("http://127.0.0.1:{port}/secret.txt"))
        .expect("start");
    assert_eq!(
        wait_until(&mut mgr, id, Duration::from_secs(5), |s| s
            == TransferState::Completed),
        TransferState::Completed
    );
    assert!(
        !profile_dir.exists(),
        "private mode must never create profile_dir"
    );
    assert!(!profile_dir.join("downloads.tsv").exists());
    assert!(!profile_dir.join("downloads.meta.tsv").exists());
    assert!(!mgr.save_to_profile_dir().expect("no-op ok"));
    let _ = srv.join();
}

#[test]
fn devtools_state_isolation_caps_ime_json_and_narrow_layout() {
    let mut dt = DevToolsState::new();
    dt.toggle();
    assert!(dt.open);

    // Remote badge hidden unless enabled AND authenticated.
    dt.set_remote_devtools(Some(9222), false);
    assert_eq!(dt.remote_badge_text(), None);
    dt.set_remote_devtools(Some(9222), true);
    assert_eq!(dt.remote_badge_text().as_deref(), Some("127.0.0.1:9222"));

    // Per-tab console isolation & cap + clear.
    dt.set_active_tab_id(1);
    for i in 0..(MAX_DEVTOOLS_CONSOLE_ENTRIES + 25) {
        dt.record_console(1, "warn", format!("tab1 msg {i}"));
    }
    dt.record_console(2, "error", String::from("tab2 error"));
    let d1 = dt.tab_data(1).expect("tab1");
    let d2 = dt.tab_data(2).expect("tab2");
    assert_eq!(d1.console.len(), MAX_DEVTOOLS_CONSOLE_ENTRIES);
    assert_eq!(d2.console.len(), 1);
    assert_eq!(d2.console[0].level, DevToolsConsoleLevel::Error);
    dt.clear_console(1);
    assert!(dt.tab_data(1).expect("tab1").console.is_empty());
    assert_eq!(dt.tab_data(2).expect("tab2").console.len(), 1);

    // Network cap.
    for i in 0..(MAX_DEVTOOLS_NETWORK_ENTRIES + 10) {
        dt.record_network(
            1,
            DevToolsNetworkEntry {
                method: String::from("GET"),
                url: format!("https://example.com/a{i}.js"),
                resource_type: String::from("script"),
                status: if i % 2 == 0 {
                    DevToolsNetworkStatus::Blocked
                } else {
                    DevToolsNetworkStatus::Allowed
                },
                elapsed_ms: i as u64,
                matched_rule: None,
            },
        );
    }
    assert_eq!(
        dt.tab_data(1).expect("tab1").network.len(),
        MAX_DEVTOOLS_NETWORK_ENTRIES
    );

    // Elements JSON parse & selection.
    let snap = r##"{"ok":true,"mode":"snapshot","truncated":false,"nodes":[{"depth":0,"tag":"html","id":"","classes":"","text":"","selector":"html","children":1},{"depth":1,"tag":"h1","id":"hero","classes":"title main","text":"Xin chào","selector":"#hero","children":0}]}"##;
    assert_eq!(dt.apply_dom_snapshot_json(1, snap).expect("parse snap"), 2);
    assert_eq!(
        dt.tab_data(1).expect("tab1").dom_nodes[1].text_preview,
        "Xin chào"
    );

    let inspect = r##"{"ok":true,"mode":"inspect","selector":"#hero","tag":"h1","attributes":[["id","hero"]],"computed":[["color","rgb(255, 255, 255)"]],"inline":[],"box":{"x":12.5,"y":24.0,"width":320.0,"height":48.0}}"##;
    dt.apply_element_details_json(1, inspect)
        .expect("parse inspect");
    let details = dt
        .tab_data(1)
        .expect("tab1")
        .selected_details
        .as_ref()
        .expect("details");
    assert_eq!(details.box_metrics.width, 320.0);
    assert_eq!(
        parse_inline_style_edit("color: #b194ff;"),
        Some((String::from("color"), String::from("#b194ff")))
    );
    assert!(parse_inline_style_edit("bad prop: 1").is_none());

    // Vietnamese IME preedit + commit in Console input.
    dt.open_tab(DevToolsTab::Console);
    assert_eq!(dt.focused_input, DevToolsInputFocus::Console);
    assert!(dt.set_preedit(Some(String::from("tie")), Some((3, 3))));
    assert_eq!(dt.console_input.display_text(), "tie");
    assert!(dt.commit_ime("tiếng Việt"));
    assert_eq!(dt.console_input.display_text(), "tiếng Việt");
    let act = dt.handle_key(&KeyCode::Enter, None, Modifiers::default());
    assert_eq!(
        act,
        Some(DevToolsAction::EvalJs {
            tab_id: 1,
            expression: String::from("tiếng Việt"),
        })
    );

    // Bounded tab map eviction.
    for id in 10..(10 + MAX_DEVTOOLS_TABS as u64 + 10) {
        dt.record_console(id, "log", String::from("hi"));
    }
    assert!(dt.tracked_tab_count() <= MAX_DEVTOOLS_TABS);

    // Narrow window layout & paint must not panic or return invalid hit targets.
    let mut buf = vec![0_u8; 120 * 180 * 4];
    dt.paint(&mut buf, 120, 180, 1.0, false, 82.0);
    let lay = dt.layout(120.0, 180.0, 82.0);
    assert!(lay.drawer.h >= 0.0);
    let close_x = lay.close_button.x + lay.close_button.w * 0.5;
    let close_y = lay.close_button.y + lay.close_button.h * 0.5;
    assert_eq!(
        dt.hit_test(120.0, 180.0, 82.0, close_x, close_y),
        Some(DevToolsHitTarget::CloseButton)
    );
}
