//! Iterative Box Tree builder transforming `Document + ComputedStyleMap` into `BoxTree`.

use helix_core::{Arena, HelixError};
use helix_css::{DisplayValue, PositionValue, WhiteSpaceValue};
use helix_dom::{Document, NodeId, NodeKind};
use helix_style::{ComputedStyle, ComputedStyleMap};

use crate::box_tree::node::{BoxId, BoxKind, FormattingContextKind, LayoutBox};
use crate::limits::LayoutLimits;

/// Arena-backed CSS Box Tree decoupled from raw DOM storage.
#[derive(Debug)]
pub struct BoxTree {
    pub(crate) arena: Arena<LayoutBox>,
    pub(crate) root: Option<BoxId>,
}

/// Iterator over direct child boxes of a [`LayoutBox`].
pub struct BoxChildrenIter<'a> {
    tree: &'a BoxTree,
    next: Option<BoxId>,
}

impl Iterator for BoxChildrenIter<'_> {
    type Item = BoxId;

    fn next(&mut self) -> Option<Self::Item> {
        let cur = self.next?;
        self.next = self.tree.get(cur).and_then(|b| b.next_sibling);
        Some(cur)
    }
}

impl BoxTree {
    /// Returns the root [`BoxId`], if the document has a visible root element.
    pub const fn root(&self) -> Option<BoxId> {
        self.root
    }

    /// Returns a shared reference to a [`LayoutBox`].
    pub fn get(&self, id: BoxId) -> Option<&LayoutBox> {
        self.arena.get(id.0)
    }

    /// Iterates over direct child boxes of `parent`.
    pub fn children(&self, parent: BoxId) -> BoxChildrenIter<'_> {
        BoxChildrenIter {
            tree: self,
            next: self.get(parent).and_then(|b| b.first_child),
        }
    }

    /// Returns total live layout boxes in the tree.
    pub fn node_count(&self) -> usize {
        self.arena.len()
    }

    /// Returns approximate in-memory arena bytes occupied by [`LayoutBox`] entries.
    pub fn memory_bytes(&self) -> usize {
        self.arena.len() * std::mem::size_of::<LayoutBox>()
    }

    /// Updates each live box's [`ComputedStyle`] in place from `styles` without
    /// rebuilding geometry (used for paint-only `StyleAndPaint` invalidation).
    pub fn refresh_styles(&mut self, doc: &Document, styles: &ComputedStyleMap) {
        for (_idx, layout_box) in self.arena.iter_mut() {
            if let Some(node_id) = layout_box.dom_node {
                if let Some(next_style) = styles.get(doc, node_id) {
                    layout_box.style = next_style.clone();
                }
            }
        }
    }

    /// Builds a CSS Box Tree from `doc` and `styles`, skipping `display: none` subtrees,
    /// inserting anonymous block boxes for mixed block+inline siblings (CSS 2.2 §9.2.1.1),
    /// and blockifying children of flex containers (CSS Flexbox Level 1 §4).
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] if `max_layout_nodes` or `max_layout_depth` is hit.
    #[allow(clippy::too_many_lines)]
    pub fn build(
        doc: &Document,
        styles: &ComputedStyleMap,
        limits: LayoutLimits,
    ) -> Result<Self, HelixError> {
        let mut tree = Self {
            arena: Arena::new(),
            root: None,
        };
        let Some(doc_elem) = doc.document_element() else {
            return Ok(tree);
        };
        let Some(root_style) = styles.get(doc, doc_elem) else {
            return Ok(tree);
        };
        if root_style.display() == DisplayValue::None {
            return Ok(tree);
        }

        let root_id = tree.alloc(
            LayoutBox::new(
                Some(doc_elem),
                BoxKind::BlockContainer,
                FormattingContextKind::Block,
                root_style.clone(),
                false,
            ),
            limits,
        )?;
        tree.root = Some(root_id);

        // Explicit stack for bounded non-recursive subtree construction.
        let mut stack: Vec<(NodeId, BoxId, usize)> = vec![(doc_elem, root_id, 1)];
        while let Some((dom_parent, box_parent, depth)) = stack.pop() {
            if depth > limits.max_layout_depth {
                return Err(HelixError::LimitExceeded {
                    resource: "layout_depth",
                    actual: depth,
                    limit: limits.max_layout_depth,
                });
            }
            let parent_kind = tree.get(box_parent).map(|b| b.kind.clone());
            let is_flex_parent = matches!(parent_kind, Some(BoxKind::FlexContainer));
            let is_block_parent = matches!(
                parent_kind,
                Some(BoxKind::BlockContainer | BoxKind::InlineBlock | BoxKind::AnonymousBlock)
            );

            // First pass: check whether a block container mixes block & inline children.
            let dom_children: Vec<NodeId> = doc.children(dom_parent).collect();
            let mut has_block_child = false;
            let mut has_inline_child = false;
            if is_block_parent {
                for &child in &dom_children {
                    match doc.node(child).map(|n| &n.kind) {
                        Some(NodeKind::Element(_)) => {
                            let Some(st) = styles.get(doc, child) else {
                                continue;
                            };
                            if st.display() == DisplayValue::None {
                                continue;
                            }
                            let oof = matches!(
                                st.position(),
                                PositionValue::Absolute | PositionValue::Fixed
                            );
                            if oof {
                                continue;
                            }
                            if is_block_display(st.display()) {
                                has_block_child = true;
                            } else {
                                has_inline_child = true;
                            }
                        }
                        Some(NodeKind::Text(t)) if !t.trim().is_empty() => {
                            has_inline_child = true;
                        }
                        _ => {}
                    }
                }
            }
            let wrap_mixed_inlines = is_block_parent && has_block_child && has_inline_child;
            let mut active_anon_block: Option<BoxId> = None;

            for child in dom_children {
                match doc.node(child).map(|n| &n.kind) {
                    Some(NodeKind::Element(_)) => {
                        let Some(st) = styles.get(doc, child) else {
                            continue;
                        };
                        if st.display() == DisplayValue::None {
                            continue;
                        }
                        let is_oof = matches!(
                            st.position(),
                            PositionValue::Absolute | PositionValue::Fixed
                        );
                        let (kind, fc) = classify_element_box(st.display(), is_flex_parent);
                        let is_blk =
                            matches!(kind, BoxKind::BlockContainer | BoxKind::FlexContainer);

                        let target_parent = if wrap_mixed_inlines && !is_blk && !is_oof {
                            if let Some(anon) = active_anon_block {
                                anon
                            } else {
                                let anon_style =
                                    anonymous_style_from(tree.get(box_parent).map(|b| &b.style));
                                let anon = tree.alloc(
                                    LayoutBox::new(
                                        None,
                                        BoxKind::AnonymousBlock,
                                        FormattingContextKind::Inline,
                                        anon_style,
                                        false,
                                    ),
                                    limits,
                                )?;
                                tree.append_child(box_parent, anon);
                                active_anon_block = Some(anon);
                                anon
                            }
                        } else {
                            if is_blk {
                                active_anon_block = None;
                            }
                            box_parent
                        };

                        let child_id = tree.alloc(
                            LayoutBox::new(Some(child), kind, fc, st.clone(), is_oof),
                            limits,
                        )?;
                        tree.append_child(target_parent, child_id);
                        stack.push((child, child_id, depth + 1));
                    }
                    Some(NodeKind::Text(text)) => {
                        if text.is_empty() {
                            continue;
                        }
                        if is_flex_parent && text.trim().is_empty() {
                            continue;
                        }
                        let parent_style = tree
                            .get(box_parent)
                            .map_or_else(ComputedStyle::initial, |b| b.style.clone());
                        let preserves_ws = matches!(
                            parent_style.inherited.white_space,
                            WhiteSpaceValue::Pre
                                | WhiteSpaceValue::PreWrap
                                | WhiteSpaceValue::BreakSpaces
                        );
                        // Skip collapsible inter-block whitespace (CSS 2.2 §9.2.2.1).
                        if is_block_parent
                            && has_block_child
                            && text.trim().is_empty()
                            && !preserves_ws
                        {
                            continue;
                        }
                        let run_style = anonymous_style_from(Some(&parent_style));
                        if is_flex_parent {
                            // CSS Flexbox 1 §4: wrap contiguous non-whitespace text in an anonymous flex item.
                            let item_id = tree.alloc(
                                LayoutBox::new(
                                    None,
                                    BoxKind::AnonymousBlock,
                                    FormattingContextKind::Inline,
                                    run_style.clone(),
                                    false,
                                ),
                                limits,
                            )?;
                            tree.append_child(box_parent, item_id);
                            let run_id = tree.alloc(
                                LayoutBox::new(
                                    Some(child),
                                    BoxKind::TextRun(text.clone()),
                                    FormattingContextKind::None,
                                    run_style,
                                    false,
                                ),
                                limits,
                            )?;
                            tree.append_child(item_id, run_id);
                        } else {
                            let target_parent = if wrap_mixed_inlines {
                                if text.trim().is_empty() && active_anon_block.is_none() {
                                    continue;
                                }
                                if let Some(anon) = active_anon_block {
                                    anon
                                } else {
                                    let anon = tree.alloc(
                                        LayoutBox::new(
                                            None,
                                            BoxKind::AnonymousBlock,
                                            FormattingContextKind::Inline,
                                            run_style.clone(),
                                            false,
                                        ),
                                        limits,
                                    )?;
                                    tree.append_child(box_parent, anon);
                                    active_anon_block = Some(anon);
                                    anon
                                }
                            } else {
                                box_parent
                            };
                            let run_id = tree.alloc(
                                LayoutBox::new(
                                    Some(child),
                                    BoxKind::TextRun(text.clone()),
                                    FormattingContextKind::None,
                                    run_style,
                                    false,
                                ),
                                limits,
                            )?;
                            tree.append_child(target_parent, run_id);
                        }
                    }
                    _ => {}
                }
            }

            // Refine block container formatting context based on actual in-flow children.
            if is_block_parent {
                let any_block = tree.children(box_parent).any(|cid| {
                    tree.get(cid)
                        .is_some_and(|b| !b.is_out_of_flow && b.is_block_level())
                });
                let any_inline = tree.children(box_parent).any(|cid| {
                    tree.get(cid)
                        .is_some_and(|b| !b.is_out_of_flow && !b.is_block_level())
                });
                if let Some(parent_box) = tree.arena.get_mut(box_parent.0) {
                    parent_box.formatting_context = if any_block {
                        FormattingContextKind::Block
                    } else if any_inline {
                        FormattingContextKind::Inline
                    } else {
                        FormattingContextKind::Block
                    };
                }
            }
        }

        Ok(tree)
    }

    pub(crate) fn alloc(
        &mut self,
        node: LayoutBox,
        limits: LayoutLimits,
    ) -> Result<BoxId, HelixError> {
        limits.check_layout_nodes(self.arena.len() + 1)?;
        Ok(BoxId(self.arena.insert(node)?))
    }

    pub(crate) fn append_child(&mut self, parent: BoxId, child: BoxId) {
        let prev_last = self.arena.get(parent.0).and_then(|p| p.last_child);
        if let Some(c) = self.arena.get_mut(child.0) {
            c.parent = Some(parent);
            c.prev_sibling = prev_last;
            c.next_sibling = None;
        }
        if let Some(old_last) = prev_last {
            if let Some(prev) = self.arena.get_mut(old_last.0) {
                prev.next_sibling = Some(child);
            }
        } else if let Some(p) = self.arena.get_mut(parent.0) {
            p.first_child = Some(child);
        }
        if let Some(p) = self.arena.get_mut(parent.0) {
            p.last_child = Some(child);
        }
    }
}

fn is_block_display(display: DisplayValue) -> bool {
    matches!(
        display,
        DisplayValue::Block
            | DisplayValue::Flex
            | DisplayValue::Grid
            | DisplayValue::Table
            | DisplayValue::ListItem
    )
}

fn classify_element_box(
    display: DisplayValue,
    is_flex_parent: bool,
) -> (BoxKind, FormattingContextKind) {
    match display {
        DisplayValue::Flex | DisplayValue::InlineFlex => {
            (BoxKind::FlexContainer, FormattingContextKind::Flex)
        }
        DisplayValue::InlineBlock => (BoxKind::InlineBlock, FormattingContextKind::Block),
        DisplayValue::Inline if is_flex_parent => {
            // CSS Flexbox 1 §4: inline flex items are blockified.
            (BoxKind::BlockContainer, FormattingContextKind::Block)
        }
        DisplayValue::Inline => (BoxKind::InlineBox, FormattingContextKind::Inline),
        _ => (BoxKind::BlockContainer, FormattingContextKind::Block),
    }
}

/// Anonymous boxes inherit inheritable properties (`Rc::clone`) and take initial reset values.
fn anonymous_style_from(parent: Option<&ComputedStyle>) -> ComputedStyle {
    let mut base = ComputedStyle::initial();
    if let Some(p) = parent {
        base.inherited = std::rc::Rc::clone(&p.inherited);
    }
    base.reset.display = DisplayValue::Block;
    base
}
