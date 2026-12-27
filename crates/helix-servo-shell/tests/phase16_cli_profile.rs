//! Phase 16 integration tests for CLI flags, profile isolation, private zero-write mode,
//! session restore, subprocess exit codes, and browser UX workflows.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use helix_servo_shell::chrome::{
    resolve_omnibox_with_search_base, ActiveOverlay, BrowserChromeState, ChromeAction, KeyCode,
    Modifiers, BOOKMARKS_BAR_HEIGHT, DEFAULT_CHROME_HEIGHT, FIND_BAR_HEIGHT, NEW_TAB_URL,
};
use helix_servo_shell::input::{match_browser_shortcut, BrowserShortcut};
use helix_servo_shell::tabs::{TabRegistry, MAX_DESTROYED_TAB_TOMBSTONES};
use helix_servo_shell::types::{
    format_help_text, format_version_text, parse_cli_args, CliAction, RenderingMode,
    ServoShellConfig, ServoTab, ServoTabId,
};
use helix_servo_shell::user_data::{
    default_profile_dir, resolve_profile_dir, resolve_startup_tabs, DownloadState, SearchEngine,
    SessionSnapshot, UserProfileStore,
};

fn unique_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("helix_p16_{label}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|v| (*v).to_owned()).collect()
}

#[test]
fn cli_help_and_version_text_cover_phase16_flags() {
    for flag in ["--help", "-h"] {
        let action = parse_cli_args(&s(&[flag])).expect("help should parse");
        assert!(matches!(action, CliAction::Help));
    }
    for flag in ["--version", "-V"] {
        let action = parse_cli_args(&s(&[flag])).expect("version should parse");
        assert!(matches!(action, CliAction::Version));
    }

    let help = format_help_text();
    for expected in [
        "--user-data-dir",
        "--private",
        "--new-window",
        "--new-tab",
        "--screenshot",
        "--version",
        "--help",
        "--tab",
        "--headless",
        "--cpu-render",
        "--multiprocess",
        "--width",
        "--height",
        "--auto-close-ms",
        "--timeout-ms",
        "--metrics-json",
        "--allow-file-root",
        "--lifecycle-test",
        "--trace-resources",
        "--probe-js",
        "--probe-media",
        "--no-sandbox-dev-only",
    ] {
        assert!(
            help.contains(expected),
            "help text missing {expected}: {help}"
        );
    }

    let ver = format_version_text();
    assert!(ver.contains("helix-servo"));
    assert!(ver.contains("servo-engine="));
}

#[test]
fn cli_parses_user_data_dir_and_rejects_missing_or_empty() {
    let Ok(CliAction::Run(cfg)) = parse_cli_args(&s(&["--user-data-dir", "C:/profiles/a"])) else {
        panic!("expected CliAction::Run");
    };
    assert_eq!(cfg.user_data_dir, Some(PathBuf::from("C:/profiles/a")));
    assert_eq!(cfg.initial_urls, Vec::<String>::new());

    let Ok(CliAction::Run(cfg_eq)) = parse_cli_args(&s(&["--user-data-dir=C:/profiles/b"])) else {
        panic!("expected CliAction::Run");
    };
    assert_eq!(cfg_eq.user_data_dir, Some(PathBuf::from("C:/profiles/b")));

    assert!(parse_cli_args(&s(&["--user-data-dir"])).is_err());
    assert!(parse_cli_args(&s(&["--user-data-dir", "   "])).is_err());
    assert!(parse_cli_args(&s(&["--user-data-dir="])).is_err());
}

#[test]
fn cli_parses_new_window_and_new_tab_variants() {
    let Ok(CliAction::Run(cfg)) = parse_cli_args(&s(&[
        "--new-window",
        "--new-tab",
        "--headless",
        "--new-tab",
        "https://example.com/",
        "--new-tab",
        "-M",
    ])) else {
        panic!("expected CliAction::Run");
    };
    assert!(cfg.new_window);
    assert!(cfg.headless);
    assert!(cfg.enable_multiprocess);
    assert_eq!(cfg.rendering_mode, RenderingMode::CpuSoftware);
    assert_eq!(
        cfg.initial_urls,
        vec![
            String::from(NEW_TAB_URL),
            String::from("https://example.com/"),
            String::from(NEW_TAB_URL),
        ]
    );

    let Ok(CliAction::Run(trailing)) = parse_cli_args(&s(&["--new-tab"])) else {
        panic!("expected CliAction::Run");
    };
    assert_eq!(trailing.initial_urls, vec![String::from(NEW_TAB_URL)]);
}

#[test]
fn cli_preserves_existing_flags_and_rejects_invalid_inputs() {
    let Ok(CliAction::Run(cfg)) = parse_cli_args(&s(&[
        "--tab",
        "https://a.example/",
        "--headless",
        "--cpu-render",
        "-M",
        "--private",
        "-w",
        "1024",
        "--height",
        "768",
        "--auto-close-ms",
        "2500",
        "--timeout-ms",
        "15000",
        "--screenshot",
        "shot.png",
        "--metrics-json",
        "metrics.json",
        "--allow-file-root",
        "C:/safe",
        "--lifecycle-test",
        "--trace-resources",
        "--probe-js",
        "document.title",
        "--no-sandbox-dev-only",
        "https://b.example/",
    ])) else {
        panic!("expected CliAction::Run");
    };

    assert_eq!(
        cfg.initial_urls,
        vec![
            String::from("https://a.example/"),
            String::from("https://b.example/"),
        ]
    );
    assert!(cfg.headless);
    assert!(cfg.enable_multiprocess);
    assert!(cfg.private_browsing);
    assert_eq!(cfg.width, 1024);
    assert_eq!(cfg.height, 768);
    assert_eq!(cfg.auto_close_after_ms, Some(2500));
    assert_eq!(cfg.load_timeout_ms, 15_000);
    assert_eq!(cfg.screenshot_path, Some(PathBuf::from("shot.png")));
    assert_eq!(cfg.metrics_json_path, Some(PathBuf::from("metrics.json")));
    assert!(cfg.lifecycle_test);
    assert!(cfg.trace_resources);
    assert_eq!(cfg.probe_js.as_deref(), Some("document.title"));
    assert!(!cfg.enable_sandbox);
    assert!(cfg.allow_unsandboxed_dev_only);

    assert!(matches!(
        parse_cli_args(&s(&["--probe-media"])),
        Ok(CliAction::ProbeMedia)
    ));
    assert!(matches!(
        parse_cli_args(&s(&["--media-process", "pipe1", "deadbeef"])),
        Ok(CliAction::MediaProcess { .. })
    ));
    assert!(matches!(
        parse_cli_args(&s(&["--content-process", "tok123"])),
        Ok(CliAction::ContentProcess { .. })
    ));

    assert!(parse_cli_args(&s(&["--media-process", "pipe1"])).is_err());
    assert!(parse_cli_args(&s(&["--content-process"])).is_err());
    assert!(parse_cli_args(&s(&["--width", "0"])).is_err());
    assert!(parse_cli_args(&s(&["--height", "abc"])).is_err());
    assert!(parse_cli_args(&s(&["--auto-close-ms", "-1"])).is_err());
    assert!(parse_cli_args(&s(&["--timeout-ms"])).is_err());
    assert!(parse_cli_args(&s(&["--unknown-flag"])).is_err());
}

#[test]
fn default_and_resolve_profile_dir_contract() {
    let default_dir = default_profile_dir();
    assert_eq!(
        default_dir.file_name().and_then(|n| n.to_str()),
        Some("Default")
    );
    #[cfg(windows)]
    {
        let text = default_dir.to_string_lossy();
        assert!(
            text.contains("HelixBrowser"),
            "expected HelixBrowser in default profile dir: {text}"
        );
    }

    assert_eq!(resolve_profile_dir(None), default_dir);
    assert_eq!(
        resolve_profile_dir(Some(PathBuf::from("").as_path())),
        default_dir
    );
    let custom = PathBuf::from("C:/custom/helix-profile");
    assert_eq!(resolve_profile_dir(Some(custom.as_path())), custom);
}

#[test]
fn user_data_dir_profiles_are_strictly_isolated() {
    let dir_a = unique_temp_dir("iso_a");
    let dir_b = unique_temp_dir("iso_b");

    let mut prof_a = UserProfileStore::open(dir_a.clone(), false);
    prof_a.bookmarks.add("https://alpha.example/", "Alpha");
    prof_a
        .history
        .record_visit("https://alpha.example/docs", "Alpha Docs", false);
    let dl_a = prof_a.downloads.record_download(
        "https://alpha.example/a.txt",
        "a.txt",
        dir_a.join("a.txt"),
        Some(12),
        false,
    );
    prof_a
        .downloads
        .update_progress(dl_a, 12, Some(12), DownloadState::Completed);
    prof_a.settings.search_engine = SearchEngine::DuckDuckGo;
    prof_a.settings.set_zoom_pct(125);
    prof_a.session = SessionSnapshot {
        urls: vec![String::from("https://alpha.example/")],
        active_index: 0,
        ..SessionSnapshot::default()
    };
    assert!(prof_a.save_all().expect("save profile A"));

    let mut prof_b = UserProfileStore::open(dir_b.clone(), false);
    prof_b.bookmarks.add("https://beta.example/", "Beta");
    prof_b
        .history
        .record_visit("https://beta.example/news", "Beta News", false);
    prof_b.settings.search_engine = SearchEngine::Startpage;
    prof_b.settings.set_zoom_pct(150);
    prof_b.session = SessionSnapshot {
        urls: vec![String::from("https://beta.example/")],
        active_index: 0,
        ..SessionSnapshot::default()
    };
    assert!(prof_b.save_all().expect("save profile B"));

    let reloaded_a = UserProfileStore::open(dir_a.clone(), false);
    let reloaded_b = UserProfileStore::open(dir_b.clone(), false);

    assert!(reloaded_a.bookmarks.is_bookmarked("https://alpha.example/"));
    assert!(!reloaded_a.bookmarks.is_bookmarked("https://beta.example/"));
    assert_eq!(reloaded_a.history.len(), 1);
    assert_eq!(
        reloaded_a.history.list()[0].url,
        "https://alpha.example/docs"
    );
    assert_eq!(reloaded_a.downloads.len(), 1);
    assert_eq!(reloaded_a.settings.search_engine, SearchEngine::DuckDuckGo);
    assert_eq!(reloaded_a.settings.zoom_pct, 125);
    assert_eq!(
        reloaded_a.session.urls,
        vec![String::from("https://alpha.example/")]
    );

    assert!(reloaded_b.bookmarks.is_bookmarked("https://beta.example/"));
    assert!(!reloaded_b.bookmarks.is_bookmarked("https://alpha.example/"));
    assert_eq!(reloaded_b.history.len(), 1);
    assert_eq!(
        reloaded_b.history.list()[0].url,
        "https://beta.example/news"
    );
    assert!(reloaded_b.downloads.is_empty());
    assert_eq!(reloaded_b.settings.search_engine, SearchEngine::Startpage);
    assert_eq!(reloaded_b.settings.zoom_pct, 150);
    assert_eq!(
        reloaded_b.session.urls,
        vec![String::from("https://beta.example/")]
    );

    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
}

#[test]
fn private_mode_performs_zero_disk_writes_and_skips_dir_creation() {
    let dir = unique_temp_dir("private_zero_writes");
    let mut prof = UserProfileStore::open(dir.clone(), true);
    prof.bookmarks.add("https://private.example/", "Private");
    prof.history
        .record_visit("https://private.example/", "Private", prof.private_mode);
    let _ = prof.downloads.record_download(
        "https://private.example/secret.bin",
        "secret.bin",
        dir.join("secret.bin"),
        None,
        true,
    );
    prof.settings.set_zoom_pct(175);
    prof.session = SessionSnapshot {
        urls: vec![String::from("https://private.example/")],
        active_index: 0,
        ..SessionSnapshot::default()
    };

    assert!(prof.history.is_empty());
    assert!(!prof.save_all().expect("save_all"));
    assert!(!prof.save_bookmarks().expect("save_bookmarks"));
    assert!(!prof.save_history().expect("save_history"));
    assert!(!prof.save_downloads().expect("save_downloads"));
    assert!(!prof.save_settings().expect("save_settings"));
    assert!(!prof.save_session().expect("save_session"));
    assert!(
        !dir.exists(),
        "private mode must not create profile directory"
    );
}

#[test]
fn session_restore_and_new_window_or_new_tab_precedence() {
    let dir = unique_temp_dir("session_restore");
    let mut prof = UserProfileStore::open(dir.clone(), false);
    let t1 = ServoTab::new(ServoTabId(1), "https://one.example/");
    let t2 = ServoTab::new_private(ServoTabId(2), "https://ephemeral.example/");
    let t3 = ServoTab::new(ServoTabId(3), "https://two.example/");
    prof.session = SessionSnapshot::from_tabs(&[t1, t2, t3], 2);
    assert!(prof.save_all().expect("save session"));

    let reloaded = UserProfileStore::open(dir.clone(), false);

    // 1. Default launch with no URLs restores non-private session and active tab index.
    let mut restore_cfg = ServoShellConfig::default();
    restore_cfg.initial_urls.clear();
    let (urls, active) = resolve_startup_tabs(&restore_cfg, &reloaded);
    assert_eq!(
        urls,
        vec![
            String::from("https://one.example/"),
            String::from("https://two.example/"),
        ]
    );
    assert_eq!(active, 1);

    // 2. --new-window opens a clean new tab without restoring prior session.
    let mut new_win_cfg = restore_cfg.clone();
    new_win_cfg.new_window = true;
    assert_eq!(
        resolve_startup_tabs(&new_win_cfg, &reloaded),
        (vec![String::from(NEW_TAB_URL)], 0)
    );

    // 3. --private never restores prior session.
    let mut priv_cfg = restore_cfg.clone();
    priv_cfg.private_browsing = true;
    assert_eq!(
        resolve_startup_tabs(&priv_cfg, &reloaded),
        (vec![String::from(NEW_TAB_URL)], 0)
    );

    // 4. --new-tab [url] overrides session restore.
    let mut new_tab_cfg = restore_cfg.clone();
    new_tab_cfg.initial_urls = vec![String::from("https://three.example/")];
    assert_eq!(
        resolve_startup_tabs(&new_tab_cfg, &reloaded),
        (vec![String::from("https://three.example/")], 0)
    );

    // 5. restore_session = false starts clean.
    let mut disabled = reloaded;
    disabled.settings.restore_session = false;
    assert_eq!(
        resolve_startup_tabs(&restore_cfg, &disabled),
        (vec![String::from(NEW_TAB_URL)], 0)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn runtime_ux_tabs_zoom_find_bookmarks_downloads_and_omnibox() {
    let mut reg = TabRegistry::new();
    let a = reg.create_tab("https://a.example/", true);
    let b = reg.create_tab("https://b.example/", false);
    let b_dup = reg.duplicate_tab(b, false).expect("duplicate tab");
    assert_eq!(reg.tabs().len(), 3);
    assert_eq!(reg.active_tab_id(), Some(a));
    assert!(reg.reorder_tab(2, 0));
    assert_eq!(reg.tabs()[0].id, b_dup);
    assert_eq!(reg.active_tab_id(), Some(a));

    let mut chrome = BrowserChromeState::default();
    reg.sync_chrome(&mut chrome);
    chrome.toggle_bookmarks_bar();
    assert_eq!(chrome.height, DEFAULT_CHROME_HEIGHT + BOOKMARKS_BAR_HEIGHT);
    chrome.open_find_bar();
    assert_eq!(chrome.overlay, ActiveOverlay::FindInPage);
    assert_eq!(
        chrome.height,
        DEFAULT_CHROME_HEIGHT + BOOKMARKS_BAR_HEIGHT + FIND_BAR_HEIGHT
    );
    let act = chrome.handle_find_key(
        &KeyCode::Character(String::from("q")),
        Some("q"),
        Modifiers::default(),
    );
    assert_eq!(act, Some(ChromeAction::FindQueryChanged(String::from("q"))));
    assert_eq!(
        chrome.handle_find_key(&KeyCode::Escape, None, Modifiers::default()),
        Some(ChromeAction::CloseFindBar)
    );

    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    assert_eq!(
        match_browser_shortcut(&KeyCode::Character(String::from("f")), ctrl),
        Some(BrowserShortcut::FindInPage)
    );
    assert_eq!(
        resolve_omnibox_with_search_base("helix engine", SearchEngine::Bing.url_prefix()),
        "https://www.bing.com/search?q=helix+engine"
    );

    let mut prof = UserProfileStore::open(unique_temp_dir("ux_mem"), true);
    assert_eq!(prof.settings.zoom_in(), 110);
    assert_eq!(prof.settings.zoom_out(), 100);
    assert_eq!(prof.settings.set_zoom_pct(999), 300);
    assert_eq!(prof.settings.reset_zoom(), 100);
    assert!(prof.bookmarks.toggle("https://a.example/", "A"));
    assert!(prof.bookmarks.is_bookmarked("https://a.example/"));
    let did = prof.downloads.record_download(
        "https://a.example/file.zip",
        "file.zip",
        PathBuf::from("file.zip"),
        Some(100),
        false,
    );
    assert!(prof.downloads.cancel(did));
}

#[test]
fn tab_registry_bounds_destroyed_tombstones() {
    let mut reg = TabRegistry::new();
    let total = MAX_DESTROYED_TAB_TOMBSTONES + 10;
    let mut closed = Vec::with_capacity(total);
    for i in 0..total {
        let id = reg.create_tab(&format!("https://churn.example/{i}"), true);
        let (ok, _) = reg.close_tab(id);
        assert!(ok);
        closed.push(id);
    }
    for &old in &closed[..10] {
        assert!(!reg.is_destroyed(old), "oldest tombstone should be evicted");
    }
    for &recent in &closed[10..] {
        assert!(reg.is_destroyed(recent), "recent tombstone must stay");
    }
    assert_eq!(reg.total_closed(), total as u64);
}

#[test]
fn subprocess_cli_help_version_invalid_and_no_bottles_leak() {
    let exe = env!("CARGO_BIN_EXE_helix-servo");
    let cwd = unique_temp_dir("subproc_cwd");
    fs::create_dir_all(&cwd).expect("create temp cwd");

    for flag in ["--help", "-h"] {
        let out = Command::new(exe)
            .arg(flag)
            .current_dir(&cwd)
            .output()
            .expect("spawn helix-servo --help");
        assert!(out.status.success(), "{flag} exit={:?}", out.status);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("--user-data-dir"));
        assert!(stdout.contains("--new-window"));
        assert!(stdout.contains("--new-tab"));
        assert!(stdout.contains("--private"));
        assert!(stdout.contains("--screenshot"));
    }

    for flag in ["--version", "-V"] {
        let out = Command::new(exe)
            .arg(flag)
            .current_dir(&cwd)
            .output()
            .expect("spawn helix-servo --version");
        assert!(out.status.success(), "{flag} exit={:?}", out.status);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("helix-servo"));
        assert!(stdout.contains("servo-engine="));
    }

    let bad = Command::new(exe)
        .arg("--definitely-unknown-flag")
        .current_dir(&cwd)
        .output()
        .expect("spawn helix-servo invalid flag");
    assert_eq!(bad.status.code(), Some(2));
    assert!(
        !cwd.join("bottles").exists(),
        "CLI flags must never create bottles/ in CWD"
    );

    #[cfg(feature = "servo-engine")]
    {
        let shot = cwd.join("private_newtab.png");
        let prof_dir = cwd.join("must_not_exist_profile");
        let out = Command::new(exe)
            .args([
                "--headless",
                "--private",
                "--user-data-dir",
                &prof_dir.to_string_lossy(),
                "--width",
                "640",
                "--height",
                "480",
                "--new-tab",
                "--screenshot",
                &shot.to_string_lossy(),
            ])
            .current_dir(&cwd)
            .output()
            .expect("spawn headless private screenshot");
        assert!(
            out.status.success(),
            "headless private screenshot failed: status={:?} stderr={}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(shot.exists(), "screenshot PNG must be written");
        let bytes = fs::read(&shot).expect("read screenshot PNG");
        assert!(
            bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "invalid PNG header"
        );
        assert!(
            !prof_dir.exists(),
            "--private must not create profile directory"
        );
        assert!(
            !cwd.join("bottles").exists(),
            "--private must not create bottles/ in CWD"
        );
    }

    let _ = fs::remove_dir_all(&cwd);
}
