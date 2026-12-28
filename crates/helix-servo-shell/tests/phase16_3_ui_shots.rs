//! Generates rasterized Helix Purple Chrome UI verification PNGs for Phase 16.3 visual QA.
//! Run with `cargo test --test phase16_3_ui_shots -- --ignored` (or default-run safe into repo shots dir).

use std::path::PathBuf;

use helix_servo_shell::chrome::context_menu::{
    ContextMenuKind, SelectRow, SimpleDialogKind,
};
use helix_servo_shell::chrome::sidebar::SidebarTab;
use helix_servo_shell::chrome::{
    rasterize_chrome_rgba, write_png_rgba, BrowserChromeState, TabUiInfo, UiRect,
    DEFAULT_CHROME_HEIGHT,
};
use helix_servo_shell::UserProfileStore;

fn save_shot(name: &str, chrome: &BrowserChromeState, w: u32, h: u32) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("docs")
        .join("phase-16.3")
        .join("screenshots")
        .join("ui");
    let _ = std::fs::create_dir_all(&dir);
    let rgba = rasterize_chrome_rgba(chrome, w, h, 1.0);
    let path = dir.join(name);
    write_png_rgba(&path, w, h, &rgba).expect("write UI PNG");
}

fn base_chrome() -> BrowserChromeState {
    let mut c = BrowserChromeState::new(DEFAULT_CHROME_HEIGHT);
    c.is_new_tab = false;
    c.active_url = String::from("https://github.com/TrkQuang/Helix");
    c.address_text = c.active_url.clone();
    c.active_title = String::from("TrkQuang/Helix");
    c.is_https = true;
    c.can_go_back = true;
    c.show_bookmarks_bar = true;
    c.recompute_height();
    c.bookmarks_count = 3;
    c.tabs = vec![
        TabUiInfo {
            id: 1,
            title: String::from("GitHub - Helix"),
            url: String::from("https://github.com/TrkQuang/Helix"),
            group_id: Some(1),
            group_color: Some((0xB1, 0x94, 0xFF)),
            ..TabUiInfo::default()
        },
        TabUiInfo {
            id: 2,
            title: String::from("YouTube"),
            url: String::from("https://www.youtube.com/"),
            muted: true,
            group_id: Some(1),
            group_color: Some((0xB1, 0x94, 0xFF)),
            ..TabUiInfo::default()
        },
        TabUiInfo {
            id: 3,
            title: String::from("MDN Web Docs"),
            url: String::from("https://developer.mozilla.org/"),
            ..TabUiInfo::default()
        },
    ];
    c.active_tab = 0;
    c.shields_panel.site_blocked_count = 3;
    c.shields_panel.session_blocked_count = 42;
    c.shields_panel.active_rules = 129;
    c
}

#[test]
fn render_phase16_3_chrome_ui_verification_pngs() {
    // 1. Web context menu (link + image + selection) + Tab Groups + Mute badge + Bookmarks Bar + Hover URL pill
    let mut c1 = base_chrome();
    c1.hover_url = Some(String::from("https://developer.mozilla.org/en-US/docs/Web/SVG"));
    c1.context_menu.open_menu(
        ContextMenuKind::Web {
            is_link: true,
            link_url: Some(String::from("https://example.com/doc")),
            is_image: true,
            image_url: Some(String::from("https://example.com/logo.png")),
            has_selection: true,
            selection_preview: Some(String::from("Helix Engine")),
            is_editable: true,
            can_go_back: true,
            can_go_forward: false,
        },
        360.0,
        150.0,
        "Brave Search",
    );
    save_shot("ui_raster_web_context_menu.png", &c1, 1280, 720);

    // 2. Tab context menu
    let mut c2 = base_chrome();
    c2.context_menu.open_menu(
        ContextMenuKind::Tab {
            tab_index: 1,
            pinned: false,
            muted: true,
            has_other_tabs: true,
            has_right_tabs: true,
            can_reopen_closed: true,
            in_group: true,
        },
        240.0,
        36.0,
        "Brave Search",
    );
    save_shot("ui_raster_tab_context_menu.png", &c2, 1280, 720);

    // 3. <select> dropdown with <optgroup> + Color Picker
    let mut c3 = base_chrome();
    c3.select_dropdown.open_select(
        UiRect::new(160.0, 200.0, 240.0, 32.0),
        vec![
            SelectRow {
                option_id: None,
                label: String::from("Search Engines"),
                is_disabled: true,
                indented: false,
                selected: false,
            },
            SelectRow {
                option_id: Some(1),
                label: String::from("Brave Search"),
                is_disabled: false,
                indented: true,
                selected: true,
            },
            SelectRow {
                option_id: Some(2),
                label: String::from("DuckDuckGo"),
                is_disabled: false,
                indented: true,
                selected: false,
            },
            SelectRow {
                option_id: Some(3),
                label: String::from("Google"),
                is_disabled: false,
                indented: true,
                selected: false,
            },
        ],
    );
    c3.color_picker
        .open_picker(UiRect::new(520.0, 200.0, 32.0, 26.0), (0x7C, 0x3A, 0xED));
    save_shot("ui_raster_select_and_color_picker.png", &c3, 1280, 720);

    // 4. Origin-pinned prompt() dialog (anti-spoofing)
    let mut c4 = base_chrome();
    c4.simple_dialog.show(
        SimpleDialogKind::Prompt,
        "https://example.com",
        "Enter your display name:",
        "Helix User",
    );
    save_shot("ui_raster_simple_dialog_prompt.png", &c4, 1280, 720);

    // 5. Left collapsible 5-tab Sidebar (Bookmarks)
    let mut c5 = base_chrome();
    let mut prof = UserProfileStore::open(std::env::temp_dir().join("helix-ui-shot-sb"), true);
    prof.bookmarks.add("https://github.com/TrkQuang/Helix", "Helix Repo");
    prof.bookmarks.add("https://developer.mozilla.org/", "MDN Web Docs");
    prof.bookmarks.add("https://search.brave.com/", "Brave Search");
    prof.shields_stats.record_blocked(128);
    c5.sidebar.open = true;
    c5.sidebar.active_tab = SidebarTab::Bookmarks;
    c5.sidebar.sync_from_profile(&prof);
    save_shot("ui_raster_sidebar_bookmarks.png", &c5, 1280, 720);

    // 6. Sidebar Shields Stats tab + NTP Dark Theme
    let mut c6 = BrowserChromeState::new(DEFAULT_CHROME_HEIGHT);
    c6.is_new_tab = true;
    c6.shields_panel.session_blocked_count = 42;
    c6.shields_panel.site_blocked_count = 7;
    c6.shields_panel.active_rules = 129;
    c6.sidebar.open = true;
    c6.sidebar.active_tab = SidebarTab::ShieldsStats;
    c6.sidebar.sync_from_profile(&prof);
    save_shot("ui_raster_ntp_dark_and_sidebar_shields.png", &c6, 1280, 720);
}
