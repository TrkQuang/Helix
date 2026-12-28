//! Native chrome integration checks using the actual profile, hit tester and RGBA renderer.

use std::{fs, path::PathBuf, process, time::SystemTime};

use helix_servo_shell::{
    chrome::{
        rasterize_chrome_rgba, ActiveOverlay, ChromeHitTarget as Hit, Command, Page, UiRect,
        DEFAULT_CHROME_HEIGHT,
    },
    route_key_down, route_pointer,
    user_data::Appearance,
    BrowserChromeState, BrowserSettings, BrowserShortcut, ChromeAction, FocusTarget, KeyCode,
    KeyRoute, Modifiers, PointerRoute, ServoTabEvent, TabLoadStatus, TabRegistry, UserProfileStore,
};

struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("valid system clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("helix-ui-{name}-{}-{stamp}", process::id()));
        fs::create_dir(&dir).expect("exclusive test profile");
        Self(dir)
    }

    fn open(&self, private: bool) -> UserProfileStore {
        UserProfileStore::open(self.0.clone(), private)
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("settings.cfg"));
        let _ = fs::remove_dir(&self.0);
    }
}

#[test]
fn changing_theme_survives_reopening_the_same_profile() {
    let folder = Profile::new("appearance");
    for theme in [Appearance::Light, Appearance::Dark, Appearance::System] {
        let mut profile = folder.open(false);
        profile.settings.theme = theme;
        profile.settings.bookmarks_bar = theme != Appearance::System;
        profile.settings.set_zoom_pct(125);
        assert_eq!(profile.save_settings(), Ok(true));
        let reopened = folder.open(false);
        assert_eq!(reopened.settings, profile.settings);
    }
}

#[test]
fn invalid_and_legacy_settings_fall_back_without_resetting_valid_fields() {
    let folder = Profile::new("legacy");
    let path = folder.0.join("settings.cfg");
    for raw in [
        "HELIX_SETTINGS_V1\nzoom_pct=110\n",
        "HELIX_SETTINGS_V1\ntheme=unknown\nbroken\nzoom_pct=110\nbookmarks_bar=n/a\n",
    ] {
        fs::write(&path, raw).expect("write settings fixture");
        let saved = folder.open(false).settings;
        assert_eq!(saved.theme, Appearance::System);
        assert!(!saved.bookmarks_bar);
        assert_eq!(saved.zoom_pct, 110);
    }
    fs::write(&path, [0xff, 0xfe, 0x81]).expect("invalid UTF-8 fixture");
    assert_eq!(folder.open(false).settings, BrowserSettings::default());
}

#[test]
fn private_theme_changes_neither_import_nor_overwrite_normal_preferences() {
    let folder = Profile::new("private");
    let mut normal = folder.open(false);
    normal.settings.theme = Appearance::Light;
    normal.settings.bookmarks_bar = true;
    assert_eq!(normal.save_settings(), Ok(true));
    let path = folder.0.join("settings.cfg");
    let bytes = fs::read(&path).expect("persisted settings");
    let mut private = folder.open(true);
    assert_eq!(private.settings, BrowserSettings::default());
    private.settings.theme = Appearance::Dark;
    assert_eq!(private.save_settings(), Ok(false));
    assert_eq!(private.save_all(), Ok(false));
    assert_eq!(fs::read(path).expect("unmodified normal profile"), bytes);
    assert_eq!(
        fs::read_dir(&folder.0).expect("read test profile").count(),
        1
    );
    assert_eq!(folder.open(true).settings.theme, Appearance::System);
}

fn website() -> BrowserChromeState {
    let mut tabs = TabRegistry::new();
    let id = tabs.create_tab("https://example.org/Articles?q=Helix", true);
    tabs.apply_event(&ServoTabEvent::TitleChanged {
        tab_id: id,
        title: Some("Helix — Tiếng Việt • Navigation ".repeat(12)),
    });
    let mut state = BrowserChromeState::default();
    tabs.sync_chrome(&mut state);
    state
}

#[test]
fn ctrl_k_and_ctrl_l_route_to_the_editor_and_escape_restores_the_url() {
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    for key in ["k", "K", "l", "L"] {
        let key = KeyCode::Character(key.to_owned());
        assert_eq!(
            route_key_down(&key, ctrl, FocusTarget::WebContent, false, false, false),
            KeyRoute::Shortcut(BrowserShortcut::FocusAddressBar)
        );
        assert_eq!(
            route_key_down(
                &key,
                Modifiers::default(),
                FocusTarget::WebContent,
                false,
                false,
                false
            ),
            KeyRoute::WebContent
        );
    }
    let mut state = website();
    state.focus_address_bar();
    assert!(state.address_selected_all);
    let query = "tìm kiếm";
    state.handle_address_key(
        &KeyCode::Character(query.to_owned()),
        Some(query),
        Modifiers::default(),
    );
    assert_eq!(state.address_text, query);
    assert_eq!(
        state.handle_address_key(&KeyCode::Enter, None, Modifiers::default()),
        Some(ChromeAction::NavigateInput(query.to_owned()))
    );
    state.focus_address_bar();
    state.handle_address_key(&KeyCode::Escape, None, Modifiers::default());
    assert_eq!(state.address_text, state.active_url);
    assert!(!state.address_focused);
    assert_eq!(state.overlay, ActiveOverlay::None);
}

fn center(rect: UiRect) -> (f32, f32) {
    (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5)
}

#[test]
fn overflow_close_and_restore_use_registry_indices_after_reorder() {
    let mut tabs = TabRegistry::new();
    for n in 0..30 {
        tabs.create_tab(&format!("https://example.org/{n}"), true);
    }
    let mut state = BrowserChromeState::default();
    let active = tabs.select_index(13).expect("middle tab");
    assert!(tabs.reorder_tab(13, 19));
    tabs.sync_chrome(&mut state);
    let (w, h) = (480.0, 380.0);
    let layout = state.layout_for_viewport(w, h);
    assert_eq!(state.active_tab, 19);
    assert_eq!(layout.tabs[0].0.w, 0.0);
    for (button, action) in [
        (layout.tab_prev, ChromeAction::SelectTab(18)),
        (layout.tab_next, ChromeAction::SelectTab(20)),
        (layout.tabs[19].0, ChromeAction::SelectTab(19)),
        (layout.tabs[19].1, ChromeAction::CloseTab(19)),
        (layout.new_tab, ChromeAction::NewTab),
    ] {
        let (x, y) = center(button);
        assert_eq!(state.handle_click(w, h, x, y), Some(action));
    }
    assert!(tabs.close_tab(active).0);
    assert!(!tabs.apply_event(&ServoTabEvent::TitleChanged {
        tab_id: active,
        title: Some(String::from("stale title")),
    }));
    let restored = tabs.restore_last_closed_tab().expect("recent tab");
    assert_ne!(restored, active);
    tabs.sync_chrome(&mut state);
    assert_eq!(state.active_tab, 19);
    assert_eq!(state.active_url, "https://example.org/13");
}

#[test]
fn toolbar_hits_stay_distinct_for_large_counts_zoom_and_compact_windows() {
    let mut state = website();
    for width in [360.0, 419.0, 520.0, 768.0, 1280.0] {
        for blocked in [0, 1, 99, 999, 10_000] {
            state.zoom_pct = 150;
            state.shields_panel.site_blocked_count = blocked;
            let l = state.layout_for_viewport(width, 400.0);
            let mut edge = 0.0;
            for (rect, hit) in [
                (l.back, Hit::Back),
                (l.forward, Hit::Forward),
                (l.reload, Hit::ReloadOrStop),
                (l.address_bar, Hit::AddressBar),
                (l.shield_button, Hit::ShieldButton),
                (l.menu_button, Hit::MenuButton),
            ] {
                assert!(rect.x >= edge && rect.w >= 28.0 && rect.h >= 28.0);
                edge = rect.x + rect.w;
                assert!(edge <= width && rect.y + rect.h <= state.height);
                let (x, y) = center(rect);
                assert_eq!(state.hit_test(width, 400.0, x, y), Some(hit));
                assert!(!state.control_name(hit).is_empty());
            }
            assert!(l.bookmark.x + l.bookmark.w <= l.address_bar.x + l.address_bar.w);
            if l.zoom_badge.w > 0.0 {
                assert!(l.zoom_badge.x >= l.address_bar.x);
                assert!(l.zoom_badge.x + l.zoom_badge.w <= l.bookmark.x);
            }
            let (x, y) = center(l.menu_button);
            assert_eq!(
                state.handle_click(width, 400.0, x, y),
                Some(ChromeAction::Run(Command::Open(Page::Menu)))
            );
        }
    }
}

#[test]
fn dpi_and_theme_change_chrome_pixels_without_painting_into_web_content() {
    let mut state = website();
    assert_eq!(state.height, DEFAULT_CHROME_HEIGHT);
    for scale in [1.0_f32, 1.25, 1.5] {
        for (w, h) in [(360.0, 320.0), (960.0, 540.0)] {
            let (pw, ph) = ((w * scale) as u32, (h * scale) as u32);
            let top = (state.height * scale).round() as u32;
            let bytes = (top * pw * 4) as usize;
            state.light = false;
            let dark = rasterize_chrome_rgba(&state, pw, ph, scale);
            state.light = true;
            let light = rasterize_chrome_rgba(&state, pw, ph, scale);
            for surface in [&dark, &light] {
                assert_eq!(surface.len(), (pw * ph * 4) as usize);
                assert!(surface[bytes..].iter().all(|&v| v == 0));
            }
            let changed = dark[..bytes]
                .chunks_exact(4)
                .zip(light[..bytes].chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                changed > bytes / 8,
                "expected a palette change across most chrome pixels"
            );
            let (x, y) = center(state.layout_for_viewport(w, h).shield_button);
            let device_x = (x * scale).round();
            let device_y = (y * scale).round();
            assert_eq!(
                state.hit_test(w, h, device_x / scale, device_y / scale),
                Some(Hit::ShieldButton)
            );
            let route = |y| route_pointer(5.0, y, pw, top, 0, state.overlay, state.is_new_tab);
            assert_eq!(route(f64::from(top) - 1.0), PointerRoute::Chrome);
            assert_eq!(
                route(f64::from(top)),
                PointerRoute::WebContent {
                    local_x: 5.0,
                    local_y: 0.0
                }
            );
        }
    }
}

#[test]
fn live_load_state_changes_the_reload_action_and_crash_indicator() {
    let mut tabs = TabRegistry::new();
    let id = tabs.create_tab("https://example.org/", true);
    let mut state = BrowserChromeState::default();
    for (status, action) in [
        (TabLoadStatus::Started, ChromeAction::Stop),
        (TabLoadStatus::Complete, ChromeAction::Reload),
    ] {
        assert!(tabs.apply_event(&ServoTabEvent::LoadStatusChanged { tab_id: id, status }));
        tabs.sync_chrome(&mut state);
        let (x, y) = center(state.layout(640.0).reload);
        assert_eq!(state.handle_click(640.0, 480.0, x, y), Some(action));
    }
    assert!(tabs.set_tab_crashed(id, "renderer stopped"));
    tabs.sync_chrome(&mut state);
    assert!(state.navigation_error && state.active_tab_crashed && state.tabs[0].crashed);
    assert!(tabs.prepare_crash_recovery(id).is_some());
    tabs.sync_chrome(&mut state);
    assert!(!state.navigation_error && !state.active_tab_crashed && !state.tabs[0].crashed);
}
