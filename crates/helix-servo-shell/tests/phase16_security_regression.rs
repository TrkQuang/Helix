//! Phase 16 (WP G — Security Regression & Hardening) verification suite.
//!
//! Covers:
//! - Scheme gate & SOP/navigation blocking (`javascript:`, `vbscript:`, `data:`, control-char
//!   evasion, `file://` UNC/device/NUL/traversal escape).
//! - Secure download handling (path traversal, NTFS ADS `:`, Windows reserved names including
//!   `CONIN$`/`CONOUT$`, bidi/zero-width spoofing, extended dangerous executable extensions).
//! - Bounded tab/crash recovery tracking (`TabRegistry` crash state transitions, recovery,
//!   tombstone stale-event suppression, closed-tab stack cap).
//! - Windows kernel isolation, IPC authentication, invalid SDDL SID rejection, pipe PID checks,
//!   and protocol payload/frame bounds rejection (gated behind `#[cfg(all(windows, feature = "servo-engine"))]`).

use helix_network::{FileAccessPolicy, SchemePolicy};
use helix_servo_shell::security::{
    is_dangerous_download_extension, is_file_url_allowed, sanitize_download_filename,
};
use helix_servo_shell::tabs::MAX_CLOSED_TABS;
use helix_servo_shell::{
    FrameLifecycleState, HelixNavigationGate, NavigationDecision, ServoTabEvent, TabLoadStatus,
    TabRegistry,
};

#[test]
fn scheme_gate_blocks_dangerous_obfuscated_and_data_schemes() {
    let gate = HelixNavigationGate::default();

    for allowed in [
        "https://example.com/",
        "http://127.0.0.1:8080/page",
        "about:blank",
        "helix://newtab",
    ] {
        let decision = gate.evaluate(allowed);
        assert!(
            matches!(
                decision,
                NavigationDecision::Allow | NavigationDecision::InternalPage
            ),
            "expected allowed for {allowed}, got {decision:?}"
        );
    }

    for blocked in [
        "",
        "   ",
        "javascript:alert(1)",
        "JAVASCRIPT:alert(1)",
        "java\tscript:alert(1)",
        "java\nscript:alert(1)",
        "java\rscript:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html,<script>alert(1)</script>",
        "data:application/xhtml+xml,<html/>",
        "data:image/svg+xml,<svg onload=alert(1)/>",
        "data:text/plain,hello",
        "blob:https://example.com/550e8400-e29b-41d4-a716-446655440000",
        "https://example.com/\r\nX-Injected: 1",
        "https://example.com/\0path",
        "ftp://example.com/file",
    ] {
        assert!(
            matches!(gate.evaluate(blocked), NavigationDecision::Deny(_)),
            "expected Deny for {blocked:?}"
        );
    }
}

#[test]
fn file_url_blocks_unc_shares_device_paths_nul_and_traversal() {
    let base = std::env::temp_dir().join(format!("helix_p16_file_sec_{}", std::process::id()));
    let allowed = base.join("allowed");
    let _ = std::fs::create_dir_all(&allowed);
    let inside = allowed.join("ok.html");
    let outside = base.join("secret.txt");
    std::fs::write(&inside, "<h1>ok</h1>").expect("write inside file");
    std::fs::write(&outside, "secret").expect("write outside file");

    let mut policy = SchemePolicy::browser_default();
    policy.file_access = FileAccessPolicy::allow_directory(&allowed);
    let gate = HelixNavigationGate::new(policy.clone());

    let inside_url = format!(
        "file:///{}",
        inside
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
    );
    let outside_url = format!(
        "file:///{}",
        outside
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
    );
    let traversal_url = format!(
        "file:///{}/allowed/../secret.txt",
        base.to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
    );

    assert!(is_file_url_allowed(&inside_url, &policy));
    assert_eq!(gate.evaluate(&inside_url), NavigationDecision::Allow);

    for bad_file_url in [
        outside_url.as_str(),
        traversal_url.as_str(),
        r"\\server\share\secret.txt",
        "file://evil.example/share/secret.txt",
        "file://192.168.1.10/c$/Windows/win.ini",
        "file:////evil.example/share/secret.txt",
        r"file:///\\evil.example\share\secret.txt",
        r"file:///\\.\C:\Windows\win.ini",
        r"file:///\\?\C:\Windows\win.ini",
        "file:///%5c%5cevil.example%5cshare%5csecret.txt",
        "file:///%5c.%5cC:/Windows/win.ini",
        "file:///./C:/Windows/win.ini",
        "file:///C:/Windows/win.ini%00.html",
        "file:///C:/Windows/win.ini\0.html",
    ] {
        assert!(
            !is_file_url_allowed(bad_file_url, &policy),
            "expected is_file_url_allowed=false for {bad_file_url:?}"
        );
        assert!(
            matches!(gate.evaluate(bad_file_url), NavigationDecision::Deny(_)),
            "expected gate Deny for {bad_file_url:?}"
        );
    }

    // Default policy denies even valid local files inside allowed_dir.
    assert!(!is_file_url_allowed(
        &inside_url,
        &SchemePolicy::browser_default()
    ));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn download_sanitization_blocks_ads_reserved_names_traversal_and_spoofing() {
    assert_eq!(sanitize_download_filename("../../evil.exe"), "evil.exe");
    assert_eq!(
        sanitize_download_filename(r"C:\Temp\..\..\evil.bat"),
        "evil.bat"
    );
    assert_eq!(sanitize_download_filename(".."), "download");
    assert_eq!(sanitize_download_filename("a/b/.."), "download");

    // NTFS Alternate Data Streams (`:`) must never survive intact.
    let ads = sanitize_download_filename("report.pdf:Zone.Identifier");
    assert!(!ads.contains(':'), "colon leaked in {ads}");
    let data_ads = sanitize_download_filename("report.pdf::$DATA");
    assert!(!data_ads.contains(':'), "colon leaked in {data_ads}");

    // Windows reserved device names including CONIN$ / CONOUT$.
    for name in [
        "CON",
        "PRN",
        "AUX",
        "NUL",
        "CONIN$",
        "CONOUT$",
        "COM1",
        "COM9",
        "LPT1",
        "LPT9",
        "con.txt",
        "nul.exe",
        "CONIN$.log",
        "conout$.pdf.",
    ] {
        let safe = sanitize_download_filename(name);
        assert!(
            safe.starts_with('_'),
            "reserved name {name:?} not prefixed: {safe:?}"
        );
    }

    // Zero-width & bidi extension spoofing must be stripped before classification.
    assert_eq!(sanitize_download_filename("evil.ex\u{200B}e"), "evil.exe");
    assert_eq!(
        sanitize_download_filename("doc\u{FEFF}.ps\u{200D}1"),
        "doc.ps1"
    );
    assert_eq!(
        sanitize_download_filename("invoice\u{202E}fdp.exe"),
        "invoicefdp.exe"
    );

    for ext in [
        "exe", "msi", "msp", "msc", "com", "pif", "cpl", "reg", "bat", "cmd", "ps1", "psm1",
        "psd1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "scr", "scf", "lnk", "jar", "dll",
    ] {
        assert!(
            is_dangerous_download_extension(&format!("drop.{ext}")),
            "expected dangerous: .{ext}"
        );
        assert!(
            is_dangerous_download_extension(&format!("drop.{ext}.   ")),
            "expected dangerous with trailing dot/space: .{ext}"
        );
    }
    assert!(is_dangerous_download_extension("evil.ex\u{200B}e"));
    assert!(is_dangerous_download_extension("photo\u{202E}gnp.com"));
    assert!(!is_dangerous_download_extension("report.pdf"));
    assert!(!is_dangerous_download_extension("notes.txt"));
}

#[test]
fn tab_crash_recovery_and_bounded_tracking_invariants() {
    let mut reg = TabRegistry::new();
    let tab_a = reg.create_tab("https://example.com/", true);
    let tab_b = reg.create_tab("https://example.org/", false);

    // Crashing tab_a isolates failure from sibling tab_b.
    assert!(reg.set_tab_crashed(tab_a, "simulated renderer exit"));
    let a = reg.get(tab_a).expect("tab_a exists");
    let b = reg.get(tab_b).expect("tab_b exists");
    assert_eq!(a.frame_state, FrameLifecycleState::Crashed);
    assert_eq!(a.crash_count, 1);
    assert!(matches!(a.nav.load_status, TabLoadStatus::Failed(_)));
    assert_eq!(b.frame_state, FrameLifecycleState::Idle);
    assert_eq!(b.crash_count, 0);

    // Recovery resets crashed tab cleanly and bumps navigation generation.
    let gen_before = a.navigation_generation;
    let recovered_url = reg.prepare_crash_recovery(tab_a);
    assert_eq!(recovered_url.as_deref(), Some("https://example.com/"));
    let a_after = reg.get(tab_a).expect("tab_a after recovery");
    assert_eq!(a_after.frame_state, FrameLifecycleState::Idle);
    assert_eq!(a_after.nav.load_status, TabLoadStatus::Idle);
    assert!(a_after.navigation_generation > gen_before);

    // Closed tab rejects stale crash/url events and cannot be recovered.
    let (closed, _) = reg.close_tab(tab_a);
    assert!(closed);
    assert!(!reg.set_tab_crashed(tab_a, "stale crash"));
    assert!(reg.prepare_crash_recovery(tab_a).is_none());
    assert!(!reg.apply_event(&ServoTabEvent::UrlChanged {
        tab_id: tab_a,
        url: String::from("https://stale.example/"),
    }));

    // Closed-tab stack remains strictly bounded at MAX_CLOSED_TABS.
    for i in 0..(MAX_CLOSED_TABS + 20) {
        let id = reg.create_tab(&format!("https://example.com/{i}"), true);
        let _ = reg.close_tab(id);
    }
    assert!(reg.closed_tab_count() <= MAX_CLOSED_TABS);
}

#[cfg(all(windows, feature = "servo-engine"))]
mod win_phase16_security {
    use std::io::Cursor;
    use std::path::PathBuf;
    use std::time::Duration;

    use helix_media::limits::{MAX_CHUNK_BYTES, MAX_CONTROL_MSG_BYTES, MAX_FRAME_MSG_BYTES};
    use helix_media::pipe::{
        connect_dual_pipe_verified, is_valid_sddl_sid, unique_local_pipe_name, DualPipeServer,
    };
    use helix_media::protocol::{
        constant_time_eq_token, decode_command, decode_event, decode_token_hex, encode_command,
        read_frame, write_frame, MediaCommand, AUTH_TOKEN_LEN, PROTOCOL_VERSION,
    };
    use helix_media::{query_current_logon_sid_string, MediaBroker, MediaLimits};

    fn exe_path() -> PathBuf {
        PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
    }

    #[test]
    fn rejects_invalid_sddl_sids_and_unauthorized_pipe_clients() {
        let logon_sid = query_current_logon_sid_string().expect("LogonSid");
        assert!(logon_sid.starts_with("S-1-5-5-"));
        assert!(is_valid_sddl_sid(&logon_sid));

        for bad_sid in [
            "",
            "OW",
            "WD",
            "BA",
            "SY",
            "LW",
            "S-1-15-2-1)(A;;GA;;;WD",
            "S-1-5-5-0-1;O:BAD",
            "S-2-1-0",
            &"S-1-5-".repeat(40),
        ] {
            assert!(
                !is_valid_sddl_sid(bad_sid),
                "expected SDDL SID rejection for {bad_sid:?}"
            );
            let pipe_name = unique_local_pipe_name("p16-bad-sid");
            assert!(
                DualPipeServer::create(&pipe_name, Some(bad_sid)).is_err(),
                "DualPipeServer must reject SID {bad_sid:?}"
            );
        }

        // Reject mismatched server PID (pipe-squatting defense).
        let my_pid = std::process::id();
        let pipe_name = unique_local_pipe_name("p16-pid-mismatch");
        let server = DualPipeServer::create(&pipe_name, None).expect("create pipe");
        let srv_handle = std::thread::spawn(move || server.accept());
        let bad_pid = my_pid.wrapping_add(1).max(1);
        assert!(
            connect_dual_pipe_verified(&pipe_name, Duration::from_secs(3), Some(bad_pid)).is_err(),
            "expected server PID mismatch rejection"
        );
        let _ = srv_handle.join();
    }

    #[test]
    fn rejects_malformed_and_oversized_ipc_frames_and_payloads() {
        let limits = MediaLimits::default();

        // Zero-length and oversized frame headers rejected BEFORE allocation.
        let mut zero_hdr = Cursor::new(0_u32.to_le_bytes());
        assert!(read_frame(&mut zero_hdr, MAX_CONTROL_MSG_BYTES).is_err());

        let mut huge_hdr = Cursor::new(((MAX_FRAME_MSG_BYTES + 1) as u32).to_le_bytes());
        assert!(read_frame(&mut huge_hdr, MAX_FRAME_MSG_BYTES).is_err());

        let mut sink = Vec::new();
        assert!(write_frame(&mut sink, &[], MAX_CONTROL_MSG_BYTES).is_err());
        assert!(write_frame(
            &mut sink,
            &vec![0_u8; MAX_CONTROL_MSG_BYTES + 1],
            MAX_CONTROL_MSG_BYTES
        )
        .is_err());

        // Oversized PushData chunk rejected.
        assert!(encode_command(&MediaCommand::PushData {
            player_id: 1,
            data: vec![0_u8; MAX_CHUNK_BYTES + 1],
        })
        .is_err());

        // Negative seek, NaN seek, Inf volume, player_id == 0, unknown tags, trailing bytes.
        let mut neg_seek = vec![0x16];
        neg_seek.extend_from_slice(&1_u64.to_le_bytes());
        neg_seek.extend_from_slice(&(-1.0_f64).to_le_bytes());
        assert!(decode_command(&neg_seek).is_err());

        let mut nan_seek = vec![0x16];
        nan_seek.extend_from_slice(&1_u64.to_le_bytes());
        nan_seek.extend_from_slice(&f64::NAN.to_le_bytes());
        assert!(decode_command(&nan_seek).is_err());

        let mut inf_vol = vec![0x18];
        inf_vol.extend_from_slice(&1_u64.to_le_bytes());
        inf_vol.extend_from_slice(&f64::INFINITY.to_le_bytes());
        assert!(decode_command(&inf_vol).is_err());

        // Valid AuthHello with extra trailing byte must fail `cur.finish()`.
        let mut hello_trailing = encode_command(&MediaCommand::AuthHello {
            version: PROTOCOL_VERSION,
            token: [0x11; AUTH_TOKEN_LEN],
        })
        .expect("encode AuthHello");
        hello_trailing.push(0x00);
        assert!(decode_command(&hello_trailing).is_err());

        // VideoFrame event exceeding 16 MiB / 4K bounds rejected.
        let mut big_frame = vec![0x22];
        big_frame.extend_from_slice(&1_u64.to_le_bytes());
        big_frame.extend_from_slice(&4096_u32.to_le_bytes());
        big_frame.extend_from_slice(&2160_u32.to_le_bytes());
        big_frame.extend_from_slice(&0_u64.to_le_bytes());
        assert!(decode_event(&big_frame, &limits).is_err());

        // Token hex length & constant-time equality checks.
        assert!(decode_token_hex("deadbeef").is_err());
        let tok_a = [0xAA_u8; AUTH_TOKEN_LEN];
        let mut tok_b = tok_a;
        tok_b[AUTH_TOKEN_LEN - 1] ^= 0x01;
        assert!(constant_time_eq_token(&tok_a, &tok_a));
        assert!(!constant_time_eq_token(&tok_a, &tok_b));
    }

    #[test]
    fn media_utility_sandbox_enforces_low_il_job_and_isolation_probes() {
        let broker = MediaBroker::new(exe_path());
        let _caps = broker.query_capabilities().expect("spawn media utility");

        let insp = broker
            .utility_inspection()
            .expect("kernel sandbox inspection");
        assert_eq!(insp.integrity_level_rid, 0x1000, "expected Low IL");
        assert!(insp.is_restricted_token, "expected Restricted Token");
        assert!(insp.in_job_object, "expected Job Object containment");
        assert!(
            insp.enabled_privilege_count <= 1,
            "unexpected privileges: {:?}",
            insp.enabled_privilege_names
        );

        let report = broker
            .run_self_security_check()
            .expect("SelfSecurityCheck probe");
        assert!(
            report.win_temp_write_blocked,
            "expected win_temp_write_blocked=true: {}",
            report.format_summary()
        );
        assert!(
            report.user_profile_write_blocked,
            "expected user_profile_write_blocked=true: {}",
            report.format_summary()
        );
        assert!(
            report.user_profile_read_blocked,
            "expected user_profile_read_blocked=true: {}",
            report.format_summary()
        );
        assert!(
            report.parent_open_all_access_blocked,
            "expected parent_open_all_access_blocked=true: {}",
            report.format_summary()
        );
        assert!(
            report.child_spawn_blocked,
            "expected child_spawn_blocked=true: {}",
            report.format_summary()
        );
        assert!(report.all_isolation_probes_blocked());

        // Forced crash recovery: terminate utility and verify broker respawns cleanly.
        let pid_before = broker
            .terminate_utility_for_test()
            .expect("live utility PID");
        std::thread::sleep(Duration::from_millis(300));
        broker.ensure_started().expect("respawn after forced crash");
        let pid_after = broker.stats().utility_pid.expect("respawned utility PID");
        assert_ne!(pid_before, pid_after, "expected new PID after respawn");

        broker.shutdown();
        assert!(!broker.stats().running);
    }

    #[test]
    fn appcontainer_profile_and_host_token_invariants() {
        use helix_sandbox::{
            inspect_process_sandbox, AppContainerProfile, AppContainerProfileConfig,
            DEFAULT_RENDERER_PROFILE_NAME,
        };

        // Host process must never run inside a renderer AppContainer.
        let host = inspect_process_sandbox(std::process::id()).expect("inspect host token");
        assert!(!host.is_app_container, "host must not be in AppContainer");
        assert!(
            host.integrity_level_rid >= 0x2000,
            "host expected >= Medium IL, got 0x{:x}",
            host.integrity_level_rid
        );

        // Renderer AppContainer profile config must declare zero capabilities (`Caps=0`).
        let cfg = AppContainerProfileConfig::helix_renderer();
        assert_eq!(cfg.profile_name, DEFAULT_RENDERER_PROFILE_NAME);
        assert!(
            cfg.capabilities.is_empty(),
            "renderer AppContainer must have zero capabilities"
        );

        let profile = AppContainerProfile::ensure(cfg).expect("ensure AppContainer profile");
        let sid = &profile.identity().sid_string;
        assert!(
            sid.starts_with("S-1-15-2-"),
            "expected AppContainer package SID, got {sid}"
        );
        assert_ne!(
            sid, "S-1-15-2-1",
            "must never use wildcard ALL APPLICATION PACKAGES SID"
        );
    }
}
