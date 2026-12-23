//! Shared per-document host state bridging `helix-dom`, `helix-events`, CSSOM, timers,
//! `MutationObserver`, and Fetch to QuickJS-NG without exposing raw pointers or holding `RefCell`
//! borrows across JS callbacks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use helix_core::SecurityOrigin;
use helix_css::Stylesheet;
use helix_dom::{Document, NodeId, NodeKind};
use helix_events::EventTargetState;
use helix_js::{JsError, JsErrorKind, JsRuntimeLimits};
use helix_js_bindings::{DomExceptionName, HostObjectRegistry, HostObjectTag};
use helix_network::HelixUrl;
use helix_style::ComputedStyleMap;

use crate::fetch_bindings::FetchRegistry;
use crate::mutation_observer::MutationObserverRegistry;
use crate::timers::TimerQueue;

/// Rendering invalidation flags accumulated from JS DOM/CSSOM mutations.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct DomInvalidationFlags {
    /// Computed styles must be recomputed.
    pub style: bool,
    /// Layout tree must be recomputed.
    pub layout: bool,
    /// Paint display list must be rebuilt.
    pub paint: bool,
    /// Document `<title>` changed and should sync to Browser Chrome.
    pub title: bool,
    /// Author `<style>` / `<link>` stylesheets changed.
    pub stylesheets: bool,
}

impl DomInvalidationFlags {
    /// Marks full style + layout + paint dirty (structural DOM mutation).
    pub fn mark_structural(&mut self) {
        self.style = true;
        self.layout = true;
        self.paint = true;
    }

    /// Marks style + paint dirty without forcing relayout (paint-only inline style).
    pub fn mark_style_paint(&mut self) {
        self.style = true;
        self.paint = true;
    }

    /// Returns `true` when any rendering stage is dirty.
    pub const fn any_render_dirty(self) -> bool {
        self.style || self.layout || self.paint
    }

    /// Returns accumulated flags and clears them.
    #[must_use]
    pub fn take(&mut self) -> Self {
        std::mem::take(self)
    }
}

/// Packs a [`NodeId`]'s generational arena slot and generation into a `u64`.
pub fn node_id_to_u64(id: NodeId) -> u64 {
    (u64::from(id.0.slot()) << 32) | u64::from(id.0.generation())
}

/// Determines the [`HostObjectTag`] matching a DOM [`NodeKind`].
pub const fn tag_for_node_kind(kind: &NodeKind) -> HostObjectTag {
    match kind {
        NodeKind::Document => HostObjectTag::Document,
        NodeKind::DocumentType { .. } => HostObjectTag::DocumentType,
        NodeKind::DocumentFragment => HostObjectTag::DocumentFragment,
        NodeKind::Element(_) => HostObjectTag::Element,
        NodeKind::Text(_) => HostObjectTag::Text,
        NodeKind::Comment(_) => HostObjectTag::Comment,
    }
}

/// Standard WHATWG DOM `nodeType` numeric constant.
pub const fn node_type_code(kind: &NodeKind) -> i32 {
    match kind {
        NodeKind::Element(_) => 1,
        NodeKind::Text(_) => 3,
        NodeKind::Comment(_) => 8,
        NodeKind::Document => 9,
        NodeKind::DocumentType { .. } => 10,
        NodeKind::DocumentFragment => 11,
    }
}

/// Navigation request issued by JS (`location.href = ...`, `assign`, `replace`, `reload`)
/// and executed strictly through `BrowserRuntime`'s validated navigation controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingNavigationCommand {
    /// Navigate to URL (push history).
    Assign(String),
    /// Navigate to URL (replace current entry).
    Replace(String),
    /// Reload current document.
    Reload,
}

/// Shared host state owned by `DocumentJsRuntime` and captured inside private bridge closures.
pub struct DomHostState {
    /// Live shared DOM document (single source of truth).
    pub doc: Rc<RefCell<Document>>,
    /// Generational handle registry enforcing `max_host_handles` and identity interning.
    pub handles: HostObjectRegistry,
    /// Maps packed `HostHandle::key()` (`u64`) back to the live [`NodeId`].
    pub key_to_node: HashMap<u64, NodeId>,
    /// Canonical document URL for `document.URL`, `location`, and relative URL resolution.
    pub doc_url: HelixUrl,
    /// Document security origin.
    pub origin: SecurityOrigin,
    /// Defensive JS/DOM resource limits.
    pub limits: JsRuntimeLimits,
    /// Dirty flags drained by `BrowserRuntime` after JS execution.
    pub invalidation: DomInvalidationFlags,
    /// Authoritative `helix-events` listener store for the `window` target.
    pub window_listeners: EventTargetState,
    /// Monotonic identifier assigned to JS listener registrations.
    pub next_listener_id: u64,
    /// Total active listener count across `Document` and `Window`.
    pub total_listeners: usize,
    /// Current nested `dispatchEvent` depth.
    pub dispatch_depth: usize,
    /// Pending JS-initiated navigation command drained by `BrowserRuntime`.
    pub pending_navigation: Option<PendingNavigationCommand>,
    /// Synced viewport metrics `(innerWidth, innerHeight, devicePixelRatio)`.
    pub viewport_metrics: (f32, f32, f32),
    /// Parsed author stylesheets shared from `BrowserRuntime` for lazy `getComputedStyle`.
    pub author_stylesheets: Vec<Stylesheet>,
    /// Lazy cached computed style map for `window.getComputedStyle`.
    pub computed_cache: Option<ComputedStyleMap>,
    /// Set whenever DOM/style mutates so `getComputedStyle` recomputes on next query.
    pub computed_cache_dirty: bool,
    /// Per-document timer queue (`setTimeout` / `setInterval`).
    pub timers: TimerQueue,
    /// Per-document `MutationObserver` registry.
    pub mutation_observers: MutationObserverRegistry,
    /// Per-document JS `fetch()` queue & abort registry.
    pub fetches: FetchRegistry,
    /// `true` while an incremental HTML parser insertion point is open for `document.write()`.
    pub parser_insertion_open: bool,
    /// Current `document.write()` re-entrancy / call depth during active parsing.
    pub doc_write_depth: usize,
    /// Chunks emitted via `document.write()` / `document.writeln()` awaiting tokenizer splice.
    pub pending_doc_writes: Vec<String>,
    /// `true` once the owning document runtime is disposed.
    pub disposed: bool,
}

impl DomHostState {
    /// Creates a new shared host state bound to `doc`.
    pub fn new(
        doc: Rc<RefCell<Document>>,
        doc_url: HelixUrl,
        origin: SecurityOrigin,
        limits: JsRuntimeLimits,
    ) -> Self {
        Self {
            doc,
            handles: HostObjectRegistry::new(limits.max_host_handles),
            key_to_node: HashMap::new(),
            doc_url,
            origin,
            limits,
            invalidation: DomInvalidationFlags::default(),
            window_listeners: EventTargetState::new(),
            next_listener_id: 1,
            total_listeners: 0,
            dispatch_depth: 0,
            pending_navigation: None,
            viewport_metrics: (1280.0, 720.0, 1.0),
            author_stylesheets: Vec::new(),
            computed_cache: None,
            computed_cache_dirty: true,
            timers: TimerQueue::new(),
            mutation_observers: MutationObserverRegistry::new(),
            fetches: FetchRegistry::new(),
            parser_insertion_open: false,
            doc_write_depth: 0,
            pending_doc_writes: Vec::new(),
            disposed: false,
        }
    }

    /// Rejects operations on a disposed document host.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::Disposed`] when disposed.
    pub fn ensure_alive(&self) -> Result<(), JsError> {
        if self.disposed || self.handles.is_disposed() {
            return Err(JsError::new(
                JsErrorKind::Disposed,
                "document JavaScript host has been disposed",
            )
            .with_dom_name(DomExceptionName::InvalidStateError.as_str()));
        }
        Ok(())
    }

    /// Interns a stable generational handle key (as string to avoid IEEE-754 53-bit loss) for `node_id`.
    ///
    /// # Errors
    /// Returns [`JsError`] if disposed, invalid node, or handle limit exceeded.
    pub fn intern_node_descriptor(
        &mut self,
        node_id: NodeId,
    ) -> Result<(String, i32, String), JsError> {
        self.ensure_alive()?;
        let (tag, ntype, label) = {
            let doc = self.doc.borrow();
            let node = doc.node(node_id).ok_or_else(|| {
                DomExceptionName::InvalidStateError.into_js_error("stale DOM node")
            })?;
            let tag = tag_for_node_kind(&node.kind);
            let ntype = node_type_code(&node.kind);
            let label = match &node.kind {
                NodeKind::Element(data) => doc
                    .resolve_atom(data.local_name)
                    .unwrap_or("")
                    .to_ascii_uppercase(),
                NodeKind::Text(_) => String::from("#text"),
                NodeKind::Comment(_) => String::from("#comment"),
                NodeKind::Document => String::from("#document"),
                NodeKind::DocumentFragment => String::from("#document-fragment"),
                NodeKind::DocumentType { name, .. } => name.clone(),
            };
            (tag, ntype, label)
        };
        let target_id = node_id_to_u64(node_id);
        let handle = self.handles.intern(tag, target_id, label.clone())?;
        let key = handle.key();
        self.key_to_node.insert(key, node_id);
        Ok((key.to_string(), ntype, label))
    }

    /// Resolves a stringified `HostHandle::key()` back to a live [`NodeId`].
    ///
    /// # Errors
    /// Returns [`JsError`] if disposed, malformed, released, or pointing to a removed node.
    pub fn resolve_node_key(&self, key_str: &str) -> Result<NodeId, JsError> {
        self.ensure_alive()?;
        let key = key_str
            .parse::<u64>()
            .map_err(|_| DomExceptionName::TypeError.into_js_error("invalid host node key"))?;
        let _entry = self.handles.resolve_key(key, None)?;
        let &node_id = self.key_to_node.get(&key).ok_or_else(|| {
            DomExceptionName::InvalidStateError.into_js_error("stale DOM node handle")
        })?;
        if self.doc.borrow().node(node_id).is_none() {
            return Err(
                DomExceptionName::InvalidStateError.into_js_error("DOM node no longer exists")
            );
        }
        Ok(node_id)
    }

    /// Releases a handle key notified by JS `FinalizationRegistry`.
    pub fn release_node_key(&mut self, key_str: &str) -> bool {
        let Ok(key) = key_str.parse::<u64>() else {
            return false;
        };
        self.key_to_node.remove(&key);
        self.handles.release_key(key)
    }

    /// Marks this host disposed and invalidates all generational handles immediately.
    pub fn dispose(&mut self) {
        if self.disposed {
            return;
        }
        self.disposed = true;
        self.key_to_node.clear();
        self.window_listeners = EventTargetState::new();
        self.pending_navigation = None;
        self.computed_cache = None;
        self.author_stylesheets.clear();
        self.timers.clear_all();
        self.mutation_observers.clear_all();
        self.fetches.cancel_all();
        self.parser_insertion_open = false;
        self.doc_write_depth = 0;
        self.pending_doc_writes.clear();
        self.total_listeners = 0;
        self.handles.dispose_all();
    }
}

/// Convenience alias for shared ownership across bridge closures.
pub type SharedDomHost = Rc<RefCell<DomHostState>>;
