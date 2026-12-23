//! O(1)-space DOM traversal iterators, queries, and `html5lib-tests` tree serialization.

use std::fmt::Write as _;

use helix_html::Namespace;

use crate::document::Document;
use crate::node::{NodeId, NodeKind};

/// Iterates over direct children of a node from first to last.
pub struct ChildrenIter<'a> {
    doc: &'a Document,
    next: Option<NodeId>,
}

impl Iterator for ChildrenIter<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        let cur = self.next?;
        self.next = self.doc.next_sibling(cur);
        Some(cur)
    }
}

/// Iterates over direct children of a node in reverse order.
pub struct ChildrenRevIter<'a> {
    doc: &'a Document,
    next: Option<NodeId>,
}

impl Iterator for ChildrenRevIter<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        let cur = self.next?;
        self.next = self.doc.previous_sibling(cur);
        Some(cur)
    }
}

/// Iterates over ancestors of a node starting from its parent up to the root.
pub struct AncestorsIter<'a> {
    doc: &'a Document,
    next: Option<NodeId>,
}

impl Iterator for AncestorsIter<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        let cur = self.next?;
        self.next = self.doc.parent_node(cur);
        Some(cur)
    }
}

/// O(1)-space preorder traversal iterator over all descendants strictly inside `root`
/// (does not yield `root` itself; does not descend into inert `<template>.content`).
pub struct DescendantsPreorder<'a> {
    doc: &'a Document,
    root: NodeId,
    cur: Option<NodeId>,
}

impl Iterator for DescendantsPreorder<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        let node = self.cur?;
        if let Some(first) = self.doc.first_child(node) {
            self.cur = Some(first);
            return Some(node);
        }
        let mut scan = node;
        loop {
            if let Some(next_sib) = self.doc.next_sibling(scan) {
                self.cur = Some(next_sib);
                break;
            }
            match self.doc.parent_node(scan) {
                Some(parent) if parent != self.root => scan = parent,
                _ => {
                    self.cur = None;
                    break;
                }
            }
        }
        Some(node)
    }
}

impl Document {
    /// Iterates over direct children of `parent` from first to last.
    pub fn children(&self, parent: NodeId) -> ChildrenIter<'_> {
        ChildrenIter {
            doc: self,
            next: self.first_child(parent),
        }
    }

    /// Iterates over direct children of `parent` from last to first.
    pub fn children_rev(&self, parent: NodeId) -> ChildrenRevIter<'_> {
        ChildrenRevIter {
            doc: self,
            next: self.last_child(parent),
        }
    }

    /// Iterates over ancestors starting from `node`'s parent up to the root.
    pub fn ancestors(&self, node: NodeId) -> AncestorsIter<'_> {
        AncestorsIter {
            doc: self,
            next: self.parent_node(node),
        }
    }

    /// Iterates over descendants of `root` in preorder using O(1) extra memory.
    pub fn descendants_preorder(&self, root: NodeId) -> DescendantsPreorder<'_> {
        DescendantsPreorder {
            doc: self,
            root,
            cur: self.first_child(root),
        }
    }

    /// Finds the first descendant element with `id == target_id` (document order).
    pub fn get_element_by_id(&self, root: NodeId, target_id: &str) -> Option<NodeId> {
        self.descendants_preorder(root)
            .find(|&id| self.element_id(id) == Some(target_id))
    }

    /// Collects all descendant elements matching `tag_name` (`"*"` matches all elements).
    pub fn get_elements_by_tag_name(&self, root: NodeId, tag_name: &str) -> Vec<NodeId> {
        let match_all = tag_name == "*";
        self.descendants_preorder(root)
            .filter(|&id| {
                self.element_name(id).is_some_and(|(ns, n)| {
                    match_all
                        || (ns == Namespace::Html && n.eq_ignore_ascii_case(tag_name))
                        || n == tag_name
                })
            })
            .collect()
    }

    /// Collects all descendant elements carrying every whitespace-separated class in `class_names`.
    pub fn get_elements_by_class_name(&self, root: NodeId, class_names: &str) -> Vec<NodeId> {
        let required: Vec<&str> = class_names.split_ascii_whitespace().collect();
        if required.is_empty() {
            return Vec::new();
        }
        self.descendants_preorder(root)
            .filter(|&id| required.iter().all(|c| self.has_class(id, c)))
            .collect()
    }

    /// Concatenates descendant `Text` node data beneath `node` per DOM `textContent`.
    pub fn text_content(&self, node: NodeId) -> String {
        let mut out = String::new();
        if let Some(NodeKind::Text(t) | NodeKind::Comment(t)) =
            self.arena.get(node.0).map(|n| &n.kind)
        {
            return t.clone();
        }
        for desc in self.descendants_preorder(node) {
            if let Some(NodeKind::Text(t)) = self.arena.get(desc.0).map(|n| &n.kind) {
                out.push_str(t);
            }
        }
        out
    }

    /// Returns `nodeValue` per WHATWG DOM §4.4 (`Some` only for `Text` and `Comment`).
    pub fn node_value(&self, node: NodeId) -> Option<&str> {
        match self.arena.get(node.0)?.kind {
            NodeKind::Text(ref t) | NodeKind::Comment(ref t) => Some(t.as_str()),
            _ => None,
        }
    }

    /// Updates `nodeValue` for `Text` and `Comment` nodes. Returns `true` if updated.
    pub fn set_node_value(&mut self, node: NodeId, value: &str) -> bool {
        if let Some(n) = self.arena.get_mut(node.0) {
            match &mut n.kind {
                NodeKind::Text(ref mut t) | NodeKind::Comment(ref mut t) => {
                    value.clone_into(t);
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    /// Replaces all children of an `Element`/`DocumentFragment` with a single `Text` node
    /// (or removes all children when `text` is empty), or updates `Text`/`Comment` data.
    ///
    /// # Errors
    /// Returns [`crate::DomError`] if `max_dom_nodes` is exceeded when allocating the new `Text` node.
    pub fn set_text_content(&mut self, node: NodeId, text: &str) -> Result<(), crate::DomError> {
        let kind_tag = match self.arena.get(node.0).map(|n| &n.kind) {
            Some(NodeKind::Text(_) | NodeKind::Comment(_)) => 1,
            Some(NodeKind::Element(_) | NodeKind::DocumentFragment) => 2,
            _ => return Ok(()),
        };
        if kind_tag == 1 {
            let _ = self.set_node_value(node, text);
            return Ok(());
        }
        while let Some(child) = self.first_child(node) {
            self.unlink_raw(child);
        }
        if !text.is_empty() {
            let text_node = self.create_text(text)?;
            self.link_before_raw(node, text_node, None);
        }
        Ok(())
    }

    /// Returns `true` if `other` is an inclusive descendant of `ancestor` per DOM §4.4 `contains()`.
    pub fn contains(&self, ancestor: NodeId, other: NodeId) -> bool {
        let mut cur = Some(other);
        while let Some(id) = cur {
            if id == ancestor {
                return true;
            }
            cur = self.parent_node(id);
        }
        false
    }

    /// Returns all attributes on `elem` in source order as `(name, value)` pairs.
    pub fn element_attributes(&self, elem: NodeId) -> Vec<(String, String)> {
        let Some(NodeKind::Element(ref data)) = self.arena.get(elem.0).map(|n| &n.kind) else {
            return Vec::new();
        };
        data.attrs
            .iter()
            .map(|a| {
                let name = self.interner.resolve(a.local_name).unwrap_or("").to_owned();
                (name, a.value.clone())
            })
            .collect()
    }

    /// Returns the first `<head>` child of `documentElement`, if any.
    pub fn head_element(&self) -> Option<NodeId> {
        let doc_el = self.document_element()?;
        self.children(doc_el)
            .find(|&id| self.element_name(id) == Some((Namespace::Html, "head")))
    }

    /// Returns the first `<body>` (or `<frameset>`) child of `documentElement`, if any.
    pub fn body_element(&self) -> Option<NodeId> {
        let doc_el = self.document_element()?;
        self.children(doc_el).find(|&id| {
            matches!(
                self.element_name(id),
                Some((Namespace::Html, "body" | "frameset"))
            )
        })
    }

    /// Returns `document.title` collapsed per HTML §3.2.5.1 (trimmed ASCII whitespace runs).
    pub fn title(&self) -> String {
        let Some(head) = self.head_element() else {
            return String::new();
        };
        let Some(title_el) = self
            .descendants_preorder(head)
            .find(|&id| self.element_name(id) == Some((Namespace::Html, "title")))
        else {
            return String::new();
        };
        self.text_content(title_el)
            .split_ascii_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Sets `document.title`, creating `<title>` inside `<head>` if needed.
    ///
    /// # Errors
    /// Returns [`crate::DomError`] if node allocation fails.
    pub fn set_title(&mut self, title: &str) -> Result<(), crate::DomError> {
        let Some(head) = self.head_element() else {
            return Ok(());
        };
        let title_el = if let Some(existing) = self
            .descendants_preorder(head)
            .find(|&id| self.element_name(id) == Some((Namespace::Html, "title")))
        {
            existing
        } else {
            let el = self.create_element("title")?;
            self.link_before_raw(head, el, None);
            el
        };
        self.set_text_content(title_el, title)
    }

    /// Serializes the direct children of `node` as HTML markup (`innerHTML` getter).
    pub fn serialize_inner_html(&self, node: NodeId) -> String {
        let mut out = String::new();
        for child in self.children(node) {
            self.serialize_html_node(child, &mut out);
        }
        out
    }

    fn serialize_html_node(&self, id: NodeId, out: &mut String) {
        let Some(node) = self.arena.get(id.0) else {
            return;
        };
        match &node.kind {
            NodeKind::Document | NodeKind::DocumentFragment => {
                for child in self.children(id) {
                    self.serialize_html_node(child, out);
                }
            }
            NodeKind::DocumentType { name, .. } => {
                let _ = write!(out, "<!DOCTYPE {name}>");
            }
            NodeKind::Text(t) => {
                for ch in t.chars() {
                    match ch {
                        '&' => out.push_str("&amp;"),
                        '<' => out.push_str("&lt;"),
                        '>' => out.push_str("&gt;"),
                        c => out.push(c),
                    }
                }
            }
            NodeKind::Comment(c) => {
                let _ = write!(out, "<!--{c}-->");
            }
            NodeKind::Element(data) => {
                let local = self.interner.resolve(data.local_name).unwrap_or("");
                let _ = write!(out, "<{local}");
                for attr in &data.attrs {
                    let k = self.interner.resolve(attr.local_name).unwrap_or("");
                    let _ = write!(out, " {k}=\"");
                    for ch in attr.value.chars() {
                        match ch {
                            '&' => out.push_str("&amp;"),
                            '"' => out.push_str("&quot;"),
                            '<' => out.push_str("&lt;"),
                            '>' => out.push_str("&gt;"),
                            c => out.push(c),
                        }
                    }
                    out.push('"');
                }
                out.push('>');
                let is_void = data.namespace == Namespace::Html
                    && matches!(
                        local,
                        "area"
                            | "base"
                            | "br"
                            | "col"
                            | "embed"
                            | "hr"
                            | "img"
                            | "input"
                            | "link"
                            | "meta"
                            | "param"
                            | "source"
                            | "track"
                            | "wbr"
                    );
                if !is_void {
                    if let Some(tmpl) = data.template_contents {
                        for child in self.children(tmpl) {
                            self.serialize_html_node(child, out);
                        }
                    } else {
                        for child in self.children(id) {
                            self.serialize_html_node(child, out);
                        }
                    }
                    let _ = write!(out, "</{local}>");
                }
            }
        }
    }

    /// Serializes the document root in the exact `html5lib-tests` `#document` format
    /// (including `|   content` for HTML `<template>` elements).
    pub fn to_html5lib_tree_string(&self) -> String {
        self.format_children_html5lib(self.root, 0)
    }

    /// Serializes a `DocumentFragment` (or any container's children) in `html5lib-tests` format.
    pub fn fragment_to_html5lib_tree_string(&self, container: NodeId) -> String {
        self.format_children_html5lib(container, 0)
    }

    fn format_children_html5lib(&self, parent: NodeId, depth: usize) -> String {
        let mut out = String::new();
        for (i, child) in self.children(parent).enumerate() {
            if i > 0 {
                out.push('\n');
            }
            self.format_node_html5lib(child, depth, &mut out);
        }
        out
    }

    fn format_node_html5lib(&self, id: NodeId, depth: usize, out: &mut String) {
        let Some(node) = self.arena.get(id.0) else {
            return;
        };
        let indent = "  ".repeat(depth);
        match &node.kind {
            NodeKind::Document | NodeKind::DocumentFragment => {}
            NodeKind::DocumentType {
                name,
                public_id,
                system_id,
            } => {
                if public_id.is_empty() && system_id.is_empty() {
                    let _ = write!(out, "| {indent}<!DOCTYPE {name}>");
                } else {
                    let _ = write!(
                        out,
                        "| {indent}<!DOCTYPE {name} \"{public_id}\" \"{system_id}\">"
                    );
                }
            }
            NodeKind::Element(data) => {
                let local = self.interner.resolve(data.local_name).unwrap_or("");
                let prefix = match data.namespace {
                    Namespace::Html => "",
                    Namespace::Svg => "svg ",
                    Namespace::MathMl => "math ",
                };
                let _ = write!(out, "| {indent}<{prefix}{local}>");
                if !data.attrs.is_empty() {
                    let mut pairs: Vec<(&str, &str)> = data
                        .attrs
                        .iter()
                        .map(|a| {
                            (
                                self.interner.resolve(a.local_name).unwrap_or(""),
                                a.value.as_str(),
                            )
                        })
                        .collect();
                    pairs.sort_by(|a, b| a.0.cmp(b.0));
                    for (k, v) in pairs {
                        let _ = write!(out, "\n| {indent}  {k}=\"{v}\"");
                    }
                }
                if let Some(tmpl_frag) = data.template_contents {
                    let _ = write!(out, "\n| {indent}  content");
                    let inner = self.format_children_html5lib(tmpl_frag, depth + 2);
                    if !inner.is_empty() {
                        out.push('\n');
                        out.push_str(&inner);
                    }
                }
                let children_str = self.format_children_html5lib(id, depth + 1);
                if !children_str.is_empty() {
                    out.push('\n');
                    out.push_str(&children_str);
                }
            }
            NodeKind::Text(text) => {
                let _ = write!(out, "| {indent}\"{text}\"");
            }
            NodeKind::Comment(data) => {
                let _ = write!(out, "| {indent}<!-- {data} -->");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_queries_and_text_content_work() {
        let mut doc = Document::new();
        let div = doc.create_element("div").unwrap();
        let p = doc.create_element("p").unwrap();
        doc.set_attribute(p, "id", "intro").unwrap();
        doc.set_attribute(p, "class", "lead hero").unwrap();
        let span = doc.create_element("span").unwrap();
        let t1 = doc.create_text("Hello ").unwrap();
        let t2 = doc.create_text("DOM").unwrap();

        doc.append_child(doc.root(), div).unwrap();
        doc.append_child(div, p).unwrap();
        doc.append_child(p, t1).unwrap();
        doc.append_child(p, span).unwrap();
        doc.append_child(span, t2).unwrap();

        assert_eq!(doc.get_element_by_id(doc.root(), "intro"), Some(p));
        assert_eq!(doc.get_elements_by_tag_name(div, "SPAN"), vec![span]);
        assert_eq!(doc.get_elements_by_class_name(div, "hero lead"), vec![p]);
        assert_eq!(doc.text_content(p), "Hello DOM");
        assert_eq!(doc.children_rev(p).collect::<Vec<_>>(), vec![span, t1]);
        assert_eq!(
            doc.ancestors(span).collect::<Vec<_>>(),
            vec![p, div, doc.root()]
        );
    }
}
