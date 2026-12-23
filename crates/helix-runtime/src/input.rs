//! Platform-agnostic input events and live interactive element state (`:hover`, `:active`, `:focus`, `:visited`).

use std::collections::HashSet;

use helix_dom::NodeId;
use helix_style::{ElementState, ElementStateProvider};

/// Mouse button identifiers mapped from OS windowing events.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Primary left mouse button.
    Left,
    /// Secondary right mouse button.
    Right,
    /// Middle wheel button.
    Middle,
    /// Auxiliary button.
    Other(u16),
}

/// Active keyboard modifier keys.
#[allow(clippy::struct_excessive_bools)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    /// Shift key pressed.
    pub shift: bool,
    /// Control key pressed.
    pub ctrl: bool,
    /// Alt / Option key pressed.
    pub alt: bool,
    /// OS / Super / Command key pressed.
    pub logo: bool,
}

/// Normalized logical key codes consumed by `helix-runtime`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    /// Printable character key (for shortcuts like `Ctrl+L`, `Ctrl+R`).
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
    /// Spacebar.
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
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// F5 reload shortcut.
    F5,
    /// Other unmapped key.
    Other,
}

/// Scroll wheel delta normalized to logical CSS pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ScrollDelta {
    /// Horizontal scroll delta in CSS pixels (positive scrolls content right / viewport right).
    pub dx: f32,
    /// Vertical scroll delta in CSS pixels (positive scrolls content down / viewport down).
    pub dy: f32,
}

/// Platform-agnostic input event routed through [`crate::BrowserRuntime::handle_input`].
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    /// Pointer moved to physical window coordinates `(x, y)`.
    PointerMove {
        /// Physical X pixel.
        x: f64,
        /// Physical Y pixel.
        y: f64,
    },
    /// Pointer button pressed at current position.
    PointerDown {
        /// Pressed button.
        button: MouseButton,
        /// Physical X pixel.
        x: f64,
        /// Physical Y pixel.
        y: f64,
    },
    /// Pointer button released at current position.
    PointerUp {
        /// Released button.
        button: MouseButton,
        /// Physical X pixel.
        x: f64,
        /// Physical Y pixel.
        y: f64,
    },
    /// Pointer left the window surface.
    PointerLeave,
    /// Wheel or trackpad scroll delta.
    Wheel(ScrollDelta),
    /// Key pressed down.
    KeyDown {
        /// Logical key.
        key: KeyCode,
        /// Optional inserted UTF-8 text (respects OS keyboard layout/shift).
        text: Option<String>,
        /// Active modifiers.
        modifiers: Modifiers,
    },
    /// Key released.
    KeyUp {
        /// Logical key.
        key: KeyCode,
        /// Active modifiers.
        modifiers: Modifiers,
    },
    /// Modifiers changed independently.
    ModifiersChanged(Modifiers),
    /// Window focus gained or lost.
    FocusChanged(bool),
}

/// Tracks dynamic pseudo-class states (`:hover`, `:active`, `:focus`, `:visited`) for the active document.
#[derive(Clone, Debug, Default)]
pub struct InputState {
    hovered: Option<NodeId>,
    active: Option<NodeId>,
    focused: Option<NodeId>,
    visited_urls: HashSet<String>,
    /// Current pointer location in physical pixels.
    pub pointer_phys: (f64, f64),
    /// Currently pressed left button state.
    pub left_down: bool,
    /// Active keyboard modifier state.
    pub modifiers: Modifiers,
    /// Last left-click timestamp (for basic double-click detection).
    pub last_click_ms: Option<u128>,
    /// Last clicked DOM node.
    pub last_click_node: Option<NodeId>,
}

impl InputState {
    /// Creates clean input state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Updates hovered DOM node; returns `true` if state changed (needs restyle).
    pub fn set_hovered(&mut self, node: Option<NodeId>) -> bool {
        if self.hovered == node {
            false
        } else {
            self.hovered = node;
            true
        }
    }

    /// Updates active DOM node; returns `true` if state changed.
    pub fn set_active(&mut self, node: Option<NodeId>) -> bool {
        if self.active == node {
            false
        } else {
            self.active = node;
            true
        }
    }

    /// Updates focused DOM node; returns `true` if state changed.
    pub fn set_focused(&mut self, node: Option<NodeId>) -> bool {
        if self.focused == node {
            false
        } else {
            self.focused = node;
            true
        }
    }

    /// Current hovered node.
    pub const fn hovered(&self) -> Option<NodeId> {
        self.hovered
    }

    /// Current active node.
    pub const fn active(&self) -> Option<NodeId> {
        self.active
    }

    /// Current focused node.
    pub const fn focused(&self) -> Option<NodeId> {
        self.focused
    }

    /// Records a visited URL string (session-scoped).
    pub fn mark_visited(&mut self, url: &str) {
        if self.visited_urls.len() < 4096 {
            self.visited_urls.insert(url.to_owned());
        }
    }

    /// Returns `true` if `url` was visited in this session.
    pub fn is_visited(&self, url: &str) -> bool {
        self.visited_urls.contains(url)
    }

    /// Clears document-bound node handles when navigating to a new DOM document.
    pub fn clear_document_nodes(&mut self) {
        self.hovered = None;
        self.active = None;
        self.focused = None;
        self.left_down = false;
        self.last_click_node = None;
    }
}

impl ElementStateProvider for InputState {
    fn element_state(&self, node: NodeId) -> ElementState {
        let mut s = ElementState::NONE;
        if self.hovered == Some(node) {
            s = s.with(ElementState::HOVER);
        }
        if self.active == Some(node) {
            s = s.with(ElementState::ACTIVE);
        }
        if self.focused == Some(node) {
            s = s.with(ElementState::FOCUS);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use helix_dom::Document;

    #[test]
    fn element_state_provider_reflects_live_flags() {
        let mut doc = Document::new();
        let a = doc.create_element("a").unwrap();
        let b = doc.create_element("div").unwrap();
        let mut state = InputState::new();
        assert!(state.set_hovered(Some(a)));
        assert!(!state.set_hovered(Some(a)));
        assert!(state.set_active(Some(a)));
        assert!(state.set_focused(Some(b)));

        let sa = state.element_state(a);
        assert!(sa.contains(ElementState::HOVER));
        assert!(sa.contains(ElementState::ACTIVE));
        assert!(!sa.contains(ElementState::FOCUS));
        assert!(state.element_state(b).contains(ElementState::FOCUS));

        state.clear_document_nodes();
        assert_eq!(state.element_state(a), ElementState::NONE);
    }
}
