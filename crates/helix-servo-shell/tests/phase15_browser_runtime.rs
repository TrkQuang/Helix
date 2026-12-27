//! Phase 15 integration tests for browser runtime persistence, tab lifecycle,
//! Chrome UI controls, keyboard shortcuts, and omnibox search routing.
//!
//! Runs completely offline without launching Servo.

use std::fs;
use std::path::PathBuf;

use helix_servo_shell::chrome::{
    resolve_omnibox_or_search, resolve_omnibox_with_search_base, ActiveOverlay, BrowserChromeState,
    ChromeAction, ChromeHitTarget, KeyCode, Modifiers, BOOKMARKS_BAR_HEIGHT, DEFAULT_CHROME_HEIGHT,
    FIND_BAR_HEIGHT, NEW_TAB_URL,
};
use helix_servo_shell::input::{
    match_browser_shortcut, route_key_down, BrowserShortcut, FocusTarget, KeyRoute,
};
use helix_servo_shell::tabs::{TabRegistry, MAX_CLOSED_TABS};
use helix_servo_shell::types::{FrameLifecycleState, ServoTab, ServoTabId, TabLoadStatus};
use helix_servo_shell::user_data::{
    atomic_write_text, escape_field, unescape_field, BookmarksStore, BrowserSettings,
    DownloadState, DownloadsStore, HistoryStore, SearchEngine, SessionSnapshot, UserProfileStore,
    MAX_DOWNLOADS, MAX_HISTORY_ENTRIES, MAX_ZOOM_PCT, MIN_ZOOM_PCT,
};

fn unique_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("helix_p15_{label}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn tsv_escaping_round_trips_control_chars_and_unicode() {
    let raw = "Helix\tThẻ mới\nLine 2\r\nC:\\Users\\test\\file.txt";
    let escaped = escape_field(raw);
    assert!(!escaped.contains('\t'));
    assert!(!escaped.contains('\n'));
    assert!(!escaped.contains('\r'));
    assert_eq!(unescape_field(&escaped), raw);
}

#[test]
fn bookmarks_store_toggle_dedup_and_atomic_persistence() {
    let dir = unique_temp_dir("bookmarks");
    let path = dir.join("bookmarks.tsv");

    let mut store = BookmarksStore::new();
    assert!(store.add("https://example.com/", "Example\tSite"));
    assert!(!store.add("https://example.com/", "Duplicate"));
    assert_eq!(store.len(), 1);
    assert!(store.is_bookmarked("https://example.com/"));

    assert!(store.toggle("https://rust-lang.org/", "Rust"));
    assert_eq!(store.len(), 2);
    assert!(!store.toggle("https://rust-lang.org/", "Rust"));
    assert_eq!(store.len(), 1);

    let saved = store
        .save_to_file(&path, false)
        .expect("bookmarks save should succeed");
    assert!(saved);
    let loaded = BookmarksStore::load_from_file(&path).expect("bookmarks load should succeed");
    assert_eq!(loaded.list().len(), 1);
    assert_eq!(loaded.list()[0].url, "https://example.com/");
    assert_eq!(loaded.list()[0].title, "Example\tSite");

    // Verify no leftover .tmp files exist.
    let tmp_count = fs::read_dir(&dir)
        .expect("dir readable")
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .count();
    assert_eq!(tmp_count, 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn history_store_enforces_1000_bound_and_searches_newest_first() {
    let mut hist = HistoryStore::new();
    // Internal newtab URLs and private mode visits must be ignored.
    hist.record_visit(NEW_TAB_URL, "New Tab", false);
    hist.record_visit("https://secret.example/", "Secret", true);
    assert!(hist.is_empty());

    for i in 0..(MAX_HISTORY_ENTRIES + 50) {
        hist.record_visit(
            &format!("https://site.example/{i}"),
            &format!("Page {i}"),
            false,
        );
    }
    assert_eq!(hist.len(), MAX_HISTORY_ENTRIES);
    assert_eq!(hist.list()[0].url, "https://site.example/50");
    assert_eq!(
        hist.list()[MAX_HISTORY_ENTRIES - 1].url,
        format!("https://site.example/{}", MAX_HISTORY_ENTRIES + 49)
    );

    let hits = hist.search("PAGE 1049");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].url, "https://site.example/1049");

    let latest = hist.search("");
    assert_eq!(latest.len(), MAX_HISTORY_ENTRIES);
    assert_eq!(latest[0].url, "https://site.example/1049");

    let roundtrip = HistoryStore::deserialize(&hist.serialize());
    assert_eq!(roundtrip.len(), MAX_HISTORY_ENTRIES);

    hist.clear();
    assert!(hist.is_empty());
}

#[test]
fn downloads_store_tracks_lifecycle_warning_and_bounds() {
    let mut dl = DownloadsStore::new();
    let id = dl.record_download(
        "https://example.com/setup.exe",
        "setup.exe",
        PathBuf::from("C:/Downloads/setup.exe"),
        Some(4096),
        true,
    );
    assert!(dl.update_progress(id, 2048, None, DownloadState::Active));
    let item = dl.get(id).expect("download exists");
    assert_eq!(item.bytes_received, 2048);
    assert!(item.dangerous_warning);
    assert!(dl.cancel(id));
    assert!(!dl.cancel(id));
    assert_eq!(
        dl.get(id).expect("download exists").state,
        DownloadState::Cancelled
    );

    let restored = DownloadsStore::deserialize(&dl.serialize());
    let ritem = restored.get(id).expect("restored download exists");
    assert_eq!(ritem.state, DownloadState::Cancelled);
    assert!(ritem.dangerous_warning);
    assert_eq!(ritem.total_bytes, Some(4096));

    assert!(dl.remove(id));
    assert!(dl.is_empty());

    for i in 0..(MAX_DOWNLOADS + 10) {
        let did = dl.record_download(
            &format!("https://example.com/f{i}.zip"),
            &format!("f{i}.zip"),
            PathBuf::from(format!("C:/Downloads/f{i}.zip")),
            None,
            false,
        );
        dl.update_progress(did, 100, Some(100), DownloadState::Completed);
    }
    assert_eq!(dl.len(), MAX_DOWNLOADS);
}

#[test]
fn browser_settings_clamps_zoom_and_builds_search_urls() {
    let mut s = BrowserSettings::default();
    assert_eq!(s.set_zoom_pct(10), MIN_ZOOM_PCT);
    assert_eq!(s.set_zoom_pct(999), MAX_ZOOM_PCT);
    assert_eq!(s.reset_zoom(), 100);
    assert_eq!(s.zoom_in(), 110);
    assert_eq!(s.zoom_out(), 100);

    let serialized = s.serialize();
    let parsed = BrowserSettings::deserialize(&serialized);
    assert_eq!(parsed.search_engine, s.search_engine);
    assert_eq!(parsed.zoom_pct, 100);

    let bad = BrowserSettings::deserialize("HELIX_SETTINGS_V1\nzoom_pct=5\nsearch_engine=bing\n");
    assert_eq!(bad.zoom_pct, MIN_ZOOM_PCT);
    assert_eq!(bad.search_engine, SearchEngine::Bing);

    assert!(SearchEngine::DuckDuckGo
        .search_url("helix browser")
        .starts_with("https://duckduckgo.com/?q=helix+browser"));
    assert!(SearchEngine::Google
        .search_url("helix browser")
        .starts_with("https://www.google.com/search?q=helix+browser"));
    assert!(SearchEngine::Bing
        .search_url("helix browser")
        .starts_with("https://www.bing.com/search?q=helix+browser"));
    assert!(SearchEngine::Startpage
        .search_url("helix browser")
        .starts_with("https://www.startpage.com/sp/search?query=helix+browser"));
}

#[test]
fn session_snapshot_excludes_private_tabs_and_remaps_active_index() {
    let t1 = ServoTab::new(ServoTabId(1), "https://a.example/");
    let t2 = ServoTab::new_private(ServoTabId(2), "https://private.example/");
    let t3 = ServoTab::new(ServoTabId(3), "https://b.example/");
    let snap = SessionSnapshot::from_tabs(&[t1, t2, t3], 2);
    assert_eq!(
        snap.urls,
        vec![
            String::from("https://a.example/"),
            String::from("https://b.example/")
        ]
    );
    assert_eq!(snap.active_index, 1);

    let roundtrip = SessionSnapshot::deserialize(&snap.serialize());
    assert_eq!(roundtrip, snap);
}

#[test]
fn private_mode_writes_zero_files_or_directories() {
    let dir = unique_temp_dir("private_zero_io");
    let mut profile = UserProfileStore::open(dir.clone(), true);
    profile.bookmarks.add("https://secret.example/", "Secret");
    profile
        .history
        .record_visit("https://secret.example/", "Secret", profile.private_mode);
    profile.session = SessionSnapshot {
        urls: vec![String::from("https://secret.example/")],
        active_index: 0,
        ..SessionSnapshot::default()
    };

    assert!(profile.history.is_empty());
    assert!(!profile.save_all().expect("save_all succeeds"));
    assert!(!profile.save_bookmarks().expect("save_bookmarks succeeds"));
    assert!(
        !dir.exists(),
        "private mode must not even create profile directory"
    );
}

#[test]
fn atomic_write_replaces_existing_file_cleanly() {
    let dir = unique_temp_dir("atomic");
    let path = dir.join("data.txt");
    atomic_write_text(&path, "v1").expect("first write");
    atomic_write_text(&path, "v2-updated").expect("second write");
    assert_eq!(fs::read_to_string(&path).expect("read back"), "v2-updated");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tab_registry_duplicate_reorder_restore_and_private_exclusion() {
    let mut reg = TabRegistry::new();
    let a = reg.create_tab("https://a.example/", true);
    let b = reg.create_tab("https://b.example/", false);
    let priv_tab = reg.create_private_tab("https://private.example/", false);

    // Duplicate background tab `b` without changing active tab `a`.
    let b_dup = reg.duplicate_tab(b, false).expect("duplicate succeeds");
    assert_eq!(reg.active_tab_id(), Some(a));
    assert_eq!(reg.tabs()[2].id, b_dup);
    assert_eq!(reg.tabs()[2].nav.url, "https://b.example/");

    // Reorder `b_dup` to front; active tab must stay `a`.
    assert!(reg.reorder_tab(2, 0));
    assert!(!reg.reorder_tab(0, 99));
    assert_eq!(reg.tabs()[0].id, b_dup);
    assert_eq!(reg.active_tab_id(), Some(a));

    // Closing a private tab must NEVER enter closed-tab stack.
    let (closed_priv, _) = reg.close_tab(priv_tab);
    assert!(closed_priv);
    assert_eq!(reg.closed_tab_count(), 0);

    // Closing a non-private tab allows restore with a brand-new ID.
    let (closed_b, _) = reg.close_tab(b);
    assert!(closed_b);
    assert_eq!(reg.closed_tab_count(), 1);
    let restored = reg.restore_last_closed_tab().expect("restore succeeds");
    assert_ne!(restored, b);
    assert!(reg.is_destroyed(b));
    assert_eq!(
        reg.get(restored).expect("restored exists").nav.url,
        "https://b.example/"
    );
    assert_eq!(reg.closed_tab_count(), 0);
}

#[test]
fn tab_registry_closed_stack_is_bounded_and_skips_newtab() {
    let mut reg = TabRegistry::new();
    let nt = reg.create_tab(NEW_TAB_URL, true);
    let _ = reg.close_tab(nt);
    assert_eq!(reg.closed_tab_count(), 0);

    for i in 0..(MAX_CLOSED_TABS + 10) {
        let id = reg.create_tab(&format!("https://tab.example/{i}"), true);
        let _ = reg.close_tab(id);
    }
    assert_eq!(reg.closed_tab_count(), MAX_CLOSED_TABS);
    let last = reg.restore_last_closed_tab().expect("restore latest");
    assert_eq!(
        reg.get(last).expect("tab exists").nav.url,
        format!("https://tab.example/{}", MAX_CLOSED_TABS + 9)
    );
}

#[test]
fn tab_registry_crash_and_recovery_syncs_chrome_flags() {
    let mut reg = TabRegistry::new();
    let a = reg.create_tab("https://crash.example/", true);
    assert!(reg.set_tab_crashed(a, "oom"));
    assert_eq!(reg.get(a).expect("tab").crash_count, 1);
    assert_eq!(
        reg.get(a).expect("tab").frame_state,
        FrameLifecycleState::Crashed
    );

    let mut chrome = BrowserChromeState::default();
    reg.sync_chrome(&mut chrome);
    assert!(chrome.active_tab_crashed);
    assert!(!chrome.active_tab_is_private);

    let url = reg.prepare_crash_recovery(a).expect("recovery returns url");
    assert_eq!(url, "https://crash.example/");
    assert_eq!(
        reg.get(a).expect("tab").frame_state,
        FrameLifecycleState::Idle
    );
    assert_eq!(
        reg.get(a).expect("tab").nav.load_status,
        TabLoadStatus::Idle
    );
    reg.sync_chrome(&mut chrome);
    assert!(!chrome.active_tab_crashed);
}

#[test]
fn keyboard_shortcuts_complete_matrix_never_leaks() {
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::default()
    };
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    let none = Modifiers::default();

    let cases = [
        (
            KeyCode::Character(String::from("t")),
            ctrl,
            BrowserShortcut::NewTab,
        ),
        (
            KeyCode::Character(String::from("T")),
            ctrl_shift,
            BrowserShortcut::RestoreClosedTab,
        ),
        (
            KeyCode::Character(String::from("w")),
            ctrl,
            BrowserShortcut::CloseTab,
        ),
        (
            KeyCode::Character(String::from("d")),
            ctrl,
            BrowserShortcut::ToggleBookmark,
        ),
        (
            KeyCode::Character(String::from("l")),
            ctrl,
            BrowserShortcut::FocusAddressBar,
        ),
        (
            KeyCode::Character(String::from("d")),
            alt,
            BrowserShortcut::FocusAddressBar,
        ),
        (
            KeyCode::Character(String::from("r")),
            ctrl,
            BrowserShortcut::Reload,
        ),
        (KeyCode::F5, none, BrowserShortcut::Reload),
        (KeyCode::Escape, none, BrowserShortcut::Escape),
        (
            KeyCode::Character(String::from("+")),
            ctrl_shift,
            BrowserShortcut::ZoomIn,
        ),
        (
            KeyCode::Character(String::from("=")),
            ctrl,
            BrowserShortcut::ZoomIn,
        ),
        (
            KeyCode::Character(String::from("-")),
            ctrl,
            BrowserShortcut::ZoomOut,
        ),
        (
            KeyCode::Character(String::from("0")),
            ctrl,
            BrowserShortcut::ResetZoom,
        ),
        (
            KeyCode::Character(String::from("f")),
            ctrl,
            BrowserShortcut::FindInPage,
        ),
        (
            KeyCode::Character(String::from("b")),
            ctrl_shift,
            BrowserShortcut::ToggleBookmarksBar,
        ),
        (KeyCode::Tab, ctrl, BrowserShortcut::NextTab),
        (KeyCode::Tab, ctrl_shift, BrowserShortcut::PrevTab),
        (KeyCode::F11, none, BrowserShortcut::ToggleFullscreen),
        (KeyCode::ArrowLeft, alt, BrowserShortcut::Back),
        (KeyCode::ArrowRight, alt, BrowserShortcut::Forward),
    ];

    for (key, mods, expected) in cases {
        assert_eq!(match_browser_shortcut(&key, mods), Some(expected));
        assert_eq!(
            route_key_down(&key, mods, FocusTarget::WebContent, false, false, false),
            KeyRoute::Shortcut(expected)
        );
    }
}

#[test]
fn chrome_bookmark_zoom_find_and_omnibox_routing() {
    let mut chrome = BrowserChromeState::default();
    let lay_default = chrome.layout(1280.0);
    assert_eq!(lay_default.zoom_badge.w, 0.0);

    // Click bookmark star button inside omnibox.
    let bx = lay_default.bookmark.x + 6.0;
    let by = lay_default.bookmark.y + 6.0;
    assert_eq!(
        chrome.hit_test(1280.0, 760.0, bx, by),
        Some(ChromeHitTarget::BookmarkToggle)
    );
    assert_eq!(
        chrome.handle_click(1280.0, 760.0, bx, by),
        Some(ChromeAction::ToggleBookmark)
    );

    // Non-100% zoom displays clickable reset badge.
    chrome.zoom_pct = 125;
    let lay_zoom = chrome.layout(1280.0);
    assert!(lay_zoom.zoom_badge.w > 0.0);
    assert_eq!(
        chrome.handle_click(
            1280.0,
            760.0,
            lay_zoom.zoom_badge.x + 10.0,
            lay_zoom.zoom_badge.y + 10.0,
        ),
        Some(ChromeAction::ResetZoom)
    );

    // Bookmarks bar + Find bar adjust chrome height cleanly.
    chrome.toggle_bookmarks_bar();
    assert_eq!(chrome.height, DEFAULT_CHROME_HEIGHT + BOOKMARKS_BAR_HEIGHT);
    chrome.open_find_bar();
    assert_eq!(chrome.overlay, ActiveOverlay::FindInPage);
    assert_eq!(
        chrome.height,
        DEFAULT_CHROME_HEIGHT + BOOKMARKS_BAR_HEIGHT + FIND_BAR_HEIGHT
    );
    let act = chrome.handle_find_key(
        &KeyCode::Character(String::from("h")),
        Some("h"),
        Modifiers::default(),
    );
    assert_eq!(act, Some(ChromeAction::FindQueryChanged(String::from("h"))));
    let esc = chrome.handle_find_key(&KeyCode::Escape, None, Modifiers::default());
    assert_eq!(esc, Some(ChromeAction::CloseFindBar));
    assert!(!chrome.find_bar_open);
    assert_eq!(chrome.overlay, ActiveOverlay::None);

    // Omnibox URL vs search engine routing.
    assert_eq!(
        resolve_omnibox_or_search("example.com"),
        "https://example.com"
    );
    assert_eq!(
        resolve_omnibox_or_search("helix rust"),
        "https://www.google.com/search?q=helix+rust"
    );
    assert_eq!(
        resolve_omnibox_with_search_base("helix rust", SearchEngine::DuckDuckGo.url_prefix()),
        "https://duckduckgo.com/?q=helix+rust"
    );
}
