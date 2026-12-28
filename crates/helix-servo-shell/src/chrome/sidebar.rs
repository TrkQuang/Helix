//! Collapsible Helix Purple sidebar with 5 real panels:
//! Bookmarks, History, Downloads, Reading List, and Shields Stats.
//!
//! Strictly `#![forbid(unsafe_code)]`, zero placeholders.

use super::design::{
    Canvas, BODY_TEXT, MENU_TEXT, RADIUS_MD, RADIUS_SM, REGULAR, SEMIBOLD, TOOLTIP_TEXT,
};
use super::UiRect;
use crate::user_data::UserProfileStore;

/// Default logical width of the expanded sidebar.
pub const SIDEBAR_WIDTH: f32 = 276.0;
/// Logical width of the icon rail inside the sidebar.
pub const SIDEBAR_RAIL_WIDTH: f32 = 40.0;

/// Which edge of the window hosts the sidebar.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SidebarSide {
    /// Docked on the left edge (Brave default).
    #[default]
    Left,
    /// Docked on the right edge.
    Right,
}

/// Active panel tab inside the sidebar.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SidebarTab {
    /// Saved bookmarks (with folders).
    #[default]
    Bookmarks,
    /// Browsing history.
    History,
    /// Tracked downloads.
    Downloads,
    /// Reading list items.
    ReadingList,
    /// Live Helix Shields statistics.
    ShieldsStats,
}

impl SidebarTab {
    /// All 5 real sidebar panels in rail order.
    pub const ALL: [Self; 5] = [
        Self::Bookmarks,
        Self::History,
        Self::Downloads,
        Self::ReadingList,
        Self::ShieldsStats,
    ];

    /// Short title shown in the sidebar header.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Bookmarks => "Bookmarks",
            Self::History => "History",
            Self::Downloads => "Downloads",
            Self::ReadingList => "Reading List",
            Self::ShieldsStats => "Shields Stats",
        }
    }

    /// Compact single-glyph badge for the icon rail.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Bookmarks => "B",
            Self::History => "H",
            Self::Downloads => "D",
            Self::ReadingList => "R",
            Self::ShieldsStats => "S",
        }
    }
}

/// Action emitted when clicking inside the sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidebarAction {
    /// Switched to a different rail tab.
    SwitchTab(SidebarTab),
    /// User clicked a bookmark, history entry, or reading list URL.
    Navigate(String),
    /// User clicked the close button.
    Close,
    /// Consumed click with no navigation.
    RedrawOnly,
}

/// State of the collapsible sidebar.
#[derive(Clone, Debug, Default)]
pub struct SidebarState {
    /// True when visible.
    pub open: bool,
    /// Active edge (`Left` or `Right`).
    pub side: SidebarSide,
    /// Selected panel tab.
    pub active_tab: SidebarTab,
    /// Scroll offset in rows.
    pub scroll: usize,
    /// Snapshot of `(title, url_or_meta)` rows synced from [`UserProfileStore`] for painting.
    pub snapshot_rows: Vec<(String, String)>,
    /// Lifetime Shields stats snapshot for painting (`total_blocked`, `est_bytes_saved`, `est_time_saved_ms`).
    pub snapshot_shields: (u64, u64, u64),
}

impl SidebarState {
    /// Toggles sidebar visibility.
    pub fn toggle(&mut self) -> bool {
        self.open = !self.open;
        self.open
    }

    /// Refreshes cached display rows from `profile` so `render_into` stays decoupled.
    pub fn sync_from_profile(&mut self, profile: &UserProfileStore) {
        self.snapshot_rows.clear();
        match self.active_tab {
            SidebarTab::Bookmarks => {
                for b in profile.bookmarks.list().iter().rev().take(200) {
                    self.snapshot_rows.push((b.title.clone(), b.url.clone()));
                }
            }
            SidebarTab::History => {
                for h in profile.history.list().iter().rev().take(200) {
                    self.snapshot_rows.push((h.title.clone(), h.url.clone()));
                }
            }
            SidebarTab::Downloads => {
                for d in profile.downloads.list().iter().rev().take(200) {
                    self.snapshot_rows.push((
                        format!("{} ({})", d.filename, d.state.label()),
                        d.url.clone(),
                    ));
                }
            }
            SidebarTab::ReadingList => {
                for r in profile.reading_list.list().iter().rev().take(200) {
                    let mark = if r.read { "✓ " } else { "• " };
                    self.snapshot_rows
                        .push((format!("{mark}{}", r.title), r.url.clone()));
                }
            }
            SidebarTab::ShieldsStats => {}
        }
        self.snapshot_shields = (
            profile.shields_stats.total_blocked,
            profile.shields_stats.est_bytes_saved,
            profile.shields_stats.est_time_saved_ms,
        );
    }

    /// Logical width reserved from web content (`0.0` when closed).
    pub const fn reserved_width(&self) -> f32 {
        if self.open {
            SIDEBAR_WIDTH
        } else {
            0.0
        }
    }

    /// Computes outer sidebar rect inside `(win_w, win_h)` below `chrome_h`.
    pub fn bounds(&self, win_w: f32, win_h: f32, chrome_h: f32) -> UiRect {
        let w = SIDEBAR_WIDTH.min((win_w * 0.45).max(160.0));
        let x = match self.side {
            SidebarSide::Left => 0.0,
            SidebarSide::Right => (win_w - w).max(0.0),
        };
        UiRect::new(x, chrome_h, w, (win_h - chrome_h).max(0.0))
    }

    /// Handles pointer click; returns `Some(action)` if consumed.
    pub fn on_click(
        &mut self,
        win_w: f32,
        win_h: f32,
        chrome_h: f32,
        px: f32,
        py: f32,
        profile: &UserProfileStore,
    ) -> Option<SidebarAction> {
        if !self.open {
            return None;
        }
        let b = self.bounds(win_w, win_h, chrome_h);
        if !b.contains(px, py) {
            return None;
        }
        let rail_x = match self.side {
            SidebarSide::Left => b.x,
            SidebarSide::Right => b.x + b.w - SIDEBAR_RAIL_WIDTH,
        };
        if px >= rail_x && px < rail_x + SIDEBAR_RAIL_WIDTH {
            let idx = ((py - b.y - 10.0) / 38.0) as isize;
            if idx >= 0 && (idx as usize) < SidebarTab::ALL.len() {
                let tab = SidebarTab::ALL[idx as usize];
                self.active_tab = tab;
                self.scroll = 0;
                return Some(SidebarAction::SwitchTab(tab));
            }
            return Some(SidebarAction::RedrawOnly);
        }
        // Content header close button
        let close_r = UiRect::new(b.x + b.w - 30.0, b.y + 8.0, 24.0, 24.0);
        if close_r.contains(px, py) {
            self.open = false;
            return Some(SidebarAction::Close);
        }
        let body_y = b.y + 44.0;
        if py >= body_y {
            let row = self.scroll + ((py - body_y) / 32.0) as usize;
            let url = match self.active_tab {
                SidebarTab::Bookmarks => profile
                    .bookmarks
                    .list()
                    .iter()
                    .rev()
                    .nth(row)
                    .map(|x| x.url.clone()),
                SidebarTab::History => profile
                    .history
                    .list()
                    .iter()
                    .rev()
                    .nth(row)
                    .map(|x| x.url.clone()),
                SidebarTab::ReadingList => profile
                    .reading_list
                    .list()
                    .iter()
                    .rev()
                    .nth(row)
                    .map(|x| x.url.clone()),
                SidebarTab::Downloads | SidebarTab::ShieldsStats => None,
            };
            if let Some(u) = url {
                return Some(SidebarAction::Navigate(u));
            }
        }
        Some(SidebarAction::RedrawOnly)
    }

    /// Paints the sidebar from its synced snapshot rows.
    pub(crate) fn paint_snapshot(
        &self,
        c: &mut Canvas<'_>,
        win_w: f32,
        win_h: f32,
        chrome_h: f32,
        session_blocked: u64,
    ) {
        if !self.open {
            return;
        }
        let p = c.p;
        let b = self.bounds(win_w, win_h, chrome_h);
        c.rect(b, p.surface);
        let (rail_x, content_x) = match self.side {
            SidebarSide::Left => (b.x, b.x + SIDEBAR_RAIL_WIDTH),
            SidebarSide::Right => (b.x + b.w - SIDEBAR_RAIL_WIDTH, b.x),
        };
        let content_w = (b.w - SIDEBAR_RAIL_WIDTH).max(0.0);
        c.rect(UiRect::new(rail_x, b.y, SIDEBAR_RAIL_WIDTH, b.h), p.bg);
        for (i, tab) in SidebarTab::ALL.iter().enumerate() {
            let btn = UiRect::new(rail_x + 5.0, b.y + 10.0 + i as f32 * 38.0, 30.0, 30.0);
            let active = *tab == self.active_tab;
            if active {
                c.round(btn, RADIUS_SM, p.selected);
            }
            c.center(
                tab.badge(),
                btn,
                MENU_TEXT,
                SEMIBOLD,
                if active { p.accent } else { p.secondary },
            );
        }
        c.rect(
            UiRect::new(
                match self.side {
                    SidebarSide::Left => b.x + b.w - 1.0,
                    SidebarSide::Right => b.x,
                },
                b.y,
                1.0,
                b.h,
            ),
            p.border,
        );
        c.text(
            self.active_tab.title(),
            UiRect::new(
                content_x + 12.0,
                b.y + 8.0,
                (content_w - 48.0).max(0.0),
                28.0,
            ),
            BODY_TEXT,
            SEMIBOLD,
            p.text,
        );
        c.center(
            "×",
            UiRect::new(b.x + b.w - 30.0, b.y + 8.0, 24.0, 24.0),
            BODY_TEXT,
            REGULAR,
            p.secondary,
        );
        let mut y = b.y + 44.0;
        let max_rows = ((b.h - 48.0).max(0.0) / 32.0) as usize;
        if self.active_tab == SidebarTab::ShieldsStats {
            let card = UiRect::new(content_x + 10.0, y, (content_w - 20.0).max(0.0), 116.0);
            c.round(card, RADIUS_MD, p.elevated);
            let (total, saved_b, saved_ms) = self.snapshot_shields;
            let saved_mb = saved_b as f64 / (1024.0 * 1024.0);
            let saved_s = saved_ms as f64 / 1000.0;
            c.text(
                &format!("Session blocked: {session_blocked}"),
                UiRect::new(card.x + 12.0, card.y + 12.0, card.w - 24.0, 24.0),
                MENU_TEXT,
                SEMIBOLD,
                p.accent,
            );
            c.text(
                &format!("Lifetime blocked: {total}"),
                UiRect::new(card.x + 12.0, card.y + 40.0, card.w - 24.0, 22.0),
                MENU_TEXT,
                REGULAR,
                p.text,
            );
            c.text(
                &format!("Est. saved: {saved_mb:.1} MiB · {saved_s:.1}s"),
                UiRect::new(card.x + 12.0, card.y + 68.0, card.w - 24.0, 22.0),
                TOOLTIP_TEXT,
                REGULAR,
                p.secondary,
            );
        } else {
            for (title, _url) in self.snapshot_rows.iter().skip(self.scroll).take(max_rows) {
                c.text(
                    title,
                    UiRect::new(content_x + 12.0, y, content_w - 20.0, 28.0),
                    MENU_TEXT,
                    REGULAR,
                    p.text,
                );
                y += 32.0;
            }
        }
    }
}
