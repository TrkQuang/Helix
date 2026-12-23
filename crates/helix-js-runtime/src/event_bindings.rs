//! Step-based `helix-events` bridge exposing `Document` and `Window` listener tables to JS
//! without holding `RefCell` borrows or re-entering `QuickJS` `Context::with` during dispatch.

use std::rc::Rc;

use helix_dom::NodeId;
use helix_events::{AddEventListenerOptions, ListenerEntry, ListenerId};
use helix_js::{JsError, JsHostCallback, JsValue};
use helix_js_bindings::{arg_at, require_args, to_boolean, to_dom_string, DomExceptionName};

use crate::dom_bindings::node_desc_to_js;
use crate::dom_host::SharedDomHost;

/// Sentinel target key representing `window` in event bridge calls.
pub const WINDOW_TARGET_KEY: &str = "__window__";

/// Initialization payload describing a native browser event forwarded to JS listeners.
#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct NativeEventInit {
    /// Event type name (e.g. `"click"`, `"keydown"`, `"input"`, `"load"`).
    pub event_type: String,
    /// Whether the event bubbles.
    pub bubbles: bool,
    /// Whether the event is cancelable.
    pub cancelable: bool,
    /// Optional event category (`"mouse"`, `"keyboard"`, `"input"`, `"event"`).
    pub kind: &'static str,
    /// Pointer X coordinate (CSS px) for mouse events.
    pub client_x: f64,
    /// Pointer Y coordinate (CSS px) for mouse events.
    pub client_y: f64,
    /// Mouse button index (`0` = primary).
    pub button: i32,
    /// Key string for keyboard events.
    pub key: String,
    /// Text payload for `input` events.
    pub data: String,
    /// Modifier flags.
    pub ctrl_key: bool,
    /// Modifier flags.
    pub shift_key: bool,
    /// Modifier flags.
    pub alt_key: bool,
    /// Modifier flags.
    pub meta_key: bool,
}

impl NativeEventInit {
    /// Convenience constructor for a simple trusted DOM/window event.
    pub fn simple(event_type: impl Into<String>, bubbles: bool, cancelable: bool) -> Self {
        Self {
            event_type: event_type.into(),
            bubbles,
            cancelable,
            kind: "event",
            ..Self::default()
        }
    }

    /// Converts this init struct into a [`JsValue::Object`] passed to the JS dispatch hook.
    pub fn to_js_value(&self) -> JsValue {
        JsValue::Object(vec![
            (
                String::from("type"),
                JsValue::String(self.event_type.clone()),
            ),
            (String::from("bubbles"), JsValue::Bool(self.bubbles)),
            (String::from("cancelable"), JsValue::Bool(self.cancelable)),
            (String::from("kind"), JsValue::String(self.kind.to_owned())),
            (String::from("clientX"), JsValue::Float(self.client_x)),
            (String::from("clientY"), JsValue::Float(self.client_y)),
            (String::from("button"), JsValue::Int(self.button)),
            (String::from("key"), JsValue::String(self.key.clone())),
            (String::from("data"), JsValue::String(self.data.clone())),
            (String::from("ctrlKey"), JsValue::Bool(self.ctrl_key)),
            (String::from("shiftKey"), JsValue::Bool(self.shift_key)),
            (String::from("altKey"), JsValue::Bool(self.alt_key)),
            (String::from("metaKey"), JsValue::Bool(self.meta_key)),
        ])
    }
}

fn entry_to_js(e: &ListenerEntry) -> JsValue {
    JsValue::Object(vec![
        (String::from("id"), JsValue::String(e.id.0.to_string())),
        (String::from("capture"), JsValue::Bool(e.capture)),
        (String::from("once"), JsValue::Bool(e.once)),
        (String::from("passive"), JsValue::Bool(e.passive)),
    ])
}

fn parse_listener_id(val: &JsValue) -> Result<ListenerId, JsError> {
    match val {
        JsValue::String(s) => s
            .parse::<u64>()
            .map(ListenerId)
            .map_err(|_| DomExceptionName::TypeError.into_js_error("invalid listener id")),
        JsValue::Int(i) if *i >= 0 => Ok(ListenerId(u64::try_from(*i).unwrap_or(0))),
        _ => Err(DomExceptionName::TypeError.into_js_error("invalid listener id")),
    }
}

/// Registers step-based event listener & propagation bridge functions backed by `helix-events`.
#[allow(clippy::too_many_lines)]
pub fn build_event_bridge_fns(host: &SharedDomHost) -> Vec<(String, JsHostCallback)> {
    let mut fns: Vec<(String, JsHostCallback)> = Vec::new();

    // evAllocId() -> string id
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("evAllocId"),
            Box::new(move |_| {
                let mut st = h.borrow_mut();
                st.ensure_alive()?;
                let id = st.next_listener_id;
                st.next_listener_id = st.next_listener_id.saturating_add(1);
                Ok(JsValue::String(id.to_string()))
            }),
        ));
    }

    // evAdd(targetKey, type, idStr, capture, once, passive) -> bool (true if inserted)
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("evAdd"),
            Box::new(move |args| {
                require_args("addEventListener", args, 6)?;
                let target_key = to_dom_string(arg_at(args, 0))?;
                let ev_type = to_dom_string(arg_at(args, 1))?;
                let id = parse_listener_id(arg_at(args, 2))?;
                let opts = AddEventListenerOptions {
                    capture: to_boolean(arg_at(args, 3)),
                    once: to_boolean(arg_at(args, 4)),
                    passive: to_boolean(arg_at(args, 5)),
                };
                let mut st = h.borrow_mut();
                st.ensure_alive()?;
                st.limits.check_event_listeners(st.total_listeners + 1)?;
                let inserted = if target_key == WINDOW_TARGET_KEY {
                    st.window_listeners.add_listener(&ev_type, id, opts)
                } else {
                    let node_id = st.resolve_node_key(&target_key)?;
                    let added = st
                        .doc
                        .borrow_mut()
                        .add_event_listener(node_id, &ev_type, id, opts);
                    added
                };
                if inserted {
                    st.total_listeners += 1;
                }
                Ok(JsValue::Bool(inserted))
            }),
        ));
    }

    // evRemove(targetKey, type, idStr, capture) -> bool
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("evRemove"),
            Box::new(move |args| {
                require_args("removeEventListener", args, 4)?;
                let target_key = to_dom_string(arg_at(args, 0))?;
                let ev_type = to_dom_string(arg_at(args, 1))?;
                let id = parse_listener_id(arg_at(args, 2))?;
                let capture = to_boolean(arg_at(args, 3));
                let mut st = h.borrow_mut();
                st.ensure_alive()?;
                let removed = if target_key == WINDOW_TARGET_KEY {
                    st.window_listeners.remove_listener(&ev_type, id, capture)
                } else {
                    let Ok(node_id) = st.resolve_node_key(&target_key) else {
                        return Ok(JsValue::Bool(false));
                    };
                    let ok = st
                        .doc
                        .borrow_mut()
                        .remove_event_listener(node_id, &ev_type, id, capture);
                    ok
                };
                if removed {
                    st.total_listeners = st.total_listeners.saturating_sub(1);
                }
                Ok(JsValue::Bool(removed))
            }),
        ));
    }

    // evPath(targetKey) -> array of { kind: "node"|"window", desc? } ordered [target, ..., root, window]
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("evPath"),
            Box::new(move |args| {
                require_args("dispatchEvent", args, 1)?;
                let target_key = to_dom_string(arg_at(args, 0))?;
                if target_key == WINDOW_TARGET_KEY {
                    h.borrow().ensure_alive()?;
                    return Ok(JsValue::Array(vec![JsValue::Object(vec![(
                        String::from("window"),
                        JsValue::Bool(true),
                    )])]));
                }
                let (nodes, connected): (Vec<NodeId>, bool) = {
                    let st = h.borrow();
                    let start = st.resolve_node_key(&target_key)?;
                    let doc = st.doc.borrow();
                    let mut path = vec![start];
                    let mut cur = doc.parent_node(start);
                    while let Some(anc) = cur {
                        path.push(anc);
                        cur = doc.parent_node(anc);
                    }
                    (path, doc.is_connected(start))
                };
                let mut out = Vec::with_capacity(nodes.len() + usize::from(connected));
                for id in nodes {
                    out.push(node_desc_to_js(&h, Some(id))?);
                }
                if connected {
                    out.push(JsValue::Object(vec![(
                        String::from("window"),
                        JsValue::Bool(true),
                    )]));
                }
                Ok(JsValue::Array(out))
            }),
        ));
    }

    // evSnapshot(targetKey, type) -> array of { id, capture, once, passive }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("evSnapshot"),
            Box::new(move |args| {
                require_args("evSnapshot", args, 2)?;
                let target_key = to_dom_string(arg_at(args, 0))?;
                let ev_type = to_dom_string(arg_at(args, 1))?;
                let st = h.borrow();
                st.ensure_alive()?;
                let entries: Vec<ListenerEntry> = if target_key == WINDOW_TARGET_KEY {
                    st.window_listeners.snapshot_for(&ev_type)
                } else {
                    let Ok(node_id) = st.resolve_node_key(&target_key) else {
                        return Ok(JsValue::Array(Vec::new()));
                    };
                    let doc = st.doc.borrow();
                    helix_events::ListenerStore::snapshot_listeners(&*doc, node_id, &ev_type)
                };
                Ok(JsValue::Array(entries.iter().map(entry_to_js).collect()))
            }),
        ));
    }

    // evIsActive(targetKey, type, idStr, capture) -> bool
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("evIsActive"),
            Box::new(move |args| {
                require_args("evIsActive", args, 4)?;
                let target_key = to_dom_string(arg_at(args, 0))?;
                let ev_type = to_dom_string(arg_at(args, 1))?;
                let id = parse_listener_id(arg_at(args, 2))?;
                let capture = to_boolean(arg_at(args, 3));
                let st = h.borrow();
                st.ensure_alive()?;
                let active = if target_key == WINDOW_TARGET_KEY {
                    st.window_listeners.contains(&ev_type, id, capture)
                } else {
                    let Ok(node_id) = st.resolve_node_key(&target_key) else {
                        return Ok(JsValue::Bool(false));
                    };
                    let doc = st.doc.borrow();
                    doc.has_event_listener(node_id, &ev_type, id, capture)
                };
                Ok(JsValue::Bool(active))
            }),
        ));
    }

    // evEnterDispatch() / evLeaveDispatch() enforce max_event_dispatch_depth
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("evEnterDispatch"),
            Box::new(move |_| {
                let mut st = h.borrow_mut();
                st.ensure_alive()?;
                let next = st.dispatch_depth + 1;
                st.limits.check_event_dispatch_depth(next)?;
                st.dispatch_depth = next;
                Ok(JsValue::Undefined)
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("evLeaveDispatch"),
            Box::new(move |_| {
                let mut st = h.borrow_mut();
                st.dispatch_depth = st.dispatch_depth.saturating_sub(1);
                Ok(JsValue::Undefined)
            }),
        ));
    }

    fns
}
