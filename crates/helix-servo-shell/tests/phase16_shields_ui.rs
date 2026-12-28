//! Phase 16 unit tests for the native Helix Shields Chrome UI, routing, and tab counters.

use helix_servo_shell::chrome::{
    rasterize_chrome_rgba, theme, ActiveOverlay, BrowserChromeState, ChromeAction, ChromeHitTarget,
    KeyCode, Modifiers, ShieldsFilterListView, DEFAULT_CHROME_HEIGHT, NEW_TAB_URL,
};
use helix_servo_shell::input::{
    match_browser_shortcut, route_key_down, route_pointer, BrowserShortcut, FocusTarget, KeyRoute,
    PointerRoute,
};
use helix_servo_shell::tabs::TabRegistry;
use helix_servo_shell::types::ServoTabEvent;

fn sample_chrome_with_shields(open: bool) -> BrowserChromeState {
    let mut reg = TabRegistry::new();
    let id = reg.create_tab("https://example.com/article", true);
    for (i, rtype) in ["script", "image", "fetch"].iter().enumerate() {
        assert!(reg.apply_event(&ServoTabEvent::ShieldsBlocked {
            tab_id: id,
            url: format!("https://ads.example/{i}.{rtype}"),
            resource_type: (*rtype).to_owned(),
            rule: Some(String::from("||ads.example^")),
        }));
    }
    let mut chrome = BrowserChromeState::default();
    reg.sync_chrome(&mut chrome);
    chrome.shields_panel.session_blocked_count = 14;
    chrome.shields_panel.active_rules = 240;
    chrome.shields_panel.blocked_by_type = vec![
        (String::from("script"), 7),
        (String::from("image"), 4),
        (String::from("fetch"), 3),
    ];
    chrome.shields_panel.filter_lists = vec![
        ShieldsFilterListView {
            name: String::from("easylist-core"),
            rule_count: 140,
            enabled: true,
            status: String::from("OK"),
        },
        ShieldsFilterListView {
            name: String::from("easyprivacy-core"),
            rule_count: 65,
            enabled: true,
            status: String::from("OK"),
        },
        ShieldsFilterListView {
            name: String::from("hosts-core"),
            rule_count: 35,
            enabled: false,
            status: String::from("OFF"),
        },
    ];
    chrome.shields_panel.update_status = String::from("Up to date");
    if open {
        chrome.open_shields_panel();
    }
    chrome
}

#[allow(clippy::too_many_arguments)]
fn count_color_pixels(
    rgba: &[u8],
    w: u32,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    r: u8,
    g: u8,
    b: u8,
) -> usize {
    let mut count = 0_usize;
    for py in y0..y1 {
        for px in x0..x1 {
            let idx = ((py * w + px) * 4) as usize;
            if idx + 3 < rgba.len() && rgba[idx] == r && rgba[idx + 1] == g && rgba[idx + 2] == b {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn shield_button_hit_test_and_panel_toggle() {
    let mut chrome = sample_chrome_with_shields(false);
    let lay = chrome.layout_for_viewport(1280.0, 760.0);
    let btn = lay.shield_button;
    assert!(btn.w >= 32.0 && btn.h >= 24.0);
    assert!(btn.x + btn.w <= 1280.0);
    assert!(lay.address_bar.x + lay.address_bar.w <= btn.x);

    let hit = chrome.hit_test(1280.0, 760.0, btn.x + btn.w * 0.5, btn.y + btn.h * 0.5);
    assert_eq!(hit, Some(ChromeHitTarget::ShieldButton));

    // First click opens panel and sets ShieldsPanel overlay.
    let act = chrome.handle_click(1280.0, 760.0, btn.x + 8.0, btn.y + 8.0);
    assert_eq!(act, Some(ChromeAction::ToggleShieldsPanel));
    assert!(chrome.shields_panel.open);
    assert_eq!(chrome.overlay, ActiveOverlay::ShieldsPanel);

    // Clicking inside non-control body absorbs click without closing.
    let panel = chrome.shields_panel_rect(1280.0, 760.0);
    assert!(panel.w >= 240.0 && panel.h >= 220.0);
    let body_hit = chrome.hit_test(1280.0, 760.0, panel.x + 12.0, panel.y + 12.0);
    assert_eq!(body_hit, Some(ChromeHitTarget::ShieldsPanelBody));
    let body_act = chrome.handle_click(1280.0, 760.0, panel.x + 12.0, panel.y + 12.0);
    assert_eq!(body_act, Some(ChromeAction::RedrawOnly));
    assert!(chrome.shields_panel.open);

    // Clicking outside panel closes it.
    let outside_act = chrome.handle_click(1280.0, 760.0, 40.0, 300.0);
    assert_eq!(outside_act, Some(ChromeAction::RedrawOnly));
    assert!(!chrome.shields_panel.open);
    assert_eq!(chrome.overlay, ActiveOverlay::None);

    // Re-open then close via Shield button.
    let _ = chrome.handle_click(1280.0, 760.0, btn.x + 8.0, btn.y + 8.0);
    assert!(chrome.shields_panel.open);
    let close_act = chrome.handle_click(1280.0, 760.0, btn.x + 8.0, btn.y + 8.0);
    assert_eq!(close_act, Some(ChromeAction::ToggleShieldsPanel));
    assert!(!chrome.shields_panel.open);
}

#[test]
fn shields_panel_controls_emit_expected_actions() {
    let mut chrome = sample_chrome_with_shields(true);
    let sp = chrome.layout_for_viewport(1280.0, 760.0).shields_panel;

    let checks = [
        (
            sp.site_toggle,
            ChromeHitTarget::ShieldsSiteToggle,
            ChromeAction::ToggleSiteShields,
        ),
        (
            sp.adblock_toggle,
            ChromeHitTarget::ShieldsAdblockToggle,
            ChromeAction::ToggleGlobalAdblock,
        ),
        (
            sp.tracking_toggle,
            ChromeHitTarget::ShieldsTrackingToggle,
            ChromeAction::ToggleGlobalTracking,
        ),
        (
            sp.cosmetic_toggle,
            ChromeHitTarget::ShieldsCosmeticToggle,
            ChromeAction::ToggleGlobalCosmetic,
        ),
        (
            sp.refresh_button,
            ChromeHitTarget::ShieldsRefreshLists,
            ChromeAction::RefreshShieldsLists,
        ),
    ];

    for (rect, expected_hit, expected_action) in checks {
        let cx = rect.x + rect.w * 0.5;
        let cy = rect.y + rect.h * 0.5;
        assert_eq!(chrome.hit_test(1280.0, 760.0, cx, cy), Some(expected_hit));
        assert_eq!(
            chrome.handle_click(1280.0, 760.0, cx, cy),
            Some(expected_action)
        );
        assert!(chrome.shields_panel.open);
    }
}

#[test]
fn shield_button_reflects_active_vs_allowlisted_color() {
    let mut chrome = sample_chrome_with_shields(false);
    let btn = chrome.layout_for_viewport(1280.0, 760.0).shield_button;
    let x0 = btn.x as u32;
    let y0 = btn.y as u32;
    let x1 = (btn.x + btn.w) as u32;
    let y1 = (btn.y + btn.h) as u32;

    let active_rgba = rasterize_chrome_rgba(&chrome, 1280, 760, 1.0);
    let orange_active = count_color_pixels(
        &active_rgba,
        1280,
        x0,
        y0,
        x1,
        y1,
        theme::ACCENT_SHIELD.r,
        theme::ACCENT_SHIELD.g,
        theme::ACCENT_SHIELD.b,
    );
    assert!(
        orange_active > 20,
        "expected orange shield icon pixels when active, got {orange_active}"
    );

    chrome.shields_panel.site_shields_enabled = false;
    assert!(!chrome.shields_panel.is_effectively_active());
    let off_rgba = rasterize_chrome_rgba(&chrome, 1280, 760, 1.0);
    let orange_off = count_color_pixels(
        &off_rgba,
        1280,
        x0,
        y0,
        x1,
        y1,
        theme::ACCENT_SHIELD.r,
        theme::ACCENT_SHIELD.g,
        theme::ACCENT_SHIELD.b,
    );
    let muted_off = count_color_pixels(
        &off_rgba,
        1280,
        x0,
        y0,
        x1,
        y1,
        theme::TEXT_MUTED.r,
        theme::TEXT_MUTED.g,
        theme::TEXT_MUTED.b,
    );
    assert_eq!(orange_off, 0, "allowlisted site shield must not be orange");
    assert!(muted_off > 20, "expected muted gray shield pixels when off");
}

#[test]
fn alt_s_routes_to_shields_panel_shortcut() {
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    let ctrl_alt = Modifiers {
        ctrl: true,
        alt: true,
        ..Modifiers::default()
    };
    assert_eq!(
        match_browser_shortcut(&KeyCode::Character(String::from("s")), alt),
        Some(BrowserShortcut::ToggleShieldsPanel)
    );
    assert_eq!(
        match_browser_shortcut(&KeyCode::Character(String::from("S")), alt),
        Some(BrowserShortcut::ToggleShieldsPanel)
    );
    assert_eq!(
        match_browser_shortcut(&KeyCode::Character(String::from("s")), ctrl_alt),
        None
    );
    assert_eq!(
        route_key_down(
            &KeyCode::Character(String::from("s")),
            alt,
            FocusTarget::WebContent,
            false,
            false,
            false,
        ),
        KeyRoute::Shortcut(BrowserShortcut::ToggleShieldsPanel)
    );
    assert_eq!(
        route_key_down(
            &KeyCode::Character(String::from("s")),
            Modifiers::default(),
            FocusTarget::WebContent,
            false,
            false,
            false,
        ),
        KeyRoute::WebContent
    );
    // Open Shields panel captures pointer events away from web content.
    assert_eq!(
        route_pointer(
            900.0,
            220.0,
            1280,
            82,
            0,
            ActiveOverlay::ShieldsPanel,
            false
        ),
        PointerRoute::Chrome
    );
}

#[test]
fn tab_registry_tracks_and_resets_blocked_counts_safely() {
    let mut reg = TabRegistry::new();
    let tab_a = reg.create_tab("https://alpha.example/home", true);
    let tab_b = reg.create_tab("https://beta.example/", false);

    assert!(reg.apply_event(&ServoTabEvent::ShieldsBlocked {
        tab_id: tab_a,
        url: String::from("https://tracker.example/a.js"),
        resource_type: String::from("script"),
        rule: Some(String::from("||tracker.example^")),
    }));
    assert!(reg.apply_event(&ServoTabEvent::ShieldsBlocked {
        tab_id: tab_a,
        url: String::from("https://ads.example/b.png"),
        resource_type: String::from("image"),
        rule: None,
    }));
    assert_eq!(reg.tab_blocked_count(tab_a), 2);
    assert_eq!(reg.tab_blocked_count(tab_b), 0);

    // Same-host URL update preserves blocked count.
    assert!(reg.apply_event(&ServoTabEvent::UrlChanged {
        tab_id: tab_a,
        url: String::from("https://alpha.example/article#section"),
    }));
    assert_eq!(reg.tab_blocked_count(tab_a), 2);

    // Cross-host navigation resets blocked count.
    assert!(reg.apply_event(&ServoTabEvent::UrlChanged {
        tab_id: tab_a,
        url: String::from("https://gamma.example/"),
    }));
    assert_eq!(reg.tab_blocked_count(tab_a), 0);

    // Explicit begin_navigation resets blocked count too.
    assert!(reg.apply_event(&ServoTabEvent::ShieldsBlocked {
        tab_id: tab_a,
        url: String::from("https://ads.example/c.js"),
        resource_type: String::from("script"),
        rule: None,
    }));
    assert_eq!(reg.tab_blocked_count(tab_a), 1);
    let _ = reg.begin_navigation(tab_a);
    assert_eq!(reg.tab_blocked_count(tab_a), 0);

    // Sync writes host and blocked count into chrome state.
    assert!(reg.apply_event(&ServoTabEvent::ShieldsBlocked {
        tab_id: tab_a,
        url: String::from("https://ads.example/d.js"),
        resource_type: String::from("fetch"),
        rule: None,
    }));
    let mut chrome = BrowserChromeState::default();
    reg.sync_chrome(&mut chrome);
    assert_eq!(chrome.shields_panel.site_host, "gamma.example");
    assert_eq!(chrome.shields_panel.site_blocked_count, 1);

    // Closing tab drops counter and suppresses stale ShieldsBlocked events.
    let (closed, _) = reg.close_tab(tab_a);
    assert!(closed);
    assert_eq!(reg.tab_blocked_count(tab_a), 0);
    assert!(!reg.apply_event(&ServoTabEvent::ShieldsBlocked {
        tab_id: tab_a,
        url: String::from("https://ads.example/stale.js"),
        resource_type: String::from("script"),
        rule: None,
    }));
    assert_eq!(reg.tab_blocked_count(tab_a), 0);

    // Internal newtab clears site host cleanly.
    assert!(reg.apply_event(&ServoTabEvent::UrlChanged {
        tab_id: tab_b,
        url: String::from(NEW_TAB_URL),
    }));
    reg.sync_chrome(&mut chrome);
    assert_eq!(chrome.shields_panel.site_host, "");
}

#[test]
fn rasterize_shields_panel_narrow_desktop_and_closed_without_panics() {
    for (w, h) in [(640_u32, 480_u32), (1280_u32, 760_u32), (360_u32, 320_u32)] {
        let mut open = sample_chrome_with_shields(true);
        open.zoom_pct = 125;
        open.shields_panel.site_blocked_count = 128;
        open.shields_panel.last_error = Some(String::from("offline: update failed"));
        let lay = open.layout_for_viewport(w as f32, h as f32);
        assert!(lay.shield_button.x + lay.shield_button.w <= (w as f32) + 0.5);
        assert!(lay.shields_panel.panel.x >= 0.0);
        assert!(lay.shields_panel.panel.x + lay.shields_panel.panel.w <= (w as f32) + 0.5);

        let rgba_open = rasterize_chrome_rgba(&open, w, h, 1.0);
        assert_eq!(rgba_open.len(), (w as usize) * (h as usize) * 4);
        let p = lay.shields_panel.panel;
        let panel_non_zero = count_color_pixels(
            &rgba_open,
            w,
            p.x as u32,
            p.y as u32,
            ((p.x + p.w) as u32).min(w),
            ((p.y + p.h) as u32).min(h),
            theme::NAV_BAR_BG.r,
            theme::NAV_BAR_BG.g,
            theme::NAV_BAR_BG.b,
        );
        assert!(
            panel_non_zero > 5_000,
            "expected rendered Shields panel surface at {w}x{h}, got {panel_non_zero}"
        );

        let closed = sample_chrome_with_shields(false);
        let rgba_closed = rasterize_chrome_rgba(&closed, w, h, 1.0);
        assert_eq!(rgba_closed.len(), (w as usize) * (h as usize) * 4);
        let below_chrome = ((DEFAULT_CHROME_HEIGHT as u32) + 10).min(h);
        let leaked = count_color_pixels(
            &rgba_closed,
            w,
            p.x as u32,
            below_chrome,
            ((p.x + p.w) as u32).min(w),
            (below_chrome + 20).min(h),
            theme::NAV_BAR_BG.r,
            theme::NAV_BAR_BG.g,
            theme::NAV_BAR_BG.b,
        );
        assert_eq!(
            leaked, 0,
            "closed Shields panel must not paint below chrome height"
        );
    }

    // Degenerate zero-size viewport must not panic.
    let closed = BrowserChromeState::default();
    assert_eq!(rasterize_chrome_rgba(&closed, 0, 0, 1.0), Vec::<u8>::new());
}
