//! Direct `helix_html::TreeSink` implementation and HTML document/fragment entry points.

use helix_core::HelixError;
use helix_html::{
    parse_fragment_into_sink, parse_into_sink, Attribute, FragmentContext, Namespace, ParseOptions,
    ParseResult, QuirksMode, TreeSink,
};

use crate::document::Document;
use crate::error::DomError;
use crate::node::{Node, NodeId, NodeKind};

impl TreeSink for Document {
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
        self.alloc_node(
            NodeKind::DocumentType {
                name: name.unwrap_or_default().to_owned(),
                public_id: public_id.unwrap_or_default().to_owned(),
                system_id: system_id.unwrap_or_default().to_owned(),
            },
            self.id,
        )
    }

    fn create_element(
        &mut self,
        name: &str,
        namespace: Namespace,
        attrs: Vec<Attribute>,
    ) -> Result<Self::Handle, HelixError> {
        let el = self
            .create_element_ns(name, namespace, None)
            .map_err(|e| match e {
                DomError::LimitExceeded(h) => h,
                other => panic!("unexpected element creation error: {other}"),
            })?;
        for attr in attrs {
            let _ = self.set_attribute_ns(el, None, None, &attr.name, &attr.value);
        }
        Ok(el)
    }

    fn create_comment(&mut self, data: &str) -> Result<Self::Handle, HelixError> {
        self.alloc_node(NodeKind::Comment(data.to_owned()), self.id)
    }

    fn append_node(&mut self, parent: Self::Handle, child: Self::Handle) -> Result<(), HelixError> {
        self.link_before_raw(parent, child, None);
        Ok(())
    }

    fn append_text(&mut self, parent: Self::Handle, text: &str) -> Result<(), HelixError> {
        if text.is_empty() {
            return Ok(());
        }
        if let Some(last) = self.last_child(parent) {
            if let Some(Node {
                kind: NodeKind::Text(existing),
                ..
            }) = self.arena.get_mut(last.0)
            {
                existing.push_str(text);
                return Ok(());
            }
        }
        let owner = self.owner_document(parent).unwrap_or(self.id);
        let id = self.alloc_node(NodeKind::Text(text.to_owned()), owner)?;
        self.link_before_raw(parent, id, None);
        Ok(())
    }

    fn insert_before(
        &mut self,
        parent: Self::Handle,
        sibling: Self::Handle,
        child: Self::Handle,
    ) -> Result<(), HelixError> {
        self.link_before_raw(parent, child, Some(sibling));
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
        if let Some(prev) = self.previous_sibling(sibling) {
            if let Some(Node {
                kind: NodeKind::Text(existing),
                ..
            }) = self.arena.get_mut(prev.0)
            {
                existing.push_str(text);
                return Ok(());
            }
        }
        let owner = self.owner_document(parent).unwrap_or(self.id);
        let id = self.alloc_node(NodeKind::Text(text.to_owned()), owner)?;
        self.link_before_raw(parent, id, Some(sibling));
        Ok(())
    }

    fn remove_from_parent(&mut self, node: Self::Handle) {
        self.unlink_raw(node);
    }

    fn reparent_children(&mut self, from: Self::Handle, to: Self::Handle) {
        while let Some(child) = self.first_child(from) {
            self.link_before_raw(to, child, None);
        }
    }

    fn add_attrs_if_missing(&mut self, target: Self::Handle, attrs: Vec<Attribute>) {
        for attr in attrs {
            if self.get_attribute_ns(target, None, &attr.name).is_none() {
                let _ = self.set_attribute_ns(target, None, None, &attr.name, &attr.value);
            }
        }
    }

    fn elem_name(&self, node: Self::Handle) -> Option<(Namespace, &str)> {
        self.element_name(node)
    }

    fn elem_attrs(&self, _node: Self::Handle) -> Option<&[Attribute]> {
        // TreeBuilder does not read raw Attribute slices from DOM sinks.
        None
    }

    fn parent_of(&self, node: Self::Handle) -> Option<Self::Handle> {
        self.parent_node(node)
    }

    fn node_count(&self) -> usize {
        self.arena.len()
    }

    fn template_contents(&self, template: Self::Handle) -> Self::Handle {
        self.template_contents(template).unwrap_or(template)
    }
}

impl Document {
    /// Parses a complete HTML document directly into a `helix-dom` [`Document`].
    pub fn parse_html(html: &str) -> ParseResult<Self> {
        Self::parse_html_with_options(html, ParseOptions::default())
    }

    /// Parses a complete HTML document with explicit [`ParseOptions`].
    pub fn parse_html_with_options(html: &str, options: ParseOptions) -> ParseResult<Self> {
        let doc = Self::with_limits(options.limits);
        parse_into_sink(html, doc, options)
    }

    /// Parses an HTML fragment in the context of `context_elem` (e.g. for `innerHTML`),
    /// returning a new `DocumentFragment` owned by `self`.
    ///
    /// # Errors
    ///
    /// Returns [`DomError`] if `context_elem` is not an element or parsing hits limits.
    pub fn parse_html_fragment(
        &mut self,
        context_elem: NodeId,
        html: &str,
    ) -> Result<NodeId, DomError> {
        let (ns, name) = self
            .element_name(context_elem)
            .ok_or(DomError::NotSupportedError(
                "context node must be an element",
            ))?;
        let ctx = FragmentContext::new(name, ns);
        let res = parse_html_fragment_standalone(
            &ctx,
            html,
            ParseOptions {
                limits: self.limits,
                ..ParseOptions::default()
            },
        );
        if let Some(err) = res.aborted {
            return Err(DomError::LimitExceeded(err));
        }
        let (temp_doc, temp_frag) = res.document;
        self.import_node_from(&temp_doc, temp_frag, true)
    }
}

/// Parses an HTML fragment into a standalone `(Document, fragment_node_id)` pair.
///
/// # Panics
///
/// Panics if the document's `max_dom_nodes` limit cannot accommodate the returned
/// `DocumentFragment` container node.
pub fn parse_html_fragment_standalone(
    context: &FragmentContext,
    html: &str,
    options: ParseOptions,
) -> ParseResult<(Document, NodeId)> {
    let doc = Document::with_limits(options.limits);
    let res = parse_fragment_into_sink(html, context, doc, options);
    let (mut doc, synthetic_root) = res.document;
    let frag = doc
        .create_document_fragment()
        .expect("fragment container allocation");
    doc.reparent_children(synthetic_root, frag);
    // Clean up detached synthetic wrapper elements so only fragment nodes remain live.
    if let Some(parent) = doc.parent_node(synthetic_root) {
        doc.unlink_raw(synthetic_root);
        doc.arena.remove(synthetic_root.0);
        doc.arena.remove(parent.0);
    } else {
        doc.arena.remove(synthetic_root.0);
    }
    ParseResult {
        document: (doc, frag),
        diagnostics: res.diagnostics,
        aborted: res.aborted,
    }
}
