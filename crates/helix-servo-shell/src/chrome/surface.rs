//! Native composition, focus order and labels. All layout is in logical pixels.
use super::{design::*, *};
use ChromeHitTarget as Hit;

/// Top-level keyboard focus regions cycled with `F6` / `Shift+F6`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FocusZone {
    /// Tab strip (`Tab`, `TabClose`, `NewTab`, overflow arrows).
    TabStrip,
    /// Navigation toolbar and Omnibox (`Back`, `Forward`, `Reload`, `AddressBar`, `ZoomBadge`, `Bookmark`, `Shields`, `Menu`).
    AddressBar,
    /// Optional bookmarks bar (`Ctrl+Shift+B`); skipped when closed.
    BookmarksBar,
    /// Optional collapsible sidebar (`Ctrl+Shift+E`); skipped when closed.
    Sidebar,
    /// Active web document content viewport.
    #[default]
    WebContent,
    /// Optional docked Developer Tools drawer (`F12`); skipped when closed.
    DevTools,
}

impl FocusZone {
    /// All focus zones in canonical `F6` cycle order.
    pub const ALL: [Self; 6] = [
        Self::TabStrip,
        Self::AddressBar,
        Self::BookmarksBar,
        Self::Sidebar,
        Self::WebContent,
        Self::DevTools,
    ];

    /// Human-readable name announced to screen readers / UIA.
    pub const fn label(self) -> &'static str {
        match self {
            Self::TabStrip => "Tab Strip",
            Self::AddressBar => "Address Bar",
            Self::BookmarksBar => "Bookmarks Bar",
            Self::Sidebar => "Sidebar",
            Self::WebContent => "Web Content",
            Self::DevTools => "Developer Tools",
        }
    }

    /// Returns whether this zone is currently open/visible and eligible for `F6` traversal.
    pub const fn is_available(
        self,
        bookmarks_open: bool,
        sidebar_open: bool,
        devtools_open: bool,
    ) -> bool {
        match self {
            Self::BookmarksBar => bookmarks_open,
            Self::Sidebar => sidebar_open,
            Self::DevTools => devtools_open,
            Self::TabStrip | Self::AddressBar | Self::WebContent => true,
        }
    }

    /// Advances to the next (or previous) available zone, wrapping cleanly and skipping closed zones.
    #[must_use]
    pub fn step(
        self,
        forward: bool,
        bookmarks_open: bool,
        sidebar_open: bool,
        devtools_open: bool,
    ) -> Self {
        let len = Self::ALL.len();
        let start = Self::ALL.iter().position(|&z| z == self).unwrap_or(0);
        for offset in 1..=len {
            let idx = if forward {
                (start + offset) % len
            } else {
                (start + len - offset) % len
            };
            let cand = Self::ALL[idx];
            if cand.is_available(bookmarks_open, sidebar_open, devtools_open) {
                return cand;
            }
        }
        Self::WebContent
    }
}

/// Maps a Chrome hit target to its owning [`FocusZone`].
fn zone_of_hit(hit: Hit) -> FocusZone {
    match hit {
        Hit::Tab(_) | Hit::TabClose(_) | Hit::NewTab | Hit::TabPrev | Hit::TabNext => {
            FocusZone::TabStrip
        }
        Hit::Saved(_) => FocusZone::BookmarksBar,
        _ => FocusZone::AddressBar,
    }
}

impl BrowserChromeState {
    pub(super) fn shelf_rects(&self, w: f32) -> impl Iterator<Item = UiRect> + '_ {
        self.shelf
            .iter()
            .enumerate()
            .map(|(i, _)| {
                UiRect::new(
                    SPACE_8 + i as f32 * 156.,
                    DEFAULT_CHROME_HEIGHT,
                    152.,
                    BOOKMARKS_BAR_HEIGHT,
                )
            })
            .take_while(move |r| r.x + r.w < w)
    }
    pub(super) fn find_next_rect(l: &ChromeLayout) -> UiRect {
        UiRect::new(l.find_close.x - 34., l.find_close.y, 30., 30.)
    }
    fn hero_top(&self, h: f32) -> f32 {
        self.height + ((h - self.height - 290.) * 0.4).max(16.)
    }
    pub(super) fn search_rect(&self, w: f32, h: f32) -> UiRect {
        let sw = (w - 48.).min(580.);
        UiRect::new((w - sw) * 0.5, self.hero_top(h) + 104., sw, 48.)
    }
    pub(super) fn tile_rects(&self, w: f32, h: f32) -> impl Iterator<Item = (usize, UiRect)> {
        let s = self.search_rect(w, h);
        let n = DEFAULT_NTP_SHORTCUTS.len();
        let cols = (((w - SPACE_24) / 84.) as usize).clamp(1, n);
        (0..n)
            .map(move |i| {
                let count = cols.min(n - i / cols * cols);
                (
                    i,
                    UiRect::new(
                        (w - count as f32 * 84.) * 0.5 + 2. + (i % cols) as f32 * 84.,
                        s.y + 76. + (i / cols) as f32 * 84.,
                        80.,
                        80.,
                    ),
                )
            })
            .take_while(move |(_, r)| r.y + r.h <= h)
    }
    fn paint_home(&self, c: &mut Canvas<'_>, w: f32, h: f32) {
        let p = c.p;
        c.rect(UiRect::new(0., self.height, w, h - self.height), p.bg);
        let y = self.hero_top(h);
        c.round(
            UiRect::new(w / 2. - 40., y - 4., 80., 80.),
            SPACE_20,
            p.surface,
        );
        c.mark(UiRect::new(w / 2. - 32., y + SPACE_4, 64., 64.));
        if self.ntp.show_clock {
            let clk = ntp::current_clock_hhmm();
            c.center(
                &clk,
                UiRect::new(w * 0.5 - 80., self.height + 12., 160., 22.),
                TOOLTIP_TEXT,
                REGULAR,
                p.muted,
            );
        }
        if self.active_tab_is_private {
            let pr = UiRect::new(w * 0.5 - 170., self.height + 36., 340., 26.);
            c.round(pr, RADIUS_SM, p.selected);
            c.center(
                "Private Window · Zero history & cookies saved",
                pr,
                TOOLTIP_TEXT,
                SEMIBOLD,
                p.accent,
            );
        } else if self.ntp.show_stats {
            let sw = (w - 48.).min(420.);
            let sr = UiRect::new((w - sw) * 0.5, (self.height + 38.).min(y - 42.), sw, 30.);
            if sr.y + sr.h <= y - 6. {
                c.round(sr, RADIUS_MD, p.surface);
                let txt = format!(
                    "Session blocked: {}   ·   This site: {}   ·   Rules: {}",
                    self.shields_panel.session_blocked_count,
                    self.shields_panel.site_blocked_count,
                    self.shields_panel.active_rules
                );
                c.center(&txt, sr, TOOLTIP_TEXT, SEMIBOLD, p.accent);
            }
        }
        let r = self.search_rect(w, h);
        c.round(r, RADIUS_LG, p.border);
        c.round(
            UiRect::new(r.x + 1., r.y + 1., r.w - 2., r.h - 2.),
            RADIUS_LG - 1.,
            if self.hovered == Some(Hit::Search) {
                p.hover
            } else {
                p.surface
            },
        );
        c.icon(
            Icon::Search,
            UiRect::new(r.x + 10., r.y, 32., r.h),
            p.secondary,
        );
        c.text(
            "Search or enter address",
            UiRect::new(r.x + 50., r.y, r.w - 125., r.h),
            15.,
            REGULAR,
            p.secondary,
        );
        c.center(
            "Ctrl+L",
            UiRect::new(r.x + r.w - 70., r.y, 64., r.h),
            MENU_TEXT,
            REGULAR,
            p.muted,
        );
        for (i, tile) in self.tile_rects(w, h) {
            let s = &DEFAULT_NTP_SHORTCUTS[i];
            if self.hovered == Some(Hit::NtpShortcut(i)) {
                c.round(tile, RADIUS_MD, p.hover);
            }
            let badge = UiRect::new(tile.x + 20., tile.y + 5., 40., 40.);
            c.round(badge, RADIUS_LG, p.selected);
            c.center(s.badge, badge, 18., SEMIBOLD, p.accent);
            c.center(
                s.label,
                UiRect::new(tile.x, tile.y + 46., tile.w, 26.),
                MENU_TEXT,
                REGULAR,
                p.secondary,
            );
        }
    }
    fn controls(&self, w: f32, h: f32) -> Vec<(Hit, UiRect)> {
        let l = self.layout_for_viewport(w, h);
        let sp = l.shields_panel;
        if self.shields_panel.open {
            let mut items = vec![
                (Hit::ShieldsAdblockToggle, sp.adblock_toggle),
                (Hit::ShieldsTrackingToggle, sp.tracking_toggle),
                (Hit::ShieldsCosmeticToggle, sp.cosmetic_toggle),
                (Hit::ShieldsRefreshLists, sp.refresh_button),
            ];
            if !self.shields_panel.site_host.is_empty() {
                items.insert(0, (Hit::ShieldsSiteToggle, sp.site_toggle));
            }
            return items;
        }
        let mut items = Vec::new();
        for (i, (r, x)) in l.tabs.iter().copied().enumerate() {
            if r.w > 0. {
                items.push((Hit::Tab(i), r));
                if i == self.active_tab && x.w > 0. {
                    items.push((Hit::TabClose(i), x));
                }
            }
        }
        items.push((Hit::NewTab, l.new_tab));
        if l.tab_prev.w > 0. && self.active_tab > 0 {
            items.push((Hit::TabPrev, l.tab_prev));
        }
        if l.tab_next.w > 0. && self.active_tab + 1 < self.tabs.len() {
            items.push((Hit::TabNext, l.tab_next));
        }
        if self.can_go_back {
            items.push((Hit::Back, l.back));
        }
        if self.can_go_forward {
            items.push((Hit::Forward, l.forward));
        }
        if !self.is_new_tab {
            items.push((Hit::ReloadOrStop, l.reload));
        }
        items.push((Hit::AddressBar, l.address_bar));
        if l.zoom_badge.w > 0. {
            items.push((Hit::ZoomBadge, l.zoom_badge));
        }
        if !self.is_new_tab {
            items.push((Hit::BookmarkToggle, l.bookmark));
        }
        items.extend([
            (Hit::ShieldButton, l.shield_button),
            (Hit::MenuButton, l.menu_button),
        ]);
        if self.find_bar_open {
            items.extend([
                (Hit::FindNext, Self::find_next_rect(&l)),
                (Hit::FindClose, l.find_close),
            ]);
        }
        if self.show_bookmarks_bar {
            items.extend(
                self.shelf_rects(w)
                    .enumerate()
                    .map(|(i, r)| (Hit::Saved(i), r)),
            );
        }
        if self.is_new_tab {
            items.push((Hit::Search, self.search_rect(w, h)));
            items.extend(self.tile_rects(w, h).map(|(i, r)| (Hit::NtpShortcut(i), r)));
        }
        items
    }
    pub(crate) fn move_focus(&mut self, forward: bool, w: f32, h: f32) {
        let items = self.controls(w, h);
        if items.is_empty() {
            return;
        }
        let n = items.len();
        let active = if self.address_focused {
            Some(Hit::AddressBar)
        } else {
            self.keyboard_focus
        };
        let idx = items.iter().position(|(hit, _)| Some(*hit) == active);
        self.address_focused = false;
        self.dismiss_suggestions();
        let next = if forward {
            idx.map_or(0, |i| (i + 1) % n)
        } else {
            (idx.unwrap_or(0) + n - 1) % n
        };
        self.keyboard_focus = Some(items[next].0);
        self.focus_zone = zone_of_hit(items[next].0);
    }

    /// Moves keyboard focus with `Tab` / `Shift+Tab` inside the active [`FocusZone`].
    /// Falls back to full control list when the zone contains no discrete Chrome controls.
    pub(crate) fn move_focus_in_zone(&mut self, forward: bool, w: f32, h: f32) {
        let target_zone = self.focus_zone;
        let zone_items: Vec<(Hit, UiRect)> = self
            .controls(w, h)
            .into_iter()
            .filter(|(hit, _)| zone_of_hit(*hit) == target_zone)
            .collect();
        if zone_items.is_empty() {
            self.move_focus(forward, w, h);
            return;
        }
        let n = zone_items.len();
        let active = if self.address_focused {
            Some(Hit::AddressBar)
        } else {
            self.keyboard_focus
        };
        let idx = zone_items.iter().position(|(hit, _)| Some(*hit) == active);
        let next = if forward {
            idx.map_or(0, |i| (i + 1) % n)
        } else {
            (idx.unwrap_or(0) + n - 1) % n
        };
        let chosen = zone_items[next].0;
        self.dismiss_suggestions();
        if chosen == Hit::AddressBar {
            self.focus_address_bar();
        } else {
            self.address_focused = false;
            self.keyboard_focus = Some(chosen);
        }
    }

    /// Cycles [`FocusZone`] with `F6` / `Shift+F6`, skipping closed zones, and sets initial focus.
    pub fn cycle_focus_zone(&mut self, forward: bool, devtools_open: bool, w: f32, h: f32) -> FocusZone {
        let next = self.focus_zone.step(
            forward,
            self.show_bookmarks_bar,
            self.sidebar.open,
            devtools_open,
        );
        self.focus_zone = next;
        self.dismiss_suggestions();
        self.settings_input_focused = false;
        match next {
            FocusZone::AddressBar => {
                self.focus_address_bar();
            }
            FocusZone::TabStrip => {
                self.address_focused = false;
                let items = self.controls(w, h);
                self.keyboard_focus = items
                    .into_iter()
                    .find(|(hit, _)| zone_of_hit(*hit) == FocusZone::TabStrip)
                    .map(|(hit, _)| hit);
            }
            FocusZone::BookmarksBar => {
                self.address_focused = false;
                let items = self.controls(w, h);
                self.keyboard_focus = items
                    .into_iter()
                    .find(|(hit, _)| zone_of_hit(*hit) == FocusZone::BookmarksBar)
                    .map(|(hit, _)| hit);
            }
            FocusZone::Sidebar | FocusZone::WebContent | FocusZone::DevTools => {
                self.address_focused = false;
                self.keyboard_focus = None;
            }
        }
        next
    }

    fn focused_rect(&self, w: f32, h: f32) -> Option<UiRect> {
        let focus = self.keyboard_focus?;
        self.controls(w, h)
            .into_iter()
            .find_map(|(hit, r)| (hit == focus).then_some(r))
    }

    /// Public helper exposing the active 2px focus ring rectangle (if a Chrome control is focused).
    pub fn focus_ring_rect(&self, w: f32, h: f32) -> Option<UiRect> {
        if let Some(r) = self.focused_rect(w, h) {
            return Some(r);
        }
        if self.address_focused {
            return Some(self.layout_for_viewport(w, h).address_bar);
        }
        if self.focus_zone == FocusZone::Sidebar && self.sidebar.open && !self.is_fullscreen {
            return Some(self.sidebar.bounds(w, h, self.height));
        }
        None
    }
    pub(crate) fn activate_focus(&mut self, w: f32, h: f32) -> Option<ChromeAction> {
        let r = self.focused_rect(w, h)?;
        self.handle_click(w, h, r.x + r.w / 2., r.y + r.h / 2.)
    }
    /// Human-readable labels shared by hover help and keyboard navigation.
    pub fn control_name(&self, hit: Hit) -> &str {
        match hit {
            Hit::Tab(i) => self.tabs.get(i).map_or("Tab", |t| &t.title),
            Hit::TabClose(_) => "Close tab",
            Hit::NewTab => "New tab  Ctrl+T",
            Hit::TabPrev => "Previous tab",
            Hit::TabNext => "Next tab",
            Hit::WinMinimize => "Minimize",
            Hit::WinMaximize => {
                if self.is_maximized {
                    "Restore"
                } else {
                    "Maximize"
                }
            }
            Hit::WinClose => "Close window",
            Hit::Back => "Back  Alt+Left",
            Hit::Forward => "Forward  Alt+Right",
            Hit::ReloadOrStop => {
                if self.is_loading {
                    "Stop  Esc"
                } else {
                    "Reload  Ctrl+R"
                }
            }
            Hit::MenuButton => "Helix menu  F10",
            Hit::ShieldButton => "Helix Shields  Alt+S",
            Hit::BookmarkToggle => {
                if self.is_bookmarked {
                    "Remove bookmark  Ctrl+D"
                } else {
                    "Bookmark page  Ctrl+D"
                }
            }
            Hit::ZoomBadge => "Reset zoom  Ctrl+0",
            Hit::FindClose => "Close find",
            Hit::FindNext => "Find next",
            Hit::ShieldsSiteToggle => "Protection for this site",
            Hit::ShieldsCosmeticToggle => "Cosmetic filters",
            Hit::ShieldsAdblockToggle => "Block ads",
            Hit::ShieldsTrackingToggle => "Block trackers",
            Hit::ShieldsRefreshLists => "Refresh lists",
            Hit::AddressBar | Hit::Search => "Search or enter address",
            Hit::NtpShortcut(i) => DEFAULT_NTP_SHORTCUTS.get(i).map_or("", |t| t.label),
            Hit::Saved(i) => self.shelf.get(i).map_or("", |(_, u)| u),
            _ => "",
        }
    }
    fn tip(&self, w: f32, h: f32) -> Option<(UiRect, &str)> {
        if !self.tooltip || self.overlay != ActiveOverlay::None || self.address_focused {
            return None;
        }
        let hit = self.hovered?;
        if matches!(hit, Hit::AddressBar | Hit::Search | Hit::NtpShortcut(_)) {
            return None;
        }
        let name = self.control_name(hit);
        if name.is_empty() {
            return None;
        }
        let width = (measure(name, TOOLTIP_TEXT, MEDIUM) + 24.)
            .min(320.)
            .min(w - 8.);
        let x = self
            .controls(w, h)
            .into_iter()
            .find_map(|(k, r)| (k == hit).then_some(r.x))
            .unwrap_or(w - width - 8.);
        Some((
            UiRect::new(
                x.min(w - width - 4.).max(4.),
                (self.height + 3.).min(h - 30.),
                width,
                28.,
            ),
            name,
        ))
    }
    pub(crate) fn popup(&self, w: f32, h: f32) -> Option<UiRect> {
        if self.simple_dialog.open {
            return Some(UiRect::new(0., 0., w, h));
        }
        if self.context_menu.open {
            return Some(self.context_menu.bounds(w, h));
        }
        if self.select_dropdown.open {
            return Some(self.select_dropdown.bounds(w, h));
        }
        if self.color_picker.open {
            return Some(self.color_picker.bounds(w, h));
        }
        if self.sidebar.open && !self.is_fullscreen {
            return Some(UiRect::new(0., 0., w, h));
        }
        if self.web_tooltip.text.is_some() || self.hover_url.is_some() {
            return Some(UiRect::new(0., 0., w, h));
        }
        match self.overlay {
            ActiveOverlay::MainMenu => Some(self.panel.rect(w, h)),
            ActiveOverlay::Suggestions => Some(self.suggestion_rect(w, h)),
            ActiveOverlay::ShieldsPanel => Some(self.shields_panel_rect(w, h)),
            _ => self.tip(w, h).map(|(r, _)| r),
        }
    }
    fn extras(&self, c: &mut Canvas<'_>, l: &ChromeLayout, w: f32) {
        let p = c.p;
        if self.height > DEFAULT_CHROME_HEIGHT {
            c.rect(
                UiRect::new(
                    0.,
                    DEFAULT_CHROME_HEIGHT,
                    w,
                    self.height - DEFAULT_CHROME_HEIGHT,
                ),
                p.bar,
            );
        }
        if self.show_bookmarks_bar {
            if self.shelf.is_empty() {
                c.text(
                    "Press Ctrl+D to save a page",
                    UiRect::new(16., DEFAULT_CHROME_HEIGHT, w - 32., BOOKMARKS_BAR_HEIGHT),
                    MENU_TEXT,
                    REGULAR,
                    p.secondary,
                );
            }
            for (i, r) in self.shelf_rects(w).enumerate() {
                if self.hovered == Some(Hit::Saved(i)) {
                    c.round(r, RADIUS_SM, p.hover);
                }
                c.icon(Icon::Bookmark, UiRect::new(r.x, r.y, 26., r.h), p.accent);
                c.text(
                    &self.shelf[i].0,
                    UiRect::new(r.x + 28., r.y, r.w - 30., r.h),
                    MENU_TEXT,
                    REGULAR,
                    p.text,
                );
            }
        }
        if self.find_bar_open {
            let y = self.height - FIND_BAR_HEIGHT;
            let r = UiRect::new(10., y, w - 20., FIND_BAR_HEIGHT);
            c.icon(Icon::Search, UiRect::new(8., y, 32., r.h), p.accent);
            let pre = self.find_preedit.as_deref().unwrap_or("");
            let empty = self.find_query.is_empty() && pre.is_empty();
            let display_find = if pre.is_empty() {
                self.find_query.clone()
            } else {
                format!("{}{pre}", self.find_query)
            };
            c.text(
                if empty { "Find in page" } else { &display_find },
                UiRect::new(46., y, w - 232., r.h),
                BODY_TEXT,
                REGULAR,
                if empty { p.secondary } else { p.text },
            );
            if !pre.is_empty() {
                let base_w = measure(&self.find_query, BODY_TEXT, REGULAR);
                let pre_w = measure(pre, BODY_TEXT, REGULAR).max(2.0);
                c.rect(
                    UiRect::new(46. + base_w, y + r.h - 7., pre_w, 1.5),
                    p.accent,
                );
            }
            c.text(
                &self.find_status,
                UiRect::new(w - 176., y, 104., r.h),
                MENU_TEXT,
                REGULAR,
                p.secondary,
            );
            c.icon(Icon::ChevronDown, Self::find_next_rect(l), p.text);
            c.icon(Icon::Close, l.find_close, p.text);
        }
    }
}

/// Render a complete RGBA8 frame for software presentation and screenshot tests.
pub fn rasterize_chrome_rgba(s: &BrowserChromeState, pw: u32, ph: u32, scale: f32) -> Vec<u8> {
    let mut pixels = vec![];
    s.render_into(&mut pixels, pw, ph, scale, false);
    pixels
}
impl BrowserChromeState {
    pub(crate) fn render_into(
        &self,
        out: &mut Vec<u8>,
        pw: u32,
        ph: u32,
        scale: f32,
        strip_only: bool,
    ) {
        let scale = scale.max(0.5);
        let (w, h) = (pw as f32 / scale, ph as f32 / scale);
        let bh = if strip_only {
            ph.min((self.height * scale).round() as u32)
        } else {
            ph
        };
        out.resize(pw as usize * bh as usize * 4, 0);
        out.fill(0);
        if pw == 0 || bh == 0 {
            return;
        }
        let l = self.layout_for_viewport(w, h);
        let mut c = Canvas::new(out, pw, bh, scale, self.light);
        let p = c.p;
        if self.is_new_tab && !self.is_fullscreen {
            self.paint_home(&mut c, w, h);
        }
        if self.is_fullscreen {
            return;
        }
        strip::paint(&mut c, self, &l);
        nav::paint(&mut c, self, &l);
        self.extras(&mut c, &l, w);
        shields::paint(&mut c, self, &l);
        if self.overlay == ActiveOverlay::MainMenu {
            self.panel.paint(&mut c, w, h, self.hovered);
        }
        nav::paint_suggestions(&mut c, self, w, h);
        if let Some(r) = self.focused_rect(w, h) {
            for edge in [
                UiRect::new(r.x, r.y, r.w, 2.),
                UiRect::new(r.x, r.y + r.h - 2., r.w, 2.),
                UiRect::new(r.x, r.y, 2., r.h),
                UiRect::new(r.x + r.w - 2., r.y, 2., r.h),
            ] {
                c.rect(edge, p.accent);
            }
        }
        if let Some((r, name)) = self.tip(w, h) {
            c.rect(r, p.border);
            let box_rect = UiRect::new(r.x + 1., r.y + 1., r.w - 2., r.h - 2.);
            c.rect(box_rect, p.elevated);
            c.center(name, box_rect, TOOLTIP_TEXT, MEDIUM, p.text);
        }
        if self.sidebar.open && !self.is_fullscreen {
            self.sidebar.paint_snapshot(
                &mut c,
                w,
                h,
                self.height,
                self.shields_panel.session_blocked_count,
            );
            if self.focus_zone == FocusZone::Sidebar {
                let sb = self.sidebar.bounds(w, h, self.height);
                for edge in [
                    UiRect::new(sb.x, sb.y, sb.w, 2.),
                    UiRect::new(sb.x, sb.y + sb.h - 2., sb.w, 2.),
                    UiRect::new(sb.x, sb.y, 2., sb.h),
                    UiRect::new(sb.x + sb.w - 2., sb.y, 2., sb.h),
                ] {
                    c.rect(edge, p.accent);
                }
            }
        }
        if let Some(ref url) = self.hover_url {
            if !url.is_empty() && !self.is_new_tab {
                let display: String = url.chars().take(96).collect();
                let pw = (measure(&display, TOOLTIP_TEXT, REGULAR) + 18.).min((w - 16.).max(80.));
                let pill = UiRect::new(6., (h - 28.).max(self.height), pw, 22.);
                c.round(pill, RADIUS_SM, p.border);
                c.round(
                    UiRect::new(pill.x + 1., pill.y + 1., pill.w - 2., pill.h - 2.),
                    RADIUS_SM,
                    p.elevated,
                );
                c.text(
                    &display,
                    UiRect::new(pill.x + 8., pill.y, pill.w - 16., pill.h),
                    TOOLTIP_TEXT,
                    REGULAR,
                    p.secondary,
                );
            }
        }
        self.web_tooltip.paint(&mut c, w, h);
        self.color_picker.paint(&mut c, w, h);
        self.select_dropdown.paint(&mut c, w, h);
        self.context_menu.paint(&mut c, w, h);
        self.simple_dialog.paint(&mut c, w, h);
    }
}
