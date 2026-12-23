//! Abstract DOM construction sink used by [`crate::TreeBuilder`].
//!
//! Implementing `TreeSink` allows Phase 3's `helix-dom` crate (or alternative
//! tree representations) to consume HTML parsing output directly without
//! duplicating tree-construction logic or requiring an intermediate tree copy.

use helix_core::HelixError;

use crate::token::{Attribute, Namespace, QuirksMode};

/// Destination interface receiving DOM construction operations from [`crate::TreeBuilder`].
pub trait TreeSink {
    /// Opaque copyable handle identifying a node in the target tree.
    type Handle: Copy + Eq + std::fmt::Debug;

    /// Returns the handle of the root `Document` node.
    fn document(&self) -> Self::Handle;

    /// Sets the document's quirks mode.
    fn set_quirks_mode(&mut self, mode: QuirksMode);

    /// Creates a detached `DocumentType` node.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError`] if resource/capacity limits are exceeded.
    fn create_doctype(
        &mut self,
        name: Option<&str>,
        public_id: Option<&str>,
        system_id: Option<&str>,
    ) -> Result<Self::Handle, HelixError>;

    /// Creates a detached `Element` node in the given namespace.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError`] if resource/capacity limits are exceeded.
    fn create_element(
        &mut self,
        name: &str,
        namespace: Namespace,
        attrs: Vec<Attribute>,
    ) -> Result<Self::Handle, HelixError>;

    /// Creates a detached `Comment` node.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError`] if resource/capacity limits are exceeded.
    fn create_comment(&mut self, data: &str) -> Result<Self::Handle, HelixError>;

    /// Appends `child` as the last child of `parent` (detaching from any previous parent).
    ///
    /// # Errors
    ///
    /// Returns [`HelixError`] if the handle is invalid or limits are exceeded.
    fn append_node(&mut self, parent: Self::Handle, child: Self::Handle) -> Result<(), HelixError>;

    /// Appends `text` to `parent`, coalescing with an immediately preceding text node if present.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError`] if creating a new text node exceeds resource/capacity limits.
    fn append_text(&mut self, parent: Self::Handle, text: &str) -> Result<(), HelixError>;

    /// Inserts `child` immediately before `sibling` inside `parent`.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError`] if handles are invalid.
    fn insert_before(
        &mut self,
        parent: Self::Handle,
        sibling: Self::Handle,
        child: Self::Handle,
    ) -> Result<(), HelixError>;

    /// Inserts `text` immediately before `sibling` inside `parent`, coalescing if the node
    /// immediately before `sibling` is already a text node.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError`] if creating a new text node exceeds resource/capacity limits.
    fn insert_text_before(
        &mut self,
        parent: Self::Handle,
        sibling: Self::Handle,
        text: &str,
    ) -> Result<(), HelixError>;

    /// Detaches `node` from its current parent, if it has one.
    fn remove_from_parent(&mut self, node: Self::Handle);

    /// Moves all children of `from` in order to the end of `to`.
    fn reparent_children(&mut self, from: Self::Handle, to: Self::Handle);

    /// Copies attributes onto `target` only for attribute names not already present.
    fn add_attrs_if_missing(&mut self, target: Self::Handle, attrs: Vec<Attribute>);

    /// Returns `(namespace, local_name)` if `node` is an element.
    fn elem_name(&self, node: Self::Handle) -> Option<(Namespace, &str)>;

    /// Returns the attribute slice if `node` is an element.
    fn elem_attrs(&self, node: Self::Handle) -> Option<&[Attribute]>;

    /// Returns the parent handle of `node`, if any.
    fn parent_of(&self, node: Self::Handle) -> Option<Self::Handle>;

    /// Returns the total number of live nodes currently stored in the sink.
    fn node_count(&self) -> usize;

    /// Returns the insertion target for a `<template>` element (its inert content
    /// `DocumentFragment` in DOM sinks, or the element itself in simpler sinks).
    fn template_contents(&self, template: Self::Handle) -> Self::Handle {
        template
    }
}
