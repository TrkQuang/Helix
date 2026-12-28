//! Phase 16.3 Workstream 5B tests: Shields privacy primitives (HTTPS-Only, tracking-param
//! stripping, ABPVN rules, custom rules), Clear Browsing Data time ranges, Sidebar 5-tab state,
//! NTP prefs/formatters, and Keyboard Shortcuts reference.

use helix_servo_shell::chrome::ntp::{format_bytes_saved, format_time_saved, NtpPrefs};
use helix_servo_shell::chrome::settings_panel::{
    ClearDataOptions, ClearTimeRange, KEYBOARD_SHORTCUTS,
};
use helix_servo_shell::chrome::sidebar::{SidebarAction, SidebarSide, SidebarState, SidebarTab};
use helix_servo_shell::UserProfileStore;

#[test]
fn clear_time_range_cutoffs_and_defaults() {
    let now = 1_750_000_000_000_u64;
    assert_eq!(ClearTimeRange::AllTime.cutoff_epoch_ms(now), 0);
    assert_eq!(
        ClearTimeRange::LastHour.cutoff_epoch_ms(now),
        now - 3_600_000
    );
    assert_eq!(
        ClearTimeRange::Last24Hours.cutoff_epoch_ms(now),
        now - 86_400_000
    );
    assert_eq!(
        ClearTimeRange::Last7Days.cutoff_epoch_ms(now),
        now - 7 * 86_400_000
    );
    let opts = ClearDataOptions::default();
    assert!(opts.history && opts.cookies_and_site_data && opts.cache && opts.downloads);
}

#[test]
fn sidebar_has_five_real_tabs_and_navigates_bookmarks() {
    assert_eq!(SidebarTab::ALL.len(), 5);
    let mut sb = SidebarState::default();
    assert_eq!(sb.reserved_width(), 0.0);
    assert!(sb.toggle());
    assert!(sb.reserved_width() > 200.0);
    sb.side = SidebarSide::Left;

    let mut profile = UserProfileStore::open(std::env::temp_dir().join("helix-m6-sb-test"), true);
    profile
        .bookmarks
        .add("https://github.com/TrkQuang/Helix", "Helix");
    profile
        .history
        .record_visit("https://developer.mozilla.org/", "MDN", false);

    // Click Bookmarks row 0
    let act = sb.on_click(1280.0, 720.0, 82.0, 120.0, 82.0 + 48.0, &profile);
    assert_eq!(
        act,
        Some(SidebarAction::Navigate(String::from(
            "https://github.com/TrkQuang/Helix"
        )))
    );

    // Switch to History via rail button 1
    let sw = sb.on_click(1280.0, 720.0, 82.0, 15.0, 82.0 + 12.0 + 38.0, &profile);
    assert_eq!(sw, Some(SidebarAction::SwitchTab(SidebarTab::History)));
    assert_eq!(sb.active_tab, SidebarTab::History);

    // Click close button
    let cl = sb.on_click(1280.0, 720.0, 82.0, 260.0, 82.0 + 16.0, &profile);
    assert_eq!(cl, Some(SidebarAction::Close));
    assert!(!sb.open);
}

#[test]
fn ntp_prefs_formatters_and_shortcuts_reference() {
    let prefs = NtpPrefs::default();
    assert!(prefs.show_stats && prefs.show_top_sites && prefs.show_clock && prefs.show_search);
    assert_eq!(format_bytes_saved(512), "512 B");
    assert_eq!(format_bytes_saved(2048), "2 KiB");
    assert_eq!(format_bytes_saved(5 * 1024 * 1024), "5.0 MiB");
    assert_eq!(format_time_saved(450), "450 ms");
    assert_eq!(format_time_saved(2500), "2.5 s");
    assert_eq!(format_time_saved(120_000), "2.0 min");
    assert!(KEYBOARD_SHORTCUTS.len() >= 18);
    assert!(KEYBOARD_SHORTCUTS
        .iter()
        .any(|(k, _)| *k == "Ctrl+Shift+Del"));
    assert!(KEYBOARD_SHORTCUTS.iter().any(|(k, _)| *k == "Ctrl+Shift+E"));
}
