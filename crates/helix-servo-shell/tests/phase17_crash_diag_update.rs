//! Phase 17 integration tests for crash recovery, internal `helix://about` & `helix://diagnostics`
//! pages, zero-secret diagnostic bundle export, opt-in read-only update checker, and `--new-window`.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use helix_servo_shell::chrome::{
    BrowserChromeState, ChromeAction, ChromeHitTarget, DEFAULT_CHROME_HEIGHT,
    rasterize_chrome_rgba,
};
use helix_servo_shell::crash_recovery::{
    CRASH_BANNER_DISMISS_VI, CRASH_BANNER_MESSAGE_VI, CRASH_BANNER_RESTORE_VI,
    CrashRecoveryBanner, ExitHealthState, SESSION_HEALTH_FILE, SessionHealthMarker,
    TAB_CRASH_RELOAD_VI, TabCrashState,
};
use helix_servo_shell::diagnostics_page::{
    ABOUT_URL, DIAGNOSTICS_URL, DiagnosticsSnapshot, InternalPageKind, ProcessMemEntry,
    REDACTED_TOKEN, is_internal_helix_url, sanitize_diagnostic_bundle,
    sanitize_url_for_diagnostics, strip_sensitive_kv_lines,
};
use helix_servo_shell::types::{CliAction, ServoTab, ServoTabId, parse_cli_args};
use helix_servo_shell::update_check::{
    MAX_MANIFEST_BYTES, UpdateCheckResult, is_newer_version, is_valid_sha256_hex,
    parse_and_validate_manifest, parse_semver, validate_https_url,
};
use helix_servo_shell::user_data::{BrowserSettings, SessionSnapshot};

fn unique_temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("helix_p17_{tag}_{}_{nanos}", std::process::id()))
}

#[test]
fn dirty_exit_marker_roundtrip_and_private_guest_zero_writes() {
    let dir = unique_temp_dir("health");
    let priv_dir = unique_temp_dir("health_priv");
    let guest_dir = unique_temp_dir("health_guest");

    // Private and guest modes must perform ZERO writes (directories must not even be created).
    assert_eq!(
        SessionHealthMarker::check_and_mark_running(&priv_dir, 1001, true, false).unwrap(),
        None
    );
    assert!(!priv_dir.join(SESSION_HEALTH_FILE).exists());
    assert!(!priv_dir.exists());

    assert_eq!(
        SessionHealthMarker::check_and_mark_running(&guest_dir, 1002, false, true).unwrap(),
        None
    );
    assert!(!guest_dir.join(SESSION_HEALTH_FILE).exists());
    assert!(!guest_dir.exists());

    assert!(!SessionHealthMarker::mark_clean(&priv_dir, 1001, true, false).unwrap());
    assert!(!SessionHealthMarker::mark_clean(&guest_dir, 1002, false, true).unwrap());

    // First normal launch writes state=running and reports no previous dirty exit.
    let first = SessionHealthMarker::check_and_mark_running(&dir, 4242, false, false).unwrap();
    assert!(first.is_none());
    let loaded = SessionHealthMarker::load_from_dir(&dir).expect("marker written");
    assert_eq!(loaded.state, ExitHealthState::Running);
    assert_eq!(loaded.pid, 4242);
    assert!(loaded.is_dirty_exit());

    // Simulate next launch after crash (still state=running) -> reports dirty exit!
    let dirty = SessionHealthMarker::check_and_mark_running(&dir, 4243, false, false).unwrap();
    assert!(dirty.is_some());
    assert_eq!(dirty.unwrap().pid, 4242);

    // Clean shutdown writes state=clean -> following launch is clean.
    assert!(SessionHealthMarker::mark_clean(&dir, 4243, false, false).unwrap());
    let after_clean =
        SessionHealthMarker::check_and_mark_running(&dir, 4244, false, false).unwrap();
    assert!(after_clean.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn crash_recovery_banner_visibility_and_vietnamese_labels() {
    let snap = SessionSnapshot {
        urls: vec![
            String::from("https://example.com/"),
            String::from("https://rust-lang.org/"),
        ],
        pinned: vec![false, false],
        group_ids: vec![None, None],
        active_index: 1,
    };

    let mut banner = CrashRecoveryBanner::from_startup(true, false, false, &snap);
    assert!(banner.visible);
    assert_eq!(banner.tab_count, 2);
    assert_eq!(
        banner.message_vi(),
        "Helix vừa đóng đột ngột — Khôi phục các tab trước đó?"
    );
    assert_eq!(CRASH_BANNER_MESSAGE_VI, banner.message_vi());
    assert_eq!(CRASH_BANNER_RESTORE_VI, "Khôi phục");
    assert_eq!(CRASH_BANNER_DISMISS_VI, "Bỏ qua");

    let restored = banner.take_urls_to_restore();
    assert!(!banner.visible);
    assert_eq!(banner.tab_count, 0);
    assert_eq!(restored.len(), 2);

    // Hidden in clean exit, private mode, guest mode, or empty snapshot.
    assert!(!CrashRecoveryBanner::from_startup(false, false, false, &snap).visible);
    assert!(!CrashRecoveryBanner::from_startup(true, true, false, &snap).visible);
    assert!(!CrashRecoveryBanner::from_startup(true, false, true, &snap).visible);
    assert!(
        !CrashRecoveryBanner::from_startup(true, false, false, &SessionSnapshot::default()).visible
    );

    let mut b2 = CrashRecoveryBanner::from_startup(true, false, false, &snap);
    b2.dismiss();
    assert!(!b2.visible);
}

#[test]
fn tab_crash_state_sanitizes_control_chars_and_labels() {
    let tc = TabCrashState::new(7, "boom\nwith\tcontrol\0chars");
    assert_eq!(tc.tab_id, 7);
    assert!(!tc.reason.contains('\n'));
    assert!(!tc.reason.contains('\0'));
    assert_eq!(tc.reload_label_vi(), "Tải lại tab");
    assert_eq!(TAB_CRASH_RELOAD_VI, "Tải lại tab");
}

#[test]
fn internal_helix_urls_are_classified_and_marked_internal() {
    assert!(is_internal_helix_url("helix://newtab"));
    assert!(is_internal_helix_url(ABOUT_URL));
    assert!(is_internal_helix_url("HELIX://ABOUT"));
    assert!(is_internal_helix_url(DIAGNOSTICS_URL));
    assert!(is_internal_helix_url("HELIX://DIAGNOSTICS"));
    assert!(!is_internal_helix_url("https://example.com/"));
    assert!(!is_internal_helix_url("javascript:alert(1)"));
    assert!(!is_internal_helix_url("helix://evil"));

    assert_eq!(
        InternalPageKind::from_url(ABOUT_URL),
        Some(InternalPageKind::About)
    );
    assert_eq!(
        InternalPageKind::from_url(DIAGNOSTICS_URL),
        Some(InternalPageKind::Diagnostics)
    );

    let about_tab = ServoTab::new(ServoTabId(1), ABOUT_URL);
    assert!(about_tab.nav.is_internal_page);
    let diag_tab = ServoTab::new(ServoTabId(2), DIAGNOSTICS_URL);
    assert!(diag_tab.nav.is_internal_page);
}

#[test]
fn sanitize_url_and_kv_lines_strip_all_secrets() {
    assert_eq!(
        sanitize_url_for_diagnostics(
            "https://alice:hunter2@example.com:8443/private/path?token=SECRET123#frag"
        ),
        "https://example.com"
    );
    assert_eq!(
        sanitize_url_for_diagnostics("http://sub.test.local/login?password=pw"),
        "http://sub.test.local"
    );
    assert_eq!(
        sanitize_url_for_diagnostics("helix://about"),
        "helix://about"
    );
    assert_eq!(
        sanitize_url_for_diagnostics("file:///C:/Users/alice/secret.txt"),
        REDACTED_TOKEN
    );
    assert_eq!(
        sanitize_url_for_diagnostics("data:text/html,<script>1</script>"),
        REDACTED_TOKEN
    );
    assert_eq!(
        sanitize_url_for_diagnostics("not-a-valid-url"),
        REDACTED_TOKEN
    );

    let raw_notes = "\
normal diagnostic line
Cookie: sid=COOKIE_VAL_999
Set-Cookie: session=SET_COOKIE_888
Authorization: Bearer BEARER_TOKEN_777
user password=MY_PASS_666 here
api token=MY_TOKEN_555
client secret=MY_SECRET_444
visited https://alice:pass@example.com/inbox?msg=SECRET_QUERY
";
    let scrubbed = strip_sensitive_kv_lines(raw_notes);
    for forbidden in [
        "COOKIE_VAL_999",
        "SET_COOKIE_888",
        "BEARER_TOKEN_777",
        "MY_PASS_666",
        "MY_TOKEN_555",
        "MY_SECRET_444",
        "alice:pass",
        "SECRET_QUERY",
        "/inbox",
    ] {
        assert!(
            !scrubbed.contains(forbidden),
            "secret leaked in scrubbed text: {forbidden}\n{scrubbed}"
        );
    }
    assert!(scrubbed.contains("normal diagnostic line"));
    assert!(scrubbed.contains("https://example.com"));
}

#[test]
fn sanitize_diagnostic_bundle_leaks_zero_secrets() {
    let snap = DiagnosticsSnapshot {
        helix_version: String::from("0.17.0-beta"),
        servo_version: String::from("0.9.0"),
        os_arch: String::from("windows x86_64"),
        render_backend: String::from("gpu-wgl-d3d11"),
        gpu_adapter: String::from("Intel UHD"),
        wmf_hw_decode_status: String::from("ready"),
        sandbox_summary: String::from("AppContainer Caps=0, Low IL, Job 512 MiB"),
        tab_count: 2,
        active_tab_url: Some(String::from(
            "https://u:p@bank.example.com/account/123?session=LEAK_URL_QUERY#top",
        )),
        open_tab_urls: vec![
            String::from("https://mail.example.org/read?id=LEAK_TAB_ID"),
            String::from("file:///C:/Users/me/Desktop/LEAK_LOCAL_FILE.pdf"),
        ],
        processes: vec![ProcessMemEntry {
            pid: 999,
            role: String::from("browser"),
            private_bytes: 120 * 1024 * 1024,
            working_set_bytes: 180 * 1024 * 1024,
        }],
        recent_logs: vec![
            String::from("frame ready ok"),
            String::from("Authorization: Bearer LEAK_LOG_BEARER"),
            String::from("request password=LEAK_LOG_PASS"),
        ],
        shields_session_blocked: 42,
        shields_active_rules: 15000,
        private_or_guest: false,
        cookie_header: Some(String::from("LEAK_COOKIE_HEADER")),
        authorization_header: Some(String::from("LEAK_AUTH_HEADER")),
        vault_entries_raw: vec![String::from("LEAK_VAULT_PASSWORD")],
        browsing_history_raw: vec![String::from("https://secret-history.example/LEAK_HISTORY")],
        session_token: Some(String::from("LEAK_SESSION_TOKEN")),
    };
    let json = sanitize_diagnostic_bundle(
        &snap,
        "extra note\nCookie: LEAK_NOTE_COOKIE\nsecret=LEAK_NOTE_SECRET\ntoken=LEAK_NOTE_TOKEN",
    );
    for secret in [
        "LEAK_URL_QUERY",
        "/account/123",
        "LEAK_TAB_ID",
        "LEAK_LOCAL_FILE",
        "LEAK_LOG_BEARER",
        "LEAK_LOG_PASS",
        "LEAK_COOKIE_HEADER",
        "LEAK_AUTH_HEADER",
        "LEAK_VAULT_PASSWORD",
        "LEAK_HISTORY",
        "LEAK_SESSION_TOKEN",
        "LEAK_NOTE_COOKIE",
        "LEAK_NOTE_SECRET",
        "LEAK_NOTE_TOKEN",
        "u:p@",
    ] {
        assert!(
            !json.contains(secret),
            "diagnostic bundle leaked secret '{secret}':\n{json}"
        );
    }
    assert!(json.contains("\"https://bank.example.com\""));
    assert!(json.contains("\"https://mail.example.org\""));
    assert!(json.contains("\"frame ready ok\""));
    assert!(json.contains(REDACTED_TOKEN));
}

#[test]
fn semver_sha256_https_and_manifest_validation() {
    assert!(parse_semver("0.17.0-beta").is_ok());
    assert!(parse_semver("01.2.3").is_err());
    assert!(parse_semver("1.2").is_err());
    assert!(is_newer_version("0.17.0-beta", "0.17.0-rc.1").unwrap());
    assert!(is_newer_version("0.17.0-beta", "0.17.0").unwrap());
    assert!(is_newer_version("0.17.0", "0.18.0-alpha").unwrap());
    assert!(!is_newer_version("0.17.0", "0.17.0-beta").unwrap());
    assert!(!is_newer_version("0.17.0", "0.17.0").unwrap());

    let valid_sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    assert!(is_valid_sha256_hex(valid_sha));
    assert!(!is_valid_sha256_hex("0123456789abcdef"));
    assert!(!is_valid_sha256_hex(
        "zzzz456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    ));

    assert!(validate_https_url("https://github.com/TrkQuang/Helix/releases").is_ok());
    assert!(validate_https_url("http://github.com/TrkQuang/Helix/releases").is_err());
    assert!(validate_https_url("file:///C:/setup.exe").is_err());
    assert!(validate_https_url("https://user:pass@github.com/releases").is_err());
    assert!(validate_https_url("https://github.com/releases\r\nEvil").is_err());

    let newer_json = format!(
        r#"{{"version":"0.18.0-beta","sha256":"{valid_sha}","release_url":"https://github.com/TrkQuang/Helix/releases/tag/v0.18.0-beta","min_os":"windows-10-x64","notes_vi":"Bản cập nhật bảo mật"}}"#
    );
    match parse_and_validate_manifest(newer_json.as_bytes(), "0.17.0-beta").unwrap() {
        UpdateCheckResult::UpdateAvailable(m) => {
            assert_eq!(m.version, "0.18.0-beta");
            assert_eq!(m.sha256, valid_sha);
            assert_eq!(m.notes_vi, "Bản cập nhật bảo mật");
        }
        other => panic!("expected UpdateAvailable, got {other:?}"),
    }

    let same_json = format!(
        r#"{{"version":"0.17.0-beta","sha256":"{valid_sha}","release_url":"https://github.com/TrkQuang/Helix/releases"}}"#
    );
    assert_eq!(
        parse_and_validate_manifest(same_json.as_bytes(), "0.17.0-beta").unwrap(),
        UpdateCheckResult::UpToDate
    );

    // Oversized manifest rejected.
    let huge = vec![b' '; MAX_MANIFEST_BYTES + 1];
    assert!(parse_and_validate_manifest(&huge, "0.17.0-beta").is_err());

    // HTTP release URL rejected.
    let http_json = format!(
        r#"{{"version":"0.18.0","sha256":"{valid_sha}","release_url":"http://example.com/r"}}"#
    );
    assert!(parse_and_validate_manifest(http_json.as_bytes(), "0.17.0-beta").is_err());

    // Bad SHA-256 rejected.
    let bad_sha =
        r#"{"version":"0.18.0","sha256":"bad","release_url":"https://example.com/r"}"#;
    assert!(parse_and_validate_manifest(bad_sha.as_bytes(), "0.17.0-beta").is_err());

    // Trailing garbage rejected.
    let trailing = format!("{same_json} trailing");
    assert!(parse_and_validate_manifest(trailing.as_bytes(), "0.17.0-beta").is_err());
}

#[test]
fn cli_new_window_and_settings_update_opt_in_default_false() {
    let args = vec![String::from("--new-window"), String::from("helix://about")];
    match parse_cli_args(&args).unwrap() {
        CliAction::Run(cfg) => {
            assert!(cfg.new_window);
            assert_eq!(cfg.initial_urls, vec![String::from("helix://about")]);
        }
        other => panic!("expected Run, got {other:?}"),
    }

    let mut s = BrowserSettings::default();
    assert!(!s.check_updates_opt_in);
    s.check_updates_opt_in = true;
    let ser = s.serialize();
    assert!(ser.contains("check_updates_opt_in=true"));
    let back = BrowserSettings::deserialize(&ser);
    assert!(back.check_updates_opt_in);
}

#[test]
fn chrome_hit_testing_and_rendering_for_phase17_surfaces() {
    let mut state = BrowserChromeState::new(DEFAULT_CHROME_HEIGHT);
    state.crash_banner = CrashRecoveryBanner {
        tab_count: 2,
        previous_urls: vec![String::from("https://example.com/")],
        visible: true,
    };
    let (restore_r, dismiss_r) = state.crash_banner_button_rects(1280.0);
    assert_eq!(
        state.hit_test(1280.0, 760.0, restore_r.x + 5.0, restore_r.y + 5.0),
        Some(ChromeHitTarget::CrashBannerRestore)
    );
    assert_eq!(
        state.handle_click(1280.0, 760.0, restore_r.x + 5.0, restore_r.y + 5.0),
        Some(ChromeAction::RestoreCrashedSession)
    );
    assert_eq!(
        state.hit_test(1280.0, 760.0, dismiss_r.x + 5.0, dismiss_r.y + 5.0),
        Some(ChromeHitTarget::CrashBannerDismiss)
    );

    // Tab-crash surface renders and exposes reload button.
    state.crash_banner.dismiss();
    state.active_tab_crashed = true;
    state.tab_crash = Some(TabCrashState::new(1, "renderer exited"));
    assert!(state.has_full_content_surface());
    let reload_r = state.tab_crash_reload_rect(1280.0, 760.0);
    assert_eq!(
        state.handle_click(1280.0, 760.0, reload_r.x + 10.0, reload_r.y + 10.0),
        Some(ChromeAction::ReloadCrashedTab)
    );
    let crash_rgba = rasterize_chrome_rgba(&state, 640, 480, 1.0);
    assert_eq!(crash_rgba.len(), 640 * 480 * 4);

    // helix://about surface.
    state.active_tab_crashed = false;
    state.tab_crash = None;
    state.internal_page = Some(InternalPageKind::About);
    assert!(state.has_full_content_surface());
    let (def_r, tog_r, chk_r, diag_r) = state.about_page_button_rects(1280.0);
    assert_eq!(
        state.handle_click(1280.0, 760.0, def_r.x + 5.0, def_r.y + 5.0),
        Some(ChromeAction::SetDefaultBrowser)
    );
    assert_eq!(
        state.handle_click(1280.0, 760.0, tog_r.x + 5.0, tog_r.y + 5.0),
        Some(ChromeAction::ToggleCheckUpdatesOptIn)
    );
    assert_eq!(
        state.handle_click(1280.0, 760.0, chk_r.x + 5.0, chk_r.y + 5.0),
        Some(ChromeAction::CheckUpdatesNow)
    );
    assert_eq!(
        state.handle_click(1280.0, 760.0, diag_r.x + 5.0, diag_r.y + 5.0),
        Some(ChromeAction::NavigateUrl(String::from(DIAGNOSTICS_URL)))
    );
    let about_rgba = rasterize_chrome_rgba(&state, 800, 600, 1.0);
    assert_eq!(about_rgba.len(), 800 * 600 * 4);

    // helix://diagnostics surface.
    state.internal_page = Some(InternalPageKind::Diagnostics);
    let exp_r = state.diagnostics_export_rect(1280.0, 760.0);
    assert_eq!(
        state.handle_click(1280.0, 760.0, exp_r.x + 5.0, exp_r.y + 5.0),
        Some(ChromeAction::ExportDiagnosticsBundle)
    );
    let diag_rgba = rasterize_chrome_rgba(&state, 800, 600, 1.0);
    assert_eq!(diag_rgba.len(), 800 * 600 * 4);
}

#[test]
fn single_instance_key_matches_default_and_isolates_profiles() {
    use helix_servo_shell::types::single_instance_key;
    let root = PathBuf::from(r"C:\Temp\HelixRoot");
    assert_eq!(
        single_instance_key(&root, None),
        single_instance_key(&root, Some("default"))
    );
    assert_eq!(
        single_instance_key(&root, None),
        single_instance_key(&root, Some("  "))
    );
    assert_ne!(
        single_instance_key(&root, None),
        single_instance_key(&root, Some("work"))
    );
}
