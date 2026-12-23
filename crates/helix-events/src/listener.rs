//! Event listener registration and per-target storage.

/// Opaque callback identifier supplied by the host or script runtime.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ListenerId(pub u64);

/// Options controlling listener phase, lifetime, and passive cancellation behavior.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AddEventListenerOptions {
    /// Invoke during the capture phase instead of the bubble phase.
    pub capture: bool,
    /// Automatically remove this listener before its first invocation.
    pub once: bool,
    /// Disallow `prevent_default()` inside this listener.
    pub passive: bool,
}

/// A registered event listener entry stored on an [`EventTargetState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenerEntry {
    /// Event type name matched against `Event::event_type()`.
    pub event_type: String,
    /// Host callback identifier.
    pub id: ListenerId,
    /// Whether this listener runs during the capture phase.
    pub capture: bool,
    /// Whether this listener removes itself before firing once.
    pub once: bool,
    /// Whether `prevent_default()` is ignored while invoking this listener.
    pub passive: bool,
}

/// Per-target ordered listener table obeying WHATWG DOM §2.7 deduplication rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventTargetState {
    entries: Vec<ListenerEntry>,
}

impl EventTargetState {
    /// Creates an empty listener table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a listener unless `(event_type, id, capture)` is already registered.
    ///
    /// Returns `true` if inserted, `false` if deduplicated.
    pub fn add_listener(
        &mut self,
        event_type: &str,
        id: ListenerId,
        options: AddEventListenerOptions,
    ) -> bool {
        if self.contains(event_type, id, options.capture) {
            return false;
        }
        self.entries.push(ListenerEntry {
            event_type: event_type.to_owned(),
            id,
            capture: options.capture,
            once: options.once,
            passive: options.passive,
        });
        true
    }

    /// Removes the listener matching `(event_type, id, capture)`.
    pub fn remove_listener(&mut self, event_type: &str, id: ListenerId, capture: bool) -> bool {
        if let Some(pos) = self
            .entries
            .iter()
            .position(|e| e.event_type == event_type && e.id == id && e.capture == capture)
        {
            self.entries.remove(pos);
            true
        } else {
            false
        }
    }

    /// Returns `true` if a listener with `(event_type, id, capture)` is registered.
    pub fn contains(&self, event_type: &str, id: ListenerId, capture: bool) -> bool {
        self.entries
            .iter()
            .any(|e| e.event_type == event_type && e.id == id && e.capture == capture)
    }

    /// Returns a snapshot of matching listeners in registration order.
    pub fn snapshot_for(&self, event_type: &str) -> Vec<ListenerEntry> {
        self.entries
            .iter()
            .filter(|e| e.event_type == event_type)
            .cloned()
            .collect()
    }

    /// Number of registered listeners across all event types.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no listeners are registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_by_type_id_and_capture() {
        let mut target = EventTargetState::new();
        let id = ListenerId(1);
        assert!(target.add_listener("click", id, AddEventListenerOptions::default()));
        assert!(!target.add_listener("click", id, AddEventListenerOptions::default()));
        assert!(target.add_listener(
            "click",
            id,
            AddEventListenerOptions {
                capture: true,
                once: false,
                passive: false,
            }
        ));
        assert_eq!(target.len(), 2);
        assert!(target.remove_listener("click", id, false));
        assert!(!target.contains("click", id, false));
        assert!(target.contains("click", id, true));
    }
}
