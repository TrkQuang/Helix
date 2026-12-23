//! Adoption Agency Algorithm for recovering misnested HTML formatting elements.

use helix_core::HelixError;

use crate::token::{Namespace, TagToken};
use crate::tree_builder::state::{BuilderState, FormattingEntry};
use crate::tree_builder::tags::is_special;
use crate::tree_sink::TreeSink;

/// Runs the adoption agency algorithm for a formatting end tag `subject`.
///
/// Follows the bounded loop structure (`outer <= 8`, `inner <= 3`) so even
/// pathological inputs finish cleanly in linear-bounded time.
#[allow(clippy::too_many_lines)]
pub fn run_adoption_agency<S: TreeSink>(
    state: &mut BuilderState<S>,
    subject: &str,
) -> Result<(), HelixError> {
    if let Some(curr) = state.current() {
        let on_stack = state
            .sink
            .elem_name(curr)
            .is_some_and(|(ns, n)| ns == Namespace::Html && n == subject);
        let in_formatting = state.active_formatting.iter().any(
            |entry| matches!(entry, FormattingEntry::Element { handle, .. } if *handle == curr),
        );
        if on_stack && !in_formatting {
            state.open_elements.pop();
            return Ok(());
        }
    }

    for _outer in 0..8 {
        let Some(fmt_idx) = state
            .active_formatting
            .iter()
            .rposition(|entry| match entry {
                FormattingEntry::Marker => false,
                FormattingEntry::Element { name, .. } => name == subject,
            })
        else {
            // No matching active formatting element — close generically.
            for idx in (0..state.open_elements.len()).rev() {
                let node = state.open_elements[idx];
                let Some((ns, name)) = state.sink.elem_name(node) else {
                    continue;
                };
                if ns == Namespace::Html && name == subject {
                    state.generate_implied_end_tags(Some(subject));
                    if state.current() != Some(node) {
                        state.err("html.end-tag-mismatch", "mismatched formatting end tag");
                    }
                    state.open_elements.truncate(idx);
                    break;
                }
                if is_special(ns, name) {
                    state.err("html.unexpected-end-tag", "special stops closing");
                    break;
                }
            }
            return Ok(());
        };

        // Ensure we did not cross a marker when finding fmt_idx.
        let marker_after = state.active_formatting[fmt_idx + 1..]
            .iter()
            .any(|e| matches!(e, FormattingEntry::Marker));
        if marker_after {
            return Ok(());
        }

        let (fmt_handle, fmt_name, fmt_attrs) = match &state.active_formatting[fmt_idx] {
            FormattingEntry::Element {
                handle,
                name,
                attrs,
            } => (*handle, name.clone(), attrs.clone()),
            FormattingEntry::Marker => return Ok(()),
        };

        let Some(fmt_stack_idx) = state.open_elements.iter().rposition(|&h| h == fmt_handle) else {
            state.err("html.formatting-not-on-stack", "formatting not open");
            state.active_formatting.remove(fmt_idx);
            return Ok(());
        };

        if !state.in_scope(&fmt_name) {
            state.err("html.formatting-out-of-scope", "formatting out of scope");
            return Ok(());
        }

        let furthest_idx = state.open_elements[fmt_stack_idx + 1..]
            .iter()
            .position(|&h| {
                state
                    .sink
                    .elem_name(h)
                    .is_some_and(|(ns, n)| is_special(ns, n))
            })
            .map(|rel| fmt_stack_idx + 1 + rel);

        let Some(furthest_idx) = furthest_idx else {
            state.open_elements.truncate(fmt_stack_idx);
            state.active_formatting.remove(fmt_idx);
            return Ok(());
        };

        let furthest_block = state.open_elements[furthest_idx];
        let common_ancestor = state.open_elements[fmt_stack_idx - 1];
        let mut bookmark = fmt_idx;
        let mut node_stack_idx = furthest_idx;
        let mut last_node = furthest_block;
        let mut inner_counter = 0_u32;

        loop {
            inner_counter += 1;
            if node_stack_idx == 0 {
                break;
            }
            node_stack_idx -= 1;
            let mut node = state.open_elements[node_stack_idx];
            if node == fmt_handle {
                break;
            }

            let af_pos = state.active_formatting.iter().position(
                |e| matches!(e, FormattingEntry::Element { handle, .. } if *handle == node),
            );
            if inner_counter > 3 {
                if let Some(pos) = af_pos {
                    state.active_formatting.remove(pos);
                    if pos < bookmark {
                        bookmark -= 1;
                    }
                }
            }
            let Some(pos) = state.active_formatting.iter().position(
                |e| matches!(e, FormattingEntry::Element { handle, .. } if *handle == node),
            ) else {
                state.open_elements.remove(node_stack_idx);
                continue;
            };

            let (clone_name, clone_attrs) = match &state.active_formatting[pos] {
                FormattingEntry::Element { name, attrs, .. } => (name.clone(), attrs.clone()),
                FormattingEntry::Marker => continue,
            };
            let cloned = state
                .sink
                .create_element(&clone_name, Namespace::Html, clone_attrs)?;
            if let FormattingEntry::Element { handle, .. } = &mut state.active_formatting[pos] {
                *handle = cloned;
            }
            state.open_elements[node_stack_idx] = cloned;
            node = cloned;

            if last_node == furthest_block {
                bookmark = pos + 1;
            }
            state.sink.remove_from_parent(last_node);
            state.sink.append_node(node, last_node)?;
            last_node = node;
        }

        // Insert last_node into common_ancestor (foster-parented directly if table context).
        state.sink.remove_from_parent(last_node);
        let ancestor_is_table = state
            .sink
            .elem_name(common_ancestor)
            .is_some_and(|(ns, n)| {
                ns == Namespace::Html && matches!(n, "table" | "tbody" | "tfoot" | "thead" | "tr")
            });
        if ancestor_is_table {
            match state.foster_parent_place() {
                crate::tree_builder::state::InsertionTarget::Append(parent) => {
                    state.sink.append_node(parent, last_node)?;
                }
                crate::tree_builder::state::InsertionTarget::Before { parent, before } => {
                    state.sink.insert_before(parent, before, last_node)?;
                }
            }
        } else {
            state.sink.append_node(common_ancestor, last_node)?;
        }

        // Create a fresh clone of the formatting element and reparent furthest_block's children.
        let new_elem = state.sink.create_element(
            &TagToken {
                name: fmt_name.clone(),
                self_closing: false,
                attrs: fmt_attrs.clone(),
            }
            .name,
            Namespace::Html,
            fmt_attrs.clone(),
        )?;
        state.sink.reparent_children(furthest_block, new_elem);
        state.sink.append_node(furthest_block, new_elem)?;

        // Update active formatting list and open-element stack.
        let insert_pos = bookmark.min(state.active_formatting.len());
        state.active_formatting.insert(
            insert_pos,
            FormattingEntry::Element {
                handle: new_elem,
                name: fmt_name,
                attrs: fmt_attrs,
            },
        );
        if let Some(old_pos) = state.active_formatting.iter().position(
            |e| matches!(e, FormattingEntry::Element { handle, .. } if *handle == fmt_handle),
        ) {
            state.active_formatting.remove(old_pos);
        }

        if let Some(pos) = state.open_elements.iter().position(|&h| h == fmt_handle) {
            state.open_elements.remove(pos);
        }
        if let Some(fb_pos) = state
            .open_elements
            .iter()
            .position(|&h| h == furthest_block)
        {
            state.open_elements.insert(fb_pos + 1, new_elem);
        }
    }

    Ok(())
}
