//! Core DOM `Event` state, flags, and propagation controls.

use std::fmt;

/// Current propagation phase of an [`Event`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum EventPhase {
    /// Event is not currently being dispatched.
    #[default]
    None = 0,
    /// Descending from root toward the target.
    Capturing = 1,
    /// Executing on the target node itself.
    AtTarget = 2,
    /// Ascending from the target back toward the root.
    Bubbling = 3,
}

/// Initialization options for constructing an [`Event`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct EventInit {
    /// Whether the event bubbles up through ancestor targets after the target phase.
    pub bubbles: bool,
    /// Whether `prevent_default()` may cancel the event's default action.
    pub cancelable: bool,
    /// Whether the event crosses shadow tree boundaries (reserved for Shadow DOM).
    pub composed: bool,
}

/// Errors returned by [`crate::dispatch_event`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EventError {
    /// Attempted to re-dispatch an event that is already active on a call stack.
    AlreadyDispatching,
    /// Dispatch path must contain at least the target node.
    EmptyPath,
}

impl fmt::Display for EventError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyDispatching => f.write_str("event is already being dispatched"),
            Self::EmptyPath => f.write_str("event dispatch path must not be empty"),
        }
    }
}

impl std::error::Error for EventError {}

/// A DOM event instance parameterized by target handle type `T`.
#[allow(clippy::struct_excessive_bools, clippy::struct_field_names)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event<T: Copy + Eq + fmt::Debug> {
    event_type: String,
    detail: Option<String>,
    bubbles: bool,
    cancelable: bool,
    composed: bool,
    is_trusted: bool,
    phase: EventPhase,
    target: Option<T>,
    current_target: Option<T>,
    canceled: bool,
    stop_propagation: bool,
    stop_immediate_propagation: bool,
    pub(crate) dispatched: bool,
    pub(crate) in_passive_listener: bool,
    passive_prevent_default_ignored: bool,
}

impl<T: Copy + Eq + fmt::Debug> Event<T> {
    /// Creates an untrusted synthetic event.
    pub fn new(event_type: impl Into<String>, init: EventInit) -> Self {
        Self::build(event_type.into(), init, false)
    }

    /// Creates a user-agent-trusted event.
    pub fn new_trusted(event_type: impl Into<String>, init: EventInit) -> Self {
        Self::build(event_type.into(), init, true)
    }

    fn build(event_type: String, init: EventInit, is_trusted: bool) -> Self {
        Self {
            event_type,
            detail: None,
            bubbles: init.bubbles,
            cancelable: init.cancelable,
            composed: init.composed,
            is_trusted,
            phase: EventPhase::None,
            target: None,
            current_target: None,
            canceled: false,
            stop_propagation: false,
            stop_immediate_propagation: false,
            dispatched: false,
            in_passive_listener: false,
            passive_prevent_default_ignored: false,
        }
    }

    /// Attaches an optional custom detail payload string.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Event type name (e.g. `"click"`).
    pub fn event_type(&self) -> &str {
        &self.event_type
    }

    /// Optional custom detail payload.
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// Whether this event bubbles.
    pub fn bubbles(&self) -> bool {
        self.bubbles
    }

    /// Whether this event is cancelable.
    pub fn cancelable(&self) -> bool {
        self.cancelable
    }

    /// Whether this event is composed across shadow boundaries.
    pub fn composed(&self) -> bool {
        self.composed
    }

    /// Whether this event was originated by the user agent.
    pub fn is_trusted(&self) -> bool {
        self.is_trusted
    }

    /// Current propagation phase.
    pub fn event_phase(&self) -> EventPhase {
        self.phase
    }

    /// Original target node of the event.
    pub fn target(&self) -> Option<T> {
        self.target
    }

    /// Node whose listeners are currently being invoked.
    pub fn current_target(&self) -> Option<T> {
        self.current_target
    }

    /// Whether `prevent_default()` successfully canceled the event.
    pub fn default_prevented(&self) -> bool {
        self.canceled
    }

    /// Whether `stop_propagation()` has been called.
    pub fn propagation_stopped(&self) -> bool {
        self.stop_propagation
    }

    /// Whether `stop_immediate_propagation()` has been called.
    pub fn immediate_propagation_stopped(&self) -> bool {
        self.stop_immediate_propagation
    }

    /// Whether a passive listener attempted to call `prevent_default()` and was ignored.
    pub fn passive_prevent_default_ignored(&self) -> bool {
        self.passive_prevent_default_ignored
    }

    /// Prevents further propagation to subsequent targets along the event path.
    pub fn stop_propagation(&mut self) {
        self.stop_propagation = true;
    }

    /// Prevents further propagation and immediately skips remaining listeners on the current target.
    pub fn stop_immediate_propagation(&mut self) {
        self.stop_propagation = true;
        self.stop_immediate_propagation = true;
    }

    /// Cancels the event's default action if cancelable and not inside a passive listener.
    pub fn prevent_default(&mut self) {
        if !self.cancelable {
            return;
        }
        if self.in_passive_listener {
            self.passive_prevent_default_ignored = true;
            return;
        }
        self.canceled = true;
    }

    pub(crate) fn set_phase(&mut self, phase: EventPhase) {
        self.phase = phase;
    }

    pub(crate) fn set_target(&mut self, target: Option<T>) {
        self.target = target;
    }

    pub(crate) fn set_current_target(&mut self, target: Option<T>) {
        self.current_target = target;
    }

    pub(crate) fn clear_propagation_flags(&mut self) {
        self.stop_propagation = false;
        self.stop_immediate_propagation = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prevent_default_respects_cancelable_and_passive() {
        let mut non_cancel: Event<u32> = Event::new("load", EventInit::default());
        non_cancel.prevent_default();
        assert!(!non_cancel.default_prevented());

        let mut cancel: Event<u32> = Event::new(
            "click",
            EventInit {
                bubbles: true,
                cancelable: true,
                composed: false,
            },
        );
        cancel.in_passive_listener = true;
        cancel.prevent_default();
        assert!(!cancel.default_prevented());
        assert!(cancel.passive_prevent_default_ignored());

        cancel.in_passive_listener = false;
        cancel.prevent_default();
        assert!(cancel.default_prevented());
    }

    #[test]
    fn stop_immediate_sets_both_propagation_flags() {
        let mut ev: Event<u32> = Event::new("x", EventInit::default());
        ev.stop_immediate_propagation();
        assert!(ev.propagation_stopped());
        assert!(ev.immediate_propagation_stopped());
    }
}
