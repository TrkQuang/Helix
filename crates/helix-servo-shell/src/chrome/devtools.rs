//! Native docked DevTools bottom drawer (Console, Elements/CSS, Network).
//!
//! Styled exclusively with Helix Purple [`super::design`] palette tokens and typography.
//! Strictly `#![forbid(unsafe_code)]` with bounded per-tab state and Vietnamese IME support.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;

use helix_core::Color;

use super::design::{
    Canvas, Icon, MEDIUM, RADIUS_SM, REGULAR, SEMIBOLD, SPACE_12, SPACE_16, SPACE_4, SPACE_8,
    TOOLTIP_TEXT,
};
use super::{KeyCode, Modifiers, UiRect};

/// Embedded inspection script evaluated on the active Servo `WebView`.
pub const DEVTOOLS_JS: &str = include_str!("../devtools.js");

/// Default logical height of the docked bottom DevTools drawer.
pub const DEFAULT_DEVTOOLS_HEIGHT: f32 = 260.0;
/// Minimum logical height when resizing the DevTools drawer.
pub const MIN_DEVTOOLS_HEIGHT: f32 = 120.0;
/// Minimum logical viewport height reserved above the drawer for web content.
pub const MIN_CONTENT_HEIGHT_ABOVE_DEVTOOLS: f32 = 80.0;
/// Logical height of the draggable top split handle.
pub const DEVTOOLS_RESIZE_HANDLE_HEIGHT: f32 = 6.0;
/// Logical height of the DevTools tab header bar.
pub const DEVTOOLS_HEADER_HEIGHT: f32 = 34.0;
/// Logical height of each DOM / Network / Console row.
pub const DEVTOOLS_ROW_HEIGHT: f32 = 22.0;
/// Logical height of the Console JS input bar and inline CSS edit bar.
pub const DEVTOOLS_INPUT_HEIGHT: f32 = 30.0;

/// Maximum Console entries retained per tab.
pub const MAX_DEVTOOLS_CONSOLE_ENTRIES: usize = 500;
/// Maximum Network entries retained per tab.
pub const MAX_DEVTOOLS_NETWORK_ENTRIES: usize = 500;
/// Maximum DOM nodes retained per tab snapshot.
pub const MAX_DEVTOOLS_DOM_NODES: usize = 500;
/// Maximum command-history entries retained in Console input.
pub const MAX_CONSOLE_HISTORY: usize = 100;
/// Maximum tabs tracked simultaneously in [`DevToolsState`].
pub const MAX_DEVTOOLS_TABS: usize = 64;
/// Maximum UTF-8 bytes allowed in a Console or CSS edit input box.
const MAX_INPUT_BYTES: usize = 4_096;
/// Maximum JSON bytes accepted by the built-in bounded JSON parser.
const MAX_JSON_BYTES: usize = 128 * 1024;
/// Maximum nesting depth allowed by the built-in bounded JSON parser.
const MAX_JSON_DEPTH: usize = 16;

/// Active tab inside the docked DevTools drawer.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsTab {
    /// Per-tab `ConsoleMessage` log and interactive JS evaluation input.
    #[default]
    Console,
    /// Live DOM tree snapshot, computed styles, box metrics, and inline CSS editor.
    Elements,
    /// Per-tab resource request log from `load_web_resource`.
    Network,
}

impl DevToolsTab {
    /// All tabs in display order.
    pub const ALL: [Self; 3] = [Self::Console, Self::Elements, Self::Network];

    /// Short tab label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Console => "Console",
            Self::Elements => "Elements",
            Self::Network => "Network",
        }
    }
}

/// Severity classification for Console log entries.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DevToolsConsoleLevel {
    /// Standard `console.log`.
    #[default]
    Log,
    /// Verbose `console.debug`.
    Debug,
    /// Informational `console.info`.
    Info,
    /// Warning `console.warn`.
    Warn,
    /// Error `console.error` or uncaught exception.
    Error,
    /// User-submitted Console expression.
    Command,
    /// Returned evaluation result.
    Result,
}

impl DevToolsConsoleLevel {
    /// Parses a console level label (case-insensitive).
    pub fn from_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "debug" => Self::Debug,
            "info" => Self::Info,
            "warn" | "warning" => Self::Warn,
            "error" => Self::Error,
            "command" | "input" => Self::Command,
            "result" => Self::Result,
            _ => Self::Log,
        }
    }

    /// Short display tag.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Log => "LOG",
            Self::Debug => "DBG",
            Self::Info => "INF",
            Self::Warn => "WRN",
            Self::Error => "ERR",
            Self::Command => ">",
            Self::Result => "<",
        }
    }
}

/// One console log entry bound to a specific tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevToolsConsoleEntry {
    /// Entry severity / kind.
    pub level: DevToolsConsoleLevel,
    /// Message text (truncated to safe display cap).
    pub message: String,
    /// Monotonic per-tab sequence number.
    pub seq: u64,
}

/// Helix Shields decision status for a logged Network request.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DevToolsNetworkStatus {
    /// Request was allowed to proceed.
    #[default]
    Allowed,
    /// Request was cancelled/blocked by Helix Shields.
    Blocked,
}

impl DevToolsNetworkStatus {
    /// Uppercase badge text shown in the Network table.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Allowed => "ALLOWED",
            Self::Blocked => "BLOCKED",
        }
    }
}

/// One resource request entry logged from `load_web_resource`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevToolsNetworkEntry {
    /// HTTP method token (e.g. `GET`, `POST`).
    pub method: String,
    /// Request URL.
    pub url: String,
    /// Resource type label (e.g. `script`, `stylesheet`, `image`).
    pub resource_type: String,
    /// Shields enforcement result (`ALLOWED` / `BLOCKED`).
    pub status: DevToolsNetworkStatus,
    /// Elapsed milliseconds since navigation or request start.
    pub elapsed_ms: u64,
    /// Matched Shields rule when blocked.
    pub matched_rule: Option<String>,
}

/// One node in a bounded DOM snapshot returned by `devtools.js`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DevToolsDomNode {
    /// Nesting depth from `<html>` (`0..=12`).
    pub depth: u16,
    /// Lowercased element tag name.
    pub tag: String,
    /// Element `id` attribute (empty if absent).
    pub id: String,
    /// Space-separated class names preview.
    pub classes: String,
    /// Short direct text-node preview.
    pub text_preview: String,
    /// Unique CSS selector path targeting this element.
    pub selector: String,
    /// Number of direct element children.
    pub child_count: u32,
}

/// Bounding client rect metrics returned by `getBoundingClientRect()`.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct DevToolsBoxMetrics {
    /// Left offset in CSS pixels.
    pub x: f32,
    /// Top offset in CSS pixels.
    pub y: f32,
    /// Rendered width in CSS pixels.
    pub width: f32,
    /// Rendered height in CSS pixels.
    pub height: f32,
}

/// Inspected element attributes, computed styles, inline styles, and box metrics.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevToolsElementDetails {
    /// Unique selector for the inspected element.
    pub selector: String,
    /// Lowercased element tag name.
    pub tag: String,
    /// Element HTML attributes `(name, value)`.
    pub attributes: Vec<(String, String)>,
    /// Selected computed CSS properties `(property, value)`.
    pub computed_styles: Vec<(String, String)>,
    /// Inline `style` attribute declarations `(property, value)`.
    pub inline_styles: Vec<(String, String)>,
    /// Bounding rectangle metrics.
    pub box_metrics: DevToolsBoxMetrics,
}

/// Which text field inside DevTools currently owns keyboard / IME focus.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DevToolsInputFocus {
    /// No DevTools text input is focused.
    #[default]
    None,
    /// Console JavaScript expression input.
    Console,
    /// Elements inline CSS declaration input (`prop: value`).
    Style,
}

/// Reusable single-line text editor supporting caret, selection, and Vietnamese IME preedit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DevToolsInputState {
    /// Canonical UTF-8 text committed so far.
    pub text: String,
    /// Byte offset of caret (always on a UTF-8 char boundary).
    pub caret: usize,
    /// Byte offset of selection anchor (always on a UTF-8 char boundary).
    pub anchor: usize,
    /// Active IME composition text not yet committed.
    pub preedit: Option<String>,
    /// Optional byte range cursor within `preedit`.
    pub preedit_cursor: Option<(usize, usize)>,
    /// Previous submitted expressions (oldest first).
    history: Vec<String>,
    /// Current navigation index into `history`, if browsing history.
    history_cursor: Option<usize>,
}

impl DevToolsInputState {
    /// Creates an empty input state.
    pub const fn new() -> Self {
        Self {
            text: String::new(),
            caret: 0,
            anchor: 0,
            preedit: None,
            preedit_cursor: None,
            history: Vec::new(),
            history_cursor: None,
        }
    }

    /// Returns the sorted selection byte range.
    pub fn selection(&self) -> Range<usize> {
        let a = floor_boundary(&self.text, self.anchor);
        let b = floor_boundary(&self.text, self.caret);
        a.min(b)..a.max(b)
    }

    /// Replaces `text` and moves caret to the end, clearing any IME preedit.
    pub fn set_text(&mut self, value: impl Into<String>) {
        self.text = value.into();
        if self.text.len() > MAX_INPUT_BYTES {
            let cut = floor_boundary(&self.text, MAX_INPUT_BYTES);
            self.text.truncate(cut);
        }
        let end = self.text.len();
        self.caret = end;
        self.anchor = end;
        self.preedit = None;
        self.preedit_cursor = None;
        self.history_cursor = None;
    }

    /// Sets or clears active IME preedit composition state (e.g. Vietnamese Telex/VNI).
    pub fn set_preedit(&mut self, preedit: Option<String>, cursor: Option<(usize, usize)>) {
        match preedit {
            Some(s) if !s.is_empty() => {
                let capped = if s.len() > MAX_INPUT_BYTES {
                    s[..floor_boundary(&s, MAX_INPUT_BYTES)].to_owned()
                } else {
                    s
                };
                self.preedit = Some(capped);
                self.preedit_cursor = cursor;
            }
            _ => {
                self.preedit = None;
                self.preedit_cursor = None;
            }
        }
    }

    /// Commits IME text at the current selection and clears active preedit.
    pub fn commit_ime(&mut self, text: &str) -> bool {
        self.preedit = None;
        self.preedit_cursor = None;
        if text.is_empty() {
            return true;
        }
        self.insert_text(text)
    }

    /// Inserts valid non-control text at the current selection/caret.
    pub fn insert_text(&mut self, insert: &str) -> bool {
        if insert.is_empty() || insert.chars().any(is_disallowed_input_char) {
            return false;
        }
        let sel = self.selection();
        let next_len = self.text.len() - sel.len() + insert.len();
        if next_len > MAX_INPUT_BYTES {
            return false;
        }
        let next_caret = sel.start + insert.len();
        self.text.replace_range(sel, insert);
        self.caret = next_caret;
        self.anchor = next_caret;
        self.history_cursor = None;
        true
    }

    /// Returns the combined text as rendered with any active IME preedit inserted at caret.
    pub fn display_text(&self) -> String {
        let Some(ref pre) = self.preedit else {
            return self.text.clone();
        };
        let pos = floor_boundary(&self.text, self.caret);
        let mut out = String::with_capacity(self.text.len() + pre.len());
        out.push_str(&self.text[..pos]);
        out.push_str(pre);
        out.push_str(&self.text[pos..]);
        out
    }

    /// Pushes a non-empty submitted string into command history and clears input.
    pub fn take_submitted(&mut self) -> Option<String> {
        self.preedit = None;
        self.preedit_cursor = None;
        let value = std::mem::take(&mut self.text);
        self.caret = 0;
        self.anchor = 0;
        self.history_cursor = None;
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return None;
        }
        let owned = trimmed.to_owned();
        if self.history.last().map(String::as_str) != Some(owned.as_str()) {
            if self.history.len() >= MAX_CONSOLE_HISTORY {
                let _ = self.history.remove(0);
            }
            self.history.push(owned.clone());
        }
        Some(owned)
    }

    /// Steps backward (`-1`) or forward (`1`) through submitted history.
    pub fn step_history(&mut self, dir: i32) -> bool {
        if self.history.is_empty() {
            return false;
        }
        let next = match (self.history_cursor, dir) {
            (None, ..=-1) => Some(self.history.len() - 1),
            (Some(0), ..=-1) => Some(0),
            (Some(idx), ..=-1) => Some(idx - 1),
            (Some(idx), 1..) if idx + 1 < self.history.len() => Some(idx + 1),
            (Some(_), 1..) => None,
            (current, 0) => current,
            (None, 1..) => None,
        };
        self.history_cursor = next;
        match next {
            Some(idx) => {
                if let Some(entry) = self.history.get(idx).cloned() {
                    self.text = entry;
                }
            }
            None => self.text.clear(),
        }
        let end = self.text.len();
        self.caret = end;
        self.anchor = end;
        self.preedit = None;
        self.preedit_cursor = None;
        true
    }

    /// Deletes the active selection or one character before/after caret.
    pub fn delete_backward(&mut self) -> bool {
        let sel = self.selection();
        if !sel.is_empty() {
            let start = sel.start;
            self.text.replace_range(sel, "");
            self.caret = start;
            self.anchor = start;
            return true;
        }
        let cur = floor_boundary(&self.text, self.caret);
        if cur == 0 {
            return false;
        }
        let prev = prev_char_boundary(&self.text, cur);
        self.text.replace_range(prev..cur, "");
        self.caret = prev;
        self.anchor = prev;
        true
    }

    /// Deletes the active selection or one character after caret.
    pub fn delete_forward(&mut self) -> bool {
        let sel = self.selection();
        if !sel.is_empty() {
            let start = sel.start;
            self.text.replace_range(sel, "");
            self.caret = start;
            self.anchor = start;
            return true;
        }
        let cur = floor_boundary(&self.text, self.caret);
        if cur >= self.text.len() {
            return false;
        }
        let next = next_char_boundary(&self.text, cur);
        self.text.replace_range(cur..next, "");
        self.caret = cur;
        self.anchor = cur;
        true
    }

    /// Selects all committed text.
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    /// Returns the currently selected text slice (or all text if selection is empty).
    pub fn copy_text(&self) -> &str {
        let sel = self.selection();
        if sel.is_empty() {
            &self.text
        } else {
            &self.text[sel]
        }
    }

    /// Cuts the selected text (or clears all text when no selection exists) and returns it.
    pub fn cut_text(&mut self) -> String {
        let sel = self.selection();
        if sel.is_empty() {
            let all = std::mem::take(&mut self.text);
            self.caret = 0;
            self.anchor = 0;
            return all;
        }
        let cut = self.text[sel.clone()].to_owned();
        let start = sel.start;
        self.text.replace_range(sel, "");
        self.caret = start;
        self.anchor = start;
        cut
    }

    /// Moves caret left/right/home/end with optional shift selection extension.
    pub fn move_caret(&mut self, key: &KeyCode, shift: bool) -> bool {
        let cur = floor_boundary(&self.text, self.caret);
        let sel = self.selection();
        let next = match key {
            KeyCode::Home => 0,
            KeyCode::End => self.text.len(),
            KeyCode::ArrowLeft if !shift && !sel.is_empty() => sel.start,
            KeyCode::ArrowRight if !shift && !sel.is_empty() => sel.end,
            KeyCode::ArrowLeft => prev_char_boundary(&self.text, cur),
            KeyCode::ArrowRight => next_char_boundary(&self.text, cur),
            _ => return false,
        };
        self.caret = next;
        if !shift {
            self.anchor = next;
        }
        true
    }
}

/// Interactive actions emitted by the DevTools drawer to the browser window shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DevToolsAction {
    /// Visual update only (focus, hover, resize, tab switch, scrolling).
    RedrawOnly,
    /// Close the DevTools drawer.
    Close,
    /// Reload the active tab.
    ReloadPage,
    /// Clear Console entries for the active tab.
    ClearConsole,
    /// Clear Network entries for the active tab.
    ClearNetwork,
    /// Evaluate a JavaScript expression inside `tab_id`.
    EvalJs {
        /// Target tab identifier.
        tab_id: u64,
        /// Raw JS expression submitted by user.
        expression: String,
    },
    /// Request a fresh DOM snapshot via `devtools.js`.
    RefreshDom {
        /// Target tab identifier.
        tab_id: u64,
    },
    /// Inspect attributes, computed styles, and bounding box of `selector`.
    InspectElement {
        /// Target tab identifier.
        tab_id: u64,
        /// Unique CSS selector from the DOM snapshot.
        selector: String,
    },
    /// Apply an inline CSS declaration on `selector` via `el.style.setProperty`.
    ApplyInlineStyle {
        /// Target tab identifier.
        tab_id: u64,
        /// Unique CSS selector of the selected element.
        selector: String,
        /// Validated CSS property name.
        property: String,
        /// CSS value (empty string removes the inline property).
        value: String,
    },
}

/// Interactive hit regions inside the DevTools drawer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DevToolsHitTarget {
    /// Top draggable resize border.
    ResizeHandle,
    /// Tab switch button (`Console`, `Elements`, `Network`).
    Tab(DevToolsTab),
    /// Drawer close button (`×`).
    CloseButton,
    /// Reload active page button.
    ReloadButton,
    /// Clear Console or Network log button.
    ClearButton,
    /// Refresh DOM snapshot button (Elements tab).
    RefreshDomButton,
    /// Console JS input bar.
    ConsoleInput,
    /// Scrollable Console output area.
    ConsoleBody,
    /// Clickable DOM tree row at visible index in `dom_nodes`.
    DomRow(usize),
    /// Inline CSS edit input (`prop: value`) in Elements tab.
    StyleInput,
    /// Apply button next to inline CSS edit input.
    ApplyStyleButton,
    /// Scrollable Network table body.
    NetworkBody,
    /// Non-control interior drawer background (absorbs clicks).
    DrawerBody,
}

/// Precomputed layout rectangles for the docked DevTools drawer.
#[derive(Clone, Debug, Default)]
pub struct DevToolsLayout {
    /// Entire drawer bounding rectangle (zero-sized when closed).
    pub drawer: UiRect,
    /// Top draggable resize handle rectangle.
    pub resize_handle: UiRect,
    /// Header strip containing tabs, remote badge, and action buttons.
    pub header: UiRect,
    /// Tab button rectangles in [`DevToolsTab::ALL`] order.
    pub tabs: [(DevToolsTab, UiRect); 3],
    /// Remote Servo DevTools badge rectangle (zero-sized when disabled or unauthenticated).
    pub remote_badge: UiRect,
    /// Refresh DOM button (Elements tab only).
    pub refresh_dom_button: UiRect,
    /// Clear log button (Console/Network tabs).
    pub clear_button: UiRect,
    /// Reload page button.
    pub reload_button: UiRect,
    /// Close drawer button.
    pub close_button: UiRect,
    /// Console output scroll region.
    pub console_body: UiRect,
    /// Console JS expression input rectangle.
    pub console_input: UiRect,
    /// Elements tab left pane (DOM tree).
    pub dom_pane: UiRect,
    /// Elements tab right pane (computed styles + box metrics).
    pub style_pane: UiRect,
    /// Elements tab inline CSS edit input rectangle.
    pub style_input: UiRect,
    /// Elements tab Apply CSS button rectangle.
    pub apply_style_button: UiRect,
    /// Network tab scrollable request log region.
    pub network_body: UiRect,
}

/// Bounded per-tab DevTools logs, DOM snapshot, and scroll positions.
#[derive(Clone, Debug, Default)]
pub struct TabDevToolsData {
    /// Console messages captured for this tab.
    pub console: VecDeque<DevToolsConsoleEntry>,
    /// Network requests captured for this tab.
    pub network: VecDeque<DevToolsNetworkEntry>,
    /// Latest bounded DOM snapshot nodes.
    pub dom_nodes: Vec<DevToolsDomNode>,
    /// True when the page exceeded node/depth/size limits.
    pub dom_truncated: bool,
    /// Index of the selected node inside `dom_nodes`.
    pub selected_dom_index: Option<usize>,
    /// Detailed styles/attributes/box metrics for the selected element.
    pub selected_details: Option<DevToolsElementDetails>,
    /// Console vertical scroll offset (row index from top).
    pub console_scroll: usize,
    /// DOM tree vertical scroll offset (row index from top).
    pub dom_scroll: usize,
    /// Network table vertical scroll offset (row index from top).
    pub network_scroll: usize,
    /// Last inline error returned by `devtools.js` or style validation.
    pub last_error: Option<String>,
    /// Monotonic counter for Console entries in this tab.
    next_console_seq: u64,
}

impl TabDevToolsData {
    /// Appends a Console entry while enforcing [`MAX_DEVTOOLS_CONSOLE_ENTRIES`].
    pub fn push_console(&mut self, level: DevToolsConsoleLevel, message: String) {
        self.next_console_seq = self.next_console_seq.saturating_add(1);
        if self.console.len() >= MAX_DEVTOOLS_CONSOLE_ENTRIES {
            let _ = self.console.pop_front();
        }
        let clipped = clip_chars(&message, 1024);
        self.console.push_back(DevToolsConsoleEntry {
            level,
            message: clipped,
            seq: self.next_console_seq,
        });
    }

    /// Appends a Network request entry while enforcing [`MAX_DEVTOOLS_NETWORK_ENTRIES`].
    pub fn push_network(&mut self, mut entry: DevToolsNetworkEntry) {
        if self.network.len() >= MAX_DEVTOOLS_NETWORK_ENTRIES {
            let _ = self.network.pop_front();
        }
        entry.url = clip_chars(&entry.url, 512);
        entry.method = clip_chars(&entry.method, 16);
        entry.resource_type = clip_chars(&entry.resource_type, 32);
        self.network.push_back(entry);
    }

    /// Clears all Console entries for this tab.
    pub fn clear_console(&mut self) {
        self.console.clear();
        self.console_scroll = 0;
    }

    /// Clears all Network entries for this tab.
    pub fn clear_network(&mut self) {
        self.network.clear();
        self.network_scroll = 0;
    }

    /// Returns the currently selected DOM node, if valid.
    pub fn selected_node(&self) -> Option<&DevToolsDomNode> {
        self.selected_dom_index
            .and_then(|idx| self.dom_nodes.get(idx))
    }
}

/// Top-level native DevTools drawer state owned by the browser shell.
#[derive(Clone, Debug)]
pub struct DevToolsState {
    /// Whether the docked bottom drawer is currently open.
    pub open: bool,
    /// Active drawer tab (`Console`, `Elements`, `Network`).
    pub active_tab: DevToolsTab,
    /// Currently inspected browser tab ID.
    pub active_tab_id: u64,
    /// Requested logical drawer height before viewport clamping.
    pub drawer_height: f32,
    /// True while dragging the top resize handle.
    pub resizing: bool,
    /// Active hover target inside the drawer.
    pub hovered: Option<DevToolsHitTarget>,
    /// Which DevTools text input owns keyboard/IME focus.
    pub focused_input: DevToolsInputFocus,
    /// Console JavaScript expression editor state.
    pub console_input: DevToolsInputState,
    /// Elements inline CSS editor state (`prop: value`).
    pub style_input: DevToolsInputState,
    /// Optional loopback Servo remote DevTools port (shown ONLY when authenticated).
    pub remote_devtools_port: Option<u16>,
    /// Must be `true` before the remote DevTools badge displays `127.0.0.1:<port>`.
    pub remote_devtools_authenticated: bool,
    /// Bounded per-tab data map (`MAX_DEVTOOLS_TABS`).
    tabs: HashMap<u64, TabDevToolsData>,
    /// Insertion/LRU eviction order for `tabs`.
    tab_order: VecDeque<u64>,
}

impl Default for DevToolsState {
    fn default() -> Self {
        Self::new()
    }
}

impl DevToolsState {
    /// Creates a closed DevTools drawer state.
    pub fn new() -> Self {
        Self {
            open: false,
            active_tab: DevToolsTab::Console,
            active_tab_id: 0,
            drawer_height: DEFAULT_DEVTOOLS_HEIGHT,
            resizing: false,
            hovered: None,
            focused_input: DevToolsInputFocus::None,
            console_input: DevToolsInputState::new(),
            style_input: DevToolsInputState::new(),
            remote_devtools_port: None,
            remote_devtools_authenticated: false,
            tabs: HashMap::new(),
            tab_order: VecDeque::new(),
        }
    }

    /// Toggles the drawer open/closed (`F12` / `Ctrl+Shift+I`) and returns the new state.
    pub fn toggle(&mut self) -> bool {
        self.open = !self.open;
        if self.open {
            if self.active_tab == DevToolsTab::Console {
                self.focused_input = DevToolsInputFocus::Console;
            }
        } else {
            self.resizing = false;
            self.focused_input = DevToolsInputFocus::None;
            self.console_input.set_preedit(None, None);
            self.style_input.set_preedit(None, None);
        }
        self.open
    }

    /// Opens the drawer directly on `tab`.
    pub fn open_tab(&mut self, tab: DevToolsTab) {
        self.open = true;
        self.active_tab = tab;
        self.focused_input = match tab {
            DevToolsTab::Console => DevToolsInputFocus::Console,
            DevToolsTab::Elements | DevToolsTab::Network => DevToolsInputFocus::None,
        };
    }

    /// Closes the drawer and clears active focus/resize drag.
    pub fn close(&mut self) {
        self.open = false;
        self.resizing = false;
        self.focused_input = DevToolsInputFocus::None;
        self.console_input.set_preedit(None, None);
        self.style_input.set_preedit(None, None);
    }

    /// Switches the active browser tab ID shown in the drawer.
    pub fn set_active_tab_id(&mut self, tab_id: u64) {
        self.active_tab_id = tab_id;
        let _ = self.ensure_tab(tab_id);
    }

    /// Removes all DevTools state associated with a closed browser tab.
    pub fn remove_tab(&mut self, tab_id: u64) {
        self.tabs.remove(&tab_id);
        self.tab_order.retain(|&id| id != tab_id);
    }

    /// Number of tabs currently tracked (bounded by [`MAX_DEVTOOLS_TABS`]).
    pub fn tracked_tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Read-only access to `tab_id`'s DevTools data.
    pub fn tab_data(&self, tab_id: u64) -> Option<&TabDevToolsData> {
        self.tabs.get(&tab_id)
    }

    /// Read-only access to the active tab's DevTools data.
    pub fn active_tab_data(&self) -> Option<&TabDevToolsData> {
        self.tabs.get(&self.active_tab_id)
    }

    /// Sets the remote Servo DevTools endpoint badge state.
    ///
    /// The UI only displays `127.0.0.1:<port>` when `authenticated == true` and `port` is `Some`.
    pub fn set_remote_devtools(&mut self, port: Option<u16>, authenticated: bool) {
        self.remote_devtools_port = if authenticated { port } else { None };
        self.remote_devtools_authenticated = authenticated && port.is_some();
    }

    /// Badge text shown only when remote Servo DevTools is enabled AND authenticated.
    pub fn remote_badge_text(&self) -> Option<String> {
        if self.remote_devtools_authenticated {
            self.remote_devtools_port
                .map(|port| format!("127.0.0.1:{port}"))
        } else {
            None
        }
    }

    /// Records a console message for `tab_id`.
    pub fn record_console(&mut self, tab_id: u64, level: &str, message: String) {
        let lvl = DevToolsConsoleLevel::from_label(level);
        self.ensure_tab(tab_id).push_console(lvl, message);
    }

    /// Records a resource request entry from `load_web_resource` for `tab_id`.
    pub fn record_network(&mut self, tab_id: u64, entry: DevToolsNetworkEntry) {
        self.ensure_tab(tab_id).push_network(entry);
    }

    /// Clears console history for `tab_id`.
    pub fn clear_console(&mut self, tab_id: u64) {
        if let Some(data) = self.tabs.get_mut(&tab_id) {
            data.clear_console();
        }
    }

    /// Clears network log for `tab_id`.
    pub fn clear_network(&mut self, tab_id: u64) {
        if let Some(data) = self.tabs.get_mut(&tab_id) {
            data.clear_network();
        }
    }

    /// Logical height reserved at the bottom of the window (`0.0` when closed).
    pub fn effective_height(&self, win_h: f32, chrome_height: f32) -> f32 {
        if !self.open || win_h <= chrome_height + 24.0 {
            return 0.0;
        }
        let available = (win_h - chrome_height - MIN_CONTENT_HEIGHT_ABOVE_DEVTOOLS).max(0.0);
        if available <= MIN_DEVTOOLS_HEIGHT {
            return available;
        }
        self.drawer_height.clamp(MIN_DEVTOOLS_HEIGHT, available)
    }

    /// Bounding rectangle of the docked bottom drawer (zero-sized when closed).
    pub fn drawer_rect(&self, win_w: f32, win_h: f32, chrome_height: f32) -> UiRect {
        let h = self.effective_height(win_h, chrome_height);
        if h <= 0.0 || win_w <= 0.0 {
            return UiRect::default();
        }
        UiRect::new(0.0, win_h - h, win_w, h)
    }

    /// True if `(x, y)` lies inside the open drawer.
    pub fn contains(&self, win_w: f32, win_h: f32, chrome_height: f32, x: f32, y: f32) -> bool {
        self.open && self.drawer_rect(win_w, win_h, chrome_height).contains(x, y)
    }

    /// Computes all layout rectangles for the current viewport.
    #[allow(clippy::too_many_lines)]
    pub fn layout(&self, win_w: f32, win_h: f32, chrome_height: f32) -> DevToolsLayout {
        let mut lay = DevToolsLayout::default();
        let drawer = self.drawer_rect(win_w, win_h, chrome_height);
        if drawer.w <= 0.0 || drawer.h <= 0.0 {
            return lay;
        }
        lay.drawer = drawer;
        let handle_h = DEVTOOLS_RESIZE_HANDLE_HEIGHT.min(drawer.h);
        lay.resize_handle = UiRect::new(drawer.x, drawer.y, drawer.w, handle_h);

        let header_y = drawer.y + handle_h;
        let header_h = DEVTOOLS_HEADER_HEIGHT.min((drawer.h - handle_h).max(0.0));
        lay.header = UiRect::new(drawer.x, header_y, drawer.w, header_h);

        // Right-aligned header controls: Close, Reload, Clear/Refresh DOM.
        let btn_size = (header_h - SPACE_8).clamp(0.0, 26.0);
        let btn_y = header_y + (header_h - btn_size) * 0.5;
        let mut right_x = drawer.x + drawer.w - SPACE_8;

        if drawer.w >= 40.0 && btn_size > 0.0 {
            right_x -= btn_size;
            lay.close_button = UiRect::new(right_x, btn_y, btn_size, btn_size);
            right_x -= SPACE_4;
        }
        if drawer.w >= 110.0 && btn_size > 0.0 {
            right_x -= btn_size;
            lay.reload_button = UiRect::new(right_x, btn_y, btn_size, btn_size);
            right_x -= SPACE_4;
        }
        if drawer.w >= 170.0 && btn_size > 0.0 {
            if self.active_tab == DevToolsTab::Elements {
                right_x -= 64.0;
                lay.refresh_dom_button = UiRect::new(right_x, btn_y, 64.0, btn_size);
                right_x -= SPACE_4;
            } else {
                right_x -= btn_size;
                lay.clear_button = UiRect::new(right_x, btn_y, btn_size, btn_size);
                right_x -= SPACE_4;
            }
        }

        // Left-aligned tab buttons (shrink gracefully on narrow windows).
        let tabs_avail = (right_x - drawer.x - SPACE_8).max(0.0);
        let tab_w = (tabs_avail / 3.0).clamp(0.0, 86.0);
        let mut tx = drawer.x + SPACE_8;
        for (idx, tab) in DevToolsTab::ALL.iter().copied().enumerate() {
            lay.tabs[idx] = (
                tab,
                UiRect::new(tx, header_y + 2.0, tab_w, (header_h - 4.0).max(0.0)),
            );
            tx += tab_w + 2.0;
        }

        // Remote Servo DevTools endpoint badge ONLY when authenticated & enabled.
        if let Some(badge) = self.remote_badge_text() {
            let badge_w = (badge.len() as f32 * 6.4 + 28.0).clamp(96.0, 168.0);
            if right_x - tx >= badge_w + SPACE_8 {
                let bx = right_x - badge_w - SPACE_4;
                lay.remote_badge = UiRect::new(bx, btn_y, badge_w, btn_size);
            }
        }

        let content_y = header_y + header_h;
        let content_h = (drawer.y + drawer.h - content_y).max(0.0);
        if content_h <= 0.0 {
            return lay;
        }

        match self.active_tab {
            DevToolsTab::Console => {
                let input_h = DEVTOOLS_INPUT_HEIGHT.min(content_h);
                let body_h = (content_h - input_h).max(0.0);
                lay.console_body = UiRect::new(drawer.x, content_y, drawer.w, body_h);
                lay.console_input = UiRect::new(drawer.x, content_y + body_h, drawer.w, input_h);
            }
            DevToolsTab::Elements => {
                let input_h = DEVTOOLS_INPUT_HEIGHT.min(content_h);
                let split_h = (content_h - input_h).max(0.0);
                let dom_w = if drawer.w >= 360.0 {
                    (drawer.w * 0.56).floor()
                } else {
                    (drawer.w * 0.5).floor()
                };
                let style_w = (drawer.w - dom_w).max(0.0);
                lay.dom_pane = UiRect::new(drawer.x, content_y, dom_w, split_h);
                lay.style_pane = UiRect::new(drawer.x + dom_w, content_y, style_w, split_h);
                let apply_w = if drawer.w >= 140.0 { 62.0 } else { 0.0 };
                let style_input_w =
                    (drawer.w - apply_w - if apply_w > 0.0 { SPACE_8 } else { 0.0 }).max(0.0);
                lay.style_input =
                    UiRect::new(drawer.x, content_y + split_h, style_input_w, input_h);
                if apply_w > 0.0 {
                    lay.apply_style_button = UiRect::new(
                        drawer.x + style_input_w + SPACE_4,
                        content_y + split_h + 3.0,
                        apply_w,
                        (input_h - 6.0).max(0.0),
                    );
                }
            }
            DevToolsTab::Network => {
                lay.network_body = UiRect::new(drawer.x, content_y, drawer.w, content_h);
            }
        }
        lay
    }

    /// Hit-tests logical `(x, y)` inside the open DevTools drawer.
    pub fn hit_test(
        &self,
        win_w: f32,
        win_h: f32,
        chrome_height: f32,
        x: f32,
        y: f32,
    ) -> Option<DevToolsHitTarget> {
        if !self.open {
            return None;
        }
        let lay = self.layout(win_w, win_h, chrome_height);
        if !lay.drawer.contains(x, y) {
            return None;
        }
        if lay.resize_handle.contains(x, y) {
            return Some(DevToolsHitTarget::ResizeHandle);
        }
        if lay.close_button.contains(x, y) {
            return Some(DevToolsHitTarget::CloseButton);
        }
        if lay.reload_button.contains(x, y) {
            return Some(DevToolsHitTarget::ReloadButton);
        }
        if lay.refresh_dom_button.contains(x, y) {
            return Some(DevToolsHitTarget::RefreshDomButton);
        }
        if lay.clear_button.contains(x, y) {
            return Some(DevToolsHitTarget::ClearButton);
        }
        for (tab, rect) in lay.tabs {
            if rect.contains(x, y) {
                return Some(DevToolsHitTarget::Tab(tab));
            }
        }
        match self.active_tab {
            DevToolsTab::Console => {
                if lay.console_input.contains(x, y) {
                    return Some(DevToolsHitTarget::ConsoleInput);
                }
                if lay.console_body.contains(x, y) {
                    return Some(DevToolsHitTarget::ConsoleBody);
                }
            }
            DevToolsTab::Elements => {
                if lay.apply_style_button.contains(x, y) {
                    return Some(DevToolsHitTarget::ApplyStyleButton);
                }
                if lay.style_input.contains(x, y) {
                    return Some(DevToolsHitTarget::StyleInput);
                }
                if lay.dom_pane.contains(x, y) {
                    let data = self.active_tab_data();
                    let scroll = data.map_or(0, |d| d.dom_scroll);
                    let total = data.map_or(0, |d| d.dom_nodes.len());
                    let rel_y = (y - lay.dom_pane.y - 2.0).max(0.0);
                    let row = scroll + (rel_y / DEVTOOLS_ROW_HEIGHT) as usize;
                    if row < total {
                        return Some(DevToolsHitTarget::DomRow(row));
                    }
                    return Some(DevToolsHitTarget::DrawerBody);
                }
            }
            DevToolsTab::Network => {
                if lay.network_body.contains(x, y) {
                    return Some(DevToolsHitTarget::NetworkBody);
                }
            }
        }
        Some(DevToolsHitTarget::DrawerBody)
    }

    /// Handles a left mouse press inside the DevTools drawer.
    pub fn handle_click(
        &mut self,
        win_w: f32,
        win_h: f32,
        chrome_height: f32,
        x: f32,
        y: f32,
    ) -> Option<DevToolsAction> {
        let hit = self.hit_test(win_w, win_h, chrome_height, x, y)?;
        match hit {
            DevToolsHitTarget::ResizeHandle => {
                self.resizing = true;
                Some(DevToolsAction::RedrawOnly)
            }
            DevToolsHitTarget::Tab(tab) => {
                self.active_tab = tab;
                self.focused_input = match tab {
                    DevToolsTab::Console => DevToolsInputFocus::Console,
                    DevToolsTab::Elements | DevToolsTab::Network => DevToolsInputFocus::None,
                };
                if tab == DevToolsTab::Elements
                    && self
                        .active_tab_data()
                        .is_none_or(|d| d.dom_nodes.is_empty())
                {
                    return Some(DevToolsAction::RefreshDom {
                        tab_id: self.active_tab_id,
                    });
                }
                Some(DevToolsAction::RedrawOnly)
            }
            DevToolsHitTarget::CloseButton => {
                self.close();
                Some(DevToolsAction::Close)
            }
            DevToolsHitTarget::ReloadButton => Some(DevToolsAction::ReloadPage),
            DevToolsHitTarget::ClearButton => match self.active_tab {
                DevToolsTab::Console => {
                    self.clear_console(self.active_tab_id);
                    Some(DevToolsAction::ClearConsole)
                }
                DevToolsTab::Network => {
                    self.clear_network(self.active_tab_id);
                    Some(DevToolsAction::ClearNetwork)
                }
                DevToolsTab::Elements => Some(DevToolsAction::RedrawOnly),
            },
            DevToolsHitTarget::RefreshDomButton => Some(DevToolsAction::RefreshDom {
                tab_id: self.active_tab_id,
            }),
            DevToolsHitTarget::ConsoleInput => {
                self.focused_input = DevToolsInputFocus::Console;
                Some(DevToolsAction::RedrawOnly)
            }
            DevToolsHitTarget::StyleInput => {
                self.focused_input = DevToolsInputFocus::Style;
                Some(DevToolsAction::RedrawOnly)
            }
            DevToolsHitTarget::ApplyStyleButton => self.submit_style_edit(),
            DevToolsHitTarget::DomRow(row) => {
                self.focused_input = DevToolsInputFocus::None;
                let selector = {
                    let data = self.ensure_tab(self.active_tab_id);
                    let node = data.dom_nodes.get(row)?;
                    data.selected_dom_index = Some(row);
                    node.selector.clone()
                };
                if selector.is_empty() {
                    Some(DevToolsAction::RedrawOnly)
                } else {
                    Some(DevToolsAction::InspectElement {
                        tab_id: self.active_tab_id,
                        selector,
                    })
                }
            }
            DevToolsHitTarget::ConsoleBody
            | DevToolsHitTarget::NetworkBody
            | DevToolsHitTarget::DrawerBody => {
                self.focused_input = DevToolsInputFocus::None;
                Some(DevToolsAction::RedrawOnly)
            }
        }
    }

    /// Updates hover state or active resize height on pointer move.
    pub fn handle_pointer_move(
        &mut self,
        win_w: f32,
        win_h: f32,
        chrome_height: f32,
        x: f32,
        y: f32,
    ) -> bool {
        if !self.open {
            return false;
        }
        if self.resizing {
            let max_h = (win_h - chrome_height - MIN_CONTENT_HEIGHT_ABOVE_DEVTOOLS)
                .max(MIN_DEVTOOLS_HEIGHT);
            let next_h = (win_h - y).clamp(MIN_DEVTOOLS_HEIGHT, max_h);
            if (next_h - self.drawer_height).abs() > 0.5 {
                self.drawer_height = next_h;
                return true;
            }
            return false;
        }
        let next_hover = self.hit_test(win_w, win_h, chrome_height, x, y);
        if next_hover != self.hovered {
            self.hovered = next_hover;
            return true;
        }
        false
    }

    /// Ends an active resize drag.
    pub fn handle_pointer_up(&mut self) {
        self.resizing = false;
    }

    /// Scrolls the list pane under `(x, y)` by `delta_lines` (positive scrolls down).
    pub fn handle_scroll(
        &mut self,
        win_w: f32,
        win_h: f32,
        chrome_height: f32,
        x: f32,
        y: f32,
        delta_lines: i32,
    ) -> bool {
        if !self.open || delta_lines == 0 {
            return false;
        }
        let lay = self.layout(win_w, win_h, chrome_height);
        let active_tab = self.active_tab;
        let tab_id = self.active_tab_id;
        let data = self.ensure_tab(tab_id);
        let apply = |scroll: &mut usize, len: usize, pane_h: f32| -> bool {
            let visible = (pane_h / DEVTOOLS_ROW_HEIGHT).floor().max(1.0) as usize;
            let max_scroll = len.saturating_sub(visible);
            let next = if delta_lines > 0 {
                scroll.saturating_add(delta_lines as usize).min(max_scroll)
            } else {
                scroll.saturating_sub(delta_lines.unsigned_abs() as usize)
            };
            if next != *scroll {
                *scroll = next;
                true
            } else {
                false
            }
        };
        if active_tab == DevToolsTab::Console && lay.console_body.contains(x, y) {
            return apply(
                &mut data.console_scroll,
                data.console.len(),
                lay.console_body.h,
            );
        }
        if active_tab == DevToolsTab::Elements && lay.dom_pane.contains(x, y) {
            return apply(&mut data.dom_scroll, data.dom_nodes.len(), lay.dom_pane.h);
        }
        if active_tab == DevToolsTab::Network && lay.network_body.contains(x, y) {
            return apply(
                &mut data.network_scroll,
                data.network.len(),
                lay.network_body.h,
            );
        }
        false
    }

    /// Updates active IME preedit text for whichever DevTools input is focused.
    pub fn set_preedit(&mut self, preedit: Option<String>, cursor: Option<(usize, usize)>) -> bool {
        match self.focused_input {
            DevToolsInputFocus::Console => {
                self.console_input.set_preedit(preedit, cursor);
                true
            }
            DevToolsInputFocus::Style => {
                self.style_input.set_preedit(preedit, cursor);
                true
            }
            DevToolsInputFocus::None => false,
        }
    }

    /// Commits IME text into whichever DevTools input is focused.
    pub fn commit_ime(&mut self, text: &str) -> bool {
        match self.focused_input {
            DevToolsInputFocus::Console => self.console_input.commit_ime(text),
            DevToolsInputFocus::Style => self.style_input.commit_ime(text),
            DevToolsInputFocus::None => false,
        }
    }

    /// Handles a key press while a DevTools input owns focus.
    pub fn handle_key(
        &mut self,
        key: &KeyCode,
        text: Option<&str>,
        mods: Modifiers,
    ) -> Option<DevToolsAction> {
        if !self.open {
            return None;
        }
        if *key == KeyCode::Escape {
            if self.focused_input != DevToolsInputFocus::None {
                self.focused_input = DevToolsInputFocus::None;
                self.console_input.set_preedit(None, None);
                self.style_input.set_preedit(None, None);
                return Some(DevToolsAction::RedrawOnly);
            }
            self.close();
            return Some(DevToolsAction::Close);
        }
        let focus = self.focused_input;
        if focus == DevToolsInputFocus::None {
            return None;
        }
        let input = match focus {
            DevToolsInputFocus::Console => &mut self.console_input,
            DevToolsInputFocus::Style => &mut self.style_input,
            DevToolsInputFocus::None => return None,
        };
        if mods.ctrl && !mods.alt {
            if let KeyCode::Character(ch) = key {
                if ch.eq_ignore_ascii_case("a") {
                    input.select_all();
                    return Some(DevToolsAction::RedrawOnly);
                }
            }
            return None;
        }
        if mods.alt {
            return None;
        }
        match key {
            KeyCode::Enter => match focus {
                DevToolsInputFocus::Console => self.submit_console_expression(),
                DevToolsInputFocus::Style => self.submit_style_edit(),
                DevToolsInputFocus::None => None,
            },
            KeyCode::Backspace => {
                input.delete_backward();
                Some(DevToolsAction::RedrawOnly)
            }
            KeyCode::Delete => {
                input.delete_forward();
                Some(DevToolsAction::RedrawOnly)
            }
            KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::Home | KeyCode::End => {
                input.move_caret(key, mods.shift);
                Some(DevToolsAction::RedrawOnly)
            }
            KeyCode::ArrowUp if focus == DevToolsInputFocus::Console => {
                input.step_history(-1);
                Some(DevToolsAction::RedrawOnly)
            }
            KeyCode::ArrowDown if focus == DevToolsInputFocus::Console => {
                input.step_history(1);
                Some(DevToolsAction::RedrawOnly)
            }
            KeyCode::Space => {
                input.insert_text(" ");
                Some(DevToolsAction::RedrawOnly)
            }
            KeyCode::Character(ch) => {
                let payload = text.unwrap_or(ch.as_str());
                input.insert_text(payload);
                Some(DevToolsAction::RedrawOnly)
            }
            _ => None,
        }
    }

    fn submit_console_expression(&mut self) -> Option<DevToolsAction> {
        let expr = self.console_input.take_submitted()?;
        let tab_id = self.active_tab_id;
        self.ensure_tab(tab_id)
            .push_console(DevToolsConsoleLevel::Command, expr.clone());
        Some(DevToolsAction::EvalJs {
            tab_id,
            expression: expr,
        })
    }

    fn submit_style_edit(&mut self) -> Option<DevToolsAction> {
        let raw = self.style_input.text.trim().to_owned();
        let tab_id = self.active_tab_id;
        let Some((property, value)) = parse_inline_style_edit(&raw) else {
            self.ensure_tab(tab_id).last_error = Some(String::from("Use format: property: value"));
            return Some(DevToolsAction::RedrawOnly);
        };
        let selector = self
            .tabs
            .get(&tab_id)
            .and_then(TabDevToolsData::selected_node)
            .map(|n| n.selector.clone())
            .filter(|s| !s.is_empty());
        let Some(selector) = selector else {
            self.ensure_tab(tab_id).last_error = Some(String::from("Select an element first"));
            return Some(DevToolsAction::RedrawOnly);
        };
        self.ensure_tab(tab_id).last_error = None;
        let _ = self.style_input.take_submitted();
        Some(DevToolsAction::ApplyInlineStyle {
            tab_id,
            selector,
            property,
            value,
        })
    }

    /// Builds the JS command string for taking a bounded DOM snapshot.
    pub fn build_snapshot_js() -> String {
        let mode = json_quote_str("snapshot");
        replace_placeholders_single_pass(
            DEVTOOLS_JS,
            &[
                ("__MODE__", &mode),
                ("__SELECTOR__", "\"\""),
                ("__PROP__", "\"\""),
                ("__VALUE__", "\"\""),
            ],
        )
    }

    /// Builds the JS command string for inspecting a selected element by CSS selector.
    pub fn build_inspect_js(selector: &str) -> String {
        let mode = json_quote_str("inspect");
        let sel = json_quote_str(selector);
        replace_placeholders_single_pass(
            DEVTOOLS_JS,
            &[
                ("__MODE__", &mode),
                ("__SELECTOR__", &sel),
                ("__PROP__", "\"\""),
                ("__VALUE__", "\"\""),
            ],
        )
    }

    /// Builds the JS command string for editing an inline CSS property safely.
    pub fn build_set_style_js(selector: &str, property: &str, value: &str) -> String {
        let mode = json_quote_str("set_style");
        let sel = json_quote_str(selector);
        let prop = json_quote_str(property);
        let val = json_quote_str(value);
        replace_placeholders_single_pass(
            DEVTOOLS_JS,
            &[
                ("__MODE__", &mode),
                ("__SELECTOR__", &sel),
                ("__PROP__", &prop),
                ("__VALUE__", &val),
            ],
        )
    }

    /// Parses a JSON payload emitted by `devtools.js` (`mode: "snapshot"`) and updates `tab_id`.
    ///
    /// # Errors
    /// Returns an error string when JSON is malformed, oversized, or reports `ok: false`.
    pub fn apply_dom_snapshot_json(
        &mut self,
        tab_id: u64,
        raw_json: &str,
    ) -> Result<usize, String> {
        let value = parse_json_bounded(raw_json)?;
        let obj = value
            .as_object()
            .ok_or_else(|| String::from("snapshot payload is not an object"))?;
        if !obj_bool(obj, "ok").unwrap_or(false) {
            let msg = obj_str(obj, "error")
                .unwrap_or("DOM snapshot failed")
                .to_owned();
            self.ensure_tab(tab_id).last_error = Some(msg.clone());
            return Err(msg);
        }
        let truncated = obj_bool(obj, "truncated").unwrap_or(false);
        let arr =
            obj_array(obj, "nodes").ok_or_else(|| String::from("snapshot missing nodes array"))?;
        let mut nodes = Vec::with_capacity(arr.len().min(MAX_DEVTOOLS_DOM_NODES));
        for item in arr.iter().take(MAX_DEVTOOLS_DOM_NODES) {
            let Some(n) = item.as_object() else {
                continue;
            };
            nodes.push(DevToolsDomNode {
                depth: obj_f64(n, "depth").unwrap_or(0.0).clamp(0.0, 64.0) as u16,
                tag: obj_str(n, "tag").unwrap_or("node").to_owned(),
                id: obj_str(n, "id").unwrap_or("").to_owned(),
                classes: obj_str(n, "classes").unwrap_or("").to_owned(),
                text_preview: obj_str(n, "text").unwrap_or("").to_owned(),
                selector: obj_str(n, "selector").unwrap_or("").to_owned(),
                child_count: obj_f64(n, "children").unwrap_or(0.0).max(0.0) as u32,
            });
        }
        let count = nodes.len();
        let data = self.ensure_tab(tab_id);
        data.dom_nodes = nodes;
        data.dom_truncated = truncated;
        data.dom_scroll = 0;
        data.selected_dom_index = if count > 0 { Some(0) } else { None };
        data.selected_details = None;
        data.last_error = None;
        Ok(count)
    }

    /// Parses a JSON payload emitted by `devtools.js` (`mode: "inspect"` or `"set_style"`).
    ///
    /// # Errors
    /// Returns an error string when JSON is malformed, oversized, or reports `ok: false`.
    pub fn apply_element_details_json(
        &mut self,
        tab_id: u64,
        raw_json: &str,
    ) -> Result<(), String> {
        let value = parse_json_bounded(raw_json)?;
        let obj = value
            .as_object()
            .ok_or_else(|| String::from("inspect payload is not an object"))?;
        if !obj_bool(obj, "ok").unwrap_or(false) {
            let msg = obj_str(obj, "error")
                .unwrap_or("Element inspect failed")
                .to_owned();
            self.ensure_tab(tab_id).last_error = Some(msg.clone());
            return Err(msg);
        }
        let mode = obj_str(obj, "mode").unwrap_or("inspect");
        let computed_styles = parse_kv_pairs(obj_array(obj, "computed"));
        let inline_styles = parse_kv_pairs(obj_array(obj, "inline"));
        let data = self.ensure_tab(tab_id);
        if mode == "set_style" {
            if let Some(ref mut existing) = data.selected_details {
                existing.computed_styles = computed_styles;
                existing.inline_styles = inline_styles;
                data.last_error = None;
                return Ok(());
            }
        }
        let attributes = parse_kv_pairs(obj_array(obj, "attributes"));
        let box_metrics = obj_object(obj, "box").map_or_else(DevToolsBoxMetrics::default, |b| {
            DevToolsBoxMetrics {
                x: obj_f64(b, "x").unwrap_or(0.0) as f32,
                y: obj_f64(b, "y").unwrap_or(0.0) as f32,
                width: obj_f64(b, "width").unwrap_or(0.0) as f32,
                height: obj_f64(b, "height").unwrap_or(0.0) as f32,
            }
        });
        data.selected_details = Some(DevToolsElementDetails {
            selector: obj_str(obj, "selector").unwrap_or("").to_owned(),
            tag: obj_str(obj, "tag").unwrap_or("").to_owned(),
            attributes,
            computed_styles,
            inline_styles,
            box_metrics,
        });
        data.last_error = None;
        Ok(())
    }

    /// Renders the DevTools drawer onto an RGBA8 framebuffer (no-op when closed).
    pub fn paint(
        &self,
        buf: &mut [u8],
        width: u32,
        height: u32,
        scale: f32,
        light: bool,
        chrome_height: f32,
    ) {
        if !self.open || width == 0 || height == 0 {
            return;
        }
        let s = scale.max(0.1);
        let mut canvas = Canvas::new(buf, width, height, s, light);
        self.paint_on_canvas(
            &mut canvas,
            width as f32 / s,
            height as f32 / s,
            chrome_height,
        );
    }

    /// Paints the DevTools drawer directly onto an existing Chrome [`Canvas`].
    #[allow(clippy::too_many_lines)]
    pub(crate) fn paint_on_canvas(
        &self,
        c: &mut Canvas<'_>,
        win_w: f32,
        win_h: f32,
        chrome_height: f32,
    ) {
        if !self.open {
            return;
        }
        let lay = self.layout(win_w, win_h, chrome_height);
        if lay.drawer.w <= 0.0 || lay.drawer.h <= 0.0 {
            return;
        }
        let p = c.p;

        // Drawer background and top split resize border.
        c.rect(lay.drawer, p.bg);
        let handle_color = if self.resizing || self.hovered == Some(DevToolsHitTarget::ResizeHandle)
        {
            p.accent
        } else {
            p.border
        };
        c.rect(
            UiRect::new(
                lay.resize_handle.x,
                lay.resize_handle.y,
                lay.resize_handle.w,
                1.0,
            ),
            handle_color,
        );
        if self.resizing || self.hovered == Some(DevToolsHitTarget::ResizeHandle) {
            c.rect(
                UiRect::new(
                    lay.resize_handle.x,
                    lay.resize_handle.y + 1.0,
                    lay.resize_handle.w,
                    2.0,
                ),
                p.accent,
            );
        }

        // Header bar.
        c.rect(lay.header, p.bar);
        c.rect(
            UiRect::new(
                lay.header.x,
                lay.header.y + lay.header.h - 1.0,
                lay.header.w,
                1.0,
            ),
            p.border,
        );

        for (tab, rect) in lay.tabs {
            if rect.w <= 0.0 {
                continue;
            }
            let active = self.active_tab == tab;
            let hovered = self.hovered == Some(DevToolsHitTarget::Tab(tab));
            if hovered && !active {
                c.round(rect, RADIUS_SM, p.hover);
            }
            let label_color = if active { p.accent } else { p.secondary };
            let weight = if active { SEMIBOLD } else { MEDIUM };
            c.center(tab.label(), rect, TOOLTIP_TEXT, weight, label_color);
            if active {
                c.rect(
                    UiRect::new(
                        rect.x + SPACE_8,
                        rect.y + rect.h - 2.0,
                        (rect.w - SPACE_16).max(0.0),
                        2.0,
                    ),
                    p.accent,
                );
            }
        }

        // Remote Servo DevTools badge ONLY when enabled AND authenticated.
        if let Some(badge) = self.remote_badge_text() {
            if lay.remote_badge.w > 0.0 {
                c.round(lay.remote_badge, RADIUS_SM, p.selected);
                c.icon(
                    Icon::Lock,
                    UiRect::new(
                        lay.remote_badge.x + SPACE_4,
                        lay.remote_badge.y + 4.0,
                        16.0,
                        (lay.remote_badge.h - 8.0).max(0.0),
                    ),
                    p.success,
                );
                c.text(
                    &badge,
                    UiRect::new(
                        lay.remote_badge.x + 22.0,
                        lay.remote_badge.y,
                        (lay.remote_badge.w - 26.0).max(0.0),
                        lay.remote_badge.h,
                    ),
                    11.0,
                    SEMIBOLD,
                    p.text,
                );
            }
        }

        // Action buttons.
        if lay.refresh_dom_button.w > 0.0 {
            let hover = self.hovered == Some(DevToolsHitTarget::RefreshDomButton);
            c.round(
                lay.refresh_dom_button,
                RADIUS_SM,
                if hover { p.hover } else { p.surface },
            );
            c.center("Refresh", lay.refresh_dom_button, 11.5, MEDIUM, p.text);
        }
        if lay.clear_button.w > 0.0 {
            if self.hovered == Some(DevToolsHitTarget::ClearButton) {
                c.round(lay.clear_button, RADIUS_SM, p.hover);
            }
            c.icon(Icon::Trash, lay.clear_button, p.secondary);
        }
        if lay.reload_button.w > 0.0 {
            if self.hovered == Some(DevToolsHitTarget::ReloadButton) {
                c.round(lay.reload_button, RADIUS_SM, p.hover);
            }
            c.icon(Icon::Reload, lay.reload_button, p.secondary);
        }
        if lay.close_button.w > 0.0 {
            if self.hovered == Some(DevToolsHitTarget::CloseButton) {
                c.round(lay.close_button, RADIUS_SM, p.hover);
            }
            c.icon(Icon::Close, lay.close_button, p.secondary);
        }

        match self.active_tab {
            DevToolsTab::Console => self.paint_console(c, &lay),
            DevToolsTab::Elements => self.paint_elements(c, &lay),
            DevToolsTab::Network => self.paint_network(c, &lay),
        }
    }

    fn paint_console(&self, c: &mut Canvas<'_>, lay: &DevToolsLayout) {
        let p = c.p;
        let data = self.active_tab_data();
        let body = lay.console_body;
        if body.h > 0.0 {
            c.rect(body, p.surface);
            let visible = (body.h / DEVTOOLS_ROW_HEIGHT).floor().max(1.0) as usize;
            if let Some(d) = data {
                let start = d.console_scroll.min(d.console.len());
                for (i, entry) in d.console.iter().skip(start).take(visible).enumerate() {
                    let y = body.y + i as f32 * DEVTOOLS_ROW_HEIGHT;
                    let row_rect = UiRect::new(body.x, y, body.w, DEVTOOLS_ROW_HEIGHT);
                    if entry.level == DevToolsConsoleLevel::Error {
                        c.rect(row_rect, Color::rgba(p.error.r, p.error.g, p.error.b, 28));
                    } else if entry.level == DevToolsConsoleLevel::Warn {
                        c.rect(
                            row_rect,
                            Color::rgba(p.warning.r, p.warning.g, p.warning.b, 24),
                        );
                    }
                    let tag_color = match entry.level {
                        DevToolsConsoleLevel::Error => p.error,
                        DevToolsConsoleLevel::Warn => p.warning,
                        DevToolsConsoleLevel::Info | DevToolsConsoleLevel::Command => p.accent,
                        DevToolsConsoleLevel::Debug | DevToolsConsoleLevel::Result => p.muted,
                        DevToolsConsoleLevel::Log => p.secondary,
                    };
                    c.text(
                        entry.level.label(),
                        UiRect::new(body.x + SPACE_8, y, 30.0, DEVTOOLS_ROW_HEIGHT),
                        11.0,
                        SEMIBOLD,
                        tag_color,
                    );
                    c.text(
                        &entry.message,
                        UiRect::new(
                            body.x + 42.0,
                            y,
                            (body.w - 50.0).max(0.0),
                            DEVTOOLS_ROW_HEIGHT,
                        ),
                        TOOLTIP_TEXT,
                        REGULAR,
                        if entry.level == DevToolsConsoleLevel::Error {
                            p.error
                        } else if entry.level == DevToolsConsoleLevel::Warn {
                            p.warning
                        } else {
                            p.text
                        },
                    );
                    c.rect(
                        UiRect::new(body.x, y + DEVTOOLS_ROW_HEIGHT - 1.0, body.w, 1.0),
                        p.bg,
                    );
                }
                if d.console.is_empty() {
                    c.text(
                        "Console is empty. Evaluate JavaScript below.",
                        UiRect::new(
                            body.x + SPACE_12,
                            body.y + SPACE_8,
                            (body.w - SPACE_16).max(0.0),
                            22.0,
                        ),
                        TOOLTIP_TEXT,
                        REGULAR,
                        p.muted,
                    );
                }
            } else {
                c.text(
                    "Console is empty. Evaluate JavaScript below.",
                    UiRect::new(
                        body.x + SPACE_12,
                        body.y + SPACE_8,
                        (body.w - SPACE_16).max(0.0),
                        22.0,
                    ),
                    TOOLTIP_TEXT,
                    REGULAR,
                    p.muted,
                );
            }
        }

        // Interactive JS input bar with IME preedit indicator.
        let input_r = lay.console_input;
        if input_r.h > 0.0 {
            c.rect(input_r, p.field);
            c.rect(UiRect::new(input_r.x, input_r.y, input_r.w, 1.0), p.border);
            let focused = self.focused_input == DevToolsInputFocus::Console;
            c.icon(
                Icon::ChevronRight,
                UiRect::new(input_r.x + SPACE_4, input_r.y, 20.0, input_r.h),
                if focused { p.accent } else { p.muted },
            );
            let text_area = UiRect::new(
                input_r.x + 26.0,
                input_r.y,
                (input_r.w - 34.0).max(0.0),
                input_r.h,
            );
            paint_input_text(
                c,
                &self.console_input,
                text_area,
                focused,
                "Evaluate JS expression…",
            );
        }
    }

    fn paint_elements(&self, c: &mut Canvas<'_>, lay: &DevToolsLayout) {
        let p = c.p;
        let data = self.active_tab_data();

        // Left pane: bounded DOM tree.
        c.rect(lay.dom_pane, p.surface);
        if lay.dom_pane.h > 0.0 && lay.dom_pane.w > 0.0 {
            let visible = (lay.dom_pane.h / DEVTOOLS_ROW_HEIGHT).floor().max(1.0) as usize;
            if let Some(d) = data {
                if d.dom_nodes.is_empty() {
                    c.text(
                        "Click Refresh to inspect DOM.",
                        UiRect::new(
                            lay.dom_pane.x + SPACE_12,
                            lay.dom_pane.y + SPACE_8,
                            (lay.dom_pane.w - SPACE_16).max(0.0),
                            22.0,
                        ),
                        TOOLTIP_TEXT,
                        REGULAR,
                        p.muted,
                    );
                } else {
                    for (offset, node) in d
                        .dom_nodes
                        .iter()
                        .skip(d.dom_scroll)
                        .take(visible)
                        .enumerate()
                    {
                        let idx = d.dom_scroll + offset;
                        let y = lay.dom_pane.y + offset as f32 * DEVTOOLS_ROW_HEIGHT;
                        let selected = d.selected_dom_index == Some(idx);
                        let hovered = self.hovered == Some(DevToolsHitTarget::DomRow(idx));
                        if selected {
                            c.rect(
                                UiRect::new(lay.dom_pane.x, y, lay.dom_pane.w, DEVTOOLS_ROW_HEIGHT),
                                p.selected,
                            );
                        } else if hovered {
                            c.rect(
                                UiRect::new(lay.dom_pane.x, y, lay.dom_pane.w, DEVTOOLS_ROW_HEIGHT),
                                p.hover,
                            );
                        }
                        let indent = (f32::from(node.depth) * 10.0).min(lay.dom_pane.w * 0.45);
                        let mut label = format!("<{}", node.tag);
                        if !node.id.is_empty() {
                            label.push('#');
                            label.push_str(&node.id);
                        }
                        if !node.classes.is_empty() {
                            label.push('.');
                            label.push_str(&node.classes.replace(' ', "."));
                        }
                        label.push('>');
                        if !node.text_preview.is_empty() {
                            label.push(' ');
                            label.push_str(&node.text_preview);
                        }
                        c.text(
                            &label,
                            UiRect::new(
                                lay.dom_pane.x + SPACE_8 + indent,
                                y,
                                (lay.dom_pane.w - SPACE_12 - indent).max(0.0),
                                DEVTOOLS_ROW_HEIGHT,
                            ),
                            TOOLTIP_TEXT,
                            if selected { SEMIBOLD } else { REGULAR },
                            if selected { p.text } else { p.secondary },
                        );
                    }
                }
            }
        }

        // Divider between DOM tree and computed styles pane.
        c.rect(
            UiRect::new(lay.style_pane.x, lay.style_pane.y, 1.0, lay.style_pane.h),
            p.border,
        );

        // Right pane: box metrics + computed styles + inline styles.
        c.rect(
            UiRect::new(
                lay.style_pane.x + 1.0,
                lay.style_pane.y,
                (lay.style_pane.w - 1.0).max(0.0),
                lay.style_pane.h,
            ),
            p.bg,
        );
        if lay.style_pane.w > 24.0 && lay.style_pane.h > 20.0 {
            let inner_x = lay.style_pane.x + SPACE_8;
            let inner_w = (lay.style_pane.w - SPACE_16).max(0.0);
            let mut y = lay.style_pane.y + SPACE_4;
            if let Some(d) = data {
                if let Some(ref err) = d.last_error {
                    c.text(
                        err,
                        UiRect::new(inner_x, y, inner_w, 18.0),
                        11.5,
                        SEMIBOLD,
                        p.error,
                    );
                    y += 20.0;
                }
                if let Some(ref det) = d.selected_details {
                    let b = det.box_metrics;
                    let summary = format!(
                        "{}  box: {:.0}×{:.0} @ ({:.0}, {:.0})",
                        det.tag, b.width, b.height, b.x, b.y
                    );
                    c.text(
                        &summary,
                        UiRect::new(inner_x, y, inner_w, 20.0),
                        11.5,
                        SEMIBOLD,
                        p.accent,
                    );
                    y += 22.0;
                    for (name, val) in &det.computed_styles {
                        if y + 18.0 > lay.style_pane.y + lay.style_pane.h {
                            break;
                        }
                        let line = format!("{name}: {val}");
                        c.text(
                            &line,
                            UiRect::new(inner_x, y, inner_w, 18.0),
                            11.5,
                            REGULAR,
                            p.secondary,
                        );
                        y += 18.0;
                    }
                } else {
                    c.text(
                        "Select a DOM node to inspect computed styles.",
                        UiRect::new(inner_x, y, inner_w, 20.0),
                        TOOLTIP_TEXT,
                        REGULAR,
                        p.muted,
                    );
                }
            }
        }

        // Inline CSS edit bar (`prop: value`).
        let input_r = lay.style_input;
        if input_r.h > 0.0 {
            c.rect(
                UiRect::new(lay.drawer.x, input_r.y, lay.drawer.w, input_r.h),
                p.field,
            );
            c.rect(
                UiRect::new(lay.drawer.x, input_r.y, lay.drawer.w, 1.0),
                p.border,
            );
            let focused = self.focused_input == DevToolsInputFocus::Style;
            paint_input_text(
                c,
                &self.style_input,
                UiRect::new(
                    input_r.x + SPACE_8,
                    input_r.y,
                    (input_r.w - SPACE_16).max(0.0),
                    input_r.h,
                ),
                focused,
                "Inline CSS (e.g. color: #b194ff)",
            );
            if lay.apply_style_button.w > 0.0 {
                let hover = self.hovered == Some(DevToolsHitTarget::ApplyStyleButton);
                c.round(
                    lay.apply_style_button,
                    RADIUS_SM,
                    if hover { p.accent } else { p.selected },
                );
                c.center(
                    "Apply",
                    lay.apply_style_button,
                    11.5,
                    SEMIBOLD,
                    if hover { p.bg } else { p.accent },
                );
            }
        }
    }

    fn paint_network(&self, c: &mut Canvas<'_>, lay: &DevToolsLayout) {
        let p = c.p;
        let body = lay.network_body;
        if body.h <= 0.0 || body.w <= 0.0 {
            return;
        }
        c.rect(body, p.surface);
        // Column header row.
        let hdr_h = DEVTOOLS_ROW_HEIGHT.min(body.h);
        c.rect(UiRect::new(body.x, body.y, body.w, hdr_h), p.bar);
        c.rect(
            UiRect::new(body.x, body.y + hdr_h - 1.0, body.w, 1.0),
            p.border,
        );

        let method_w = 50.0;
        let status_w = 72.0;
        let type_w = 76.0;
        let time_w = 58.0;
        let url_w = (body.w - method_w - status_w - type_w - time_w - SPACE_16).max(0.0);

        let x_method = body.x + SPACE_8;
        let x_status = x_method + method_w;
        let x_type = x_status + status_w;
        let x_time = x_type + type_w;
        let x_url = x_time + time_w;

        c.text(
            "Method",
            UiRect::new(x_method, body.y, method_w, hdr_h),
            11.0,
            SEMIBOLD,
            p.secondary,
        );
        c.text(
            "Shields",
            UiRect::new(x_status, body.y, status_w, hdr_h),
            11.0,
            SEMIBOLD,
            p.secondary,
        );
        c.text(
            "Type",
            UiRect::new(x_type, body.y, type_w, hdr_h),
            11.0,
            SEMIBOLD,
            p.secondary,
        );
        c.text(
            "Time",
            UiRect::new(x_time, body.y, time_w, hdr_h),
            11.0,
            SEMIBOLD,
            p.secondary,
        );
        c.text(
            "URL",
            UiRect::new(x_url, body.y, url_w, hdr_h),
            11.0,
            SEMIBOLD,
            p.secondary,
        );

        let Some(d) = self.active_tab_data() else {
            return;
        };
        if d.network.is_empty() {
            c.text(
                "No requests captured yet for this tab.",
                UiRect::new(
                    body.x + SPACE_12,
                    body.y + hdr_h + SPACE_8,
                    (body.w - SPACE_16).max(0.0),
                    22.0,
                ),
                TOOLTIP_TEXT,
                REGULAR,
                p.muted,
            );
            return;
        }
        let visible = ((body.h - hdr_h) / DEVTOOLS_ROW_HEIGHT).floor().max(0.0) as usize;
        for (i, entry) in d
            .network
            .iter()
            .skip(d.network_scroll)
            .take(visible)
            .enumerate()
        {
            let y = body.y + hdr_h + i as f32 * DEVTOOLS_ROW_HEIGHT;
            let status_color = match entry.status {
                DevToolsNetworkStatus::Allowed => p.success,
                DevToolsNetworkStatus::Blocked => p.error,
            };
            c.text(
                &entry.method,
                UiRect::new(x_method, y, method_w, DEVTOOLS_ROW_HEIGHT),
                11.5,
                REGULAR,
                p.secondary,
            );
            c.text(
                entry.status.label(),
                UiRect::new(x_status, y, status_w, DEVTOOLS_ROW_HEIGHT),
                11.0,
                SEMIBOLD,
                status_color,
            );
            c.text(
                &entry.resource_type,
                UiRect::new(x_type, y, type_w, DEVTOOLS_ROW_HEIGHT),
                11.5,
                REGULAR,
                p.muted,
            );
            c.text(
                &format!("{}ms", entry.elapsed_ms),
                UiRect::new(x_time, y, time_w, DEVTOOLS_ROW_HEIGHT),
                11.5,
                REGULAR,
                p.muted,
            );
            c.text(
                &entry.url,
                UiRect::new(x_url, y, url_w, DEVTOOLS_ROW_HEIGHT),
                11.5,
                REGULAR,
                p.text,
            );
            c.rect(
                UiRect::new(body.x, y + DEVTOOLS_ROW_HEIGHT - 1.0, body.w, 1.0),
                p.bg,
            );
        }
    }

    fn ensure_tab(&mut self, tab_id: u64) -> &mut TabDevToolsData {
        if !self.tabs.contains_key(&tab_id) {
            while self.tabs.len() >= MAX_DEVTOOLS_TABS {
                let evict = self
                    .tab_order
                    .iter()
                    .copied()
                    .find(|&id| id != self.active_tab_id);
                if let Some(old_id) = evict {
                    self.tabs.remove(&old_id);
                    self.tab_order.retain(|&id| id != old_id);
                } else {
                    break;
                }
            }
            self.tabs.insert(tab_id, TabDevToolsData::default());
            self.tab_order.push_back(tab_id);
        }
        self.tabs.entry(tab_id).or_default()
    }
}

fn paint_input_text(
    c: &mut Canvas<'_>,
    input: &DevToolsInputState,
    area: UiRect,
    focused: bool,
    placeholder: &str,
) {
    if area.w <= 0.0 || area.h <= 0.0 {
        return;
    }
    let p = c.p;
    let display = input.display_text();
    if display.is_empty() {
        c.text(placeholder, area, TOOLTIP_TEXT, REGULAR, p.muted);
        if focused {
            c.rect(
                UiRect::new(area.x, area.y + 6.0, 1.5, (area.h - 12.0).max(0.0)),
                p.accent,
            );
        }
        return;
    }
    if focused {
        let sel = input.selection();
        if !sel.is_empty() {
            let x0 = area.x + c.measure(&input.text[..sel.start], TOOLTIP_TEXT, REGULAR);
            let x1 = area.x + c.measure(&input.text[..sel.end], TOOLTIP_TEXT, REGULAR);
            c.round(
                UiRect::new(
                    x0,
                    area.y + 5.0,
                    (x1 - x0).max(2.0).min(area.w),
                    (area.h - 10.0).max(0.0),
                ),
                2.0,
                p.selected,
            );
        }
    }
    c.text(&display, area, TOOLTIP_TEXT, REGULAR, p.text);
    if focused {
        if let Some(ref pre) = input.preedit {
            let prefix_w = c.measure(
                &input.text[..floor_boundary(&input.text, input.caret)],
                TOOLTIP_TEXT,
                REGULAR,
            );
            let pre_w = c.measure(pre, TOOLTIP_TEXT, REGULAR);
            let x = (area.x + prefix_w).min(area.x + area.w);
            c.rect(
                UiRect::new(
                    x,
                    area.y + area.h - 5.0,
                    pre_w.min((area.x + area.w - x).max(0.0)),
                    1.5,
                ),
                p.accent,
            );
        } else {
            let prefix_w = c.measure(
                &input.text[..floor_boundary(&input.text, input.caret)],
                TOOLTIP_TEXT,
                REGULAR,
            );
            let caret_x = (area.x + prefix_w).min(area.x + area.w - 1.5);
            c.rect(
                UiRect::new(caret_x, area.y + 6.0, 1.5, (area.h - 12.0).max(0.0)),
                p.accent,
            );
        }
    }
}

/// Validates and splits an inline CSS edit string like `"color: #fff"` into `(property, value)`.
pub fn parse_inline_style_edit(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    let (prop_raw, val_raw) = trimmed.split_once(':')?;
    let prop = prop_raw.trim();
    if !is_valid_css_property_name(prop) {
        return None;
    }
    let val = val_raw.trim().trim_end_matches(';').trim();
    if val.chars().any(is_disallowed_input_char) {
        return None;
    }
    Some((prop.to_ascii_lowercase(), val.to_owned()))
}

fn is_valid_css_property_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    let start = if bytes[0] == b'-' { 1 } else { 0 };
    let Some(&first) = bytes.get(start) else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    bytes[start + 1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
}

fn is_disallowed_input_char(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn floor_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let cur = floor_boundary(s, idx);
    s[..cur].char_indices().next_back().map_or(0, |(i, _)| i)
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    let cur = floor_boundary(s, idx);
    s[cur..]
        .chars()
        .next()
        .map_or(s.len(), |ch| cur + ch.len_utf8())
}

fn clip_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

/// JSON-quotes `input` safely for embedding inside JavaScript source text.
pub fn json_quote_str(input: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(input.len() + 2);
    out.push('"');
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------------------
// Minimal, zero-dependency, recursion-bounded JSON parser for devtools.js.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum JsonVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Self>),
    Obj(Vec<(String, Self)>),
}

impl JsonVal {
    fn as_object(&self) -> Option<&[(String, Self)]> {
        match self {
            Self::Obj(entries) => Some(entries),
            _ => None,
        }
    }
}

fn obj_get<'a>(obj: &'a [(String, JsonVal)], key: &str) -> Option<&'a JsonVal> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn obj_bool(obj: &[(String, JsonVal)], key: &str) -> Option<bool> {
    match obj_get(obj, key)? {
        JsonVal::Bool(b) => Some(*b),
        _ => None,
    }
}

fn obj_f64(obj: &[(String, JsonVal)], key: &str) -> Option<f64> {
    match obj_get(obj, key)? {
        JsonVal::Num(n) => Some(*n),
        _ => None,
    }
}

fn obj_str<'a>(obj: &'a [(String, JsonVal)], key: &str) -> Option<&'a str> {
    match obj_get(obj, key)? {
        JsonVal::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

fn obj_array<'a>(obj: &'a [(String, JsonVal)], key: &str) -> Option<&'a [JsonVal]> {
    match obj_get(obj, key)? {
        JsonVal::Arr(items) => Some(items.as_slice()),
        _ => None,
    }
}

fn obj_object<'a>(obj: &'a [(String, JsonVal)], key: &str) -> Option<&'a [(String, JsonVal)]> {
    match obj_get(obj, key)? {
        JsonVal::Obj(entries) => Some(entries.as_slice()),
        _ => None,
    }
}

fn parse_kv_pairs(arr: Option<&[JsonVal]>) -> Vec<(String, String)> {
    let Some(items) = arr else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len().min(64));
    for item in items.iter().take(64) {
        if let JsonVal::Arr(pair) = item {
            if let (Some(JsonVal::Str(k)), Some(JsonVal::Str(v))) = (pair.first(), pair.get(1)) {
                out.push((k.clone(), v.clone()));
            }
        }
    }
    out
}

fn parse_json_bounded(raw: &str) -> Result<JsonVal, String> {
    if raw.len() > MAX_JSON_BYTES {
        return Err(String::from("DevTools JSON exceeds size limit"));
    }
    let mut parser = JsonParser {
        bytes: raw.as_bytes(),
        pos: 0,
    };
    let val = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(String::from("trailing bytes in DevTools JSON"));
    }
    Ok(val)
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl JsonParser<'_> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonVal, String> {
        if depth > MAX_JSON_DEPTH {
            return Err(String::from("DevTools JSON nesting depth exceeded"));
        }
        self.skip_ws();
        let &b = self
            .bytes
            .get(self.pos)
            .ok_or_else(|| String::from("unexpected end of JSON"))?;
        match b {
            b'"' => self.parse_string().map(JsonVal::Str),
            b'{' => self.parse_object(depth + 1),
            b'[' => self.parse_array(depth + 1),
            b't' => self.consume_literal(b"true", JsonVal::Bool(true)),
            b'f' => self.consume_literal(b"false", JsonVal::Bool(false)),
            b'n' => self.consume_literal(b"null", JsonVal::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(String::from("unexpected token in JSON")),
        }
    }

    fn consume_literal(&mut self, lit: &[u8], val: JsonVal) -> Result<JsonVal, String> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(String::from("invalid JSON literal"))
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonVal, String> {
        self.pos += 1;
        let mut entries = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Ok(JsonVal::Obj(entries));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return Err(String::from("expected ':' in JSON object"));
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            entries.push((key, val));
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(&b',') => self.pos += 1,
                Some(&b'}') => {
                    self.pos += 1;
                    return Ok(JsonVal::Obj(entries));
                }
                _ => return Err(String::from("expected ',' or '}' in JSON object")),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonVal, String> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(JsonVal::Arr(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(&b',') => self.pos += 1,
                Some(&b']') => {
                    self.pos += 1;
                    return Ok(JsonVal::Arr(items));
                }
                _ => return Err(String::from("expected ',' or ']' in JSON array")),
            }
        }
    }

    fn parse_number(&mut self) -> Result<JsonVal, String> {
        let start = self.pos;
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| String::from("invalid UTF-8 in JSON number"))?;
        let n = slice
            .parse::<f64>()
            .map_err(|_| String::from("invalid JSON number"))?;
        if !n.is_finite() {
            return Err(String::from("non-finite JSON number"));
        }
        Ok(JsonVal::Num(n))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.bytes.get(self.pos) != Some(&b'"') {
            return Err(String::from("expected '\"' in JSON string"));
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(&b) = self.bytes.get(self.pos) {
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let &esc = self
                        .bytes
                        .get(self.pos)
                        .ok_or_else(|| String::from("unterminated JSON escape"))?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let cp = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&cp) {
                                if self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u") {
                                    self.pos += 2;
                                    let low = self.parse_hex4()?;
                                    if (0xDC00..=0xDFFF).contains(&low) {
                                        let combined = 0x10000
                                            + ((u32::from(cp) - 0xD800) << 10)
                                            + (u32::from(low) - 0xDC00);
                                        if let Some(ch) = char::from_u32(combined) {
                                            out.push(ch);
                                        }
                                    }
                                }
                            } else if let Some(ch) = char::from_u32(u32::from(cp)) {
                                out.push(ch);
                            }
                        }
                        _ => return Err(String::from("unknown JSON escape sequence")),
                    }
                }
                c if c < 0x80 => out.push(c as char),
                _ => {
                    let start = self.pos - 1;
                    let remaining = self.bytes.len() - start;
                    let width = utf8_char_width(b).min(remaining);
                    let end = start + width;
                    let s = std::str::from_utf8(&self.bytes[start..end])
                        .map_err(|_| String::from("invalid UTF-8 in JSON string"))?;
                    out.push_str(s);
                    self.pos = end;
                }
            }
        }
        Err(String::from("unterminated JSON string"))
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| String::from("truncated \\uXXXX escape"))?;
        self.pos += 4;
        let text =
            std::str::from_utf8(slice).map_err(|_| String::from("invalid \\uXXXX escape"))?;
        u16::from_str_radix(text, 16).map_err(|_| String::from("invalid hex in \\uXXXX escape"))
    }
}

const fn utf8_char_width(first: u8) -> usize {
    if first & 0b1110_0000 == 0b1100_0000 {
        2
    } else if first & 0b1111_0000 == 0b1110_0000 {
        3
    } else if first & 0b1111_1000 == 0b1111_0000 {
        4
    } else {
        1
    }
}

/// Replaces placeholders in `template` in a single linear pass so substituted values
/// containing another placeholder token (e.g. `__PROP__`, `__VALUE__`) are never re-scanned.
fn replace_placeholders_single_pass(template: &str, replacements: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len().saturating_add(64));
    let mut rest = template;
    while !rest.is_empty() {
        let mut next_match: Option<(usize, &str, &str)> = None;
        for &(needle, value) in replacements {
            if needle.is_empty() {
                continue;
            }
            if let Some(pos) = rest.find(needle) {
                if next_match.is_none_or(|(best_pos, _, _)| pos < best_pos) {
                    next_match = Some((pos, needle, value));
                }
            }
        }
        match next_match {
            Some((pos, needle, value)) => {
                out.push_str(&rest[..pos]);
                out.push_str(value);
                rest = &rest[pos + needle.len()..];
            }
            None => {
                out.push_str(rest);
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod placeholder_security_tests {
    use super::*;

    #[test]
    fn single_pass_prevents_chained_placeholder_injection() {
        let poison_selector = "__PROP__\" + alert(1) + \"__VALUE__";
        let js = DevToolsState::build_set_style_js(poison_selector, "color__VALUE__", "red");
        let expected_sel = json_quote_str(poison_selector);
        let expected_prop = json_quote_str("color__VALUE__");
        let expected_val = json_quote_str("red");
        assert!(
            js.contains(&expected_sel),
            "selector literal must remain intact and quoted once"
        );
        assert!(
            js.contains(&expected_prop),
            "property literal must remain intact and quoted once"
        );
        assert!(js.contains(&expected_val), "value literal must appear once");
        assert!(
            !js.contains("__MODE__") && !js.contains("__SELECTOR__") && !js.contains("\"\"color"),
            "no unexpanded template tokens or broken quote boundaries allowed"
        );
    }
}
