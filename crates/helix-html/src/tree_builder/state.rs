//! Shared mutable state and stack/scope helpers for the HTML tree builder.

use helix_core::{Diagnostic, DiagnosticSink, HelixError, ResourceLimits, Severity, Subsystem};

use crate::token::{Attribute, Namespace, TagToken};
use crate::tree_builder::tags::{is_base_scope_boundary, is_implied_end_tag, is_table_context};
use crate::tree_builder::InsertionMode;
use crate::tree_sink::TreeSink;
use crate::FragmentContext;

/// An entry in the list of active formatting elements.
#[derive(Clone, Debug)]
pub enum FormattingEntry<H> {
    /// Scope barrier (`applet`, `object`, `marquee`, `template`, `td`, `th`, `caption`).
    Marker,
    /// An open formatting element alongside its original start-tag attributes for cloning.
    Element {
        /// Handle to the element in the sink.
        handle: H,
        /// Lowercased element name.
        name: String,
        /// Original attribute list (used when reconstructing or adopting).
        attrs: Vec<Attribute>,
    },
}

/// Core mutable state used by all insertion-mode handlers.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug)]
pub struct BuilderState<S: TreeSink> {
    /// Target DOM sink.
    pub sink: S,
    /// Defensive depth/node/diagnostic limits.
    pub limits: ResourceLimits,
    /// Whether `<noscript>` executes as raw text.
    pub scripting_enabled: bool,
    /// Collected non-fatal parse errors.
    pub diagnostics: DiagnosticSink,
    /// Current insertion mode.
    pub mode: InsertionMode,
    /// Mode saved while inside `Text` or `InTableText`.
    pub original_mode: InsertionMode,
    /// Stack of open template insertion modes.
    pub template_modes: Vec<InsertionMode>,
    /// Stack of currently open elements.
    pub open_elements: Vec<S::Handle>,
    /// List of active formatting elements and markers.
    pub active_formatting: Vec<FormattingEntry<S::Handle>>,
    /// Pointer to the `<head>` element once created.
    pub head_element: Option<S::Handle>,
    /// Pointer to the currently open `<form>` element.
    pub form_element: Option<S::Handle>,
    /// Whether a frameset may still replace the body.
    pub frameset_ok: bool,
    /// Whether insertions inside table contexts should be foster-parented.
    pub foster_parenting: bool,
    /// Pending character tokens collected in `InTableText`.
    pub pending_table_chars: String,
    /// Skip a single leading `\n` after `<pre>`, `<listing>`, or `<textarea>`.
    pub skip_next_newline: bool,
    /// Optional fragment parsing context element (`Some` during §13.4 fragment parsing).
    pub fragment_context: Option<FragmentContext>,
    /// Set when a non-fragment HTML `<script>` element closes outside `<template>`.
    pub completed_script: Option<S::Handle>,
}

/// Target location computed for inserting a node or text run.
#[derive(Copy, Clone, Debug)]
pub enum InsertionTarget<H> {
    /// Append to the end of `parent`.
    Append(H),
    /// Insert immediately before `before` inside `parent`.
    Before {
        /// Parent container.
        parent: H,
        /// Existing sibling before which the node is inserted.
        before: H,
    },
}

impl<S: TreeSink> BuilderState<S> {
    /// Creates a fresh builder state targeting `sink`.
    pub fn new(sink: S, limits: ResourceLimits, scripting_enabled: bool) -> Self {
        Self {
            sink,
            limits,
            scripting_enabled,
            diagnostics: DiagnosticSink::new(limits.max_diagnostics),
            mode: InsertionMode::Initial,
            original_mode: InsertionMode::Initial,
            template_modes: Vec::new(),
            open_elements: Vec::new(),
            active_formatting: Vec::new(),
            head_element: None,
            form_element: None,
            frameset_ok: true,
            foster_parenting: false,
            pending_table_chars: String::new(),
            skip_next_newline: false,
            fragment_context: None,
            completed_script: None,
        }
    }

    /// Records a parse-error warning diagnostic.
    pub fn err(&mut self, code: &'static str, message: &str) {
        self.diagnostics.record(Diagnostic {
            subsystem: Subsystem::Html,
            severity: Severity::Warning,
            code,
            message: message.to_owned(),
            span: None,
        });
    }

    /// Returns the currently open node handle (top of stack), if any.
    pub fn current(&self) -> Option<S::Handle> {
        self.open_elements.last().copied()
    }

    /// Returns `(namespace, name)` of `handle` if it is an element.
    pub fn elem_info(&self, handle: S::Handle) -> Option<(Namespace, &str)> {
        self.sink.elem_name(handle)
    }

    /// Returns `true` if the current node is an HTML element named `name`.
    pub fn current_is(&self, name: &str) -> bool {
        self.current()
            .and_then(|h| self.sink.elem_name(h))
            .is_some_and(|(ns, n)| ns == Namespace::Html && n == name)
    }

    /// Checks whether an HTML element matching `predicate` is in the specified scope.
    fn has_in_scope_by<F, B>(&self, target: F, extra_boundary: B) -> bool
    where
        F: Fn(Namespace, &str) -> bool,
        B: Fn(Namespace, &str) -> bool,
    {
        for &node in self.open_elements.iter().rev() {
            if let Some((ns, name)) = self.sink.elem_name(node) {
                if target(ns, name) {
                    return true;
                }
                if is_base_scope_boundary(ns, name) || extra_boundary(ns, name) {
                    return false;
                }
            }
        }
        false
    }

    /// Standard "in scope" check.
    pub fn in_scope(&self, name: &str) -> bool {
        self.has_in_scope_by(|ns, n| ns == Namespace::Html && n == name, |_, _| false)
    }

    /// "In button scope" check.
    pub fn in_button_scope(&self, name: &str) -> bool {
        self.has_in_scope_by(
            |ns, n| ns == Namespace::Html && n == name,
            |ns, n| ns == Namespace::Html && n == "button",
        )
    }

    /// "In list item scope" check.
    pub fn in_list_item_scope(&self, name: &str) -> bool {
        self.has_in_scope_by(
            |ns, n| ns == Namespace::Html && n == name,
            |ns, n| ns == Namespace::Html && matches!(n, "ol" | "ul"),
        )
    }

    /// "In table scope" check.
    pub fn in_table_scope(&self, name: &str) -> bool {
        for &node in self.open_elements.iter().rev() {
            if let Some((ns, n)) = self.sink.elem_name(node) {
                if ns == Namespace::Html && n == name {
                    return true;
                }
                if ns == Namespace::Html && matches!(n, "html" | "table" | "template") {
                    return false;
                }
            }
        }
        false
    }

    /// "In select scope" check.
    pub fn in_select_scope(&self, name: &str) -> bool {
        for &node in self.open_elements.iter().rev() {
            if let Some((ns, n)) = self.sink.elem_name(node) {
                if ns == Namespace::Html && n == name {
                    return true;
                }
                if ns != Namespace::Html || !matches!(n, "optgroup" | "option") {
                    return false;
                }
            }
        }
        false
    }

    /// Returns `true` if any heading (`h1`..`h6`) is in the standard scope.
    pub fn heading_in_scope(&self) -> bool {
        self.has_in_scope_by(
            |ns, n| ns == Namespace::Html && matches!(n, "h1" | "h2" | "h3" | "h4" | "h5" | "h6"),
            |_, _| false,
        )
    }

    fn resolve_append_target(&self, target: S::Handle) -> S::Handle {
        if self.sink.elem_name(target) == Some((Namespace::Html, "template")) {
            self.sink.template_contents(target)
        } else {
            target
        }
    }

    /// Computes the foster-parenting target for the most recent `<table>` (or `<template>`).
    pub fn foster_parent_place(&self) -> InsertionTarget<S::Handle> {
        let last_template_idx = self
            .open_elements
            .iter()
            .rposition(|&h| self.sink.elem_name(h) == Some((Namespace::Html, "template")));
        let last_table_idx = self
            .open_elements
            .iter()
            .rposition(|&h| self.sink.elem_name(h) == Some((Namespace::Html, "table")));

        if let Some(tmpl_idx) = last_template_idx {
            if last_table_idx.is_none_or(|tbl_idx| tmpl_idx > tbl_idx) {
                return InsertionTarget::Append(
                    self.sink.template_contents(self.open_elements[tmpl_idx]),
                );
            }
        }

        if let Some(tbl_idx) = last_table_idx {
            let table = self.open_elements[tbl_idx];
            if let Some(parent) = self.sink.parent_of(table) {
                return InsertionTarget::Before {
                    parent,
                    before: table,
                };
            }
            if tbl_idx > 0 {
                return InsertionTarget::Append(
                    self.resolve_append_target(self.open_elements[tbl_idx - 1]),
                );
            }
        }

        InsertionTarget::Append(
            self.resolve_append_target(
                self.open_elements
                    .first()
                    .copied()
                    .unwrap_or_else(|| self.sink.document()),
            ),
        )
    }

    /// Computes the appropriate insertion location, applying foster parenting when required.
    pub fn appropriate_insertion_place(&self) -> InsertionTarget<S::Handle> {
        let target = self.current().unwrap_or_else(|| self.sink.document());
        let is_table_ctx = self
            .sink
            .elem_name(target)
            .is_some_and(|(ns, n)| ns == Namespace::Html && is_table_context(n));

        if !self.foster_parenting || !is_table_ctx {
            return InsertionTarget::Append(self.resolve_append_target(target));
        }

        self.foster_parent_place()
    }

    /// Inserts an element at the appropriate place and pushes it onto the open-element stack.
    pub fn insert_element(
        &mut self,
        tag: &TagToken,
        ns: Namespace,
    ) -> Result<S::Handle, HelixError> {
        self.limits.check_dom_depth(self.open_elements.len() + 1)?;
        let handle = self.sink.create_element(&tag.name, ns, tag.attrs.clone())?;
        self.place_node(handle)?;
        self.open_elements.push(handle);
        Ok(handle)
    }

    /// Inserts an element with no attributes and pushes it onto the stack.
    pub fn insert_simple_element(
        &mut self,
        name: &str,
        ns: Namespace,
    ) -> Result<S::Handle, HelixError> {
        self.limits.check_dom_depth(self.open_elements.len() + 1)?;
        let handle = self.sink.create_element(name, ns, Vec::new())?;
        self.place_node(handle)?;
        self.open_elements.push(handle);
        Ok(handle)
    }

    /// Inserts a void/self-closing element without pushing it onto the stack.
    pub fn insert_void_element(&mut self, tag: &TagToken) -> Result<S::Handle, HelixError> {
        self.limits.check_dom_depth(self.open_elements.len() + 1)?;
        let handle = self
            .sink
            .create_element(&tag.name, Namespace::Html, tag.attrs.clone())?;
        self.place_node(handle)?;
        Ok(handle)
    }

    /// Places an already-created node at the appropriate insertion position.
    pub fn place_node(&mut self, node: S::Handle) -> Result<(), HelixError> {
        match self.appropriate_insertion_place() {
            InsertionTarget::Append(parent) => self.sink.append_node(parent, node),
            InsertionTarget::Before { parent, before } => {
                self.sink.insert_before(parent, before, node)
            }
        }
    }

    /// Inserts text at the appropriate insertion position (foster-parented if needed).
    pub fn insert_text(&mut self, text: &str) -> Result<(), HelixError> {
        if text.is_empty() {
            return Ok(());
        }
        match self.appropriate_insertion_place() {
            InsertionTarget::Append(parent) => self.sink.append_text(parent, text),
            InsertionTarget::Before { parent, before } => {
                self.sink.insert_text_before(parent, before, text)
            }
        }
    }

    /// Inserts a comment node at the appropriate insertion position.
    pub fn insert_comment(&mut self, data: &str) -> Result<(), HelixError> {
        let comment = self.sink.create_comment(data)?;
        self.place_node(comment)
    }

    /// Closes an open `<p>` element if one is in button scope.
    pub fn close_p_if_in_button_scope(&mut self) {
        if self.in_button_scope("p") {
            self.generate_implied_end_tags(Some("p"));
            self.pop_until_html("p");
        }
    }

    /// Pops open elements matching implied end tags, optionally excluding `except`.
    pub fn generate_implied_end_tags(&mut self, except: Option<&str>) {
        while let Some(top) = self.current() {
            let Some((ns, name)) = self.sink.elem_name(top) else {
                break;
            };
            if ns == Namespace::Html && is_implied_end_tag(name) && except != Some(name) {
                self.open_elements.pop();
            } else {
                break;
            }
        }
    }

    /// Pops elements until (and including) an HTML element named `target`.
    pub fn pop_until_html(&mut self, target: &str) {
        while let Some(top) = self.open_elements.pop() {
            if self.sink.elem_name(top) == Some((Namespace::Html, target)) {
                break;
            }
        }
    }

    /// Pops elements until (and including) any HTML element matching `predicate`.
    pub fn pop_until_any<F: Fn(&str) -> bool>(&mut self, predicate: F) {
        while let Some(top) = self.open_elements.pop() {
            if let Some((Namespace::Html, name)) = self.sink.elem_name(top) {
                if predicate(name) {
                    break;
                }
            }
        }
    }

    /// Pops elements down to (but keeping) a matching table context element.
    pub fn clear_stack_back_to(&mut self, targets: &[&str]) {
        while let Some(&top) = self.open_elements.last() {
            if let Some((Namespace::Html, name)) = self.sink.elem_name(top) {
                if targets.contains(&name) || name == "template" || name == "html" {
                    break;
                }
            }
            self.open_elements.pop();
        }
    }

    /// Pushes a marker onto the list of active formatting elements.
    pub fn push_formatting_marker(&mut self) {
        self.active_formatting.push(FormattingEntry::Marker);
    }

    /// Clears active formatting elements back to and including the most recent marker.
    pub fn clear_active_formatting_to_marker(&mut self) {
        while let Some(entry) = self.active_formatting.pop() {
            if matches!(entry, FormattingEntry::Marker) {
                break;
            }
        }
    }

    /// Pushes a formatting element while enforcing the Noah's Ark cap (max 3 identical entries).
    pub fn push_active_formatting(&mut self, handle: S::Handle, tag: &TagToken) {
        let mut matches_idx = Vec::new();
        for (i, entry) in self.active_formatting.iter().enumerate().rev() {
            match entry {
                FormattingEntry::Marker => break,
                FormattingEntry::Element { name, attrs, .. } => {
                    if name == &tag.name && attrs_equal_unordered(attrs, &tag.attrs) {
                        matches_idx.push(i);
                    }
                }
            }
        }
        if matches_idx.len() >= 3 {
            let earliest = *matches_idx.last().unwrap();
            self.active_formatting.remove(earliest);
        }
        self.active_formatting.push(FormattingEntry::Element {
            handle,
            name: tag.name.clone(),
            attrs: tag.attrs.clone(),
        });
    }

    /// Reconstructs closed active formatting elements before inserting content in `in body`.
    pub fn reconstruct_active_formatting(&mut self) -> Result<(), HelixError> {
        let Some(last) = self.active_formatting.last() else {
            return Ok(());
        };
        let last_handle = match last {
            FormattingEntry::Marker => return Ok(()),
            FormattingEntry::Element { handle, .. } => *handle,
        };
        if self.open_elements.contains(&last_handle) {
            return Ok(());
        }

        let mut idx = self.active_formatting.len() - 1;
        while idx > 0 {
            idx -= 1;
            match &self.active_formatting[idx] {
                FormattingEntry::Marker => {
                    idx += 1;
                    break;
                }
                FormattingEntry::Element { handle, .. } => {
                    if self.open_elements.contains(handle) {
                        idx += 1;
                        break;
                    }
                }
            }
        }

        for i in idx..self.active_formatting.len() {
            let (name, attrs) = match &self.active_formatting[i] {
                FormattingEntry::Element { name, attrs, .. } => (name.clone(), attrs.clone()),
                FormattingEntry::Marker => continue,
            };
            let tag = TagToken {
                name,
                self_closing: false,
                attrs,
            };
            let new_handle = self.insert_element(&tag, Namespace::Html)?;
            if let FormattingEntry::Element { handle, .. } = &mut self.active_formatting[i] {
                *handle = new_handle;
            }
        }
        Ok(())
    }

    /// Resets the insertion mode from the current stack of open elements.
    pub fn reset_insertion_mode(&mut self) {
        let last_idx = self.open_elements.len().saturating_sub(1);
        for (i, &node) in self.open_elements.iter().enumerate().rev() {
            let is_last = i == 0;
            let (ns, name) = if is_last {
                if let Some(ref ctx) = self.fragment_context {
                    (ctx.namespace, ctx.tag_name.as_str())
                } else {
                    match self.sink.elem_name(node) {
                        Some(pair) => pair,
                        None => continue,
                    }
                }
            } else {
                match self.sink.elem_name(node) {
                    Some(pair) => pair,
                    None => continue,
                }
            };
            if ns != Namespace::Html {
                if is_last {
                    self.mode = InsertionMode::InBody;
                    return;
                }
                continue;
            }
            match name {
                "select" => {
                    self.mode = InsertionMode::InSelect;
                    if i > 0 {
                        for &anc in self.open_elements[..i].iter().rev() {
                            match self.sink.elem_name(anc) {
                                Some((Namespace::Html, "template")) => break,
                                Some((Namespace::Html, "table")) => {
                                    self.mode = InsertionMode::InSelectInTable;
                                    break;
                                }
                                _ => {}
                            }
                        }
                    }
                    return;
                }
                "td" | "th" if !is_last || i != last_idx => {
                    self.mode = InsertionMode::InCell;
                    return;
                }
                "tr" => {
                    self.mode = InsertionMode::InRow;
                    return;
                }
                "tbody" | "thead" | "tfoot" => {
                    self.mode = InsertionMode::InTableBody;
                    return;
                }
                "caption" => {
                    self.mode = InsertionMode::InCaption;
                    return;
                }
                "colgroup" => {
                    self.mode = InsertionMode::InColumnGroup;
                    return;
                }
                "table" => {
                    self.mode = InsertionMode::InTable;
                    return;
                }
                "template" => {
                    if let Some(&tm) = self.template_modes.last() {
                        self.mode = tm;
                        return;
                    }
                }
                "head" if !is_last => {
                    self.mode = InsertionMode::InHead;
                    return;
                }
                "body" => {
                    self.mode = InsertionMode::InBody;
                    return;
                }
                "frameset" => {
                    self.mode = InsertionMode::InFrameset;
                    return;
                }
                "html" => {
                    self.mode = if self.head_element.is_none() {
                        InsertionMode::BeforeHead
                    } else {
                        InsertionMode::AfterHead
                    };
                    return;
                }
                _ => {}
            }
            if is_last {
                self.mode = InsertionMode::InBody;
                return;
            }
        }
        self.mode = InsertionMode::InBody;
    }
}

fn attrs_equal_unordered(a: &[Attribute], b: &[Attribute]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().all(|item| b.contains(item))
}
