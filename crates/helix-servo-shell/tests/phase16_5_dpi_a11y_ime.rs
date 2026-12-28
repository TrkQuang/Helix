//! Phase 16.5 verification suite for:
//! - Multi-monitor DPI scaling (`100%..=200%`) hitbox & layout parity
//! - Keyboard accessibility (`FocusZone`, `F6`/`Shift+F6`, `Tab`/`Shift+Tab`, 2px Focus Ring)
//! - Exhaustive WCAG AA contrast ratios across Dark & Light palettes
//! - UIA tree state and safe `notify_win_a11y_event(0, ...)` no-op
//! - Vietnamese IME (`Telex`/`VNI` preedit/commit/cancel/backspace) across all 5 focus contexts
//! - CLI flags (`--guest`, `--profile <id>`, `--`) and default opt-in settings

#![forbid(unsafe_code)]

use helix_sandbox::uia::{
    notify_win_a11y_event, HelixA11yNode, HelixA11yRole, HelixA11yTree, EVENT_OBJECT_FOCUS,
    EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_STATECHANGE,
};
use helix_servo_shell::chrome::context_menu::{ContextMenuKind, ContextMenuState};
use helix_servo_shell::chrome::devtools::DevToolsState;
use helix_servo_shell::chrome::{
    contrast_ratio, rasterize_chrome_rgba, wcag_audit_pairs, BrowserChromeState, ChromeHitTarget,
    FocusZone, TabUiInfo,
};
use helix_servo_shell::ime::{
    normalize_input_text, ImeAction, ImeCompositionState, ImeFocusKind, ImeInputEvent,
    ServoCompState,
};
use helix_servo_shell::user_data::BrowserSettings;
use helix_servo_shell::{parse_cli_args, CliAction};

const DPI_SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

fn sample_chrome() -> BrowserChromeState {
    let mut chrome = BrowserChromeState::default();
    chrome.tabs = vec![
        TabUiInfo {
            id: 1,
            title: String::from("Example"),
            url: String::from("https://example.com/"),
            ..TabUiInfo::default()
        },
        TabUiInfo {
            id: 2,
            title: String::from("Tiếng Việt"),
            url: String::from("https://vi.wikipedia.org/"),
            ..TabUiInfo::default()
        },
    ];
    chrome.active_tab = 0;
    chrome.is_new_tab = false;
    chrome.can_go_back = true;
    chrome.can_go_forward = true;
    chrome.show_bookmarks_bar = true;
    chrome.recompute_height();
    chrome
}

#[test]
fn dpi_100_to_200_hitbox_and_layout_parity_zero_drift() {
    let chrome = sample_chrome();
    let base_w = 1280.0_f32;
    let base_h = 760.0_f32;
    let base_layout = chrome.layout_for_viewport(base_w, base_h);

    let mut dt = DevToolsState::new();
    dt.open = true;
    let mut cm = ContextMenuState::default();
    cm.open_menu(
        ContextMenuKind::Tab {
            tab_index: 0,
            pinned: false,
            muted: false,
            has_other_tabs: true,
            has_right_tabs: true,
            can_reopen_closed: false,
            in_group: false,
        },
        120.0,
        24.0,
        "DuckDuckGo",
    );

    for scale in DPI_SCALES {
        let phys_w = (base_w * scale).round() as u32;
        let phys_h = (base_h * scale).round() as u32;
        let win_w_css = phys_w as f32 / scale;
        let win_h_css = phys_h as f32 / scale;

        let lay = chrome.layout_for_viewport(win_w_css, win_h_css);
        assert!((lay.address_bar.x - base_layout.address_bar.x).abs() < 0.001);
        assert!((lay.address_bar.y - base_layout.address_bar.y).abs() < 0.001);
        assert!((lay.address_bar.w - base_layout.address_bar.w).abs() < 0.001);
        assert!((lay.address_bar.h - base_layout.address_bar.h).abs() < 0.001);

        // Hit-test centers round-tripped through physical coordinates across every DPI scale.
        for (rect, expected) in [
            (lay.back, ChromeHitTarget::Back),
            (lay.forward, ChromeHitTarget::Forward),
            (lay.reload, ChromeHitTarget::ReloadOrStop),
            (lay.address_bar, ChromeHitTarget::AddressBar),
            (lay.shield_button, ChromeHitTarget::ShieldButton),
            (lay.menu_button, ChromeHitTarget::MenuButton),
            (lay.new_tab, ChromeHitTarget::NewTab),
            (lay.tabs[0].0, ChromeHitTarget::Tab(0)),
            (lay.tabs[1].0, ChromeHitTarget::Tab(1)),
        ] {
            let cx_phys = (rect.x + rect.w * 0.5) * scale;
            let cy_phys = (rect.y + rect.h * 0.5) * scale;
            let got = chrome.hit_test(win_w_css, win_h_css, cx_phys / scale, cy_phys / scale);
            assert_eq!(got, Some(expected), "scale={scale} rect={rect:?}");
        }

        // Sidebar, DevTools, and ContextMenu stay strictly inside the logical viewport.
        let sb = chrome.sidebar.bounds(win_w_css, win_h_css, chrome.height);
        assert!(sb.x >= 0.0 && sb.x + sb.w <= win_w_css + 0.001);
        let dt_h = dt.effective_height(win_h_css, chrome.height);
        assert!(dt_h > 0.0 && dt_h < win_h_css);
        let mb = cm.bounds(win_w_css, win_h_css);
        assert!(mb.x >= 0.0 && mb.x + mb.w <= win_w_css + 0.001);
        assert!(mb.y >= 0.0 && mb.y + mb.h <= win_h_css + 0.001);

        // Software rasterizer produces non-empty RGBA frames at every scale factor.
        let strip_h = (chrome.height * scale).round() as u32;
        let rgba = rasterize_chrome_rgba(&chrome, phys_w, strip_h, scale);
        assert_eq!(rgba.len(), (phys_w as usize) * (strip_h as usize) * 4);
        assert!(rgba.iter().any(|&b| b != 0));
    }
}

#[test]
fn f6_focus_zone_cycling_skips_closed_zones_and_visits_open_ones() {
    // Only TabStrip, AddressBar, WebContent available when BookmarksBar, Sidebar, DevTools closed.
    let mut z = FocusZone::TabStrip;
    let mut seen = Vec::new();
    for _ in 0..3 {
        z = z.step(true, false, false, false);
        seen.push(z);
    }
    assert_eq!(
        seen,
        vec![
            FocusZone::AddressBar,
            FocusZone::WebContent,
            FocusZone::TabStrip
        ]
    );

    // Reverse cycling with Shift+F6.
    assert_eq!(
        FocusZone::TabStrip.step(false, false, false, false),
        FocusZone::WebContent
    );

    // All 6 zones visited in order when all optional zones are open.
    let mut z = FocusZone::TabStrip;
    let mut all = Vec::new();
    for _ in 0..6 {
        z = z.step(true, true, true, true);
        all.push(z);
    }
    assert_eq!(
        all,
        vec![
            FocusZone::AddressBar,
            FocusZone::BookmarksBar,
            FocusZone::Sidebar,
            FocusZone::WebContent,
            FocusZone::DevTools,
            FocusZone::TabStrip,
        ]
    );
}

#[test]
fn focus_ring_paints_crisp_2px_accent_in_dark_and_light_themes() {
    for (light, expected_rgb) in [(false, [0xb1, 0x94, 0xff]), (true, [0x65, 0x35, 0xcd])] {
        let mut chrome = sample_chrome();
        chrome.light = light;
        chrome.focus_zone = FocusZone::TabStrip;
        chrome.keyboard_focus = Some(ChromeHitTarget::NewTab);
        let ring = chrome
            .focus_ring_rect(800.0, 480.0)
            .expect("NewTab focus ring rect");
        let rgba = rasterize_chrome_rgba(&chrome, 800, 140, 1.0);
        let mid_x = (ring.x + ring.w * 0.5).round() as usize;
        let top_y = ring.y.round() as usize;
        for dy in 0..2 {
            let idx = ((top_y + dy) * 800 + mid_x) * 4;
            assert_eq!(
                [rgba[idx], rgba[idx + 1], rgba[idx + 2]],
                expected_rgb,
                "light={light} dy={dy} missing 2px focus ring"
            );
        }
    }
}

#[test]
fn wcag_aa_exhaustive_palette_contrast() {
    let pairs = wcag_audit_pairs();
    assert_eq!(pairs.len(), 112);
    for pair in pairs {
        let ratio = contrast_ratio(pair.fg, pair.bg);
        let threshold = if pair.is_text { 4.5 } else { 3.0 };
        assert!(
            ratio >= threshold,
            "WCAG AA failure {}: {ratio:.2}:1 < {threshold:.1}:1",
            pair.name
        );
    }
}

#[test]
fn uia_tree_and_zero_hwnd_event_notification() {
    let mut tree = HelixA11yTree::new();
    tree.upsert_node(HelixA11yNode {
        id: 1,
        role: HelixA11yRole::Window,
        name: String::from("Helix Browser"),
        value: String::new(),
        focused: false,
        expanded: None,
    });
    tree.upsert_node(HelixA11yNode {
        id: 2,
        role: HelixA11yRole::Edit,
        name: String::from("Address Bar"),
        value: String::from("https://example.com/"),
        focused: false,
        expanded: Some(false),
    });
    assert_eq!(tree.set_focus(2), Some(EVENT_OBJECT_FOCUS));
    assert_eq!(tree.focused_id(), Some(2));
    assert_eq!(
        tree.update_name(2, String::from("Omnibox")),
        Some(EVENT_OBJECT_NAMECHANGE)
    );
    assert_eq!(
        tree.update_expanded(2, Some(true)),
        Some(EVENT_OBJECT_STATECHANGE)
    );
    // Zero HWND is always a safe no-op.
    assert!(!tree.announce(0, EVENT_OBJECT_FOCUS, 2));
    notify_win_a11y_event(0, EVENT_OBJECT_NAMECHANGE, 2);
    notify_win_a11y_event(0, EVENT_OBJECT_STATECHANGE, 2);
}

#[test]
fn vietnamese_ime_all_five_focus_contexts_telex_vni_cancel_backspace() {
    let all_five = [
        ImeFocusKind::AddressBar,
        ImeFocusKind::FindBar,
        ImeFocusKind::DevToolsConsole,
        ImeFocusKind::SettingsInput,
        ImeFocusKind::WebContent,
    ];
    for target in all_five {
        let mut st = ImeCompositionState::new();
        st.on_focus_change(target);
        assert!(st.should_allow_os_ime());

        // Telex preedit -> backspace shrink -> commit
        st.handle_ime_event(ImeInputEvent::Enabled);
        let p1 = st.handle_ime_event(ImeInputEvent::Preedit {
            text: String::from("Tieeng"),
            cursor: Some((6, 6)),
        });
        assert!(!p1.is_empty());
        let p2 = st.handle_ime_event(ImeInputEvent::Preedit {
            text: String::from("Tiế"),
            cursor: Some((5, 5)),
        });
        assert!(!p2.is_empty());
        let committed = st.handle_ime_event(ImeInputEvent::Commit(String::from("Tiếng Việt")));
        if target == ImeFocusKind::WebContent {
            assert_eq!(
                committed,
                vec![
                    ImeAction::ServoComposition {
                        state: ServoCompState::Update,
                        data: String::new(),
                    },
                    ImeAction::ServoComposition {
                        state: ServoCompState::End,
                        data: String::from("Tiếng Việt"),
                    },
                    ImeAction::ServoCommit(String::from("Tiếng Việt")),
                ]
            );
        } else {
            assert_eq!(
                committed,
                vec![
                    ImeAction::ChromePreeditClear { target },
                    ImeAction::ChromeCommit {
                        target,
                        text: String::from("Tiếng Việt"),
                    },
                ]
            );
        }
        // Duplicate echo right after commit is dropped once.
        assert!(st
            .handle_ime_event(ImeInputEvent::Commit(String::from("Tiếng Việt")))
            .is_empty());

        // VNI preedit cancelled with Escape keeps WebContent focused (no ServoDismiss).
        st.handle_ime_event(ImeInputEvent::Preedit {
            text: String::from("Việt"),
            cursor: Some((6, 6)),
        });
        let cancel = st.on_escape_key();
        assert!(!cancel.contains(&ImeAction::ServoDismiss));
        assert!(!st.is_composing());
    }

    // Bidi/control stripping preserves NFC Vietnamese verbatim.
    assert_eq!(
        normalize_input_text("\u{202E}Cộng\u{0007} hòa\u{200F}"),
        "Cộng hòa"
    );
}

#[test]
fn cli_guest_profile_and_default_opt_in_settings() {
    let guest_action = parse_cli_args(&[String::from("--guest")]).expect("parse --guest");
    let CliAction::Run(guest_cfg) = guest_action else {
        panic!("expected Run");
    };
    assert!(guest_cfg.guest_mode);
    assert!(guest_cfg.private_browsing);
    assert!(!guest_cfg.password_manager_enabled);

    let prof_action = parse_cli_args(&[String::from("--profile"), String::from("work")])
        .expect("parse --profile");
    let CliAction::Run(prof_cfg) = prof_action else {
        panic!("expected Run");
    };
    assert_eq!(prof_cfg.profile_id.as_deref(), Some("work"));

    let sep_action = parse_cli_args(&[
        String::from("--private"),
        String::from("--"),
        String::from("https://example.com/"),
    ])
    .expect("parse -- separator");
    let CliAction::Run(sep_cfg) = sep_action else {
        panic!("expected Run");
    };
    assert!(sep_cfg.private_browsing);
    assert_eq!(sep_cfg.initial_urls, vec!["https://example.com/"]);

    let defaults = BrowserSettings::default();
    assert!(!defaults.password_manager_enabled);
    assert_eq!(defaults.memory_saver_idle_secs, 180);
    assert_eq!(defaults.memory_saver_threshold_mb, 1024);

    let mut enabled = defaults;
    enabled.password_manager_enabled = true;
    let roundtrip = BrowserSettings::deserialize(&enabled.serialize());
    assert!(roundtrip.password_manager_enabled);
    assert_eq!(roundtrip.memory_saver_idle_secs, 180);
    assert_eq!(roundtrip.memory_saver_threshold_mb, 1024);
}
