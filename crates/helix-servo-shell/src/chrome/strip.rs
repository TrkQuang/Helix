//! Tab strip layout and painting. Hidden entries retain their registry index.

use super::design::{Canvas, Icon, MENU_TEXT, RADIUS_MD, RADIUS_SM, REGULAR, SEMIBOLD, TAB_TEXT};
use super::{
    BrowserChromeState, ChromeHitTarget as Hit, ChromeLayout, TabUiInfo, UiRect, TAB_BAR_HEIGHT,
};

const START: f32 = 6.0;
const PIN: f32 = 40.0;
const TAB_MIN: f32 = 96.0;
const TAB_MAX: f32 = 228.0;
const PLUS: f32 = 30.0;
const ARROW: f32 = 26.0;
const GAP: f32 = 2.0;

fn private_width(s: &BrowserChromeState, w: f32) -> f32 {
    if !s.active_tab_is_private || w < 418.0 {
        0.0
    } else if w < 690.0 {
        34.0
    } else {
        86.0
    }
}

fn hovered(s: &BrowserChromeState, index: usize) -> bool {
    matches!(s.hovered, Some(Hit::Tab(i) | Hit::TabClose(i)) if i == index)
}

pub(super) fn layout(s: &BrowserChromeState, w: f32, lay: &mut ChromeLayout) {
    let button = if w < 460.0 { 32.0 } else { 46.0 };
    let window = |i: f32| UiRect::new(w - button * i, 0.0, button, TAB_BAR_HEIGHT);
    lay.win_min = window(3.0);
    lay.win_max = window(2.0);
    lay.win_close = window(1.0);
    let drag = if w < 540.0 { 6.0 } else { 26.0 };
    let right = lay.win_min.x - private_width(s, w) - drag;
    let mut available = (right - START - PLUS - GAP).max(0.0);
    let n = s.tabs.len();
    let pins = s.tabs.iter().take_while(|tab| tab.pinned).count();
    let regular = n - pins;
    let overflow = pins as f32 * PIN + regular as f32 * TAB_MIN > available;
    let center = |x, size| UiRect::new(x, (TAB_BAR_HEIGHT - size) / 2.0, size, size);
    if overflow && n > 1 && available >= 2.0 * ARROW + 60.0 {
        lay.tab_prev = center(right - 2.0 * ARROW, ARROW);
        lay.tab_next = center(right - ARROW, ARROW);
        available -= 2.0 * ARROW;
    }

    // Reserve at least one normal tab. If the pins alone overflow, the active
    // pinned tab must also remain reachable even on the narrowest window.
    let active = s.active_tab.min(n.saturating_sub(1));
    let reserve = if regular == 0 { 0.0 } else { TAB_MIN };
    let pin_slots = ((available - reserve) / PIN).floor() as usize;
    let pin_count = pins.min(pin_slots.max(usize::from(active < pins)));
    let first_pin = (active + 1).saturating_sub(pin_count).min(pins - pin_count);
    available = (available - pin_count as f32 * PIN).max(0.0);
    let capacity = ((available / TAB_MIN).floor() as usize).max(1);
    let count = if available < 56.0 {
        0
    } else {
        regular.min(capacity)
    };
    let first = active.saturating_sub(count / 2).clamp(pins, n - count);
    let width = (available / count.max(1) as f32).min(TAB_MAX);
    // Give the active title room for the close control in a crowded strip.
    let bonus = if active >= pins && count > 1 {
        (156. - width)
            .clamp(0., 52.)
            .min((width - 83.).max(0.) * (count - 1) as f32)
    } else {
        0.
    };
    let mut x = START;
    lay.tabs.resize(n, (UiRect::default(), UiRect::default()));
    for i in (first_pin..first_pin + pin_count).chain(first..first + count) {
        let step = if i < pins {
            PIN
        } else if i == active {
            width + bonus
        } else {
            width - bonus / count.saturating_sub(1).max(1) as f32
        };
        let rect = UiRect::new(x, 5.0, step - GAP, TAB_BAR_HEIGHT - 5.0);
        let close = if i >= pins
            && (rect.w >= 150.0
                || active == i
                || hovered(s, i)
                || s.keyboard_focus == Some(Hit::TabClose(i)))
        {
            UiRect::new(
                rect.x + rect.w - 27.0,
                rect.y + (rect.h - 24.0) / 2.0,
                24.0,
                24.0,
            )
        } else {
            UiRect::default()
        };
        lay.tabs[i] = (rect, close);
        x += step;
    }
    lay.new_tab = center(x + GAP, PLUS);
}

fn glyph(c: &mut Canvas<'_>, tab: &TabUiInfo, r: UiRect, compact_private: bool) {
    let p = c.p;
    if tab.crashed {
        c.icon(Icon::Alert, r, p.error);
    } else if tab.is_loading {
        c.icon(Icon::Reload, r, p.accent);
    } else if compact_private && tab.is_private {
        c.icon(Icon::Private, r, p.accent);
    } else if tab.is_new_tab {
        c.mark(r);
    } else if let Some(image) = &tab.favicon {
        c.image(r, image.width, image.height, &image.rgba);
    } else if tab.pinned {
        c.icon(Icon::Pin, r, p.secondary);
    } else {
        c.icon(Icon::Globe, r, p.secondary);
    }
}

fn paint_tab(c: &mut Canvas<'_>, s: &BrowserChromeState, lay: &ChromeLayout, i: usize) {
    let (r, close) = lay.tabs[i];
    let tab = &s.tabs[i];
    let active = s.active_tab == i;
    let p = c.p;
    if active {
        c.round(r, 8.0, p.bar);
        c.rect(UiRect::new(r.x, TAB_BAR_HEIGHT - 8.0, r.w, 8.0), p.bar);
        let inset = if tab.pinned { 8.0 } else { 12.0 };
        c.round(
            UiRect::new(r.x + inset, r.y, r.w - inset * 2.0, 2.0),
            1.0,
            p.accent,
        );
    } else if hovered(s, i) {
        let color = if s.pressed == Some(Hit::Tab(i)) {
            p.selected
        } else {
            p.hover
        };
        c.round(UiRect::new(r.x, r.y, r.w, r.h - 2.0), 7.0, color);
    } else if i + 1 != s.active_tab
        && !hovered(s, i + 1)
        && lay.tabs.get(i + 1).is_some_and(|(next, _)| next.w > 0.0)
    {
        c.rect(UiRect::new(r.x + r.w, r.y + 8.0, 1.0, r.h - 16.0), p.border);
    }
    let left = if tab.pinned { (r.w - 16.0) / 2.0 } else { 10.0 };
    let icon = UiRect::new(r.x + left, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0);
    let w = lay.win_close.x + lay.win_close.w;
    glyph(c, tab, icon, active && private_width(s, w) == 0.0);
    if tab.pinned {
        return;
    }
    let end = if close.w > 0.0 {
        close.x - 2.0
    } else {
        r.x + r.w - 8.0
    };
    let start = icon.x + icon.w + 7.0;
    if let Some((gr, gg, gb)) = tab.group_color {
        let gcol = helix_core::Color::rgb(gr, gg, gb);
        c.round(
            UiRect::new(r.x + 6.0, r.y + r.h - 3.0, (r.w - 12.0).max(0.0), 2.5),
            1.0,
            gcol,
        );
    }
    let mute_w = if tab.muted && end - start > 34.0 {
        let mr = UiRect::new(end - 18.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0);
        c.round(mr, RADIUS_SM, p.selected);
        c.center("M", mr, 9.0, SEMIBOLD, p.error);
        20.0
    } else {
        0.0
    };
    if end - mute_w > start {
        let tone = if active || hovered(s, i) {
            p.text
        } else {
            p.secondary
        };
        let weight = if active { SEMIBOLD } else { REGULAR };
        c.text(
            &tab.title,
            UiRect::new(start, r.y, end - mute_w - start, r.h),
            TAB_TEXT,
            weight,
            tone,
        );
    }
    if close.w > 0.0 {
        let hot = s.hovered == Some(Hit::TabClose(i));
        if hot {
            c.round(
                close,
                RADIUS_SM,
                if s.pressed == s.hovered {
                    p.selected
                } else {
                    p.border
                },
            );
        }
        let target = UiRect::new(close.x + 5.0, close.y + 5.0, 14.0, 14.0);
        c.icon(Icon::Close, target, if hot { p.text } else { p.secondary });
    }
}

pub(super) fn paint(c: &mut Canvas<'_>, s: &BrowserChromeState, lay: &ChromeLayout) {
    let w = lay.win_close.x + lay.win_close.w;
    let p = c.p;
    c.rect(UiRect::new(0.0, 0.0, w, TAB_BAR_HEIGHT), p.bg);
    for (i, (r, _)) in lay.tabs.iter().enumerate() {
        if r.w > 0.0 {
            paint_tab(c, s, lay, i);
        }
    }
    let private = private_width(s, w);
    if private > 0.0 {
        let r = UiRect::new(
            lay.win_min.x - private - 4.0,
            (TAB_BAR_HEIGHT - 26.0) / 2.0,
            private - 4.0,
            26.0,
        );
        c.round(r, RADIUS_MD, p.selected);
        c.icon(
            Icon::Private,
            UiRect::new(r.x + 2.0, r.y, 26.0, r.h),
            p.accent,
        );
        if r.w > 40.0 {
            c.text(
                "Private",
                UiRect::new(r.x + 30.0, r.y, r.w - 32.0, r.h),
                MENU_TEXT,
                SEMIBOLD,
                p.text,
            );
        }
    }
    let maximize = if s.is_maximized {
        Icon::Restore
    } else {
        Icon::Maximize
    };
    for (target, rect, icon, enabled) in [
        (Hit::NewTab, lay.new_tab, Icon::Plus, true),
        (
            Hit::TabPrev,
            lay.tab_prev,
            Icon::ChevronLeft,
            s.active_tab > 0,
        ),
        (
            Hit::TabNext,
            lay.tab_next,
            Icon::ChevronRight,
            s.active_tab + 1 < s.tabs.len(),
        ),
        (Hit::WinMinimize, lay.win_min, Icon::Minimize, true),
        (Hit::WinMaximize, lay.win_max, maximize, true),
        (Hit::WinClose, lay.win_close, Icon::Close, true),
    ] {
        if rect.w == 0.0 {
            continue;
        }
        let mut color = if enabled { p.secondary } else { p.muted };
        if enabled && s.hovered == Some(target) {
            if target == Hit::WinClose {
                c.rect(rect, p.error);
                color = p.bg;
            } else {
                let surface = if s.pressed == Some(target) {
                    p.selected
                } else {
                    p.hover
                };
                c.round(rect, if rect.y > 0.0 { 7.0 } else { 0.0 }, surface);
                color = p.text;
            }
        }
        c.icon(icon, rect, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TabRegistry;

    #[test]
    fn active_tab_stays_visible_through_overflow_and_rapid_switches() {
        for count in [1, 5, 10, 45] {
            let mut registry = TabRegistry::new();
            for _ in 0..count {
                registry.create_private_tab("https://example.org/", true);
            }
            let mut chrome = BrowserChromeState::default();
            for index in (0..count).rev() {
                registry.select_index(index);
                registry.sync_chrome(&mut chrome);
                for width in [360.0, 448.0, 640.0, 1039.2, 1280.0, 1920.0] {
                    let l = chrome.layout(width);
                    assert_eq!(l.tabs.len(), count);
                    let (active, close) = l.tabs[index];
                    assert!(active.w >= 70.0 && close.w >= 22.0);
                    let mut right = 0.0;
                    for (tab, _) in l.tabs.iter().filter(|(tab, _)| tab.w > 0.0) {
                        assert!(tab.x >= right);
                        right = tab.x + tab.w;
                    }
                    assert!(right <= l.new_tab.x);
                    assert!(l.new_tab.x + l.new_tab.w <= l.win_min.x);
                    if count == 45 {
                        assert!(l.tab_prev.x >= l.new_tab.x + l.new_tab.w - 0.01);
                        assert!(l.tab_next.x + l.tab_next.w <= l.win_min.x);
                    }
                }
            }
        }
    }
}
