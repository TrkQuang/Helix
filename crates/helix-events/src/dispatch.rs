//! WHATWG DOM Standard §2.9 event dispatch algorithm.

use std::fmt;

use crate::event::{Event, EventError, EventPhase};
use crate::listener::{ListenerEntry, ListenerId};

/// Backing store queried and updated during [`dispatch_event`].
pub trait ListenerStore<T> {
    /// Returns a snapshot of listeners registered for `event_type` on `target` in order.
    fn snapshot_listeners(&self, target: T, event_type: &str) -> Vec<ListenerEntry>;

    /// Checks whether the listener is still registered (not removed during dispatch).
    fn is_listener_active(
        &self,
        target: T,
        event_type: &str,
        id: ListenerId,
        capture: bool,
    ) -> bool;

    /// Removes a `once` listener immediately before its callback executes.
    fn remove_once_listener(&mut self, target: T, event_type: &str, id: ListenerId, capture: bool);
}

/// Dispatches `event` along `path` ordered `[target, parent, ..., root]`.
///
/// Returns `Ok(true)` if the event was **not** canceled (`!event.default_prevented()`),
/// or `Ok(false)` if a non-passive listener called `prevent_default()` on a cancelable event.
///
/// # Errors
///
/// Returns [`EventError::EmptyPath`] if `path` is empty, or
/// [`EventError::AlreadyDispatching`] if `event` is currently active.
pub fn dispatch_event<T, S, F>(
    path: &[T],
    event: &mut Event<T>,
    store: &mut S,
    invoke: &mut F,
) -> Result<bool, EventError>
where
    T: Copy + Eq + fmt::Debug,
    S: ListenerStore<T>,
    F: FnMut(&mut S, &mut Event<T>, ListenerId),
{
    let Some(&target) = path.first() else {
        return Err(EventError::EmptyPath);
    };
    if event.dispatched {
        return Err(EventError::AlreadyDispatching);
    }

    event.dispatched = true;
    event.set_target(Some(target));
    event.clear_propagation_flags();

    // 1. Capture phase: ancestors from root down to parent.
    event.set_phase(EventPhase::Capturing);
    for &node in path[1..].iter().rev() {
        if event.propagation_stopped() {
            break;
        }
        invoke_on_target(node, true, false, event, store, invoke);
    }

    // 2. Target phase: all listeners in registration order regardless of capture flag.
    if !event.propagation_stopped() {
        event.set_phase(EventPhase::AtTarget);
        invoke_on_target(target, false, true, event, store, invoke);
    }

    // 3. Bubble phase: ancestors from parent up to root (if bubbles == true).
    if event.bubbles() && !event.propagation_stopped() {
        event.set_phase(EventPhase::Bubbling);
        for &node in &path[1..] {
            if event.propagation_stopped() {
                break;
            }
            invoke_on_target(node, false, false, event, store, invoke);
        }
    }

    // Cleanup state while preserving target and default_prevented.
    event.set_phase(EventPhase::None);
    event.set_current_target(None);
    event.clear_propagation_flags();
    event.dispatched = false;
    Ok(!event.default_prevented())
}

fn invoke_on_target<T, S, F>(
    node: T,
    capture_only: bool,
    at_target: bool,
    event: &mut Event<T>,
    store: &mut S,
    invoke: &mut F,
) where
    T: Copy + Eq + fmt::Debug,
    S: ListenerStore<T>,
    F: FnMut(&mut S, &mut Event<T>, ListenerId),
{
    let event_type = event.event_type().to_owned();
    let listeners = store.snapshot_listeners(node, &event_type);
    event.set_current_target(Some(node));

    for entry in listeners {
        if !at_target && entry.capture != capture_only {
            continue;
        }
        if !store.is_listener_active(node, &event_type, entry.id, entry.capture) {
            continue;
        }
        if entry.once {
            store.remove_once_listener(node, &event_type, entry.id, entry.capture);
        }
        event.in_passive_listener = entry.passive;
        invoke(store, event, entry.id);
        event.in_passive_listener = false;
        if event.immediate_propagation_stopped() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::event::EventInit;
    use crate::listener::{AddEventListenerOptions, EventTargetState};

    #[derive(Default)]
    struct TestStore(HashMap<u32, EventTargetState>);

    impl TestStore {
        fn add(&mut self, node: u32, ev: &str, id: u64, opts: AddEventListenerOptions) {
            self.0
                .entry(node)
                .or_default()
                .add_listener(ev, ListenerId(id), opts);
        }
    }

    impl ListenerStore<u32> for TestStore {
        fn snapshot_listeners(&self, target: u32, event_type: &str) -> Vec<ListenerEntry> {
            self.0
                .get(&target)
                .map_or_else(Vec::new, |s| s.snapshot_for(event_type))
        }

        fn is_listener_active(
            &self,
            target: u32,
            event_type: &str,
            id: ListenerId,
            capture: bool,
        ) -> bool {
            self.0
                .get(&target)
                .is_some_and(|s| s.contains(event_type, id, capture))
        }

        fn remove_once_listener(
            &mut self,
            target: u32,
            event_type: &str,
            id: ListenerId,
            capture: bool,
        ) {
            if let Some(s) = self.0.get_mut(&target) {
                s.remove_listener(event_type, id, capture);
            }
        }
    }

    #[test]
    fn dispatches_capture_target_bubble_and_once() {
        let mut store = TestStore::default();
        let cap = AddEventListenerOptions {
            capture: true,
            once: false,
            passive: false,
        };
        let bub = AddEventListenerOptions::default();
        let once = AddEventListenerOptions {
            capture: false,
            once: true,
            passive: false,
        };
        store.add(3, "click", 10, cap);
        store.add(2, "click", 20, cap);
        store.add(1, "click", 30, bub);
        store.add(1, "click", 31, cap);
        store.add(2, "click", 21, once);
        store.add(3, "click", 11, bub);

        let mut log = Vec::new();
        let mut ev = Event::new(
            "click",
            EventInit {
                bubbles: true,
                cancelable: true,
                composed: false,
            },
        );
        let ok = dispatch_event(&[1, 2, 3], &mut ev, &mut store, &mut |_s, e, id| {
            log.push((e.current_target().unwrap(), e.event_phase(), id.0));
        })
        .unwrap();
        assert!(ok);
        assert_eq!(
            log,
            vec![
                (3, EventPhase::Capturing, 10),
                (2, EventPhase::Capturing, 20),
                (1, EventPhase::AtTarget, 30),
                (1, EventPhase::AtTarget, 31),
                (2, EventPhase::Bubbling, 21),
                (3, EventPhase::Bubbling, 11),
            ]
        );

        // Second dispatch: `once` listener 21 must not run again.
        log.clear();
        let mut ev2 = Event::new(
            "click",
            EventInit {
                bubbles: true,
                cancelable: false,
                composed: false,
            },
        );
        dispatch_event(&[1, 2, 3], &mut ev2, &mut store, &mut |_s, e, id| {
            log.push((e.current_target().unwrap(), e.event_phase(), id.0));
        })
        .unwrap();
        assert!(!log.iter().any(|(_, _, id)| *id == 21));
    }

    #[test]
    fn rejects_empty_path() {
        let mut store = TestStore::default();
        let mut ev: Event<u32> = Event::new("x", EventInit::default());
        assert_eq!(
            dispatch_event(&[], &mut ev, &mut store, &mut |_, _, _| {}),
            Err(EventError::EmptyPath)
        );
    }
}
