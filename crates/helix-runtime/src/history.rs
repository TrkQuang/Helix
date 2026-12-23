//! Bounded session navigation history (`Back`, `Forward`, `Reload`).

use helix_network::HelixUrl;

/// Single visited page entry in [`SessionHistory`].
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    /// Canonical visited URL.
    pub url: HelixUrl,
    /// Last known document `<title>`.
    pub title: String,
    /// Saved horizontal document scroll offset (CSS px).
    pub scroll_x: f32,
    /// Saved vertical document scroll offset (CSS px).
    pub scroll_y: f32,
}

/// Linear browser session history stack with bounded capacity.
#[derive(Clone, Debug)]
pub struct SessionHistory {
    entries: Vec<HistoryEntry>,
    index: Option<usize>,
    max_entries: usize,
}

impl SessionHistory {
    /// Creates an empty history stack bounded to `max_entries` (minimum `1`).
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            index: None,
            max_entries: max_entries.max(1),
        }
    }

    /// Pushes a new navigation entry, truncating any forward entries.
    pub fn push(&mut self, url: HelixUrl, title: String) {
        if let Some(cur) = self.index {
            self.entries.truncate(cur + 1);
        }
        self.entries.push(HistoryEntry {
            url,
            title,
            scroll_x: 0.0,
            scroll_y: 0.0,
        });
        if self.entries.len() > self.max_entries {
            let excess = self.entries.len() - self.max_entries;
            self.entries.drain(0..excess);
        }
        self.index = Some(self.entries.len() - 1);
    }

    /// Returns the currently active history entry.
    pub fn current(&self) -> Option<&HistoryEntry> {
        self.index.and_then(|i| self.entries.get(i))
    }

    /// Returns `true` if `back()` can move to an older entry.
    pub fn can_go_back(&self) -> bool {
        self.index.is_some_and(|i| i > 0)
    }

    /// Returns `true` if `forward()` can move to a newer entry.
    pub fn can_go_forward(&self) -> bool {
        self.index.is_some_and(|i| i + 1 < self.entries.len())
    }

    /// Steps backward one entry and returns it.
    pub fn back(&mut self) -> Option<&HistoryEntry> {
        let cur = self.index?;
        if cur == 0 {
            return None;
        }
        self.index = Some(cur - 1);
        self.current()
    }

    /// Steps forward one entry and returns it.
    pub fn forward(&mut self) -> Option<&HistoryEntry> {
        let cur = self.index?;
        if cur + 1 >= self.entries.len() {
            return None;
        }
        self.index = Some(cur + 1);
        self.current()
    }

    /// Updates the title stored on the active entry.
    pub fn update_current_title(&mut self, title: String) {
        if let Some(i) = self.index {
            if let Some(e) = self.entries.get_mut(i) {
                e.title = title;
            }
        }
    }

    /// Updates the final URL stored on the active entry (e.g. after HTTP redirect).
    pub fn update_current_url(&mut self, url: HelixUrl) {
        if let Some(i) = self.index {
            if let Some(e) = self.entries.get_mut(i) {
                e.url = url;
            }
        }
    }

    /// Saves the active entry's scroll offsets.
    pub fn update_current_scroll(&mut self, x: f32, y: f32) {
        if let Some(i) = self.index {
            if let Some(e) = self.entries.get_mut(i) {
                e.scroll_x = x;
                e.scroll_y = y;
            }
        }
    }

    /// Returns all stored entries in chronological order (oldest first).
    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    /// Number of stored entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no entries exist.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_back_forward_truncate_and_cap() {
        let mut h = SessionHistory::new(3);
        let u = |s: &str| HelixUrl::parse(s).unwrap();
        h.push(u("http://a.test/"), String::from("A"));
        h.push(u("http://b.test/"), String::from("B"));
        h.push(u("http://c.test/"), String::from("C"));
        assert!(h.can_go_back());
        assert!(!h.can_go_forward());

        assert_eq!(h.back().unwrap().title, "B");
        assert!(h.can_go_forward());
        assert_eq!(h.forward().unwrap().title, "C");

        h.back();
        h.push(u("http://d.test/"), String::from("D"));
        assert!(!h.can_go_forward());
        assert_eq!(h.current().unwrap().title, "D");

        h.push(u("http://e.test/"), String::from("E"));
        assert_eq!(h.len(), 3);
        assert_eq!(h.back().unwrap().title, "D");
        assert_eq!(h.back().unwrap().title, "B");
        assert!(h.back().is_none());
    }
}
