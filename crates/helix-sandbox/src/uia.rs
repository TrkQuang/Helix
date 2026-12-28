//! UI Automation / MSAA accessibility tree model and Win32 `NotifyWinEvent` bridge.
//!
//! Only the minimal `NotifyWinEvent` FFI call is `unsafe` (Windows only), isolated here with a
//! `// SAFETY:` comment (ADR-0040).

/// Win32 accessibility event fired when keyboard focus moves to a node (`0x8005`).
pub const EVENT_OBJECT_FOCUS: u32 = 0x8005;
/// Win32 accessibility event fired when a node's accessible name changes (`0x800C`).
pub const EVENT_OBJECT_NAMECHANGE: u32 = 0x800C;
/// Win32 accessibility event fired when a node's state or value changes (`0x800A`).
pub const EVENT_OBJECT_STATECHANGE: u32 = 0x800A;

/// Semantic accessibility role for Helix Browser chrome and content nodes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HelixA11yRole {
    /// Top-level browser window.
    Window,
    /// Container holding browser tabs.
    TabList,
    /// Individual tab item.
    Tab,
    /// Editable text control (omnibox, search bar, form input).
    Edit,
    /// Push or toggle button.
    Button,
    /// Toolbar strip.
    ToolBar,
    /// Rendered web document surface.
    Document,
    /// Side panel, popup, or settings container.
    Panel,
}

impl HelixA11yRole {
    /// Stable lowercase role label used in diagnostics and logs.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::TabList => "tablist",
            Self::Tab => "tab",
            Self::Edit => "edit",
            Self::Button => "button",
            Self::ToolBar => "toolbar",
            Self::Document => "document",
            Self::Panel => "panel",
        }
    }
}

/// One node in the browser accessibility tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelixA11yNode {
    /// Stable non-zero child identifier exposed to Win32 accessibility clients.
    pub id: u32,
    /// Semantic role of the node.
    pub role: HelixA11yRole,
    /// Human-readable accessible name.
    pub name: String,
    /// Current textual value (for editable fields or status labels).
    pub value: String,
    /// Whether this node currently holds accessibility focus.
    pub focused: bool,
    /// Optional expanded/collapsed state for popups, menus, or collapsible sections.
    pub expanded: Option<bool>,
}

/// In-memory accessibility tree mirroring Helix Browser UI elements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HelixA11yTree {
    nodes: Vec<HelixA11yNode>,
    focused_id: Option<u32>,
}

impl HelixA11yTree {
    /// Creates an empty accessibility tree.
    pub const fn new() -> Self {
        Self {
            nodes: Vec::new(),
            focused_id: None,
        }
    }

    /// Removes all nodes and clears focus.
    pub fn clear(&mut self) {
        self.nodes.clear();
        self.focused_id = None;
    }

    /// Inserts or replaces a node matched by `node.id`.
    ///
    /// If `node.focused` is `true`, clears the focus flag on any previously focused node.
    pub fn upsert_node(&mut self, node: HelixA11yNode) {
        let new_id = node.id;
        let is_focused = node.focused;
        if is_focused {
            for existing in &mut self.nodes {
                existing.focused = false;
            }
            self.focused_id = Some(new_id);
        } else if self.focused_id == Some(new_id) {
            self.focused_id = None;
        }
        if let Some(slot) = self.nodes.iter_mut().find(|n| n.id == new_id) {
            *slot = node;
        } else {
            self.nodes.push(node);
        }
    }

    /// Looks up a node by its identifier.
    pub fn get(&self, id: u32) -> Option<&HelixA11yNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Returns all nodes in insertion order.
    pub fn nodes(&self) -> &[HelixA11yNode] {
        &self.nodes
    }

    /// Number of nodes in the tree.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// True if the tree contains no nodes.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Identifier of the currently focused node, if any.
    pub const fn focused_id(&self) -> Option<u32> {
        self.focused_id
    }

    /// Currently focused node, if any.
    pub fn focused_node(&self) -> Option<&HelixA11yNode> {
        let id = self.focused_id?;
        self.get(id)
    }

    /// Moves focus to `id`, returning `Some(EVENT_OBJECT_FOCUS)` if focus changed.
    pub fn set_focus(&mut self, id: u32) -> Option<u32> {
        if !self.nodes.iter().any(|n| n.id == id) {
            return None;
        }
        if self.focused_id == Some(id) {
            return None;
        }
        for node in &mut self.nodes {
            node.focused = node.id == id;
        }
        self.focused_id = Some(id);
        Some(EVENT_OBJECT_FOCUS)
    }

    /// Updates a node's accessible name, returning `Some(EVENT_OBJECT_NAMECHANGE)` if modified.
    pub fn update_name(&mut self, id: u32, name: String) -> Option<u32> {
        let node = self.nodes.iter_mut().find(|n| n.id == id)?;
        if node.name == name {
            return None;
        }
        node.name = name;
        Some(EVENT_OBJECT_NAMECHANGE)
    }

    /// Updates a node's textual value, returning `Some(EVENT_OBJECT_STATECHANGE)` if modified.
    pub fn update_value(&mut self, id: u32, value: String) -> Option<u32> {
        let node = self.nodes.iter_mut().find(|n| n.id == id)?;
        if node.value == value {
            return None;
        }
        node.value = value;
        Some(EVENT_OBJECT_STATECHANGE)
    }

    /// Updates a node's expanded state, returning `Some(EVENT_OBJECT_STATECHANGE)` if modified.
    pub fn update_expanded(&mut self, id: u32, expanded: Option<bool>) -> Option<u32> {
        let node = self.nodes.iter_mut().find(|n| n.id == id)?;
        if node.expanded == expanded {
            return None;
        }
        node.expanded = expanded;
        Some(EVENT_OBJECT_STATECHANGE)
    }

    /// Announces an accessibility event for `child_id` on `hwnd` when `hwnd != 0`.
    ///
    /// Returns `true` if a non-zero window handle was provided and dispatched.
    pub fn announce(&self, hwnd: isize, event_id: u32, child_id: i32) -> bool {
        if hwnd == 0 {
            return false;
        }
        notify_win_a11y_event(hwnd, event_id, child_id);
        true
    }
}

/// Safe wrapper over Win32 `NotifyWinEvent(event_id, hwnd, OBJID_CLIENT, child_id)`.
///
/// Becomes a strict no-op when `hwnd == 0` or on non-Windows platforms.
#[cfg(windows)]
pub fn notify_win_a11y_event(hwnd: isize, event_id: u32, child_id: i32) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Accessibility::NotifyWinEvent;
    use windows_sys::Win32::UI::WindowsAndMessaging::OBJID_CLIENT;

    if hwnd == 0 {
        return;
    }
    let raw_hwnd: HWND = hwnd as HWND;
    // SAFETY: `NotifyWinEvent` treats `hwnd` as an opaque Win32 window handle, never dereferences
    // it in caller memory, and ignores invalid handles safely. Zero handles are filtered above.
    #[allow(unsafe_code)]
    unsafe {
        NotifyWinEvent(event_id, raw_hwnd, OBJID_CLIENT, child_id);
    }
}

/// Non-Windows no-op stub matching [`notify_win_a11y_event`].
#[cfg(not(windows))]
pub fn notify_win_a11y_event(_hwnd: isize, _event_id: u32, _child_id: i32) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tree() -> HelixA11yTree {
        let mut tree = HelixA11yTree::new();
        tree.upsert_node(HelixA11yNode {
            id: 1,
            role: HelixA11yRole::Window,
            name: String::from("Helix Browser"),
            value: String::new(),
            focused: false,
            expanded: None,
        });
        tree.upsert_node(HelixA11yNode {
            id: 2,
            role: HelixA11yRole::TabList,
            name: String::from("Tabs"),
            value: String::new(),
            focused: false,
            expanded: None,
        });
        tree.upsert_node(HelixA11yNode {
            id: 3,
            role: HelixA11yRole::Tab,
            name: String::from("New Tab"),
            value: String::new(),
            focused: true,
            expanded: None,
        });
        tree.upsert_node(HelixA11yNode {
            id: 4,
            role: HelixA11yRole::Edit,
            name: String::from("Address bar"),
            value: String::from("https://example.com"),
            focused: false,
            expanded: None,
        });
        tree.upsert_node(HelixA11yNode {
            id: 5,
            role: HelixA11yRole::Button,
            name: String::from("Menu"),
            value: String::new(),
            focused: false,
            expanded: Some(false),
        });
        tree
    }

    #[test]
    fn tree_build_and_lookup() {
        let tree = sample_tree();
        assert_eq!(tree.len(), 5);
        assert!(!tree.is_empty());
        assert_eq!(tree.focused_id(), Some(3));
        assert_eq!(tree.focused_node().map(|n| n.role), Some(HelixA11yRole::Tab));
        assert_eq!(tree.get(4).map(|n| n.value.as_str()), Some("https://example.com"));
        assert_eq!(HelixA11yRole::ToolBar.as_str(), "toolbar");
        assert_eq!(HelixA11yRole::Document.as_str(), "document");
        assert_eq!(HelixA11yRole::Panel.as_str(), "panel");
    }

    #[test]
    fn focus_update_and_state_announcements() {
        let mut tree = sample_tree();
        assert_eq!(tree.set_focus(4), Some(EVENT_OBJECT_FOCUS));
        assert_eq!(tree.set_focus(4), None);
        assert_eq!(tree.set_focus(999), None);
        assert_eq!(tree.focused_id(), Some(4));
        assert!(!tree.get(3).expect("tab exists").focused);
        assert!(tree.get(4).expect("edit exists").focused);

        assert_eq!(
            tree.update_name(3, String::from("Helix Docs")),
            Some(EVENT_OBJECT_NAMECHANGE)
        );
        assert_eq!(tree.update_name(3, String::from("Helix Docs")), None);

        assert_eq!(
            tree.update_value(4, String::from("https://helix.dev")),
            Some(EVENT_OBJECT_STATECHANGE)
        );
        assert_eq!(
            tree.update_expanded(5, Some(true)),
            Some(EVENT_OBJECT_STATECHANGE)
        );
        assert_eq!(tree.update_expanded(5, Some(true)), None);
        assert!(!tree.announce(0, EVENT_OBJECT_FOCUS, 4));
    }

    #[test]
    fn zero_hwnd_notify_is_noop() {
        notify_win_a11y_event(0, EVENT_OBJECT_FOCUS, 1);
        notify_win_a11y_event(0, EVENT_OBJECT_NAMECHANGE, 2);
        notify_win_a11y_event(0, EVENT_OBJECT_STATECHANGE, 3);
    }

    #[cfg(windows)]
    #[test]
    fn event_constants_match_windows_sys() {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        assert_eq!(EVENT_OBJECT_FOCUS, wm::EVENT_OBJECT_FOCUS);
        assert_eq!(EVENT_OBJECT_NAMECHANGE, wm::EVENT_OBJECT_NAMECHANGE);
        assert_eq!(EVENT_OBJECT_STATECHANGE, wm::EVENT_OBJECT_STATECHANGE);
    }
}
