//! Isolated Browser Chrome UI state, layout geometry, hit testing, and input handling.
//!
//! Strictly independent of website `Document`/`DOM` so hostile CSS or overflow cannot tamper with it.

use helix_core::{Color, Point, Rect};

use crate::input::{KeyCode, Modifiers};

/// Logical CSS height of the top tab strip.
pub const TAB_BAR_HEIGHT: f32 = 38.0;
/// Logical CSS height of the navigation / omnibox toolbar.
pub const NAV_BAR_HEIGHT: f32 = 44.0;
/// Logical CSS height of the optional bookmarks bar.
pub const BOOKMARKS_BAR_HEIGHT: f32 = 30.0;
/// Default logical CSS height of the isolated Browser Chrome (tab strip + navigation toolbar).
pub const DEFAULT_CHROME_HEIGHT: f32 = TAB_BAR_HEIGHT + NAV_BAR_HEIGHT;
/// Logical CSS width of the docked right sidebar when open.
pub const SIDEBAR_WIDTH: f32 = 280.0;
/// Internal New Tab Page URL.
pub const NEW_TAB_URL: &str = "helix://newtab";
/// Default Vietnamese title for new tabs.
pub const NEW_TAB_TITLE: &str = "Th\u{1ebb} m\u{1edb}i";
/// Default Vietnamese search placeholder on the New Tab Page.
pub const NTP_SEARCH_PLACEHOLDER: &str =
    "H\u{1ecf}i, t\u{00ec}m n\u{1ed9}i dung b\u{1ea5}t k\u{1ef3}...";
/// Default Omnibox placeholder.
pub const OMNIBOX_PLACEHOLDER: &str =
    "T\u{00ec}m ki\u{1ebf}m ho\u{1eb7}c nh\u{1ead}p \u{0111}\u{1ecb}a ch\u{1ec9} web";
/// Number of shortcuts displayed per New Tab Page carousel slide.
pub const SHORTCUTS_PER_PAGE: usize = 7;

/// Design tokens for the dark modern Helix Browser Chrome UI.
pub(crate) mod theme {
    use helix_core::Color;

    pub const TAB_STRIP_BG: Color = Color::rgb(0x18, 0x19, 0x1d);
    pub const TAB_ACTIVE_BG: Color = Color::rgb(0x2e, 0x30, 0x37);
    pub const TAB_HOVER_BG: Color = Color::rgb(0x24, 0x26, 0x2c);
    pub const TAB_DIVIDER: Color = Color::rgb(0x2f, 0x31, 0x39);

    pub const NAV_BAR_BG: Color = Color::rgb(0x2b, 0x2d, 0x33);
    pub const NAV_BAR_BORDER: Color = Color::rgb(0x3a, 0x3c, 0x44);
    pub const BOOKMARKS_BG: Color = Color::rgb(0x25, 0x27, 0x2d);
    pub const BOOKMARKS_BORDER: Color = Color::rgb(0x36, 0x38, 0x42);

    pub const OMNIBOX_BG: Color = Color::rgb(0x1d, 0x1f, 0x24);
    pub const OMNIBOX_BORDER_IDLE: Color = Color::rgb(0x42, 0x45, 0x50);
    pub const OMNIBOX_BORDER_FOCUS: Color = Color::rgb(0x7b, 0x7c, 0xf7);
    pub const OMNIBOX_SELECT: Color = Color::rgb(0x45, 0x47, 0x8a);

    pub const NTP_CANVAS_GRAPHITE: Color = Color::rgb(0x52, 0x54, 0x5c);
    pub const NTP_CANVAS_MIDNIGHT: Color = Color::rgb(0x1e, 0x20, 0x28);
    pub const NTP_CANVAS_SLATE: Color = Color::rgb(0x36, 0x3b, 0x47);
    pub const NTP_TILE_BG: Color = Color::rgb(0x8c, 0x8e, 0x96);
    pub const NTP_TILE_HOVER: Color = Color::rgb(0x9e, 0xa0, 0xa9);
    pub const NTP_SEARCH_BG: Color = Color::rgb(0x1c, 0x1d, 0x21);
    pub const NTP_SEARCH_BORDER: Color = Color::rgb(0x2f, 0x31, 0x39);

    pub const PANEL_BG: Color = Color::rgb(0x22, 0x24, 0x2a);
    pub const PANEL_BORDER: Color = Color::rgb(0x3b, 0x3e, 0x4a);
    pub const PANEL_HOVER: Color = Color::rgb(0x30, 0x33, 0x3d);
    pub const PANEL_ACTIVE: Color = Color::rgb(0x3a, 0x3e, 0x4c);

    pub const ACCENT_INDIGO: Color = Color::rgb(0x7b, 0x7c, 0xf7);
    pub const ACCENT_SHIELD: Color = Color::rgb(0xe8, 0x5d, 0x3f);
    pub const ACCENT_CLOSE_HOVER: Color = Color::rgb(0xc4, 0x2b, 0x1c);
    pub const ACCENT_DANGER_BADGE: Color = Color::rgb(0xe0, 0x3e, 0x2d);
    pub const ACCENT_HTTPS: Color = Color::rgb(0x38, 0xbd, 0x7e);

    pub const TEXT_PRIMARY: Color = Color::rgb(0xec, 0xee, 0xf2);
    pub const TEXT_SECONDARY: Color = Color::rgb(0xa6, 0xaa, 0xb6);
    pub const TEXT_MUTED: Color = Color::rgb(0x74, 0x78, 0x85);
    pub const BUTTON_HOVER: Color = Color::rgb(0x3b, 0x3e, 0x47);
}

/// Lightweight tab metadata mirrored into [`BrowserChromeState`] for rendering and hit testing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabUiInfo {
    /// Stable tab identifier.
    pub id: u64,
    /// Display title shown inside the tab pill.
    pub title: String,
    /// Current URL string.
    pub url: String,
    /// True while navigating/loading resources.
    pub is_loading: bool,
    /// True when showing the internal New Tab Page.
    pub is_new_tab: bool,
    /// Accent color for the tab favicon badge.
    pub accent: Color,
    /// Short 1-character glyph/label drawn inside the tab favicon badge.
    pub badge: String,
}

/// Saved bookmark entry shown in the Bookmarks Bar and Sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookmarkItem {
    /// Display title.
    pub title: String,
    /// Target URL.
    pub url: String,
    /// Accent color dot.
    pub accent: Color,
}

/// Quick-launch shortcut tile rendered on the New Tab Page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutItem {
    /// Label beneath the tile.
    pub label: String,
    /// Destination URL.
    pub url: String,
    /// Short glyph/initials drawn inside the inner icon badge.
    pub badge: String,
    /// Inner icon background color.
    pub badge_bg: Color,
    /// Inner icon text color.
    pub badge_fg: Color,
    /// Optional notification count pill (e.g. `"5+"`).
    pub count_badge: Option<String>,
}

/// Configurable default search engine for omnibox and NTP queries.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SearchEngine {
    /// `DuckDuckGo` HTML endpoint (lightweight, friendly to minimal engines).
    #[default]
    DuckDuckGo,
    /// Google Search.
    Google,
    /// Brave Search.
    Brave,
}

impl SearchEngine {
    /// Human-readable name displayed in Settings and Omnibox.
    pub const fn name(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Google => "Google",
            Self::Brave => "Brave",
        }
    }

    /// Short single-letter badge shown inside the Omnibox.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "D",
            Self::Google => "G",
            Self::Brave => "B",
        }
    }

    /// Accent color for the Omnibox search badge.
    pub const fn badge_color(self) -> Color {
        match self {
            Self::DuckDuckGo => Color::rgb(0xde, 0x58, 0x33),
            Self::Google => Color::rgb(0x42, 0x85, 0xf4),
            Self::Brave => Color::rgb(0xfb, 0x54, 0x2b),
        }
    }

    /// Builds a percent-encoded search URL for `query`.
    pub fn search_url(self, query: &str) -> String {
        let q = percent_encode_query(query.trim());
        match self {
            Self::DuckDuckGo => format!("https://html.duckduckgo.com/html/?q={q}"),
            Self::Google => format!("https://www.google.com/search?q={q}"),
            Self::Brave => format!("https://search.brave.com/search?q={q}"),
        }
    }
}

/// Configurable New Tab Page background theme.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum NtpTheme {
    /// Neutral warm graphite matching the reference screenshot (`#52545C`).
    #[default]
    Graphite,
    /// Deep dark midnight (`#1E2028`).
    Midnight,
    /// Cool slate (`#363B47`).
    Slate,
}

impl NtpTheme {
    /// Background color for this theme.
    pub const fn canvas_color(self) -> Color {
        match self {
            Self::Graphite => theme::NTP_CANVAS_GRAPHITE,
            Self::Midnight => theme::NTP_CANVAS_MIDNIGHT,
            Self::Slate => theme::NTP_CANVAS_SLATE,
        }
    }

    /// Human-readable label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Graphite => "Graphite",
            Self::Midnight => "Midnight",
            Self::Slate => "Slate",
        }
    }
}

/// Currently open floating Chrome popover menu.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ActiveOverlay {
    /// No floating popover open.
    #[default]
    None,
    /// Tab search / open-tabs list dropdown.
    TabSearch,
    /// Helix Shields & security summary popover.
    Shields,
    /// Main hamburger menu.
    MainMenu,
    /// New Tab Page & browser appearance settings popover.
    Settings,
}

/// Active tab inside the docked right sidebar.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SidebarTab {
    /// Saved bookmarks.
    #[default]
    Bookmarks,
    /// Browsing history.
    History,
    /// Active page & engine info.
    Info,
}

/// Borderless window resize edge directions.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    /// Top edge.
    North,
    /// Bottom edge.
    South,
    /// Left edge.
    West,
    /// Right edge.
    East,
    /// Top-left corner.
    NorthWest,
    /// Top-right corner.
    NorthEast,
    /// Bottom-left corner.
    SouthWest,
    /// Bottom-right corner.
    SouthEast,
}

/// OS window command emitted by frameless Browser Chrome controls.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WindowCommand {
    /// Minimize the OS window.
    Minimize,
    /// Toggle maximized/restored state.
    ToggleMaximize,
    /// Close the OS window and exit.
    Close,
    /// Begin interactive OS window move drag.
    StartDrag,
    /// Begin interactive OS window edge resize.
    StartResize(ResizeEdge),
}

/// Cursor icon hint computed by `BrowserRuntime` for the windowing layer.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CursorHint {
    /// Standard arrow cursor.
    #[default]
    Default,
    /// Interactive pointer hand.
    Pointer,
    /// Text I-beam cursor.
    Text,
    /// Vertical resize cursor.
    ResizeNS,
    /// Horizontal resize cursor.
    ResizeEW,
    /// Diagonal NE-SW resize cursor.
    ResizeNESW,
    /// Diagonal NW-SE resize cursor.
    ResizeNWSE,
}

/// Action identifier for floating overlay items.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OverlayItemId {
    /// Open a tab from Tab Search.
    Tab(usize),
    /// Open a new tab.
    NewTab,
    /// Toggle Bookmarks Bar.
    ToggleBookmarksBar,
    /// Open Bookmarks sidebar.
    OpenBookmarks,
    /// Open History sidebar.
    OpenHistory,
    /// Open Page Info sidebar.
    OpenInfo,
    /// Zoom out.
    ZoomOut,
    /// Reset zoom to 100%.
    ZoomReset,
    /// Zoom in.
    ZoomIn,
    /// Open Settings popover.
    OpenSettings,
    /// Reload active page.
    Reload,
    /// Select search engine.
    SearchEngine(SearchEngine),
    /// Select NTP background theme.
    NtpTheme(NtpTheme),
    /// Toggle NTP shortcuts visibility.
    ToggleShortcuts,
    /// Close overlay or exit app.
    ExitWindow,
}

/// Interactive Browser Chrome / NTP regions hit-tested before Web Content.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ChromeHitTarget {
    /// Tab pill at index `usize`.
    Tab(usize),
    /// Close button inside tab at index `usize`.
    TabClose(usize),
    /// New tab `+` button.
    NewTab,
    /// Tab search chevron `v` button.
    TabSearch,
    /// Frameless window minimize button.
    WinMinimize,
    /// Frameless window maximize/restore button.
    WinMaximize,
    /// Frameless window close button.
    WinClose,
    /// Draggable empty space on the tab strip.
    TabStripEmpty,
    /// Navigate back button.
    Back,
    /// Navigate forward button.
    Forward,
    /// Reload or stop loading button.
    ReloadOrStop,
    /// Bookmark toggle ribbon button.
    BookmarkToggle,
    /// Editable Omnibox URL / search bar.
    AddressBar,
    /// Helix Shield button inside Omnibox right edge.
    ShieldBadge,
    /// Bookmarks Bar visibility toggle icon.
    BookmarksBarToggle,
    /// Docked right Sidebar toggle icon.
    SidebarToggle,
    /// Helix tools / zoom indicator icon.
    ZoomOrTools,
    /// Main hamburger menu icon.
    MainMenu,
    /// Bookmark chip on the optional bookmarks bar.
    BookmarkChip(usize),
    /// Item inside an open floating popover.
    OverlayItem(OverlayItemId),
    /// Background body of an open floating popover (absorbs clicks).
    OverlayPanel,
    /// Tab header button inside the right sidebar.
    SidebarTabBtn(SidebarTab),
    /// Close button inside the right sidebar header.
    SidebarClose,
    /// Clickable entry row inside the right sidebar.
    SidebarEntry(usize),
    /// Background body of the right sidebar (absorbs clicks).
    SidebarPanel,
    /// Quick-launch shortcut tile on the New Tab Page (index into `shortcuts`).
    NtpShortcut(usize),
    /// Pagination dot on the New Tab Page.
    NtpPageDot(usize),
    /// Centered search pill on the New Tab Page.
    NtpSearchBar,
    /// Top-right settings gear button on the New Tab Page.
    NtpSettingsBtn,
    /// Non-interactive toolbar background.
    Background,
}

/// High-level action requested by Browser Chrome or New Tab Page input handling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChromeAction {
    /// Navigate to a user-entered URL or search query from the Omnibox / NTP search bar.
    NavigateInput(String),
    /// Navigate directly to a known URL (shortcut, bookmark, history entry).
    NavigateUrl(String),
    /// Go back one history entry.
    Back,
    /// Go forward one history entry.
    Forward,
    /// Reload active page.
    Reload,
    /// Cancel active load.
    Stop,
    /// Open a new tab showing the New Tab Page.
    NewTab,
    /// Activate the tab at `usize`.
    SelectTab(usize),
    /// Close the tab at `usize`.
    CloseTab(usize),
    /// Bookmark or unbookmark the active URL.
    ToggleBookmark,
    /// Show/hide the bookmarks bar.
    ToggleBookmarksBar,
    /// Show/hide the right sidebar.
    ToggleSidebar,
    /// Switch the right sidebar tab and ensure it is open.
    SetSidebarTab(SidebarTab),
    /// Open or toggle a floating overlay popover.
    ToggleOverlay(ActiveOverlay),
    /// Dismiss any open overlay popover.
    CloseOverlay,
    /// Increase page zoom.
    ZoomIn,
    /// Decrease page zoom.
    ZoomOut,
    /// Reset page zoom to 100%.
    ZoomReset,
    /// Change default search engine.
    SetSearchEngine(SearchEngine),
    /// Change New Tab Page background theme.
    SetNtpTheme(NtpTheme),
    /// Toggle New Tab Page shortcut grid visibility.
    ToggleNtpShortcuts,
    /// Switch active New Tab Page shortcut carousel slide.
    SetNtpPage(usize),
    /// Emit a frameless window management command.
    WindowCmd(WindowCommand),
    /// Only Chrome visual state changed (focus, hover, caret, text).
    RedrawOnly,
}

/// Computed layout geometry for the top tab strip and navigation bar.
#[derive(Clone, Debug)]
pub(crate) struct ChromeLayout {
    pub win_w: f32,
    pub tab_strip: Rect,
    pub nav_bar: Rect,
    pub bookmarks_bar: Option<Rect>,
    pub tabs: Vec<(Rect, Rect)>, // (tab_rect, close_btn_rect)
    pub new_tab_btn: Rect,
    pub tab_search_btn: Rect,
    pub win_min: Rect,
    pub win_max: Rect,
    pub win_close: Rect,
    pub back: Rect,
    pub forward: Rect,
    pub reload: Rect,
    pub bookmark_toggle: Rect,
    pub address_bar: Rect,
    pub shield_badge: Rect,
    pub bookmarks_bar_toggle: Rect,
    pub sidebar_toggle: Rect,
    pub zoom_tools: Rect,
    pub main_menu: Rect,
    pub bookmark_chips: Vec<Rect>,
}

impl ChromeLayout {
    #[allow(clippy::too_many_lines)]
    pub(crate) fn compute(state: &BrowserChromeState, window_w: f32) -> Self {
        let w = window_w.max(320.0);
        let tab_strip = Rect::new(0.0, 0.0, w, TAB_BAR_HEIGHT);
        let nav_bar = Rect::new(0.0, TAB_BAR_HEIGHT, w, NAV_BAR_HEIGHT);

        // Right-aligned window controls on tab strip.
        let ctl_w = 38.0_f32;
        let win_close = Rect::new(w - ctl_w, 0.0, ctl_w, TAB_BAR_HEIGHT);
        let win_max = Rect::new(win_close.origin.x - ctl_w, 0.0, ctl_w, TAB_BAR_HEIGHT);
        let win_min = Rect::new(win_max.origin.x - ctl_w, 0.0, ctl_w, TAB_BAR_HEIGHT);
        let tab_search_btn = Rect::new(win_min.origin.x - 32.0, 6.0, 26.0, 26.0);

        // Tabs flow left-to-right leaving room for `+` and right window controls.
        let tab_area_left = 8.0_f32;
        let tab_area_right = (tab_search_btn.origin.x - 38.0).max(tab_area_left + 80.0);
        let avail_tab_w = (tab_area_right - tab_area_left).max(60.0);
        let tab_count = state.tabs.len().max(1);
        let gap = 4.0_f32;
        let raw_tab_w =
            (avail_tab_w - gap * (tab_count.saturating_sub(1) as f32)) / tab_count as f32;
        let tab_w = raw_tab_w.clamp(68.0, 210.0);
        let mut tabs = Vec::with_capacity(state.tabs.len());
        let mut x = tab_area_left;
        for _ in 0..state.tabs.len() {
            let rect = Rect::new(x, 4.0, tab_w, TAB_BAR_HEIGHT - 8.0);
            let close = Rect::new(rect.right() - 22.0, rect.origin.y + 5.0, 18.0, 20.0);
            tabs.push((rect, close));
            x += tab_w + gap;
        }
        let new_tab_btn = Rect::new(
            (x + 2.0).min(tab_search_btn.origin.x - 30.0),
            6.0,
            26.0,
            26.0,
        );

        // Navigation toolbar row.
        let ny = TAB_BAR_HEIGHT;
        let btn_s = 28.0_f32;
        let by = ny + (NAV_BAR_HEIGHT - btn_s) * 0.5;
        let back = Rect::new(8.0, by, btn_s, btn_s);
        let forward = Rect::new(back.right() + 2.0, by, btn_s, btn_s);
        let reload = Rect::new(forward.right() + 2.0, by, btn_s, btn_s);

        // Bookmark button sits right before the omnibox (matching reference layout).
        let right_icon_gap = 4.0_f32;
        let main_menu = Rect::new(w - 8.0 - btn_s, by, btn_s, btn_s);
        let zoom_tools = Rect::new(
            main_menu.origin.x - right_icon_gap - btn_s,
            by,
            btn_s,
            btn_s,
        );
        let sidebar_toggle = Rect::new(
            zoom_tools.origin.x - right_icon_gap - btn_s,
            by,
            btn_s,
            btn_s,
        );
        let bookmarks_bar_toggle = Rect::new(
            sidebar_toggle.origin.x - right_icon_gap - btn_s,
            by,
            btn_s,
            btn_s,
        );

        let bookmark_toggle = Rect::new(reload.right() + 26.0, by, btn_s, btn_s);
        let addr_x = bookmark_toggle.right() + 6.0;
        let addr_right = (bookmarks_bar_toggle.origin.x - 16.0).max(addr_x + 120.0);
        let addr_h = 30.0_f32;
        let addr_y = ny + (NAV_BAR_HEIGHT - addr_h) * 0.5;
        let address_bar = Rect::new(addr_x, addr_y, (addr_right - addr_x).max(80.0), addr_h);
        let shield_badge = Rect::new(address_bar.right() - 28.0, addr_y + 3.0, 24.0, 24.0);

        // Optional bookmarks bar.
        let (bookmarks_bar, bookmark_chips) = if state.show_bookmarks_bar {
            let b_y = TAB_BAR_HEIGHT + NAV_BAR_HEIGHT;
            let bar = Rect::new(0.0, b_y, w, BOOKMARKS_BAR_HEIGHT);
            let mut chips = Vec::with_capacity(state.bookmarks.len());
            let mut cx = 10.0_f32;
            for bm in &state.bookmarks {
                let chip_w = (bm.title.chars().count() as f32 * 6.8 + 28.0).clamp(64.0, 150.0);
                if cx + chip_w > w - 10.0 {
                    break;
                }
                chips.push(Rect::new(cx, b_y + 4.0, chip_w, BOOKMARKS_BAR_HEIGHT - 8.0));
                cx += chip_w + 6.0;
            }
            (Some(bar), chips)
        } else {
            (None, Vec::new())
        };

        Self {
            win_w: w,
            tab_strip,
            nav_bar,
            bookmarks_bar,
            tabs,
            new_tab_btn,
            tab_search_btn,
            win_min,
            win_max,
            win_close,
            back,
            forward,
            reload,
            bookmark_toggle,
            address_bar,
            shield_badge,
            bookmarks_bar_toggle,
            sidebar_toggle,
            zoom_tools,
            main_menu,
            bookmark_chips,
        }
    }
}

/// Layout geometry for the New Tab Page rendered inside the content viewport.
#[derive(Clone, Debug)]
pub(crate) struct NtpLayout {
    pub settings_btn: Rect,
    pub shortcuts: Vec<(usize, Rect)>, // (global_index, tile_rect)
    pub page_dots: Vec<(usize, Rect)>,
    pub search_bar: Rect,
}

impl NtpLayout {
    pub(crate) fn compute(state: &BrowserChromeState, content_rect: Rect) -> Self {
        let settings_btn = Rect::new(
            content_rect.right() - 40.0,
            content_rect.origin.y + 14.0,
            28.0,
            28.0,
        );
        let tile_s = 56.0_f32;
        let tile_gap = 18.0_f32;
        let page_count = state.ntp_page_count();
        let active_page = state.ntp_page.min(page_count.saturating_sub(1));
        let start = active_page * SHORTCUTS_PER_PAGE;
        let end = (start + SHORTCUTS_PER_PAGE).min(state.shortcuts.len());
        let visible_n = end.saturating_sub(start);

        let mut shortcuts = Vec::new();
        let mut page_dots = Vec::new();

        let top_y = (content_rect.origin.y + 52.0).max(content_rect.origin.y + 24.0);
        let search_y = if state.show_ntp_shortcuts && visible_n > 0 {
            let row_w = visible_n as f32 * tile_s + visible_n.saturating_sub(1) as f32 * tile_gap;
            let row_x = content_rect.origin.x + ((content_rect.size.width - row_w) * 0.5).max(16.0);
            for (slot, global_idx) in (start..end).enumerate() {
                let x = row_x + slot as f32 * (tile_s + tile_gap);
                shortcuts.push((global_idx, Rect::new(x, top_y, tile_s, tile_s)));
            }
            if page_count > 1 {
                let dots_y = top_y + tile_s + 30.0;
                let total_dot_w = 20.0 + (page_count.saturating_sub(1) as f32) * 14.0;
                let mut dx = content_rect.origin.x + (content_rect.size.width - total_dot_w) * 0.5;
                for p in 0..page_count {
                    let dw = if p == active_page { 18.0 } else { 8.0 };
                    page_dots.push((p, Rect::new(dx, dots_y, dw, 10.0)));
                    dx += dw + 8.0;
                }
            }
            top_y + tile_s + 64.0
        } else {
            top_y + 44.0
        };

        let search_w = (content_rect.size.width - 64.0).clamp(220.0, 480.0);
        let search_x = content_rect.origin.x + (content_rect.size.width - search_w) * 0.5;
        let search_bar = Rect::new(search_x, search_y, search_w, 44.0);

        Self {
            settings_btn,
            shortcuts,
            page_dots,
            search_bar,
        }
    }
}

/// Layout geometry for an open floating popover menu.
#[derive(Clone, Debug)]
pub(crate) struct OverlayLayout {
    pub panel: Rect,
    pub items: Vec<(OverlayItemId, Rect, String, bool)>, // (id, rect, label, active)
}

impl OverlayLayout {
    #[allow(clippy::too_many_lines)]
    pub(crate) fn compute(state: &BrowserChromeState, lay: &ChromeLayout) -> Option<Self> {
        let mut rows: Vec<(OverlayItemId, String, bool)> = Vec::new();
        let (anchor_right, anchor_y, panel_w) = match state.overlay {
            ActiveOverlay::None => return None,
            ActiveOverlay::TabSearch => {
                for (idx, t) in state.tabs.iter().enumerate() {
                    let label = if t.title.is_empty() {
                        t.url.clone()
                    } else {
                        t.title.clone()
                    };
                    rows.push((OverlayItemId::Tab(idx), label, idx == state.active_tab));
                }
                rows.push((OverlayItemId::NewTab, format!("+ {NEW_TAB_TITLE}"), false));
                (
                    lay.tab_search_btn.right(),
                    lay.tab_strip.bottom() + 4.0,
                    260.0,
                )
            }
            ActiveOverlay::Shields => {
                rows.push((
                    OverlayItemId::OpenInfo,
                    format!(
                        "HTTPS / Scheme: {}",
                        if state.is_https {
                            "Bao mat"
                        } else if state.is_new_tab {
                            "Trang moi"
                        } else {
                            "Khong ma hoa"
                        }
                    ),
                    state.is_https,
                ));
                rows.push((
                    OverlayItemId::OpenInfo,
                    format!("Tracker blocked: {}", state.blocked_count),
                    false,
                ));
                rows.push((
                    OverlayItemId::ZoomReset,
                    format!("Zoom: {}%", (state.zoom_factor * 100.0).round() as i32),
                    false,
                ));
                (lay.shield_badge.right(), lay.nav_bar.bottom() + 4.0, 250.0)
            }
            ActiveOverlay::MainMenu => {
                rows.push((
                    OverlayItemId::NewTab,
                    format!("New Tab ({NEW_TAB_TITLE})"),
                    false,
                ));
                rows.push((
                    OverlayItemId::ToggleBookmarksBar,
                    if state.show_bookmarks_bar {
                        "Hide Bookmarks Bar"
                    } else {
                        "Show Bookmarks Bar"
                    }
                    .to_owned(),
                    state.show_bookmarks_bar,
                ));
                rows.push((
                    OverlayItemId::OpenBookmarks,
                    String::from("Bookmarks"),
                    false,
                ));
                rows.push((OverlayItemId::OpenHistory, String::from("History"), false));
                rows.push((OverlayItemId::OpenInfo, String::from("Page Info"), false));
                rows.push((
                    OverlayItemId::ZoomOut,
                    format!("Zoom - ({}%)", (state.zoom_factor * 100.0).round() as i32),
                    false,
                ));
                rows.push((OverlayItemId::ZoomIn, String::from("Zoom +"), false));
                rows.push((
                    OverlayItemId::ZoomReset,
                    String::from("Reset Zoom 100%"),
                    false,
                ));
                rows.push((OverlayItemId::Reload, String::from("Reload Page"), false));
                rows.push((OverlayItemId::OpenSettings, String::from("Settings"), false));
                rows.push((OverlayItemId::ExitWindow, String::from("Exit Helix"), false));
                (lay.main_menu.right(), lay.nav_bar.bottom() + 4.0, 236.0)
            }
            ActiveOverlay::Settings => {
                rows.push((
                    OverlayItemId::SearchEngine(SearchEngine::DuckDuckGo),
                    String::from("Search: DuckDuckGo"),
                    state.search_engine == SearchEngine::DuckDuckGo,
                ));
                rows.push((
                    OverlayItemId::SearchEngine(SearchEngine::Google),
                    String::from("Search: Google"),
                    state.search_engine == SearchEngine::Google,
                ));
                rows.push((
                    OverlayItemId::SearchEngine(SearchEngine::Brave),
                    String::from("Search: Brave"),
                    state.search_engine == SearchEngine::Brave,
                ));
                rows.push((
                    OverlayItemId::NtpTheme(NtpTheme::Graphite),
                    String::from("Theme: Graphite"),
                    state.ntp_theme == NtpTheme::Graphite,
                ));
                rows.push((
                    OverlayItemId::NtpTheme(NtpTheme::Midnight),
                    String::from("Theme: Midnight"),
                    state.ntp_theme == NtpTheme::Midnight,
                ));
                rows.push((
                    OverlayItemId::NtpTheme(NtpTheme::Slate),
                    String::from("Theme: Slate"),
                    state.ntp_theme == NtpTheme::Slate,
                ));
                rows.push((
                    OverlayItemId::ToggleShortcuts,
                    if state.show_ntp_shortcuts {
                        "Shortcuts: Shown"
                    } else {
                        "Shortcuts: Hidden"
                    }
                    .to_owned(),
                    state.show_ntp_shortcuts,
                ));
                rows.push((
                    OverlayItemId::ToggleBookmarksBar,
                    if state.show_bookmarks_bar {
                        "Bookmarks Bar: On"
                    } else {
                        "Bookmarks Bar: Off"
                    }
                    .to_owned(),
                    state.show_bookmarks_bar,
                ));
                (lay.win_w - 14.0, lay.nav_bar.bottom() + 12.0, 236.0)
            }
        };

        let header_h = 30.0_f32;
        let row_h = 28.0_f32;
        let pad_y = 6.0_f32;
        let panel_h = header_h + pad_y + rows.len() as f32 * row_h + pad_y;
        let panel_x = (anchor_right - panel_w).clamp(8.0, (lay.win_w - panel_w - 8.0).max(8.0));
        let panel = Rect::new(panel_x, anchor_y, panel_w, panel_h);
        let mut items = Vec::with_capacity(rows.len());
        let mut ry = panel.origin.y + header_h + 2.0;
        for (id, label, active) in rows {
            items.push((
                id,
                Rect::new(panel.origin.x + 6.0, ry, panel_w - 12.0, row_h - 2.0),
                label,
                active,
            ));
            ry += row_h;
        }
        Some(OverlayLayout { panel, items })
    }
}

/// Layout geometry for the docked right sidebar (`Bookmarks | History | Info`).
#[derive(Clone, Debug)]
pub(crate) struct SidebarLayout {
    pub panel: Rect,
    pub close_btn: Rect,
    pub tab_bookmarks: Rect,
    pub tab_history: Rect,
    pub tab_info: Rect,
    pub entries: Vec<(usize, Rect)>,
}

impl SidebarLayout {
    pub(crate) fn compute(
        state: &BrowserChromeState,
        window_w: f32,
        window_h: f32,
        entry_count: usize,
    ) -> Option<Self> {
        if !state.sidebar_open {
            return None;
        }
        let top = state.height;
        let panel_h = (window_h - top).max(80.0);
        let panel_w = SIDEBAR_WIDTH.min((window_w - 120.0).max(180.0));
        let panel = Rect::new(window_w - panel_w, top, panel_w, panel_h);
        let close_btn = Rect::new(panel.right() - 32.0, top + 8.0, 24.0, 24.0);
        let tab_w = (panel_w - 20.0) / 3.0;
        let tab_y = top + 38.0;
        let tab_bookmarks = Rect::new(panel.origin.x + 8.0, tab_y, tab_w, 26.0);
        let tab_history = Rect::new(tab_bookmarks.right() + 2.0, tab_y, tab_w, 26.0);
        let tab_info = Rect::new(tab_history.right() + 2.0, tab_y, tab_w, 26.0);

        let mut entries = Vec::new();
        let mut ey = tab_y + 36.0;
        for idx in 0..entry_count {
            if ey + 34.0 > panel.bottom() - 8.0 {
                break;
            }
            entries.push((
                idx,
                Rect::new(panel.origin.x + 8.0, ey, panel_w - 16.0, 32.0),
            ));
            ey += 36.0;
        }

        Some(Self {
            panel,
            close_btn,
            tab_bookmarks,
            tab_history,
            tab_info,
            entries,
        })
    }
}

/// Default New Tab Page shortcuts matching the reference layout aesthetic with real URLs.
#[allow(clippy::too_many_lines)]
pub fn default_shortcuts() -> Vec<ShortcutItem> {
    vec![
        // Page 1 (7 tiles)
        ShortcutItem {
            label: String::from("Discord"),
            url: String::from("https://discord.com"),
            badge: String::from("D"),
            badge_bg: Color::rgb(0x58, 0x65, 0xf2),
            badge_fg: Color::WHITE,
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("Facebook"),
            url: String::from("https://www.facebook.com"),
            badge: String::from("f"),
            badge_bg: Color::rgb(0x18, 0x77, 0xf2),
            badge_fg: Color::WHITE,
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("ChatGPT"),
            url: String::from("https://chatgpt.com"),
            badge: String::from("G"),
            badge_bg: Color::rgb(0x74, 0x77, 0x82),
            badge_fg: Color::WHITE,
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("GitHub"),
            url: String::from("https://github.com"),
            badge: String::from("GH"),
            badge_bg: Color::rgb(0x24, 0x29, 0x2f),
            badge_fg: Color::WHITE,
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("Zalo"),
            url: String::from("https://chat.zalo.me"),
            badge: String::from("Z"),
            badge_bg: Color::rgb(0x00, 0x68, 0xff),
            badge_fg: Color::WHITE,
            count_badge: Some(String::from("5+")),
        },
        ShortcutItem {
            label: String::from("Google"),
            url: String::from("https://www.google.com"),
            badge: String::from("G+"),
            badge_bg: Color::rgb(0x42, 0x85, 0xf4),
            badge_fg: Color::WHITE,
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("Instagram"),
            url: String::from("https://www.instagram.com"),
            badge: String::from("IG"),
            badge_bg: Color::rgb(0xe1, 0x30, 0x6c),
            badge_fg: Color::WHITE,
            count_badge: None,
        },
        // Page 2 (7 tiles)
        ShortcutItem {
            label: String::from("Example"),
            url: String::from("https://example.com"),
            badge: String::from("Ex"),
            badge_bg: Color::rgb(0x38, 0xbd, 0xf8),
            badge_fg: Color::rgb(0x0f, 0x17, 0x2a),
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("Wikipedia"),
            url: String::from("https://www.wikipedia.org"),
            badge: String::from("W"),
            badge_bg: Color::rgb(0xec, 0xee, 0xf2),
            badge_fg: Color::rgb(0x18, 0x19, 0x1d),
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("Rust"),
            url: String::from("https://www.rust-lang.org"),
            badge: String::from("Rs"),
            badge_bg: Color::rgb(0xce, 0x41, 0x2b),
            badge_fg: Color::WHITE,
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("MDN"),
            url: String::from("https://developer.mozilla.org"),
            badge: String::from("M"),
            badge_bg: Color::rgb(0x1a, 0x1a, 0x2e),
            badge_fg: Color::rgb(0x83, 0xd0, 0xf2),
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("DuckDuckGo"),
            url: String::from("https://html.duckduckgo.com/html/"),
            badge: String::from("D"),
            badge_bg: Color::rgb(0xde, 0x58, 0x33),
            badge_fg: Color::WHITE,
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("HN"),
            url: String::from("https://news.ycombinator.com"),
            badge: String::from("Y"),
            badge_bg: Color::rgb(0xff, 0x66, 0x00),
            badge_fg: Color::WHITE,
            count_badge: None,
        },
        ShortcutItem {
            label: String::from("Helix Info"),
            url: String::from("about:blank"),
            badge: String::from("Hx"),
            badge_bg: Color::rgb(0x7b, 0x7c, 0xf7),
            badge_fg: Color::WHITE,
            count_badge: None,
        },
    ]
}

/// Default initial bookmarks shown when the Bookmarks Bar or Sidebar opens.
pub fn default_bookmarks() -> Vec<BookmarkItem> {
    vec![
        BookmarkItem {
            title: String::from("Example"),
            url: String::from("https://example.com/"),
            accent: Color::rgb(0x38, 0xbd, 0xf8),
        },
        BookmarkItem {
            title: String::from("Rust"),
            url: String::from("https://www.rust-lang.org/"),
            accent: Color::rgb(0xce, 0x41, 0x2b),
        },
        BookmarkItem {
            title: String::from("GitHub"),
            url: String::from("https://github.com/"),
            accent: Color::rgb(0xa6, 0xaa, 0xb6),
        },
        BookmarkItem {
            title: String::from("MDN"),
            url: String::from("https://developer.mozilla.org/"),
            accent: Color::rgb(0x7b, 0x7c, 0xf7),
        },
    ]
}

/// Independent Browser Chrome & New Tab Page UI state (never exposed to website DOM).
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug)]
pub struct BrowserChromeState {
    /// Total top chrome height in logical CSS pixels (`82.0` default, `112.0` with bookmarks bar).
    pub height: f32,
    /// Tab metadata list mirrored from `BrowserRuntime`.
    pub tabs: Vec<TabUiInfo>,
    /// Index of the active tab.
    pub active_tab: usize,
    /// Saved bookmarks.
    pub bookmarks: Vec<BookmarkItem>,
    /// Quick-launch shortcuts shown on the New Tab Page.
    pub shortcuts: Vec<ShortcutItem>,
    /// Current editable text inside the Omnibox.
    pub address_text: String,
    /// Caret position inside the Omnibox in Unicode scalar indices.
    pub caret_chars: usize,
    /// True when the Omnibox currently holds keyboard focus.
    pub address_focused: bool,
    /// True when all text in the Omnibox is selected.
    pub address_selected_all: bool,
    /// Current editable text inside the New Tab Page search bar.
    pub ntp_search_text: String,
    /// Caret position inside the NTP search bar in Unicode scalar indices.
    pub ntp_search_caret: usize,
    /// True when the NTP search bar holds keyboard focus.
    pub ntp_search_focused: bool,
    /// True when all text in the NTP search bar is selected.
    pub ntp_search_selected_all: bool,
    /// True when active tab displays the internal New Tab Page.
    pub is_new_tab: bool,
    /// Active NTP carousel page index.
    pub ntp_page: usize,
    /// Whether to display the shortcut grid on the New Tab Page.
    pub show_ntp_shortcuts: bool,
    /// Selected New Tab Page background theme.
    pub ntp_theme: NtpTheme,
    /// Selected search engine for omnibox/NTP queries.
    pub search_engine: SearchEngine,
    /// Whether the optional bookmarks bar is visible.
    pub show_bookmarks_bar: bool,
    /// Whether the docked right sidebar is visible.
    pub sidebar_open: bool,
    /// Active tab inside the right sidebar.
    pub sidebar_tab: SidebarTab,
    /// Currently open floating popover menu.
    pub overlay: ActiveOverlay,
    /// Current page zoom factor (`0.5..=2.0`).
    pub zoom_factor: f32,
    /// True when the active page is served over `https://`.
    pub is_https: bool,
    /// True when the active URL is currently bookmarked.
    pub is_bookmarked: bool,
    /// Blocked tracker/scheme count shown in the Shields popover.
    pub blocked_count: u32,
    /// True when the OS window is currently maximized.
    pub is_maximized: bool,
    /// Current hover region inside Browser Chrome / NTP.
    pub hovered: Option<ChromeHitTarget>,
    /// True when `Back` is enabled.
    pub can_go_back: bool,
    /// True when `Forward` is enabled.
    pub can_go_forward: bool,
    /// True while active tab is loading.
    pub is_loading: bool,
    /// Current browser window title.
    pub window_title: String,
    /// Active document URL (for Info sidebar).
    pub active_url: String,
    /// Active document title (for Info sidebar).
    pub active_title: String,
}

impl Default for BrowserChromeState {
    fn default() -> Self {
        Self::new(DEFAULT_CHROME_HEIGHT)
    }
}

impl BrowserChromeState {
    /// Creates clean Browser Chrome state initialized with one New Tab.
    pub fn new(height: f32) -> Self {
        Self {
            height: height.max(0.0),
            tabs: vec![TabUiInfo {
                id: 1,
                title: String::from(NEW_TAB_TITLE),
                url: String::from(NEW_TAB_URL),
                is_loading: false,
                is_new_tab: true,
                accent: theme::ACCENT_SHIELD,
                badge: String::from("H"),
            }],
            active_tab: 0,
            bookmarks: default_bookmarks(),
            shortcuts: default_shortcuts(),
            address_text: String::new(),
            caret_chars: 0,
            address_focused: false,
            address_selected_all: false,
            ntp_search_text: String::new(),
            ntp_search_caret: 0,
            ntp_search_focused: false,
            ntp_search_selected_all: false,
            is_new_tab: true,
            ntp_page: 0,
            show_ntp_shortcuts: true,
            ntp_theme: NtpTheme::default(),
            search_engine: SearchEngine::default(),
            show_bookmarks_bar: false,
            sidebar_open: false,
            sidebar_tab: SidebarTab::Bookmarks,
            overlay: ActiveOverlay::None,
            zoom_factor: 1.0,
            is_https: false,
            is_bookmarked: false,
            blocked_count: 0,
            is_maximized: false,
            hovered: None,
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
            window_title: format!("{NEW_TAB_TITLE} — Helix"),
            active_url: String::from(NEW_TAB_URL),
            active_title: String::from(NEW_TAB_TITLE),
        }
    }

    /// Computes expected chrome height given `show_bookmarks_bar`.
    pub const fn expected_height(&self) -> f32 {
        if self.show_bookmarks_bar {
            TAB_BAR_HEIGHT + NAV_BAR_HEIGHT + BOOKMARKS_BAR_HEIGHT
        } else {
            TAB_BAR_HEIGHT + NAV_BAR_HEIGHT
        }
    }

    /// Computes the right viewport inset reserved for the docked sidebar.
    pub const fn right_inset(&self) -> f32 {
        if self.sidebar_open {
            SIDEBAR_WIDTH
        } else {
            0.0
        }
    }

    /// Number of shortcut carousel pages on the New Tab Page.
    pub fn ntp_page_count(&self) -> usize {
        if self.shortcuts.is_empty() {
            1
        } else {
            self.shortcuts.len().div_ceil(SHORTCUTS_PER_PAGE)
        }
    }

    /// Synchronizes displayed URL when not actively typing inside the Omnibox.
    pub fn set_url(&mut self, url: &str, force: bool) {
        url.clone_into(&mut self.active_url);
        self.is_https = url.starts_with("https://");
        self.is_bookmarked = self.bookmarks.iter().any(|b| b.url == url);
        if force || !self.address_focused {
            if url == NEW_TAB_URL {
                self.address_text.clear();
                self.caret_chars = 0;
            } else {
                url.clone_into(&mut self.address_text);
                self.caret_chars = self.address_text.chars().count();
            }
            self.address_selected_all = false;
        }
    }

    /// Updates window title from document `<title>` or fallback URL.
    pub fn set_page_title(&mut self, page_title: &str, url: &str) {
        let trimmed = page_title.trim();
        self.active_title = if trimmed.is_empty() {
            url.to_owned()
        } else {
            trimmed.to_owned()
        };
        self.window_title = if trimmed.is_empty() {
            format!("{url} — Helix")
        } else {
            format!("{trimmed} — Helix")
        };
    }

    /// Focuses the Omnibox and selects all text (e.g. `Ctrl+L`).
    pub fn focus_address_bar(&mut self) {
        self.address_focused = true;
        self.ntp_search_focused = false;
        self.overlay = ActiveOverlay::None;
        self.caret_chars = self.address_text.chars().count();
        self.address_selected_all = !self.address_text.is_empty();
    }

    /// Hit tests a logical window point against Chrome bars, overlays, and docked sidebar.
    pub fn hit_test(&self, window_w: f32, p: Point) -> Option<ChromeHitTarget> {
        self.hit_test_full(window_w, 760.0, 0, p)
    }

    /// Hit tests a logical window point against overlays, sidebar, and Chrome bars.
    pub fn hit_test_full(
        &self,
        window_w: f32,
        window_h: f32,
        sidebar_entries: usize,
        p: Point,
    ) -> Option<ChromeHitTarget> {
        if p.x < 0.0 || p.y < 0.0 {
            return None;
        }
        let lay = ChromeLayout::compute(self, window_w);

        // 1. Floating popover sits strictly on top of everything.
        if let Some(ov) = OverlayLayout::compute(self, &lay) {
            if ov.panel.contains(p) {
                for (id, rect, _, _) in ov.items {
                    if rect.contains(p) {
                        return Some(ChromeHitTarget::OverlayItem(id));
                    }
                }
                return Some(ChromeHitTarget::OverlayPanel);
            }
        }

        // 2. Top Chrome bars (tab strip + nav bar + optional bookmarks bar).
        if p.y <= self.height {
            if let Some(hit) = hit_test_bars(&lay, p) {
                return Some(hit);
            }
        }

        // 3. Docked right sidebar.
        if let Some(sb) = SidebarLayout::compute(self, window_w, window_h, sidebar_entries) {
            if sb.panel.contains(p) {
                if sb.close_btn.contains(p) {
                    return Some(ChromeHitTarget::SidebarClose);
                }
                if sb.tab_bookmarks.contains(p) {
                    return Some(ChromeHitTarget::SidebarTabBtn(SidebarTab::Bookmarks));
                }
                if sb.tab_history.contains(p) {
                    return Some(ChromeHitTarget::SidebarTabBtn(SidebarTab::History));
                }
                if sb.tab_info.contains(p) {
                    return Some(ChromeHitTarget::SidebarTabBtn(SidebarTab::Info));
                }
                for (idx, rect) in sb.entries {
                    if rect.contains(p) {
                        return Some(ChromeHitTarget::SidebarEntry(idx));
                    }
                }
                return Some(ChromeHitTarget::SidebarPanel);
            }
        }

        None
    }

    /// Hit tests interactive regions inside the New Tab Page content viewport.
    pub fn hit_test_ntp(&self, content_rect: Rect, p: Point) -> Option<ChromeHitTarget> {
        if !self.is_new_tab || !content_rect.contains(p) {
            return None;
        }
        let ntp = NtpLayout::compute(self, content_rect);
        if ntp.settings_btn.contains(p) {
            return Some(ChromeHitTarget::NtpSettingsBtn);
        }
        if ntp.search_bar.contains(p) {
            return Some(ChromeHitTarget::NtpSearchBar);
        }
        for (idx, rect) in ntp.shortcuts {
            // Include label area directly beneath tile.
            let hit_rect = Rect::new(
                rect.origin.x - 8.0,
                rect.origin.y,
                rect.size.width + 16.0,
                rect.size.height + 24.0,
            );
            if hit_rect.contains(p) {
                return Some(ChromeHitTarget::NtpShortcut(idx));
            }
        }
        for (page, rect) in ntp.page_dots {
            let hit_rect = Rect::new(
                rect.origin.x - 4.0,
                rect.origin.y - 6.0,
                rect.size.width + 8.0,
                22.0,
            );
            if hit_rect.contains(p) {
                return Some(ChromeHitTarget::NtpPageDot(page));
            }
        }
        None
    }

    /// Handles a left click inside Chrome bars, overlays, or sidebar.
    pub fn handle_click(&mut self, window_w: f32, p: Point) -> Option<ChromeAction> {
        self.handle_click_full(window_w, 760.0, 0, p)
    }

    /// Handles a left click across overlays, Chrome bars, and sidebar.
    pub fn handle_click_full(
        &mut self,
        window_w: f32,
        window_h: f32,
        sidebar_entries: usize,
        p: Point,
    ) -> Option<ChromeAction> {
        let target = self.hit_test_full(window_w, window_h, sidebar_entries, p)?;
        if !matches!(
            target,
            ChromeHitTarget::OverlayItem(_) | ChromeHitTarget::OverlayPanel
        ) && self.overlay != ActiveOverlay::None
        {
            // Toggling the same anchor icon closes cleanly; clicking elsewhere dismisses first.
            let anchor_toggle = matches!(
                (self.overlay, target),
                (ActiveOverlay::TabSearch, ChromeHitTarget::TabSearch)
                    | (ActiveOverlay::Shields, ChromeHitTarget::ShieldBadge)
                    | (ActiveOverlay::MainMenu, ChromeHitTarget::MainMenu)
                    | (ActiveOverlay::Settings, ChromeHitTarget::NtpSettingsBtn)
            );
            if !anchor_toggle {
                self.overlay = ActiveOverlay::None;
            }
        }
        if target != ChromeHitTarget::AddressBar {
            self.address_focused = false;
            self.address_selected_all = false;
        }
        if target != ChromeHitTarget::NtpSearchBar {
            self.ntp_search_focused = false;
            self.ntp_search_selected_all = false;
        }

        match target {
            ChromeHitTarget::Tab(idx) => Some(ChromeAction::SelectTab(idx)),
            ChromeHitTarget::TabClose(idx) => Some(ChromeAction::CloseTab(idx)),
            ChromeHitTarget::NewTab => Some(ChromeAction::NewTab),
            ChromeHitTarget::TabSearch => {
                Some(ChromeAction::ToggleOverlay(ActiveOverlay::TabSearch))
            }
            ChromeHitTarget::WinMinimize => Some(ChromeAction::WindowCmd(WindowCommand::Minimize)),
            ChromeHitTarget::WinMaximize => {
                Some(ChromeAction::WindowCmd(WindowCommand::ToggleMaximize))
            }
            ChromeHitTarget::WinClose => Some(ChromeAction::WindowCmd(WindowCommand::Close)),
            ChromeHitTarget::TabStripEmpty => {
                Some(ChromeAction::WindowCmd(WindowCommand::StartDrag))
            }
            ChromeHitTarget::Back => self.can_go_back.then_some(ChromeAction::Back),
            ChromeHitTarget::Forward => self.can_go_forward.then_some(ChromeAction::Forward),
            ChromeHitTarget::ReloadOrStop => {
                if self.is_loading {
                    Some(ChromeAction::Stop)
                } else {
                    Some(ChromeAction::Reload)
                }
            }
            ChromeHitTarget::BookmarkToggle => Some(ChromeAction::ToggleBookmark),
            ChromeHitTarget::AddressBar => {
                self.focus_address_bar();
                Some(ChromeAction::RedrawOnly)
            }
            ChromeHitTarget::ShieldBadge => {
                Some(ChromeAction::ToggleOverlay(ActiveOverlay::Shields))
            }
            ChromeHitTarget::BookmarksBarToggle => Some(ChromeAction::ToggleBookmarksBar),
            ChromeHitTarget::SidebarToggle | ChromeHitTarget::SidebarClose => {
                Some(ChromeAction::ToggleSidebar)
            }
            ChromeHitTarget::ZoomOrTools => Some(ChromeAction::ZoomReset),
            ChromeHitTarget::MainMenu => Some(ChromeAction::ToggleOverlay(ActiveOverlay::MainMenu)),
            ChromeHitTarget::BookmarkChip(idx) => self
                .bookmarks
                .get(idx)
                .map(|b| ChromeAction::NavigateUrl(b.url.clone())),
            ChromeHitTarget::OverlayItem(id) => Some(map_overlay_action(id)),
            ChromeHitTarget::OverlayPanel
            | ChromeHitTarget::SidebarPanel
            | ChromeHitTarget::Background => Some(ChromeAction::RedrawOnly),
            ChromeHitTarget::SidebarTabBtn(tab) => Some(ChromeAction::SetSidebarTab(tab)),
            ChromeHitTarget::SidebarEntry(_)
            | ChromeHitTarget::NtpShortcut(_)
            | ChromeHitTarget::NtpPageDot(_)
            | ChromeHitTarget::NtpSearchBar
            | ChromeHitTarget::NtpSettingsBtn => None,
        }
    }

    /// Handles a left click inside the New Tab Page content viewport.
    pub fn handle_ntp_click(&mut self, content_rect: Rect, p: Point) -> Option<ChromeAction> {
        let target = self.hit_test_ntp(content_rect, p)?;
        self.address_focused = false;
        self.address_selected_all = false;
        match target {
            ChromeHitTarget::NtpSettingsBtn => {
                self.ntp_search_focused = false;
                Some(ChromeAction::ToggleOverlay(ActiveOverlay::Settings))
            }
            ChromeHitTarget::NtpSearchBar => {
                self.ntp_search_focused = true;
                self.ntp_search_caret = self.ntp_search_text.chars().count();
                self.ntp_search_selected_all = !self.ntp_search_text.is_empty();
                Some(ChromeAction::RedrawOnly)
            }
            ChromeHitTarget::NtpShortcut(idx) => {
                self.ntp_search_focused = false;
                self.shortcuts
                    .get(idx)
                    .map(|s| ChromeAction::NavigateUrl(s.url.clone()))
            }
            ChromeHitTarget::NtpPageDot(page) => {
                self.ntp_search_focused = false;
                Some(ChromeAction::SetNtpPage(page))
            }
            _ => None,
        }
    }

    /// Handles a key press while the Omnibox holds keyboard focus.
    pub fn handle_address_key(
        &mut self,
        key: &KeyCode,
        text: Option<&str>,
        modifiers: Modifiers,
    ) -> Option<ChromeAction> {
        if !self.address_focused {
            return None;
        }
        edit_single_line(
            &mut self.address_text,
            &mut self.caret_chars,
            &mut self.address_selected_all,
            &mut self.address_focused,
            key,
            text,
            modifiers,
            2048,
        )
        .map(|submitted| {
            if submitted {
                ChromeAction::NavigateInput(self.address_text.clone())
            } else {
                ChromeAction::RedrawOnly
            }
        })
    }

    /// Handles a key press while the New Tab Page search bar holds keyboard focus.
    pub fn handle_ntp_search_key(
        &mut self,
        key: &KeyCode,
        text: Option<&str>,
        modifiers: Modifiers,
    ) -> Option<ChromeAction> {
        if !self.ntp_search_focused {
            return None;
        }
        edit_single_line(
            &mut self.ntp_search_text,
            &mut self.ntp_search_caret,
            &mut self.ntp_search_selected_all,
            &mut self.ntp_search_focused,
            key,
            text,
            modifiers,
            512,
        )
        .map(|submitted| {
            if submitted {
                let q = std::mem::take(&mut self.ntp_search_text);
                self.ntp_search_caret = 0;
                ChromeAction::NavigateInput(q)
            } else {
                ChromeAction::RedrawOnly
            }
        })
    }

    /// Resolves a cursor icon hint from the current hover target.
    pub fn cursor_hint(&self) -> CursorHint {
        match self.hovered {
            Some(ChromeHitTarget::AddressBar | ChromeHitTarget::NtpSearchBar) => CursorHint::Text,
            Some(
                ChromeHitTarget::Tab(_)
                | ChromeHitTarget::TabClose(_)
                | ChromeHitTarget::NewTab
                | ChromeHitTarget::TabSearch
                | ChromeHitTarget::WinMinimize
                | ChromeHitTarget::WinMaximize
                | ChromeHitTarget::WinClose
                | ChromeHitTarget::Back
                | ChromeHitTarget::Forward
                | ChromeHitTarget::ReloadOrStop
                | ChromeHitTarget::BookmarkToggle
                | ChromeHitTarget::ShieldBadge
                | ChromeHitTarget::BookmarksBarToggle
                | ChromeHitTarget::SidebarToggle
                | ChromeHitTarget::ZoomOrTools
                | ChromeHitTarget::MainMenu
                | ChromeHitTarget::BookmarkChip(_)
                | ChromeHitTarget::OverlayItem(_)
                | ChromeHitTarget::SidebarTabBtn(_)
                | ChromeHitTarget::SidebarClose
                | ChromeHitTarget::SidebarEntry(_)
                | ChromeHitTarget::NtpShortcut(_)
                | ChromeHitTarget::NtpPageDot(_)
                | ChromeHitTarget::NtpSettingsBtn,
            ) => CursorHint::Pointer,
            _ => CursorHint::Default,
        }
    }
}

fn hit_test_bars(lay: &ChromeLayout, p: Point) -> Option<ChromeHitTarget> {
    if lay.tab_strip.contains(p) {
        if lay.win_close.contains(p) {
            return Some(ChromeHitTarget::WinClose);
        }
        if lay.win_max.contains(p) {
            return Some(ChromeHitTarget::WinMaximize);
        }
        if lay.win_min.contains(p) {
            return Some(ChromeHitTarget::WinMinimize);
        }
        if lay.tab_search_btn.contains(p) {
            return Some(ChromeHitTarget::TabSearch);
        }
        if lay.new_tab_btn.contains(p) {
            return Some(ChromeHitTarget::NewTab);
        }
        for (idx, (rect, close_rect)) in lay.tabs.iter().enumerate() {
            if rect.contains(p) {
                if close_rect.contains(p) {
                    return Some(ChromeHitTarget::TabClose(idx));
                }
                return Some(ChromeHitTarget::Tab(idx));
            }
        }
        return Some(ChromeHitTarget::TabStripEmpty);
    }

    if lay.nav_bar.contains(p) {
        if lay.back.contains(p) {
            return Some(ChromeHitTarget::Back);
        }
        if lay.forward.contains(p) {
            return Some(ChromeHitTarget::Forward);
        }
        if lay.reload.contains(p) {
            return Some(ChromeHitTarget::ReloadOrStop);
        }
        if lay.bookmark_toggle.contains(p) {
            return Some(ChromeHitTarget::BookmarkToggle);
        }
        if lay.shield_badge.contains(p) {
            return Some(ChromeHitTarget::ShieldBadge);
        }
        if lay.address_bar.contains(p) {
            return Some(ChromeHitTarget::AddressBar);
        }
        if lay.bookmarks_bar_toggle.contains(p) {
            return Some(ChromeHitTarget::BookmarksBarToggle);
        }
        if lay.sidebar_toggle.contains(p) {
            return Some(ChromeHitTarget::SidebarToggle);
        }
        if lay.zoom_tools.contains(p) {
            return Some(ChromeHitTarget::ZoomOrTools);
        }
        if lay.main_menu.contains(p) {
            return Some(ChromeHitTarget::MainMenu);
        }
        return Some(ChromeHitTarget::Background);
    }

    if let Some(bar) = lay.bookmarks_bar {
        if bar.contains(p) {
            for (idx, chip) in lay.bookmark_chips.iter().enumerate() {
                if chip.contains(p) {
                    return Some(ChromeHitTarget::BookmarkChip(idx));
                }
            }
            return Some(ChromeHitTarget::Background);
        }
    }

    None
}

fn map_overlay_action(id: OverlayItemId) -> ChromeAction {
    match id {
        OverlayItemId::Tab(i) => ChromeAction::SelectTab(i),
        OverlayItemId::NewTab => ChromeAction::NewTab,
        OverlayItemId::ToggleBookmarksBar => ChromeAction::ToggleBookmarksBar,
        OverlayItemId::OpenBookmarks => ChromeAction::SetSidebarTab(SidebarTab::Bookmarks),
        OverlayItemId::OpenHistory => ChromeAction::SetSidebarTab(SidebarTab::History),
        OverlayItemId::OpenInfo => ChromeAction::SetSidebarTab(SidebarTab::Info),
        OverlayItemId::ZoomOut => ChromeAction::ZoomOut,
        OverlayItemId::ZoomReset => ChromeAction::ZoomReset,
        OverlayItemId::ZoomIn => ChromeAction::ZoomIn,
        OverlayItemId::OpenSettings => ChromeAction::ToggleOverlay(ActiveOverlay::Settings),
        OverlayItemId::Reload => ChromeAction::Reload,
        OverlayItemId::SearchEngine(e) => ChromeAction::SetSearchEngine(e),
        OverlayItemId::NtpTheme(t) => ChromeAction::SetNtpTheme(t),
        OverlayItemId::ToggleShortcuts => ChromeAction::ToggleNtpShortcuts,
        OverlayItemId::ExitWindow => ChromeAction::WindowCmd(WindowCommand::Close),
    }
}

/// Shared single-line text editor returning `Some(true)` on Enter, `Some(false)` on redraw.
#[allow(clippy::too_many_arguments)]
fn edit_single_line(
    buf: &mut String,
    caret: &mut usize,
    selected_all: &mut bool,
    focused: &mut bool,
    key: &KeyCode,
    text: Option<&str>,
    modifiers: Modifiers,
    max_bytes: usize,
) -> Option<bool> {
    match key {
        KeyCode::Enter => {
            *focused = false;
            *selected_all = false;
            Some(true)
        }
        KeyCode::Escape => {
            *focused = false;
            *selected_all = false;
            Some(false)
        }
        KeyCode::Character(c) if modifiers.ctrl && c.eq_ignore_ascii_case("a") => {
            *selected_all = !buf.is_empty();
            *caret = buf.chars().count();
            Some(false)
        }
        KeyCode::Backspace => {
            if *selected_all {
                buf.clear();
                *caret = 0;
                *selected_all = false;
                return Some(false);
            }
            if *caret > 0 {
                let byte_start = char_to_byte(buf, *caret - 1);
                let byte_end = char_to_byte(buf, *caret);
                buf.replace_range(byte_start..byte_end, "");
                *caret -= 1;
                return Some(false);
            }
            None
        }
        KeyCode::Delete => {
            if *selected_all {
                buf.clear();
                *caret = 0;
                *selected_all = false;
                return Some(false);
            }
            let len = buf.chars().count();
            if *caret < len {
                let byte_start = char_to_byte(buf, *caret);
                let byte_end = char_to_byte(buf, *caret + 1);
                buf.replace_range(byte_start..byte_end, "");
                return Some(false);
            }
            None
        }
        KeyCode::ArrowLeft => {
            *selected_all = false;
            *caret = caret.saturating_sub(1);
            Some(false)
        }
        KeyCode::ArrowRight => {
            *selected_all = false;
            let len = buf.chars().count();
            *caret = (*caret + 1).min(len);
            Some(false)
        }
        KeyCode::Home => {
            *selected_all = false;
            *caret = 0;
            Some(false)
        }
        KeyCode::End => {
            *selected_all = false;
            *caret = buf.chars().count();
            Some(false)
        }
        _ if !modifiers.ctrl && !modifiers.alt && !modifiers.logo => {
            let insert = text.filter(|s| !s.is_empty() && s.chars().all(|c| !c.is_control()));
            if let Some(s) = insert {
                if *selected_all {
                    buf.clear();
                    *caret = 0;
                    *selected_all = false;
                }
                if buf.len() + s.len() <= max_bytes {
                    let byte_idx = char_to_byte(buf, *caret);
                    buf.insert_str(byte_idx, s);
                    *caret += s.chars().count();
                    return Some(false);
                }
            }
            None
        }
        _ => None,
    }
}

/// Converts a user-entered Omnibox or NTP query into a URL or search-engine URL.
pub fn resolve_omnibox_or_search(raw: &str, engine: SearchEngine) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::from(NEW_TAB_URL);
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower == NEW_TAB_URL
        || lower == "about:blank"
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
        || lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower == "localhost"
        || lower.starts_with("localhost:")
        || lower.starts_with("localhost/")
        || lower.starts_with("127.0.0.1")
        || lower.starts_with("[::1]")
    {
        return trimmed.to_owned();
    }
    let looks_like_host = !trimmed.contains(char::is_whitespace) && trimmed.contains('.');
    if looks_like_host {
        trimmed.to_owned()
    } else {
        engine.search_url(trimmed)
    }
}

/// Percent-encodes a search query string (UTF-8 safe, RFC 3986 unreserved kept verbatim).
pub fn percent_encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Escapes special HTML characters so untrusted URLs/error strings cannot inject markup.
pub fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Builds a self-contained, HTML-escaped error page rendered safely inside the viewport.
pub fn build_error_page_html(url: &str, heading: &str, detail: &str) -> String {
    let u = escape_html(url);
    let h = escape_html(heading);
    let d = escape_html(detail);
    format!(
        r#"<!doctype html><html><head><title>Error — Helix</title>
<style>
body {{ margin: 0; padding: 36px; background: #18191d; color: #eceef2; font-family: sans-serif; }}
.card {{ background: #22242a; border: 1px solid #e03e2d; border-radius: 12px; padding: 24px; max-width: 640px; }}
h1 {{ margin: 0 0 12px 0; font-size: 20px; color: #f87171; }}
p {{ margin: 8px 0; font-size: 14px; color: #a6aab6; }}
.url {{ font-size: 13px; color: #7b7cf7; }}
</style></head><body><div class="card"><h1>{h}</h1><p class="url">{u}</p><p>{d}</p></div></body></html>"#
    )
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(b, _)| b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_bar_editing_select_all_and_error_page_escape_html() {
        let mut chrome = BrowserChromeState::default();
        // Omnibox sits on the second row (TAB_BAR_HEIGHT + 22 = 60).
        let click_y = TAB_BAR_HEIGHT + NAV_BAR_HEIGHT * 0.5;
        assert_eq!(
            chrome.handle_click(1024.0, Point::new(300.0, click_y)),
            Some(ChromeAction::RedrawOnly)
        );
        assert!(chrome.address_focused);
        let _ = chrome.handle_address_key(
            &KeyCode::Other,
            Some("https://helix.test"),
            Modifiers::default(),
        );
        assert_eq!(chrome.address_text, "https://helix.test");
        let _ = chrome.handle_address_key(&KeyCode::Backspace, None, Modifiers::default());
        assert_eq!(chrome.address_text, "https://helix.tes");
        // Ctrl+A selects all and next typed char replaces entire string.
        let _ = chrome.handle_address_key(
            &KeyCode::Character(String::from("a")),
            None,
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        );
        assert!(chrome.address_selected_all);
        let _ = chrome.handle_address_key(&KeyCode::Other, Some("rust"), Modifiers::default());
        assert_eq!(chrome.address_text, "rust");
        assert_eq!(
            chrome.handle_address_key(&KeyCode::Enter, None, Modifiers::default()),
            Some(ChromeAction::NavigateInput(String::from("rust")))
        );

        let err_html = build_error_page_html("http://x/<script>", "Failed", "<b>bad</b>");
        assert!(!err_html.contains("<script>"));
        assert!(!err_html.contains("<b>bad</b>"));
        assert!(err_html.contains("&lt;script&gt;"));
    }

    #[test]
    fn omnibox_search_encoding_and_ntp_hits() {
        assert_eq!(
            resolve_omnibox_or_search("rust browser engine", SearchEngine::DuckDuckGo),
            "https://html.duckduckgo.com/html/?q=rust+browser+engine"
        );
        assert_eq!(
            resolve_omnibox_or_search("example.com", SearchEngine::Google),
            "example.com"
        );
        assert_eq!(
            resolve_omnibox_or_search("localhost:8080/hi", SearchEngine::Brave),
            "localhost:8080/hi"
        );

        let mut chrome = BrowserChromeState::default();
        let vp = Rect::new(0.0, DEFAULT_CHROME_HEIGHT, 1280.0, 638.0);
        let ntp = NtpLayout::compute(&chrome, vp);
        let first_tile = ntp.shortcuts[0].1;
        assert_eq!(
            chrome.handle_ntp_click(
                vp,
                Point::new(first_tile.origin.x + 12.0, first_tile.origin.y + 12.0)
            ),
            Some(ChromeAction::NavigateUrl(String::from(
                "https://discord.com"
            )))
        );
        assert_eq!(
            chrome.handle_ntp_click(
                vp,
                Point::new(
                    ntp.page_dots[1].1.origin.x + 2.0,
                    ntp.page_dots[1].1.origin.y + 2.0
                )
            ),
            Some(ChromeAction::SetNtpPage(1))
        );
        assert_eq!(
            chrome.handle_ntp_click(
                vp,
                Point::new(
                    ntp.search_bar.origin.x + 20.0,
                    ntp.search_bar.origin.y + 20.0
                )
            ),
            Some(ChromeAction::RedrawOnly)
        );
        assert!(chrome.ntp_search_focused);
    }
}
