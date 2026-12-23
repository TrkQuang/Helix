//! `Document` arena container, node factories, attribute APIs, and invariant checks.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use helix_core::{Arena, Atom, HelixError, ResourceLimits, SecurityOrigin, StringInterner};
use helix_events::EventTargetState;
use helix_html::{Namespace, QuirksMode};

use crate::error::DomError;
use crate::node::{DocumentId, DomAttribute, ElementData, Node, NodeId, NodeKind};

static NEXT_DOC_ID: AtomicU64 = AtomicU64::new(1);

fn alloc_doc_id() -> DocumentId {
    DocumentId(NEXT_DOC_ID.fetch_add(1, Ordering::Relaxed))
}

/// Arena-backed DOM document owning all live nodes and lazy event-listener state.
#[derive(Debug)]
pub struct Document {
    pub(crate) id: DocumentId,
    pub(crate) inert_template_doc_id: DocumentId,
    pub(crate) arena: Arena<Node>,
    pub(crate) interner: StringInterner,
    pub(crate) limits: ResourceLimits,
    pub(crate) quirks_mode: QuirksMode,
    pub(crate) origin: SecurityOrigin,
    pub(crate) root: NodeId,
    pub(crate) listeners: HashMap<NodeId, EventTargetState>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// Creates an empty document with default [`ResourceLimits`] and a unique opaque origin.
    pub fn new() -> Self {
        Self::with_limits(ResourceLimits::default())
    }

    /// Creates an empty document enforcing `limits.max_dom_nodes`.
    ///
    /// # Panics
    ///
    /// Panics only if an empty arena cannot allocate the root `Document` node.
    pub fn with_limits(limits: ResourceLimits) -> Self {
        let id = alloc_doc_id();
        let inert_template_doc_id = alloc_doc_id();
        let mut arena = Arena::new();
        let root_idx = arena
            .insert(Node::detached(NodeKind::Document, id))
            .expect("empty arena can always allocate root document node");
        Self {
            id,
            inert_template_doc_id,
            arena,
            interner: StringInterner::new(),
            limits,
            quirks_mode: QuirksMode::NoQuirks,
            origin: SecurityOrigin::Opaque(id.0),
            root: NodeId(root_idx),
            listeners: HashMap::new(),
        }
    }

    /// Returns this document's logical ID.
    pub fn id(&self) -> DocumentId {
        self.id
    }

    /// Returns the logical owner document ID used for inert `<template>.content` subtrees.
    pub fn inert_template_document_id(&self) -> DocumentId {
        self.inert_template_doc_id
    }

    /// Returns the root `Document` node handle.
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// Returns the document's quirks mode.
    pub fn quirks_mode(&self) -> QuirksMode {
        self.quirks_mode
    }

    /// Sets the document's quirks mode.
    pub fn set_quirks_mode(&mut self, mode: QuirksMode) {
        self.quirks_mode = mode;
    }

    /// Returns the document's security origin.
    pub fn origin(&self) -> &SecurityOrigin {
        &self.origin
    }

    /// Sets the document's security origin.
    pub fn set_origin(&mut self, origin: SecurityOrigin) {
        self.origin = origin;
    }

    /// Returns the total number of live nodes stored in this document's arena.
    pub fn node_count(&self) -> usize {
        self.arena.len()
    }

    /// Returns the number of unique interned names (tags/attributes/prefixes).
    pub fn interned_name_count(&self) -> usize {
        self.interner.len()
    }

    /// Resolves an interned [`Atom`] back to its string slice.
    pub fn resolve_atom(&self, atom: Atom) -> Option<&str> {
        self.interner.resolve(atom)
    }

    /// Returns a shared reference to a live node.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.arena.get(id.0)
    }

    /// Allocates a detached node inside the arena while checking `max_dom_nodes`.
    pub(crate) fn alloc_node(
        &mut self,
        kind: NodeKind,
        owner_document: DocumentId,
    ) -> Result<NodeId, HelixError> {
        self.limits.check_dom_nodes(self.arena.len() + 1)?;
        let idx = self.arena.insert(Node::detached(kind, owner_document))?;
        Ok(NodeId(idx))
    }

    /// Creates an HTML element (`local_name` ASCII-lowercased). HTML `<template>` elements
    /// automatically allocate an inert `DocumentFragment` as their `.content`.
    ///
    /// # Errors
    ///
    /// Returns [`DomError::LimitExceeded`] if `max_dom_nodes` is exceeded.
    pub fn create_element(&mut self, local_name: &str) -> Result<NodeId, DomError> {
        self.create_element_ns(local_name, Namespace::Html, None)
    }

    /// Creates an element in an explicit namespace with an optional prefix.
    ///
    /// # Errors
    ///
    /// Returns [`DomError::LimitExceeded`] if `max_dom_nodes` is exceeded.
    pub fn create_element_ns(
        &mut self,
        local_name: &str,
        namespace: Namespace,
        prefix: Option<&str>,
    ) -> Result<NodeId, DomError> {
        let name_atom = if namespace == Namespace::Html {
            self.interner.intern_ascii_lowercase(local_name)
        } else {
            self.interner.intern(local_name)
        };
        let prefix_atom = prefix.map(|p| self.interner.intern(p));
        let template_contents =
            if namespace == Namespace::Html && local_name.eq_ignore_ascii_case("template") {
                Some(self.alloc_node(NodeKind::DocumentFragment, self.inert_template_doc_id)?)
            } else {
                None
            };
        let id = self.alloc_node(
            NodeKind::Element(ElementData {
                local_name: name_atom,
                namespace,
                prefix: prefix_atom,
                attrs: Vec::new(),
                template_contents,
            }),
            self.id,
        )?;
        Ok(id)
    }

    /// Creates a detached `Text` node.
    ///
    /// # Errors
    ///
    /// Returns [`DomError::LimitExceeded`] if `max_dom_nodes` is exceeded.
    pub fn create_text(&mut self, data: &str) -> Result<NodeId, DomError> {
        Ok(self.alloc_node(NodeKind::Text(data.to_owned()), self.id)?)
    }

    /// Creates a detached `Comment` node.
    ///
    /// # Errors
    ///
    /// Returns [`DomError::LimitExceeded`] if `max_dom_nodes` is exceeded.
    pub fn create_comment(&mut self, data: &str) -> Result<NodeId, DomError> {
        Ok(self.alloc_node(NodeKind::Comment(data.to_owned()), self.id)?)
    }

    /// Creates a detached `DocumentType` node.
    ///
    /// # Errors
    ///
    /// Returns [`DomError::LimitExceeded`] if `max_dom_nodes` is exceeded.
    pub fn create_doctype(
        &mut self,
        name: &str,
        public_id: &str,
        system_id: &str,
    ) -> Result<NodeId, DomError> {
        Ok(self.alloc_node(
            NodeKind::DocumentType {
                name: name.to_owned(),
                public_id: public_id.to_owned(),
                system_id: system_id.to_owned(),
            },
            self.id,
        )?)
    }

    /// Creates a detached `DocumentFragment` node.
    ///
    /// # Errors
    ///
    /// Returns [`DomError::LimitExceeded`] if `max_dom_nodes` is exceeded.
    pub fn create_document_fragment(&mut self) -> Result<NodeId, DomError> {
        Ok(self.alloc_node(NodeKind::DocumentFragment, self.id)?)
    }

    /// Returns the parent of `node`, if any.
    pub fn parent_node(&self, node: NodeId) -> Option<NodeId> {
        self.arena.get(node.0)?.parent
    }

    /// Returns the first child of `node`, if any.
    pub fn first_child(&self, node: NodeId) -> Option<NodeId> {
        self.arena.get(node.0)?.first_child
    }

    /// Returns the last child of `node`, if any.
    pub fn last_child(&self, node: NodeId) -> Option<NodeId> {
        self.arena.get(node.0)?.last_child
    }

    /// Returns the previous sibling of `node`, if any.
    pub fn previous_sibling(&self, node: NodeId) -> Option<NodeId> {
        self.arena.get(node.0)?.prev_sibling
    }

    /// Returns the next sibling of `node`, if any.
    pub fn next_sibling(&self, node: NodeId) -> Option<NodeId> {
        self.arena.get(node.0)?.next_sibling
    }

    /// Returns `true` if `node` has at least one child node.
    pub fn has_child_nodes(&self, node: NodeId) -> bool {
        self.first_child(node).is_some()
    }

    /// Returns the logical owner document ID of `node`.
    pub fn owner_document(&self, node: NodeId) -> Option<DocumentId> {
        self.arena.get(node.0).map(|n| n.owner_document)
    }

    /// Returns the inert `DocumentFragment` for an HTML `<template>` element.
    pub fn template_contents(&self, node: NodeId) -> Option<NodeId> {
        match self.arena.get(node.0)?.kind {
            NodeKind::Element(ref data) => data.template_contents,
            _ => None,
        }
    }

    /// Returns the root element child of this `Document`, if any.
    pub fn document_element(&self) -> Option<NodeId> {
        let mut cur = self.first_child(self.root);
        while let Some(child) = cur {
            if matches!(
                self.arena.get(child.0).map(|n| &n.kind),
                Some(NodeKind::Element(_))
            ) {
                return Some(child);
            }
            cur = self.next_sibling(child);
        }
        None
    }

    /// Returns `true` if `node` is connected to this document's root.
    pub fn is_connected(&self, node: NodeId) -> bool {
        let mut cur = Some(node);
        while let Some(id) = cur {
            if id == self.root {
                return true;
            }
            cur = self.parent_node(id);
        }
        false
    }

    /// Returns `(namespace, local_name)` if `node` is an element.
    pub fn element_name(&self, node: NodeId) -> Option<(Namespace, &str)> {
        match self.arena.get(node.0)?.kind {
            NodeKind::Element(ref data) => {
                Some((data.namespace, self.interner.resolve(data.local_name)?))
            }
            _ => None,
        }
    }

    /// Gets the value of a no-namespace attribute (ASCII-lowercased for HTML elements).
    pub fn get_attribute(&self, elem: NodeId, name: &str) -> Option<&str> {
        let (ns, _) = self.element_name(elem)?;
        let target = if ns == Namespace::Html {
            self.interner.get(&name.to_ascii_lowercase())?
        } else {
            self.interner.get(name)?
        };
        match self.arena.get(elem.0)?.kind {
            NodeKind::Element(ref data) => data
                .attrs
                .iter()
                .find(|a| a.namespace.is_none() && a.local_name == target)
                .map(|a| a.value.as_str()),
            _ => None,
        }
    }

    /// Returns `true` if `elem` has the named attribute.
    pub fn has_attribute(&self, elem: NodeId, name: &str) -> bool {
        self.get_attribute(elem, name).is_some()
    }

    /// Sets a no-namespace attribute on `elem` (updating in place if already present).
    ///
    /// # Errors
    ///
    /// Returns [`DomError::NotSupportedError`] if `elem` is not an element.
    pub fn set_attribute(&mut self, elem: NodeId, name: &str, value: &str) -> Result<(), DomError> {
        let is_html = match self.element_name(elem) {
            Some((ns, _)) => ns == Namespace::Html,
            None => return Err(DomError::NotSupportedError("node is not an element")),
        };
        let atom = if is_html {
            self.interner.intern_ascii_lowercase(name)
        } else {
            self.interner.intern(name)
        };
        if let Some(Node {
            kind: NodeKind::Element(data),
            ..
        }) = self.arena.get_mut(elem.0)
        {
            if let Some(existing) = data
                .attrs
                .iter_mut()
                .find(|a| a.namespace.is_none() && a.local_name == atom)
            {
                value.clone_into(&mut existing.value);
            } else {
                data.attrs.push(DomAttribute {
                    local_name: atom,
                    namespace: None,
                    prefix: None,
                    value: value.to_owned(),
                });
            }
        }
        Ok(())
    }

    /// Sets a namespaced attribute on `elem`.
    ///
    /// # Errors
    ///
    /// Returns [`DomError::NotSupportedError`] if `elem` is not an element.
    pub fn set_attribute_ns(
        &mut self,
        elem: NodeId,
        namespace: Option<Namespace>,
        prefix: Option<&str>,
        local_name: &str,
        value: &str,
    ) -> Result<(), DomError> {
        if self.element_name(elem).is_none() {
            return Err(DomError::NotSupportedError("node is not an element"));
        }
        let local_atom = self.interner.intern(local_name);
        let prefix_atom = prefix.map(|p| self.interner.intern(p));
        if let Some(Node {
            kind: NodeKind::Element(data),
            ..
        }) = self.arena.get_mut(elem.0)
        {
            if let Some(existing) = data
                .attrs
                .iter_mut()
                .find(|a| a.namespace == namespace && a.local_name == local_atom)
            {
                existing.prefix = prefix_atom;
                value.clone_into(&mut existing.value);
            } else {
                data.attrs.push(DomAttribute {
                    local_name: local_atom,
                    namespace,
                    prefix: prefix_atom,
                    value: value.to_owned(),
                });
            }
        }
        Ok(())
    }

    /// Gets a namespaced attribute value on `elem`.
    pub fn get_attribute_ns(
        &self,
        elem: NodeId,
        namespace: Option<Namespace>,
        local_name: &str,
    ) -> Option<&str> {
        let local_atom = self.interner.get(local_name)?;
        match self.arena.get(elem.0)?.kind {
            NodeKind::Element(ref data) => data
                .attrs
                .iter()
                .find(|a| a.namespace == namespace && a.local_name == local_atom)
                .map(|a| a.value.as_str()),
            _ => None,
        }
    }

    /// Removes a no-namespace attribute from `elem`. Returns `true` if removed.
    pub fn remove_attribute(&mut self, elem: NodeId, name: &str) -> bool {
        let Some((ns, _)) = self.element_name(elem) else {
            return false;
        };
        let target = if ns == Namespace::Html {
            self.interner.get(&name.to_ascii_lowercase())
        } else {
            self.interner.get(name)
        };
        let Some(target) = target else {
            return false;
        };
        if let Some(Node {
            kind: NodeKind::Element(data),
            ..
        }) = self.arena.get_mut(elem.0)
        {
            if let Some(pos) = data
                .attrs
                .iter()
                .position(|a| a.namespace.is_none() && a.local_name == target)
            {
                data.attrs.remove(pos);
                return true;
            }
        }
        false
    }

    /// Removes a namespaced attribute from `elem`. Returns `true` if removed.
    pub fn remove_attribute_ns(
        &mut self,
        elem: NodeId,
        namespace: Option<Namespace>,
        local_name: &str,
    ) -> bool {
        let Some(local_atom) = self.interner.get(local_name) else {
            return false;
        };
        if let Some(Node {
            kind: NodeKind::Element(data),
            ..
        }) = self.arena.get_mut(elem.0)
        {
            if let Some(pos) = data
                .attrs
                .iter()
                .position(|a| a.namespace == namespace && a.local_name == local_atom)
            {
                data.attrs.remove(pos);
                return true;
            }
        }
        false
    }

    /// Returns the `id` attribute value of an element, if present.
    pub fn element_id(&self, elem: NodeId) -> Option<&str> {
        self.get_attribute(elem, "id")
    }

    /// Returns `true` if `elem`'s whitespace-separated `class` list contains `class_name`.
    pub fn has_class(&self, elem: NodeId, class_name: &str) -> bool {
        self.get_attribute(elem, "class")
            .is_some_and(|classes| classes.split_ascii_whitespace().any(|c| c == class_name))
    }

    /// Validates all structural invariants across every live node in the arena:
    /// - Symmetric `first_child`/`last_child`/`prev_sibling`/`next_sibling`/`parent` links.
    /// - No cycles.
    /// - `<template>` content handles point to live `DocumentFragment` nodes.
    ///
    /// # Errors
    ///
    /// Returns a descriptive failure string if any invariant is violated.
    pub fn validate_invariants(&self) -> Result<(), String> {
        let mut child_seen = HashSet::new();
        for (idx, node) in self.arena.iter() {
            let id = NodeId(idx);
            if node.first_child.is_none() != node.last_child.is_none() {
                return Err(format!("asymmetric first/last child on {id:?}"));
            }
            if let NodeKind::Element(ref data) = node.kind {
                if let Some(tmpl) = data.template_contents {
                    match self.arena.get(tmpl.0).map(|n| &n.kind) {
                        Some(NodeKind::DocumentFragment) => {}
                        _ => {
                            return Err(format!(
                                "template {id:?} content {tmpl:?} is not a live DocumentFragment"
                            ));
                        }
                    }
                }
            }
            let mut prev: Option<NodeId> = None;
            let mut cur = node.first_child;
            let mut steps = 0_usize;
            while let Some(child) = cur {
                steps += 1;
                if steps > self.arena.len() {
                    return Err(format!("sibling cycle under {id:?}"));
                }
                if !child_seen.insert(child) {
                    return Err(format!("node {child:?} appears as child more than once"));
                }
                let child_node = self
                    .arena
                    .get(child.0)
                    .ok_or_else(|| format!("dangling child {child:?} under {id:?}"))?;
                if child_node.parent != Some(id) {
                    return Err(format!("parent mismatch on {child:?} under {id:?}"));
                }
                if child_node.prev_sibling != prev {
                    return Err(format!("prev_sibling mismatch on {child:?} under {id:?}"));
                }
                prev = Some(child);
                cur = child_node.next_sibling;
            }
            if prev != node.last_child {
                return Err(format!("last_child mismatch on {id:?}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_all_node_types_and_template_content() {
        let mut doc = Document::new();
        let div = doc.create_element("DIV").unwrap();
        assert_eq!(doc.element_name(div), Some((Namespace::Html, "div")));
        assert_eq!(doc.owner_document(div), Some(doc.id()));

        let tmpl = doc.create_element("template").unwrap();
        let content = doc.template_contents(tmpl).unwrap();
        assert_eq!(
            doc.owner_document(content),
            Some(doc.inert_template_document_id())
        );
        assert_ne!(doc.owner_document(content), Some(doc.id()));

        let svg = doc
            .create_element_ns("foreignObject", Namespace::Svg, None)
            .unwrap();
        assert_eq!(
            doc.element_name(svg),
            Some((Namespace::Svg, "foreignObject"))
        );

        let _text = doc.create_text("hello").unwrap();
        let _comment = doc.create_comment("note").unwrap();
        let _dt = doc.create_doctype("html", "", "").unwrap();
        let _frag = doc.create_document_fragment().unwrap();
        doc.validate_invariants().unwrap();
    }

    #[test]
    fn attribute_and_namespace_apis_work() {
        let mut doc = Document::new();
        let el = doc.create_element("div").unwrap();
        doc.set_attribute(el, "ID", "main").unwrap();
        doc.set_attribute(el, "class", "foo bar").unwrap();
        assert_eq!(doc.element_id(el), Some("main"));
        assert!(doc.has_class(el, "foo"));
        assert!(doc.has_class(el, "bar"));
        assert!(!doc.has_class(el, "baz"));
        assert!(doc.remove_attribute(el, "id"));
        assert!(!doc.has_attribute(el, "id"));

        let svg = doc.create_element_ns("use", Namespace::Svg, None).unwrap();
        doc.set_attribute_ns(svg, Some(Namespace::Svg), Some("xlink"), "href", "#icon")
            .unwrap();
        assert_eq!(
            doc.get_attribute_ns(svg, Some(Namespace::Svg), "href"),
            Some("#icon")
        );
        assert!(doc.remove_attribute_ns(svg, Some(Namespace::Svg), "href"));
        assert_eq!(
            doc.get_attribute_ns(svg, Some(Namespace::Svg), "href"),
            None
        );
    }
}
