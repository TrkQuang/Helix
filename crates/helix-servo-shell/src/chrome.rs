//! Native Helix Browser Chrome UI & lightweight software rasterizer.
//!
//! Avoids pulling `helix-paint`/`parley` (`icu_normalizer ^2.4.0`) into Servo's isolated
//! sub-workspace (`icu_normalizer ~2.1.1`). Strictly `#![forbid(unsafe_code)]`.

use std::io::Cursor;
use std::path::Path;
use std::sync::OnceLock;

use helix_core::Color;
pub mod bookmarks_html;
pub mod context_menu;
mod design;
pub mod devtools;
pub mod ntp;
pub mod settings_panel;
pub mod sidebar;
#[cfg(feature = "servo-engine")]
pub(crate) use design::TOOLTIP_DELAY_MS;
pub use design::{
    blend_srgb_gamma, contrast_ratio, is_combining_mark, linear_to_srgb, relative_luminance,
    render_text_sample_rgba, snap_baseline_px, srgb_to_linear, wcag_audit_pairs, ContrastPair,
};
mod nav;
pub(crate) mod panels;
pub mod scrollbar;
mod shields;
mod strip;
mod surface;
use panels::Panel;
pub use panels::{Command, Page};
pub use surface::FocusZone;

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
    use super::{design::DARK, Color};
    /// Default toolbar surface.
    pub const NAV_BAR_BG: Color = DARK.bar;
    /// Default new tab surface.
    pub const NTP_CANVAS: Color = DARK.bg;
    /// Disabled icon tint.
    pub const TEXT_MUTED: Color = DARK.muted;
    /// Active protection tint.
    pub const ACCENT_SHIELD: Color = DARK.accent;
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
    /// F12 (Developer Tools toggle).
    F12,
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
    /// Local address completions.
    Suggestions,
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

/// Small, shared, straight-alpha RGBA snapshot of Servo's first favicon frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabIcon {
    /// Pixel width.
    pub width: u32,
    /// Pixel height.
    pub height: u32,
    /// Decoded pixels shared between the tab registry and the UI.
    pub rgba: std::sync::Arc<[u8]>,
}

/// Tab metadata mirrored into [`BrowserChromeState`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabUiInfo {
    /// Session pin.
    pub pinned: bool,
    /// Private browsing.
    pub is_private: bool,
    /// Renderer unavailable.
    pub crashed: bool,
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
    /// True when the user muted this tab.
    pub muted: bool,
    /// Optional tab group ID.
    pub group_id: Option<u64>,
    /// Optional RGB accent color of this tab's group.
    pub group_color: Option<(u8, u8, u8)>,
    /// Site icon provided by the engine, if available.
    pub favicon: Option<TabIcon>,
}

/// Interactive Chrome UI hit targets.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ChromeHitTarget {
    /// Move to the previous tab in overflow.
    TabPrev,
    /// Move to the following tab in overflow.
    TabNext,
    /// Open the application menu.
    MenuButton,
    /// Command list item.
    Row(usize),
    /// Command list background.
    PanelBody,
    /// Local completion.
    Suggestion(usize),
    /// Bookmark shelf link.
    Saved(usize),
    /// Focus search from the new tab page.
    Search,
    /// Continue page search.
    FindNext,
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
    /// Crash recovery banner "Khôi phục" button.
    CrashBannerRestore,
    /// Crash recovery banner "Bỏ qua" button.
    CrashBannerDismiss,
    /// Tab-crash surface "Tải lại tab" button.
    TabCrashReload,
    /// `helix://about` default browser button.
    AboutDefaultBrowser,
    /// `helix://about` opt-in update check toggle.
    AboutToggleUpdates,
    /// `helix://about` manual read-only update check button.
    AboutCheckUpdates,
    /// `helix://about` button to open `helix://diagnostics`.
    AboutOpenDiagnostics,
    /// `helix://diagnostics` sanitized bundle export button.
    DiagnosticsExportBundle,
}

/// Action emitted by Chrome UI interaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChromeAction {
    /// A validated panel command or shortcut.
    Run(Command),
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
    ToggleGlobalCosmetic,
    /// Toggle global cosmetic CSS filtering.
    ToggleGlobalTracking,
    /// Trigger a non-blocking filter-list refresh.
    RefreshShieldsLists,
    /// Close the find-in-page bar.
    CloseFindBar,
    /// Find-in-page query text updated.
    FindQueryChanged(String),
    /// Restore previous session tabs from the dirty-exit recovery banner.
    RestoreCrashedSession,
    /// Dismiss the dirty-exit recovery banner without restoring.
    DismissCrashBanner,
    /// Reload only the currently crashed tab.
    ReloadCrashedTab,
    /// Register Helix as user-scope default browser and open Windows Default Apps.
    SetDefaultBrowser,
    /// Toggle opt-in HTTPS update checking.
    ToggleCheckUpdatesOptIn,
    /// Run a manual read-only HTTPS update check.
    CheckUpdatesNow,
    /// Export a sanitized diagnostic bundle via `save_file_dialog`.
    ExportDiagnosticsBundle,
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
    /// Resolved native light appearance.
    pub light: bool,
    /// Unsuccessful navigation.
    pub navigation_error: bool,
    /// Current held control.
    pub pressed: Option<ChromeHitTarget>,
    /// Keyboard navigation target.
    pub keyboard_focus: Option<ChromeHitTarget>,
    /// Active top-level `F6` / `Shift+F6` keyboard focus zone.
    pub focus_zone: FocusZone,
    /// True when a Settings panel text input currently owns IME/keyboard focus.
    pub settings_input_focused: bool,
    /// Active inline IME preedit string for the focused Settings text input.
    pub settings_preedit: Option<String>,
    /// Optional UTF-8 `(start, end)` highlight range within `settings_preedit`.
    pub settings_preedit_cursor: Option<(usize, usize)>,
    /// Active Settings panel text field target (`VaultSearch`, `ProfileRename`, or `None`).
    pub settings_input_target: settings_panel::SettingsInputTarget,
    /// Canonical editable text for the active Settings panel text input.
    pub settings_input_text: String,
    /// Snapshot synced from `ProfileRegistry` / `GuestProfileSession` for `Page::Profile`.
    pub profiles_view: settings_panel::ProfilesPanelView,
    /// Snapshot synced from `PasswordVault` for `Page::Passwords`.
    pub vault_view: settings_panel::PasswordVaultPanelView,
    pub(crate) editor: nav::Editor,
    pub(crate) panel: Panel,
    pub(crate) shelf: Vec<(String, String)>,
    pub(crate) tooltip: bool,
    pub(crate) find_status: String,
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
    /// Active inline IME preedit string for the address bar (never mutates `address_text`).
    pub address_preedit: Option<String>,
    /// Optional UTF-8 `(start, end)` highlight range within `address_preedit`.
    pub address_preedit_cursor: Option<(usize, usize)>,
    /// Active inline IME preedit string for the find-in-page bar (never mutates `find_query`).
    pub find_preedit: Option<String>,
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
    /// Active context menu popup (Web, Address Bar, or Tab).
    pub context_menu: context_menu::ContextMenuState,
    /// Active native `<select>` dropdown popup.
    pub select_dropdown: context_menu::SelectDropdownState,
    /// Active origin-pinned JS `alert`/`confirm`/`prompt` dialog.
    pub simple_dialog: context_menu::SimpleDialogState,
    /// Active `<input type="color">` swatch picker.
    pub color_picker: context_menu::ColorPickerState,
    /// Active HTML `title="..."` tooltip.
    pub web_tooltip: context_menu::WebTooltipState,
    /// Bottom-left link URL preview emitted on pointer hover.
    pub hover_url: Option<String>,
    /// Collapsible left/right sidebar state (Bookmarks, History, Downloads, Reading List, Shields).
    pub sidebar: sidebar::SidebarState,
    /// Customizable New Tab Page widget toggles.
    pub ntp: ntp::NtpPrefs,
    /// Clear Browsing Data modal options (`Ctrl+Shift+Del`).
    pub clear_data: settings_panel::ClearDataOptions,
    /// Active non-NTP internal Helix page (`helix://about` or `helix://diagnostics`), if any.
    pub internal_page: Option<crate::diagnostics_page::InternalPageKind>,
    /// Dirty-exit session crash recovery banner state.
    pub crash_banner: crate::crash_recovery::CrashRecoveryBanner,
    /// Per-tab crash surface displayed when the active tab has crashed.
    pub tab_crash: Option<crate::crash_recovery::TabCrashState>,
    /// Live metadata rendered on `helix://about`.
    pub about_info: crate::diagnostics_page::AboutPageInfo,
    /// Live sanitized snapshot rendered on `helix://diagnostics`.
    pub diagnostics_snapshot: crate::diagnostics_page::DiagnosticsSnapshot,
    /// Status notice shown on `helix://diagnostics` after export or error.
    pub diagnostics_status: Option<String>,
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
            light: false,
            navigation_error: false,
            pressed: None,
            keyboard_focus: None,
            focus_zone: FocusZone::WebContent,
            settings_input_focused: false,
            settings_preedit: None,
            settings_preedit_cursor: None,
            settings_input_target: settings_panel::SettingsInputTarget::None,
            settings_input_text: String::new(),
            profiles_view: settings_panel::ProfilesPanelView::default(),
            vault_view: settings_panel::PasswordVaultPanelView::default(),
            editor: nav::Editor::default(),
            panel: Panel::default(),
            shelf: vec![],
            tooltip: false,
            find_status: String::new(),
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
            address_preedit: None,
            address_preedit_cursor: None,
            find_preedit: None,
            active_tab_is_private: false,
            active_tab_crashed: false,
            is_fullscreen: false,
            status_message: None,
            shields_panel: ShieldsPanelState::default(),
            context_menu: context_menu::ContextMenuState::default(),
            select_dropdown: context_menu::SelectDropdownState::default(),
            simple_dialog: context_menu::SimpleDialogState::default(),
            color_picker: context_menu::ColorPickerState::default(),
            web_tooltip: context_menu::WebTooltipState::default(),
            hover_url: None,
            sidebar: sidebar::SidebarState::default(),
            ntp: ntp::NtpPrefs::default(),
            clear_data: settings_panel::ClearDataOptions::default(),
            internal_page: None,
            crash_banner: crate::crash_recovery::CrashRecoveryBanner::hidden(),
            tab_crash: None,
            about_info: crate::diagnostics_page::AboutPageInfo::default(),
            diagnostics_snapshot: crate::diagnostics_page::DiagnosticsSnapshot::default(),
            diagnostics_status: None,
        }
    }

    /// True when the browser chrome owns the entire viewport content area
    /// (New Tab Page, `helix://about`, `helix://diagnostics`, or Tab-Crash Surface).
    pub const fn has_full_content_surface(&self) -> bool {
        self.is_new_tab
            || self.active_tab_crashed
            || self.tab_crash.is_some()
            || matches!(
                self.internal_page,
                Some(
                    crate::diagnostics_page::InternalPageKind::About
                        | crate::diagnostics_page::InternalPageKind::Diagnostics
                )
            )
    }

    /// Recomputes `self.height` based on visible optional Chrome bars (0 in fullscreen).
    pub fn recompute_height(&mut self) {
        if self.is_fullscreen {
            self.height = 0.0;
            return;
        }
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
        self.dismiss_suggestions();
        self.keyboard_focus = None;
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
        let mut lay = ChromeLayout::default();
        strip::layout(self, win_w, &mut lay);
        nav::layout(self, win_w, &mut lay);
        if self.find_bar_open {
            lay.find_close = UiRect::new(win_w - 36., self.height - 32., 30., 30.);
        }
        if self.shields_panel.open {
            lay.shields_panel = shields::layout(win_w, win_h, lay.shield_button);
        }
        lay
    }

    /// Hit tests logical `(x, y)` against Chrome bars, Shields panel, and (if active) NTP shortcuts.
    pub fn hit_test(&self, win_w: f32, win_h: f32, x: f32, y: f32) -> Option<ChromeHitTarget> {
        let lay = self.layout_for_viewport(win_w, win_h);
        if self.overlay == ActiveOverlay::MainMenu {
            if let Some(hit) = self.panel.hit(win_w, win_h, x, y) {
                return Some(hit);
            }
        }
        if let Some(hit) = self.suggestion_hit(win_w, win_h, x, y) {
            return Some(hit);
        }
        if y < TAB_BAR_HEIGHT {
            if lay.tab_prev.contains(x, y) {
                return Some(ChromeHitTarget::TabPrev);
            }
            if lay.tab_next.contains(x, y) {
                return Some(ChromeHitTarget::TabNext);
            }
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
            if !self.shields_panel.site_host.is_empty() && sp.site_toggle.contains(x, y) {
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
                if lay.menu_button.contains(x, y) {
                    return Some(ChromeHitTarget::MenuButton);
                }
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
            if self.show_bookmarks_bar {
                for (i, r) in self.shelf_rects(win_w).enumerate() {
                    if r.contains(x, y) {
                        return Some(ChromeHitTarget::Saved(i));
                    }
                }
            }
            if self.find_bar_open && Self::find_next_rect(&lay).contains(x, y) {
                return Some(ChromeHitTarget::FindNext);
            }
            if self.find_bar_open && lay.find_close.contains(x, y) {
                return Some(ChromeHitTarget::FindClose);
            }
            return None;
        }
        if self.crash_banner.visible {
            let (restore_r, dismiss_r) = self.crash_banner_button_rects(win_w);
            if restore_r.contains(x, y) {
                return Some(ChromeHitTarget::CrashBannerRestore);
            }
            if dismiss_r.contains(x, y) {
                return Some(ChromeHitTarget::CrashBannerDismiss);
            }
        }
        if (self.active_tab_crashed || self.tab_crash.is_some()) && y < win_h {
            if self.tab_crash_reload_rect(win_w, win_h).contains(x, y) {
                return Some(ChromeHitTarget::TabCrashReload);
            }
            return None;
        }
        if let Some(kind) = self.internal_page {
            match kind {
                crate::diagnostics_page::InternalPageKind::About => {
                    let (def_r, tog_r, chk_r, diag_r) = self.about_page_button_rects(win_w);
                    if def_r.contains(x, y) {
                        return Some(ChromeHitTarget::AboutDefaultBrowser);
                    }
                    if tog_r.contains(x, y) {
                        return Some(ChromeHitTarget::AboutToggleUpdates);
                    }
                    if chk_r.contains(x, y) {
                        return Some(ChromeHitTarget::AboutCheckUpdates);
                    }
                    if diag_r.contains(x, y) {
                        return Some(ChromeHitTarget::AboutOpenDiagnostics);
                    }
                    return None;
                }
                crate::diagnostics_page::InternalPageKind::Diagnostics => {
                    if self.diagnostics_export_rect(win_w, win_h).contains(x, y) {
                        return Some(ChromeHitTarget::DiagnosticsExportBundle);
                    }
                    return None;
                }
                crate::diagnostics_page::InternalPageKind::NewTab => {}
            }
        }
        if self.is_new_tab && y < win_h {
            if self.search_rect(win_w, win_h).contains(x, y) {
                return Some(ChromeHitTarget::Search);
            }
            for (idx, rect) in self.tile_rects(win_w, win_h) {
                if rect.contains(x, y) {
                    return Some(ChromeHitTarget::NtpShortcut(idx));
                }
            }
        }
        None
    }

    /// Handles a left mouse click inside Chrome, Shields panel, or New Tab Page.
    pub fn handle_click(&mut self, win_w: f32, win_h: f32, x: f32, y: f32) -> Option<ChromeAction> {
        self.keyboard_focus = None;
        let hit = self.hit_test(win_w, win_h, x, y);
        if self.overlay == ActiveOverlay::MainMenu {
            return match hit {
                Some(ChromeHitTarget::Row(i)) => self.panel.activate(i),
                Some(ChromeHitTarget::PanelBody) => Some(ChromeAction::RedrawOnly),
                _ => {
                    self.overlay = ActiveOverlay::None;
                    Some(ChromeAction::RedrawOnly)
                }
            };
        }
        if let Some(ChromeHitTarget::Suggestion(i)) = hit {
            return self.choose_suggestion(i);
        }
        if hit.is_none() && self.overlay == ActiveOverlay::Suggestions {
            self.address_focused = false;
            self.address_selected_all = false;
            self.dismiss_suggestions();
            return Some(ChromeAction::RedrawOnly);
        }
        if hit != Some(ChromeHitTarget::AddressBar) {
            self.dismiss_suggestions();
        }
        let Some(hit) = hit else {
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
        if hit == ChromeHitTarget::AddressBar {
            return self.click_address(win_w, x);
        }
        self.address_focused = false;
        match hit {
            ChromeHitTarget::TabPrev => {
                Some(ChromeAction::SelectTab(self.active_tab.saturating_sub(1)))
            }
            ChromeHitTarget::TabNext => Some(ChromeAction::SelectTab(
                (self.active_tab + 1).min(self.tabs.len().saturating_sub(1)),
            )),
            ChromeHitTarget::MenuButton => Some(ChromeAction::Run(Command::Open(Page::Menu))),
            ChromeHitTarget::Row(_)
            | ChromeHitTarget::PanelBody
            | ChromeHitTarget::Suggestion(_) => None,
            ChromeHitTarget::Search => {
                self.focus_address_bar();
                Some(ChromeAction::RedrawOnly)
            }
            ChromeHitTarget::Saved(i) => self
                .shelf
                .get(i)
                .map(|(_, u)| ChromeAction::NavigateUrl(u.clone())),
            ChromeHitTarget::FindNext => {
                Some(ChromeAction::FindQueryChanged(self.find_query.clone()))
            }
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
            ChromeHitTarget::CrashBannerRestore => Some(ChromeAction::RestoreCrashedSession),
            ChromeHitTarget::CrashBannerDismiss => Some(ChromeAction::DismissCrashBanner),
            ChromeHitTarget::TabCrashReload => Some(ChromeAction::ReloadCrashedTab),
            ChromeHitTarget::AboutDefaultBrowser => Some(ChromeAction::SetDefaultBrowser),
            ChromeHitTarget::AboutToggleUpdates => Some(ChromeAction::ToggleCheckUpdatesOptIn),
            ChromeHitTarget::AboutCheckUpdates => Some(ChromeAction::CheckUpdatesNow),
            ChromeHitTarget::AboutOpenDiagnostics => Some(ChromeAction::NavigateUrl(String::from(
                crate::diagnostics_page::DIAGNOSTICS_URL,
            ))),
            ChromeHitTarget::DiagnosticsExportBundle => Some(ChromeAction::ExportDiagnosticsBundle),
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
#[derive(Clone, Debug, Default)]
pub struct ChromeLayout {
    /// Menu anchor.
    pub menu_button: UiRect,
    /// Overflow navigation.
    pub tab_prev: UiRect,
    /// Overflow navigation.
    pub tab_next: UiRect,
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

pub use surface::rasterize_chrome_rgba;

/// Saves a rendered frame as a PNG.
///
/// # Errors
/// Returns the encoder or I/O failure.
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
