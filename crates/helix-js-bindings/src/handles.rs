//! Generational arena-backed host-object handles preventing use-after-dispose / dangling refs.

use helix_core::{Arena, Index};
use helix_js::{JsError, JsErrorKind};

/// Kind tag identifying which browser host interface a [`HostHandle`] represents (Phase 10+ ready).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum HostObjectTag {
    /// Reserved for `window` global wrapper.
    Window,
    /// Reserved for DOM `Document` wrapper.
    Document,
    /// Reserved for DOM `Node` / `Element` wrappers.
    Node,
    /// Reserved for `EventTarget` / `Event` wrappers.
    Event,
    /// Reserved for `navigator` / `location` wrappers.
    Location,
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

/// Stored metadata for a live host object (zero raw pointers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEntry {
    /// Type tag.
    pub tag: HostObjectTag,
    /// Opaque host identifier (e.g. arena index in DOM or session ID).
    pub target_id: u64,
    /// Optional label for debugging.
    pub label: String,
}

/// Per-document registry enforcing `max_host_handles` and generational invalidation on disposal.
#[derive(Debug)]
pub struct HostObjectRegistry {
    arena: Arena<HostEntry>,
    max_handles: usize,
    disposed: bool,
}

impl HostObjectRegistry {
    /// Creates a new registry bounded to `max_handles`.
    pub fn new(max_handles: usize) -> Self {
        Self {
            arena: Arena::new(),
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
        Ok(HostHandle { index, tag })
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

    /// Releases a single host handle; future lookups fail cleanly.
    pub fn remove(&mut self, handle: HostHandle) -> Option<HostEntry> {
        self.arena.remove(handle.index)
    }

    /// Invalidates all handles immediately (called on document disposal / navigation).
    pub fn dispose_all(&mut self) {
        self.arena.clear();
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
