//! Strict input & event router separating Helix Browser Chrome UI from Servo web content.

use crate::chrome::{ActiveOverlay, KeyCode, Modifiers};

/// Which subsystem currently owns keyboard focus.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum FocusTarget {
    /// Helix Browser Chrome UI (address bar, NTP search bar, overlay menu, or sidebar).
    #[default]
    BrowserChrome,
    /// Active Servo `WebView` document.
    WebContent,
}

/// Browser-level keyboard shortcuts intercepted before reaching web content.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BrowserShortcut {
    /// Open a new tab (`Ctrl+T`).
    NewTab,
    /// Close active tab (`Ctrl+W`).
    CloseTab,
    /// Restore most recently closed non-private tab (`Ctrl+Shift+T`).
    RestoreClosedTab,
    /// Toggle bookmark on active tab (`Ctrl+D`).
    ToggleBookmark,
    /// Switch to next tab (`Ctrl+Tab`).
    NextTab,
    /// Switch to previous tab (`Ctrl+Shift+Tab`).
    PrevTab,
    /// Jump to 1-based tab index (`Ctrl+1..9`).
    SelectTabNumber(usize),
    /// Focus address bar (`Ctrl+L` or `Alt+D`).
    FocusAddressBar,
    /// History back (`Alt+ArrowLeft`).
    Back,
    /// History forward (`Alt+ArrowRight`).
    Forward,
    /// Reload active tab (`F5` or `Ctrl+R`).
    Reload,
    /// Dismiss overlay/find bar or stop active load (`Escape`).
    Escape,
    /// Toggle bookmarks bar (`Ctrl+Shift+B`).
    ToggleBookmarksBar,
    /// Zoom in (`Ctrl++` / `Ctrl+=`).
    ZoomIn,
    /// Zoom out (`Ctrl+-`).
    ZoomOut,
    /// Reset zoom to 100% (`Ctrl+0`).
    ResetZoom,
    /// Open or focus find-in-page bar (`Ctrl+F`).
    FindInPage,
    /// Toggle fullscreen window mode (`F11`).
    ToggleFullscreen,
    /// Toggle native Helix Shields panel (`Alt+S`).
    ToggleShieldsPanel,
    /// Toggle docked Developer Tools drawer (`F12` or `Ctrl+Shift+I`).
    ToggleDevTools,
}

/// Routing destination for a pointer event inside the browser window.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PointerRoute {
    /// Route to Helix Browser Chrome UI (tab strip, nav bar, overlay, or sidebar).
    Chrome,
    /// Route to the active Servo `WebView` at translated viewport-local physical coordinates.
    WebContent {
        /// X coordinate relative to the content viewport origin.
        local_x: f64,
        /// Y coordinate relative to the content viewport origin.
        local_y: f64,
    },
}

/// Routing destination for a keyboard event.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KeyRoute {
    /// Consumed by a browser-level shortcut (must never leak to page content).
    Shortcut(BrowserShortcut),
    /// Consumed by Helix Chrome UI (omnibox, NTP search, or overlay).
    Chrome,
    /// Forwarded to the active Servo `WebView`.
    WebContent,
}

/// Identifies browser shortcuts on key-down before web content ever sees them.
pub fn match_browser_shortcut(key: &KeyCode, mods: Modifiers) -> Option<BrowserShortcut> {
    if mods.ctrl && !mods.alt {
        match key {
            KeyCode::Character(c) if c.eq_ignore_ascii_case("t") && !mods.shift => {
                return Some(BrowserShortcut::NewTab);
            }
            KeyCode::Character(c) if c.eq_ignore_ascii_case("t") && mods.shift => {
                return Some(BrowserShortcut::RestoreClosedTab);
            }
            KeyCode::Character(c) if c.eq_ignore_ascii_case("w") && !mods.shift => {
                return Some(BrowserShortcut::CloseTab);
            }
            KeyCode::Character(c) if c.eq_ignore_ascii_case("d") && !mods.shift => {
                return Some(BrowserShortcut::ToggleBookmark);
            }
            KeyCode::Character(c)
                if (c.eq_ignore_ascii_case("l") || c.eq_ignore_ascii_case("k")) && !mods.shift =>
            {
                return Some(BrowserShortcut::FocusAddressBar);
            }
            KeyCode::Character(c) if c.eq_ignore_ascii_case("r") && !mods.shift => {
                return Some(BrowserShortcut::Reload);
            }
            KeyCode::Character(c) if c.eq_ignore_ascii_case("f") && !mods.shift => {
                return Some(BrowserShortcut::FindInPage);
            }
            KeyCode::Character(c) if c.eq_ignore_ascii_case("b") && mods.shift => {
                return Some(BrowserShortcut::ToggleBookmarksBar);
            }
            KeyCode::Character(c) if c.eq_ignore_ascii_case("i") && mods.shift => {
                return Some(BrowserShortcut::ToggleDevTools);
            }
            KeyCode::Character(c) if c == "+" || c == "=" => {
                return Some(BrowserShortcut::ZoomIn);
            }
            KeyCode::Character(c) if c == "-" || c == "_" => {
                return Some(BrowserShortcut::ZoomOut);
            }
            KeyCode::Character(c) if c == "0" && !mods.shift => {
                return Some(BrowserShortcut::ResetZoom);
            }
            KeyCode::Tab => {
                return Some(if mods.shift {
                    BrowserShortcut::PrevTab
                } else {
                    BrowserShortcut::NextTab
                });
            }
            KeyCode::Character(c) if !mods.shift && c.len() == 1 => {
                let b = c.as_bytes()[0];
                if b.is_ascii_digit() && b != b'0' {
                    return Some(BrowserShortcut::SelectTabNumber((b - b'1') as usize));
                }
            }
            _ => {}
        }
    }
    if mods.alt && !mods.ctrl {
        match key {
            KeyCode::Character(c) if c.eq_ignore_ascii_case("d") => {
                return Some(BrowserShortcut::FocusAddressBar);
            }
            KeyCode::Character(c) if c.eq_ignore_ascii_case("s") => {
                return Some(BrowserShortcut::ToggleShieldsPanel);
            }
            KeyCode::ArrowLeft => return Some(BrowserShortcut::Back),
            KeyCode::ArrowRight => return Some(BrowserShortcut::Forward),
            _ => {}
        }
    }
    if !mods.ctrl && !mods.alt {
        match key {
            KeyCode::F5 => return Some(BrowserShortcut::Reload),
            KeyCode::F11 => return Some(BrowserShortcut::ToggleFullscreen),
            KeyCode::F12 => return Some(BrowserShortcut::ToggleDevTools),
            KeyCode::Escape => return Some(BrowserShortcut::Escape),
            _ => {}
        }
    }
    None
}

/// Decides whether a pointer event at physical `(x, y)` hits Helix Chrome or Servo web content.
pub fn route_pointer(
    x: f64,
    y: f64,
    window_phys_w: u32,
    chrome_phys_h: u32,
    sidebar_phys_w: u32,
    overlay: ActiveOverlay,
    is_internal_page: bool,
) -> PointerRoute {
    if !matches!(overlay, ActiveOverlay::None | ActiveOverlay::FindInPage) || is_internal_page {
        return PointerRoute::Chrome;
    }
    if y < f64::from(chrome_phys_h) {
        return PointerRoute::Chrome;
    }
    if sidebar_phys_w > 0 && x >= f64::from(window_phys_w.saturating_sub(sidebar_phys_w)) {
        return PointerRoute::Chrome;
    }
    PointerRoute::WebContent {
        local_x: x.max(0.0),
        local_y: (y - f64::from(chrome_phys_h)).max(0.0),
    }
}

/// Decides whether a key-down event goes to a shortcut, Helix Chrome, or Servo web content.
pub fn route_key_down(
    key: &KeyCode,
    mods: Modifiers,
    focus: FocusTarget,
    address_focused: bool,
    ntp_search_focused: bool,
    is_internal_page: bool,
) -> KeyRoute {
    if let Some(sc) = match_browser_shortcut(key, mods) {
        return KeyRoute::Shortcut(sc);
    }
    if address_focused
        || ntp_search_focused
        || is_internal_page
        || focus == FocusTarget::BrowserChrome
    {
        return KeyRoute::Chrome;
    }
    KeyRoute::WebContent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_never_leak_to_web_content() {
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        assert_eq!(
            route_key_down(
                &KeyCode::Character(String::from("t")),
                ctrl,
                FocusTarget::WebContent,
                false,
                false,
                false,
            ),
            KeyRoute::Shortcut(BrowserShortcut::NewTab)
        );
        assert_eq!(
            route_key_down(
                &KeyCode::Character(String::from("l")),
                ctrl,
                FocusTarget::WebContent,
                false,
                false,
                false,
            ),
            KeyRoute::Shortcut(BrowserShortcut::FocusAddressBar)
        );
        assert_eq!(
            route_key_down(
                &KeyCode::ArrowLeft,
                alt,
                FocusTarget::WebContent,
                false,
                false,
                false,
            ),
            KeyRoute::Shortcut(BrowserShortcut::Back)
        );
        assert_eq!(
            route_key_down(
                &KeyCode::F5,
                Modifiers::default(),
                FocusTarget::WebContent,
                false,
                false,
                false,
            ),
            KeyRoute::Shortcut(BrowserShortcut::Reload)
        );
        assert_eq!(
            route_key_down(
                &KeyCode::Character(String::from("s")),
                alt,
                FocusTarget::WebContent,
                false,
                false,
                false,
            ),
            KeyRoute::Shortcut(BrowserShortcut::ToggleShieldsPanel)
        );
    }

    #[test]
    fn address_bar_captures_typing_and_content_receives_when_focused() {
        assert_eq!(
            route_key_down(
                &KeyCode::Character(String::from("a")),
                Modifiers::default(),
                FocusTarget::BrowserChrome,
                true,
                false,
                false,
            ),
            KeyRoute::Chrome
        );
        assert_eq!(
            route_key_down(
                &KeyCode::Character(String::from("a")),
                Modifiers::default(),
                FocusTarget::WebContent,
                false,
                false,
                false,
            ),
            KeyRoute::WebContent
        );
        // Internal new tab never forwards keys to Servo.
        assert_eq!(
            route_key_down(
                &KeyCode::Character(String::from("a")),
                Modifiers::default(),
                FocusTarget::WebContent,
                false,
                false,
                true,
            ),
            KeyRoute::Chrome
        );
    }

    #[test]
    fn pointer_translates_content_coords_and_shields_chrome_regions() {
        assert_eq!(
            route_pointer(100.0, 40.0, 1280, 82, 0, ActiveOverlay::None, false),
            PointerRoute::Chrome
        );
        assert_eq!(
            route_pointer(1100.0, 200.0, 1280, 82, 280, ActiveOverlay::None, false),
            PointerRoute::Chrome
        );
        assert_eq!(
            route_pointer(100.0, 200.0, 1280, 82, 0, ActiveOverlay::MainMenu, false),
            PointerRoute::Chrome
        );
        assert_eq!(
            route_pointer(100.0, 200.0, 1280, 82, 0, ActiveOverlay::None, true),
            PointerRoute::Chrome
        );
        assert_eq!(
            route_pointer(150.0, 200.0, 1280, 82, 0, ActiveOverlay::None, false),
            PointerRoute::WebContent {
                local_x: 150.0,
                local_y: 118.0
            }
        );
    }
}
