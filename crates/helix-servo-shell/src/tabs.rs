//! Multi-tab registry with independent state, history mirror, and stale-event suppression.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::chrome::{BrowserChromeState, TabIcon, TabUiInfo, NEW_TAB_TITLE, NEW_TAB_URL};

use crate::types::{
    FrameLifecycleState, ServoTab, ServoTabEvent, ServoTabId, TabLoadStatus, TabRunSummary,
};

/// Maximum number of recently closed non-private tabs remembered for restore (`Ctrl+Shift+T`).
pub const MAX_CLOSED_TABS: usize = 25;
/// Maximum number of destroyed tab tombstones retained for stale-event suppression.
pub const MAX_DESTROYED_TAB_TOMBSTONES: usize = 1024;

/// Metadata snapshot of a recently closed non-private tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedTabEntry {
    /// Last URL open before closing.
    pub url: String,
    /// Last page title before closing.
    pub title: String,
    /// Tab strip index before closing.
    pub index: usize,
}

/// Metadata for a user-created tab group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabGroupMeta {
    /// Stable monotonic group identifier.
    pub id: u64,
    /// Display name.
    pub name: String,
    /// RGB accent color.
    pub color_rgb: (u8, u8, u8),
    /// True when the group is collapsed in the tab strip.
    pub collapsed: bool,
}

/// Curated accent colors cycled when creating new tab groups.
pub const TAB_GROUP_COLORS: &[(u8, u8, u8)] = &[
    (0xB1, 0x94, 0xFF), // Helix Purple
    (0x3B, 0x82, 0xF6), // Blue
    (0x10, 0xB9, 0x81), // Emerald
    (0xF5, 0x9E, 0x0B), // Amber
    (0xEC, 0x48, 0x99), // Rose
];

/// Manages ordered browser tabs, active tab selection, and tombstones for destroyed tabs.
#[derive(Clone, Debug)]
pub struct TabRegistry {
    next_id: u64,
    next_group_id: u64,
    tabs: Vec<ServoTab>,
    groups: HashMap<u64, TabGroupMeta>,
    // All pinned tabs form a contiguous prefix. Identifiers survive reorders.
    pinned: usize,
    favicons: HashMap<ServoTabId, TabIcon>,
    active_index: usize,
    destroyed_ids: HashSet<ServoTabId>,
    destroyed_order: VecDeque<ServoTabId>,
    blocked_counts: HashMap<ServoTabId, u64>,
    closed_stack: Vec<ClosedTabEntry>,
    total_created: u64,
    total_closed: u64,
}

impl Default for TabRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl TabRegistry {
    /// Creates an empty registry ready for tab creation.
    pub fn new() -> Self {
        Self {
            next_id: 1,
            next_group_id: 1,
            tabs: Vec::new(),
            groups: HashMap::new(),
            pinned: 0,
            favicons: HashMap::new(),
            active_index: 0,
            destroyed_ids: HashSet::new(),
            destroyed_order: VecDeque::new(),
            blocked_counts: HashMap::new(),
            closed_stack: Vec::new(),
            total_created: 0,
            total_closed: 0,
        }
    }

    /// Returns `true` if the tab at `index` belongs to the leading pinned prefix.
    pub const fn is_pinned_index(&self, index: usize) -> bool {
        index < self.pinned
    }

    /// Creates a new tab starting at `initial_url`, optionally activating it immediately.
    pub fn create_tab(&mut self, initial_url: &str, activate: bool) -> ServoTabId {
        self.create_tab_internal(initial_url, activate, false)
    }

    /// Creates a new ephemeral private-browsing tab (excluded from closed-tab stack & session restore).
    pub fn create_private_tab(&mut self, initial_url: &str, activate: bool) -> ServoTabId {
        self.create_tab_internal(initial_url, activate, true)
    }

    fn create_tab_internal(
        &mut self,
        initial_url: &str,
        activate: bool,
        is_private: bool,
    ) -> ServoTabId {
        let id = ServoTabId(self.next_id);
        self.next_id += 1;
        let tab = if is_private {
            ServoTab::new_private(id, initial_url)
        } else {
            ServoTab::new(id, initial_url)
        };
        self.tabs.push(tab);
        self.total_created += 1;
        if activate || self.tabs.len() == 1 {
            let idx = self.tabs.len() - 1;
            self.set_active_index(idx);
        }
        id
    }

    /// Duplicates an existing live tab right after it, preserving URL, title, privacy, and history.
    pub fn duplicate_tab(&mut self, id: ServoTabId, activate: bool) -> Option<ServoTabId> {
        let pos = self.tabs.iter().position(|t| t.id == id)?;
        let src = self.tabs[pos].clone();
        let new_id = ServoTabId(self.next_id);
        self.next_id += 1;
        let mut dup = if src.is_private {
            ServoTab::new_private(new_id, &src.nav.url)
        } else {
            ServoTab::new(new_id, &src.nav.url)
        };
        dup.nav.title = src.nav.title;
        dup.nav.history_entries = src.nav.history_entries;
        dup.nav.history_index = src.nav.history_index;
        dup.nav.can_go_back = src.nav.can_go_back;
        dup.nav.can_go_forward = src.nav.can_go_forward;
        dup.nav.is_internal_page = src.nav.is_internal_page;
        let insert_idx = (pos + 1).max(self.pinned);
        self.tabs.insert(insert_idx, dup);
        self.total_created += 1;
        if activate {
            self.set_active_index(insert_idx);
        } else if insert_idx <= self.active_index {
            self.set_active_index(self.active_index + 1);
        }
        Some(new_id)
    }

    /// Number of leading tabs pinned for the current window session.
    pub const fn pinned_count(&self) -> usize {
        self.pinned
    }

    /// Toggle a live tab's pin while preserving the selected tab and web views.
    pub fn toggle_pin(&mut self, id: ServoTabId) -> bool {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return false;
        };
        if index < self.pinned {
            self.reorder_tab(index, self.pinned - 1);
            self.pinned -= 1;
        } else {
            self.reorder_tab(index, self.pinned);
            self.pinned += 1;
        }
        true
    }

    /// Reorders within the source tab's group, keeping the same active tab selected.
    pub fn reorder_tab(&mut self, from_idx: usize, to_idx: usize) -> bool {
        if from_idx >= self.tabs.len() || to_idx >= self.tabs.len() {
            return false;
        }
        let to_idx = if from_idx < self.pinned {
            to_idx.min(self.pinned - 1)
        } else {
            to_idx.max(self.pinned)
        };
        if from_idx == to_idx {
            return true;
        }
        let active_id = self.active_tab_id();
        let tab = self.tabs.remove(from_idx);
        self.tabs.insert(to_idx, tab);
        if let Some(id) = active_id {
            if let Some(new_active) = self.tabs.iter().position(|t| t.id == id) {
                self.set_active_index(new_active);
            }
        }
        true
    }

    /// Closes `id`, marks it destroyed in the tombstone set, and returns whether it was open.
    ///
    /// Non-private, non-newtab pages are pushed to the bounded closed-tab stack (max 25).
    /// Returns `(closed_ok, new_active_tab_id)`.
    pub fn close_tab(&mut self, id: ServoTabId) -> (bool, Option<ServoTabId>) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return (false, self.active_tab_id());
        };
        let mut removed = self.tabs.remove(pos);
        if pos < self.pinned {
            self.pinned -= 1;
        }
        self.favicons.remove(&id);
        if !removed.is_private
            && !removed.nav.url.trim().is_empty()
            && !removed.nav.url.eq_ignore_ascii_case(NEW_TAB_URL)
        {
            if self.closed_stack.len() >= MAX_CLOSED_TABS {
                let _ = self.closed_stack.remove(0);
            }
            self.closed_stack.push(ClosedTabEntry {
                url: removed.nav.url.clone(),
                title: removed.nav.title.clone(),
                index: pos,
            });
        }
        removed.destroyed = true;
        self.blocked_counts.remove(&id);
        self.record_destroyed(id);
        self.total_closed += 1;

        if self.tabs.is_empty() {
            self.active_index = 0;
            return (true, None);
        }

        let next_idx = if pos < self.active_index {
            self.active_index - 1
        } else if self.active_index >= self.tabs.len() {
            self.tabs.len() - 1
        } else {
            self.active_index
        };
        self.set_active_index(next_idx);
        (true, self.active_tab_id())
    }

    /// Number of recently closed non-private tabs available to restore.
    pub fn closed_tab_count(&self) -> usize {
        self.closed_stack.len()
    }

    /// Pops the most recently closed non-private tab metadata without inserting a tab.
    pub fn pop_last_closed_tab(&mut self) -> Option<ClosedTabEntry> {
        self.closed_stack.pop()
    }

    /// Restores the most recently closed non-private tab with a fresh [`ServoTabId`].
    pub fn restore_last_closed_tab(&mut self) -> Option<ServoTabId> {
        let entry = self.closed_stack.pop()?;
        let new_id = ServoTabId(self.next_id);
        self.next_id += 1;
        let mut tab = ServoTab::new(new_id, &entry.url);
        if !entry.title.is_empty() {
            tab.nav.title = entry.title;
        }
        let insert_idx = entry.index.clamp(self.pinned, self.tabs.len());
        self.tabs.insert(insert_idx, tab);
        self.total_created += 1;
        self.set_active_index(insert_idx);
        Some(new_id)
    }

    /// Marks `id` as crashed with a reason string (returns `false` for unknown/destroyed tabs).
    pub fn set_tab_crashed(&mut self, id: ServoTabId, reason: &str) -> bool {
        self.apply_event(&ServoTabEvent::Crashed {
            tab_id: id,
            reason: reason.to_owned(),
        })
    }

    /// Resets a crashed tab so the caller can reload its last URL cleanly.
    pub fn prepare_crash_recovery(&mut self, id: ServoTabId) -> Option<String> {
        if self.is_destroyed(id) {
            return None;
        }
        let tab = self.get_mut(id)?;
        if tab.frame_state != FrameLifecycleState::Crashed {
            return None;
        }
        tab.frame_state = FrameLifecycleState::Idle;
        tab.nav.load_status = TabLoadStatus::Idle;
        tab.nav.last_error = None;
        tab.navigation_generation = tab.navigation_generation.saturating_add(1);
        Some(tab.nav.url.clone())
    }

    /// Activates the tab at `index`, returning its ID if valid.
    pub fn select_index(&mut self, index: usize) -> Option<ServoTabId> {
        if index >= self.tabs.len() {
            return None;
        }
        self.set_active_index(index);
        Some(self.tabs[index].id)
    }

    /// Activates the tab with `id`, returning `true` if found.
    pub fn select_tab(&mut self, id: ServoTabId) -> bool {
        if let Some(idx) = self.tabs.iter().position(|t| t.id == id) {
            self.set_active_index(idx);
            true
        } else {
            false
        }
    }

    /// Cycles to the next or previous tab (wrapping around).
    pub fn cycle_tab(&mut self, forward: bool) -> Option<ServoTabId> {
        let len = self.tabs.len();
        if len == 0 {
            return None;
        }
        let next = if forward {
            (self.active_index + 1) % len
        } else {
            (self.active_index + len - 1) % len
        };
        self.set_active_index(next);
        Some(self.tabs[next].id)
    }

    fn set_active_index(&mut self, idx: usize) {
        self.active_index = idx;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            tab.visible = i == idx;
        }
    }

    /// Returns the currently active tab ID, if any tab is open.
    pub fn active_tab_id(&self) -> Option<ServoTabId> {
        self.tabs.get(self.active_index).map(|t| t.id)
    }

    /// Returns the active tab index.
    pub const fn active_index(&self) -> usize {
        self.active_index
    }

    /// Returns the active tab reference.
    pub fn active_tab(&self) -> Option<&ServoTab> {
        self.tabs.get(self.active_index)
    }

    /// Looks up a live tab by ID.
    pub fn get(&self, id: ServoTabId) -> Option<&ServoTab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    /// Looks up a live mutable tab by ID.
    pub fn get_mut(&mut self, id: ServoTabId) -> Option<&mut ServoTab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    /// Ordered slice of all live tabs.
    pub fn tabs(&self) -> &[ServoTab] {
        &self.tabs
    }

    /// Number of live tabs.
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    /// True if zero tabs are open.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    fn record_destroyed(&mut self, id: ServoTabId) {
        if self.destroyed_ids.insert(id) {
            self.destroyed_order.push_back(id);
            while self.destroyed_order.len() > MAX_DESTROYED_TAB_TOMBSTONES {
                if let Some(oldest) = self.destroyed_order.pop_front() {
                    self.destroyed_ids.remove(&oldest);
                }
            }
        }
    }

    /// True if `id` was previously closed and must ignore stale engine callbacks.
    pub fn is_destroyed(&self, id: ServoTabId) -> bool {
        self.destroyed_ids.contains(&id)
    }

    /// Total tabs ever created in this session.
    pub const fn total_created(&self) -> u64 {
        self.total_created
    }

    /// Total tabs closed in this session.
    pub const fn total_closed(&self) -> u64 {
        self.total_closed
    }

    /// Number of blocked requests recorded for `id` on its current top-level navigation.
    pub fn tab_blocked_count(&self, id: ServoTabId) -> u64 {
        self.blocked_counts.get(&id).copied().unwrap_or(0)
    }

    /// Resets the blocked-request counter for `id` to zero.
    pub fn reset_tab_blocked_count(&mut self, id: ServoTabId) {
        self.blocked_counts.remove(&id);
    }

    /// Advances the navigation generation for `id` and resets its frame state to `Navigating`.
    ///
    /// Returns the new generation number, or `None` if the tab does not exist or is destroyed.
    pub fn begin_navigation(&mut self, id: ServoTabId) -> Option<u64> {
        if self.is_destroyed(id) {
            return None;
        }
        self.blocked_counts.remove(&id);
        self.favicons.remove(&id);
        let tab = self.get_mut(id)?;
        tab.navigation_generation = tab.navigation_generation.saturating_add(1);
        tab.frame_state = FrameLifecycleState::Navigating;
        Some(tab.navigation_generation)
    }

    /// Marks the active frame of `id` as presented when a frame for its current generation is committed.
    pub fn mark_frame_presented(&mut self, id: ServoTabId) {
        if let Some(tab) = self.get_mut(id) {
            if tab.frame_ready_generation >= tab.navigation_generation
                && tab.committed_frames > 0
                && !matches!(
                    tab.frame_state,
                    FrameLifecycleState::Crashed | FrameLifecycleState::TimedOut
                )
            {
                tab.frame_state = FrameLifecycleState::Presented;
            }
        }
    }

    /// Marks `id` as timed out waiting for a committed frame.
    pub fn mark_frame_timed_out(&mut self, id: ServoTabId) {
        if let Some(tab) = self.get_mut(id) {
            if !matches!(tab.frame_state, FrameLifecycleState::Crashed) {
                tab.frame_state = FrameLifecycleState::TimedOut;
            }
        }
    }

    /// Applies a [`ServoTabEvent`] to the matching live tab.
    ///
    /// Returns `false` if the event targeted a destroyed or unknown tab (stale-event guard).
    #[allow(clippy::too_many_lines)]
    pub fn apply_event(&mut self, event: &ServoTabEvent) -> bool {
        let target_id = match event {
            ServoTabEvent::UrlChanged { tab_id, .. }
            | ServoTabEvent::TitleChanged { tab_id, .. }
            | ServoTabEvent::LoadStatusChanged { tab_id, .. }
            | ServoTabEvent::HistoryChanged { tab_id, .. }
            | ServoTabEvent::FrameReady { tab_id }
            | ServoTabEvent::NavigationDenied { tab_id, .. }
            | ServoTabEvent::Closed { tab_id }
            | ServoTabEvent::Crashed { tab_id, .. }
            | ServoTabEvent::ConsoleMessage { tab_id, .. }
            | ServoTabEvent::DownloadUnsupported { tab_id, .. }
            | ServoTabEvent::ShieldsBlocked { tab_id, .. }
            | ServoTabEvent::NetworkEvent { tab_id, .. }
            | ServoTabEvent::FullscreenChanged { tab_id, .. }
            | ServoTabEvent::ImeControlChanged { tab_id, .. }
            | ServoTabEvent::HoverUrlChanged { tab_id, .. }
            | ServoTabEvent::AnimatingChanged { tab_id, .. }
            | ServoTabEvent::ContextMenuRequested { tab_id, .. }
            | ServoTabEvent::SelectRequested { tab_id, .. }
            | ServoTabEvent::SimpleDialogRequested { tab_id, .. }
            | ServoTabEvent::FilePickerRequested { tab_id, .. }
            | ServoTabEvent::ColorPickerRequested { tab_id, .. }
            | ServoTabEvent::TooltipChanged { tab_id, .. }
            | ServoTabEvent::EmbedderControlHidden { tab_id, .. } => *tab_id,
            ServoTabEvent::NewTabRequested { parent_tab_id, .. } => *parent_tab_id,
            ServoTabEvent::DevToolsServerStarted { .. } => return true,
        };
        if self.is_destroyed(target_id) {
            return false;
        }
        let mut reset_blocked = false;
        let mut inc_blocked = false;
        {
            let Some(tab) = self.get_mut(target_id) else {
                return false;
            };
            match event {
                ServoTabEvent::UrlChanged { url, .. } => {
                    let prev_host = extract_url_host(&tab.nav.url);
                    let next_host = extract_url_host(url);
                    let is_internal = url.eq_ignore_ascii_case(NEW_TAB_URL);
                    if is_internal || prev_host != next_host {
                        reset_blocked = true;
                    }
                    tab.nav.is_internal_page = is_internal;
                    tab.nav.url.clone_from(url);
                }
                ServoTabEvent::TitleChanged { title, .. } => {
                    tab.nav.title = title.clone().unwrap_or_default();
                }
                ServoTabEvent::LoadStatusChanged { status, .. } => {
                    match status {
                        TabLoadStatus::Failed(ref msg) => {
                            tab.nav.last_error = Some(msg.clone());
                            if tab.frame_state != FrameLifecycleState::Crashed {
                                tab.frame_state = FrameLifecycleState::Idle;
                            }
                        }
                        TabLoadStatus::Started => {
                            tab.nav.last_error = None;
                            if tab.frame_state != FrameLifecycleState::Navigating {
                                tab.navigation_generation =
                                    tab.navigation_generation.saturating_add(1);
                                tab.frame_state = FrameLifecycleState::Navigating;
                            }
                        }
                        TabLoadStatus::HeadParsed => {
                            if tab.frame_state != FrameLifecycleState::Crashed {
                                tab.frame_state = FrameLifecycleState::Navigating;
                            }
                        }
                        TabLoadStatus::Complete => {
                            if tab.frame_state != FrameLifecycleState::Crashed {
                                if tab.frame_ready_generation >= tab.navigation_generation
                                    && tab.committed_frames > 0
                                {
                                    tab.frame_state = FrameLifecycleState::FrameCommitted;
                                } else {
                                    tab.frame_state = FrameLifecycleState::WaitingForPaint;
                                }
                            }
                        }
                        TabLoadStatus::Idle => {}
                    }
                    tab.nav.load_status = status.clone();
                }
                ServoTabEvent::HistoryChanged {
                    entries, current, ..
                } => {
                    tab.nav.can_go_back = *current > 0 && !entries.is_empty();
                    tab.nav.can_go_forward = *current + 1 < entries.len();
                    tab.nav.history_entries.clone_from(entries);
                    tab.nav.history_index = *current;
                }
                ServoTabEvent::NavigationDenied { url, reason, .. } => {
                    tab.nav.last_error = Some(format!("blocked '{url}': {reason}"));
                    tab.nav.load_status = TabLoadStatus::Failed(reason.clone());
                    tab.frame_state = FrameLifecycleState::Idle;
                }
                ServoTabEvent::Crashed { reason, .. } => {
                    tab.crash_count += 1;
                    tab.nav.last_error = Some(format!("renderer crashed: {reason}"));
                    tab.nav.load_status = TabLoadStatus::Failed(reason.clone());
                    tab.frame_state = FrameLifecycleState::Crashed;
                }
                ServoTabEvent::FrameReady { .. } => {
                    tab.committed_frames = tab.committed_frames.saturating_add(1);
                    tab.frame_ready_generation = tab.navigation_generation;
                    if tab.frame_state != FrameLifecycleState::Crashed {
                        tab.frame_state = FrameLifecycleState::FrameCommitted;
                    }
                }
                ServoTabEvent::ShieldsBlocked { .. } => {
                    inc_blocked = true;
                }
                ServoTabEvent::NewTabRequested { .. }
                | ServoTabEvent::Closed { .. }
                | ServoTabEvent::ConsoleMessage { .. }
                | ServoTabEvent::DownloadUnsupported { .. }
                | ServoTabEvent::NetworkEvent { .. }
                | ServoTabEvent::FullscreenChanged { .. }
                | ServoTabEvent::ImeControlChanged { .. }
                | ServoTabEvent::HoverUrlChanged { .. }
                | ServoTabEvent::AnimatingChanged { .. }
                | ServoTabEvent::ContextMenuRequested { .. }
                | ServoTabEvent::SelectRequested { .. }
                | ServoTabEvent::SimpleDialogRequested { .. }
                | ServoTabEvent::FilePickerRequested { .. }
                | ServoTabEvent::ColorPickerRequested { .. }
                | ServoTabEvent::TooltipChanged { .. }
                | ServoTabEvent::EmbedderControlHidden { .. }
                | ServoTabEvent::DevToolsServerStarted { .. } => {}
            }
        }
        if reset_blocked {
            self.blocked_counts.remove(&target_id);
        }
        if inc_blocked {
            let entry = self.blocked_counts.entry(target_id).or_insert(0);
            *entry = entry.saturating_add(1);
        }
        true
    }

    #[cfg(feature = "servo-engine")]
    pub(crate) fn set_favicon(&mut self, id: ServoTabId, image: Option<TabIcon>) {
        if let Some(image) = image.filter(|_| self.get(id).is_some()) {
            self.favicons.insert(id, image);
        } else {
            self.favicons.remove(&id);
        }
    }

    /// Creates a new tab group with the given name and optional color, returning its ID.
    pub fn create_group(&mut self, name: &str, color_rgb: Option<(u8, u8, u8)>) -> u64 {
        let id = self.next_group_id;
        self.next_group_id = self.next_group_id.saturating_add(1);
        let fallback = TAB_GROUP_COLORS[(id as usize - 1) % TAB_GROUP_COLORS.len()];
        let safe_name: String = if name.trim().is_empty() {
            format!("Group {id}")
        } else {
            name.trim().chars().take(32).collect()
        };
        self.groups.insert(
            id,
            TabGroupMeta {
                id,
                name: safe_name,
                color_rgb: color_rgb.unwrap_or(fallback),
                collapsed: false,
            },
        );
        id
    }

    /// Renames an existing tab group.
    pub fn rename_group(&mut self, group_id: u64, new_name: &str) -> bool {
        let Some(g) = self.groups.get_mut(&group_id) else {
            return false;
        };
        if !new_name.trim().is_empty() {
            g.name = new_name.trim().chars().take(32).collect();
        }
        true
    }

    /// Updates a group's accent color.
    pub fn set_group_color(&mut self, group_id: u64, rgb: (u8, u8, u8)) -> bool {
        let Some(g) = self.groups.get_mut(&group_id) else {
            return false;
        };
        g.color_rgb = rgb;
        true
    }

    /// Toggles collapsed state of a group; returns the new collapsed boolean.
    pub fn toggle_group_collapsed(&mut self, group_id: u64) -> Option<bool> {
        let g = self.groups.get_mut(&group_id)?;
        g.collapsed = !g.collapsed;
        Some(g.collapsed)
    }

    /// Assigns tab `tab_id` to `group_id` (`None` removes it from any group).
    pub fn assign_tab_group(&mut self, tab_id: ServoTabId, group_id: Option<u64>) -> bool {
        if let Some(gid) = group_id {
            if !self.groups.contains_key(&gid) {
                return false;
            }
        }
        let Some(tab) = self.get_mut(tab_id) else {
            return false;
        };
        tab.group_id = group_id;
        true
    }

    /// Returns metadata for a tab group.
    pub fn group(&self, group_id: u64) -> Option<&TabGroupMeta> {
        self.groups.get(&group_id)
    }

    /// Returns all defined tab groups sorted by ID.
    pub fn groups(&self) -> Vec<&TabGroupMeta> {
        let mut out: Vec<_> = self.groups.values().collect();
        out.sort_by_key(|g| g.id);
        out
    }

    /// Toggles the mute flag on tab `tab_id`, returning the new state.
    pub fn toggle_mute(&mut self, tab_id: ServoTabId) -> Option<bool> {
        let tab = self.get_mut(tab_id)?;
        tab.muted = !tab.muted;
        Some(tab.muted)
    }

    /// Synchronizes all live tab metadata into Helix's [`BrowserChromeState`].
    pub fn sync_chrome(&self, chrome: &mut BrowserChromeState) {
        // Reuse title and URL storage across event-loop polls, especially during media playback.
        chrome.tabs.resize_with(self.tabs.len(), TabUiInfo::default);
        for (index, (ui, tab)) in chrome.tabs.iter_mut().zip(&self.tabs).enumerate() {
            ui.id = tab.id.0;
            ui.is_new_tab = tab.nav.is_internal_page;
            let title = if ui.is_new_tab {
                NEW_TAB_TITLE
            } else if tab.nav.title.is_empty() {
                &tab.nav.url
            } else {
                &tab.nav.title
            };
            if ui.title != title {
                title.clone_into(&mut ui.title);
            }
            if ui.url != tab.nav.url {
                ui.url.clone_from(&tab.nav.url);
            }
            ui.is_loading = tab.nav.load_status.is_loading();
            ui.pinned = index < self.pinned;
            ui.is_private = tab.is_private;
            ui.crashed = tab.frame_state == FrameLifecycleState::Crashed;
            ui.muted = tab.muted;
            ui.group_id = tab.group_id;
            ui.group_color = tab
                .group_id
                .and_then(|gid| self.groups.get(&gid))
                .map(|g| g.color_rgb);
            ui.favicon = self.favicons.get(&tab.id).cloned();
        }

        chrome.active_tab = self.active_index.min(chrome.tabs.len().saturating_sub(1));
        if let Some(active) = self.active_tab() {
            chrome.is_new_tab = active.nav.is_internal_page;
            chrome.is_loading = active.nav.load_status.is_loading();
            chrome.can_go_back = active.nav.can_go_back;
            chrome.can_go_forward = active.nav.can_go_forward;
            chrome.is_https = active.nav.url.starts_with("https://");
            chrome.active_tab_is_private = active.is_private;
            chrome.active_tab_crashed = active.frame_state == FrameLifecycleState::Crashed;
            chrome.navigation_error = active.nav.last_error.is_some();
            let url_changed = chrome.active_url != active.nav.url;
            if url_changed {
                chrome.active_url.clone_from(&active.nav.url);
                chrome.shields_panel.site_host = url::Url::parse(&active.nav.url)
                    .ok()
                    .filter(|url| matches!(url.scheme(), "http" | "https"))
                    .and_then(|url| url.host_str().map(str::to_owned))
                    .unwrap_or_default();
            }
            chrome.shields_panel.site_blocked_count = self.tab_blocked_count(active.id);
            if !chrome.address_focused && (url_changed || chrome.address_text != active.nav.url) {
                chrome.set_url(&active.nav.url, true);
            }
            if url_changed
                || chrome.active_title != active.nav.title
                || chrome.window_title.is_empty()
            {
                chrome.active_title.clone_from(&active.nav.title);
                let display_title = if chrome.is_new_tab {
                    NEW_TAB_TITLE
                } else if active.nav.title.is_empty() {
                    "Helix Browser"
                } else {
                    active.nav.title.as_str()
                };
                chrome.window_title = format!("{display_title} — Helix");
            }
        }
    }

    /// Produces final summaries for all open tabs.
    pub fn summaries(&self) -> Vec<TabRunSummary> {
        self.tabs
            .iter()
            .map(|t| TabRunSummary {
                id: t.id,
                url: t.nav.url.clone(),
                title: t.nav.title.clone(),
                status: t.nav.load_status.label().to_owned(),
                frame_state: t.frame_state.label().to_owned(),
                navigation_generation: t.navigation_generation,
                committed_frames: t.committed_frames,
                can_go_back: t.nav.can_go_back,
                can_go_forward: t.nav.can_go_forward,
                history_len: t.nav.history_entries.len(),
                first_render_ms: t.first_render_ms,
                last_error: t.nav.last_error.clone(),
            })
            .collect()
    }
}

/// Extracts a lowercase host (without port or userinfo) for HTTP(S) URLs, or empty for internal URLs.
fn extract_url_host(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case(NEW_TAB_URL)
        || trimmed.starts_with("helix:")
        || trimmed.starts_with("about:")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("blob:")
    {
        return String::new();
    }
    let after_scheme = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split_once(']').map_or(host_port, |(ipv6, _)| ipv6)
    } else {
        host_port.split_once(':').map_or(host_port, |(h, _)| h)
    };
    host.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_drag_restore_and_close_do_not_change_tab_identity() {
        let mut tabs = TabRegistry::new();
        let first = tabs.create_tab("https://first.example/", true);
        let second = tabs.create_tab("https://second.example/", false);
        let third = tabs.create_tab("https://third.example/", false);
        assert!(tabs.toggle_pin(third));
        assert!(tabs.toggle_pin(second));
        assert_eq!(tabs.active_tab_id(), Some(first));
        assert_eq!(tabs.active_index(), 2);
        assert!(tabs.reorder_tab(0, 2));
        assert_eq!(tabs.tabs()[1].id, third);
        assert_eq!(tabs.pinned_count(), 2);
        assert!(tabs.reorder_tab(2, 0));
        assert_eq!(tabs.active_index(), 2);
        tabs.close_tab(third);
        assert_eq!(tabs.pinned_count(), 1);
        assert!(!tabs.toggle_pin(third));
        let restored = tabs.restore_last_closed_tab().expect("closed tab restored");
        assert_ne!(restored, third);
        let mut state = BrowserChromeState::default();
        tabs.sync_chrome(&mut state);
        assert!(state.tabs[0].pinned);
        assert!(!state.tabs[1].pinned);
        assert_eq!(state.active_tab, 1);
        assert!(tabs.toggle_pin(second));
        assert_eq!(tabs.pinned_count(), 0);
        assert_eq!(tabs.active_tab_id(), Some(restored));
    }

    #[test]
    fn manages_1_2_5_10_tabs_independently() {
        for count in [1_usize, 2, 5, 10] {
            let mut reg = TabRegistry::new();
            let mut ids = Vec::new();
            for i in 0..count {
                let id = reg.create_tab(&format!("https://example.com/p{i}"), true);
                ids.push(id);
                assert!(reg.apply_event(&ServoTabEvent::TitleChanged {
                    tab_id: id,
                    title: Some(format!("Title {i}")),
                }));
            }
            assert_eq!(reg.len(), count);
            for (i, id) in ids.iter().enumerate() {
                assert_eq!(reg.get(*id).unwrap().nav.title, format!("Title {i}"));
            }
        }
    }

    #[test]
    fn suppresses_stale_events_after_close_and_handles_close_all() {
        let mut reg = TabRegistry::new();
        let a = reg.create_tab("https://a.example/", true);
        let b = reg.create_tab("https://b.example/", true);
        let c = reg.create_tab("https://c.example/", false);

        // Close background tab `c`.
        let (ok, active) = reg.close_tab(c);
        assert!(ok);
        assert_eq!(active, Some(b));
        assert!(!reg.apply_event(&ServoTabEvent::TitleChanged {
            tab_id: c,
            title: Some(String::from("STALE")),
        }));

        // Close active tab `b`.
        let (ok, active) = reg.close_tab(b);
        assert!(ok);
        assert_eq!(active, Some(a));
        assert!(reg.is_destroyed(b));
        assert!(!reg.apply_event(&ServoTabEvent::UrlChanged {
            tab_id: b,
            url: String::from("https://stale.example/"),
        }));

        // Close last remaining tab `a`.
        let (ok, active) = reg.close_tab(a);
        assert!(ok);
        assert_eq!(active, None);
        assert!(reg.is_empty());
        assert_eq!(reg.total_created(), 3);
        assert_eq!(reg.total_closed(), 3);
    }

    #[test]
    fn independent_history_tracking_per_tab() {
        let mut reg = TabRegistry::new();
        let a = reg.create_tab("https://a.example/", true);
        let b = reg.create_tab("https://b.example/", true);
        reg.apply_event(&ServoTabEvent::HistoryChanged {
            tab_id: a,
            entries: vec![
                String::from("https://a.example/"),
                String::from("https://a.example/2"),
            ],
            current: 1,
        });
        assert!(reg.get(a).unwrap().nav.can_go_back);
        assert!(!reg.get(a).unwrap().nav.can_go_forward);
        assert!(!reg.get(b).unwrap().nav.can_go_back);
    }
}
