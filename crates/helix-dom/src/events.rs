//! Integration between `Document` node trees and `helix-events` propagation engine.

use helix_events::{
    dispatch_event, AddEventListenerOptions, Event, ListenerEntry, ListenerId, ListenerStore,
};

use crate::document::Document;
use crate::error::DomError;
use crate::node::NodeId;

impl ListenerStore<NodeId> for Document {
    fn snapshot_listeners(&self, target: NodeId, event_type: &str) -> Vec<ListenerEntry> {
        self.listeners
            .get(&target)
            .map_or_else(Vec::new, |s| s.snapshot_for(event_type))
    }

    fn is_listener_active(
        &self,
        target: NodeId,
        event_type: &str,
        id: ListenerId,
        capture: bool,
    ) -> bool {
        self.listeners
            .get(&target)
            .is_some_and(|s| s.contains(event_type, id, capture))
    }

    fn remove_once_listener(
        &mut self,
        target: NodeId,
        event_type: &str,
        id: ListenerId,
        capture: bool,
    ) {
        if let Some(state) = self.listeners.get_mut(&target) {
            state.remove_listener(event_type, id, capture);
            if state.is_empty() {
                self.listeners.remove(&target);
            }
        }
    }
}

impl Document {
    /// Registers an event listener on `target`. Returns `false` if deduplicated.
    pub fn add_event_listener(
        &mut self,
        target: NodeId,
        event_type: &str,
        id: ListenerId,
        options: AddEventListenerOptions,
    ) -> bool {
        self.listeners
            .entry(target)
            .or_default()
            .add_listener(event_type, id, options)
    }

    /// Removes a listener matching `(event_type, id, capture)` from `target`.
    pub fn remove_event_listener(
        &mut self,
        target: NodeId,
        event_type: &str,
        id: ListenerId,
        capture: bool,
    ) -> bool {
        let Some(state) = self.listeners.get_mut(&target) else {
            return false;
        };
        let removed = state.remove_listener(event_type, id, capture);
        if state.is_empty() {
            self.listeners.remove(&target);
        }
        removed
    }

    /// Returns `true` if `target` currently has listener `(event_type, id, capture)` registered.
    pub fn has_event_listener(
        &self,
        target: NodeId,
        event_type: &str,
        id: ListenerId,
        capture: bool,
    ) -> bool {
        self.is_listener_active(target, event_type, id, capture)
    }

    /// Builds the event path `[target, parent, ..., root]` and dispatches `event`
    /// through capture, target, and bubble phases.
    ///
    /// Returns `Ok(true)` if the event was not canceled (`!default_prevented`).
    ///
    /// # Errors
    ///
    /// Returns [`DomError::InvalidNode`] if `target` is not live, or
    /// [`DomError::EventError`] if dispatch fails (e.g. re-entrant dispatch).
    pub fn dispatch_event<F>(
        &mut self,
        target: NodeId,
        event: &mut Event<NodeId>,
        mut invoke: F,
    ) -> Result<bool, DomError>
    where
        F: FnMut(&mut Document, &mut Event<NodeId>, ListenerId),
    {
        if self.node(target).is_none() {
            return Err(DomError::InvalidNode);
        }
        let mut path = vec![target];
        let mut cur = self.parent_node(target);
        while let Some(ancestor) = cur {
            path.push(ancestor);
            cur = self.parent_node(ancestor);
        }
        Ok(dispatch_event(&path, event, self, &mut invoke)?)
    }
}
