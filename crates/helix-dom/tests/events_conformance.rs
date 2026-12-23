//! WPT-aligned DOM Events conformance tests executed against real `helix-dom` trees.

use helix_dom::{Document, NodeId};
use helix_events::{AddEventListenerOptions, Event, EventError, EventInit, EventPhase, ListenerId};

fn build_four_level_tree() -> (Document, NodeId, NodeId, NodeId, NodeId) {
    let mut doc = Document::new();
    let html = doc.create_element("html").unwrap();
    let body = doc.create_element("body").unwrap();
    let div = doc.create_element("div").unwrap();
    let btn = doc.create_element("button").unwrap();
    doc.append_child(doc.root(), html).unwrap();
    doc.append_child(html, body).unwrap();
    doc.append_child(body, div).unwrap();
    doc.append_child(div, btn).unwrap();
    (doc, html, body, div, btn)
}

fn cap_opts() -> AddEventListenerOptions {
    AddEventListenerOptions {
        capture: true,
        once: false,
        passive: false,
    }
}

fn bub_init() -> EventInit {
    EventInit {
        bubbles: true,
        cancelable: true,
        composed: false,
    }
}

#[test]
fn capture_target_bubble_ordering_and_target_registration_order() {
    let (mut doc, html, body, div, btn) = build_four_level_tree();
    let root = doc.root();
    doc.add_event_listener(root, "click", ListenerId(1), cap_opts());
    doc.add_event_listener(html, "click", ListenerId(2), cap_opts());
    doc.add_event_listener(body, "click", ListenerId(3), cap_opts());
    doc.add_event_listener(div, "click", ListenerId(4), cap_opts());
    // Target: bubble registered BEFORE capture -> fires in registration order!
    doc.add_event_listener(
        btn,
        "click",
        ListenerId(5),
        AddEventListenerOptions::default(),
    );
    doc.add_event_listener(btn, "click", ListenerId(6), cap_opts());
    doc.add_event_listener(
        div,
        "click",
        ListenerId(7),
        AddEventListenerOptions::default(),
    );
    doc.add_event_listener(
        body,
        "click",
        ListenerId(8),
        AddEventListenerOptions::default(),
    );
    doc.add_event_listener(
        root,
        "click",
        ListenerId(9),
        AddEventListenerOptions::default(),
    );

    let mut log = Vec::new();
    let mut ev = Event::new("click", bub_init());
    let ok = doc
        .dispatch_event(btn, &mut ev, |_d, e, id| {
            log.push((e.event_phase(), e.current_target().unwrap(), id.0));
        })
        .unwrap();
    assert!(ok);
    assert_eq!(ev.event_phase(), EventPhase::None);
    assert_eq!(ev.current_target(), None);
    assert_eq!(ev.target(), Some(btn));
    assert_eq!(
        log,
        vec![
            (EventPhase::Capturing, root, 1),
            (EventPhase::Capturing, html, 2),
            (EventPhase::Capturing, body, 3),
            (EventPhase::Capturing, div, 4),
            (EventPhase::AtTarget, btn, 5),
            (EventPhase::AtTarget, btn, 6),
            (EventPhase::Bubbling, div, 7),
            (EventPhase::Bubbling, body, 8),
            (EventPhase::Bubbling, root, 9),
        ]
    );
}

#[test]
fn non_bubbling_event_skips_bubble_phase() {
    let (mut doc, _html, _body, div, btn) = build_four_level_tree();
    doc.add_event_listener(div, "focus", ListenerId(1), cap_opts());
    doc.add_event_listener(
        btn,
        "focus",
        ListenerId(2),
        AddEventListenerOptions::default(),
    );
    doc.add_event_listener(
        div,
        "focus",
        ListenerId(3),
        AddEventListenerOptions::default(),
    );

    let mut log = Vec::new();
    let mut ev = Event::new("focus", EventInit::default());
    doc.dispatch_event(btn, &mut ev, |_d, _e, id| log.push(id.0))
        .unwrap();
    assert_eq!(log, vec![1, 2]);
}

#[test]
fn stop_propagation_vs_stop_immediate_propagation() {
    let (mut doc, _html, _body, div, btn) = build_four_level_tree();
    doc.add_event_listener(
        btn,
        "click",
        ListenerId(1),
        AddEventListenerOptions::default(),
    );
    doc.add_event_listener(
        btn,
        "click",
        ListenerId(2),
        AddEventListenerOptions::default(),
    );
    doc.add_event_listener(
        div,
        "click",
        ListenerId(3),
        AddEventListenerOptions::default(),
    );

    let mut log = Vec::new();
    let mut ev = Event::new("click", bub_init());
    doc.dispatch_event(btn, &mut ev, |_d, e, id| {
        log.push(id.0);
        if id.0 == 1 {
            e.stop_propagation();
        }
    })
    .unwrap();
    assert_eq!(log, vec![1, 2]); // listener 2 still runs, parent div does not.

    log.clear();
    let mut ev2 = Event::new("click", bub_init());
    doc.dispatch_event(btn, &mut ev2, |_d, e, id| {
        log.push(id.0);
        if id.0 == 1 {
            e.stop_immediate_propagation();
        }
    })
    .unwrap();
    assert_eq!(log, vec![1]);
}

#[test]
fn prevent_default_passive_and_once_removed_before_invocation() {
    let (mut doc, _html, _body, _div, btn) = build_four_level_tree();
    doc.add_event_listener(
        btn,
        "wheel",
        ListenerId(1),
        AddEventListenerOptions {
            capture: false,
            once: true,
            passive: true,
        },
    );

    let mut seen_active_inside = true;
    let mut ev = Event::new("wheel", bub_init());
    let not_canceled = doc
        .dispatch_event(btn, &mut ev, |d, e, id| {
            seen_active_inside = d.has_event_listener(btn, "wheel", id, false);
            e.prevent_default();
        })
        .unwrap();
    assert!(not_canceled);
    assert!(!seen_active_inside); // removed BEFORE callback ran!
    assert!(!ev.default_prevented());
    assert!(ev.passive_prevent_default_ignored());

    // Non-passive listener CAN cancel.
    doc.add_event_listener(
        btn,
        "wheel",
        ListenerId(2),
        AddEventListenerOptions::default(),
    );
    let mut ev2 = Event::new("wheel", bub_init());
    let not_canceled2 = doc
        .dispatch_event(btn, &mut ev2, |_d, e, _id| e.prevent_default())
        .unwrap();
    assert!(!not_canceled2);
    assert!(ev2.default_prevented());
}

#[test]
fn dynamic_add_ignored_dynamic_remove_skipped_and_reentrant_rejected() {
    let (mut doc, _html, _body, _div, btn) = build_four_level_tree();
    doc.add_event_listener(btn, "x", ListenerId(1), AddEventListenerOptions::default());
    doc.add_event_listener(btn, "x", ListenerId(2), AddEventListenerOptions::default());

    let mut log = Vec::new();
    let mut ev = Event::new("x", bub_init());
    doc.dispatch_event(btn, &mut ev, |d, _e, id| {
        log.push(id.0);
        if id.0 == 1 {
            d.add_event_listener(btn, "x", ListenerId(3), AddEventListenerOptions::default());
            d.remove_event_listener(btn, "x", ListenerId(2), false);
        }
    })
    .unwrap();
    assert_eq!(log, vec![1]);

    // Verify listener 3 runs on next dispatch.
    log.clear();
    let mut ev2 = Event::new("x", bub_init());
    doc.dispatch_event(btn, &mut ev2, |_d, _e, id| log.push(id.0))
        .unwrap();
    assert_eq!(log, vec![1, 3]);

    // Re-entrant dispatch of an already-active event must fail cleanly.
    let mut active_err = None;
    let mut ev3 = Event::new("x", bub_init());
    doc.dispatch_event(btn, &mut ev3, |d, e, id| {
        if id.0 == 1 {
            active_err = d.dispatch_event(btn, e, |_, _, _| {}).err();
        }
    })
    .unwrap();
    assert_eq!(
        active_err,
        Some(helix_dom::DomError::EventError(
            EventError::AlreadyDispatching
        ))
    );
}

#[test]
fn disconnected_fragment_dispatch_stops_at_fragment_root() {
    let mut doc = Document::new();
    let frag = doc.create_document_fragment().unwrap();
    let child = doc.create_element("span").unwrap();
    doc.append_child(frag, child).unwrap();
    doc.add_event_listener(
        frag,
        "ping",
        ListenerId(10),
        AddEventListenerOptions::default(),
    );
    doc.add_event_listener(
        child,
        "ping",
        ListenerId(20),
        AddEventListenerOptions::default(),
    );

    let mut log = Vec::new();
    let mut ev = Event::new("ping", bub_init());
    doc.dispatch_event(child, &mut ev, |_d, _e, id| log.push(id.0))
        .unwrap();
    assert_eq!(log, vec![20, 10]);
}
