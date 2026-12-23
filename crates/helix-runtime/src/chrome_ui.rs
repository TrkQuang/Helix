//! Isolated Browser Chrome UI (toolbar, navigation buttons, address bar, loading bar, error page).
//!
//! Strictly independent of website `Document`/`DOM` so hostile CSS or overflow cannot tamper with it.

use helix_core::{Color, Point, Rect};
use helix_css::BorderStyleValue;
use helix_paint::{
    BorderRadii, BorderSide, BorderSpec, ClipRegion, DisplayItem, PaintCommand, TextPaintRun,
};

use crate::input::{KeyCode, Modifiers};

/// Default logical CSS height of the isolated Browser Chrome toolbar.
pub const DEFAULT_CHROME_HEIGHT: f32 = 44.0;

/// Interactive Browser Chrome regions hit-tested before Web Content.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ChromeHitTarget {
    /// Navigate back button.
    Back,
    /// Navigate forward button.
    Forward,
    /// Reload or stop loading button.
    ReloadOrStop,
    /// Editable URL address bar.
    AddressBar,
    /// Submit navigation button.
    Go,
    /// Non-interactive toolbar background.
    Background,
}

/// High-level action requested by Browser Chrome input handling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChromeAction {
    /// Navigate to user-entered URL string.
    Navigate(String),
    /// Go back one history entry.
    Back,
    /// Go forward one history entry.
    Forward,
    /// Reload active page.
    Reload,
    /// Cancel active load.
    Stop,
    /// Only Chrome visual state changed (focus, hover, caret, text).
    RedrawOnly,
}

/// Layout geometry of Chrome controls inside `[0, 0, window_w, chrome_height]`.
#[derive(Copy, Clone, Debug)]
struct ChromeLayout {
    back: Rect,
    forward: Rect,
    reload: Rect,
    address_bar: Rect,
    go: Rect,
}

impl ChromeLayout {
    fn compute(window_w: f32, chrome_h: f32) -> Self {
        let w = window_w.max(200.0);
        let btn_h = (chrome_h - 14.0).max(20.0);
        let btn_y = ((chrome_h - btn_h) * 0.5).floor();
        let btn_w = 30.0_f32;
        let gap = 6.0_f32;
        let x_back = 8.0;
        let x_fwd = x_back + btn_w + gap;
        let x_rel = x_fwd + btn_w + gap;
        let x_addr = x_rel + btn_w + 10.0;
        let go_w = 48.0_f32;
        let x_go = (w - 8.0 - go_w).max(x_addr + 40.0);
        let addr_w = (x_go - gap - x_addr).max(32.0);
        Self {
            back: Rect::new(x_back, btn_y, btn_w, btn_h),
            forward: Rect::new(x_fwd, btn_y, btn_w, btn_h),
            reload: Rect::new(x_rel, btn_y, btn_w, btn_h),
            address_bar: Rect::new(x_addr, btn_y, addr_w, btn_h),
            go: Rect::new(x_go, btn_y, go_w, btn_h),
        }
    }
}

/// Independent Browser Chrome UI state (never exposed to website DOM).
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug)]
pub struct BrowserChromeState {
    /// Toolbar height in logical CSS pixels.
    pub height: f32,
    /// Current editable text inside the address bar.
    pub address_text: String,
    /// Caret position in Unicode scalar indices (not raw bytes).
    pub caret_chars: usize,
    /// True when the address bar currently holds keyboard focus.
    pub address_focused: bool,
    /// Current hover region inside the toolbar.
    pub hovered: Option<ChromeHitTarget>,
    /// True when `Back` is enabled.
    pub can_go_back: bool,
    /// True when `Forward` is enabled.
    pub can_go_forward: bool,
    /// True while a navigation is actively loading.
    pub is_loading: bool,
    /// Current browser window title.
    pub window_title: String,
}

impl Default for BrowserChromeState {
    fn default() -> Self {
        Self::new(DEFAULT_CHROME_HEIGHT)
    }
}

impl BrowserChromeState {
    /// Creates clean Browser Chrome state.
    pub fn new(height: f32) -> Self {
        Self {
            height: height.max(0.0),
            address_text: String::from("about:blank"),
            caret_chars: "about:blank".chars().count(),
            address_focused: false,
            hovered: None,
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
            window_title: String::from("Helix Browser"),
        }
    }

    /// Synchronizes displayed URL when not actively typing inside the address bar.
    pub fn set_url(&mut self, url: &str, force: bool) {
        if force || !self.address_focused {
            url.clone_into(&mut self.address_text);
            self.caret_chars = self.address_text.chars().count();
        }
    }

    /// Updates window title from document `<title>` or fallback URL.
    pub fn set_page_title(&mut self, page_title: &str, url: &str) {
        let trimmed = page_title.trim();
        self.window_title = if trimmed.is_empty() {
            format!("{url} — Helix")
        } else {
            format!("{trimmed} — Helix")
        };
    }

    /// Hit tests a logical window point against Browser Chrome controls.
    pub fn hit_test(&self, window_w: f32, p: Point) -> Option<ChromeHitTarget> {
        if p.y < 0.0 || p.y > self.height {
            return None;
        }
        let lay = ChromeLayout::compute(window_w, self.height);
        if lay.back.contains(p) {
            Some(ChromeHitTarget::Back)
        } else if lay.forward.contains(p) {
            Some(ChromeHitTarget::Forward)
        } else if lay.reload.contains(p) {
            Some(ChromeHitTarget::ReloadOrStop)
        } else if lay.address_bar.contains(p) {
            Some(ChromeHitTarget::AddressBar)
        } else if lay.go.contains(p) {
            Some(ChromeHitTarget::Go)
        } else {
            Some(ChromeHitTarget::Background)
        }
    }

    /// Handles a left click inside the toolbar.
    pub fn handle_click(&mut self, window_w: f32, p: Point) -> Option<ChromeAction> {
        let target = self.hit_test(window_w, p)?;
        match target {
            ChromeHitTarget::Back => {
                self.address_focused = false;
                self.can_go_back.then_some(ChromeAction::Back)
            }
            ChromeHitTarget::Forward => {
                self.address_focused = false;
                self.can_go_forward.then_some(ChromeAction::Forward)
            }
            ChromeHitTarget::ReloadOrStop => {
                self.address_focused = false;
                if self.is_loading {
                    Some(ChromeAction::Stop)
                } else {
                    Some(ChromeAction::Reload)
                }
            }
            ChromeHitTarget::AddressBar => {
                self.address_focused = true;
                self.caret_chars = self.address_text.chars().count();
                Some(ChromeAction::RedrawOnly)
            }
            ChromeHitTarget::Go => {
                self.address_focused = false;
                Some(ChromeAction::Navigate(self.address_text.clone()))
            }
            ChromeHitTarget::Background => {
                let changed = self.address_focused;
                self.address_focused = false;
                changed.then_some(ChromeAction::RedrawOnly)
            }
        }
    }

    /// Handles a key press while the address bar holds focus.
    pub fn handle_address_key(
        &mut self,
        key: &KeyCode,
        text: Option<&str>,
        modifiers: Modifiers,
    ) -> Option<ChromeAction> {
        if !self.address_focused {
            return None;
        }
        match key {
            KeyCode::Enter => {
                self.address_focused = false;
                Some(ChromeAction::Navigate(self.address_text.clone()))
            }
            KeyCode::Escape => {
                self.address_focused = false;
                Some(ChromeAction::RedrawOnly)
            }
            KeyCode::Backspace => {
                if self.caret_chars > 0 {
                    let byte_start = char_to_byte(&self.address_text, self.caret_chars - 1);
                    let byte_end = char_to_byte(&self.address_text, self.caret_chars);
                    self.address_text.replace_range(byte_start..byte_end, "");
                    self.caret_chars -= 1;
                    return Some(ChromeAction::RedrawOnly);
                }
                None
            }
            KeyCode::Delete => {
                let len = self.address_text.chars().count();
                if self.caret_chars < len {
                    let byte_start = char_to_byte(&self.address_text, self.caret_chars);
                    let byte_end = char_to_byte(&self.address_text, self.caret_chars + 1);
                    self.address_text.replace_range(byte_start..byte_end, "");
                    return Some(ChromeAction::RedrawOnly);
                }
                None
            }
            KeyCode::ArrowLeft => {
                self.caret_chars = self.caret_chars.saturating_sub(1);
                Some(ChromeAction::RedrawOnly)
            }
            KeyCode::ArrowRight => {
                let len = self.address_text.chars().count();
                self.caret_chars = (self.caret_chars + 1).min(len);
                Some(ChromeAction::RedrawOnly)
            }
            KeyCode::Home => {
                self.caret_chars = 0;
                Some(ChromeAction::RedrawOnly)
            }
            KeyCode::End => {
                self.caret_chars = self.address_text.chars().count();
                Some(ChromeAction::RedrawOnly)
            }
            _ if !modifiers.ctrl && !modifiers.alt && !modifiers.logo => {
                let insert = text.filter(|s| !s.is_empty() && s.chars().all(|c| !c.is_control()));
                if let Some(s) = insert {
                    if self.address_text.len() + s.len() <= 2048 {
                        let byte_idx = char_to_byte(&self.address_text, self.caret_chars);
                        self.address_text.insert_str(byte_idx, s);
                        self.caret_chars += s.chars().count();
                        return Some(ChromeAction::RedrawOnly);
                    }
                }
                None
            }
            _ => None,
        }
    }
}

/// Emits isolated `DisplayItem` commands for Browser Chrome in logical window coordinates.
#[allow(clippy::too_many_lines)]
pub fn build_chrome_display_list(state: &BrowserChromeState, window_w: f32) -> Vec<DisplayItem> {
    let w = window_w.max(200.0);
    let h = state.height;
    let lay = ChromeLayout::compute(w, h);
    let mut items = Vec::with_capacity(32);

    // Toolbar clip fence keeps Chrome strictly inside [0, 0, w, h].
    items.push(DisplayItem {
        command: PaintCommand::PushClip(ClipRegion {
            rect: Rect::new(0.0, 0.0, w, h),
            radii: BorderRadii::ZERO,
        }),
        bounds: Rect::new(0.0, 0.0, w, h),
    });

    // Dark slate Chrome bar background + hairline separator.
    let bar_rect = Rect::new(0.0, 0.0, w, h);
    items.push(DisplayItem {
        command: PaintCommand::FillRect {
            rect: bar_rect,
            color: Color::rgb(20, 27, 45),
        },
        bounds: bar_rect,
    });
    let divider = Rect::new(0.0, (h - 1.0).max(0.0), w, 1.0);
    items.push(DisplayItem {
        command: PaintCommand::FillRect {
            rect: divider,
            color: Color::rgb(48, 62, 92),
        },
        bounds: divider,
    });

    // Loading progress bar along bottom edge of toolbar.
    if state.is_loading {
        let prog = Rect::new(0.0, (h - 3.0).max(0.0), w * 0.65, 3.0);
        items.push(DisplayItem {
            command: PaintCommand::FillRect {
                rect: prog,
                color: Color::rgb(56, 189, 248),
            },
            bounds: prog,
        });
    }

    push_button(
        &mut items,
        lay.back,
        "<",
        state.can_go_back,
        state.hovered == Some(ChromeHitTarget::Back),
        false,
    );
    push_button(
        &mut items,
        lay.forward,
        ">",
        state.can_go_forward,
        state.hovered == Some(ChromeHitTarget::Forward),
        false,
    );
    push_button(
        &mut items,
        lay.reload,
        if state.is_loading { "X" } else { "R" },
        true,
        state.hovered == Some(ChromeHitTarget::ReloadOrStop),
        false,
    );

    // Address bar pill.
    let addr_bg = if state.address_focused {
        Color::rgb(12, 17, 30)
    } else {
        Color::rgb(30, 41, 66)
    };
    let addr_border = if state.address_focused {
        Color::rgb(56, 189, 248)
    } else {
        Color::rgb(64, 80, 114)
    };
    let addr_radii = BorderRadii::uniform(6.0);
    items.push(DisplayItem {
        command: PaintCommand::FillRoundedRect {
            rect: lay.address_bar,
            radii: addr_radii,
            color: addr_bg,
        },
        bounds: lay.address_bar,
    });
    let side = BorderSide {
        width: 1.5,
        style: BorderStyleValue::Solid,
        color: addr_border,
    };
    items.push(DisplayItem {
        command: PaintCommand::FillBorder {
            border_rect: lay.address_bar,
            padding_rect: Rect::new(
                lay.address_bar.origin.x + 1.5,
                lay.address_bar.origin.y + 1.5,
                (lay.address_bar.size.width - 3.0).max(0.0),
                (lay.address_bar.size.height - 3.0).max(0.0),
            ),
            spec: BorderSpec {
                top: side,
                right: side,
                bottom: side,
                left: side,
                radii: addr_radii,
            },
        },
        bounds: lay.address_bar,
    });

    // Clip text inside address bar.
    let text_clip = Rect::new(
        lay.address_bar.origin.x + 8.0,
        lay.address_bar.origin.y + 2.0,
        (lay.address_bar.size.width - 16.0).max(0.0),
        (lay.address_bar.size.height - 4.0).max(0.0),
    );
    items.push(DisplayItem {
        command: PaintCommand::PushClip(ClipRegion {
            rect: text_clip,
            radii: BorderRadii::ZERO,
        }),
        bounds: text_clip,
    });
    let url_y = lay.address_bar.origin.y + (lay.address_bar.size.height - 16.0) * 0.5;
    if !state.address_text.is_empty() {
        items.push(DisplayItem {
            command: PaintCommand::DrawText(TextPaintRun {
                origin: Point::new(text_clip.origin.x, url_y),
                baseline: 13.0,
                bounds: Rect::new(text_clip.origin.x, url_y, text_clip.size.width, 16.0),
                text: state.address_text.clone(),
                color: Color::rgb(226, 232, 240),
                font_size: 13.0,
                font_weight: 400,
                font_family: vec![String::from("sans-serif")],
            }),
            bounds: text_clip,
        });
    }
    if state.address_focused {
        // Approximate caret offset so caret feedback renders deterministically without extra shaping.
        let approx_x = text_clip.origin.x + (state.caret_chars as f32) * 7.2;
        let caret = Rect::new(
            approx_x.min(text_clip.right() - 2.0),
            lay.address_bar.origin.y + 6.0,
            1.5,
            (lay.address_bar.size.height - 12.0).max(8.0),
        );
        items.push(DisplayItem {
            command: PaintCommand::FillRect {
                rect: caret,
                color: Color::rgb(56, 189, 248),
            },
            bounds: caret,
        });
    }
    items.push(DisplayItem {
        command: PaintCommand::PopClip,
        bounds: Rect::ZERO,
    });

    push_button(
        &mut items,
        lay.go,
        "Go",
        true,
        state.hovered == Some(ChromeHitTarget::Go),
        true,
    );

    items.push(DisplayItem {
        command: PaintCommand::PopClip,
        bounds: Rect::ZERO,
    });
    items
}

fn push_button(
    items: &mut Vec<DisplayItem>,
    rect: Rect,
    label: &str,
    enabled: bool,
    hovered: bool,
    accent: bool,
) {
    let bg = if accent {
        if hovered {
            Color::rgb(14, 165, 233)
        } else {
            Color::rgb(2, 132, 199)
        }
    } else if hovered && enabled {
        Color::rgb(51, 65, 95)
    } else {
        Color::rgb(30, 41, 66)
    };
    let fg = if enabled {
        Color::rgb(241, 245, 249)
    } else {
        Color::rgb(100, 116, 139)
    };
    items.push(DisplayItem {
        command: PaintCommand::FillRoundedRect {
            rect,
            radii: BorderRadii::uniform(6.0),
            color: bg,
        },
        bounds: rect,
    });
    let text_x = rect.origin.x + (rect.size.width - label.len() as f32 * 7.5) * 0.5;
    let text_y = rect.origin.y + (rect.size.height - 15.0) * 0.5;
    items.push(DisplayItem {
        command: PaintCommand::DrawText(TextPaintRun {
            origin: Point::new(text_x.max(rect.origin.x + 2.0), text_y),
            baseline: 12.5,
            bounds: rect,
            text: label.to_owned(),
            color: fg,
            font_size: 13.0,
            font_weight: 600,
            font_family: vec![String::from("sans-serif")],
        }),
        bounds: rect,
    });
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
body {{ margin: 0; padding: 36px; background: #0f172a; color: #e2e8f0; font-family: sans-serif; }}
.card {{ background: #1e293b; border: 1px solid #ef4444; border-radius: 10px; padding: 24px; max-width: 640px; }}
h1 {{ margin: 0 0 12px 0; font-size: 22px; color: #f87171; }}
p {{ margin: 8px 0; font-size: 14px; color: #cbd5e1; }}
.url {{ font-size: 13px; color: #38bdf8; }}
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
    fn address_bar_editing_and_error_page_escape_html() {
        let mut chrome = BrowserChromeState::default();
        assert_eq!(
            chrome.handle_click(800.0, Point::new(250.0, 22.0)),
            Some(ChromeAction::RedrawOnly)
        );
        assert!(chrome.address_focused);
        chrome.address_text.clear();
        chrome.caret_chars = 0;
        let _ = chrome.handle_address_key(
            &KeyCode::Other,
            Some("https://helix.test"),
            Modifiers::default(),
        );
        assert_eq!(chrome.address_text, "https://helix.test");
        let _ = chrome.handle_address_key(&KeyCode::Backspace, None, Modifiers::default());
        assert_eq!(chrome.address_text, "https://helix.tes");
        assert_eq!(
            chrome.handle_address_key(&KeyCode::Enter, None, Modifiers::default()),
            Some(ChromeAction::Navigate(String::from("https://helix.tes")))
        );

        let err_html = build_error_page_html("http://x/<script>", "Failed", "<b>bad</b>");
        assert!(!err_html.contains("<script>"));
        assert!(!err_html.contains("<b>bad</b>"));
        assert!(err_html.contains("&lt;script&gt;"));
    }
}
