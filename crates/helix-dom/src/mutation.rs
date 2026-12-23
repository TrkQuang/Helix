//! WHATWG DOM §4.2.4 mutation algorithms, pre-insertion validity, cloning, adoption, and normalize.

use crate::document::Document;
use crate::error::DomError;
use crate::node::{DocumentId, DomAttribute, ElementData, Node, NodeId, NodeKind};

impl Document {
    /// Checks whether `ancestor` is a host-including inclusive ancestor of `node`
    /// (also traversing through `<template>` host links).
    pub fn is_host_including_inclusive_ancestor(&self, ancestor: NodeId, node: NodeId) -> bool {
        let mut cur = Some(node);
        while let Some(id) = cur {
            if id == ancestor {
                return true;
            }
            if let Some(parent) = self.parent_node(id) {
                cur = Some(parent);
            } else {
                // Check if `id` is the inert content DocumentFragment of any <template>.
                cur = self.find_template_host(id);
            }
        }
        false
    }

    fn find_template_host(&self, frag: NodeId) -> Option<NodeId> {
        if !matches!(
            self.arena.get(frag.0).map(|n| &n.kind),
            Some(NodeKind::DocumentFragment)
        ) {
            return None;
        }
        for (idx, n) in self.arena.iter() {
            if let NodeKind::Element(ref data) = n.kind {
                if data.template_contents == Some(frag) {
                    return Some(NodeId(idx));
                }
            }
        }
        None
    }

    /// Validates WHATWG DOM §4.2.4 "ensure pre-insertion validity".
    ///
    /// # Errors
    ///
    /// Returns [`DomError::HierarchyRequestError`] or [`DomError::NotFoundError`] on violation.
    pub fn ensure_pre_insertion_validity(
        &self,
        node: NodeId,
        parent: NodeId,
        child: Option<NodeId>,
    ) -> Result<(), DomError> {
        let parent_kind = &self.arena.get(parent.0).ok_or(DomError::InvalidNode)?.kind;
        let node_kind = &self.arena.get(node.0).ok_or(DomError::InvalidNode)?.kind;

        if !matches!(
            parent_kind,
            NodeKind::Document | NodeKind::DocumentFragment | NodeKind::Element(_)
        ) {
            return Err(DomError::HierarchyRequestError(
                "parent must be Document, DocumentFragment, or Element",
            ));
        }
        if self.is_host_including_inclusive_ancestor(node, parent) {
            return Err(DomError::HierarchyRequestError(
                "cannot insert a node into itself or its descendant",
            ));
        }
        if let Some(c) = child {
            if self.parent_node(c) != Some(parent) {
                return Err(DomError::NotFoundError(
                    "reference child is not a child of parent",
                ));
            }
        }
        if !matches!(
            node_kind,
            NodeKind::DocumentFragment
                | NodeKind::DocumentType { .. }
                | NodeKind::Element(_)
                | NodeKind::Text(_)
                | NodeKind::Comment(_)
        ) {
            return Err(DomError::HierarchyRequestError("invalid child node type"));
        }
        if (matches!(node_kind, NodeKind::Text(_)) && matches!(parent_kind, NodeKind::Document))
            || (matches!(node_kind, NodeKind::DocumentType { .. })
                && !matches!(parent_kind, NodeKind::Document))
        {
            return Err(DomError::HierarchyRequestError(
                "Text cannot be child of Document and DocumentType requires Document parent",
            ));
        }

        if matches!(parent_kind, NodeKind::Document) {
            self.validate_document_child_insertion(node, node_kind, child, None)?;
        }
        Ok(())
    }

    fn validate_document_child_insertion(
        &self,
        node: NodeId,
        node_kind: &NodeKind,
        child: Option<NodeId>,
        replacing: Option<NodeId>,
    ) -> Result<(), DomError> {
        match node_kind {
            NodeKind::DocumentFragment => {
                let mut elem_count = 0_usize;
                let mut cur = self.first_child(node);
                while let Some(c) = cur {
                    match self.arena.get(c.0).map(|n| &n.kind) {
                        Some(NodeKind::Element(_)) => elem_count += 1,
                        Some(NodeKind::Text(_)) => {
                            return Err(DomError::HierarchyRequestError(
                                "fragment containing Text cannot be inserted into Document",
                            ));
                        }
                        _ => {}
                    }
                    cur = self.next_sibling(c);
                }
                if elem_count > 1 {
                    return Err(DomError::HierarchyRequestError(
                        "fragment has more than one element child for Document",
                    ));
                }
                if elem_count == 1 {
                    let doc_has_other_elem = self.has_other_doc_child(
                        self.root,
                        |k| matches!(k, NodeKind::Element(_)),
                        replacing,
                    );
                    if doc_has_other_elem {
                        return Err(DomError::HierarchyRequestError(
                            "Document already has an element child",
                        ));
                    }
                    if let Some(ref_child) = child {
                        if matches!(
                            self.arena.get(ref_child.0).map(|n| &n.kind),
                            Some(NodeKind::DocumentType { .. })
                        ) || self.has_following_doctype(ref_child)
                        {
                            return Err(DomError::HierarchyRequestError(
                                "cannot insert Document element before DocumentType",
                            ));
                        }
                    }
                }
            }
            NodeKind::Element(_) => {
                if self.has_other_doc_child(
                    self.root,
                    |k| matches!(k, NodeKind::Element(_)),
                    replacing,
                ) {
                    return Err(DomError::HierarchyRequestError(
                        "Document already has an element child",
                    ));
                }
                if let Some(ref_child) = child {
                    if matches!(
                        self.arena.get(ref_child.0).map(|n| &n.kind),
                        Some(NodeKind::DocumentType { .. })
                    ) || self.has_following_doctype(ref_child)
                    {
                        return Err(DomError::HierarchyRequestError(
                            "cannot insert element before DocumentType",
                        ));
                    }
                }
            }
            NodeKind::DocumentType { .. } => {
                if self.has_other_doc_child(
                    self.root,
                    |k| matches!(k, NodeKind::DocumentType { .. }),
                    replacing,
                ) {
                    return Err(DomError::HierarchyRequestError(
                        "Document already has a DocumentType child",
                    ));
                }
                if let Some(ref_child) = child {
                    if self.has_preceding_element(ref_child) {
                        return Err(DomError::HierarchyRequestError(
                            "cannot insert DocumentType after Document element",
                        ));
                    }
                } else if self.has_other_doc_child(
                    self.root,
                    |k| matches!(k, NodeKind::Element(_)),
                    replacing,
                ) {
                    return Err(DomError::HierarchyRequestError(
                        "cannot append DocumentType after Document element",
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn has_other_doc_child<F: Fn(&NodeKind) -> bool>(
        &self,
        parent: NodeId,
        pred: F,
        exclude: Option<NodeId>,
    ) -> bool {
        let mut cur = self.first_child(parent);
        while let Some(c) = cur {
            if Some(c) != exclude {
                if let Some(node) = self.arena.get(c.0) {
                    if pred(&node.kind) {
                        return true;
                    }
                }
            }
            cur = self.next_sibling(c);
        }
        false
    }

    fn has_following_doctype(&self, node: NodeId) -> bool {
        let mut cur = self.next_sibling(node);
        while let Some(c) = cur {
            if matches!(
                self.arena.get(c.0).map(|n| &n.kind),
                Some(NodeKind::DocumentType { .. })
            ) {
                return true;
            }
            cur = self.next_sibling(c);
        }
        false
    }

    fn has_preceding_element(&self, node: NodeId) -> bool {
        let mut cur = self.previous_sibling(node);
        while let Some(c) = cur {
            if matches!(
                self.arena.get(c.0).map(|n| &n.kind),
                Some(NodeKind::Element(_))
            ) {
                return true;
            }
            cur = self.previous_sibling(c);
        }
        false
    }

    /// Low-level intrusive unlink of `child` from its current parent.
    pub(crate) fn unlink_raw(&mut self, child: NodeId) {
        let (parent, prev, next) = match self.arena.get_mut(child.0) {
            Some(n) => {
                let p = n.parent.take();
                let pr = n.prev_sibling.take();
                let nx = n.next_sibling.take();
                (p, pr, nx)
            }
            None => return,
        };
        let Some(parent) = parent else {
            return;
        };
        if let Some(pr) = prev {
            if let Some(pn) = self.arena.get_mut(pr.0) {
                pn.next_sibling = next;
            }
        } else if let Some(par) = self.arena.get_mut(parent.0) {
            par.first_child = next;
        }
        if let Some(nx) = next {
            if let Some(nn) = self.arena.get_mut(nx.0) {
                nn.prev_sibling = prev;
            }
        } else if let Some(par) = self.arena.get_mut(parent.0) {
            par.last_child = prev;
        }
    }

    /// Low-level intrusive insert of detached `child` before `before` (or at end if `None`).
    pub(crate) fn link_before_raw(
        &mut self,
        parent: NodeId,
        child: NodeId,
        before: Option<NodeId>,
    ) {
        if before == Some(child) {
            return;
        }
        self.unlink_raw(child);
        if let Some(sib) = before {
            let prev = self.arena.get(sib.0).and_then(|n| n.prev_sibling);
            if let Some(cn) = self.arena.get_mut(child.0) {
                cn.parent = Some(parent);
                cn.prev_sibling = prev;
                cn.next_sibling = Some(sib);
            }
            if let Some(sn) = self.arena.get_mut(sib.0) {
                sn.prev_sibling = Some(child);
            }
            if let Some(pr) = prev {
                if let Some(pn) = self.arena.get_mut(pr.0) {
                    pn.next_sibling = Some(child);
                }
            } else if let Some(par) = self.arena.get_mut(parent.0) {
                par.first_child = Some(child);
            }
        } else {
            let last = self.arena.get(parent.0).and_then(|n| n.last_child);
            if let Some(cn) = self.arena.get_mut(child.0) {
                cn.parent = Some(parent);
                cn.prev_sibling = last;
                cn.next_sibling = None;
            }
            if let Some(l) = last {
                if let Some(ln) = self.arena.get_mut(l.0) {
                    ln.next_sibling = Some(child);
                }
            } else if let Some(par) = self.arena.get_mut(parent.0) {
                par.first_child = Some(child);
            }
            if let Some(par) = self.arena.get_mut(parent.0) {
                par.last_child = Some(child);
            }
        }
    }

    /// Appends `node` as the last child of `parent` (transparently moving `DocumentFragment` children).
    ///
    /// # Errors
    ///
    /// Returns [`DomError`] if pre-insertion validity fails.
    pub fn append_child(&mut self, parent: NodeId, node: NodeId) -> Result<NodeId, DomError> {
        self.insert_before(parent, node, None)
    }

    /// Inserts `node` before `reference` inside `parent` (transparently moving `DocumentFragment` children).
    ///
    /// # Errors
    ///
    /// Returns [`DomError`] if pre-insertion validity fails.
    pub fn insert_before(
        &mut self,
        parent: NodeId,
        node: NodeId,
        reference: Option<NodeId>,
    ) -> Result<NodeId, DomError> {
        self.ensure_pre_insertion_validity(node, parent, reference)?;
        let effective_ref = if reference == Some(node) {
            self.next_sibling(node)
        } else {
            reference
        };
        let is_frag = matches!(
            self.arena.get(node.0).map(|n| &n.kind),
            Some(NodeKind::DocumentFragment)
        );
        if is_frag {
            while let Some(c) = self.first_child(node) {
                self.adopt_subtree_owner(c, self.id);
                self.link_before_raw(parent, c, effective_ref);
            }
        } else {
            self.adopt_subtree_owner(node, self.id);
            self.link_before_raw(parent, node, effective_ref);
        }
        Ok(node)
    }

    /// Removes `child` from `parent`.
    ///
    /// # Errors
    ///
    /// Returns [`DomError::NotFoundError`] if `child` is not a direct child of `parent`.
    pub fn remove_child(&mut self, parent: NodeId, child: NodeId) -> Result<NodeId, DomError> {
        if self.arena.get(parent.0).is_none() || self.arena.get(child.0).is_none() {
            return Err(DomError::InvalidNode);
        }
        if self.parent_node(child) != Some(parent) {
            return Err(DomError::NotFoundError(
                "node to remove is not a child of parent",
            ));
        }
        self.unlink_raw(child);
        Ok(child)
    }

    /// Replaces `old_child` with `new_node` inside `parent`, returning `old_child`.
    ///
    /// # Errors
    ///
    /// Returns [`DomError`] if pre-replacement validity fails.
    pub fn replace_child(
        &mut self,
        parent: NodeId,
        new_node: NodeId,
        old_child: NodeId,
    ) -> Result<NodeId, DomError> {
        let parent_kind = &self.arena.get(parent.0).ok_or(DomError::InvalidNode)?.kind;
        let new_kind = &self
            .arena
            .get(new_node.0)
            .ok_or(DomError::InvalidNode)?
            .kind;
        if self.parent_node(old_child) != Some(parent) {
            return Err(DomError::NotFoundError(
                "node to replace is not a child of parent",
            ));
        }
        if self.is_host_including_inclusive_ancestor(new_node, parent) {
            return Err(DomError::HierarchyRequestError(
                "cannot replace with self or ancestor",
            ));
        }
        if (matches!(new_kind, NodeKind::Text(_)) && matches!(parent_kind, NodeKind::Document))
            || (matches!(new_kind, NodeKind::DocumentType { .. })
                && !matches!(parent_kind, NodeKind::Document))
        {
            return Err(DomError::HierarchyRequestError(
                "invalid replacement node type",
            ));
        }
        if matches!(parent_kind, NodeKind::Document) {
            self.validate_document_child_insertion(new_node, new_kind, None, Some(old_child))?;
        }

        if new_node == old_child {
            return Ok(old_child);
        }
        let next = self.next_sibling(old_child);
        let ref_node = if next == Some(new_node) {
            self.next_sibling(new_node)
        } else {
            next
        };
        self.unlink_raw(old_child);
        let is_frag = matches!(
            self.arena.get(new_node.0).map(|n| &n.kind),
            Some(NodeKind::DocumentFragment)
        );
        if is_frag {
            while let Some(c) = self.first_child(new_node) {
                self.adopt_subtree_owner(c, self.id);
                self.link_before_raw(parent, c, ref_node);
            }
        } else {
            self.adopt_subtree_owner(new_node, self.id);
            self.link_before_raw(parent, new_node, ref_node);
        }
        Ok(old_child)
    }

    /// Adopts `node` (and its subtree) into this document's ownership domain.
    ///
    /// # Errors
    ///
    /// Returns [`DomError::NotSupportedError`] if `node` is a `Document`.
    pub fn adopt_node(&mut self, node: NodeId) -> Result<NodeId, DomError> {
        if matches!(
            self.arena.get(node.0).ok_or(DomError::InvalidNode)?.kind,
            NodeKind::Document
        ) {
            return Err(DomError::NotSupportedError("cannot adopt a Document node"));
        }
        self.unlink_raw(node);
        self.adopt_subtree_owner(node, self.id);
        Ok(node)
    }

    fn adopt_subtree_owner(&mut self, root: NodeId, new_owner: DocumentId) {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let mut next_children = Vec::new();
            if let Some(n) = self.arena.get_mut(id.0) {
                n.owner_document = new_owner;
                if let NodeKind::Element(ref data) = n.kind {
                    if data.template_contents.is_some() {
                        // Template content keeps its own inert owner document ID.
                    }
                }
                let mut cur = n.first_child;
                while let Some(c) = cur {
                    next_children.push(c);
                    cur = self.arena.get(c.0).and_then(|cn| cn.next_sibling);
                }
            }
            stack.extend(next_children);
        }
    }

    /// Clones `node` within this document (deeply cloning children and `<template>.content` when `deep == true`).
    ///
    /// # Errors
    ///
    /// Returns [`DomError`] if `node` is invalid or `max_dom_nodes` is exceeded.
    pub fn clone_node(&mut self, node: NodeId, deep: bool) -> Result<NodeId, DomError> {
        self.clone_node_with_owner(node, deep, self.id)
    }

    fn clone_node_with_owner(
        &mut self,
        node: NodeId,
        deep: bool,
        owner: DocumentId,
    ) -> Result<NodeId, DomError> {
        let kind_copy = self
            .arena
            .get(node.0)
            .ok_or(DomError::InvalidNode)?
            .kind
            .clone();
        let (cloned_kind, orig_template) = match kind_copy {
            NodeKind::Document => (NodeKind::Document, None),
            NodeKind::DocumentFragment => (NodeKind::DocumentFragment, None),
            NodeKind::DocumentType {
                name,
                public_id,
                system_id,
            } => (
                NodeKind::DocumentType {
                    name,
                    public_id,
                    system_id,
                },
                None,
            ),
            NodeKind::Text(t) => (NodeKind::Text(t), None),
            NodeKind::Comment(c) => (NodeKind::Comment(c), None),
            NodeKind::Element(data) => {
                let tmpl_contents = if data.template_contents.is_some() {
                    Some(self.alloc_node(NodeKind::DocumentFragment, self.inert_template_doc_id)?)
                } else {
                    None
                };
                (
                    NodeKind::Element(ElementData {
                        local_name: data.local_name,
                        namespace: data.namespace,
                        prefix: data.prefix,
                        attrs: data.attrs,
                        template_contents: tmpl_contents,
                    }),
                    data.template_contents.zip(tmpl_contents),
                )
            }
        };

        let copy = self.alloc_node(cloned_kind, owner)?;
        if deep {
            if let Some((orig_frag, new_frag)) = orig_template {
                let mut cur = self.first_child(orig_frag);
                while let Some(c) = cur {
                    let cc = self.clone_node_with_owner(c, true, self.inert_template_doc_id)?;
                    self.link_before_raw(new_frag, cc, None);
                    cur = self.next_sibling(c);
                }
            }
            let mut cur = self.first_child(node);
            while let Some(c) = cur {
                let cc = self.clone_node_with_owner(c, true, owner)?;
                self.link_before_raw(copy, cc, None);
                cur = self.next_sibling(c);
            }
        }
        Ok(copy)
    }

    /// Deeply or shallowly imports a node subtree from `other` into `self` without modifying `other`.
    ///
    /// # Errors
    ///
    /// Returns [`DomError`] if `node` is a `Document`, invalid, or exceeds limits.
    pub fn import_node_from(
        &mut self,
        other: &Document,
        node: NodeId,
        deep: bool,
    ) -> Result<NodeId, DomError> {
        let kind = &other.arena.get(node.0).ok_or(DomError::InvalidNode)?.kind;
        if matches!(kind, NodeKind::Document) {
            return Err(DomError::NotSupportedError("cannot import a Document node"));
        }
        let copy = match kind {
            NodeKind::Document => unreachable!(),
            NodeKind::DocumentFragment => self.create_document_fragment()?,
            NodeKind::DocumentType {
                name,
                public_id,
                system_id,
            } => self.create_doctype(name, public_id, system_id)?,
            NodeKind::Text(t) => self.create_text(t)?,
            NodeKind::Comment(c) => self.create_comment(c)?,
            NodeKind::Element(data) => {
                let local = other.interner.resolve(data.local_name).unwrap_or("");
                let prefix = data.prefix.and_then(|p| other.interner.resolve(p));
                let el = self.create_element_ns(local, data.namespace, prefix)?;
                let remapped: Vec<DomAttribute> = data
                    .attrs
                    .iter()
                    .map(|a| DomAttribute {
                        local_name: self
                            .interner
                            .intern(other.interner.resolve(a.local_name).unwrap_or("")),
                        namespace: a.namespace,
                        prefix: a.prefix.map(|p| {
                            self.interner
                                .intern(other.interner.resolve(p).unwrap_or(""))
                        }),
                        value: a.value.clone(),
                    })
                    .collect();
                if let Some(Node {
                    kind: NodeKind::Element(dest),
                    ..
                }) = self.arena.get_mut(el.0)
                {
                    dest.attrs = remapped;
                }
                if deep {
                    if let (Some(src_frag), Some(dst_frag)) =
                        (data.template_contents, self.template_contents(el))
                    {
                        let mut cur = other.first_child(src_frag);
                        while let Some(c) = cur {
                            let cc = self.import_node_from(other, c, true)?;
                            self.adopt_subtree_owner(cc, self.inert_template_doc_id);
                            self.link_before_raw(dst_frag, cc, None);
                            cur = other.next_sibling(c);
                        }
                    }
                }
                el
            }
        };
        if deep {
            let mut cur = other.first_child(node);
            while let Some(c) = cur {
                let cc = self.import_node_from(other, c, true)?;
                self.link_before_raw(copy, cc, None);
                cur = other.next_sibling(c);
            }
        }
        Ok(copy)
    }

    /// Merges adjacent `Text` nodes and removes empty `Text` nodes beneath `node`.
    pub fn normalize(&mut self, node: NodeId) {
        let mut cur = self.first_child(node);
        while let Some(child) = cur {
            let next = self.next_sibling(child);
            let is_text = matches!(
                self.arena.get(child.0).map(|n| &n.kind),
                Some(NodeKind::Text(_))
            );
            if is_text {
                let is_empty = matches!(
                    self.arena.get(child.0).map(|n| &n.kind),
                    Some(NodeKind::Text(s)) if s.is_empty()
                );
                if is_empty {
                    self.unlink_raw(child);
                    self.arena.remove(child.0);
                    cur = next;
                    continue;
                }
                let mut scan = next;
                while let Some(sib) = scan {
                    let sib_next = self.next_sibling(sib);
                    let extra = match self.arena.get(sib.0).map(|n| &n.kind) {
                        Some(NodeKind::Text(s)) => s.clone(),
                        _ => break,
                    };
                    if let Some(Node {
                        kind: NodeKind::Text(base),
                        ..
                    }) = self.arena.get_mut(child.0)
                    {
                        base.push_str(&extra);
                    }
                    self.unlink_raw(sib);
                    self.arena.remove(sib.0);
                    scan = sib_next;
                }
                cur = scan;
            } else {
                self.normalize(child);
                cur = next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_pre_insertion_validity_and_transparent_fragments() {
        let mut doc = Document::new();
        let root = doc.root();
        let txt = doc.create_text("nope").unwrap();
        assert!(matches!(
            doc.append_child(root, txt),
            Err(DomError::HierarchyRequestError(_))
        ));

        let html = doc.create_element("html").unwrap();
        let body = doc.create_element("body").unwrap();
        doc.append_child(root, html).unwrap();
        doc.append_child(html, body).unwrap();
        assert!(matches!(
            doc.append_child(body, html),
            Err(DomError::HierarchyRequestError(_))
        ));

        let second_root = doc.create_element("svg").unwrap();
        assert!(matches!(
            doc.append_child(root, second_root),
            Err(DomError::HierarchyRequestError(_))
        ));

        let frag = doc.create_document_fragment().unwrap();
        let a = doc.create_element("a").unwrap();
        let b = doc.create_element("b").unwrap();
        doc.append_child(frag, a).unwrap();
        doc.append_child(frag, b).unwrap();
        doc.append_child(body, frag).unwrap();
        assert!(!doc.has_child_nodes(frag));
        assert_eq!(doc.first_child(body), Some(a));
        assert_eq!(doc.next_sibling(a), Some(b));
        doc.validate_invariants().unwrap();
    }

    #[test]
    fn clone_adopt_import_replace_and_normalize() {
        let mut doc = Document::new();
        let tmpl = doc.create_element("template").unwrap();
        let content = doc.template_contents(tmpl).unwrap();
        let p = doc.create_element("p").unwrap();
        let t1 = doc.create_text("a").unwrap();
        let t2 = doc.create_text("").unwrap();
        let t3 = doc.create_text("b").unwrap();
        doc.append_child(content, p).unwrap();
        doc.append_child(p, t1).unwrap();
        doc.append_child(p, t2).unwrap();
        doc.append_child(p, t3).unwrap();
        doc.normalize(p);
        assert_eq!(doc.first_child(p), doc.last_child(p));

        let cloned_tmpl = doc.clone_node(tmpl, true).unwrap();
        let cloned_content = doc.template_contents(cloned_tmpl).unwrap();
        assert_ne!(cloned_content, content);
        assert!(doc.has_child_nodes(cloned_content));

        let mut other = Document::new();
        let imported = other.import_node_from(&doc, cloned_tmpl, true).unwrap();
        assert_eq!(other.owner_document(imported), Some(other.id()));
        assert!(other.has_child_nodes(other.template_contents(imported).unwrap()));
        doc.validate_invariants().unwrap();
        other.validate_invariants().unwrap();
    }
}
