//! Display-list rendering for the isolated dark modern Browser Chrome UI and New Tab Page.
//!
//! Uses geometric vector primitives (`FillRoundedRect`, `FillRect`, `FillBorder`) for icons
//! so buttons stay razor-sharp across systems without depending on emoji fonts.

use helix_core::{Color, Point, Rect};
use helix_css::BorderStyleValue;
use helix_paint::{
    BorderRadii, BorderSide, BorderSpec, ClipRegion, DisplayItem, PaintCommand, TextPaintRun,
};

use crate::chrome_ui::{
    theme, BrowserChromeState, ChromeHitTarget, ChromeLayout, NtpLayout, OverlayLayout,
    SidebarLayout, SidebarTab, NAV_BAR_HEIGHT, NTP_SEARCH_PLACEHOLDER, OMNIBOX_PLACEHOLDER,
    TAB_BAR_HEIGHT,
};
use crate::history::HistoryEntry;

/// Emits isolated `DisplayItem` commands for Browser Chrome (tab strip, toolbar, optional
/// bookmarks bar, docked sidebar, and floating popover menus) in logical window coordinates.
#[allow(clippy::too_many_lines)]
pub fn build_chrome_display_list(
    state: &BrowserChromeState,
    window_w: f32,
    window_h: f32,
    history_entries: &[HistoryEntry],
) -> Vec<DisplayItem> {
    let w = window_w.max(320.0);
    let h = window_h.max(state.height);
    let lay = ChromeLayout::compute(state, w);
    let mut items = Vec::with_capacity(128);

    // 1. Top chrome bars strictly clipped inside [0, 0, w, state.height].
    push_clip(&mut items, Rect::new(0.0, 0.0, w, state.height));
    draw_tab_strip(&mut items, state, &lay);
    draw_nav_bar(&mut items, state, &lay);
    if let Some(bm_bar) = lay.bookmarks_bar {
        draw_bookmarks_bar(&mut items, state, &lay, bm_bar);
    }
    pop_clip(&mut items);

    // 2. Docked right sidebar (strictly beneath top chrome bars).
    let sidebar_count = match state.sidebar_tab {
        SidebarTab::Bookmarks => state.bookmarks.len(),
        SidebarTab::History => history_entries.len(),
        SidebarTab::Info => 4,
    };
    if let Some(sb) = SidebarLayout::compute(state, w, h, sidebar_count) {
        draw_sidebar(&mut items, state, &sb, history_entries);
    }

    // 3. Floating popover overlay on top of everything.
    if let Some(ov) = OverlayLayout::compute(state, &lay) {
        draw_overlay(&mut items, state, &ov);
    }

    items
}

/// Emits the dark modern New Tab Page (`helix://newtab`) inside `content_rect`.
#[allow(clippy::too_many_lines)]
pub fn build_new_tab_display_list(
    state: &BrowserChromeState,
    content_rect: Rect,
) -> Vec<DisplayItem> {
    let mut items = Vec::with_capacity(96);
    push_clip(&mut items, content_rect);
    fill_rect(&mut items, content_rect, state.ntp_theme.canvas_color());

    let ntp = NtpLayout::compute(state, content_rect);

    // Top-right settings gear icon.
    if state.hovered == Some(ChromeHitTarget::NtpSettingsBtn) {
        fill_round(&mut items, ntp.settings_btn, 7.0, theme::BUTTON_HOVER);
    }
    draw_gear_icon(&mut items, ntp.settings_btn, theme::TEXT_PRIMARY);

    // Quick-launch shortcut grid.
    if state.show_ntp_shortcuts {
        for (global_idx, tile_rect) in &ntp.shortcuts {
            let Some(sc) = state.shortcuts.get(*global_idx) else {
                continue;
            };
            let hovered = state.hovered == Some(ChromeHitTarget::NtpShortcut(*global_idx));
            let bg = if hovered {
                theme::NTP_TILE_HOVER
            } else {
                theme::NTP_TILE_BG
            };
            fill_round(&mut items, *tile_rect, 14.0, bg);

            // Inner colored icon badge.
            let icon_s = 32.0_f32;
            let icon_rect = Rect::new(
                tile_rect.origin.x + (tile_rect.size.width - icon_s) * 0.5,
                tile_rect.origin.y + (tile_rect.size.height - icon_s) * 0.5,
                icon_s,
                icon_s,
            );
            fill_round(&mut items, icon_rect, 9.0, sc.badge_bg);
            let font_sz = if sc.badge.len() > 1 { 12.0 } else { 15.0 };
            draw_centered_text(&mut items, icon_rect, &sc.badge, sc.badge_fg, font_sz, 700);

            // Optional notification pill (e.g. "5+").
            if let Some(ref count) = sc.count_badge {
                let pill = Rect::new(
                    tile_rect.right() - 25.0,
                    tile_rect.bottom() - 24.0,
                    22.0,
                    16.0,
                );
                fill_round(&mut items, pill, 8.0, theme::ACCENT_DANGER_BADGE);
                draw_centered_text(&mut items, pill, count, Color::WHITE, 9.5, 700);
            }

            // Label beneath tile.
            let label = truncate_chars(&sc.label, 11);
            let label_rect = Rect::new(
                tile_rect.origin.x - 10.0,
                tile_rect.bottom() + 6.0,
                tile_rect.size.width + 20.0,
                16.0,
            );
            draw_centered_text(
                &mut items,
                label_rect,
                &label,
                theme::TEXT_PRIMARY,
                11.5,
                600,
            );
        }

        // Pagination pill + dots.
        for (page, rect) in &ntp.page_dots {
            let active = *page == state.ntp_page;
            let dot_rect = Rect::new(
                rect.origin.x,
                rect.origin.y + 2.0,
                if active { 18.0 } else { 6.0 },
                6.0,
            );
            let col = if active {
                theme::TEXT_PRIMARY
            } else {
                Color::rgb(0xc4, 0xc7, 0xd0)
            };
            fill_round(&mut items, dot_rect, 3.0, col);
        }
    }

    // Centered dark search pill (`Hỏi, tìm nội dung bất kỳ...`).
    let sr = ntp.search_bar;
    fill_round(&mut items, sr, 12.0, theme::NTP_SEARCH_BG);
    let border_col = if state.ntp_search_focused {
        theme::OMNIBOX_BORDER_FOCUS
    } else {
        theme::NTP_SEARCH_BORDER
    };
    stroke_round_rect(
        &mut items,
        sr,
        12.0,
        if state.ntp_search_focused { 1.5 } else { 1.0 },
        border_col,
    );

    // Warm Helix Shield badge on left inside search pill.
    let shield_rect = Rect::new(sr.origin.x + 14.0, sr.origin.y + 12.0, 20.0, 20.0);
    draw_shield_icon(&mut items, shield_rect, theme::ACCENT_SHIELD);

    let text_x = sr.origin.x + 44.0;
    let text_w = (sr.size.width - 58.0).max(40.0);
    let text_clip = Rect::new(text_x, sr.origin.y + 4.0, text_w, sr.size.height - 8.0);
    push_clip(&mut items, text_clip);
    let text_y = sr.origin.y + (sr.size.height - 15.0) * 0.5;
    if state.ntp_search_text.is_empty() {
        draw_text(
            &mut items,
            Point::new(text_x, text_y),
            text_clip,
            NTP_SEARCH_PLACEHOLDER,
            Color::rgb(0x8b, 0x8e, 0x98),
            13.5,
            400,
        );
    } else {
        if state.ntp_search_selected_all {
            let sel_w = (state.ntp_search_text.chars().count() as f32 * 7.4).min(text_w);
            fill_rect(
                &mut items,
                Rect::new(text_x - 2.0, sr.origin.y + 11.0, sel_w + 4.0, 22.0),
                theme::OMNIBOX_SELECT,
            );
        }
        draw_text(
            &mut items,
            Point::new(text_x, text_y),
            text_clip,
            &state.ntp_search_text,
            theme::TEXT_PRIMARY,
            13.5,
            400,
        );
    }
    if state.ntp_search_focused {
        let cx = (text_x + state.ntp_search_caret as f32 * 7.4).min(text_clip.right() - 2.0);
        fill_rect(
            &mut items,
            Rect::new(cx, sr.origin.y + 11.0, 1.5, 22.0),
            theme::ACCENT_INDIGO,
        );
    }
    pop_clip(&mut items);

    pop_clip(&mut items);
    items
}

#[allow(clippy::too_many_lines)]
fn draw_tab_strip(items: &mut Vec<DisplayItem>, state: &BrowserChromeState, lay: &ChromeLayout) {
    fill_rect(items, lay.tab_strip, theme::TAB_STRIP_BG);

    for (idx, (rect, close_rect)) in lay.tabs.iter().enumerate() {
        let Some(tab) = state.tabs.get(idx) else {
            continue;
        };
        let active = idx == state.active_tab;
        let hovered = state.hovered == Some(ChromeHitTarget::Tab(idx))
            || state.hovered == Some(ChromeHitTarget::TabClose(idx));
        if active {
            fill_round(items, *rect, 8.0, theme::TAB_ACTIVE_BG);
        } else if hovered {
            fill_round(items, *rect, 8.0, theme::TAB_HOVER_BG);
        }

        // Hairline vertical divider between inactive tabs.
        if !active && idx + 1 < lay.tabs.len() && idx + 1 != state.active_tab {
            fill_rect(
                items,
                Rect::new(rect.right() + 1.5, 11.0, 1.0, TAB_BAR_HEIGHT - 22.0),
                theme::TAB_DIVIDER,
            );
        }

        // Favicon badge.
        let fav = Rect::new(rect.origin.x + 10.0, rect.origin.y + 7.0, 16.0, 16.0);
        if tab.is_new_tab {
            draw_shield_icon(items, fav, theme::TEXT_SECONDARY);
        } else {
            fill_round(items, fav, 8.0, tab.accent);
            draw_centered_text(items, fav, &tab.badge, Color::WHITE, 9.5, 700);
        }

        // Tab title (clipped before close button).
        let title_right = if active || hovered {
            close_rect.origin.x - 4.0
        } else {
            rect.right() - 8.0
        };
        let title_clip = Rect::new(
            fav.right() + 8.0,
            rect.origin.y + 4.0,
            (title_right - (fav.right() + 8.0)).max(10.0),
            rect.size.height - 8.0,
        );
        push_clip(items, title_clip);
        let title_col = if active {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        };
        let display_title = if tab.is_loading {
            format!("... {}", tab.title)
        } else {
            tab.title.clone()
        };
        draw_text(
            items,
            Point::new(title_clip.origin.x, rect.origin.y + 7.0),
            title_clip,
            &display_title,
            title_col,
            12.0,
            if active { 500 } else { 400 },
        );
        pop_clip(items);

        // Close button visible on active or hovered tab.
        if active || hovered {
            let close_hov = state.hovered == Some(ChromeHitTarget::TabClose(idx));
            if close_hov {
                fill_round(items, *close_rect, 4.0, theme::BUTTON_HOVER);
            }
            draw_x_icon(
                items,
                *close_rect,
                if close_hov {
                    theme::TEXT_PRIMARY
                } else {
                    theme::TEXT_SECONDARY
                },
                4.5,
            );
        }
    }

    // `+` new tab button.
    let nt_hov = state.hovered == Some(ChromeHitTarget::NewTab);
    if nt_hov {
        fill_round(items, lay.new_tab_btn, 6.0, theme::BUTTON_HOVER);
    }
    draw_plus_icon(
        items,
        lay.new_tab_btn,
        if nt_hov {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        },
    );

    // Tab search chevron button (`v`).
    let ts_hov = state.hovered == Some(ChromeHitTarget::TabSearch)
        || state.overlay == crate::chrome_ui::ActiveOverlay::TabSearch;
    if ts_hov {
        fill_round(items, lay.tab_search_btn, 6.0, theme::BUTTON_HOVER);
    }
    draw_chevron_down(items, lay.tab_search_btn, theme::TEXT_SECONDARY);

    // Window controls: Minimize, Maximize/Restore, Close.
    if state.hovered == Some(ChromeHitTarget::WinMinimize) {
        fill_rect(items, lay.win_min, theme::BUTTON_HOVER);
    }
    fill_rect(
        items,
        Rect::new(lay.win_min.origin.x + 14.0, 20.0, 10.0, 1.5),
        theme::TEXT_SECONDARY,
    );

    if state.hovered == Some(ChromeHitTarget::WinMaximize) {
        fill_rect(items, lay.win_max, theme::BUTTON_HOVER);
    }
    let max_box = Rect::new(lay.win_max.origin.x + 14.0, 14.0, 10.0, 10.0);
    stroke_rect(items, max_box, 1.3, theme::TEXT_SECONDARY);

    let close_win_hov = state.hovered == Some(ChromeHitTarget::WinClose);
    if close_win_hov {
        fill_rect(items, lay.win_close, theme::ACCENT_CLOSE_HOVER);
    }
    let cw_icon = Rect::new(lay.win_close.origin.x + 9.0, 9.0, 20.0, 20.0);
    draw_x_icon(
        items,
        cw_icon,
        if close_win_hov {
            Color::WHITE
        } else {
            theme::TEXT_SECONDARY
        },
        5.5,
    );
}

#[allow(clippy::too_many_lines)]
fn draw_nav_bar(items: &mut Vec<DisplayItem>, state: &BrowserChromeState, lay: &ChromeLayout) {
    fill_rect(items, lay.nav_bar, theme::NAV_BAR_BG);
    fill_rect(
        items,
        Rect::new(0.0, lay.nav_bar.bottom() - 1.0, lay.win_w, 1.0),
        theme::NAV_BAR_BORDER,
    );

    // Loading progress indicator along bottom edge of nav bar.
    if state.is_loading {
        fill_rect(
            items,
            Rect::new(0.0, lay.nav_bar.bottom() - 2.5, lay.win_w * 0.62, 2.5),
            theme::ACCENT_INDIGO,
        );
    }

    // Back / Forward / Reload.
    draw_icon_btn_bg(
        items,
        lay.back,
        state.hovered == Some(ChromeHitTarget::Back) && state.can_go_back,
    );
    draw_chevron_lr(
        items,
        lay.back,
        true,
        if state.can_go_back {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_MUTED
        },
    );
    draw_icon_btn_bg(
        items,
        lay.forward,
        state.hovered == Some(ChromeHitTarget::Forward) && state.can_go_forward,
    );
    draw_chevron_lr(
        items,
        lay.forward,
        false,
        if state.can_go_forward {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_MUTED
        },
    );
    draw_icon_btn_bg(
        items,
        lay.reload,
        state.hovered == Some(ChromeHitTarget::ReloadOrStop),
    );
    if state.is_loading {
        draw_x_icon(items, lay.reload, theme::TEXT_PRIMARY, 8.5);
    } else {
        draw_reload_icon(items, lay.reload, theme::TEXT_PRIMARY);
    }

    // Bookmark ribbon toggle button.
    draw_icon_btn_bg(
        items,
        lay.bookmark_toggle,
        state.hovered == Some(ChromeHitTarget::BookmarkToggle),
    );
    draw_bookmark_icon(
        items,
        lay.bookmark_toggle,
        state.is_bookmarked,
        if state.is_bookmarked {
            theme::ACCENT_INDIGO
        } else {
            theme::TEXT_PRIMARY
        },
    );

    // Omnibox pill.
    let addr = lay.address_bar;
    fill_round(items, addr, 10.0, theme::OMNIBOX_BG);
    let ring_col = if state.address_focused || state.is_new_tab {
        theme::OMNIBOX_BORDER_FOCUS
    } else {
        theme::OMNIBOX_BORDER_IDLE
    };
    stroke_round_rect(
        items,
        addr,
        10.0,
        if state.address_focused { 1.5 } else { 1.2 },
        ring_col,
    );

    // Left badge inside Omnibox (search engine initial or HTTPS dot).
    let left_badge = Rect::new(addr.origin.x + 8.0, addr.origin.y + 6.0, 18.0, 18.0);
    if state.is_https {
        fill_round(items, left_badge, 9.0, Color::rgb(0x1f, 0x3b, 0x31));
        fill_round(
            items,
            Rect::new(
                left_badge.origin.x + 5.0,
                left_badge.origin.y + 5.0,
                8.0,
                8.0,
            ),
            4.0,
            theme::ACCENT_HTTPS,
        );
    } else {
        fill_round(items, left_badge, 9.0, state.search_engine.badge_color());
        draw_centered_text(
            items,
            left_badge,
            state.search_engine.badge(),
            Color::WHITE,
            10.5,
            700,
        );
    }

    // Omnibox text region clipped strictly before right shield icon.
    let text_x = left_badge.right() + 8.0;
    let text_w = (lay.shield_badge.origin.x - 6.0 - text_x).max(24.0);
    let text_clip = Rect::new(text_x, addr.origin.y + 2.0, text_w, addr.size.height - 4.0);
    push_clip(items, text_clip);
    let text_y = addr.origin.y + (addr.size.height - 14.0) * 0.5;
    if state.address_text.is_empty() {
        draw_text(
            items,
            Point::new(text_x, text_y),
            text_clip,
            OMNIBOX_PLACEHOLDER,
            theme::TEXT_MUTED,
            12.5,
            400,
        );
    } else {
        if state.address_selected_all {
            let sel_w = (state.address_text.chars().count() as f32 * 7.0).min(text_w);
            fill_rect(
                items,
                Rect::new(
                    text_x - 2.0,
                    addr.origin.y + 6.0,
                    sel_w + 4.0,
                    addr.size.height - 12.0,
                ),
                theme::OMNIBOX_SELECT,
            );
        }
        draw_text(
            items,
            Point::new(text_x, text_y),
            text_clip,
            &state.address_text,
            theme::TEXT_PRIMARY,
            12.5,
            400,
        );
    }
    if state.address_focused {
        let cx = (text_x + state.caret_chars as f32 * 7.0).min(text_clip.right() - 2.0);
        fill_rect(
            items,
            Rect::new(cx, addr.origin.y + 6.0, 1.5, addr.size.height - 12.0),
            theme::ACCENT_INDIGO,
        );
    }
    pop_clip(items);

    // Right Helix Shield badge inside Omnibox.
    if state.hovered == Some(ChromeHitTarget::ShieldBadge)
        || state.overlay == crate::chrome_ui::ActiveOverlay::Shields
    {
        fill_round(items, lay.shield_badge, 6.0, theme::BUTTON_HOVER);
    }
    let shield_icon_rect = Rect::new(
        lay.shield_badge.origin.x + 3.0,
        lay.shield_badge.origin.y + 3.0,
        18.0,
        18.0,
    );
    draw_shield_icon(
        items,
        shield_icon_rect,
        if state.is_https {
            theme::ACCENT_SHIELD
        } else {
            theme::TEXT_SECONDARY
        },
    );

    // Right toolbar icons: Bookmarks Bar toggle, Sidebar toggle, Zoom/Helix, Main Menu.
    let bm_active =
        state.show_bookmarks_bar || state.hovered == Some(ChromeHitTarget::BookmarksBarToggle);
    draw_icon_btn_bg(items, lay.bookmarks_bar_toggle, bm_active);
    draw_bookmarks_bar_icon(items, lay.bookmarks_bar_toggle, theme::TEXT_PRIMARY);

    let sb_active = state.sidebar_open || state.hovered == Some(ChromeHitTarget::SidebarToggle);
    draw_icon_btn_bg(items, lay.sidebar_toggle, sb_active);
    draw_sidebar_icon(
        items,
        lay.sidebar_toggle,
        state.sidebar_open,
        theme::TEXT_PRIMARY,
    );

    draw_icon_btn_bg(
        items,
        lay.zoom_tools,
        state.hovered == Some(ChromeHitTarget::ZoomOrTools),
    );
    let zoom_label = if (state.zoom_factor - 1.0).abs() > 0.01 {
        format!("{}", (state.zoom_factor * 100.0).round() as i32)
    } else {
        String::from("H")
    };
    let z_bg = if (state.zoom_factor - 1.0).abs() > 0.01 {
        theme::ACCENT_INDIGO
    } else {
        Color::rgb(0x6d, 0x4c, 0x9f)
    };
    let z_circle = Rect::new(
        lay.zoom_tools.origin.x + 5.0,
        lay.zoom_tools.origin.y + 5.0,
        18.0,
        18.0,
    );
    fill_round(items, z_circle, 9.0, z_bg);
    draw_centered_text(items, z_circle, &zoom_label, Color::WHITE, 9.0, 700);

    let menu_active = state.overlay == crate::chrome_ui::ActiveOverlay::MainMenu
        || state.hovered == Some(ChromeHitTarget::MainMenu);
    draw_icon_btn_bg(items, lay.main_menu, menu_active);
    draw_hamburger_icon(items, lay.main_menu, theme::TEXT_PRIMARY);

    let _ = NAV_BAR_HEIGHT;
}

fn draw_bookmarks_bar(
    items: &mut Vec<DisplayItem>,
    state: &BrowserChromeState,
    lay: &ChromeLayout,
    bar: Rect,
) {
    fill_rect(items, bar, theme::BOOKMARKS_BG);
    fill_rect(
        items,
        Rect::new(0.0, bar.bottom() - 1.0, lay.win_w, 1.0),
        theme::BOOKMARKS_BORDER,
    );
    for (idx, chip) in lay.bookmark_chips.iter().enumerate() {
        let Some(bm) = state.bookmarks.get(idx) else {
            continue;
        };
        if state.hovered == Some(ChromeHitTarget::BookmarkChip(idx)) {
            fill_round(items, *chip, 5.0, theme::PANEL_HOVER);
        }
        let dot = Rect::new(chip.origin.x + 7.0, chip.origin.y + 7.0, 8.0, 8.0);
        fill_round(items, dot, 4.0, bm.accent);
        draw_text(
            items,
            Point::new(dot.right() + 6.0, chip.origin.y + 4.0),
            *chip,
            &truncate_chars(&bm.title, 14),
            theme::TEXT_SECONDARY,
            11.5,
            500,
        );
    }
}

#[allow(clippy::too_many_lines)]
fn draw_sidebar(
    items: &mut Vec<DisplayItem>,
    state: &BrowserChromeState,
    sb: &SidebarLayout,
    history_entries: &[HistoryEntry],
) {
    push_clip(items, sb.panel);
    fill_rect(items, sb.panel, theme::PANEL_BG);
    fill_rect(
        items,
        Rect::new(
            sb.panel.origin.x,
            sb.panel.origin.y,
            1.0,
            sb.panel.size.height,
        ),
        theme::PANEL_BORDER,
    );

    let header = match state.sidebar_tab {
        SidebarTab::Bookmarks => "Bookmarks",
        SidebarTab::History => "History",
        SidebarTab::Info => "Page Info",
    };
    draw_text(
        items,
        Point::new(sb.panel.origin.x + 12.0, sb.panel.origin.y + 11.0),
        sb.panel,
        header,
        theme::TEXT_PRIMARY,
        13.0,
        600,
    );
    if state.hovered == Some(ChromeHitTarget::SidebarClose) {
        fill_round(items, sb.close_btn, 5.0, theme::BUTTON_HOVER);
    }
    draw_x_icon(items, sb.close_btn, theme::TEXT_SECONDARY, 6.5);

    for (tab, rect, label) in [
        (SidebarTab::Bookmarks, sb.tab_bookmarks, "Saved"),
        (SidebarTab::History, sb.tab_history, "History"),
        (SidebarTab::Info, sb.tab_info, "Info"),
    ] {
        let active = state.sidebar_tab == tab;
        if active {
            fill_round(items, rect, 6.0, theme::PANEL_ACTIVE);
        } else if state.hovered == Some(ChromeHitTarget::SidebarTabBtn(tab)) {
            fill_round(items, rect, 6.0, theme::PANEL_HOVER);
        }
        draw_centered_text(
            items,
            rect,
            label,
            if active {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_SECONDARY
            },
            11.5,
            if active { 600 } else { 400 },
        );
    }

    match state.sidebar_tab {
        SidebarTab::Bookmarks => {
            for (idx, rect) in &sb.entries {
                let Some(bm) = state.bookmarks.get(*idx) else {
                    continue;
                };
                if state.hovered == Some(ChromeHitTarget::SidebarEntry(*idx)) {
                    fill_round(items, *rect, 6.0, theme::PANEL_HOVER);
                }
                let dot = Rect::new(rect.origin.x + 8.0, rect.origin.y + 11.0, 10.0, 10.0);
                fill_round(items, dot, 5.0, bm.accent);
                draw_text(
                    items,
                    Point::new(dot.right() + 8.0, rect.origin.y + 8.0),
                    *rect,
                    &truncate_chars(&bm.title, 28),
                    theme::TEXT_PRIMARY,
                    12.0,
                    500,
                );
            }
        }
        SidebarTab::History => {
            let total = history_entries.len();
            for (idx, rect) in &sb.entries {
                // Newest first.
                let Some(entry) = history_entries.get(total.saturating_sub(1 + *idx)) else {
                    continue;
                };
                if state.hovered == Some(ChromeHitTarget::SidebarEntry(*idx)) {
                    fill_round(items, *rect, 6.0, theme::PANEL_HOVER);
                }
                let title = if entry.title.trim().is_empty() {
                    entry.url.as_str()
                } else {
                    entry.title.as_str()
                };
                draw_text(
                    items,
                    Point::new(rect.origin.x + 10.0, rect.origin.y + 8.0),
                    *rect,
                    &truncate_chars(title, 30),
                    theme::TEXT_PRIMARY,
                    12.0,
                    400,
                );
            }
        }
        SidebarTab::Info => {
            let info_rows = [
                format!("Title: {}", truncate_chars(&state.active_title, 26)),
                format!("URL: {}", truncate_chars(&state.active_url, 28)),
                format!("Zoom: {}%", (state.zoom_factor * 100.0).round() as i32),
                format!("Engine: {}", state.search_engine.name()),
            ];
            for (idx, rect) in &sb.entries {
                if let Some(line) = info_rows.get(*idx) {
                    fill_round(items, *rect, 6.0, theme::PANEL_HOVER);
                    draw_text(
                        items,
                        Point::new(rect.origin.x + 10.0, rect.origin.y + 8.0),
                        *rect,
                        line,
                        theme::TEXT_SECONDARY,
                        11.5,
                        400,
                    );
                }
            }
        }
    }

    pop_clip(items);
}

fn draw_overlay(items: &mut Vec<DisplayItem>, state: &BrowserChromeState, ov: &OverlayLayout) {
    fill_round(items, ov.panel, 10.0, theme::PANEL_BG);
    stroke_round_rect(items, ov.panel, 10.0, 1.0, theme::PANEL_BORDER);

    let title = match state.overlay {
        crate::chrome_ui::ActiveOverlay::TabSearch => "Open Tabs",
        crate::chrome_ui::ActiveOverlay::Shields => "Helix Shields",
        crate::chrome_ui::ActiveOverlay::MainMenu => "Helix Menu",
        crate::chrome_ui::ActiveOverlay::Settings => "Appearance & Search",
        crate::chrome_ui::ActiveOverlay::None => "",
    };
    draw_text(
        items,
        Point::new(ov.panel.origin.x + 12.0, ov.panel.origin.y + 8.0),
        ov.panel,
        title,
        theme::TEXT_SECONDARY,
        11.5,
        600,
    );
    fill_rect(
        items,
        Rect::new(
            ov.panel.origin.x + 6.0,
            ov.panel.origin.y + 28.0,
            ov.panel.size.width - 12.0,
            1.0,
        ),
        theme::PANEL_BORDER,
    );

    for (id, rect, label, active) in &ov.items {
        let hovered = state.hovered == Some(ChromeHitTarget::OverlayItem(*id));
        if hovered {
            fill_round(items, *rect, 6.0, theme::PANEL_HOVER);
        } else if *active {
            fill_round(items, *rect, 6.0, theme::PANEL_ACTIVE);
        }
        let fg = if *active {
            theme::ACCENT_INDIGO
        } else {
            theme::TEXT_PRIMARY
        };
        draw_text(
            items,
            Point::new(rect.origin.x + 10.0, rect.origin.y + 5.0),
            *rect,
            &truncate_chars(label, 30),
            fg,
            12.0,
            if *active { 600 } else { 400 },
        );
    }
}

fn draw_icon_btn_bg(items: &mut Vec<DisplayItem>, rect: Rect, active: bool) {
    if active {
        fill_round(items, rect, 6.0, theme::BUTTON_HOVER);
    }
}

fn draw_chevron_lr(items: &mut Vec<DisplayItem>, rect: Rect, left: bool, color: Color) {
    let cx = rect.origin.x + rect.size.width * 0.5;
    let cy = rect.origin.y + rect.size.height * 0.5;
    let steps = 8_usize;
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let s = t * 4.0;
        let dx = if left { -2.2 + s } else { 2.2 - s };
        fill_rect(
            items,
            Rect::new(cx + dx - 0.7, cy - 0.7 - s * 1.1, 1.5, 1.5),
            color,
        );
        fill_rect(
            items,
            Rect::new(cx + dx - 0.7, cy - 0.7 + s * 1.1, 1.5, 1.5),
            color,
        );
    }
}

fn draw_chevron_down(items: &mut Vec<DisplayItem>, rect: Rect, color: Color) {
    let cx = rect.origin.x + rect.size.width * 0.5;
    let cy = rect.origin.y + rect.size.height * 0.5;
    let steps = 8_usize;
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let s = t * 3.6;
        fill_rect(
            items,
            Rect::new(cx - 3.6 + s - 0.7, cy - 1.8 + s * 0.9 - 0.7, 1.5, 1.5),
            color,
        );
        fill_rect(
            items,
            Rect::new(cx + 3.6 - s - 0.7, cy - 1.8 + s * 0.9 - 0.7, 1.5, 1.5),
            color,
        );
    }
}

fn draw_plus_icon(items: &mut Vec<DisplayItem>, rect: Rect, color: Color) {
    let cx = rect.origin.x + rect.size.width * 0.5;
    let cy = rect.origin.y + rect.size.height * 0.5;
    fill_rect(items, Rect::new(cx - 5.0, cy - 0.75, 10.0, 1.5), color);
    fill_rect(items, Rect::new(cx - 0.75, cy - 5.0, 1.5, 10.0), color);
}

fn draw_x_icon(items: &mut Vec<DisplayItem>, rect: Rect, color: Color, inset: f32) {
    let x0 = rect.origin.x + inset;
    let y0 = rect.origin.y + inset;
    let span = (rect.size.width.min(rect.size.height) - inset * 2.0).max(4.0);
    let steps = 16_usize;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        fill_rect(
            items,
            Rect::new(x0 + t * (span - 1.4), y0 + t * (span - 1.4), 1.4, 1.4),
            color,
        );
        fill_rect(
            items,
            Rect::new(
                x0 + (1.0 - t) * (span - 1.4),
                y0 + t * (span - 1.4),
                1.4,
                1.4,
            ),
            color,
        );
    }
}

fn draw_reload_icon(items: &mut Vec<DisplayItem>, rect: Rect, color: Color) {
    let box_r = Rect::new(rect.origin.x + 8.0, rect.origin.y + 8.0, 12.0, 12.0);
    stroke_round_rect(items, box_r, 6.0, 1.6, color);
    // Small gap + arrowhead on upper-right to suggest circular refresh.
    fill_rect(
        items,
        Rect::new(box_r.right() - 2.5, box_r.origin.y + 1.0, 4.0, 4.0),
        theme::NAV_BAR_BG,
    );
    fill_rect(
        items,
        Rect::new(box_r.right() - 4.0, box_r.origin.y + 1.5, 4.0, 1.6),
        color,
    );
    fill_rect(
        items,
        Rect::new(box_r.right() - 1.6, box_r.origin.y - 1.0, 1.6, 4.0),
        color,
    );
}

fn draw_bookmark_icon(items: &mut Vec<DisplayItem>, rect: Rect, filled: bool, color: Color) {
    let r = Rect::new(rect.origin.x + 9.0, rect.origin.y + 7.5, 10.0, 13.0);
    if filled {
        fill_round(items, r, 2.0, color);
    } else {
        stroke_round_rect(items, r, 2.0, 1.4, color);
    }
}

fn draw_bookmarks_bar_icon(items: &mut Vec<DisplayItem>, rect: Rect, color: Color) {
    let outer = Rect::new(rect.origin.x + 7.0, rect.origin.y + 8.0, 14.0, 12.0);
    stroke_round_rect(items, outer, 2.0, 1.4, color);
    fill_rect(
        items,
        Rect::new(outer.origin.x + 2.0, outer.origin.y + 4.0, 10.0, 1.4),
        color,
    );
}

fn draw_sidebar_icon(items: &mut Vec<DisplayItem>, rect: Rect, open: bool, color: Color) {
    let outer = Rect::new(rect.origin.x + 7.0, rect.origin.y + 8.0, 14.0, 12.0);
    stroke_round_rect(items, outer, 2.0, 1.4, color);
    let split_x = outer.right() - 5.0;
    if open {
        fill_rect(
            items,
            Rect::new(split_x, outer.origin.y + 1.0, 4.0, outer.size.height - 2.0),
            theme::ACCENT_INDIGO,
        );
    } else {
        fill_rect(
            items,
            Rect::new(split_x, outer.origin.y + 1.0, 1.4, outer.size.height - 2.0),
            color,
        );
    }
}

fn draw_hamburger_icon(items: &mut Vec<DisplayItem>, rect: Rect, color: Color) {
    let x = rect.origin.x + 7.0;
    let w = 14.0;
    fill_rect(items, Rect::new(x, rect.origin.y + 9.0, w, 1.6), color);
    fill_rect(items, Rect::new(x, rect.origin.y + 13.5, w, 1.6), color);
    fill_rect(items, Rect::new(x, rect.origin.y + 18.0, w, 1.6), color);
}

fn draw_shield_icon(items: &mut Vec<DisplayItem>, rect: Rect, color: Color) {
    let body = Rect::new(
        rect.origin.x + 2.0,
        rect.origin.y + 1.5,
        rect.size.width - 4.0,
        rect.size.height - 6.0,
    );
    fill_round(items, body, 3.5, color);
    let mid_taper = Rect::new(
        rect.origin.x + rect.size.width * 0.18,
        rect.bottom() - 7.5,
        rect.size.width * 0.64,
        4.2,
    );
    fill_round(items, mid_taper, 2.5, color);
    let tip = Rect::new(
        rect.origin.x + rect.size.width * 0.34,
        rect.bottom() - 4.6,
        rect.size.width * 0.32,
        3.2,
    );
    fill_round(items, tip, 1.8, color);
    // Crisp inner "H" helix mark cutout matching dark surface.
    let inner_col = Color::rgb(0x1c, 0x1d, 0x21);
    let bar_w = (rect.size.width * 0.11).max(1.8);
    let bar_h = rect.size.height * 0.42;
    let bar_y = rect.origin.y + rect.size.height * 0.24;
    fill_rect(
        items,
        Rect::new(rect.origin.x + rect.size.width * 0.32, bar_y, bar_w, bar_h),
        inner_col,
    );
    fill_rect(
        items,
        Rect::new(rect.origin.x + rect.size.width * 0.57, bar_y, bar_w, bar_h),
        inner_col,
    );
    fill_rect(
        items,
        Rect::new(
            rect.origin.x + rect.size.width * 0.32,
            bar_y + bar_h * 0.42,
            rect.size.width * 0.36,
            bar_w * 0.9,
        ),
        inner_col,
    );
}

fn draw_gear_icon(items: &mut Vec<DisplayItem>, rect: Rect, color: Color) {
    let cx = rect.origin.x + rect.size.width * 0.5;
    let cy = rect.origin.y + rect.size.height * 0.5;
    stroke_round_rect(
        items,
        Rect::new(cx - 5.5, cy - 5.5, 11.0, 11.0),
        5.5,
        2.0,
        color,
    );
    fill_rect(items, Rect::new(cx - 1.0, cy - 8.0, 2.0, 3.0), color);
    fill_rect(items, Rect::new(cx - 1.0, cy + 5.0, 2.0, 3.0), color);
    fill_rect(items, Rect::new(cx - 8.0, cy - 1.0, 3.0, 2.0), color);
    fill_rect(items, Rect::new(cx + 5.0, cy - 1.0, 3.0, 2.0), color);
}

fn push_clip(items: &mut Vec<DisplayItem>, rect: Rect) {
    items.push(DisplayItem {
        command: PaintCommand::PushClip(ClipRegion {
            rect,
            radii: BorderRadii::ZERO,
        }),
        bounds: rect,
    });
}

fn pop_clip(items: &mut Vec<DisplayItem>) {
    items.push(DisplayItem {
        command: PaintCommand::PopClip,
        bounds: Rect::ZERO,
    });
}

fn fill_rect(items: &mut Vec<DisplayItem>, rect: Rect, color: Color) {
    items.push(DisplayItem {
        command: PaintCommand::FillRect { rect, color },
        bounds: rect,
    });
}

fn fill_round(items: &mut Vec<DisplayItem>, rect: Rect, radius: f32, color: Color) {
    items.push(DisplayItem {
        command: PaintCommand::FillRoundedRect {
            rect,
            radii: BorderRadii::uniform(radius),
            color,
        },
        bounds: rect,
    });
}

fn stroke_rect(items: &mut Vec<DisplayItem>, rect: Rect, width: f32, color: Color) {
    stroke_round_rect(items, rect, 0.0, width, color);
}

fn stroke_round_rect(
    items: &mut Vec<DisplayItem>,
    rect: Rect,
    radius: f32,
    width: f32,
    color: Color,
) {
    let side = BorderSide {
        width,
        style: BorderStyleValue::Solid,
        color,
    };
    let radii = BorderRadii::uniform(radius);
    items.push(DisplayItem {
        command: PaintCommand::FillBorder {
            border_rect: rect,
            padding_rect: Rect::new(
                rect.origin.x + width,
                rect.origin.y + width,
                (rect.size.width - width * 2.0).max(0.0),
                (rect.size.height - width * 2.0).max(0.0),
            ),
            spec: BorderSpec {
                top: side,
                right: side,
                bottom: side,
                left: side,
                radii,
            },
        },
        bounds: rect,
    });
}

fn draw_text(
    items: &mut Vec<DisplayItem>,
    origin: Point,
    bounds: Rect,
    text: &str,
    color: Color,
    font_size: f32,
    font_weight: u16,
) {
    items.push(DisplayItem {
        command: PaintCommand::DrawText(TextPaintRun {
            origin,
            baseline: font_size * 0.92,
            bounds,
            text: text.to_owned(),
            color,
            font_size,
            font_weight,
            font_family: vec![String::from("sans-serif")],
        }),
        bounds,
    });
}

fn draw_centered_text(
    items: &mut Vec<DisplayItem>,
    rect: Rect,
    text: &str,
    color: Color,
    font_size: f32,
    font_weight: u16,
) {
    let est_w: f32 = text
        .chars()
        .map(|ch| {
            let factor = match ch {
                'i' | 'l' | 'I' | 'f' | 't' | 'r' | 'j' | '.' | ',' | '!' | ':' => 0.38,
                'M' | 'W' | 'G' | 'Q' | 'O' => 0.78,
                'H' | 'D' | 'N' | 'R' | 'B' | 'Z' | 'U' | 'C' => 0.68,
                '+' | '0'..='9' => 0.58,
                c if c.is_ascii_uppercase() => 0.66,
                _ => 0.52,
            };
            font_size * factor
        })
        .sum();
    let x = rect.origin.x + ((rect.size.width - est_w) * 0.5).max(1.0);
    let y = rect.origin.y + (rect.size.height - font_size * 1.12) * 0.5;
    draw_text(
        items,
        Point::new(x, y),
        rect,
        text,
        color,
        font_size,
        font_weight,
    );
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}
