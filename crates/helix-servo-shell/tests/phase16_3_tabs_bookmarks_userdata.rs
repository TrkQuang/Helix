//! Phase 16.3 Workstream 5A tests: Bookmarks V2 + Netscape HTML import/export, `--private`
//! zero-disk-write invariant across ALL stores, Tab Groups, Mute Tab, History search/day-grouping/
//! purge, Reading List, Top Sites, per-domain Zoom, Site Permissions, and Session Restore V2.

use helix_servo_shell::chrome::bookmarks_html::{export_bookmarks_html, import_bookmarks_html};
use helix_servo_shell::{
    BookmarksStore, HistoryStore, PermissionDecision, PermissionKind, ReadingListStore,
    SearchEngine, SessionSnapshot, ShieldsLifetimeStats, SitePermissionsStore, SiteZoomStore,
    TabRegistry, TopSitesStore, UserProfileStore,
};

#[test]
fn search_engine_includes_brave_and_roundtrips() {
    assert!(SearchEngine::all().contains(&SearchEngine::Brave));
    assert_eq!(SearchEngine::from_label("brave"), SearchEngine::Brave);
    assert_eq!(
        SearchEngine::Brave.url_prefix(),
        "https://search.brave.com/search?q="
    );
    assert_eq!(SearchEngine::Brave.display_name(), "Brave Search");
}

#[test]
fn bookmarks_v2_folders_and_netscape_html_roundtrip() {
    let mut store = BookmarksStore::new();
    assert!(store.add_in_folder("https://github.com/", "GitHub", "Dev"));
    assert!(store.add_in_folder("https://developer.mozilla.org/", "MDN & Web Docs", "Dev"));
    assert!(store.add("https://search.brave.com/", "Brave Search"));
    assert!(store.edit("https://github.com/", "GitHub Home", "Work"));

    // TSV V2 roundtrip
    let raw_v2 = store.serialize();
    assert!(raw_v2.starts_with("HELIX_BOOKMARKS_V2\n"));
    let parsed_v2 = BookmarksStore::deserialize(&raw_v2);
    assert_eq!(parsed_v2.len(), 3);
    assert_eq!(parsed_v2.list_in_folder("Work").len(), 1);
    assert_eq!(parsed_v2.list_in_folder("Dev").len(), 1);

    // Backward-compatible V1 load
    let v1 = "HELIX_BOOKMARKS_V1\nhttps://example.com/\tExample\t1700000000000\n";
    let parsed_v1 = BookmarksStore::deserialize(v1);
    assert_eq!(parsed_v1.len(), 1);
    assert_eq!(parsed_v1.list()[0].folder, "");

    // Netscape HTML export/import roundtrip (rejects javascript: URLs)
    let html = export_bookmarks_html(&store);
    assert!(html.contains("<!DOCTYPE NETSCAPE-Bookmark-file-1>"));
    assert!(html.contains("MDN &amp; Web Docs"));
    let injected = format!(
        "{html}\n<DT><A HREF=\"javascript:alert(1)\">Evil</A>\n<DT><A HREF=\"https://example.com/ok\">OK</A>\n"
    );
    let mut imported = BookmarksStore::new();
    let rep = import_bookmarks_html(&mut imported, &injected);
    assert_eq!(rep.imported, 4);
    assert_eq!(rep.rejected, 1);
    assert!(!imported.is_bookmarked("javascript:alert(1)"));
    assert!(imported.is_bookmarked("https://developer.mozilla.org/"));
}

#[test]
fn private_mode_never_writes_any_store_to_disk() {
    let dir = std::env::temp_dir()
        .join(format!("helix-m5-private-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut profile = UserProfileStore::open(dir.clone(), true);
    profile.bookmarks.add("https://example.com/", "Example");
    profile
        .history
        .record_visit("https://example.com/", "Example", true);
    profile
        .reading_list
        .add("https://example.com/article", "Article", 123);
    profile
        .top_sites
        .add("https://rust-lang.org/", "Rust", true);
    profile.site_zoom.set("https://example.com/", 125);
    profile.site_permissions.set(
        "https://example.com/",
        PermissionKind::Notifications,
        PermissionDecision::Allow,
    );
    profile.shields_stats.record_blocked(42);
    assert_eq!(profile.save_all(), Ok(false));
    assert_eq!(profile.save_reading_list(), Ok(false));
    assert_eq!(profile.save_top_sites(), Ok(false));
    assert_eq!(profile.save_site_zoom(), Ok(false));
    assert_eq!(profile.save_site_permissions(), Ok(false));
    assert_eq!(profile.save_shields_stats(), Ok(false));
    assert!(!dir.exists());
    assert!(profile.history.is_empty());
}

#[test]
fn history_group_by_day_remove_and_purge_since() {
    let now: u64 = 1_750_000_000_000;
    let day: u64 = 86_400_000;
    let raw = format!(
        "HELIX_HISTORY_V1\n\
         https://old.example/\tOld\t{}\n\
         https://week.example/\tWeek\t{}\n\
         https://yest.example/\tYesterday\t{}\n\
         https://now.example/\tNow\t{}\n",
        now - day * 20,
        now - day * 3,
        now - day - 1000,
        now - 1000,
    );
    let mut h = HistoryStore::deserialize(&raw);
    let groups = h.group_by_day(now);
    let labels: Vec<&str> = groups.iter().map(|(l, _)| *l).collect();
    assert_eq!(labels, vec!["Today", "Yesterday", "Last 7 days", "Older"]);
    assert_eq!(h.search("yesterday").len(), 1);
    assert_eq!(h.purge_since(now - day), 1);
    assert_eq!(h.len(), 3);
    assert!(h.remove_at(0));
    assert_eq!(h.len(), 2);
}

#[test]
fn tab_groups_mute_and_session_v2_roundtrip() {
    let mut reg = TabRegistry::new();
    let t1 = reg.create_tab("https://example.com/", true);
    let t2 = reg.create_tab("https://github.com/", false);
    assert!(reg.toggle_pin(t1));
    let gid = reg.create_group("Research", Some((0x7C, 0x3A, 0xED)));
    assert!(reg.assign_tab_group(t2, Some(gid)));
    assert!(reg.rename_group(gid, "Helix Docs"));
    assert_eq!(reg.toggle_group_collapsed(gid), Some(true));
    assert_eq!(reg.toggle_mute(t2), Some(true));

    let snap =
        SessionSnapshot::from_tabs_with_pinned(reg.tabs(), reg.active_index(), reg.pinned_count());
    let ser = snap.serialize();
    assert!(ser.starts_with("HELIX_SESSION_V2\n"));
    let loaded = SessionSnapshot::deserialize(&ser);
    assert_eq!(loaded.urls.len(), 2);
    assert_eq!(loaded.pinned, vec![true, false]);
    assert_eq!(loaded.group_ids, vec![None, Some(gid)]);

    // Backward-compatible V1
    let v1 = SessionSnapshot::deserialize("HELIX_SESSION_V1\nactive=0\ntab=https://a.test/\n");
    assert_eq!(v1.urls, vec!["https://a.test/"]);
    assert_eq!(v1.pinned, vec![false]);
}

#[test]
fn extra_stores_roundtrip_and_safe_permission_defaults() {
    let mut rl = ReadingListStore::new();
    assert!(rl.add("https://rust-lang.org/", "Rust", 10));
    assert_eq!(rl.unread_count(), 1);
    assert_eq!(rl.toggle_read("https://rust-lang.org/"), Some(true));
    assert_eq!(
        ReadingListStore::deserialize(&rl.serialize()).unread_count(),
        0
    );

    let mut ts = TopSitesStore::with_defaults();
    assert!(ts.add("https://example.org/", "Example", true));
    assert_eq!(
        TopSitesStore::deserialize(&ts.serialize()).list().len(),
        ts.list().len()
    );

    let mut zoom = SiteZoomStore::new();
    zoom.set("https://github.com/rust-lang", 150);
    assert_eq!(zoom.get("https://github.com/other", 100), 150);
    assert_eq!(
        SiteZoomStore::deserialize(&zoom.serialize()).get("github.com", 100),
        150
    );

    let mut perms = SitePermissionsStore::new();
    assert_eq!(
        perms.get("https://unseen.test/", PermissionKind::Popups),
        PermissionDecision::Deny
    );
    assert_eq!(
        perms.get("https://unseen.test/", PermissionKind::Geolocation),
        PermissionDecision::Ask
    );
    perms.set(
        "https://trusted.test/",
        PermissionKind::Clipboard,
        PermissionDecision::Allow,
    );
    assert_eq!(
        SitePermissionsStore::deserialize(&perms.serialize())
            .get("https://trusted.test/", PermissionKind::Clipboard),
        PermissionDecision::Allow
    );

    let mut stats = ShieldsLifetimeStats::default();
    stats.record_blocked(10);
    assert_eq!(
        ShieldsLifetimeStats::deserialize(&stats.serialize()).total_blocked,
        10
    );
}
