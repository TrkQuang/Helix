//! Native Helix Purple context menus, `<select>` dropdowns, origin-pinned `alert/confirm/prompt`
//! dialogs, `<input type="color">` swatch picker, and HTML `title` tooltips.
//!
//! Strictly `#![forbid(unsafe_code)]`, decoupled from `servo` types so pure-Rust UI tests run in
//! milliseconds without the `servo-engine` feature.

use super::design::{
    Canvas, BODY_TEXT, MENU_TEXT, RADIUS_MD, RADIUS_SM, REGULAR, SEMIBOLD, SPACE_8, TOOLTIP_TEXT,
};
use super::UiRect;

const MENU_WIDTH: f32 = 248.0;
const ITEM_HEIGHT: f32 = 30.0;
const SEP_HEIGHT: f32 = 9.0;
const PAD_V: f32 = 6.0;
const EDGE_MARGIN: f32 = 6.0;
const SELECT_MAX_VISIBLE: usize = 12;

/// Maximum displayed character count for an origin inside [`SimpleDialogState`].
pub const MAX_DIALOG_ORIGIN_CHARS: usize = 80;

const fn is_spoofing_bidi_or_zw(ch: char) -> bool {
    matches!(
        ch,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'
    )
}

/// Returns `true` only for safe web URLs (`http://` / `https://` with host and no control/bidi chars).
///
/// Rejects `javascript:`, `vbscript:`, `file:`, `ms-msdt:`, `data:text/html`, `data:image/svg+xml`,
/// `search-ms:`, CLI-flag smuggling (`--...`), and control/bidi spoofing characters.
pub fn is_safe_context_menu_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| c.is_control() || is_spoofing_bidi_or_zw(c))
    {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https") && parsed.has_host()
}

/// Sanitizes an origin label for [`SimpleDialogState`] against RTL/bidi spoofing, control chars,
/// and deceptive prefix truncation of overly long hostnames (preserves scheme + tail/eTLD+1).
pub fn sanitize_dialog_origin(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() && !is_spoofing_bidi_or_zw(c))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return String::from("this page");
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= MAX_DIALOG_ORIGIN_CHARS {
        return trimmed.to_owned();
    }
    let scheme_prefix = if trimmed.starts_with("https://") {
        "https://"
    } else if trimmed.starts_with("http://") {
        "http://"
    } else {
        ""
    };
    let prefix_len = scheme_prefix.len();
    let keep_tail = MAX_DIALOG_ORIGIN_CHARS.saturating_sub(prefix_len + 1);
    let tail_start = chars.len().saturating_sub(keep_tail);
    let mut out = String::with_capacity(MAX_DIALOG_ORIGIN_CHARS * 4);
    out.push_str(scheme_prefix);
    out.push('…');
    for ch in &chars[tail_start..] {
        out.push(*ch);
    }
    out
}

/// Sanitizes dialog message or prompt default text against bidi overrides and control characters.
pub fn sanitize_dialog_text(raw: &str, max_chars: usize, allow_newline: bool) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars));
    let mut count = 0_usize;
    let mut prev_cr = false;
    for ch in raw.chars() {
        if count >= max_chars {
            break;
        }
        if is_spoofing_bidi_or_zw(ch) {
            continue;
        }
        if ch == '\r' {
            if allow_newline {
                out.push('\n');
                count += 1;
            }
            prev_cr = true;
            continue;
        }
        if ch == '\n' {
            if prev_cr {
                prev_cr = false;
                continue;
            }
            if allow_newline {
                out.push('\n');
                count += 1;
            }
            continue;
        }
        prev_cr = false;
        if ch.is_control() {
            continue;
        }
        out.push(ch);
        count += 1;
    }
    out
}

/// Describes which UI surface opened a context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextMenuKind {
    /// Web page content menu (items depend on hit-tested element flags).
    Web {
        /// Whether the right-clicked target is inside an `<a>` link.
        is_link: bool,
        /// Target link URL if `is_link` is true.
        link_url: Option<String>,
        /// Whether the right-clicked target is an `<img>`.
        is_image: bool,
        /// Target image URL if `is_image` is true.
        image_url: Option<String>,
        /// Whether text is currently selected.
        has_selection: bool,
        /// Truncated selection preview text for "Search ..." item.
        selection_preview: Option<String>,
        /// Whether the target is an editable text input/textarea/contenteditable.
        is_editable: bool,
        /// Whether the active tab can navigate backward.
        can_go_back: bool,
        /// Whether the active tab can navigate forward.
        can_go_forward: bool,
    },
    /// Right-click menu on the browser Address Bar.
    AddressBar {
        /// Whether the address bar contains non-empty text.
        has_text: bool,
        /// Whether the Windows clipboard currently contains non-empty text.
        has_clipboard: bool,
    },
    /// Right-click menu on a tab in the tab strip.
    Tab {
        /// Registry index of the right-clicked tab.
        tab_index: usize,
        /// Whether the tab is currently pinned.
        pinned: bool,
        /// Whether the tab is currently muted.
        muted: bool,
        /// Whether there are other tabs that can be closed.
        has_other_tabs: bool,
        /// Whether there are tabs to the right of this tab.
        has_right_tabs: bool,
        /// Whether the closed-tab stack has at least one entry.
        can_reopen_closed: bool,
        /// Whether this tab currently belongs to a tab group.
        in_group: bool,
    },
}

/// Logical action emitted when a context menu item is activated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextMenuCmd {
    // Web page actions
    /// Navigate back.
    Back,
    /// Navigate forward.
    Forward,
    /// Reload active page.
    Reload,
    /// Save page (`Ctrl+S`).
    SavePage,
    /// View page source (`Ctrl+U`).
    ViewSource,
    /// Open DevTools (`F12`) and inspect the clicked element.
    InspectElement,
    // Link actions
    /// Open link URL in a new background tab.
    OpenLinkNewTab(String),
    /// Open link URL in a new private tab/window.
    OpenLinkPrivate(String),
    /// Copy link URL to system clipboard.
    CopyLink(String),
    // Image actions
    /// Open image URL in a new tab.
    OpenImageNewTab(String),
    /// Copy image URL to system clipboard.
    CopyImageAddress(String),
    /// Save image to disk via `downloads.rs`.
    SaveImageAs(String),
    // Editing / selection actions
    /// Cut selection (web or address bar).
    Cut,
    /// Copy selection (web or address bar).
    Copy,
    /// Paste from Windows clipboard (web or address bar).
    Paste,
    /// Paste from Windows clipboard into address bar and navigate immediately.
    PasteAndGo,
    /// Select all text.
    SelectAll,
    /// Search selected text using the default search engine.
    SearchSelection(String),
    // Tab actions
    /// Reload target tab by index.
    TabReload(usize),
    /// Duplicate target tab.
    TabDuplicate(usize),
    /// Toggle pin state of target tab.
    TabTogglePin(usize),
    /// Toggle mute state of target tab.
    TabToggleMute(usize),
    /// Create/assign tab group for target tab.
    TabToggleGroup(usize),
    /// Close target tab.
    TabClose(usize),
    /// Close all tabs except target tab.
    TabCloseOthers(usize),
    /// Close all tabs to the right of target tab.
    TabCloseRight(usize),
    /// Reopen most recently closed tab.
    TabReopenClosed,
}

/// Single rendered row in a context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextMenuItem {
    /// Display label.
    pub label: String,
    /// Optional keyboard shortcut hint rendered right-aligned.
    pub shortcut: String,
    /// Action emitted when chosen.
    pub cmd: ContextMenuCmd,
    /// Whether the item can be clicked/selected.
    pub enabled: bool,
    /// Draws a horizontal divider line above this item.
    pub separator_before: bool,
}

/// Stateful Helix Purple context menu popup.
#[derive(Clone, Debug, Default)]
pub struct ContextMenuState {
    /// Whether the menu is currently open.
    pub open: bool,
    /// Anchor position in logical CSS pixels.
    pub anchor: (f32, f32),
    /// Ordered menu rows.
    pub items: Vec<ContextMenuItem>,
    /// Currently hovered or keyboard-highlighted item index.
    pub selected: Option<usize>,
    /// Source descriptor (kept for Servo callback correlation).
    pub kind: Option<ContextMenuKind>,
    /// Optional active search engine display name (e.g., "Brave Search").
    pub search_engine_name: String,
}

impl ContextMenuState {
    /// Opens a context menu anchored at `(x, y)` in logical CSS pixels.
    pub fn open_menu(&mut self, kind: ContextMenuKind, x: f32, y: f32, search_engine_name: &str) {
        let items = build_menu_items(&kind, search_engine_name);
        self.selected = items.iter().position(|it| it.enabled);
        self.items = items;
        self.kind = Some(kind);
        self.anchor = (x, y);
        search_engine_name.clone_into(&mut self.search_engine_name);
        self.open = !self.items.is_empty();
    }

    /// Closes the menu and clears selection state.
    pub fn close(&mut self) {
        self.open = false;
        self.items.clear();
        self.selected = None;
        self.kind = None;
    }

    /// Computes the viewport-clamped bounding rectangle of the menu.
    pub fn bounds(&self, win_w: f32, win_h: f32) -> UiRect {
        let mut h = PAD_V * 2.0;
        for item in &self.items {
            if item.separator_before {
                h += SEP_HEIGHT;
            }
            h += ITEM_HEIGHT;
        }
        let w = MENU_WIDTH.min((win_w - EDGE_MARGIN * 2.0).max(120.0));
        let max_h = (win_h - EDGE_MARGIN * 2.0).max(ITEM_HEIGHT);
        let h = h.min(max_h);
        let x = self
            .anchor
            .0
            .clamp(EDGE_MARGIN, (win_w - w - EDGE_MARGIN).max(EDGE_MARGIN));
        let y = self
            .anchor
            .1
            .clamp(EDGE_MARGIN, (win_h - h - EDGE_MARGIN).max(EDGE_MARGIN));
        UiRect::new(x, y, w, h)
    }

    fn item_rects(&self, win_w: f32, win_h: f32) -> Vec<(usize, UiRect, Option<f32>)> {
        let b = self.bounds(win_w, win_h);
        let mut y = b.y + PAD_V;
        let mut out = Vec::with_capacity(self.items.len());
        for (idx, item) in self.items.iter().enumerate() {
            let sep_y = if item.separator_before {
                let sy = y + SEP_HEIGHT * 0.5;
                y += SEP_HEIGHT;
                Some(sy)
            } else {
                None
            };
            out.push((
                idx,
                UiRect::new(b.x + 5.0, y, (b.w - 10.0).max(0.0), ITEM_HEIGHT),
                sep_y,
            ));
            y += ITEM_HEIGHT;
        }
        out
    }

    /// Moves selection up (`delta = -1`) or down (`delta = 1`), skipping disabled rows.
    pub fn move_selection(&mut self, delta: isize) {
        if !self.open || self.items.is_empty() {
            return;
        }
        let len = self.items.len() as isize;
        let mut cur = self
            .selected
            .map_or(if delta >= 0 { -1 } else { 0 }, |i| i as isize);
        for _ in 0..len {
            cur = (cur + delta).rem_euclid(len);
            if self.items[cur as usize].enabled {
                self.selected = Some(cur as usize);
                return;
            }
        }
    }

    /// Activates the currently highlighted row (for `Enter` key).
    pub fn activate_selected(&mut self) -> Option<ContextMenuCmd> {
        if !self.open {
            return None;
        }
        let idx = self.selected?;
        let item = self.items.get(idx)?;
        if !item.enabled {
            return None;
        }
        let cmd = item.cmd.clone();
        self.close();
        Some(cmd)
    }

    /// Updates hovered selection on pointer move; returns `true` if highlight changed.
    pub fn on_pointer_move(&mut self, win_w: f32, win_h: f32, px: f32, py: f32) -> bool {
        if !self.open {
            return false;
        }
        let next = self
            .item_rects(win_w, win_h)
            .into_iter()
            .find(|(_, r, _)| r.contains(px, py))
            .and_then(|(idx, _, _)| self.items[idx].enabled.then_some(idx));
        let changed = next != self.selected;
        self.selected = next;
        changed
    }

    /// Handles a left-click at `(px, py)`.
    /// Returns `Some(cmd)` if an enabled item was clicked, or `None` (closing if outside).
    pub fn on_click(
        &mut self,
        win_w: f32,
        win_h: f32,
        px: f32,
        py: f32,
    ) -> (bool, Option<ContextMenuCmd>) {
        if !self.open {
            return (false, None);
        }
        let b = self.bounds(win_w, win_h);
        if !b.contains(px, py) {
            self.close();
            return (false, None);
        }
        for (idx, r, _) in self.item_rects(win_w, win_h) {
            if r.contains(px, py) {
                if self.items[idx].enabled {
                    let cmd = self.items[idx].cmd.clone();
                    self.close();
                    return (true, Some(cmd));
                }
                return (true, None);
            }
        }
        (true, None)
    }

    /// Paints the context menu onto `canvas` using Helix Purple tokens.
    pub(crate) fn paint(&self, c: &mut Canvas<'_>, win_w: f32, win_h: f32) {
        if !self.open || self.items.is_empty() {
            return;
        }
        let p = c.p;
        let b = self.bounds(win_w, win_h);
        // Subtle drop border + elevated card
        c.round(b, RADIUS_MD, p.border);
        c.round(
            UiRect::new(b.x + 1.0, b.y + 1.0, b.w - 2.0, b.h - 2.0),
            RADIUS_MD - 1.0,
            p.elevated,
        );
        for (idx, r, sep_y) in self.item_rects(win_w, win_h) {
            if let Some(sy) = sep_y {
                c.rect(UiRect::new(b.x + 10.0, sy, b.w - 20.0, 1.0), p.border);
            }
            let item = &self.items[idx];
            if self.selected == Some(idx) && item.enabled {
                c.round(r, RADIUS_SM, p.selected);
            }
            let color = if item.enabled { p.text } else { p.muted };
            let shortcut_w = if item.shortcut.is_empty() { 0.0 } else { 78.0 };
            c.text(
                &item.label,
                UiRect::new(r.x + 10.0, r.y, (r.w - 20.0 - shortcut_w).max(0.0), r.h),
                MENU_TEXT,
                REGULAR,
                color,
            );
            if !item.shortcut.is_empty() {
                let sw = c.measure(&item.shortcut, TOOLTIP_TEXT, REGULAR);
                c.text(
                    &item.shortcut,
                    UiRect::new((r.x + r.w - sw - 10.0).max(r.x + 10.0), r.y, sw + 4.0, r.h),
                    TOOLTIP_TEXT,
                    REGULAR,
                    p.secondary,
                );
            }
        }
    }
}

fn push_item(
    items: &mut Vec<ContextMenuItem>,
    label: impl Into<String>,
    shortcut: &str,
    cmd: ContextMenuCmd,
    enabled: bool,
    separator_before: bool,
) {
    items.push(ContextMenuItem {
        label: label.into(),
        shortcut: shortcut.to_owned(),
        cmd,
        enabled,
        separator_before,
    });
}

fn build_menu_items(kind: &ContextMenuKind, search_engine_name: &str) -> Vec<ContextMenuItem> {
    let mut items = Vec::with_capacity(14);
    match kind {
        ContextMenuKind::Web {
            is_link,
            link_url,
            is_image,
            image_url,
            has_selection,
            selection_preview,
            is_editable,
            can_go_back,
            can_go_forward,
        } => {
            if *is_link {
                if let Some(url) = link_url.clone().filter(|u| is_safe_context_menu_url(u)) {
                    push_item(
                        &mut items,
                        "Open link in new tab",
                        "",
                        ContextMenuCmd::OpenLinkNewTab(url.clone()),
                        true,
                        false,
                    );
                    push_item(
                        &mut items,
                        "Open link in private tab",
                        "",
                        ContextMenuCmd::OpenLinkPrivate(url.clone()),
                        true,
                        false,
                    );
                    push_item(
                        &mut items,
                        "Copy link address",
                        "",
                        ContextMenuCmd::CopyLink(url),
                        true,
                        false,
                    );
                }
            }
            if *is_image {
                if let Some(url) = image_url.clone().filter(|u| is_safe_context_menu_url(u)) {
                    let sep = !items.is_empty();
                    push_item(
                        &mut items,
                        "Open image in new tab",
                        "",
                        ContextMenuCmd::OpenImageNewTab(url.clone()),
                        true,
                        sep,
                    );
                    push_item(
                        &mut items,
                        "Copy image address",
                        "",
                        ContextMenuCmd::CopyImageAddress(url.clone()),
                        true,
                        false,
                    );
                    push_item(
                        &mut items,
                        "Save image as...",
                        "",
                        ContextMenuCmd::SaveImageAs(url),
                        true,
                        false,
                    );
                }
            }
            if *has_selection || *is_editable {
                let sep = !items.is_empty();
                push_item(
                    &mut items,
                    "Cut",
                    "Ctrl+X",
                    ContextMenuCmd::Cut,
                    *is_editable,
                    sep,
                );
                push_item(
                    &mut items,
                    "Copy",
                    "Ctrl+C",
                    ContextMenuCmd::Copy,
                    *has_selection || *is_editable,
                    false,
                );
                push_item(
                    &mut items,
                    "Paste",
                    "Ctrl+V",
                    ContextMenuCmd::Paste,
                    *is_editable,
                    false,
                );
                push_item(
                    &mut items,
                    "Select all",
                    "Ctrl+A",
                    ContextMenuCmd::SelectAll,
                    true,
                    false,
                );
                if let Some(preview) = selection_preview.as_deref() {
                    if !preview.trim().is_empty() {
                        let short: String = preview.trim().chars().take(22).collect();
                        let label = format!("Search {search_engine_name} for \"{short}\"");
                        push_item(
                            &mut items,
                            label,
                            "",
                            ContextMenuCmd::SearchSelection(preview.to_owned()),
                            true,
                            false,
                        );
                    }
                }
            }
            let sep = !items.is_empty();
            push_item(
                &mut items,
                "Back",
                "Alt+Left",
                ContextMenuCmd::Back,
                *can_go_back,
                sep,
            );
            push_item(
                &mut items,
                "Forward",
                "Alt+Right",
                ContextMenuCmd::Forward,
                *can_go_forward,
                false,
            );
            push_item(
                &mut items,
                "Reload",
                "Ctrl+R",
                ContextMenuCmd::Reload,
                true,
                false,
            );
            push_item(
                &mut items,
                "Save as...",
                "Ctrl+S",
                ContextMenuCmd::SavePage,
                true,
                true,
            );
            push_item(
                &mut items,
                "View page source",
                "Ctrl+U",
                ContextMenuCmd::ViewSource,
                true,
                false,
            );
            push_item(
                &mut items,
                "Inspect element",
                "F12",
                ContextMenuCmd::InspectElement,
                true,
                true,
            );
        }
        ContextMenuKind::AddressBar {
            has_text,
            has_clipboard,
        } => {
            push_item(
                &mut items,
                "Cut",
                "Ctrl+X",
                ContextMenuCmd::Cut,
                *has_text,
                false,
            );
            push_item(
                &mut items,
                "Copy",
                "Ctrl+C",
                ContextMenuCmd::Copy,
                *has_text,
                false,
            );
            push_item(
                &mut items,
                "Paste",
                "Ctrl+V",
                ContextMenuCmd::Paste,
                *has_clipboard,
                false,
            );
            push_item(
                &mut items,
                "Paste and go",
                "",
                ContextMenuCmd::PasteAndGo,
                *has_clipboard,
                false,
            );
            push_item(
                &mut items,
                "Select all",
                "Ctrl+A",
                ContextMenuCmd::SelectAll,
                *has_text,
                true,
            );
        }
        ContextMenuKind::Tab {
            tab_index,
            pinned,
            muted,
            has_other_tabs,
            has_right_tabs,
            can_reopen_closed,
            in_group,
        } => {
            let idx = *tab_index;
            push_item(
                &mut items,
                "Reload tab",
                "Ctrl+R",
                ContextMenuCmd::TabReload(idx),
                true,
                false,
            );
            push_item(
                &mut items,
                "Duplicate tab",
                "",
                ContextMenuCmd::TabDuplicate(idx),
                true,
                false,
            );
            push_item(
                &mut items,
                if *pinned { "Unpin tab" } else { "Pin tab" },
                "",
                ContextMenuCmd::TabTogglePin(idx),
                true,
                false,
            );
            push_item(
                &mut items,
                if *muted { "Unmute tab" } else { "Mute tab" },
                "",
                ContextMenuCmd::TabToggleMute(idx),
                true,
                false,
            );
            push_item(
                &mut items,
                if *in_group {
                    "Remove from group"
                } else {
                    "Add to new group"
                },
                "",
                ContextMenuCmd::TabToggleGroup(idx),
                true,
                true,
            );
            push_item(
                &mut items,
                "Close tab",
                "Ctrl+W",
                ContextMenuCmd::TabClose(idx),
                true,
                true,
            );
            push_item(
                &mut items,
                "Close other tabs",
                "",
                ContextMenuCmd::TabCloseOthers(idx),
                *has_other_tabs,
                false,
            );
            push_item(
                &mut items,
                "Close tabs to the right",
                "",
                ContextMenuCmd::TabCloseRight(idx),
                *has_right_tabs,
                false,
            );
            push_item(
                &mut items,
                "Reopen closed tab",
                "Ctrl+Shift+T",
                ContextMenuCmd::TabReopenClosed,
                *can_reopen_closed,
                true,
            );
        }
    }
    items
}

/// Entry inside a native `<select>` dropdown popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectRow {
    /// Original option ID from Servo (`None` for `<optgroup>` headers).
    pub option_id: Option<usize>,
    /// Label text.
    pub label: String,
    /// True if disabled or an `<optgroup>` header.
    pub is_disabled: bool,
    /// True if indented inside an `<optgroup>`.
    pub indented: bool,
    /// True if currently selected.
    pub selected: bool,
}

/// Native dropdown popup state for HTML `<select>`.
#[derive(Clone, Debug, Default)]
pub struct SelectDropdownState {
    /// Whether the dropdown is currently open.
    pub open: bool,
    /// Anchor rect in logical CSS pixels (below/above the `<select>` element).
    pub anchor: UiRect,
    /// Flattened rows (headers + options).
    pub rows: Vec<SelectRow>,
    /// Highlighted row index.
    pub highlighted: Option<usize>,
    /// Vertical scroll offset in rows.
    pub scroll: usize,
}

impl SelectDropdownState {
    /// Opens a `<select>` dropdown anchored at `anchor` in logical window coordinates.
    pub fn open_select(&mut self, anchor: UiRect, rows: Vec<SelectRow>) {
        self.highlighted = rows
            .iter()
            .position(|r| r.selected && !r.is_disabled)
            .or_else(|| rows.iter().position(|r| !r.is_disabled));
        self.scroll = self
            .highlighted
            .map_or(0, |i| i.saturating_sub(SELECT_MAX_VISIBLE / 2));
        self.rows = rows;
        self.anchor = anchor;
        self.open = !self.rows.is_empty();
    }

    /// Closes the dropdown.
    pub fn close(&mut self) {
        self.open = false;
        self.rows.clear();
        self.highlighted = None;
        self.scroll = 0;
    }

    /// Computes viewport-clamped dropdown bounds.
    pub fn bounds(&self, win_w: f32, win_h: f32) -> UiRect {
        let visible = self.rows.len().clamp(1, SELECT_MAX_VISIBLE);
        let h = visible as f32 * ITEM_HEIGHT + PAD_V * 2.0;
        let w = self
            .anchor
            .w
            .clamp(160.0, (win_w - EDGE_MARGIN * 2.0).max(160.0));
        let x = self
            .anchor
            .x
            .clamp(EDGE_MARGIN, (win_w - w - EDGE_MARGIN).max(EDGE_MARGIN));
        let below = self.anchor.y + self.anchor.h;
        let y = if below + h + EDGE_MARGIN <= win_h {
            below
        } else {
            (self.anchor.y - h).max(EDGE_MARGIN)
        };
        UiRect::new(x, y, w, h)
    }

    /// Handles click inside/outside dropdown; returns `(consumed, selected_option_id)`.
    pub fn on_click(&mut self, win_w: f32, win_h: f32, px: f32, py: f32) -> (bool, Option<usize>) {
        if !self.open {
            return (false, None);
        }
        let b = self.bounds(win_w, win_h);
        if !b.contains(px, py) {
            self.close();
            return (true, None);
        }
        let local_y = py - b.y - PAD_V;
        if local_y >= 0.0 {
            let row_idx = self.scroll + (local_y / ITEM_HEIGHT) as usize;
            if let Some(row) = self.rows.get(row_idx) {
                if let Some(opt_id) = row.option_id {
                    if !row.is_disabled {
                        self.close();
                        return (true, Some(opt_id));
                    }
                }
            }
        }
        (true, None)
    }

    /// Moves selection up/down.
    pub fn move_selection(&mut self, delta: isize) {
        if !self.open || self.rows.is_empty() {
            return;
        }
        let len = self.rows.len() as isize;
        let mut cur = self.highlighted.map_or(0, |i| i as isize);
        for _ in 0..len {
            cur = (cur + delta).rem_euclid(len);
            let u = cur as usize;
            if !self.rows[u].is_disabled && self.rows[u].option_id.is_some() {
                self.highlighted = Some(u);
                if u < self.scroll {
                    self.scroll = u;
                } else if u >= self.scroll + SELECT_MAX_VISIBLE {
                    self.scroll = u + 1 - SELECT_MAX_VISIBLE;
                }
                return;
            }
        }
    }

    /// Paints the `<select>` dropdown card.
    pub(crate) fn paint(&self, c: &mut Canvas<'_>, win_w: f32, win_h: f32) {
        if !self.open {
            return;
        }
        let p = c.p;
        let b = self.bounds(win_w, win_h);
        c.round(b, RADIUS_MD, p.border);
        c.round(
            UiRect::new(b.x + 1.0, b.y + 1.0, b.w - 2.0, b.h - 2.0),
            RADIUS_MD - 1.0,
            p.elevated,
        );
        for (slot, row_idx) in (self.scroll..self.rows.len())
            .take(SELECT_MAX_VISIBLE)
            .enumerate()
        {
            let row = &self.rows[row_idx];
            let r = UiRect::new(
                b.x + 5.0,
                b.y + PAD_V + slot as f32 * ITEM_HEIGHT,
                (b.w - 10.0).max(0.0),
                ITEM_HEIGHT,
            );
            if self.highlighted == Some(row_idx) && !row.is_disabled {
                c.round(r, RADIUS_SM, p.selected);
            }
            let indent = if row.indented { 16.0 } else { 8.0 };
            let (weight, color) = if row.option_id.is_none() {
                (SEMIBOLD, p.secondary)
            } else if row.is_disabled {
                (REGULAR, p.muted)
            } else {
                (REGULAR, p.text)
            };
            let prefix = if row.selected { "✓ " } else { "" };
            let label = if prefix.is_empty() {
                row.label.clone()
            } else {
                format!("{prefix}{}", row.label)
            };
            c.text(
                &label,
                UiRect::new(r.x + indent, r.y, (r.w - indent - 8.0).max(0.0), r.h),
                MENU_TEXT,
                weight,
                color,
            );
        }
    }
}

/// Kind of origin-pinned `SimpleDialog` (`alert`/`confirm`/`prompt`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SimpleDialogKind {
    /// `window.alert(message)`
    Alert,
    /// `window.confirm(message)`
    Confirm,
    /// `window.prompt(message, default)`
    Prompt,
}

/// Safe modal dialog for JS `alert()`, `confirm()`, and `prompt()`.
/// Always displays the requesting page's **origin** prominently to prevent UI spoofing.
#[derive(Clone, Debug, Default)]
pub struct SimpleDialogState {
    /// Whether a dialog is active.
    pub open: bool,
    /// Dialog variant.
    pub kind: Option<SimpleDialogKind>,
    /// Origin string (e.g., `https://example.com`).
    pub origin: String,
    /// Bounded message text.
    pub message: String,
    /// Editable value for `prompt()`.
    pub input: String,
}

impl SimpleDialogState {
    /// Opens an origin-pinned simple dialog with bidi/control/truncation anti-spoofing sanitization.
    pub fn show(
        &mut self,
        kind: SimpleDialogKind,
        origin: &str,
        message: &str,
        default_input: &str,
    ) {
        self.open = true;
        self.kind = Some(kind);
        self.origin = sanitize_dialog_origin(origin);
        self.message = sanitize_dialog_text(message, 600, true);
        self.input = sanitize_dialog_text(default_input, 500, false);
    }

    /// Closes the dialog.
    pub fn close(&mut self) {
        self.open = false;
        self.kind = None;
        self.origin.clear();
        self.message.clear();
        self.input.clear();
    }

    /// Computes dialog card, OK button, and Cancel button rectangles.
    pub fn rects(&self, win_w: f32, win_h: f32) -> (UiRect, UiRect, Option<UiRect>) {
        let w = 420.0_f32.min((win_w - 32.0).max(240.0));
        let h = if self.kind == Some(SimpleDialogKind::Prompt) {
            210.0
        } else {
            168.0
        };
        let card = UiRect::new((win_w - w) * 0.5, (win_h - h) * 0.35, w, h);
        let ok = UiRect::new(card.x + card.w - 96.0, card.y + card.h - 44.0, 80.0, 30.0);
        let cancel = if self.kind == Some(SimpleDialogKind::Alert) {
            None
        } else {
            Some(UiRect::new(ok.x - 90.0, ok.y, 80.0, 30.0))
        };
        (card, ok, cancel)
    }

    /// Handles click; returns `Some(true)` for OK, `Some(false)` for Cancel.
    pub fn on_click(&mut self, win_w: f32, win_h: f32, px: f32, py: f32) -> Option<bool> {
        if !self.open {
            return None;
        }
        let (_card, ok, cancel) = self.rects(win_w, win_h);
        if ok.contains(px, py) {
            return Some(true);
        }
        if cancel.is_some_and(|r| r.contains(px, py)) {
            return Some(false);
        }
        None
    }

    /// Paints the origin-pinned dialog card.
    pub(crate) fn paint(&self, c: &mut Canvas<'_>, win_w: f32, win_h: f32) {
        if !self.open {
            return;
        }
        let p = c.p;
        let (card, ok, cancel) = self.rects(win_w, win_h);
        // Dim scrim over web page behind dialog
        c.rect(
            UiRect::new(0.0, 0.0, win_w, win_h),
            helix_core::Color::rgba(0, 0, 0, 140),
        );
        c.round(card, RADIUS_MD, p.accent);
        c.round(
            UiRect::new(card.x + 1.5, card.y + 1.5, card.w - 3.0, card.h - 3.0),
            RADIUS_MD - 1.0,
            p.elevated,
        );
        let origin_label = format!(
            "{} says:",
            if self.origin.is_empty() {
                "This page"
            } else {
                &self.origin
            }
        );
        c.text(
            &origin_label,
            UiRect::new(card.x + 18.0, card.y + 14.0, card.w - 36.0, 26.0),
            BODY_TEXT,
            SEMIBOLD,
            p.accent,
        );
        c.text(
            &self.message,
            UiRect::new(card.x + 18.0, card.y + 46.0, card.w - 36.0, 56.0),
            MENU_TEXT,
            REGULAR,
            p.text,
        );
        if self.kind == Some(SimpleDialogKind::Prompt) {
            let input_r = UiRect::new(card.x + 18.0, card.y + 114.0, card.w - 36.0, 32.0);
            c.round(input_r, RADIUS_SM, p.border);
            c.round(
                UiRect::new(
                    input_r.x + 1.0,
                    input_r.y + 1.0,
                    input_r.w - 2.0,
                    input_r.h - 2.0,
                ),
                RADIUS_SM,
                p.surface,
            );
            c.text(
                &self.input,
                UiRect::new(input_r.x + 8.0, input_r.y, input_r.w - 16.0, input_r.h),
                MENU_TEXT,
                REGULAR,
                p.text,
            );
        }
        if let Some(cancel_r) = cancel {
            c.round(cancel_r, RADIUS_SM, p.surface);
            c.center("Cancel", cancel_r, MENU_TEXT, REGULAR, p.text);
        }
        c.round(ok, RADIUS_SM, p.accent);
        c.center(
            "OK",
            ok,
            MENU_TEXT,
            SEMIBOLD,
            helix_core::Color::rgb(255, 255, 255),
        );
    }
}

/// Curated 24-color palette for HTML `<input type="color">`.
pub const COLOR_SWATCHES: &[(u8, u8, u8)] = &[
    (0x00, 0x00, 0x00),
    (0x44, 0x44, 0x44),
    (0x88, 0x88, 0x88),
    (0xCC, 0xCC, 0xCC),
    (0xFF, 0xFF, 0xFF),
    (0x7C, 0x3A, 0xED),
    (0xEF, 0x44, 0x44),
    (0xF9, 0x73, 0x16),
    (0xF5, 0x9E, 0x0B),
    (0xEA, 0xB3, 0x08),
    (0x84, 0xCC, 0x16),
    (0x22, 0xC5, 0x5E),
    (0x10, 0xB9, 0x81),
    (0x06, 0xB6, 0xD4),
    (0x3B, 0x82, 0xF6),
    (0x63, 0x66, 0xF1),
    (0xA8, 0x55, 0xF7),
    (0xEC, 0x48, 0x99),
    (0x99, 0x1B, 0x1B),
    (0x9A, 0x34, 0x12),
    (0x16, 0x65, 0x34),
    (0x1E, 0x40, 0xAF),
    (0x5B, 0x21, 0xB6),
    (0x9D, 0x17, 0x4D),
];

/// Native swatch picker state for HTML `<input type="color">`.
#[derive(Clone, Debug, Default)]
pub struct ColorPickerState {
    /// Whether the picker is open.
    pub open: bool,
    /// Anchor rectangle in logical pixels.
    pub anchor: UiRect,
    /// Currently selected RGB color.
    pub current: (u8, u8, u8),
}

impl ColorPickerState {
    /// Opens the swatch picker.
    pub fn open_picker(&mut self, anchor: UiRect, rgb: (u8, u8, u8)) {
        self.open = true;
        self.anchor = anchor;
        self.current = rgb;
    }

    /// Closes the picker.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Viewport-clamped card rectangle.
    pub fn bounds(&self, win_w: f32, win_h: f32) -> UiRect {
        let w = 212.0;
        let h = 150.0;
        let x = self
            .anchor
            .x
            .clamp(EDGE_MARGIN, (win_w - w - EDGE_MARGIN).max(EDGE_MARGIN));
        let y = (self.anchor.y + self.anchor.h + 4.0)
            .clamp(EDGE_MARGIN, (win_h - h - EDGE_MARGIN).max(EDGE_MARGIN));
        UiRect::new(x, y, w, h)
    }

    /// Handles click; returns `Some(Some(rgb))` to submit, `Some(None)` to cancel.
    pub fn on_click(
        &mut self,
        win_w: f32,
        win_h: f32,
        px: f32,
        py: f32,
    ) -> Option<Option<(u8, u8, u8)>> {
        if !self.open {
            return None;
        }
        let b = self.bounds(win_w, win_h);
        if !b.contains(px, py) {
            self.close();
            return Some(None);
        }
        for (i, &rgb) in COLOR_SWATCHES.iter().enumerate() {
            let col = (i % 6) as f32;
            let row = (i / 6) as f32;
            let sr = UiRect::new(b.x + 12.0 + col * 32.0, b.y + 12.0 + row * 28.0, 26.0, 22.0);
            if sr.contains(px, py) {
                self.current = rgb;
                self.close();
                return Some(Some(rgb));
            }
        }
        None
    }

    /// Paints the swatch picker card.
    pub(crate) fn paint(&self, c: &mut Canvas<'_>, win_w: f32, win_h: f32) {
        if !self.open {
            return;
        }
        let p = c.p;
        let b = self.bounds(win_w, win_h);
        c.round(b, RADIUS_MD, p.border);
        c.round(
            UiRect::new(b.x + 1.0, b.y + 1.0, b.w - 2.0, b.h - 2.0),
            RADIUS_MD - 1.0,
            p.elevated,
        );
        for (i, &(r, g, bl)) in COLOR_SWATCHES.iter().enumerate() {
            let col = (i % 6) as f32;
            let row = (i / 6) as f32;
            let sr = UiRect::new(b.x + 12.0 + col * 32.0, b.y + 12.0 + row * 28.0, 26.0, 22.0);
            if (r, g, bl) == self.current {
                c.round(
                    UiRect::new(sr.x - 1.5, sr.y - 1.5, sr.w + 3.0, sr.h + 3.0),
                    RADIUS_SM,
                    p.accent,
                );
            }
            c.round(sr, RADIUS_SM, helix_core::Color::rgb(r, g, bl));
        }
        let hex = format!(
            "#{:02X}{:02X}{:02X}",
            self.current.0, self.current.1, self.current.2
        );
        c.text(
            &hex,
            UiRect::new(b.x + 12.0, b.y + b.h - 26.0, b.w - 24.0, 20.0),
            TOOLTIP_TEXT,
            REGULAR,
            p.secondary,
        );
    }
}

/// Floating web tooltip state for HTML `title="..."` attributes.
#[derive(Clone, Debug, Default)]
pub struct WebTooltipState {
    /// Active tooltip text (`None` when hidden).
    pub text: Option<String>,
    /// Anchor position in logical CSS pixels.
    pub anchor: (f32, f32),
}

impl WebTooltipState {
    /// Paints the tooltip pill if visible.
    pub(crate) fn paint(&self, c: &mut Canvas<'_>, win_w: f32, win_h: f32) {
        let Some(ref text) = self.text else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let p = c.p;
        let tw = (c.measure(text, TOOLTIP_TEXT, REGULAR) + SPACE_8 * 2.0).clamp(40.0, 360.0);
        let th = 24.0;
        let x =
            (self.anchor.0 + 12.0).clamp(EDGE_MARGIN, (win_w - tw - EDGE_MARGIN).max(EDGE_MARGIN));
        let y =
            (self.anchor.1 + 18.0).clamp(EDGE_MARGIN, (win_h - th - EDGE_MARGIN).max(EDGE_MARGIN));
        let r = UiRect::new(x, y, tw, th);
        c.round(r, RADIUS_SM, p.border);
        c.round(
            UiRect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0),
            RADIUS_SM,
            p.elevated,
        );
        c.text(
            text,
            UiRect::new(r.x + SPACE_8, r.y, r.w - SPACE_8 * 2.0, r.h),
            TOOLTIP_TEXT,
            REGULAR,
            p.text,
        );
    }
}
