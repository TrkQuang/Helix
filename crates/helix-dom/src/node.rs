//! Core DOM node types using intrusive arena-indexed sibling links.

use helix_core::{Atom, Index};
use helix_html::Namespace;

/// Unique identifier for a document ownership domain (including inert template documents).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId(pub u64);

/// Generational handle referencing a [`Node`] stored in a [`crate::Document`] arena.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub Index);

/// An element attribute with interned local name and optional namespace/prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DomAttribute {
    /// Interned attribute local name.
    pub local_name: Atom,
    /// Optional attribute namespace (e.g. `xlink` in SVG).
    pub namespace: Option<Namespace>,
    /// Optional interned namespace prefix.
    pub prefix: Option<Atom>,
    /// Decoded attribute value string.
    pub value: String,
}

/// Element-specific payload stored inside [`NodeKind::Element`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementData {
    /// Interned element local name.
    pub local_name: Atom,
    /// Element namespace (`Html`, `Svg`, or `MathMl`).
    pub namespace: Namespace,
    /// Optional interned prefix.
    pub prefix: Option<Atom>,
    /// Attributes in source order.
    pub attrs: Vec<DomAttribute>,
    /// For HTML `<template>` elements: its inert content `DocumentFragment`.
    pub template_contents: Option<NodeId>,
}

/// Node type discriminant and payload per WHATWG DOM §4.4.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// Root `Document` node.
    Document,
    /// `DocumentType` (`<!DOCTYPE ...>`) node.
    DocumentType {
        /// DOCTYPE name.
        name: String,
        /// Public identifier.
        public_id: String,
        /// System identifier.
        system_id: String,
    },
    /// Lightweight `DocumentFragment` node (including `<template>.content`).
    DocumentFragment,
    /// `Element` node.
    Element(ElementData),
    /// `Text` character data node.
    Text(String),
    /// `Comment` node.
    Comment(String),
}

/// Arena-stored DOM node with intrusive doubly-linked tree pointers (zero child `Vec`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Kind-specific node payload.
    pub kind: NodeKind,
    /// Logical owner document ID (separate ID for inert `<template>.content` subtrees).
    pub owner_document: DocumentId,
    /// Parent node handle, if attached.
    pub parent: Option<NodeId>,
    /// First child node handle, if any.
    pub first_child: Option<NodeId>,
    /// Last child node handle, if any.
    pub last_child: Option<NodeId>,
    /// Previous sibling node handle, if any.
    pub prev_sibling: Option<NodeId>,
    /// Next sibling node handle, if any.
    pub next_sibling: Option<NodeId>,
}

impl Node {
    pub(crate) fn detached(kind: NodeKind, owner_document: DocumentId) -> Self {
        Self {
            kind,
            owner_document,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
        }
    }
}
