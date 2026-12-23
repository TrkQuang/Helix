//! Generational arena-backed host-object handles preventing use-after-dispose / dangling refs.

use std::collections::HashMap;

use helix_core::{Arena, Index};
use helix_js::{JsError, JsErrorKind};

/// Kind tag identifying which browser host interface a [`HostHandle`] represents.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum HostObjectTag {
    /// `window` global wrapper.
    Window,
    /// DOM `Document` wrapper.
    Document,
    /// Generic DOM `Node` wrapper.
    Node,
    /// DOM `Element` / `HTMLElement` wrapper.
    Element,
    /// DOM `Text` wrapper.
    Text,
    /// DOM `Comment` wrapper.
    Comment,
    /// DOM `DocumentFragment` wrapper.
    DocumentFragment,
    /// DOM `DocumentType` wrapper.
    DocumentType,
    /// `EventTarget` / `Event` wrapper.
    Event,
    /// `Location` wrapper.
    Location,
    /// `Navigator` wrapper.
    Navigator,
    /// `CSSStyleDeclaration` wrapper.
    CssStyleDeclaration,
    /// `DOMTokenList` (`classList`) wrapper.
    DomTokenList,
    /// `MutationObserver` wrapper.
    MutationObserver,
    /// `AbortController` wrapper.
    AbortController,
    /// `AbortSignal` wrapper.
    AbortSignal,
    /// Fetch `Headers` wrapper.
    Headers,
    /// Fetch `Request` wrapper.
    Request,
    /// Fetch `Response` wrapper.
    Response,
    /// Generic host-defined object for tests and extensions.
    Custom(u32),
}

/// Safe opaque generational handle handed to JavaScript bindings.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct HostHandle {
    index: Index,
    /// Type tag verified on every lookup.
    pub tag: HostObjectTag,
}

impl HostHandle {
    /// Packs the generational arena slot and generation into a deterministic `u64` key
    /// suitable for JS `WeakRef` caching (zero raw pointers).
    pub fn key(self) -> u64 {
        (u64::from(self.index.slot()) << 32) | u64::from(self.index.generation())
    }

    /// Returns the underlying arena [`Index`].
    pub const fn index(self) -> Index {
        self.index
    }
}

/// Stored metadata for a live host object (zero raw pointers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEntry {
    /// Type tag.
    pub tag: HostObjectTag,
    /// Opaque host identifier (e.g. encoded `NodeId` or session ID).
    pub target_id: u64,
    /// Optional label for debugging.
    pub label: String,
}

/// Per-document registry enforcing `max_host_handles`, stable identity interning,
/// and generational invalidation on disposal.
#[derive(Debug)]
pub struct HostObjectRegistry {
    arena: Arena<HostEntry>,
    interned: HashMap<(HostObjectTag, u64), HostHandle>,
    key_to_handle: HashMap<u64, HostHandle>,
    max_handles: usize,
    disposed: bool,
}

impl HostObjectRegistry {
    /// Creates a new registry bounded to `max_handles`.
    pub fn new(max_handles: usize) -> Self {
        Self {
            arena: Arena::new(),
            interned: HashMap::new(),
            key_to_handle: HashMap::new(),
            max_handles: max_handles.max(1),
            disposed: false,
        }
    }

    /// Registers a host object and returns its safe generational [`HostHandle`].
    ///
    /// # Errors
    /// Returns [`JsErrorKind::Disposed`] or [`JsErrorKind::LimitExceeded`].
    pub fn insert(
        &mut self,
        tag: HostObjectTag,
        target_id: u64,
        label: impl Into<String>,
    ) -> Result<HostHandle, JsError> {
        if self.disposed {
            return Err(JsError::new(
                JsErrorKind::Disposed,
                "host object registry is disposed",
            ));
        }
        if self.arena.len() >= self.max_handles {
            return Err(JsError::new(
                JsErrorKind::LimitExceeded,
                format!("host object handle limit ({}) exceeded", self.max_handles),
            ));
        }
        let index = self
            .arena
            .insert(HostEntry {
                tag,
                target_id,
                label: label.into(),
            })
            .map_err(|e| JsError::new(JsErrorKind::LimitExceeded, e.to_string()))?;
        let handle = HostHandle { index, tag };
        self.key_to_handle.insert(handle.key(), handle);
        Ok(handle)
    }

    /// Returns the existing handle for `(tag, target_id)` if still live, or allocates a new one.
    ///
    /// Ensures wrapper identity consistency across repeated lookups of the same DOM node.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::Disposed`] or [`JsErrorKind::LimitExceeded`].
    pub fn intern(
        &mut self,
        tag: HostObjectTag,
        target_id: u64,
        label: impl Into<String>,
    ) -> Result<HostHandle, JsError> {
        if self.disposed {
            return Err(JsError::new(
                JsErrorKind::Disposed,
                "host object registry is disposed",
            ));
        }
        if let Some(&existing) = self.interned.get(&(tag, target_id)) {
            if self.arena.contains(existing.index) {
                return Ok(existing);
            }
            self.interned.remove(&(tag, target_id));
        }
        let handle = self.insert(tag, target_id, label)?;
        self.interned.insert((tag, target_id), handle);
        Ok(handle)
    }

    /// Looks up a live host object, rejecting stale handles or mismatched type tags.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::Disposed`] if registry or handle is invalid.
    pub fn get(
        &self,
        handle: HostHandle,
        expected_tag: HostObjectTag,
    ) -> Result<&HostEntry, JsError> {
        if self.disposed {
            return Err(JsError::new(
                JsErrorKind::Disposed,
                "host object registry is disposed",
            ));
        }
        let entry = self.arena.get(handle.index).ok_or_else(|| {
            JsError::new(
                JsErrorKind::Disposed,
                "stale host object handle (object disposed)",
            )
        })?;
        if entry.tag != expected_tag {
            return Err(JsError::new(
                JsErrorKind::RuntimeException,
                format!(
                    "host object type mismatch: expected {expected_tag:?}, got {:?}",
                    entry.tag
                ),
            ));
        }
        Ok(entry)
    }

    /// Resolves a packed `u64` key previously returned by [`HostHandle::key`].
    ///
    /// # Errors
    /// Returns [`JsErrorKind::Disposed`] if disposed or stale, or `RuntimeException` on tag mismatch.
    pub fn resolve_key(
        &self,
        key: u64,
        expected_tag: Option<HostObjectTag>,
    ) -> Result<&HostEntry, JsError> {
        if self.disposed {
            return Err(JsError::new(
                JsErrorKind::Disposed,
                "host object registry is disposed",
            ));
        }
        let handle = self.key_to_handle.get(&key).ok_or_else(|| {
            JsError::new(
                JsErrorKind::Disposed,
                "stale host object handle (object disposed or released)",
            )
        })?;
        let entry = self.arena.get(handle.index).ok_or_else(|| {
            JsError::new(
                JsErrorKind::Disposed,
                "stale host object handle (object disposed)",
            )
        })?;
        if let Some(tag) = expected_tag {
            if entry.tag != tag {
                return Err(JsError::new(
                    JsErrorKind::RuntimeException,
                    format!(
                        "host object type mismatch: expected {tag:?}, got {:?}",
                        entry.tag
                    ),
                ));
            }
        }
        Ok(entry)
    }

    /// Releases a single host handle by its packed `u64` key (called by JS `FinalizationRegistry`).
    pub fn release_key(&mut self, key: u64) -> bool {
        let Some(handle) = self.key_to_handle.remove(&key) else {
            return false;
        };
        if let Some(entry) = self.arena.remove(handle.index) {
            if self.interned.get(&(entry.tag, entry.target_id)) == Some(&handle) {
                self.interned.remove(&(entry.tag, entry.target_id));
            }
            return true;
        }
        false
    }

    /// Releases a single host handle; future lookups fail cleanly.
    pub fn remove(&mut self, handle: HostHandle) -> Option<HostEntry> {
        self.key_to_handle.remove(&handle.key());
        let entry = self.arena.remove(handle.index)?;
        if self.interned.get(&(entry.tag, entry.target_id)) == Some(&handle) {
            self.interned.remove(&(entry.tag, entry.target_id));
        }
        Some(entry)
    }

    /// Invalidates all handles immediately (called on document disposal / navigation).
    pub fn dispose_all(&mut self) {
        self.arena.clear();
        self.interned.clear();
        self.key_to_handle.clear();
        self.disposed = true;
    }

    /// Number of currently live handles.
    pub fn live_count(&self) -> usize {
        self.arena.len()
    }

    /// Returns `true` if [`Self::dispose_all`] was called.
    pub const fn is_disposed(&self) -> bool {
        self.disposed
    }
}
