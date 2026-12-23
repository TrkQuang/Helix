//! Default arena-backed [`TreeSink`] implementation built on `helix-core::Arena`.

use std::fmt::Write as _;

use helix_core::{Arena, Atom, HelixError, Index, ResourceLimits, StringInterner};

use crate::token::{Attribute, Namespace, QuirksMode};
use crate::tree_sink::TreeSink;

/// Opaque handle referencing a [`Node`] inside an [`HtmlDocument`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub Index);

/// Kind-specific payload of an HTML document node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// Root document node.
    Document,
    /// `<!DOCTYPE ...>` node.
    Doctype {
        /// DOCTYPE name.
        name: String,
        /// Public identifier.
        public_id: String,
        /// System identifier.
        system_id: String,
    },
    /// Element node with interned local name and namespace.
    Element {
        /// Interned element local name.
        name: Atom,
        /// Element namespace (`HTML`, `SVG`, or `MathML`).
        namespace: Namespace,
        /// Element attributes.
        attrs: Vec<Attribute>,
    },
    /// Character data node.
    Text(String),
    /// Comment node.
    Comment(String),
}

/// A node stored inside [`HtmlDocument`]'s generational arena.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Node payload.
    pub kind: NodeKind,
    /// Parent node handle, if attached.
    pub parent: Option<NodeId>,
    /// Ordered child node handles.
    pub children: Vec<NodeId>,
}

/// Arena-backed HTML document tree produced by [`crate::parse_document`].
#[derive(Debug)]
pub struct HtmlDocument {
    arena: Arena<Node>,
    interner: StringInterner,
    limits: ResourceLimits,
    quirks_mode: QuirksMode,
    root: NodeId,
}

impl Default for HtmlDocument {
    fn default() -> Self {
        Self::new()
    }
}

impl HtmlDocument {
    /// Creates an empty document with default [`ResourceLimits`].
    pub fn new() -> Self {
        Self::with_limits(ResourceLimits::default())
    }

    /// Creates an empty document enforcing `limits.max_dom_nodes`.
    ///
    /// # Panics
    ///
    /// Panics only if an empty arena unexpectedly fails to allocate the root document node.
    pub fn with_limits(limits: ResourceLimits) -> Self {
        let mut arena = Arena::new();
        let root_idx = arena
            .insert(Node {
                kind: NodeKind::Document,
                parent: None,
                children: Vec::new(),
            })
            .expect("empty arena can always allocate root document node");
        Self {
            arena,
            interner: StringInterner::new(),
            limits,
            quirks_mode: QuirksMode::NoQuirks,
            root: NodeId(root_idx),
        }
    }

    /// Returns the root `Document` node handle.
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// Returns the document's quirks mode.
    pub fn quirks_mode(&self) -> QuirksMode {
        self.quirks_mode
    }

    /// Returns the node for `id`, if still live.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.arena.get(id.0)
    }

    /// Resolves an interned element name [`Atom`] to its string slice.
    pub fn resolve_atom(&self, atom: Atom) -> Option<&str> {
        self.interner.resolve(atom)
    }

    /// Returns the number of unique interned element names.
    pub fn interned_name_count(&self) -> usize {
        self.interner.len()
    }

    /// Verifies structural invariants across the entire tree (no cycles, valid parent/child links).
    ///
    /// # Errors
    ///
    /// Returns a descriptive message if any tree invariant is violated.
    pub fn validate_invariants(&self) -> Result<(), String> {
        let mut visited = 0_usize;
        let mut stack: Vec<(NodeId, Option<NodeId>)> = vec![(self.root, None)];
        while let Some((id, expected_parent)) = stack.pop() {
            visited += 1;
            if visited > self.arena.len() {
                return Err(String::from("cycle detected in document tree"));
            }
            let node = self
                .arena
                .get(id.0)
                .ok_or_else(|| format!("dangling child handle {id:?}"))?;
            if node.parent != expected_parent {
                return Err(format!(
                    "parent mismatch for {id:?}: expected {expected_parent:?}, got {:?}",
                    node.parent
                ));
            }
            for &child in &node.children {
                stack.push((child, Some(id)));
            }
        }
        Ok(())
    }

    /// Serializes the document in the exact `html5lib-tests` `#document` tree format.
    pub fn to_html5lib_tree_string(&self) -> String {
        let mut out = String::new();
        if let Some(root) = self.arena.get(self.root.0) {
            for (i, &child) in root.children.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                self.format_node(child, 0, &mut out);
            }
        }
        out
    }

    fn format_node(&self, id: NodeId, depth: usize, out: &mut String) {
        let Some(node) = self.arena.get(id.0) else {
            return;
        };
        let indent = "  ".repeat(depth);
        match &node.kind {
            NodeKind::Document => {}
            NodeKind::Doctype {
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
            NodeKind::Element {
                name,
                namespace,
                attrs,
            } => {
                let local = self.interner.resolve(*name).unwrap_or("");
                let prefix = match namespace {
                    Namespace::Html => "",
                    Namespace::Svg => "svg ",
                    Namespace::MathMl => "math ",
                };
                let _ = write!(out, "| {indent}<{prefix}{local}>");
                if !attrs.is_empty() {
                    let mut sorted: Vec<&Attribute> = attrs.iter().collect();
                    sorted.sort_by(|a, b| a.name.cmp(&b.name));
                    for attr in sorted {
                        let _ = write!(out, "\n| {indent}  {}=\"{}\"", attr.name, attr.value);
                    }
                }
                for &child in &node.children {
                    out.push('\n');
                    self.format_node(child, depth + 1, out);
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

    fn alloc_node(&mut self, kind: NodeKind) -> Result<NodeId, HelixError> {
        self.limits.check_dom_nodes(self.arena.len() + 1)?;
        let idx = self.arena.insert(Node {
            kind,
            parent: None,
            children: Vec::new(),
        })?;
        Ok(NodeId(idx))
    }
}

impl TreeSink for HtmlDocument {
    type Handle = NodeId;

    fn document(&self) -> Self::Handle {
        self.root
    }

    fn set_quirks_mode(&mut self, mode: QuirksMode) {
        self.quirks_mode = mode;
    }

    fn create_doctype(
        &mut self,
        name: Option<&str>,
        public_id: Option<&str>,
        system_id: Option<&str>,
    ) -> Result<Self::Handle, HelixError> {
        self.alloc_node(NodeKind::Doctype {
            name: name.unwrap_or_default().to_owned(),
            public_id: public_id.unwrap_or_default().to_owned(),
            system_id: system_id.unwrap_or_default().to_owned(),
        })
    }

    fn create_element(
        &mut self,
        name: &str,
        namespace: Namespace,
        attrs: Vec<Attribute>,
    ) -> Result<Self::Handle, HelixError> {
        let atom = self.interner.intern(name);
        self.alloc_node(NodeKind::Element {
            name: atom,
            namespace,
            attrs,
        })
    }

    fn create_comment(&mut self, data: &str) -> Result<Self::Handle, HelixError> {
        self.alloc_node(NodeKind::Comment(data.to_owned()))
    }

    fn append_node(&mut self, parent: Self::Handle, child: Self::Handle) -> Result<(), HelixError> {
        self.remove_from_parent(child);
        if let Some(child_node) = self.arena.get_mut(child.0) {
            child_node.parent = Some(parent);
        }
        if let Some(parent_node) = self.arena.get_mut(parent.0) {
            parent_node.children.push(child);
        }
        Ok(())
    }

    fn append_text(&mut self, parent: Self::Handle, text: &str) -> Result<(), HelixError> {
        if text.is_empty() {
            return Ok(());
        }
        let last_child = self
            .arena
            .get(parent.0)
            .and_then(|n| n.children.last().copied());
        if let Some(last) = last_child {
            if let Some(Node {
                kind: NodeKind::Text(existing),
                ..
            }) = self.arena.get_mut(last.0)
            {
                existing.push_str(text);
                return Ok(());
            }
        }
        let id = self.alloc_node(NodeKind::Text(text.to_owned()))?;
        self.append_node(parent, id)
    }

    fn insert_before(
        &mut self,
        parent: Self::Handle,
        sibling: Self::Handle,
        child: Self::Handle,
    ) -> Result<(), HelixError> {
        self.remove_from_parent(child);
        if let Some(child_node) = self.arena.get_mut(child.0) {
            child_node.parent = Some(parent);
        }
        if let Some(parent_node) = self.arena.get_mut(parent.0) {
            if let Some(pos) = parent_node.children.iter().position(|&c| c == sibling) {
                parent_node.children.insert(pos, child);
            } else {
                parent_node.children.push(child);
            }
        }
        Ok(())
    }

    fn insert_text_before(
        &mut self,
        parent: Self::Handle,
        sibling: Self::Handle,
        text: &str,
    ) -> Result<(), HelixError> {
        if text.is_empty() {
            return Ok(());
        }
        let prev_child = self.arena.get(parent.0).and_then(|n| {
            let pos = n.children.iter().position(|&c| c == sibling)?;
            pos.checked_sub(1).and_then(|i| n.children.get(i).copied())
        });
        if let Some(prev) = prev_child {
            if let Some(Node {
                kind: NodeKind::Text(existing),
                ..
            }) = self.arena.get_mut(prev.0)
            {
                existing.push_str(text);
                return Ok(());
            }
        }
        let id = self.alloc_node(NodeKind::Text(text.to_owned()))?;
        self.insert_before(parent, sibling, id)
    }

    fn remove_from_parent(&mut self, node: Self::Handle) {
        let Some(parent) = self.arena.get_mut(node.0).and_then(|n| n.parent.take()) else {
            return;
        };
        if let Some(parent_node) = self.arena.get_mut(parent.0) {
            parent_node.children.retain(|&c| c != node);
        }
    }

    fn reparent_children(&mut self, from: Self::Handle, to: Self::Handle) {
        let children = match self.arena.get_mut(from.0) {
            Some(n) => std::mem::take(&mut n.children),
            None => return,
        };
        for &child in &children {
            if let Some(cn) = self.arena.get_mut(child.0) {
                cn.parent = Some(to);
            }
        }
        if let Some(to_node) = self.arena.get_mut(to.0) {
            to_node.children.extend(children);
        }
    }

    fn add_attrs_if_missing(&mut self, target: Self::Handle, attrs: Vec<Attribute>) {
        if let Some(Node {
            kind: NodeKind::Element {
                attrs: existing, ..
            },
            ..
        }) = self.arena.get_mut(target.0)
        {
            for attr in attrs {
                if !existing.iter().any(|e| e.name == attr.name) {
                    existing.push(attr);
                }
            }
        }
    }

    fn elem_name(&self, node: Self::Handle) -> Option<(Namespace, &str)> {
        match self.arena.get(node.0)?.kind {
            NodeKind::Element {
                name, namespace, ..
            } => Some((namespace, self.interner.resolve(name)?)),
            _ => None,
        }
    }

    fn elem_attrs(&self, node: Self::Handle) -> Option<&[Attribute]> {
        match &self.arena.get(node.0)?.kind {
            NodeKind::Element { attrs, .. } => Some(attrs.as_slice()),
            _ => None,
        }
    }

    fn parent_of(&self, node: Self::Handle) -> Option<Self::Handle> {
        self.arena.get(node.0)?.parent
    }

    fn node_count(&self) -> usize {
        self.arena.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_adjacent_text_and_formats_tree() {
        let mut doc = HtmlDocument::new();
        let root = doc.document();
        let html = doc.create_element("html", Namespace::Html, vec![]).unwrap();
        let p = doc
            .create_element(
                "p",
                Namespace::Html,
                vec![Attribute::new("b", "2"), Attribute::new("a", "1")],
            )
            .unwrap();
        doc.append_node(root, html).unwrap();
        doc.append_node(html, p).unwrap();
        doc.append_text(p, "Hello ").unwrap();
        doc.append_text(p, "world").unwrap();
        assert_eq!(doc.node(p).unwrap().children.len(), 1);
        doc.validate_invariants().unwrap();
        let tree = doc.to_html5lib_tree_string();
        assert_eq!(
            tree,
            "| <html>\n|   <p>\n|     a=\"1\"\n|     b=\"2\"\n|     \"Hello world\""
        );
    }

    #[test]
    fn enforces_max_dom_nodes_limit() {
        let limits = ResourceLimits {
            max_dom_nodes: 2,
            ..ResourceLimits::default()
        };
        let mut doc = HtmlDocument::with_limits(limits);
        doc.create_element("html", Namespace::Html, vec![]).unwrap();
        let err = doc
            .create_element("body", Namespace::Html, vec![])
            .unwrap_err();
        assert!(matches!(err, HelixError::LimitExceeded { .. }));
    }

    #[test]
    fn reparents_children_and_adds_missing_attrs() {
        let mut doc = HtmlDocument::new();
        let a = doc
            .create_element("div", Namespace::Html, vec![Attribute::new("id", "1")])
            .unwrap();
        let b = doc.create_element("div", Namespace::Html, vec![]).unwrap();
        let c = doc.create_comment("note").unwrap();
        doc.append_node(a, c).unwrap();
        doc.reparent_children(a, b);
        assert_eq!(doc.node(a).unwrap().children, []);
        assert_eq!(doc.parent_of(c), Some(b));

        doc.add_attrs_if_missing(
            a,
            vec![
                Attribute::new("id", "override"),
                Attribute::new("class", "x"),
            ],
        );
        let attrs = doc.elem_attrs(a).unwrap();
        assert_eq!(
            attrs,
            &[Attribute::new("id", "1"), Attribute::new("class", "x")]
        );
    }
}
