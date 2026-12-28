//! Phase 16.3 Workstream 4 tests: native Helix Purple context menus, `<select>` dropdowns,
//! origin-pinned `alert()`/`confirm()`/`prompt()` dialogs, color picker swatches, and tooltips.

use helix_servo_shell::chrome::context_menu::{
    ColorPickerState, ContextMenuCmd, ContextMenuKind, ContextMenuState, SelectDropdownState,
    SelectRow, SimpleDialogKind, SimpleDialogState, WebTooltipState, COLOR_SWATCHES,
};
use helix_servo_shell::chrome::UiRect;

#[test]
fn web_context_menu_builds_contextual_items_for_link_image_selection_and_page() {
    let mut menu = ContextMenuState::default();
    menu.open_menu(
        ContextMenuKind::Web {
            is_link: true,
            link_url: Some("https://example.com/a".into()),
            is_image: true,
            image_url: Some("https://example.com/pic.png".into()),
            has_selection: true,
            selection_preview: Some("Helix browser".into()),
            is_editable: true,
            can_go_back: true,
            can_go_forward: false,
        },
        100.0,
        120.0,
        "Brave Search",
    );
    assert!(menu.open);
    let cmds: Vec<&ContextMenuCmd> = menu.items.iter().map(|it| &it.cmd).collect();
    assert!(cmds.contains(&&ContextMenuCmd::OpenLinkNewTab(
        "https://example.com/a".into()
    )));
    assert!(cmds.contains(&&ContextMenuCmd::OpenLinkPrivate(
        "https://example.com/a".into()
    )));
    assert!(cmds.contains(&&ContextMenuCmd::CopyLink("https://example.com/a".into())));
    assert!(cmds.contains(&&ContextMenuCmd::OpenImageNewTab(
        "https://example.com/pic.png".into()
    )));
    assert!(cmds.contains(&&ContextMenuCmd::CopyImageAddress(
        "https://example.com/pic.png".into()
    )));
    assert!(cmds.contains(&&ContextMenuCmd::SaveImageAs(
        "https://example.com/pic.png".into()
    )));
    assert!(cmds.contains(&&ContextMenuCmd::Cut));
    assert!(cmds.contains(&&ContextMenuCmd::Copy));
    assert!(cmds.contains(&&ContextMenuCmd::Paste));
    assert!(cmds.contains(&&ContextMenuCmd::SelectAll));
    assert!(cmds.contains(&&ContextMenuCmd::SearchSelection("Helix browser".into())));
    assert!(cmds.contains(&&ContextMenuCmd::Back));
    assert!(cmds.contains(&&ContextMenuCmd::Forward));
    assert!(cmds.contains(&&ContextMenuCmd::Reload));
    assert!(cmds.contains(&&ContextMenuCmd::SavePage));
    assert!(cmds.contains(&&ContextMenuCmd::ViewSource));
    assert!(cmds.contains(&&ContextMenuCmd::InspectElement));

    let fwd = menu
        .items
        .iter()
        .find(|it| it.cmd == ContextMenuCmd::Forward)
        .expect("Forward item exists");
    assert!(!fwd.enabled);
    let search = menu
        .items
        .iter()
        .find(|it| matches!(it.cmd, ContextMenuCmd::SearchSelection(_)))
        .expect("SearchSelection item exists");
    assert!(search.label.contains("Brave Search"));
}

#[test]
fn address_bar_and_tab_context_menus_reflect_state() {
    let mut menu = ContextMenuState::default();
    menu.open_menu(
        ContextMenuKind::AddressBar {
            has_text: false,
            has_clipboard: true,
        },
        200.0,
        60.0,
        "Google",
    );
    let copy = menu
        .items
        .iter()
        .find(|it| it.cmd == ContextMenuCmd::Copy)
        .expect("Copy item exists");
    let paste_go = menu
        .items
        .iter()
        .find(|it| it.cmd == ContextMenuCmd::PasteAndGo)
        .expect("PasteAndGo item exists");
    assert!(!copy.enabled);
    assert!(paste_go.enabled);

    menu.open_menu(
        ContextMenuKind::Tab {
            tab_index: 2,
            pinned: true,
            muted: false,
            has_other_tabs: true,
            has_right_tabs: false,
            can_reopen_closed: true,
            in_group: true,
        },
        300.0,
        24.0,
        "Google",
    );
    assert!(menu.items.iter().any(|it| it.label == "Unpin tab"));
    assert!(menu.items.iter().any(|it| it.label == "Mute tab"));
    assert!(menu.items.iter().any(|it| it.label == "Remove from group"));
    let close_right = menu
        .items
        .iter()
        .find(|it| it.cmd == ContextMenuCmd::TabCloseRight(2))
        .expect("TabCloseRight exists");
    assert!(!close_right.enabled);
    let reopen = menu
        .items
        .iter()
        .find(|it| it.cmd == ContextMenuCmd::TabReopenClosed)
        .expect("TabReopenClosed exists");
    assert!(reopen.enabled);
}

#[test]
fn context_menu_keyboard_nav_skips_disabled_and_clamps_to_viewport() {
    let mut menu = ContextMenuState::default();
    menu.open_menu(
        ContextMenuKind::Web {
            is_link: false,
            link_url: None,
            is_image: false,
            image_url: None,
            has_selection: false,
            selection_preview: None,
            is_editable: false,
            can_go_back: false,
            can_go_forward: false,
        },
        1275.0,
        715.0,
        "Google",
    );
    let b = menu.bounds(1280.0, 720.0);
    assert!(b.x + b.w <= 1280.0 - 5.9);
    assert!(b.y + b.h <= 720.0 - 5.9);
    assert!(b.x >= 5.9 && b.y >= 5.9);

    // Back & Forward are disabled, so initial selection must land on Reload.
    let sel = menu.selected.expect("initial enabled item");
    assert_eq!(menu.items[sel].cmd, ContextMenuCmd::Reload);
    menu.move_selection(1);
    assert_eq!(
        menu.items[menu.selected.expect("next item")].cmd,
        ContextMenuCmd::SavePage
    );
    menu.move_selection(-1);
    assert_eq!(menu.activate_selected(), Some(ContextMenuCmd::Reload));
    assert!(!menu.open);
}

#[test]
fn select_dropdown_supports_optgroup_headers_and_selection() {
    let mut dd = SelectDropdownState::default();
    dd.open_select(
        UiRect::new(100.0, 680.0, 180.0, 28.0),
        vec![
            SelectRow {
                option_id: None,
                label: "Group A".into(),
                is_disabled: true,
                indented: false,
                selected: false,
            },
            SelectRow {
                option_id: Some(10),
                label: "Alpha".into(),
                is_disabled: false,
                indented: true,
                selected: false,
            },
            SelectRow {
                option_id: Some(11),
                label: "Beta".into(),
                is_disabled: false,
                indented: true,
                selected: true,
            },
        ],
    );
    assert!(dd.open);
    // Should auto-highlight Beta (selected & enabled), not optgroup header.
    assert_eq!(dd.highlighted, Some(2));
    // Near bottom edge, dropdown flips above anchor.
    let b = dd.bounds(1280.0, 720.0);
    assert!(b.y < 680.0);
    // Moving down wraps over header directly to Alpha (index 1).
    dd.move_selection(1);
    assert_eq!(dd.highlighted, Some(1));
    // Clicking outside closes without selection.
    let (consumed, picked) = dd.on_click(1280.0, 720.0, 10.0, 10.0);
    assert!(consumed);
    assert_eq!(picked, None);
    assert!(!dd.open);
}

#[test]
fn simple_dialog_pins_origin_and_handles_alert_confirm_prompt() {
    let mut dlg = SimpleDialogState::default();
    let long_origin = format!("https://{}.example.com", "a".repeat(200));
    dlg.show(SimpleDialogKind::Alert, &long_origin, "Hello", "");
    assert!(dlg.open);
    assert!(dlg.origin.chars().count() <= 120);
    let (_card, ok, cancel) = dlg.rects(1280.0, 720.0);
    assert!(cancel.is_none());
    assert_eq!(
        dlg.on_click(1280.0, 720.0, ok.x + 10.0, ok.y + 10.0),
        Some(true)
    );

    dlg.show(
        SimpleDialogKind::Confirm,
        "https://helix.test",
        "Continue?",
        "",
    );
    let (_card, _ok, cancel) = dlg.rects(1280.0, 720.0);
    let cancel_r = cancel.expect("confirm has cancel button");
    assert_eq!(
        dlg.on_click(1280.0, 720.0, cancel_r.x + 10.0, cancel_r.y + 10.0),
        Some(false)
    );

    dlg.show(
        SimpleDialogKind::Prompt,
        "https://helix.test",
        "Name:",
        "Helix",
    );
    assert_eq!(dlg.input, "Helix");
    dlg.close();
    assert!(!dlg.open);
    assert!(dlg.origin.is_empty());
}

#[test]
fn color_picker_selects_swatch_and_cancels_outside() {
    let mut picker = ColorPickerState::default();
    picker.open_picker(UiRect::new(50.0, 50.0, 32.0, 24.0), (0, 0, 0));
    let b = picker.bounds(1280.0, 720.0);
    let picked = picker.on_click(1280.0, 720.0, b.x + 14.0, b.y + 14.0);
    assert_eq!(picked, Some(Some(COLOR_SWATCHES[0])));
    assert!(!picker.open);

    picker.open_picker(UiRect::new(50.0, 50.0, 32.0, 24.0), (0, 0, 0));
    assert_eq!(picker.on_click(1280.0, 720.0, 900.0, 600.0), Some(None));
    assert!(!picker.open);

    let tip = WebTooltipState {
        text: Some("Helpful title".into()),
        anchor: (100.0, 200.0),
    };
    assert_eq!(tip.text.as_deref(), Some("Helpful title"));
}
