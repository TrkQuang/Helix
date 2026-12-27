//! Toolbar and omnibox. All coordinates are in logical pixels.
//! Suggestions are computed from the open profile only, never sent over the wire.

use super::design::{measure, Canvas, Icon, BODY_TEXT, MENU_TEXT, REGULAR, SEMIBOLD};
use super::*;
use crate::{SearchEngine, UserProfileStore};
use std::ops::Range;
use std::time::{Duration, Instant};
use url::{Position, Url};

const ADDRESS_LIMIT: usize = 8_192;
const SUGGEST_DELAY: Duration = Duration::from_millis(85);
const ROW_HEIGHT: f32 = 40.0;
const MAX_RESULTS: usize = 6;
const GUTTER: f32 = 6.0;
const TOOL_SIZE: f32 = super::design::CONTROL_SIZE;
const FIELD_RADIUS: f32 = 10.0;

#[derive(Clone, Debug)]
struct Suggestion {
    caption: &'static str,
    value: String,
    kind: Kind,
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Typed,
    Search,
    History,
    Bookmark,
}

/// Selection endpoints are UTF-8 boundaries in the canonical address_text.
#[derive(Clone, Debug, Default)]
pub(crate) struct Editor {
    caret: usize,
    anchor: usize,
    pending: Option<Instant>,
    selected: usize,
    rows: Vec<Suggestion>,
}

pub(super) fn layout(state: &BrowserChromeState, w: f32, lay: &mut ChromeLayout) {
    let y = TAB_BAR_HEIGHT + (NAV_BAR_HEIGHT - TOOL_SIZE) * 0.5;
    let gap = if w < 520.0 { 0.0 } else { 3.0 };
    let step = TOOL_SIZE + gap;
    let button = |x| UiRect::new(x, y, TOOL_SIZE, TOOL_SIZE);
    lay.back = button(8.0);
    lay.forward = button(8.0 + step);
    lay.reload = button(8.0 + step * 2.0);
    lay.menu_button = button(w - TOOL_SIZE - 8.0);
    let shield_w = match state.shields_panel.site_blocked_count {
        0 => 34.0,
        1..=9 => 46.0,
        10..=99 | 1000..=9999 => 52.0,
        _ => 60.0,
    };
    let shield_x = lay.menu_button.x - shield_w - GUTTER;
    lay.shield_button = UiRect::new(shield_x, y, shield_w, TOOL_SIZE);
    let addr_x = lay.reload.x + TOOL_SIZE + GUTTER;
    let end = shield_x - GUTTER;
    lay.address_bar = UiRect::new(addr_x, y - 1.0, (end - addr_x).max(0.0), TOOL_SIZE + 2.0);
    lay.bookmark = button(end - TOOL_SIZE - 2.0);
    // In cramped windows keep the address field editable. Zoom stays in the menu.
    if state.zoom_pct != 100 && lay.address_bar.w >= 220.0 {
        lay.zoom_badge = UiRect::new(lay.bookmark.x - 52.0, y + 3.0, 50.0, TOOL_SIZE - 6.0);
    }
}

fn inset(r: UiRect, by: f32) -> UiRect {
    UiRect::new(r.x + by, r.y + by, r.w - 2.0 * by, r.h - 2.0 * by)
}

fn text_rect(lay: &ChromeLayout) -> UiRect {
    let r = lay.address_bar;
    let start = r.x + 36.0;
    let end = if lay.zoom_badge.w > 0.0 {
        lay.zoom_badge.x
    } else {
        lay.bookmark.x
    };
    UiRect::new(start, r.y, (end - start - GUTTER).max(0.0), r.h)
}

pub(super) fn paint(c: &mut Canvas<'_>, state: &BrowserChromeState, lay: &ChromeLayout) {
    let p = c.p;
    let w = lay.menu_button.x + lay.menu_button.w + 8.0;
    c.rect(UiRect::new(0.0, TAB_BAR_HEIGHT, w, NAV_BAR_HEIGHT), p.bar);
    c.rect(
        UiRect::new(0.0, DEFAULT_CHROME_HEIGHT - 1.0, w, 1.0),
        p.border,
    );

    let r = lay.address_bar;
    let field = if state.address_focused {
        c.round(r, FIELD_RADIUS, p.accent);
        inset(r, 2.0)
    } else if state.hovered == Some(ChromeHitTarget::AddressBar) {
        c.round(r, FIELD_RADIUS, p.border);
        inset(r, 1.0)
    } else {
        r
    };
    c.round(field, FIELD_RADIUS - (field.x - r.x), p.field);
    let text = text_rect(lay);
    let icon_box = UiRect::new(r.x + 3.0, r.y, 32.0, r.h);
    let is_editing = state.address_focused && !state.address_selected_all;
    let (icon, color) =
        if !state.address_focused && (state.navigation_error || state.active_tab_crashed) {
            (Icon::Alert, p.error)
        } else if is_editing || state.is_new_tab {
            (
                Icon::Search,
                if state.address_focused {
                    p.accent
                } else {
                    p.secondary
                },
            )
        } else if state.is_https {
            // The scheme is known, but certificate details are not exposed to chrome.
            // Avoid implying a verified identity, especially during provisional loads.
            (Icon::Globe, p.secondary)
        } else {
            (Icon::Info, p.secondary)
        };
    c.icon(icon, icon_box, color);
    if state.address_text.is_empty() {
        c.text(
            "Search or enter address",
            text,
            BODY_TEXT,
            REGULAR,
            p.secondary,
        );
    }
    if state.address_focused {
        paint_editor(c, state, text);
    } else if !state.address_text.is_empty() {
        paint_url(c, &state.address_text, text);
    }

    use ChromeHitTarget as Hit;
    for (hit, rect, glyph, enabled) in [
        (Hit::Back, lay.back, Icon::Back, state.can_go_back),
        (
            Hit::Forward,
            lay.forward,
            Icon::Forward,
            state.can_go_forward,
        ),
        (
            Hit::ReloadOrStop,
            lay.reload,
            if state.is_loading {
                Icon::Stop
            } else {
                Icon::Reload
            },
            !state.is_new_tab,
        ),
        (
            Hit::BookmarkToggle,
            lay.bookmark,
            if state.is_bookmarked {
                Icon::StarFilled
            } else {
                Icon::Bookmark
            },
            !state.is_new_tab,
        ),
        (Hit::MenuButton, lay.menu_button, Icon::Menu, true),
    ] {
        if enabled {
            let down = state.pressed == Some(hit)
                || (hit == Hit::MenuButton
                    && state.overlay == ActiveOverlay::MainMenu
                    && !matches!(state.panel.page, Page::Context(_) | Page::Bookmark));
            if down || state.hovered == Some(hit) {
                c.round(
                    inset(rect, 1.0),
                    7.0,
                    if down { p.selected } else { p.hover },
                );
            }
        }
        let ink = if !enabled {
            p.muted
        } else if hit == Hit::BookmarkToggle && state.is_bookmarked {
            p.accent
        } else {
            p.text
        };
        c.icon(glyph, rect, ink);
    }
    if lay.zoom_badge.w > 0.0 {
        let hover = state.hovered == Some(Hit::ZoomBadge);
        c.round(
            lay.zoom_badge,
            6.0,
            if hover { p.hover } else { p.selected },
        );
        c.center(
            &format!("{}%", state.zoom_pct),
            lay.zoom_badge,
            12.0,
            SEMIBOLD,
            p.accent,
        );
    }
    if state.is_loading {
        // Indeterminate load state, never a fabricated completion percentage.
        c.rect(
            UiRect::new(
                r.x + FIELD_RADIUS,
                r.y + r.h - 2.0,
                r.w - 2.0 * FIELD_RADIUS,
                2.0,
            ),
            p.accent,
        );
    }
}

fn paint_url(c: &mut Canvas<'_>, raw: &str, mut r: UiRect) {
    let p = c.p;
    let Some(url) = Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
    else {
        c.text(raw, r, BODY_TEXT, REGULAR, p.text);
        return;
    };
    // Display the parser's ASCII host. Userinfo can never be highlighted as the site.
    let scheme = &url[..Position::BeforeUsername];
    let host = &url[Position::BeforeHost..Position::AfterPort];
    let path = &url[Position::AfterPort..];
    let scheme_w = c.measure(scheme, BODY_TEXT, REGULAR);
    let host_w = c.measure(host, BODY_TEXT, SEMIBOLD);
    if scheme_w + host_w <= r.w {
        c.text(scheme, r, BODY_TEXT, REGULAR, p.secondary);
        r.x += scheme_w;
        r.w -= scheme_w;
    }
    if host_w > r.w {
        // Preserve the registrable end of a long host, not a potentially misleading prefix.
        let first = suffix_start(
            host,
            (r.w - c.measure("…", BODY_TEXT, SEMIBOLD)).max(0.0),
            SEMIBOLD,
        );
        c.text(
            &format!("…{}", &host[first..]),
            r,
            BODY_TEXT,
            SEMIBOLD,
            p.text,
        );
        return;
    }
    c.text(host, r, BODY_TEXT, SEMIBOLD, p.text);
    r.x += host_w;
    r.w -= host_w;
    if r.w > BODY_TEXT {
        c.text(path, r, BODY_TEXT, REGULAR, p.secondary);
    }
}

// Limit layout cost for a pathological data URL. The omnibox keeps the full value for copy.
fn suffix_start(s: &str, width: f32, weight: u16) -> usize {
    let mut occupied = 0.0;
    for (i, ch) in s.char_indices().rev() {
        occupied += measure(ch.encode_utf8(&mut [0; 4]), BODY_TEXT, weight);
        if occupied > width {
            return i + ch.len_utf8();
        }
    }
    0
}

fn address_window(state: &BrowserChromeState, width: f32) -> usize {
    if state.address_selected_all {
        return 0;
    }
    let s = &state.address_text[..state.address_text.floor_char_boundary(state.editor.caret)];
    suffix_start(s, (width - 3.0).max(0.0), REGULAR)
}

fn paint_editor(c: &mut Canvas<'_>, state: &BrowserChromeState, area: UiRect) {
    let p = c.p;
    if let Some(ref preedit) = state.address_preedit {
        if !preedit.is_empty() {
            let sel = state.selection();
            let disp = crate::ime::apply_preedit_display(
                &state.address_text,
                (sel.start, sel.end),
                preedit,
                state.address_preedit_cursor,
            );
            let s = disp.text;
            let x = |i: usize| {
                let n = i.min(s.len());
                if n > ADDRESS_LIMIT {
                    area.x + area.w
                } else {
                    area.x + measure(&s[..n], BODY_TEXT, REGULAR).min(area.w)
                }
            };
            if let Some((ul_s, ul_e)) = disp.underline_range {
                let ul_left = x(ul_s);
                let ul_right = x(ul_e);
                c.rect(
                    UiRect::new(
                        ul_left,
                        area.y + area.h - 7.0,
                        (ul_right - ul_left).max(1.0),
                        1.5,
                    ),
                    p.accent,
                );
            }
            let caret = (x(disp.caret_utf8) - 0.5).max(area.x);
            c.rect(
                UiRect::new(caret, area.y + 7.0, 1.0, area.h - 14.0),
                p.accent,
            );
            c.text(&s, area, BODY_TEXT, REGULAR, p.text);
            return;
        }
    }
    let offset = address_window(state, area.w);
    let s = &state.address_text[offset..];
    let selection = state.selection();
    let x = |i: usize| {
        let n = i.saturating_sub(offset).min(s.len());
        // Selection of an exceptionally long URL still paints just the visible region.
        if n > ADDRESS_LIMIT {
            area.x + area.w
        } else {
            area.x + measure(&s[..n], BODY_TEXT, REGULAR).min(area.w)
        }
    };
    if selection.is_empty() {
        let caret = (x(selection.start) - 0.5).max(area.x);
        c.rect(
            UiRect::new(caret, area.y + 7.0, 1.0, area.h - 14.0),
            p.accent,
        );
    } else {
        let left = x(selection.start);
        let right = x(selection.end);
        c.round(
            UiRect::new(left, area.y + 6.0, right - left, area.h - 12.0),
            2.0,
            p.selected,
        );
    }
    c.text(s, area, BODY_TEXT, REGULAR, p.text);
}

fn point_to_index(s: &str, x: f32) -> usize {
    let mut cursor = 0.0;
    for (i, ch) in s.char_indices() {
        let advance = measure(ch.encode_utf8(&mut [0; 4]), BODY_TEXT, REGULAR);
        if x < cursor + advance * 0.5 {
            return i;
        }
        cursor += advance;
    }
    s.len()
}

fn valid_input(s: &str) -> bool {
    !s.chars()
        .any(|c| c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
}

#[cfg(windows)]
fn clipboard_read() -> Option<String> {
    clipboard_win::get_clipboard_string().ok()
}

#[cfg(not(windows))]
fn clipboard_read() -> Option<String> {
    None
}

#[cfg(windows)]
fn clipboard_write(text: &str) -> bool {
    clipboard_win::set_clipboard_string(text).is_ok()
}

#[cfg(not(windows))]
fn clipboard_write(_: &str) -> bool {
    false
}

impl BrowserChromeState {
    fn selection(&self) -> Range<usize> {
        if self.address_selected_all {
            0..self.address_text.len()
        } else {
            let a = self.address_text.floor_char_boundary(self.editor.anchor);
            let b = self.address_text.floor_char_boundary(self.editor.caret);
            a.min(b)..a.max(b)
        }
    }

    fn place_caret(&mut self, position: usize, extend: bool) {
        self.address_selected_all = false;
        self.editor.caret = position;
        if !extend {
            self.editor.anchor = position;
        }
    }

    fn address_index(&self, win_w: f32, x: f32) -> usize {
        let r = text_rect(&self.layout(win_w));
        let start = address_window(self, r.w);
        start + point_to_index(&self.address_text[start..], (x - r.x).clamp(0.0, r.w))
    }

    /// The first click selects the entire address. Subsequent clicks place the caret.
    pub(crate) fn click_address(&mut self, win_w: f32, x: f32) -> Option<ChromeAction> {
        let index = if self.address_focused {
            self.address_index(win_w, x)
        } else {
            let r = text_rect(&self.layout(win_w));
            point_to_index(&self.address_text, x - r.x)
        };
        if !self.address_focused {
            self.focus_address_bar();
            self.editor.anchor = index;
        } else {
            self.place_caret(index, false);
        }
        Some(ChromeAction::RedrawOnly)
    }

    /// Extends the current selection without changing the active suggestion.
    pub(crate) fn drag_address(&mut self, win_w: f32, x: f32) {
        if self.address_focused {
            self.place_caret(self.address_index(win_w, x), true);
        }
    }

    fn replace_selection(&mut self, insert: &str) {
        let selected = self.selection();
        if !valid_input(insert)
            || (!insert.is_empty()
                && insert.len()
                    > ADDRESS_LIMIT.saturating_sub(self.address_text.len() - selected.len()))
        {
            return;
        }
        let next = selected.start + insert.len();
        self.address_text.replace_range(selected, insert);
        self.place_caret(next, false);
        self.dismiss_suggestions();
        if !self.address_text.trim().is_empty() {
            self.editor.pending = Some(Instant::now() + SUGGEST_DELAY);
        }
    }

    fn move_cursor(&mut self, key: &KeyCode, mods: Modifiers) {
        let selected = self.selection();
        let end = self.address_text.len();
        let to_left = matches!(key, KeyCode::Home | KeyCode::ArrowLeft);
        if self.address_selected_all {
            self.editor.anchor = if to_left { end } else { 0 };
            self.editor.caret = if to_left { 0 } else { end };
        }
        let current = self.address_text.floor_char_boundary(self.editor.caret);
        let next = match key {
            KeyCode::Home => 0,
            KeyCode::End => end,
            _ if !mods.shift && !selected.is_empty() => {
                if to_left {
                    selected.start
                } else {
                    selected.end
                }
            }
            KeyCode::ArrowLeft => {
                let left = &self.address_text[..current];
                if mods.ctrl {
                    left.trim_end_matches(|c: char| !c.is_alphanumeric())
                        .trim_end_matches(char::is_alphanumeric)
                        .len()
                } else {
                    left.char_indices().next_back().map_or(0, |(i, _)| i)
                }
            }
            _ => {
                let right = &self.address_text[current..];
                if mods.ctrl {
                    end - right
                        .trim_start_matches(char::is_alphanumeric)
                        .trim_start_matches(|c: char| !c.is_alphanumeric())
                        .len()
                } else {
                    current + right.chars().next().map_or(0, char::len_utf8)
                }
            }
        };
        self.place_caret(next, mods.shift);
    }

    /// Handles editing and local completion. Navigation always goes through the shell gate.
    pub fn handle_address_key(
        &mut self,
        key: &KeyCode,
        text: Option<&str>,
        mods: Modifiers,
    ) -> Option<ChromeAction> {
        if !self.address_focused {
            return None;
        }
        if let KeyCode::Character(ch) = key {
            if mods.ctrl && !mods.alt {
                match ch.to_ascii_lowercase().as_str() {
                    "a" => self.address_selected_all = true,
                    "c" | "x" => {
                        let range = self.selection();
                        if !range.is_empty()
                            && clipboard_write(&self.address_text[range])
                            && ch.eq_ignore_ascii_case("x")
                        {
                            self.replace_selection("");
                        }
                    }
                    "v" => {
                        if let Some(value) = clipboard_read().filter(|s| !s.is_empty()) {
                            self.replace_selection(&value);
                        }
                    }
                    _ => return None,
                }
                return Some(ChromeAction::RedrawOnly);
            }
        }
        match key {
            KeyCode::Enter => {
                self.address_selected_all = false;
                if self.overlay == ActiveOverlay::Suggestions {
                    return self.choose_suggestion(self.editor.selected);
                }
                self.dismiss_suggestions();
                return Some(ChromeAction::NavigateInput(self.address_text.clone()));
            }
            KeyCode::Escape => {
                self.dismiss_suggestions();
                self.address_focused = false;
                self.address_selected_all = false;
                self.set_url(&self.active_url.clone(), true);
            }
            KeyCode::ArrowDown | KeyCode::ArrowUp => {
                let count = self.editor.rows.len();
                if count > 0 {
                    let step = if *key == KeyCode::ArrowUp {
                        count - 1
                    } else {
                        1
                    };
                    self.editor.selected = (self.editor.selected + step) % count;
                } else {
                    self.editor.pending = Some(Instant::now());
                }
            }
            KeyCode::ArrowRight if self.editor.selected > 0 && !mods.shift && !mods.ctrl => {
                if let Some(row) = self.editor.rows.get(self.editor.selected) {
                    self.address_text.clone_from(&row.value);
                    self.place_caret(self.address_text.len(), false);
                    self.dismiss_suggestions();
                }
            }
            KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::Home | KeyCode::End => {
                self.editor.selected = 0;
                self.move_cursor(key, mods);
            }
            KeyCode::Backspace | KeyCode::Delete => {
                if self.selection().is_empty() {
                    let direction = if *key == KeyCode::Backspace {
                        KeyCode::ArrowLeft
                    } else {
                        KeyCode::ArrowRight
                    };
                    self.move_cursor(
                        &direction,
                        Modifiers {
                            shift: true,
                            ..mods
                        },
                    );
                }
                self.replace_selection("");
            }
            KeyCode::Space if !mods.ctrl && !mods.alt => self.replace_selection(" "),
            _ if (!mods.ctrl && !mods.alt || mods.ctrl && mods.alt) && !mods.logo => {
                self.replace_selection(text.filter(|s| !s.is_empty())?);
            }
            _ => return None,
        }
        Some(ChromeAction::RedrawOnly)
    }

    /// Also cancels pending work when switching tabs, changing overlays or blurring.
    pub(crate) fn dismiss_suggestions(&mut self) {
        self.editor.pending = None;
        self.editor.rows.clear();
        self.editor.selected = 0;
        if self.overlay == ActiveOverlay::Suggestions {
            self.overlay = ActiveOverlay::None;
        }
    }

    /// Coalesce edits until the user pauses. Never reads disk or issues network requests.
    pub(crate) fn update_suggestions(&mut self, profile: &UserProfileStore, win_h: f32) -> bool {
        let open = self.overlay == ActiveOverlay::Suggestions;
        if !self.address_focused || (!open && self.overlay != ActiveOverlay::None) {
            self.dismiss_suggestions();
            return open;
        }
        let capacity = row_capacity(self.height, win_h);
        if capacity == 0 {
            self.dismiss_suggestions();
            return open;
        }
        if self
            .editor
            .pending
            .is_none_or(|deadline| Instant::now() < deadline)
        {
            if open && self.editor.rows.len() > capacity {
                self.editor.rows.truncate(capacity);
                self.editor.selected = self.editor.selected.min(capacity - 1);
                return true;
            }
            return false;
        }
        self.dismiss_suggestions();
        let typed = self.address_text.trim();
        if typed.len() > ADDRESS_LIMIT || !valid_input(typed) {
            return open;
        }
        let rows = &mut self.editor.rows;
        if !typed.is_empty() {
            let engine = profile.settings.search_engine;
            let target = engine.search_url(typed);
            let (kind, caption) = if target.starts_with(engine.url_prefix()) && target != typed {
                (
                    Kind::Search,
                    match engine {
                        SearchEngine::Bing => "Bing",
                        SearchEngine::DuckDuckGo => "DuckDuckGo",
                        SearchEngine::Google => "Google",
                        SearchEngine::Brave => "Brave Search",
                        SearchEngine::Startpage => "Startpage",
                    },
                )
            } else if is_web_url(&target) {
                (Kind::Typed, "Go to")
            } else {
                // Do not suggest disallowed schemes, credentials, local files or invalid URLs.
                return open;
            };
            rows.push(Suggestion {
                kind,
                value: typed.to_owned(),
                caption,
            });
        }

        let needle = typed.to_ascii_lowercase();
        let bookmarks = profile
            .bookmarks
            .list()
            .iter()
            .rev()
            .map(|b| (b.url.as_str(), b.title.as_str(), Kind::Bookmark, "Bookmark"));
        let history = profile
            .history
            .list()
            .iter()
            .rev()
            .filter(|_| !profile.private_mode)
            .map(|h| (h.url.as_str(), h.title.as_str(), Kind::History, "History"));
        for (url, title, kind, caption) in bookmarks.chain(history) {
            if rows.len() >= capacity {
                break;
            }
            if url.len() > ADDRESS_LIMIT || rows.iter().any(|s| s.value == url) {
                continue;
            }
            let title = &title[..title.floor_char_boundary(512)];
            if (needle.is_empty()
                || url.to_ascii_lowercase().contains(&needle)
                || title.to_ascii_lowercase().contains(&needle))
                && is_web_url(url)
            {
                rows.push(Suggestion {
                    caption,
                    value: url.to_owned(),
                    kind,
                });
            }
        }
        if !rows.is_empty() {
            self.overlay = ActiveOverlay::Suggestions;
            return true;
        }
        open
    }

    pub(crate) fn choose_suggestion(&mut self, index: usize) -> Option<ChromeAction> {
        let Some(row) = self.editor.rows.get(index) else {
            return Some(ChromeAction::RedrawOnly);
        };
        let action = match row.kind {
            Kind::Typed | Kind::Search => ChromeAction::NavigateInput(row.value.clone()),
            Kind::History | Kind::Bookmark => ChromeAction::NavigateUrl(row.value.clone()),
        };
        self.dismiss_suggestions();
        self.address_selected_all = false;
        Some(action)
    }

    pub(crate) fn suggestion_rect(&self, win_w: f32, win_h: f32) -> UiRect {
        if self.overlay != ActiveOverlay::Suggestions {
            return UiRect::default();
        }
        let count = self.editor.rows.len().min(row_capacity(self.height, win_h));
        if count == 0 {
            return UiRect::default();
        }
        let field = self.layout(win_w).address_bar;
        let width = field.w.max(340.0).min((win_w - 16.0).max(0.0));
        UiRect::new(
            field.x.min(win_w - width - 8.0).max(0.0),
            self.height + 2.0,
            width,
            count as f32 * ROW_HEIGHT + GUTTER * 2.0,
        )
    }

    pub(crate) fn suggestion_hit(
        &self,
        win_w: f32,
        win_h: f32,
        x: f32,
        y: f32,
    ) -> Option<ChromeHitTarget> {
        let r = self.suggestion_rect(win_w, win_h);
        if !r.contains(x, y) {
            return None;
        }
        let index = if y < r.y + GUTTER || y >= r.y + r.h - GUTTER {
            usize::MAX
        } else {
            ((y - r.y - GUTTER) / ROW_HEIGHT) as usize
        };
        Some(ChromeHitTarget::Suggestion(index))
    }
}

fn row_capacity(top: f32, win_h: f32) -> usize {
    (((win_h - top - 2.0 - GUTTER * 3.0) / ROW_HEIGHT) as usize).min(MAX_RESULTS)
}

fn is_web_url(raw: &str) -> bool {
    valid_input(raw)
        && Url::parse(raw).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
        })
}

pub(super) fn paint_suggestions(
    c: &mut Canvas<'_>,
    state: &BrowserChromeState,
    win_w: f32,
    win_h: f32,
) {
    let panel = state.suggestion_rect(win_w, win_h);
    if panel.w == 0.0 {
        return;
    }
    let p = c.p;
    // Opaque exterior for the rectangular GPU blit; curved inner selection surfaces.
    c.rect(panel, p.border);
    c.rect(inset(panel, 1.0), p.elevated);
    let inner = inset(panel, GUTTER);
    for (i, row) in state
        .editor
        .rows
        .iter()
        .take(row_capacity(state.height, win_h))
        .enumerate()
    {
        let r = UiRect::new(
            inner.x,
            inner.y + ROW_HEIGHT * i as f32,
            inner.w,
            ROW_HEIGHT,
        );
        let hover = state.hovered == Some(ChromeHitTarget::Suggestion(i));
        let selected = i == state.editor.selected;
        if selected || hover {
            c.round(
                inset(r, 1.0),
                7.0,
                if selected { p.selected } else { p.hover },
            );
        }
        let icon = match row.kind {
            Kind::Typed => Icon::Globe,
            Kind::Search => Icon::Search,
            Kind::History => Icon::History,
            Kind::Bookmark => Icon::Bookmark,
        };
        let ink = if selected { p.accent } else { p.secondary };
        c.icon(icon, UiRect::new(r.x + 1.0, r.y, 36.0, r.h), ink);
        let caption_w = c.measure(row.caption, MENU_TEXT, REGULAR);
        let caption_x = r.x + r.w - caption_w - 14.0;
        c.text(
            row.caption,
            UiRect::new(caption_x, r.y, caption_w + 3.0, r.h),
            MENU_TEXT,
            REGULAR,
            ink,
        );
        let label = UiRect::new(r.x + 39.0, r.y, (caption_x - r.x - 55.0).max(0.0), r.h);
        c.text(&row.value, label, BODY_TEXT, REGULAR, p.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(input: &str) -> BrowserChromeState {
        let mut state = BrowserChromeState::default();
        state.focus_address_bar();
        state.handle_address_key(&KeyCode::Other, Some(input), Modifiers::default());
        state
    }

    fn suggestions(state: &mut BrowserChromeState, profile: &UserProfileStore) {
        state.editor.pending = Some(Instant::now());
        state.update_suggestions(profile, 720.0);
    }

    #[test]
    fn editing_moves_by_utf8_boundaries_and_replaces_the_selection() {
        let mut state = typed("Hà Nội");
        let press = |s: &mut BrowserChromeState, key, shift| {
            s.handle_address_key(
                &key,
                None,
                Modifiers {
                    shift,
                    ..Modifiers::default()
                },
            );
        };
        press(&mut state, KeyCode::ArrowLeft, false);
        press(&mut state, KeyCode::ArrowLeft, true);
        assert_eq!(&state.address_text[state.selection()], "ộ");
        state.handle_address_key(&KeyCode::Other, Some("ổ"), Modifiers::default());
        assert_eq!(state.address_text, "Hà Nổi");
        press(&mut state, KeyCode::Backspace, false);
        assert_eq!(state.address_text, "Hà Ni");
        press(&mut state, KeyCode::Home, false);
        press(&mut state, KeyCode::Delete, false);
        assert_eq!(state.address_text, "à Ni");
        state.focus_address_bar();
        state.handle_address_key(&KeyCode::Other, Some("a\nb"), Modifiers::default());
        assert_eq!(state.address_text, "à Ni");
        state.handle_address_key(&KeyCode::Other, Some("ok"), Modifiers::default());
        assert_eq!(state.address_text, "ok");
    }

    #[test]
    fn real_local_results_are_debounced_deduplicated_and_navigable() {
        let mut profile = UserProfileStore::open(std::path::PathBuf::new(), true);
        profile.private_mode = false; // Memory only, no saves.
        profile.settings.search_engine = SearchEngine::Google;
        profile.bookmarks.add("https://example.org/", "Rust manual");
        profile
            .history
            .record_visit("https://example.org/", "Rust manual", false);
        profile
            .history
            .record_visit("https://rust-lang.org/", "Rust", false);
        profile
            .history
            .record_visit("javascript:rust", "Rust", false);
        profile
            .history
            .record_visit("https://rust@hidden.test/", "Rust", false);
        let mut state = typed("rust");
        assert!(state.editor.pending.is_some());
        assert_eq!(state.overlay, ActiveOverlay::None);
        suggestions(&mut state, &profile);
        assert_eq!(state.overlay, ActiveOverlay::Suggestions);
        assert_eq!(state.editor.rows.len(), 3);
        assert_eq!(state.editor.rows[0].caption, "Google");
        assert_eq!(state.editor.rows[1].caption, "Bookmark");
        assert_eq!(state.editor.rows[2].caption, "History");
        state.handle_address_key(&KeyCode::ArrowUp, None, Modifiers::default());
        let go = state.handle_address_key(&KeyCode::Enter, None, Modifiers::default());
        assert_eq!(
            go,
            Some(ChromeAction::NavigateUrl(
                "https://rust-lang.org/".to_owned()
            ))
        );
        assert_eq!(state.overlay, ActiveOverlay::None);
        profile.private_mode = true;
        suggestions(&mut state, &profile);
        assert_eq!(state.editor.rows.len(), 2);
        state.handle_address_key(&KeyCode::ArrowDown, None, Modifiers::default());
        state.handle_address_key(&KeyCode::ArrowRight, None, Modifiers::default());
        assert_eq!(state.address_text, "https://example.org/");
        assert_eq!(state.overlay, ActiveOverlay::None);
    }

    #[test]
    fn no_completion_for_dangerous_schemes_or_cancelled_edits() {
        let profile = UserProfileStore::open(std::path::PathBuf::new(), true);
        let mut state = typed("javascript:alert(1)");
        suggestions(&mut state, &profile);
        assert!(state.editor.rows.is_empty());
        let mut state = typed("search");
        state.handle_address_key(&KeyCode::Escape, None, Modifiers::default());
        assert!(!state.address_focused);
        assert!(!state.update_suggestions(&profile, 600.0));
        assert_eq!(state.overlay, ActiveOverlay::None);
    }

    #[test]
    fn toolbar_and_popup_are_bounded_across_window_sizes() {
        let profile = UserProfileStore::open(std::path::PathBuf::new(), true);
        let mut state = typed("example.org");
        state.zoom_pct = 175;
        state.shields_panel.site_blocked_count = 125;
        suggestions(&mut state, &profile);
        for w in [360.0, 480.0, 900.0, 1440.0] {
            let l = state.layout(w);
            let field = l.address_bar;
            assert!(text_rect(&l).w >= 60.0);
            assert!(l.reload.x + l.reload.w < field.x);
            assert!(field.x + field.w < l.shield_button.x);
            assert!(l.shield_button.x + l.shield_button.w < l.menu_button.x);
            assert!(l.menu_button.x + l.menu_button.w < w);
            let popup = state.suggestion_rect(w, 320.0);
            assert!(popup.x >= 0.0 && popup.x + popup.w <= w && popup.y + popup.h <= 320.0);
            assert_eq!(
                state.suggestion_hit(w, 320.0, popup.x + 20.0, popup.y + 15.0),
                Some(ChromeHitTarget::Suggestion(0))
            );
        }
    }
}
