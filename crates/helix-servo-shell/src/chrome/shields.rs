//! Native privacy panel. Values come from the live adblock service and tab registry.

use super::design::{
    Canvas, Icon, BODY_TEXT, MENU_TEXT, RADIUS_MD, RADIUS_SM, REGULAR, SEMIBOLD, SPACE_16,
    TOOLTIP_TEXT,
};
use super::{
    format_shield_badge, BrowserChromeState, ChromeHitTarget as Hit, ChromeLayout,
    ShieldsPanelLayout, ShieldsPanelState, UiRect, DEFAULT_CHROME_HEIGHT,
};

const WIDTH: f32 = 348.0;
const HEIGHT: f32 = 422.0;
const MARGIN: f32 = 8.0;
const FULL: f32 = 330.0;

pub(super) fn layout(w: f32, h: f32, button: UiRect) -> ShieldsPanelLayout {
    let width = WIDTH.min((w - MARGIN * 2.0).max(0.0));
    let x = (button.x + button.w - width).max(MARGIN);
    let y = DEFAULT_CHROME_HEIGHT + 4.0;
    let height = HEIGHT.min((h - y - MARGIN).max(0.0));
    let full = height >= FULL;
    let header = if full { 58.0 } else { 40.0 };
    let gap = if full { 8.0 } else { 4.0 };
    let footer = if full { 50.0 } else { 36.0 };
    let row =
        ((height - header - gap - footer - 30.0) / 4.0).clamp(0.0, if full { 36.0 } else { 28.0 });
    let site_y = y + header;
    let toggle = |i: f32| {
        let offset = if i > 0.0 { gap } else { 0.0 };
        UiRect::new(
            x + MARGIN,
            site_y + row * i + offset,
            width - MARGIN * 2.0,
            row,
        )
    };
    ShieldsPanelLayout {
        panel: UiRect::new(x, y, width, height),
        site_toggle: toggle(0.0),
        adblock_toggle: toggle(1.0),
        tracking_toggle: toggle(2.0),
        cosmetic_toggle: toggle(3.0),
        refresh_button: UiRect::new(
            x + width - 88.0,
            y + height - footer / 2.0 - 14.0,
            76.0,
            28.0,
        ),
    }
}

fn toggle(
    c: &mut Canvas<'_>,
    s: &BrowserChromeState,
    hit: Hit,
    r: UiRect,
    title: &str,
    on: bool,
    enabled: bool,
) {
    let p = c.p;
    let site = hit == Hit::ShieldsSiteToggle;
    if enabled && s.hovered == Some(hit) {
        c.round(
            r,
            RADIUS_SM,
            if s.pressed == Some(hit) {
                p.selected
            } else {
                p.hover
            },
        );
    } else if site {
        c.round(r, RADIUS_SM, p.surface);
    }
    let text = UiRect::new(r.x + MARGIN, r.y, r.w - 60.0, r.h);
    c.text(
        title,
        text,
        MENU_TEXT,
        if site { SEMIBOLD } else { REGULAR },
        if enabled { p.text } else { p.muted },
    );
    let track = UiRect::new(r.x + r.w - 42.0, r.y + r.h / 2.0 - 9.0, 34.0, 18.0);
    let track_color = if !enabled {
        p.border
    } else if on {
        p.accent
    } else {
        p.muted
    };
    c.round(track, RADIUS_MD, track_color);
    let knob = UiRect::new(
        track.x + if on && enabled { 18.0 } else { 2.0 },
        track.y + 2.0,
        14.0,
        14.0,
    );
    c.round(knob, 7.0, if enabled { p.bg } else { p.muted });
}

fn toolbar(c: &mut Canvas<'_>, s: &BrowserChromeState, r: UiRect) {
    let p = c.p;
    let model = &s.shields_panel;
    let active = model.is_effectively_active();
    let tone = if active { p.accent } else { p.muted };
    if model.open || s.pressed == Some(Hit::ShieldButton) {
        c.round(r, RADIUS_MD, p.selected);
    } else if s.hovered == Some(Hit::ShieldButton) {
        c.round(r, RADIUS_MD, p.hover);
    }
    let badge = format_shield_badge(model.site_blocked_count);
    if badge.is_empty() {
        c.icon(Icon::Shield, r, tone);
        return;
    }
    c.icon(Icon::Shield, UiRect::new(r.x, r.y, 26.0, r.h), tone);
    let target = UiRect::new(r.x + 25.0, r.y + (r.h - 18.0) / 2.0, r.w - 28.0, 18.0);
    c.round(target, RADIUS_SM, tone);
    c.center(&badge, target, TOOLTIP_TEXT, SEMIBOLD, p.bg);
}

fn stats(c: &mut Canvas<'_>, model: &ShieldsPanelState, r: UiRect) {
    let p = c.p;
    if r.h < 50.0 {
        let summary = format!(
            "{} blocked here   ·   {} this session   ·   {} rules",
            model.site_blocked_count, model.session_blocked_count, model.active_rules
        );
        c.text(&summary, r, TOOLTIP_TEXT, SEMIBOLD, p.secondary);
        return;
    }
    c.round(r, RADIUS_MD, p.surface);
    let width = r.w / 3.0;
    for (i, (value, label)) in [
        (model.site_blocked_count, "Blocked here"),
        (model.session_blocked_count, "This session"),
        (model.active_rules as u64, "Active rules"),
    ]
    .into_iter()
    .enumerate()
    {
        let x = r.x + i as f32 * width;
        let number = UiRect::new(x, r.y + 5.0, width, 24.0);
        c.center(
            &value.to_string(),
            number,
            18.0,
            SEMIBOLD,
            if i == 0 { p.accent } else { p.text },
        );
        c.center(
            label,
            UiRect::new(x, r.y + 28.0, width, 18.0),
            TOOLTIP_TEXT,
            REGULAR,
            p.secondary,
        );
    }
    if r.h > 56.0 {
        let mut summary = String::new();
        for (kind, count) in model.blocked_by_type.iter().take(3) {
            use std::fmt::Write;
            if !summary.is_empty() {
                summary.push_str("    ·    ");
            }
            let _ = write!(summary, "{kind}  {count}");
        }
        c.center(
            &summary,
            UiRect::new(r.x + 4.0, r.y + 46.0, r.w - 8.0, 20.0),
            TOOLTIP_TEXT,
            REGULAR,
            p.secondary,
        );
    }
}

fn lists(c: &mut Canvas<'_>, model: &ShieldsPanelState, r: UiRect) {
    if r.h < 20.0 {
        return;
    }
    let p = c.p;
    let rows = ((r.h - 20.0) / 19.0).floor() as usize;
    let total = model.filter_lists.len();
    let label = if total == 0 {
        String::from("No filter lists loaded")
    } else if rows < total {
        format!("Filter lists   ·   {total} loaded")
    } else {
        String::from("Filter lists")
    };
    c.text(
        &label,
        UiRect::new(r.x, r.y, r.w, 20.0),
        MENU_TEXT,
        SEMIBOLD,
        p.text,
    );
    for (i, list) in model.filter_lists.iter().take(rows).enumerate() {
        let y = r.y + 20.0 + i as f32 * 19.0;
        let status = if list.enabled {
            list.status.as_str()
        } else {
            "Disabled"
        };
        let status_w = c
            .measure(status, TOOLTIP_TEXT, REGULAR)
            .min(r.w * 0.53)
            .ceil()
            + 1.0;
        c.text(
            &list.name,
            UiRect::new(r.x, y, r.w - status_w - 8.0, 19.0),
            TOOLTIP_TEXT,
            REGULAR,
            p.secondary,
        );
        c.text(
            status,
            UiRect::new(r.x + r.w - status_w, y, status_w, 19.0),
            TOOLTIP_TEXT,
            REGULAR,
            if list.enabled && status.eq_ignore_ascii_case("ok") {
                p.success
            } else {
                p.secondary
            },
        );
    }
}

fn footer(c: &mut Canvas<'_>, s: &BrowserChromeState, lay: ShieldsPanelLayout) {
    let p = c.p;
    let model = &s.shields_panel;
    let r = lay.refresh_button;
    let status = model.last_error.as_deref().unwrap_or(&model.update_status);
    let status = if status.starts_with("Update fetcher not configured") {
        "Local lists only · updates unavailable"
    } else if status.starts_with("Private mode active")
        || status.starts_with("Background updates disabled")
    {
        "Updates paused in private windows"
    } else {
        status
    };
    let x = lay.panel.x + SPACE_16;
    let tone = if model.last_error.is_some() {
        p.warning
    } else {
        p.secondary
    };
    c.text(
        status,
        UiRect::new(x, r.y, r.x - x - 8.0, r.h),
        TOOLTIP_TEXT,
        REGULAR,
        tone,
    );
    let hover = s.hovered == Some(Hit::ShieldsRefreshLists);
    let bg = if hover { p.hover } else { p.selected };
    c.round(r, RADIUS_SM, bg);
    c.center("Refresh", r, MENU_TEXT, SEMIBOLD, p.text);
}

pub(super) fn paint(c: &mut Canvas<'_>, s: &BrowserChromeState, lay: &ChromeLayout) {
    toolbar(c, s, lay.shield_button);
    let model = &s.shields_panel;
    let sp = lay.shields_panel;
    let r = sp.panel;
    if !model.open || r.h < 180.0 || r.w < 232.0 {
        return;
    }
    let p = c.p;
    let full = r.h >= FULL;
    let host = !model.site_host.is_empty();
    let active = model.is_effectively_active();
    let x = r.x + SPACE_16;
    let width = r.w - SPACE_16 * 2.0;
    c.rect(r, p.border);
    c.rect(
        UiRect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0),
        p.bar,
    );
    let caption = if host {
        model.site_host.as_str()
    } else {
        "Internal page"
    };
    let header = UiRect::new(x, r.y + 5.0, width, sp.site_toggle.y - r.y - 10.0);
    c.icon(
        Icon::Shield,
        UiRect::new(x, header.y, 20.0, header.h),
        if active { p.accent } else { p.muted },
    );
    let title = if !host {
        "Helix Shields"
    } else if active {
        "Shields on"
    } else {
        "Shields off"
    };
    let heading = UiRect::new(
        x + 30.0,
        header.y,
        if full { width - 30.0 } else { 103.0 },
        if full { 25.0 } else { header.h },
    );
    c.text(title, heading, BODY_TEXT, SEMIBOLD, p.text);
    let subheading = if full {
        UiRect::new(x + 30.0, header.y + 23.0, width - 30.0, 20.0)
    } else {
        UiRect::new(x + 140.0, header.y, width - 140.0, header.h)
    };
    c.text(caption, subheading, MENU_TEXT, REGULAR, p.secondary);
    toggle(
        c,
        s,
        Hit::ShieldsSiteToggle,
        sp.site_toggle,
        "Protect this site",
        model.site_shields_enabled,
        host,
    );
    for (hit, row, label, enabled) in [
        (
            Hit::ShieldsAdblockToggle,
            sp.adblock_toggle,
            "Block ads on all sites",
            model.global_adblock,
        ),
        (
            Hit::ShieldsTrackingToggle,
            sp.tracking_toggle,
            "Block trackers on all sites",
            model.global_tracking,
        ),
        (
            Hit::ShieldsCosmeticToggle,
            sp.cosmetic_toggle,
            "Hide ad elements on all sites",
            model.global_cosmetic,
        ),
    ] {
        toggle(c, s, hit, row, label, enabled, true);
    }
    let stats_y = sp.cosmetic_toggle.y + sp.cosmetic_toggle.h + if full { 6.0 } else { 0.0 };
    let bottom = sp.refresh_button.y - if full { 8.0 } else { 3.0 };
    let preferred: f32 = if model.blocked_by_type.is_empty() {
        52.0
    } else {
        68.0
    };
    let stats_h = preferred.min(bottom - stats_y);
    stats(c, model, UiRect::new(x, stats_y, width, stats_h));
    let list_y = stats_y + stats_h + 6.0;
    lists(c, model, UiRect::new(x, list_y, width, bottom - list_y));
    footer(c, s, sp);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shields_hit_targets_are_ordered_and_contained_when_compact() {
        let mut state = BrowserChromeState::default();
        state.open_shields_panel();
        state.shields_panel.site_host = "example.org".to_string();
        state.shields_panel.site_blocked_count = 109;
        for (w, h) in [(360.0, 320.0), (640.0, 480.0), (1280.0, 760.0)] {
            let layout = state.layout_for_viewport(w, h).shields_panel;
            let panel = layout.panel;
            assert!(panel.x >= 0.0 && panel.y >= DEFAULT_CHROME_HEIGHT);
            assert!(panel.x + panel.w <= w && panel.y + panel.h <= h);
            let mut bottom = panel.y;
            for (button, target) in [
                (layout.site_toggle, Hit::ShieldsSiteToggle),
                (layout.adblock_toggle, Hit::ShieldsAdblockToggle),
                (layout.tracking_toggle, Hit::ShieldsTrackingToggle),
                (layout.cosmetic_toggle, Hit::ShieldsCosmeticToggle),
                (layout.refresh_button, Hit::ShieldsRefreshLists),
            ] {
                assert!(button.y >= bottom && button.h >= 26.0);
                assert!(button.x >= panel.x && button.x + button.w <= panel.x + panel.w);
                bottom = button.y + button.h;
                assert!(bottom <= panel.y + panel.h);
                assert_eq!(
                    state.hit_test(w, h, button.x + button.w / 2.0, button.y + button.h / 2.0),
                    Some(target)
                );
            }
        }
    }
}
