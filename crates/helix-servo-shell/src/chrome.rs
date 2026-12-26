//! Self-contained dark modern Helix Browser Chrome UI & lightweight software rasterizer.
//!
//! Avoids pulling `helix-paint`/`parley` (`icu_normalizer ^2.4.0`) into Servo's isolated
//! sub-workspace (`icu_normalizer ~2.1.1`). Strictly `#![forbid(unsafe_code)]`.

use std::io::Cursor;
use std::path::Path;
use std::sync::OnceLock;

use helix_core::Color;

const HELIX_ICON_64_PNG: &[u8] = include_bytes!("../../../assets/logo/helix-icon-64.png");
const HELIX_ICON_128_PNG: &[u8] = include_bytes!("../../../assets/logo/helix-icon-128.png");

fn decode_embedded_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let width = info.width;
    let height = info.height;
    let color_type = info.color_type;
    let mut raw = vec![0_u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut raw).ok()?;
    let src = &raw[..frame.buffer_size()];
    let rgba = match color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((width as usize) * (height as usize) * 4);
            for ch in src.as_chunks::<3>().0 {
                out.extend_from_slice(&[ch[0], ch[1], ch[2], 255]);
            }
            out
        }
        _ => return None,
    };
    Some((width, height, rgba))
}

/// Returns the cached `64x64` RGBA8 Helix logo icon decoded from `assets/logo/helix-icon-64.png`.
pub fn helix_icon_rgba_64() -> Option<&'static (u32, u32, Vec<u8>)> {
    static CACHE: OnceLock<Option<(u32, u32, Vec<u8>)>> = OnceLock::new();
    CACHE
        .get_or_init(|| decode_embedded_png(HELIX_ICON_64_PNG))
        .as_ref()
}

/// Returns the cached `128x128` RGBA8 Helix logo icon decoded from `assets/logo/helix-icon-128.png`.
pub fn helix_icon_rgba_128() -> Option<&'static (u32, u32, Vec<u8>)> {
    static CACHE: OnceLock<Option<(u32, u32, Vec<u8>)>> = OnceLock::new();
    CACHE
        .get_or_init(|| decode_embedded_png(HELIX_ICON_128_PNG))
        .as_ref()
}

/// Internal New Tab Page URL.
pub const NEW_TAB_URL: &str = "helix://newtab";
/// Default tab title for new tabs.
pub const NEW_TAB_TITLE: &str = "New Tab";
/// Logical height of the top tab strip.
pub const TAB_BAR_HEIGHT: f32 = 38.0;
/// Logical height of the navigation / omnibox toolbar.
pub const NAV_BAR_HEIGHT: f32 = 44.0;
/// Total logical height of the default Helix Browser Chrome bars.
pub const DEFAULT_CHROME_HEIGHT: f32 = TAB_BAR_HEIGHT + NAV_BAR_HEIGHT;
/// Logical height of the optional bookmarks summary bar (`Ctrl+Shift+B`).
pub const BOOKMARKS_BAR_HEIGHT: f32 = 26.0;
/// Logical height of the optional find-in-page bar (`Ctrl+F`).
pub const FIND_BAR_HEIGHT: f32 = 34.0;

/// Dark modern palette matching Helix's reference browser UI.
pub mod theme {
    use helix_core::Color;

    /// Tab strip background (`#18191D`).
    pub const TAB_STRIP_BG: Color = Color::rgb(0x18, 0x19, 0x1d);
    /// Active tab pill background (`#2E3037`).
    pub const TAB_ACTIVE_BG: Color = Color::rgb(0x2e, 0x30, 0x37);
    /// Hovered tab pill background (`#24262C`).
    pub const TAB_HOVER_BG: Color = Color::rgb(0x24, 0x26, 0x2c);
    /// Tab divider stroke (`#2F3139`).
    pub const TAB_DIVIDER: Color = Color::rgb(0x2f, 0x31, 0x39);
    /// Navigation toolbar background (`#2B2D33`).
    pub const NAV_BAR_BG: Color = Color::rgb(0x2b, 0x2d, 0x33);
    /// Navigation bottom border (`#3A3C44`).
    pub const NAV_BAR_BORDER: Color = Color::rgb(0x3a, 0x3c, 0x44);
    /// Omnibox fill (`#1D1F24`).
    pub const OMNIBOX_BG: Color = Color::rgb(0x1d, 0x1f, 0x24);
    /// Omnibox unfocused border (`#424550`).
    pub const OMNIBOX_BORDER_IDLE: Color = Color::rgb(0x42, 0x45, 0x50);
    /// Omnibox focused border (`#7B7CF7`).
    pub const OMNIBOX_BORDER_FOCUS: Color = Color::rgb(0x7b, 0x7c, 0xf7);
    /// New Tab Page canvas (`#52545C`).
    pub const NTP_CANVAS: Color = Color::rgb(0x52, 0x54, 0x5c);
    /// New Tab Page shortcut tile (`#8C8E96`).
    pub const NTP_TILE_BG: Color = Color::rgb(0x8c, 0x8e, 0x96);
    /// Primary text (`#ECEEF2`).
    pub const TEXT_PRIMARY: Color = Color::rgb(0xec, 0xee, 0xf2);
    /// Secondary text (`#A6AAB6`).
    pub const TEXT_SECONDARY: Color = Color::rgb(0xa6, 0xaa, 0xb6);
    /// Muted text (`#747885`).
    pub const TEXT_MUTED: Color = Color::rgb(0x74, 0x78, 0x85);
    /// HTTPS indicator (`#38BD7E`).
    pub const ACCENT_HTTPS: Color = Color::rgb(0x38, 0xbd, 0x7e);
    /// Helix shield accent (`#E85D3F`).
    pub const ACCENT_SHIELD: Color = Color::rgb(0xe8, 0x5d, 0x3f);
    /// Bookmarked star accent (`#F5C542`).
    pub const ACCENT_BOOKMARK: Color = Color::rgb(0xf5, 0xc5, 0x42);
    /// Private tab accent (`#9B7CF7`).
    pub const ACCENT_PRIVATE: Color = Color::rgb(0x9b, 0x7c, 0xf7);
    /// Close hover red (`#C42B1C`).
    pub const CLOSE_HOVER: Color = Color::rgb(0xc4, 0x2b, 0x1c);
}

/// Platform-agnostic key codes used by Helix's input router and Omnibox editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyCode {
    /// Printable character(s).
    Character(String),
    /// Enter / Return.
    Enter,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Escape.
    Escape,
    /// Tab.
    Tab,
    /// Space.
    Space,
    /// Arrow Up.
    ArrowUp,
    /// Arrow Down.
    ArrowDown,
    /// Arrow Left.
    ArrowLeft,
    /// Arrow Right.
    ArrowRight,
    /// Home.
    Home,
    /// End.
    End,
    /// `PageUp`.
    PageUp,
    /// `PageDown`.
    PageDown,
    /// F5.
    F5,
    /// F11 (fullscreen toggle).
    F11,
    /// Any other key.
    Other,
}

/// Keyboard modifier flags.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Shift modifier.
    pub shift: bool,
    /// Control modifier.
    pub ctrl: bool,
    /// Alt modifier.
    pub alt: bool,
    /// Super / Meta / Windows modifier.
    pub logo: bool,
}

/// Active overlay menu state.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ActiveOverlay {
    /// No overlay open.
    #[default]
    None,
    /// Main menu open.
    MainMenu,
    /// Find-in-page bar active (`Ctrl+F`).
    FindInPage,
    /// Native Helix Shields popover panel open (`Alt+S` or Shield toolbar button).
    ShieldsPanel,
}

/// Compact read-only snapshot of a single filter list displayed in the Shields panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShieldsFilterListView {
    /// Human-readable filter list name (e.g., `easylist-core`).
    pub name: String,
    /// Number of active parsed rules in this list.
    pub rule_count: usize,
    /// Whether this list is currently enabled.
    pub enabled: bool,
    /// Short status label (`OK`, `Updating`, error summary, etc.).
    pub status: String,
}

/// Plain view-model state for the native Helix Shields toolbar badge and popover panel.
///
/// Decoupled from `helix-adblock` so `chrome.rs` builds cleanly with or without `servo-engine`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShieldsPanelState {
    /// True while the Shields popover panel overlay is visible.
    pub open: bool,
    /// Global ad-blocking toggle.
    pub global_adblock: bool,
    /// Global tracker-protection toggle.
    pub global_tracking: bool,
    /// Global cosmetic CSS filtering toggle.
    pub global_cosmetic: bool,
    /// Normalized host of the active tab (empty on internal pages).
    pub site_host: String,
    /// Effective Shields state for the active site (`true` = active, `false` = allowlisted).
    pub site_shields_enabled: bool,
    /// Number of blocked requests on the active tab.
    pub site_blocked_count: u64,
    /// Total blocked requests across all tabs in the current session.
    pub session_blocked_count: u64,
    /// Total active filter rules currently loaded.
    pub active_rules: usize,
    /// Blocked request counts grouped by resource type (e.g., `("script", 12)`).
    pub blocked_by_type: Vec<(String, u64)>,
    /// Summary rows for active filter lists.
    pub filter_lists: Vec<ShieldsFilterListView>,
    /// Latest filter-list update status string.
    pub update_status: String,
    /// Most recent inline error message from a Shields toggle or update, if any.
    pub last_error: Option<String>,
}

impl Default for ShieldsPanelState {
    fn default() -> Self {
        Self {
            open: false,
            global_adblock: true,
            global_tracking: true,
            global_cosmetic: true,
            site_host: String::new(),
            site_shields_enabled: true,
            site_blocked_count: 0,
            session_blocked_count: 0,
            active_rules: 0,
            blocked_by_type: Vec::new(),
            filter_lists: Vec::new(),
            update_status: String::from("Ready"),
            last_error: None,
        }
    }
}

impl ShieldsPanelState {
    /// True when Shields is effectively protecting the active site.
    pub const fn is_effectively_active(&self) -> bool {
        self.site_shields_enabled
            && (self.global_adblock || self.global_tracking || self.global_cosmetic)
    }
}

/// Cursor icon hint emitted by Chrome hit testing or Servo.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CursorHint {
    /// Default arrow cursor.
    #[default]
    Default,
    /// Pointer hand.
    Pointer,
    /// Text I-beam.
    Text,
    /// North-South resize.
    ResizeNS,
    /// East-West resize.
    ResizeEW,
    /// Diagonal NE-SW resize.
    ResizeNESW,
    /// Diagonal NW-SE resize.
    ResizeNWSE,
}

/// Borderless window resize edge.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    /// North edge.
    North,
    /// South edge.
    South,
    /// West edge.
    West,
    /// East edge.
    East,
    /// North-West corner.
    NorthWest,
    /// North-East corner.
    NorthEast,
    /// South-West corner.
    SouthWest,
    /// South-East corner.
    SouthEast,
}

/// OS window command emitted by frameless window controls.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WindowCommand {
    /// Minimize window.
    Minimize,
    /// Toggle maximize / restore.
    ToggleMaximize,
    /// Close window.
    Close,
    /// Start drag-move.
    StartDrag,
    /// Start edge resize.
    StartResize(ResizeEdge),
}

/// Tab metadata mirrored into [`BrowserChromeState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabUiInfo {
    /// Stable tab ID.
    pub id: u64,
    /// Tab title text.
    pub title: String,
    /// Tab URL text.
    pub url: String,
    /// True while loading.
    pub is_loading: bool,
    /// True if displaying internal New Tab Page.
    pub is_new_tab: bool,
    /// Accent color for favicon dot.
    pub accent: Color,
    /// Single-char badge inside favicon circle.
    pub badge: String,
}

/// Interactive Chrome UI hit targets.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ChromeHitTarget {
    /// Tab pill at index.
    Tab(usize),
    /// Tab close button at index.
    TabClose(usize),
    /// New tab `+` button.
    NewTab,
    /// Minimize window.
    WinMinimize,
    /// Maximize / restore window.
    WinMaximize,
    /// Close window.
    WinClose,
    /// Empty draggable tab strip region.
    TabStripEmpty,
    /// History back button.
    Back,
    /// History forward button.
    Forward,
    /// Reload / Stop button.
    ReloadOrStop,
    /// Editable Omnibox.
    AddressBar,
    /// Bookmark toggle star button inside the Omnibox.
    BookmarkToggle,
    /// Zoom indicator badge (clicks reset zoom to 100%).
    ZoomBadge,
    /// Helix Shields button + blocked-count badge in the nav toolbar.
    ShieldButton,
    /// Non-control interior region of the open Shields panel (absorbs clicks).
    ShieldsPanelBody,
    /// Per-site Shields ON/OFF toggle inside the Shields panel.
    ShieldsSiteToggle,
    /// Global ad-block toggle inside the Shields panel.
    ShieldsAdblockToggle,
    /// Global tracking-protection toggle inside the Shields panel.
    ShieldsTrackingToggle,
    /// Global cosmetic-filtering toggle inside the Shields panel.
    ShieldsCosmeticToggle,
    /// Filter list `REFRESH` button inside the Shields panel.
    ShieldsRefreshLists,
    /// Close button on the find-in-page bar.
    FindClose,
    /// Quick-launch shortcut tile on New Tab Page.
    NtpShortcut(usize),
}

/// Action emitted by Chrome UI interaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChromeAction {
    /// Navigate to user-entered URL or search query.
    NavigateInput(String),
    /// Navigate directly to a known URL.
    NavigateUrl(String),
    /// History back.
    Back,
    /// History forward.
    Forward,
    /// Reload active tab.
    Reload,
    /// Best-effort stop active load.
    Stop,
    /// Create a new tab.
    NewTab,
    /// Select tab by index.
    SelectTab(usize),
    /// Close tab by index.
    CloseTab(usize),
    /// Toggle bookmark state for the active tab.
    ToggleBookmark,
    /// Reset page zoom to 100%.
    ResetZoom,
    /// Toggle open/closed state of the native Helix Shields popover panel.
    ToggleShieldsPanel,
    /// Toggle per-site Shields protection (allowlist) for the active tab host.
    ToggleSiteShields,
    /// Toggle global ad-blocking.
    ToggleGlobalAdblock,
    /// Toggle global tracking protection.
    ToggleGlobalTracking,
    /// Toggle global cosmetic CSS filtering.
    ToggleGlobalCosmetic,
    /// Trigger a non-blocking filter-list refresh.
    RefreshShieldsLists,
    /// Close the find-in-page bar.
    CloseFindBar,
    /// Find-in-page query text updated.
    FindQueryChanged(String),
    /// OS window command.
    WindowCmd(WindowCommand),
    /// Visual-only update (hover/caret/focus).
    RedrawOnly,
}

/// Simple rectangle in logical or physical pixels.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct UiRect {
    /// Left X.
    pub x: f32,
    /// Top Y.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl UiRect {
    /// Constructs a rectangle.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// True if point `(px, py)` lies inside `[x, x+w) x [y, y+h)`.
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// Built-in quick-launch shortcut on Helix's New Tab Page.
#[derive(Copy, Clone, Debug)]
pub struct NtpShortcut {
    /// Short label.
    pub label: &'static str,
    /// Destination URL.
    pub url: &'static str,
    /// Badge character.
    pub badge: &'static str,
    /// Badge color.
    pub color: Color,
}

/// Default shortcuts displayed on the New Tab Page.
pub const DEFAULT_NTP_SHORTCUTS: &[NtpShortcut] = &[
    NtpShortcut {
        label: "Example",
        url: "https://example.com/",
        badge: "E",
        color: Color::rgb(0x42, 0x85, 0xf4),
    },
    NtpShortcut {
        label: "Google",
        url: "https://www.google.com/",
        badge: "G",
        color: Color::rgb(0x34, 0xa8, 0x53),
    },
    NtpShortcut {
        label: "GitHub",
        url: "https://github.com/",
        badge: "H",
        color: Color::rgb(0x24, 0x29, 0x2e),
    },
    NtpShortcut {
        label: "YouTube",
        url: "https://www.youtube.com/",
        badge: "Y",
        color: Color::rgb(0xff, 0x00, 0x00),
    },
    NtpShortcut {
        label: "Discord",
        url: "https://discord.com/",
        badge: "D",
        color: Color::rgb(0x58, 0x65, 0xf2),
    },
    NtpShortcut {
        label: "Facebook",
        url: "https://www.facebook.com/",
        badge: "F",
        color: Color::rgb(0x18, 0x77, 0xf2),
    },
    NtpShortcut {
        label: "Gmail",
        url: "https://mail.google.com/",
        badge: "M",
        color: Color::rgb(0xea, 0x43, 0x35),
    },
];

/// Helix-owned Chrome UI state decoupled from web content.
#[derive(Clone, Debug)]
pub struct BrowserChromeState {
    /// Total top chrome height in logical CSS pixels.
    pub height: f32,
    /// Open tabs mirrored from [`crate::TabRegistry`].
    pub tabs: Vec<TabUiInfo>,
    /// Active tab index.
    pub active_tab: usize,
    /// Omnibox editable text.
    pub address_text: String,
    /// True when Omnibox has keyboard focus.
    pub address_focused: bool,
    /// True when all text in Omnibox is selected.
    pub address_selected_all: bool,
    /// True when active tab shows internal New Tab Page.
    pub is_new_tab: bool,
    /// Current floating overlay state.
    pub overlay: ActiveOverlay,
    /// Current hover region.
    pub hovered: Option<ChromeHitTarget>,
    /// True when active URL is `https://`.
    pub is_https: bool,
    /// True when active tab can go back.
    pub can_go_back: bool,
    /// True when active tab can go forward.
    pub can_go_forward: bool,
    /// True when active tab is loading.
    pub is_loading: bool,
    /// True when OS window is maximized.
    pub is_maximized: bool,
    /// OS window title.
    pub window_title: String,
    /// Active page URL.
    pub active_url: String,
    /// Active page title.
    pub active_title: String,
    /// True when the active URL is saved in bookmarks.
    pub is_bookmarked: bool,
    /// True when the bookmarks bar is visible (`Ctrl+Shift+B`).
    pub show_bookmarks_bar: bool,
    /// Total number of saved bookmarks displayed in the bookmarks bar.
    pub bookmarks_count: usize,
    /// Current zoom percentage (`50..=300`).
    pub zoom_pct: u16,
    /// True when the find-in-page bar is open (`Ctrl+F`).
    pub find_bar_open: bool,
    /// Current find-in-page query string.
    pub find_query: String,
    /// True when the active tab is a private-browsing tab.
    pub active_tab_is_private: bool,
    /// True when the active tab renderer has crashed.
    pub active_tab_crashed: bool,
    /// True when the window is in borderless fullscreen mode (`F11`).
    pub is_fullscreen: bool,
    /// Optional short status notice shown in the bookmarks/status strip.
    pub status_message: Option<String>,
    /// Native Helix Shields toolbar badge and popover panel state.
    pub shields_panel: ShieldsPanelState,
}

impl Default for BrowserChromeState {
    fn default() -> Self {
        Self::new(DEFAULT_CHROME_HEIGHT)
    }
}

impl BrowserChromeState {
    /// Creates initial dark modern Chrome UI state.
    pub fn new(height: f32) -> Self {
        Self {
            height: height.max(DEFAULT_CHROME_HEIGHT),
            tabs: Vec::new(),
            active_tab: 0,
            address_text: String::new(),
            address_focused: false,
            address_selected_all: false,
            is_new_tab: true,
            overlay: ActiveOverlay::None,
            hovered: None,
            is_https: false,
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
            is_maximized: false,
            window_title: String::from("Helix Browser"),
            active_url: String::from(NEW_TAB_URL),
            active_title: String::from(NEW_TAB_TITLE),
            is_bookmarked: false,
            show_bookmarks_bar: false,
            bookmarks_count: 0,
            zoom_pct: 100,
            find_bar_open: false,
            find_query: String::new(),
            active_tab_is_private: false,
            active_tab_crashed: false,
            is_fullscreen: false,
            status_message: None,
            shields_panel: ShieldsPanelState::default(),
        }
    }

    /// Recomputes `self.height` based on visible optional Chrome bars.
    pub fn recompute_height(&mut self) {
        let mut h = DEFAULT_CHROME_HEIGHT;
        if self.show_bookmarks_bar {
            h += BOOKMARKS_BAR_HEIGHT;
        }
        if self.find_bar_open {
            h += FIND_BAR_HEIGHT;
        }
        self.height = h;
    }

    /// Toggles visibility of the bookmarks bar (`Ctrl+Shift+B`).
    pub fn toggle_bookmarks_bar(&mut self) {
        self.show_bookmarks_bar = !self.show_bookmarks_bar;
        self.recompute_height();
    }

    /// Opens and focuses the find-in-page bar (`Ctrl+F`).
    pub fn open_find_bar(&mut self) {
        self.find_bar_open = true;
        self.address_focused = false;
        self.overlay = ActiveOverlay::FindInPage;
        self.recompute_height();
    }

    /// Closes the find-in-page bar.
    pub fn close_find_bar(&mut self) {
        self.find_bar_open = false;
        if self.overlay == ActiveOverlay::FindInPage {
            self.overlay = ActiveOverlay::None;
        }
        self.recompute_height();
    }

    /// Opens the native Helix Shields popover panel overlay.
    pub fn open_shields_panel(&mut self) {
        self.shields_panel.open = true;
        self.address_focused = false;
        self.overlay = ActiveOverlay::ShieldsPanel;
    }

    /// Closes the native Helix Shields popover panel overlay.
    pub fn close_shields_panel(&mut self) {
        self.shields_panel.open = false;
        if self.overlay == ActiveOverlay::ShieldsPanel {
            self.overlay = if self.find_bar_open {
                ActiveOverlay::FindInPage
            } else {
                ActiveOverlay::None
            };
        }
    }

    /// Toggles the native Helix Shields popover panel overlay and returns whether it is now open.
    pub fn toggle_shields_panel(&mut self) -> bool {
        if self.shields_panel.open {
            self.close_shields_panel();
            false
        } else {
            self.open_shields_panel();
            true
        }
    }

    /// Logical bounding rectangle of the open Shields panel overlay (zero-sized when closed).
    pub fn shields_panel_rect(&self, win_w: f32, win_h: f32) -> UiRect {
        self.layout_for_viewport(win_w, win_h).shields_panel.panel
    }

    /// Handles a key-down while the find-in-page bar is open.
    pub fn handle_find_key(
        &mut self,
        key: &KeyCode,
        text: Option<&str>,
        mods: Modifiers,
    ) -> Option<ChromeAction> {
        if !self.find_bar_open {
            return None;
        }
        match key {
            KeyCode::Escape => {
                self.close_find_bar();
                Some(ChromeAction::CloseFindBar)
            }
            KeyCode::Enter => Some(ChromeAction::FindQueryChanged(self.find_query.clone())),
            KeyCode::Backspace => {
                self.find_query.pop();
                Some(ChromeAction::FindQueryChanged(self.find_query.clone()))
            }
            KeyCode::Space => {
                if self.find_query.len() < 256 {
                    self.find_query.push(' ');
                }
                Some(ChromeAction::FindQueryChanged(self.find_query.clone()))
            }
            _ => {
                if let Some(t) = text {
                    if !mods.ctrl && !mods.alt && t.chars().all(|c| !c.is_control()) {
                        if self.find_query.len() + t.len() <= 256 {
                            self.find_query.push_str(t);
                        }
                        return Some(ChromeAction::FindQueryChanged(self.find_query.clone()));
                    }
                }
                None
            }
        }
    }

    /// Updates Omnibox text unless user is actively editing it (unless `force` is true).
    pub fn set_url(&mut self, url: &str, force: bool) {
        if force || !self.address_focused {
            if url.eq_ignore_ascii_case(NEW_TAB_URL) {
                self.address_text.clear();
            } else {
                url.clone_into(&mut self.address_text);
            }
        }
    }

    /// Focuses and selects all text inside the Omnibox.
    pub fn focus_address_bar(&mut self) {
        self.address_focused = true;
        self.address_selected_all = true;
    }

    /// Computes Chrome layout rectangles for window width `win_w`.
    pub fn layout(&self, win_w: f32) -> ChromeLayout {
        self.layout_for_viewport(win_w, 760.0)
    }

    /// Computes Chrome and Shields popover layout rectangles for viewport `(win_w, win_h)`.
    #[allow(clippy::too_many_lines)]
    pub fn layout_for_viewport(&self, win_w: f32, win_h: f32) -> ChromeLayout {
        let w = win_w.max(360.0);
        let h = win_h.max(DEFAULT_CHROME_HEIGHT + 120.0);
        let win_btn_w = 42.0_f32;
        let win_close = UiRect::new(w - win_btn_w, 0.0, win_btn_w, TAB_BAR_HEIGHT);
        let win_max = UiRect::new(w - win_btn_w * 2.0, 0.0, win_btn_w, TAB_BAR_HEIGHT);
        let win_min = UiRect::new(w - win_btn_w * 3.0, 0.0, win_btn_w, TAB_BAR_HEIGHT);

        let right_reserved = win_btn_w * 3.0 + 44.0;
        let avail = (w - right_reserved - 12.0).max(120.0);
        let count = self.tabs.len().max(1) as f32;
        let tab_w = (avail / count).clamp(64.0, 220.0);

        let mut tabs = Vec::with_capacity(self.tabs.len());
        let mut x = 6.0_f32;
        for _ in 0..self.tabs.len() {
            let pill = UiRect::new(x, 5.0, (tab_w - 4.0).max(48.0), TAB_BAR_HEIGHT - 5.0);
            let close = UiRect::new(pill.x + pill.w - 22.0, pill.y + 7.0, 18.0, 18.0);
            tabs.push((pill, close));
            x += tab_w;
        }
        let new_tab = UiRect::new(x + 4.0, 7.0, 26.0, 26.0);

        let nav_y = TAB_BAR_HEIGHT;
        let back = UiRect::new(8.0, nav_y + 7.0, 30.0, 30.0);
        let forward = UiRect::new(40.0, nav_y + 7.0, 30.0, 30.0);
        let reload = UiRect::new(72.0, nav_y + 7.0, 30.0, 30.0);
        let addr_x = 112.0_f32;

        let badge = format_shield_badge(self.shields_panel.site_blocked_count);
        let shield_w = match badge.len() {
            0 => 32.0,
            1 => 44.0,
            2 => 50.0,
            _ => 58.0,
        };
        let shield_button = UiRect::new(w - shield_w - 10.0, nav_y + 7.0, shield_w, 30.0);

        let zoom_reserve = if self.zoom_pct == 100 { 0.0 } else { 52.0 };
        let addr_w = (w - addr_x - 10.0 - shield_w - 8.0 - zoom_reserve).max(100.0);
        let address_bar = UiRect::new(addr_x, nav_y + 6.0, addr_w, 32.0);
        let bookmark = UiRect::new(addr_x + addr_w - 28.0, nav_y + 10.0, 24.0, 24.0);
        let zoom_badge = if self.zoom_pct == 100 {
            UiRect::new(0.0, 0.0, 0.0, 0.0)
        } else {
            UiRect::new(shield_button.x - 50.0, nav_y + 9.0, 44.0, 26.0)
        };
        let find_close = if self.find_bar_open {
            let fy = DEFAULT_CHROME_HEIGHT
                + if self.show_bookmarks_bar {
                    BOOKMARKS_BAR_HEIGHT
                } else {
                    0.0
                };
            UiRect::new(w - 34.0, fy + 7.0, 20.0, 20.0)
        } else {
            UiRect::new(0.0, 0.0, 0.0, 0.0)
        };

        let shields_panel = if self.shields_panel.open {
            let pw = 300.0_f32.min((w - 16.0).max(240.0));
            let px = (w - pw - 10.0).max(8.0);
            let py = DEFAULT_CHROME_HEIGHT + 4.0;
            let list_rows = self.shields_panel.filter_lists.len().clamp(1, 5) as f32;
            let err_h = if self.shields_panel.last_error.is_some() {
                18.0
            } else {
                0.0
            };
            // Header (46) + div (1) + site (54) + div (1) + global (100) + div (1)
            // + stats (46) + div (1) + lists hdr (20) + rows + update row (30) + err + pad (10).
            let raw_ph = 46.0
                + 1.0
                + 54.0
                + 1.0
                + 100.0
                + 1.0
                + 46.0
                + 1.0
                + 20.0
                + list_rows * 16.0
                + 30.0
                + err_h
                + 10.0;
            let ph = raw_ph.min((h - py - 8.0).max(220.0));
            let toggle_w = 46.0_f32;
            let toggle_h = 20.0_f32;
            let toggle_x = px + pw - toggle_w - 12.0;

            let site_y = py + 47.0;
            let site_toggle = UiRect::new(toggle_x, site_y + 8.0, toggle_w, toggle_h);
            let global_y = site_y + 55.0 + 18.0;
            let adblock_toggle = UiRect::new(toggle_x, global_y + 3.0, toggle_w, toggle_h);
            let tracking_toggle = UiRect::new(toggle_x, global_y + 30.0, toggle_w, toggle_h);
            let cosmetic_toggle = UiRect::new(toggle_x, global_y + 57.0, toggle_w, toggle_h);
            let stats_y = py + 47.0 + 55.0 + 101.0;
            let lists_y = stats_y + 47.0;
            let refresh_y = lists_y + 20.0 + list_rows * 16.0 + 6.0;
            let refresh_button = UiRect::new(px + pw - 74.0, refresh_y, 62.0, 20.0);

            ShieldsPanelLayout {
                panel: UiRect::new(px, py, pw, ph),
                site_toggle,
                adblock_toggle,
                tracking_toggle,
                cosmetic_toggle,
                refresh_button,
            }
        } else {
            ShieldsPanelLayout::default()
        };

        ChromeLayout {
            tabs,
            new_tab,
            win_min,
            win_max,
            win_close,
            back,
            forward,
            reload,
            address_bar,
            bookmark,
            zoom_badge,
            shield_button,
            shields_panel,
            find_close,
        }
    }

    /// Hit tests logical `(x, y)` against Chrome bars, Shields panel, and (if active) NTP shortcuts.
    pub fn hit_test(&self, win_w: f32, win_h: f32, x: f32, y: f32) -> Option<ChromeHitTarget> {
        let lay = self.layout_for_viewport(win_w, win_h);
        if y < TAB_BAR_HEIGHT {
            if lay.win_close.contains(x, y) {
                return Some(ChromeHitTarget::WinClose);
            }
            if lay.win_max.contains(x, y) {
                return Some(ChromeHitTarget::WinMaximize);
            }
            if lay.win_min.contains(x, y) {
                return Some(ChromeHitTarget::WinMinimize);
            }
            if lay.new_tab.contains(x, y) {
                return Some(ChromeHitTarget::NewTab);
            }
            for (i, (pill, close)) in lay.tabs.iter().enumerate() {
                if close.contains(x, y) {
                    return Some(ChromeHitTarget::TabClose(i));
                }
                if pill.contains(x, y) {
                    return Some(ChromeHitTarget::Tab(i));
                }
            }
            return Some(ChromeHitTarget::TabStripEmpty);
        }
        // Check open Shields popover BEFORE lower Chrome bars / NTP tiles so it captures cleanly.
        if self.shields_panel.open && lay.shields_panel.panel.contains(x, y) {
            let sp = lay.shields_panel;
            if sp.site_toggle.contains(x, y) {
                return Some(ChromeHitTarget::ShieldsSiteToggle);
            }
            if sp.adblock_toggle.contains(x, y) {
                return Some(ChromeHitTarget::ShieldsAdblockToggle);
            }
            if sp.tracking_toggle.contains(x, y) {
                return Some(ChromeHitTarget::ShieldsTrackingToggle);
            }
            if sp.cosmetic_toggle.contains(x, y) {
                return Some(ChromeHitTarget::ShieldsCosmeticToggle);
            }
            if sp.refresh_button.contains(x, y) {
                return Some(ChromeHitTarget::ShieldsRefreshLists);
            }
            return Some(ChromeHitTarget::ShieldsPanelBody);
        }
        if y < self.height {
            if y < DEFAULT_CHROME_HEIGHT {
                if lay.back.contains(x, y) {
                    return Some(ChromeHitTarget::Back);
                }
                if lay.forward.contains(x, y) {
                    return Some(ChromeHitTarget::Forward);
                }
                if lay.reload.contains(x, y) {
                    return Some(ChromeHitTarget::ReloadOrStop);
                }
                if lay.shield_button.contains(x, y) {
                    return Some(ChromeHitTarget::ShieldButton);
                }
                if lay.bookmark.contains(x, y) {
                    return Some(ChromeHitTarget::BookmarkToggle);
                }
                if lay.zoom_badge.contains(x, y) {
                    return Some(ChromeHitTarget::ZoomBadge);
                }
                if lay.address_bar.contains(x, y) {
                    return Some(ChromeHitTarget::AddressBar);
                }
                return None;
            }
            if self.find_bar_open && lay.find_close.contains(x, y) {
                return Some(ChromeHitTarget::FindClose);
            }
            return None;
        }
        if self.is_new_tab && y < win_h {
            for (idx, rect) in ntp_tile_rects(win_w, self.height) {
                if rect.contains(x, y) {
                    return Some(ChromeHitTarget::NtpShortcut(idx));
                }
            }
        }
        None
    }

    /// Handles a left mouse click inside Chrome, Shields panel, or New Tab Page.
    pub fn handle_click(&mut self, win_w: f32, win_h: f32, x: f32, y: f32) -> Option<ChromeAction> {
        let Some(hit) = self.hit_test(win_w, win_h, x, y) else {
            if self.shields_panel.open {
                self.close_shields_panel();
                return Some(ChromeAction::RedrawOnly);
            }
            return None;
        };
        if self.shields_panel.open
            && !matches!(
                hit,
                ChromeHitTarget::ShieldButton
                    | ChromeHitTarget::ShieldsPanelBody
                    | ChromeHitTarget::ShieldsSiteToggle
                    | ChromeHitTarget::ShieldsAdblockToggle
                    | ChromeHitTarget::ShieldsTrackingToggle
                    | ChromeHitTarget::ShieldsCosmeticToggle
                    | ChromeHitTarget::ShieldsRefreshLists
            )
        {
            self.close_shields_panel();
        }
        self.address_focused = matches!(hit, ChromeHitTarget::AddressBar);
        match hit {
            ChromeHitTarget::Tab(i) => Some(ChromeAction::SelectTab(i)),
            ChromeHitTarget::TabClose(i) => Some(ChromeAction::CloseTab(i)),
            ChromeHitTarget::NewTab => Some(ChromeAction::NewTab),
            ChromeHitTarget::WinMinimize => Some(ChromeAction::WindowCmd(WindowCommand::Minimize)),
            ChromeHitTarget::WinMaximize => {
                Some(ChromeAction::WindowCmd(WindowCommand::ToggleMaximize))
            }
            ChromeHitTarget::WinClose => Some(ChromeAction::WindowCmd(WindowCommand::Close)),
            ChromeHitTarget::TabStripEmpty => {
                Some(ChromeAction::WindowCmd(WindowCommand::StartDrag))
            }
            ChromeHitTarget::Back => Some(ChromeAction::Back),
            ChromeHitTarget::Forward => Some(ChromeAction::Forward),
            ChromeHitTarget::ReloadOrStop => Some(if self.is_loading {
                ChromeAction::Stop
            } else {
                ChromeAction::Reload
            }),
            ChromeHitTarget::AddressBar => {
                self.address_selected_all = true;
                Some(ChromeAction::RedrawOnly)
            }
            ChromeHitTarget::BookmarkToggle => Some(ChromeAction::ToggleBookmark),
            ChromeHitTarget::ZoomBadge => Some(ChromeAction::ResetZoom),
            ChromeHitTarget::ShieldButton => {
                self.toggle_shields_panel();
                Some(ChromeAction::ToggleShieldsPanel)
            }
            ChromeHitTarget::ShieldsPanelBody => Some(ChromeAction::RedrawOnly),
            ChromeHitTarget::ShieldsSiteToggle => Some(ChromeAction::ToggleSiteShields),
            ChromeHitTarget::ShieldsAdblockToggle => Some(ChromeAction::ToggleGlobalAdblock),
            ChromeHitTarget::ShieldsTrackingToggle => Some(ChromeAction::ToggleGlobalTracking),
            ChromeHitTarget::ShieldsCosmeticToggle => Some(ChromeAction::ToggleGlobalCosmetic),
            ChromeHitTarget::ShieldsRefreshLists => Some(ChromeAction::RefreshShieldsLists),
            ChromeHitTarget::FindClose => {
                self.close_find_bar();
                Some(ChromeAction::CloseFindBar)
            }
            ChromeHitTarget::NtpShortcut(idx) => DEFAULT_NTP_SHORTCUTS
                .get(idx)
                .map(|s| ChromeAction::NavigateUrl(s.url.to_owned())),
        }
    }

    /// Handles a key-down while the Omnibox has focus.
    pub fn handle_address_key(
        &mut self,
        key: &KeyCode,
        text: Option<&str>,
        mods: Modifiers,
    ) -> Option<ChromeAction> {
        if !self.address_focused {
            return None;
        }
        if mods.ctrl && matches!(key, KeyCode::Character(c) if c.eq_ignore_ascii_case("a")) {
            self.address_selected_all = true;
            return Some(ChromeAction::RedrawOnly);
        }
        match key {
            KeyCode::Enter => {
                self.address_selected_all = false;
                Some(ChromeAction::NavigateInput(self.address_text.clone()))
            }
            KeyCode::Backspace => {
                if self.address_selected_all {
                    self.address_text.clear();
                    self.address_selected_all = false;
                } else {
                    self.address_text.pop();
                }
                Some(ChromeAction::RedrawOnly)
            }
            KeyCode::Delete => {
                if self.address_selected_all {
                    self.address_text.clear();
                    self.address_selected_all = false;
                }
                Some(ChromeAction::RedrawOnly)
            }
            KeyCode::Space => {
                if self.address_selected_all {
                    self.address_text.clear();
                    self.address_selected_all = false;
                }
                self.address_text.push(' ');
                Some(ChromeAction::RedrawOnly)
            }
            _ => {
                if let Some(t) = text {
                    if !mods.ctrl && !mods.alt && t.chars().all(|c| !c.is_control()) {
                        if self.address_selected_all {
                            self.address_text.clear();
                            self.address_selected_all = false;
                        }
                        if self.address_text.len() + t.len() <= 2048 {
                            self.address_text.push_str(t);
                        }
                        return Some(ChromeAction::RedrawOnly);
                    }
                }
                None
            }
        }
    }

    /// Cursor icon hint for the current Chrome hover target.
    pub fn cursor_hint(&self) -> CursorHint {
        match self.hovered {
            Some(ChromeHitTarget::AddressBar) => CursorHint::Text,
            Some(ChromeHitTarget::TabStripEmpty | ChromeHitTarget::ShieldsPanelBody) | None => {
                CursorHint::Default
            }
            Some(_) => CursorHint::Pointer,
        }
    }
}

/// Precomputed hit rectangles for the open Helix Shields popover panel.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ShieldsPanelLayout {
    /// Outer panel bounding box (zero-sized when closed).
    pub panel: UiRect,
    /// Per-site Shields ON/OFF toggle button.
    pub site_toggle: UiRect,
    /// Global ad-block toggle button.
    pub adblock_toggle: UiRect,
    /// Global tracking-protection toggle button.
    pub tracking_toggle: UiRect,
    /// Global cosmetic-filtering toggle button.
    pub cosmetic_toggle: UiRect,
    /// Filter-list `REFRESH` button.
    pub refresh_button: UiRect,
}

/// Precomputed Chrome layout rectangles.
#[derive(Clone, Debug)]
pub struct ChromeLayout {
    /// Tab pill + close button rectangles.
    pub tabs: Vec<(UiRect, UiRect)>,
    /// New tab `+` button.
    pub new_tab: UiRect,
    /// Minimize button.
    pub win_min: UiRect,
    /// Maximize button.
    pub win_max: UiRect,
    /// Close button.
    pub win_close: UiRect,
    /// Back button.
    pub back: UiRect,
    /// Forward button.
    pub forward: UiRect,
    /// Reload/Stop button.
    pub reload: UiRect,
    /// Omnibox rectangle.
    pub address_bar: UiRect,
    /// Bookmark toggle button rectangle inside Omnibox.
    pub bookmark: UiRect,
    /// Zoom reset badge rectangle (zero-sized when zoom == 100%).
    pub zoom_badge: UiRect,
    /// Helix Shields button + badge rectangle on the right side of the nav bar.
    pub shield_button: UiRect,
    /// Open Shields popover panel layout (zero-sized when closed).
    pub shields_panel: ShieldsPanelLayout,
    /// Find-in-page close button rectangle (zero-sized when closed).
    pub find_close: UiRect,
}

fn format_shield_badge(count: u64) -> String {
    match count {
        0 => String::new(),
        1..=999 => count.to_string(),
        1_000..=9_999 => format!("{}K", count / 1_000),
        _ => String::from("9K+"),
    }
}

fn ntp_tile_rects(win_w: f32, chrome_h: f32) -> Vec<(usize, UiRect)> {
    let tile_w = 72.0_f32;
    let tile_h = 72.0_f32;
    let gap = 22.0_f32;
    let count = DEFAULT_NTP_SHORTCUTS.len();
    let total_w = (count as f32) * tile_w + ((count.saturating_sub(1)) as f32) * gap;
    let start_x = ((win_w - total_w) * 0.5).max(24.0);
    let y = chrome_h + 168.0;
    (0..count)
        .map(|i| {
            (
                i,
                UiRect::new(start_x + (i as f32) * (tile_w + gap), y, tile_w, tile_h),
            )
        })
        .collect()
}

/// Resolves raw Omnibox input into an HTTP(S)/internal URL or search URL using `search_url_prefix`.
pub fn resolve_omnibox_with_search_base(raw: &str, search_url_prefix: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(NEW_TAB_URL) {
        return String::from(NEW_TAB_URL);
    }
    if trimmed.contains("://")
        || trimmed.eq_ignore_ascii_case("about:blank")
        || trimmed.to_ascii_lowercase().starts_with("javascript:")
        || trimmed.to_ascii_lowercase().starts_with("vbscript:")
        || trimmed.to_ascii_lowercase().starts_with("file:")
        || trimmed.to_ascii_lowercase().starts_with("data:")
    {
        return trimmed.to_owned();
    }
    if !trimmed.contains(' ') && (trimmed.contains('.') || trimmed.starts_with("localhost")) {
        return format!("https://{trimmed}");
    }
    let encoded: String = trimmed
        .bytes()
        .flat_map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                vec![b as char]
            }
            b' ' => vec!['+'],
            other => format!("%{other:02X}").chars().collect(),
        })
        .collect();
    format!("{search_url_prefix}{encoded}")
}

/// Resolves raw Omnibox input into an HTTP(S)/internal URL or search URL (Google default).
pub fn resolve_omnibox_or_search(raw: &str) -> String {
    resolve_omnibox_with_search_base(raw, "https://www.google.com/search?q=")
}

/// Renders the dark modern Helix Chrome bars (and NTP when `state.is_new_tab`) into RGBA8.
#[allow(clippy::too_many_lines)]
pub fn rasterize_chrome_rgba(
    state: &BrowserChromeState,
    phys_w: u32,
    phys_h: u32,
    scale: f32,
) -> Vec<u8> {
    let mut buf = vec![0_u8; (phys_w as usize) * (phys_h as usize) * 4];
    let safe_scale = scale.max(0.5);
    let lw = phys_w as f32 / safe_scale;
    let lh = phys_h as f32 / safe_scale;
    let lay = state.layout_for_viewport(lw, lh);

    // 1. Background fill.
    let chrome_px = (state.height * scale).round() as u32;
    fill_rect(
        &mut buf,
        phys_w,
        phys_h,
        0,
        0,
        phys_w,
        (TAB_BAR_HEIGHT * scale).round() as u32,
        theme::TAB_STRIP_BG,
    );
    fill_rect(
        &mut buf,
        phys_w,
        phys_h,
        0,
        (TAB_BAR_HEIGHT * scale).round() as u32,
        phys_w,
        chrome_px.saturating_sub((TAB_BAR_HEIGHT * scale).round() as u32),
        theme::NAV_BAR_BG,
    );
    fill_rect(
        &mut buf,
        phys_w,
        phys_h,
        0,
        chrome_px.saturating_sub(1),
        phys_w,
        1,
        theme::NAV_BAR_BORDER,
    );

    if state.is_new_tab {
        fill_rect(
            &mut buf,
            phys_w,
            phys_h,
            0,
            chrome_px,
            phys_w,
            phys_h.saturating_sub(chrome_px),
            theme::NTP_CANVAS,
        );
        // Centered Helix hero logo + wordmark above shortcuts.
        let logo_sz = (72.0 * scale).round() as u32;
        let logo_x = ((phys_w.saturating_sub(logo_sz)) / 2) as i32;
        let logo_y = chrome_px as i32 + (44.0 * scale).round() as i32;
        if let Some((sw, sh, srgba)) = helix_icon_rgba_128() {
            blit_rgba_scaled(
                &mut buf, phys_w, phys_h, srgba, *sw, *sh, logo_x, logo_y, logo_sz, logo_sz,
            );
        }
        let wm_scale = (2.0 * scale).round().max(1.0) as u32;
        let wm = "HELIX";
        let wm_w = (wm.len() as u32 * 6 - 1) * wm_scale;
        let wm_x = ((phys_w.saturating_sub(wm_w)) / 2) as i32;
        let wm_y = logo_y + logo_sz as i32 + (14.0 * scale).round() as i32;
        draw_text(
            &mut buf,
            phys_w,
            phys_h,
            wm,
            wm_x,
            wm_y,
            wm_scale,
            theme::TEXT_PRIMARY,
            wm.len(),
        );
        for (idx, r) in ntp_tile_rects(lw, state.height) {
            let sc = &DEFAULT_NTP_SHORTCUTS[idx];
            let rx = (r.x * scale) as i32;
            let ry = (r.y * scale) as i32;
            let rw = (r.w * scale) as u32;
            let rh = (r.h * scale) as u32;
            fill_round_rect(
                &mut buf,
                phys_w,
                phys_h,
                rx,
                ry,
                rw,
                rh,
                (12.0 * scale) as i32,
                theme::NTP_TILE_BG,
            );
            let bs = (32.0 * scale) as u32;
            let bx = rx + ((rw.saturating_sub(bs)) / 2) as i32;
            let by = ry + ((rh.saturating_sub(bs)) / 2) as i32;
            fill_round_rect(
                &mut buf,
                phys_w,
                phys_h,
                bx,
                by,
                bs,
                bs,
                (8.0 * scale) as i32,
                sc.color,
            );
            draw_text(
                &mut buf,
                phys_w,
                phys_h,
                sc.badge,
                bx + (bs as i32) / 2 - (3.0 * scale) as i32,
                by + (bs as i32) / 2 - (5.0 * scale) as i32,
                (1.5 * scale).round().max(1.0) as u32,
                theme::TEXT_PRIMARY,
                16,
            );
            draw_text(
                &mut buf,
                phys_w,
                phys_h,
                sc.label,
                rx + 4,
                ry + rh as i32 + (8.0 * scale) as i32,
                scale.round().max(1.0) as u32,
                theme::TEXT_PRIMARY,
                12,
            );
        }
    }

    // 2. Tab pills.
    for (i, (pill, close)) in lay.tabs.iter().enumerate() {
        let Some(tab) = state.tabs.get(i) else {
            continue;
        };
        let is_active = i == state.active_tab;
        let bg = if is_active {
            theme::TAB_ACTIVE_BG
        } else if state.hovered == Some(ChromeHitTarget::Tab(i)) {
            theme::TAB_HOVER_BG
        } else {
            theme::TAB_STRIP_BG
        };
        let px = (pill.x * scale) as i32;
        let py = (pill.y * scale) as i32;
        let pw = (pill.w * scale) as u32;
        let ph = (pill.h * scale) as u32;
        fill_round_rect(
            &mut buf,
            phys_w,
            phys_h,
            px,
            py,
            pw,
            ph,
            (7.0 * scale) as i32,
            bg,
        );
        if !is_active {
            fill_rect(
                &mut buf,
                phys_w,
                phys_h,
                (px + pw as i32).max(0) as u32,
                (py + 8).max(0) as u32,
                1,
                ph.saturating_sub(14),
                theme::TAB_DIVIDER,
            );
        }
        // Favicon dot (or Helix logo on internal New Tab pages).
        let dot = (14.0 * scale) as u32;
        let fav_x = px + 8;
        let fav_y = py + ((ph.saturating_sub(dot)) / 2) as i32;
        if let (true, Some((sw, sh, srgba))) = (tab.is_new_tab, helix_icon_rgba_64()) {
            blit_rgba_scaled(
                &mut buf, phys_w, phys_h, srgba, *sw, *sh, fav_x, fav_y, dot, dot,
            );
        } else {
            fill_round_rect(
                &mut buf,
                phys_w,
                phys_h,
                fav_x,
                fav_y,
                dot,
                dot,
                (4.0 * scale) as i32,
                tab.accent,
            );
        }
        // Title text.
        let max_chars = ((pill.w - 50.0) / 6.5).max(3.0) as usize;
        draw_text(
            &mut buf,
            phys_w,
            phys_h,
            &tab.title,
            px + 8 + dot as i32 + 6,
            py + ((ph.saturating_sub(7)) / 2) as i32,
            scale.round().max(1.0) as u32,
            if is_active {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_SECONDARY
            },
            max_chars,
        );
        // Close glyph `x`.
        let cx = (close.x * scale) as i32;
        let cy = (close.y * scale) as i32;
        let cw = (close.w * scale) as u32;
        let ch = (close.h * scale) as u32;
        if state.hovered == Some(ChromeHitTarget::TabClose(i)) {
            fill_round_rect(
                &mut buf,
                phys_w,
                phys_h,
                cx,
                cy,
                cw,
                ch,
                4,
                theme::CLOSE_HOVER,
            );
        }
        draw_text(
            &mut buf,
            phys_w,
            phys_h,
            "x",
            cx + 6,
            cy + 5,
            scale.round().max(1.0) as u32,
            theme::TEXT_SECONDARY,
            1,
        );
    }

    // New tab `+`.
    draw_text(
        &mut buf,
        phys_w,
        phys_h,
        "+",
        ((lay.new_tab.x + 8.0) * scale) as i32,
        ((lay.new_tab.y + 8.0) * scale) as i32,
        scale.round().max(1.0) as u32,
        theme::TEXT_PRIMARY,
        1,
    );

    // Frameless window controls (-, [], x).
    for (rect, label, is_close) in [
        (lay.win_min, "-", false),
        (lay.win_max, "O", false),
        (lay.win_close, "X", true),
    ] {
        let hovered = matches!(
            (is_close, label, state.hovered),
            (true, _, Some(ChromeHitTarget::WinClose))
                | (false, "-", Some(ChromeHitTarget::WinMinimize))
                | (false, "O", Some(ChromeHitTarget::WinMaximize))
        );
        if hovered {
            fill_rect(
                &mut buf,
                phys_w,
                phys_h,
                (rect.x * scale) as u32,
                (rect.y * scale) as u32,
                (rect.w * scale) as u32,
                (rect.h * scale) as u32,
                if is_close {
                    theme::CLOSE_HOVER
                } else {
                    theme::TAB_HOVER_BG
                },
            );
        }
        draw_text(
            &mut buf,
            phys_w,
            phys_h,
            label,
            ((rect.x + 17.0) * scale) as i32,
            ((rect.y + 15.0) * scale) as i32,
            scale.round().max(1.0) as u32,
            theme::TEXT_PRIMARY,
            1,
        );
    }

    // 3. Navigation buttons (<, >, R/S) and Omnibox.
    let btn_color = |enabled: bool| {
        if enabled {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_MUTED
        }
    };
    draw_text(
        &mut buf,
        phys_w,
        phys_h,
        "<",
        ((lay.back.x + 11.0) * scale) as i32,
        ((lay.back.y + 11.0) * scale) as i32,
        scale.round().max(1.0) as u32,
        btn_color(state.can_go_back),
        1,
    );
    draw_text(
        &mut buf,
        phys_w,
        phys_h,
        ">",
        ((lay.forward.x + 11.0) * scale) as i32,
        ((lay.forward.y + 11.0) * scale) as i32,
        scale.round().max(1.0) as u32,
        btn_color(state.can_go_forward),
        1,
    );
    draw_text(
        &mut buf,
        phys_w,
        phys_h,
        if state.is_loading { "X" } else { "R" },
        ((lay.reload.x + 11.0) * scale) as i32,
        ((lay.reload.y + 11.0) * scale) as i32,
        scale.round().max(1.0) as u32,
        if state.is_loading {
            theme::ACCENT_SHIELD
        } else {
            theme::TEXT_PRIMARY
        },
        1,
    );

    let ox = (lay.address_bar.x * scale) as i32;
    let oy = (lay.address_bar.y * scale) as i32;
    let ow = (lay.address_bar.w * scale) as u32;
    let oh = (lay.address_bar.h * scale) as u32;
    let border = if state.address_focused {
        theme::OMNIBOX_BORDER_FOCUS
    } else {
        theme::OMNIBOX_BORDER_IDLE
    };
    fill_round_rect(
        &mut buf,
        phys_w,
        phys_h,
        ox,
        oy,
        ow,
        oh,
        (14.0 * scale) as i32,
        border,
    );
    fill_round_rect(
        &mut buf,
        phys_w,
        phys_h,
        ox + 1,
        oy + 1,
        ow.saturating_sub(2),
        oh.saturating_sub(2),
        (13.0 * scale) as i32,
        theme::OMNIBOX_BG,
    );
    if let (true, Some((sw, sh, srgba))) =
        (state.is_new_tab && !state.is_https, helix_icon_rgba_64())
    {
        let icon_sz = (16.0 * scale).round() as u32;
        let icon_y = oy + ((oh.saturating_sub(icon_sz)) / 2) as i32;
        blit_rgba_scaled(
            &mut buf,
            phys_w,
            phys_h,
            srgba,
            *sw,
            *sh,
            ox + (8.0 * scale).round() as i32,
            icon_y,
            icon_sz,
            icon_sz,
        );
    } else {
        let badge_col = if state.active_tab_is_private {
            theme::ACCENT_PRIVATE
        } else if state.is_https {
            theme::ACCENT_HTTPS
        } else {
            theme::ACCENT_SHIELD
        };
        fill_round_rect(
            &mut buf,
            phys_w,
            phys_h,
            ox + 10,
            oy + 9,
            (12.0 * scale) as u32,
            (12.0 * scale) as u32,
            6,
            badge_col,
        );
    }

    let url_display = if state.address_text.is_empty() {
        "Search or enter web address..."
    } else {
        state.address_text.as_str()
    };
    let text_col = if state.address_text.is_empty() {
        theme::TEXT_MUTED
    } else {
        theme::TEXT_PRIMARY
    };
    let max_url_chars = ((lay.address_bar.w - 72.0) / 6.5).max(10.0) as usize;
    draw_text(
        &mut buf,
        phys_w,
        phys_h,
        url_display,
        ox + 30,
        oy + 12,
        scale.round().max(1.0) as u32,
        text_col,
        max_url_chars,
    );

    // Bookmark toggle star button inside Omnibox right edge.
    let bkx = (lay.bookmark.x * scale) as i32;
    let bky = (lay.bookmark.y * scale) as i32;
    if state.hovered == Some(ChromeHitTarget::BookmarkToggle) {
        fill_round_rect(
            &mut buf,
            phys_w,
            phys_h,
            bkx,
            bky,
            (lay.bookmark.w * scale) as u32,
            (lay.bookmark.h * scale) as u32,
            6,
            theme::TAB_HOVER_BG,
        );
    }
    let star_col = if state.is_bookmarked {
        theme::ACCENT_BOOKMARK
    } else {
        theme::TEXT_MUTED
    };
    draw_text(
        &mut buf,
        phys_w,
        phys_h,
        "*",
        bkx + (8.0 * scale) as i32,
        bky + (8.0 * scale) as i32,
        scale.round().max(1.0) as u32,
        star_col,
        1,
    );

    // Optional Zoom badge (only when zoom != 100%).
    if state.zoom_pct != 100 {
        let zx = (lay.zoom_badge.x * scale) as i32;
        let zy = (lay.zoom_badge.y * scale) as i32;
        let zw = (lay.zoom_badge.w * scale) as u32;
        let zh = (lay.zoom_badge.h * scale) as u32;
        fill_round_rect(
            &mut buf,
            phys_w,
            phys_h,
            zx,
            zy,
            zw,
            zh,
            6,
            if state.hovered == Some(ChromeHitTarget::ZoomBadge) {
                theme::TAB_ACTIVE_BG
            } else {
                theme::OMNIBOX_BG
            },
        );
        let zlabel = format!("{}%", state.zoom_pct);
        draw_text(
            &mut buf,
            phys_w,
            phys_h,
            &zlabel,
            zx + (6.0 * scale) as i32,
            zy + (9.0 * scale) as i32,
            scale.round().max(1.0) as u32,
            theme::TEXT_PRIMARY,
            5,
        );
    }

    // Helix Shields button + live blocked-count badge (right side of navigation toolbar).
    draw_shield_toolbar_button(
        &mut buf,
        phys_w,
        phys_h,
        safe_scale,
        state,
        &lay.shield_button,
    );

    // Optional Bookmarks summary / status bar (`Ctrl+Shift+B`).
    let mut extra_y = (DEFAULT_CHROME_HEIGHT * scale).round() as u32;
    if state.show_bookmarks_bar {
        let bh = (BOOKMARKS_BAR_HEIGHT * scale).round() as u32;
        fill_rect(
            &mut buf,
            phys_w,
            phys_h,
            0,
            extra_y,
            phys_w,
            bh,
            theme::TAB_STRIP_BG,
        );
        let msg = if let Some(ref status) = state.status_message {
            status.as_str()
        } else {
            ""
        };
        let label = if msg.is_empty() {
            format!("BOOKMARKS: {}", state.bookmarks_count)
        } else {
            format!("BOOKMARKS: {}  |  {msg}", state.bookmarks_count)
        };
        draw_text(
            &mut buf,
            phys_w,
            phys_h,
            &label,
            (12.0 * scale) as i32,
            extra_y as i32 + (9.0 * scale) as i32,
            scale.round().max(1.0) as u32,
            theme::TEXT_SECONDARY,
            ((lw - 24.0) / 6.0).max(10.0) as usize,
        );
        extra_y += bh;
    }

    // Optional Find-in-page bar (`Ctrl+F`).
    if state.find_bar_open {
        let fh = (FIND_BAR_HEIGHT * scale).round() as u32;
        fill_rect(
            &mut buf,
            phys_w,
            phys_h,
            0,
            extra_y,
            phys_w,
            fh,
            theme::NAV_BAR_BG,
        );
        let qtext = if state.find_query.is_empty() {
            "FIND: (type query...)"
        } else {
            state.find_query.as_str()
        };
        let prefix = if state.find_query.is_empty() {
            String::from(qtext)
        } else {
            format!("FIND: {qtext}")
        };
        draw_text(
            &mut buf,
            phys_w,
            phys_h,
            &prefix,
            (14.0 * scale) as i32,
            extra_y as i32 + (13.0 * scale) as i32,
            scale.round().max(1.0) as u32,
            theme::TEXT_PRIMARY,
            ((lw - 64.0) / 6.0).max(10.0) as usize,
        );
        let fcx = (lay.find_close.x * scale) as i32;
        let fcy = (lay.find_close.y * scale) as i32;
        if state.hovered == Some(ChromeHitTarget::FindClose) {
            fill_round_rect(
                &mut buf,
                phys_w,
                phys_h,
                fcx,
                fcy,
                (lay.find_close.w * scale) as u32,
                (lay.find_close.h * scale) as u32,
                4,
                theme::CLOSE_HOVER,
            );
        }
        draw_text(
            &mut buf,
            phys_w,
            phys_h,
            "x",
            fcx + (6.0 * scale) as i32,
            fcy + (6.0 * scale) as i32,
            scale.round().max(1.0) as u32,
            theme::TEXT_SECONDARY,
            1,
        );
    }

    // Native Helix Shields popover panel overlay (drawn last so it sits cleanly on top).
    if state.shields_panel.open {
        draw_shields_panel(
            &mut buf,
            phys_w,
            phys_h,
            safe_scale,
            state,
            &lay.shields_panel,
        );
    }

    buf
}

fn draw_shield_toolbar_button(
    buf: &mut [u8],
    bw: u32,
    bh: u32,
    scale: f32,
    state: &BrowserChromeState,
    rect: &UiRect,
) {
    let sx = (rect.x * scale) as i32;
    let sy = (rect.y * scale) as i32;
    let sw = (rect.w * scale) as u32;
    let sh = (rect.h * scale) as u32;
    let active = state.shields_panel.is_effectively_active();
    let is_hover = state.hovered == Some(ChromeHitTarget::ShieldButton);
    let bg = if state.shields_panel.open {
        theme::TAB_ACTIVE_BG
    } else if is_hover {
        theme::TAB_HOVER_BG
    } else {
        theme::OMNIBOX_BG
    };
    let border = if state.shields_panel.open {
        if active {
            theme::ACCENT_SHIELD
        } else {
            theme::OMNIBOX_BORDER_FOCUS
        }
    } else {
        theme::OMNIBOX_BORDER_IDLE
    };
    fill_round_rect(buf, bw, bh, sx, sy, sw, sh, (7.0 * scale) as i32, border);
    fill_round_rect(
        buf,
        bw,
        bh,
        sx + 1,
        sy + 1,
        sw.saturating_sub(2),
        sh.saturating_sub(2),
        (6.0 * scale) as i32,
        bg,
    );
    let icon_color = if active {
        theme::ACCENT_SHIELD
    } else {
        theme::TEXT_MUTED
    };
    let badge = format_shield_badge(state.shields_panel.site_blocked_count);
    let icon_x = if badge.is_empty() {
        sx + ((sw.saturating_sub((10.0 * scale) as u32)) / 2) as i32
    } else {
        sx + (7.0 * scale) as i32
    };
    let icon_y = sy + ((sh.saturating_sub((12.0 * scale) as u32)) / 2) as i32;
    draw_shield_glyph(buf, bw, bh, icon_x, icon_y, scale, icon_color);
    if !badge.is_empty() {
        let txt_col = if active {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_MUTED
        };
        let ts = scale.round().max(1.0) as u32;
        draw_text(
            buf,
            bw,
            bh,
            &badge,
            icon_x + (13.0 * scale) as i32,
            sy + ((sh.saturating_sub(7 * ts)) / 2) as i32,
            ts,
            txt_col,
            4,
        );
    }
}

fn draw_shield_glyph(buf: &mut [u8], bw: u32, bh: u32, x: i32, y: i32, scale: f32, color: Color) {
    // 9x11 crisp flat shield silhouette (zero external assets).
    const ROWS: &[&str] = &[
        "111111111",
        "111111111",
        "111111111",
        "111111111",
        "111111111",
        "011111110",
        "011111110",
        "001111100",
        "001111100",
        "000111000",
        "000010000",
    ];
    let px_sz = scale.round().max(1.0) as u32;
    for (r, row) in ROWS.iter().enumerate() {
        for (c, b) in row.bytes().enumerate() {
            if b == b'1' {
                let px = x + (c as i32) * (px_sz as i32);
                let py = y + (r as i32) * (px_sz as i32);
                if px >= 0 && py >= 0 {
                    fill_rect(buf, bw, bh, px as u32, py as u32, px_sz, px_sz, color);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_toggle_pill(
    buf: &mut [u8],
    bw: u32,
    bh: u32,
    scale: f32,
    rect: &UiRect,
    on: bool,
    hovered: bool,
    label_override: Option<&str>,
) {
    let rx = (rect.x * scale) as i32;
    let ry = (rect.y * scale) as i32;
    let rw = (rect.w * scale) as u32;
    let rh = (rect.h * scale) as u32;
    let rad = (5.0 * scale) as i32;
    let ts = scale.round().max(1.0) as u32;
    let (border, fill, txt_col, label) = if let Some(custom) = label_override {
        (
            theme::OMNIBOX_BORDER_IDLE,
            theme::OMNIBOX_BG,
            theme::TEXT_MUTED,
            custom,
        )
    } else if on {
        let f = if hovered {
            Color::rgb(0x47, 0xce, 0x8e)
        } else {
            theme::ACCENT_HTTPS
        };
        (f, f, theme::TAB_STRIP_BG, "ON")
    } else {
        let b = if hovered {
            theme::TEXT_SECONDARY
        } else {
            theme::OMNIBOX_BORDER_IDLE
        };
        (b, theme::OMNIBOX_BG, theme::TEXT_SECONDARY, "OFF")
    };
    fill_round_rect(buf, bw, bh, rx, ry, rw, rh, rad, border);
    fill_round_rect(
        buf,
        bw,
        bh,
        rx + 1,
        ry + 1,
        rw.saturating_sub(2),
        rh.saturating_sub(2),
        (rad - 1).max(0),
        fill,
    );
    let text_w = (label.len() as u32 * 6).saturating_sub(1) * ts;
    let tx = rx + ((rw.saturating_sub(text_w)) / 2) as i32;
    let ty = ry + ((rh.saturating_sub(7 * ts)) / 2) as i32;
    draw_text(buf, bw, bh, label, tx, ty, ts, txt_col, label.len());
}

#[allow(clippy::too_many_lines)]
fn draw_shields_panel(
    buf: &mut [u8],
    bw: u32,
    bh: u32,
    scale: f32,
    state: &BrowserChromeState,
    sp: &ShieldsPanelLayout,
) {
    let p = sp.panel;
    let px = (p.x * scale) as i32;
    let py = (p.y * scale) as i32;
    let pw = (p.w * scale) as u32;
    let ph = (p.h * scale) as u32;
    if pw == 0 || ph == 0 {
        return;
    }
    let ts = scale.round().max(1.0) as u32;
    let pad_x = px + (12.0 * scale) as i32;
    let panel_state = &state.shields_panel;
    let effective_on = panel_state.is_effectively_active();

    // Crisp outer elevation edge + dark card surface (zero gradients / zero glassmorphism).
    fill_round_rect(
        buf,
        bw,
        bh,
        px,
        py + 1,
        pw,
        ph,
        (8.0 * scale) as i32,
        Color::rgb(0x10, 0x11, 0x14),
    );
    fill_round_rect(
        buf,
        bw,
        bh,
        px,
        py,
        pw,
        ph,
        (8.0 * scale) as i32,
        theme::OMNIBOX_BORDER_IDLE,
    );
    fill_round_rect(
        buf,
        bw,
        bh,
        px + 1,
        py + 1,
        pw.saturating_sub(2),
        ph.saturating_sub(2),
        (7.0 * scale) as i32,
        theme::NAV_BAR_BG,
    );

    // Header band.
    let hdr_h = (46.0 * scale).round() as u32;
    fill_round_rect(
        buf,
        bw,
        bh,
        px + 1,
        py + 1,
        pw.saturating_sub(2),
        hdr_h.min(ph.saturating_sub(2)),
        (6.0 * scale) as i32,
        theme::TAB_STRIP_BG,
    );
    draw_shield_glyph(
        buf,
        bw,
        bh,
        pad_x,
        py + (10.0 * scale) as i32,
        scale,
        if effective_on {
            theme::ACCENT_SHIELD
        } else {
            theme::TEXT_MUTED
        },
    );
    draw_text(
        buf,
        bw,
        bh,
        "HELIX SHIELDS",
        pad_x + (16.0 * scale) as i32,
        py + (11.0 * scale) as i32,
        ts,
        theme::TEXT_PRIMARY,
        16,
    );
    let badge_rect = UiRect::new(p.x + p.w - 58.0, p.y + 8.0, 46.0, 18.0);
    draw_toggle_pill(buf, bw, bh, scale, &badge_rect, effective_on, false, None);
    let host_label = if panel_state.site_host.is_empty() {
        "INTERNAL PAGE"
    } else {
        panel_state.site_host.as_str()
    };
    let host_max_chars = ((p.w - 28.0) / 6.0).max(8.0) as usize;
    draw_text(
        buf,
        bw,
        bh,
        host_label,
        pad_x,
        py + (28.0 * scale) as i32,
        ts,
        theme::TEXT_SECONDARY,
        host_max_chars,
    );

    // Helper closure to draw crisp horizontal section divider.
    let draw_divider = |buf: &mut [u8], logical_y: f32| {
        let dy = (logical_y * scale).round().max(0.0) as u32;
        if dy < (py.max(0) as u32).saturating_add(ph) {
            fill_rect(
                buf,
                bw,
                bh,
                (px + 1).max(0) as u32,
                dy,
                pw.saturating_sub(2),
                1,
                theme::NAV_BAR_BORDER,
            );
        }
    };

    // Per-site toggle section.
    let site_y = p.y + 47.0;
    draw_divider(buf, site_y - 1.0);
    draw_text(
        buf,
        bw,
        bh,
        "SHIELDS FOR THIS SITE",
        pad_x,
        ((site_y + 13.0) * scale) as i32,
        ts,
        theme::TEXT_PRIMARY,
        24,
    );
    let site_override = if panel_state.site_host.is_empty() {
        Some("N/A")
    } else {
        None
    };
    draw_toggle_pill(
        buf,
        bw,
        bh,
        scale,
        &sp.site_toggle,
        panel_state.site_shields_enabled,
        state.hovered == Some(ChromeHitTarget::ShieldsSiteToggle),
        site_override,
    );
    let blocked_line = format!("BLOCKED ON SITE: {}", panel_state.site_blocked_count);
    draw_text(
        buf,
        bw,
        bh,
        &blocked_line,
        pad_x,
        ((site_y + 34.0) * scale) as i32,
        ts,
        if effective_on && panel_state.site_blocked_count > 0 {
            theme::ACCENT_SHIELD
        } else {
            theme::TEXT_SECONDARY
        },
        host_max_chars,
    );

    // Global toggles section.
    let global_hdr_y = site_y + 55.0;
    draw_divider(buf, global_hdr_y - 1.0);
    draw_text(
        buf,
        bw,
        bh,
        "GLOBAL PROTECTION",
        pad_x,
        ((global_hdr_y + 5.0) * scale) as i32,
        ts,
        theme::TEXT_MUTED,
        22,
    );
    let global_rows = [
        (
            "AD BLOCK",
            panel_state.global_adblock,
            &sp.adblock_toggle,
            ChromeHitTarget::ShieldsAdblockToggle,
            global_hdr_y + 24.0,
        ),
        (
            "TRACKING",
            panel_state.global_tracking,
            &sp.tracking_toggle,
            ChromeHitTarget::ShieldsTrackingToggle,
            global_hdr_y + 51.0,
        ),
        (
            "COSMETIC",
            panel_state.global_cosmetic,
            &sp.cosmetic_toggle,
            ChromeHitTarget::ShieldsCosmeticToggle,
            global_hdr_y + 78.0,
        ),
    ];
    for (label, enabled, rect, target, ly) in global_rows {
        draw_text(
            buf,
            bw,
            bh,
            label,
            pad_x,
            (ly * scale) as i32,
            ts,
            theme::TEXT_PRIMARY,
            18,
        );
        draw_toggle_pill(
            buf,
            bw,
            bh,
            scale,
            rect,
            enabled,
            state.hovered == Some(target),
            None,
        );
    }

    // Session stats section.
    let stats_y = p.y + 47.0 + 55.0 + 101.0;
    draw_divider(buf, stats_y - 1.0);
    let summary = format!(
        "SESSION: {}   RULES: {}",
        panel_state.session_blocked_count, panel_state.active_rules
    );
    draw_text(
        buf,
        bw,
        bh,
        &summary,
        pad_x,
        ((stats_y + 10.0) * scale) as i32,
        ts,
        theme::TEXT_PRIMARY,
        host_max_chars,
    );
    let types_line = if panel_state.blocked_by_type.is_empty() {
        String::from("NO BLOCKED RESOURCES YET")
    } else {
        panel_state
            .blocked_by_type
            .iter()
            .take(4)
            .map(|(k, v)| format!("{k}:{v}"))
            .collect::<Vec<_>>()
            .join("  ")
    };
    draw_text(
        buf,
        bw,
        bh,
        &types_line,
        pad_x,
        ((stats_y + 28.0) * scale) as i32,
        ts,
        theme::TEXT_SECONDARY,
        host_max_chars,
    );

    // Filter lists summary + update status + REFRESH button + optional inline error.
    let lists_y = stats_y + 47.0;
    draw_divider(buf, lists_y - 1.0);
    draw_text(
        buf,
        bw,
        bh,
        "FILTER LISTS",
        pad_x,
        ((lists_y + 6.0) * scale) as i32,
        ts,
        theme::TEXT_MUTED,
        16,
    );
    let mut row_y = lists_y + 20.0;
    if panel_state.filter_lists.is_empty() {
        draw_text(
            buf,
            bw,
            bh,
            "NO LISTS LOADED",
            pad_x,
            (row_y * scale) as i32,
            ts,
            theme::TEXT_MUTED,
            host_max_chars,
        );
        row_y += 16.0;
    } else {
        for list in panel_state.filter_lists.iter().take(5) {
            let dot_col = if list.enabled {
                theme::ACCENT_HTTPS
            } else {
                theme::TEXT_MUTED
            };
            fill_round_rect(
                buf,
                bw,
                bh,
                pad_x,
                ((row_y + 1.0) * scale) as i32,
                (5.0 * scale) as u32,
                (5.0 * scale) as u32,
                2,
                dot_col,
            );
            let item_label = format!("{} ({})", list.name, list.rule_count);
            draw_text(
                buf,
                bw,
                bh,
                &item_label,
                pad_x + (10.0 * scale) as i32,
                (row_y * scale) as i32,
                ts,
                theme::TEXT_SECONDARY,
                host_max_chars.saturating_sub(10).max(8),
            );
            let st_max = 8_usize;
            let st_w = (list.status.len().min(st_max) as u32 * 6) * ts;
            draw_text(
                buf,
                bw,
                bh,
                &list.status,
                px + pw as i32 - (12.0 * scale) as i32 - st_w as i32,
                (row_y * scale) as i32,
                ts,
                if list.enabled {
                    theme::TEXT_MUTED
                } else {
                    theme::ACCENT_SHIELD
                },
                st_max,
            );
            row_y += 16.0;
        }
    }

    let refresh_y = row_y + 6.0;
    let status_max = ((p.w - 94.0) / 6.0).max(8.0) as usize;
    draw_text(
        buf,
        bw,
        bh,
        &panel_state.update_status,
        pad_x,
        ((refresh_y + 6.0) * scale) as i32,
        ts,
        theme::TEXT_SECONDARY,
        status_max,
    );
    let r = &sp.refresh_button;
    let rx = (r.x * scale) as i32;
    let ry = (r.y * scale) as i32;
    let rw = (r.w * scale) as u32;
    let rh = (r.h * scale) as u32;
    let r_border = if state.hovered == Some(ChromeHitTarget::ShieldsRefreshLists) {
        theme::ACCENT_SHIELD
    } else {
        theme::OMNIBOX_BORDER_IDLE
    };
    fill_round_rect(buf, bw, bh, rx, ry, rw, rh, (5.0 * scale) as i32, r_border);
    fill_round_rect(
        buf,
        bw,
        bh,
        rx + 1,
        ry + 1,
        rw.saturating_sub(2),
        rh.saturating_sub(2),
        (4.0 * scale) as i32,
        theme::TAB_STRIP_BG,
    );
    let rlabel = "REFRESH";
    let rtw = (rlabel.len() as u32 * 6).saturating_sub(1) * ts;
    draw_text(
        buf,
        bw,
        bh,
        rlabel,
        rx + ((rw.saturating_sub(rtw)) / 2) as i32,
        ry + ((rh.saturating_sub(7 * ts)) / 2) as i32,
        ts,
        theme::TEXT_PRIMARY,
        rlabel.len(),
    );

    if let Some(ref err) = panel_state.last_error {
        draw_text(
            buf,
            bw,
            bh,
            err,
            pad_x,
            ((refresh_y + 26.0) * scale) as i32,
            ts,
            theme::ACCENT_SHIELD,
            host_max_chars,
        );
    }
}

/// Saves a top-down RGBA8 buffer to a PNG file.
///
/// # Errors
/// Returns an error string on I/O or PNG encoding failure.
pub fn write_png_rgba(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let writer = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder.write_header().map_err(|e| e.to_string())?;
    png_writer.write_image_data(rgba).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn fill_rect(buf: &mut [u8], bw: u32, bh: u32, x: u32, y: u32, w: u32, h: u32, c: Color) {
    let x1 = (x + w).min(bw);
    let y1 = (y + h).min(bh);
    for py in y.min(bh)..y1 {
        let row = (py as usize) * (bw as usize) * 4;
        for px in x.min(bw)..x1 {
            let i = row + (px as usize) * 4;
            buf[i] = c.r;
            buf[i + 1] = c.g;
            buf[i + 2] = c.b;
            buf[i + 3] = 255;
        }
    }
}

/// Bilinearly scales and alpha-composites an RGBA8 image into `dst` (safe, bounds-checked).
#[allow(clippy::too_many_arguments)]
fn blit_rgba_scaled(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) {
    if w == 0 || h == 0 || src_w == 0 || src_h == 0 {
        return;
    }
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w as i32).min(dst_w as i32);
    let y1 = (y + h as i32).min(dst_h as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let inv_w = (src_w as f32) / (w as f32);
    let inv_h = (src_h as f32) / (h as f32);
    let sample = |sx: u32, sy: u32| -> [f32; 4] {
        let idx =
            ((sy.min(src_h - 1) as usize) * (src_w as usize) + (sx.min(src_w - 1) as usize)) * 4;
        [
            f32::from(src[idx]),
            f32::from(src[idx + 1]),
            f32::from(src[idx + 2]),
            f32::from(src[idx + 3]) / 255.0,
        ]
    };
    for py in y0..y1 {
        let src_v = ((py - y) as f32 + 0.5) * inv_h - 0.5;
        let row0 = src_v.floor().max(0.0) as u32;
        let row1 = (row0 + 1).min(src_h - 1);
        let fy = (src_v - row0 as f32).clamp(0.0, 1.0);
        let row = (py as usize) * (dst_w as usize) * 4;
        for px in x0..x1 {
            let src_u = ((px - x) as f32 + 0.5) * inv_w - 0.5;
            let col0 = src_u.floor().max(0.0) as u32;
            let col1 = (col0 + 1).min(src_w - 1);
            let fx = (src_u - col0 as f32).clamp(0.0, 1.0);

            let c00 = sample(col0, row0);
            let c10 = sample(col1, row0);
            let c01 = sample(col0, row1);
            let c11 = sample(col1, row1);

            let mut out = [0.0_f32; 4];
            for ch in 0..4 {
                let top = c00[ch] + (c10[ch] - c00[ch]) * fx;
                let bot = c01[ch] + (c11[ch] - c01[ch]) * fx;
                out[ch] = top + (bot - top) * fy;
            }
            let a = out[3].clamp(0.0, 1.0);
            if a <= 0.004 {
                continue;
            }
            let i = row + (px as usize) * 4;
            let inv_a = 1.0 - a;
            dst[i] = (out[0] * a + f32::from(dst[i]) * inv_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst[i + 1] = (out[1] * a + f32::from(dst[i + 1]) * inv_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst[i + 2] = (out[2] * a + f32::from(dst[i + 2]) * inv_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst[i + 3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_round_rect(
    buf: &mut [u8],
    bw: u32,
    bh: u32,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    r: i32,
    c: Color,
) {
    let rad = r.max(0).min((w.min(h) / 2) as i32);
    let x0 = x.max(0) as u32;
    let y0 = y.max(0) as u32;
    let x1 = (x + w as i32).max(0).min(bw as i32) as u32;
    let y1 = (y + h as i32).max(0).min(bh as i32) as u32;
    for py in y0..y1 {
        let ly = py as i32 - y;
        let row = (py as usize) * (bw as usize) * 4;
        for px in x0..x1 {
            let lx = px as i32 - x;
            let dx = if lx < rad {
                rad - lx
            } else if lx >= w as i32 - rad {
                lx - (w as i32 - rad - 1)
            } else {
                0
            };
            let dy = if ly < rad {
                rad - ly
            } else if ly >= h as i32 - rad {
                ly - (h as i32 - rad - 1)
            } else {
                0
            };
            if dx * dx + dy * dy <= rad * rad {
                let i = row + (px as usize) * 4;
                buf[i] = c.r;
                buf[i + 1] = c.g;
                buf[i + 2] = c.b;
                buf[i + 3] = 255;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    buf: &mut [u8],
    bw: u32,
    bh: u32,
    text: &str,
    x: i32,
    y: i32,
    scale: u32,
    color: Color,
    max_chars: usize,
) {
    let sc = scale.max(1);
    let mut cx = x;
    for ch in text.chars().take(max_chars) {
        let glyph = glyph_5x7(ch);
        for (row_idx, bits) in glyph.iter().enumerate() {
            for col in 0..5 {
                if (bits & (1 << (4 - col))) != 0 {
                    let px = cx + (col * sc as i32);
                    let py = y + (row_idx as i32 * sc as i32);
                    if px >= 0 && py >= 0 {
                        fill_rect(buf, bw, bh, px as u32, py as u32, sc, sc, color);
                    }
                }
            }
        }
        cx += 6 * sc as i32;
    }
}

/// Compact ASCII 5x7 bitmap font (zero external font dependencies).
#[allow(clippy::too_many_lines)]
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10011, 0b10101, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        ':' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ],
        '.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100,
        ],
        '/' => [
            0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        '_' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111,
        ],
        '+' => [
            0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
        ],
        '<' => [
            0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010,
        ],
        '>' => [
            0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000,
        ],
        '?' => [
            0b01110, 0b10001, 0b00010, 0b00100, 0b00100, 0b00000, 0b00100,
        ],
        '*' => [
            0b00100, 0b10101, 0b01110, 0b11111, 0b01110, 0b10101, 0b00100,
        ],
        '%' => [
            0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011,
        ],
        '=' => [
            0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000,
        ],
        '(' => [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
        ')' => [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
        '|' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        '!' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100,
        ],
        '#' => [
            0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010,
        ],
        ',' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000,
        ],
        ' ' => [0; 7],
        _ => [
            0b00000, 0b00000, 0b00000, 0b00100, 0b00000, 0b00000, 0b00000,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_helix_icons_decode() {
        let (w64, h64, rgba64) = helix_icon_rgba_64().expect("64x64 icon must decode");
        assert_eq!((*w64, *h64), (64, 64));
        assert_eq!(rgba64.len(), 64 * 64 * 4);

        let (w128, h128, rgba128) = helix_icon_rgba_128().expect("128x128 icon must decode");
        assert_eq!((*w128, *h128), (128, 128));
        assert_eq!(rgba128.len(), 128 * 128 * 4);
    }

    #[test]
    fn ntp_renders_helix_hero_logo() {
        let state = BrowserChromeState::default();
        let w = 800_u32;
        let h = 480_u32;
        let buf = rasterize_chrome_rgba(&state, w, h, 1.0);
        let chrome_px = DEFAULT_CHROME_HEIGHT.round() as u32;
        let left = (w - 72) / 2;
        let top = chrome_px + 44;
        let mut non_canvas = 0_usize;
        for py in top..top + 72 {
            for px in left..left + 72 {
                let i = ((py * w + px) * 4) as usize;
                let (r, g, b) = (buf[i], buf[i + 1], buf[i + 2]);
                if (r, g, b)
                    != (
                        theme::NTP_CANVAS.r,
                        theme::NTP_CANVAS.g,
                        theme::NTP_CANVAS.b,
                    )
                {
                    non_canvas += 1;
                }
            }
        }
        assert!(
            non_canvas > 3000,
            "expected NTP logo pixels, got {non_canvas}"
        );
    }
}
