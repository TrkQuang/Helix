//! Bridge function registrations connecting `Node`, `Document`, `Element`, `Text`, `Comment`,
//! `DocumentFragment`, and `DocumentType` directly to `helix_dom::Document`.

use std::rc::Rc;

use helix_dom::{parse_html_fragment_standalone, Document, DomError, NodeId, NodeKind};
use helix_html::{FragmentContext, Namespace, ParseOptions};
use helix_js::{JsError, JsHostCallback, JsValue};
use helix_js_bindings::{
    arg_at, require_args, to_boolean, to_dom_string, to_nullable_dom_string, DomExceptionName,
};

fn map_dom_error(err: DomError) -> JsError {
    match err {
        DomError::HierarchyRequestError(m) => {
            DomExceptionName::HierarchyRequestError.into_js_error(m)
        }
        DomError::NotFoundError(m) => DomExceptionName::NotFoundError.into_js_error(m),
        DomError::NotSupportedError(m) => DomExceptionName::NotSupportedError.into_js_error(m),
        DomError::InvalidNode => DomExceptionName::InvalidStateError.into_js_error("invalid node"),
        DomError::LimitExceeded(h) => {
            DomExceptionName::InvalidStateError.into_js_error(h.to_string())
        }
        DomError::EventError(e) => DomExceptionName::InvalidStateError.into_js_error(e.to_string()),
    }
}

use crate::dom_host::{node_type_code, SharedDomHost};

/// Builds a JS descriptor object `{ key, nodeType, name }` or `null` for an optional node.
///
/// # Errors
/// Returns [`JsError`] if the host is disposed, the node is stale, or the handle limit is reached.
pub fn node_desc_to_js(host: &SharedDomHost, node: Option<NodeId>) -> Result<JsValue, JsError> {
    let Some(id) = node else {
        return Ok(JsValue::Null);
    };
    let (key, node_type, name) = host.borrow_mut().intern_node_descriptor(id)?;
    Ok(JsValue::Object(vec![
        (String::from("key"), JsValue::String(key)),
        (String::from("nodeType"), JsValue::Int(node_type)),
        (String::from("name"), JsValue::String(name)),
    ]))
}

pub(crate) fn require_node_key(
    args: &[JsValue],
    idx: usize,
    method: &str,
) -> Result<String, JsError> {
    require_args(method, args, idx + 1)?;
    match arg_at(args, idx) {
        JsValue::String(s) => Ok(s.clone()),
        _ => {
            Err(DomExceptionName::TypeError
                .into_js_error(format!("{method}: expected node handle")))
        }
    }
}

fn read_doc<R>(host: &SharedDomHost, f: impl FnOnce(&Document) -> R) -> Result<R, JsError> {
    let st = host.borrow();
    st.ensure_alive()?;
    let doc = st.doc.borrow();
    Ok(f(&doc))
}

fn read_node_doc<R>(
    host: &SharedDomHost,
    key: &str,
    f: impl FnOnce(&Document, NodeId) -> R,
) -> Result<R, JsError> {
    let st = host.borrow();
    let id = st.resolve_node_key(key)?;
    let doc = st.doc.borrow();
    Ok(f(&doc, id))
}

fn mutate_doc<R>(
    host: &SharedDomHost,
    f: impl FnOnce(&mut Document) -> Result<R, JsError>,
) -> Result<R, JsError> {
    let st = host.borrow();
    st.ensure_alive()?;
    let mut doc = st.doc.borrow_mut();
    f(&mut doc)
}

/// Registers all core DOM node, document, and element read/factory bridge functions.
#[allow(clippy::too_many_lines)]
pub fn build_dom_bridge_fns(host: &SharedDomHost) -> Vec<(String, JsHostCallback)> {
    let mut fns: Vec<(String, JsHostCallback)> = Vec::new();

    // Handle reclamation from JS FinalizationRegistry
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("releaseHandle"),
            Box::new(move |args| {
                if let Some(JsValue::String(k)) = args.first() {
                    return Ok(JsValue::Bool(h.borrow_mut().release_node_key(k)));
                }
                Ok(JsValue::Bool(false))
            }),
        ));
    }

    // Document root & element accessors
    for (name, op) in [
        ("docRoot", 0_u8),
        ("docElement", 1_u8),
        ("docHead", 2_u8),
        ("docBody", 3_u8),
    ] {
        let h = Rc::clone(host);
        fns.push((
            String::from(name),
            Box::new(move |_| {
                let target = read_doc(&h, |doc| match op {
                    0 => Some(doc.root()),
                    1 => doc.document_element(),
                    2 => doc.head_element(),
                    _ => doc.body_element(),
                })?;
                node_desc_to_js(&h, target)
            }),
        ));
    }

    // Document title & URL
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("docGetTitle"),
            Box::new(move |_| Ok(JsValue::String(read_doc(&h, Document::title)?))),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("docSetTitle"),
            Box::new(move |args| {
                let title = to_dom_string(arg_at(args, 0))?;
                mutate_doc(&h, |doc| {
                    doc.set_title(&title).map_err(|e| {
                        DomExceptionName::InvalidStateError.into_js_error(e.to_string())
                    })
                })?;
                h.borrow_mut().invalidation.title = true;
                Ok(JsValue::Undefined)
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("docUrl"),
            Box::new(move |_| {
                let st = h.borrow();
                st.ensure_alive()?;
                Ok(JsValue::String(st.doc_url.as_str().to_owned()))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("docWrite"),
            Box::new(move |args| {
                let text = to_dom_string(arg_at(args, 0))?;
                let mut st = h.borrow_mut();
                st.ensure_alive()?;
                if !st.parser_insertion_open {
                    // Safely ignore document.write() outside an active parser insertion point.
                    return Ok(JsValue::Bool(false));
                }
                let next_depth = st.doc_write_depth.saturating_add(1);
                st.limits.check_document_write_depth(next_depth)?;
                st.doc_write_depth = next_depth;
                if !text.is_empty() {
                    st.pending_doc_writes.push(text);
                    st.invalidation.mark_structural();
                    st.computed_cache_dirty = true;
                }
                Ok(JsValue::Bool(true))
            }),
        ));
    }

    // Document factories
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("createElement"),
            Box::new(move |args| {
                require_args("document.createElement", args, 1)?;
                let tag = to_dom_string(arg_at(args, 0))?;
                if tag.is_empty()
                    || tag
                        .chars()
                        .any(|c| c.is_ascii_whitespace() || c == '<' || c == '>')
                {
                    return Err(DomExceptionName::InvalidCharacterError
                        .into_js_error(format!("invalid element name '{tag}'")));
                }
                let node_id = mutate_doc(&h, |doc| {
                    doc.create_element(&tag).map_err(|e| {
                        DomExceptionName::InvalidStateError.into_js_error(e.to_string())
                    })
                })?;
                node_desc_to_js(&h, Some(node_id))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("createTextNode"),
            Box::new(move |args| {
                let data = if args.is_empty() {
                    String::new()
                } else {
                    to_dom_string(arg_at(args, 0))?
                };
                let node_id = mutate_doc(&h, |doc| {
                    doc.create_text(&data).map_err(|e| {
                        DomExceptionName::InvalidStateError.into_js_error(e.to_string())
                    })
                })?;
                node_desc_to_js(&h, Some(node_id))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("createComment"),
            Box::new(move |args| {
                let data = if args.is_empty() {
                    String::new()
                } else {
                    to_dom_string(arg_at(args, 0))?
                };
                let node_id = mutate_doc(&h, |doc| {
                    doc.create_comment(&data).map_err(|e| {
                        DomExceptionName::InvalidStateError.into_js_error(e.to_string())
                    })
                })?;
                node_desc_to_js(&h, Some(node_id))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("createDocumentFragment"),
            Box::new(move |_| {
                let node_id = mutate_doc(&h, |doc| {
                    doc.create_document_fragment().map_err(|e| {
                        DomExceptionName::InvalidStateError.into_js_error(e.to_string())
                    })
                })?;
                node_desc_to_js(&h, Some(node_id))
            }),
        ));
    }

    // Node accessors
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("nodeInfo"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "nodeInfo")?;
                let (node_type, node_name, is_connected, has_children) =
                    read_node_doc(&h, &key, |doc, id| {
                        let Some(node) = doc.node(id) else {
                            return (0, String::new(), false, false);
                        };
                        let node_type = node_type_code(&node.kind);
                        let node_name = match &node.kind {
                            NodeKind::Element(data) => doc
                                .resolve_atom(data.local_name)
                                .unwrap_or("")
                                .to_ascii_uppercase(),
                            NodeKind::Text(_) => String::from("#text"),
                            NodeKind::Comment(_) => String::from("#comment"),
                            NodeKind::Document => String::from("#document"),
                            NodeKind::DocumentFragment => String::from("#document-fragment"),
                            NodeKind::DocumentType { name, .. } => name.clone(),
                        };
                        (
                            node_type,
                            node_name,
                            doc.is_connected(id),
                            doc.has_child_nodes(id),
                        )
                    })?;
                Ok(JsValue::Object(vec![
                    (String::from("nodeType"), JsValue::Int(node_type)),
                    (String::from("nodeName"), JsValue::String(node_name)),
                    (String::from("isConnected"), JsValue::Bool(is_connected)),
                    (String::from("hasChildNodes"), JsValue::Bool(has_children)),
                ]))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("nodeValueGet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "nodeValue")?;
                let val = read_node_doc(&h, &key, |doc, id| {
                    doc.node_value(id).map(ToOwned::to_owned)
                })?;
                Ok(val.map_or(JsValue::Null, JsValue::String))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("nodeValueSet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "nodeValue")?;
                let val = to_nullable_dom_string(arg_at(args, 1))?.unwrap_or_default();
                let mut st = h.borrow_mut();
                let id = st.resolve_node_key(&key)?;
                let old = st.doc.borrow().node_value(id).map(ToOwned::to_owned);
                let changed = st.doc.borrow_mut().set_node_value(id, &val);
                if changed {
                    let max_r = st.limits.max_mutation_records;
                    let doc_ref = Rc::clone(&st.doc);
                    st.mutation_observers.notify_character_data(
                        &doc_ref.borrow(),
                        id,
                        old.as_deref(),
                        max_r,
                    );
                    st.invalidation.mark_structural();
                }
                Ok(JsValue::Undefined)
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("nodeTextContentGet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "textContent")?;
                let val = read_node_doc(&h, &key, |doc, id| match doc.node(id).map(|n| &n.kind) {
                    Some(NodeKind::Document | NodeKind::DocumentType { .. }) | None => None,
                    Some(_) => Some(doc.text_content(id)),
                })?;
                Ok(val.map_or(JsValue::Null, JsValue::String))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("nodeTextContentSet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "textContent")?;
                let val = to_nullable_dom_string(arg_at(args, 1))?.unwrap_or_default();
                let mut st = h.borrow_mut();
                let id = st.resolve_node_key(&key)?;
                let is_char_data =
                    st.doc.borrow().node(id).is_some_and(|n| {
                        matches!(n.kind, NodeKind::Text(_) | NodeKind::Comment(_))
                    });
                let old_val = st.doc.borrow().node_value(id).map(ToOwned::to_owned);
                let removed: Vec<NodeId> = st.doc.borrow().children(id).collect();
                st.doc
                    .borrow_mut()
                    .set_text_content(id, &val)
                    .map_err(|e| {
                        DomExceptionName::InvalidStateError.into_js_error(e.to_string())
                    })?;
                let max_r = st.limits.max_mutation_records;
                let doc_ref = Rc::clone(&st.doc);
                if is_char_data {
                    st.mutation_observers.notify_character_data(
                        &doc_ref.borrow(),
                        id,
                        old_val.as_deref(),
                        max_r,
                    );
                } else {
                    let added: Vec<NodeId> = doc_ref.borrow().children(id).collect();
                    st.mutation_observers.notify_child_list(
                        &doc_ref.borrow(),
                        id,
                        &added,
                        &removed,
                        max_r,
                    );
                }
                st.invalidation.mark_structural();
                st.computed_cache_dirty = true;
                Ok(JsValue::Undefined)
            }),
        ));
    }

    // Node links
    for (js_name, op) in [
        ("parentNode", 0_u8),
        ("parentElement", 1_u8),
        ("firstChild", 2_u8),
        ("lastChild", 3_u8),
        ("nextSibling", 4_u8),
        ("previousSibling", 5_u8),
    ] {
        let h = Rc::clone(host);
        fns.push((
            String::from(js_name),
            Box::new(move |args| {
                let key = require_node_key(args, 0, js_name)?;
                let target = read_node_doc(&h, &key, |doc, id| match op {
                    0 => doc.parent_node(id),
                    1 => doc.parent_node(id).filter(|&p| {
                        matches!(doc.node(p).map(|n| &n.kind), Some(NodeKind::Element(_)))
                    }),
                    2 => doc.first_child(id),
                    3 => doc.last_child(id),
                    4 => doc.next_sibling(id),
                    _ => doc.previous_sibling(id),
                })?;
                node_desc_to_js(&h, target)
            }),
        ));
    }

    // childNodes snapshot
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("childNodes"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "childNodes")?;
                let kids: Vec<NodeId> =
                    read_node_doc(&h, &key, |doc, id| doc.children(id).collect())?;
                let mut out = Vec::with_capacity(kids.len());
                for kid in kids {
                    out.push(node_desc_to_js(&h, Some(kid))?);
                }
                Ok(JsValue::Array(out))
            }),
        ));
    }

    // Element basic properties
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("elemTagName"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "tagName")?;
                let tag = read_node_doc(&h, &key, |doc, id| {
                    doc.element_name(id)
                        .map_or_default(|(_, n)| n.to_ascii_uppercase())
                })?;
                Ok(JsValue::String(tag))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("elemLocalName"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "localName")?;
                let tag = read_node_doc(&h, &key, |doc, id| {
                    doc.element_name(id).map_or_default(|(_, n)| n.to_owned())
                })?;
                Ok(JsValue::String(tag))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("elemGetAttr"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "getAttribute")?;
                require_args("getAttribute", args, 2)?;
                let name = to_dom_string(arg_at(args, 1))?;
                let val = read_node_doc(&h, &key, |doc, id| {
                    doc.get_attribute(id, &name).map(ToOwned::to_owned)
                })?;
                Ok(val.map_or(JsValue::Null, JsValue::String))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("elemSetAttr"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "setAttribute")?;
                require_args("setAttribute", args, 3)?;
                let name = to_dom_string(arg_at(args, 1))?;
                let value = to_dom_string(arg_at(args, 2))?;
                let mut st = h.borrow_mut();
                let id = st.resolve_node_key(&key)?;
                let old = st
                    .doc
                    .borrow()
                    .get_attribute(id, &name)
                    .map(ToOwned::to_owned);
                st.doc
                    .borrow_mut()
                    .set_attribute(id, &name, &value)
                    .map_err(map_dom_error)?;
                let max_r = st.limits.max_mutation_records;
                let doc_ref = Rc::clone(&st.doc);
                st.mutation_observers.notify_attribute(
                    &doc_ref.borrow(),
                    id,
                    &name,
                    old.as_deref(),
                    max_r,
                );
                st.invalidation.mark_structural();
                st.computed_cache_dirty = true;
                Ok(JsValue::Undefined)
            }),
        ));
    }

    // Attribute removal / check / list
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("elemRemoveAttr"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "removeAttribute")?;
                require_args("removeAttribute", args, 2)?;
                let name = to_dom_string(arg_at(args, 1))?;
                let mut st = h.borrow_mut();
                let id = st.resolve_node_key(&key)?;
                let old = st
                    .doc
                    .borrow()
                    .get_attribute(id, &name)
                    .map(ToOwned::to_owned);
                let removed = st.doc.borrow_mut().remove_attribute(id, &name);
                if removed {
                    let max_r = st.limits.max_mutation_records;
                    let doc_ref = Rc::clone(&st.doc);
                    st.mutation_observers.notify_attribute(
                        &doc_ref.borrow(),
                        id,
                        &name,
                        old.as_deref(),
                        max_r,
                    );
                    st.invalidation.mark_structural();
                    st.computed_cache_dirty = true;
                }
                Ok(JsValue::Undefined)
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("elemHasAttr"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "hasAttribute")?;
                require_args("hasAttribute", args, 2)?;
                let name = to_dom_string(arg_at(args, 1))?;
                let has = read_node_doc(&h, &key, |doc, id| doc.has_attribute(id, &name))?;
                Ok(JsValue::Bool(has))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("elemAttrs"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "attributes")?;
                let pairs = read_node_doc(&h, &key, Document::element_attributes)?;
                let out = pairs
                    .into_iter()
                    .map(|(k, v)| {
                        JsValue::Object(vec![
                            (String::from("name"), JsValue::String(k)),
                            (String::from("value"), JsValue::String(v)),
                        ])
                    })
                    .collect();
                Ok(JsValue::Array(out))
            }),
        ));
    }

    // Tree manipulation: appendChild, insertBefore, removeChild, replaceChild
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("appendChild"),
            Box::new(move |args| {
                let parent_key = require_node_key(args, 0, "appendChild")?;
                let child_key = require_node_key(args, 1, "appendChild")?;
                let child_id = {
                    let mut st = h.borrow_mut();
                    let parent_id = st.resolve_node_key(&parent_key)?;
                    let child_id = st.resolve_node_key(&child_key)?;
                    let is_frag = matches!(
                        st.doc.borrow().node(child_id).map(|n| &n.kind),
                        Some(NodeKind::DocumentFragment)
                    );
                    let added: Vec<NodeId> = if is_frag {
                        st.doc.borrow().children(child_id).collect()
                    } else {
                        vec![child_id]
                    };
                    st.doc
                        .borrow_mut()
                        .append_child(parent_id, child_id)
                        .map_err(map_dom_error)?;
                    let max_r = st.limits.max_mutation_records;
                    let doc_ref = Rc::clone(&st.doc);
                    st.mutation_observers.notify_child_list(
                        &doc_ref.borrow(),
                        parent_id,
                        &added,
                        &[],
                        max_r,
                    );
                    st.invalidation.mark_structural();
                    st.computed_cache_dirty = true;
                    child_id
                };
                node_desc_to_js(&h, Some(child_id))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("insertBefore"),
            Box::new(move |args| {
                let parent_key = require_node_key(args, 0, "insertBefore")?;
                let node_key = require_node_key(args, 1, "insertBefore")?;
                let ref_opt = match arg_at(args, 2) {
                    JsValue::Null | JsValue::Undefined => None,
                    JsValue::String(s) => Some(s.clone()),
                    _ => {
                        return Err(DomExceptionName::TypeError
                            .into_js_error("insertBefore: invalid reference node"))
                    }
                };
                let node_id = {
                    let mut st = h.borrow_mut();
                    let parent_id = st.resolve_node_key(&parent_key)?;
                    let node_id = st.resolve_node_key(&node_key)?;
                    let ref_id = match ref_opt {
                        Some(ref rk) => Some(st.resolve_node_key(rk)?),
                        None => None,
                    };
                    st.doc
                        .borrow_mut()
                        .insert_before(parent_id, node_id, ref_id)
                        .map_err(map_dom_error)?;
                    st.invalidation.mark_structural();
                    node_id
                };
                node_desc_to_js(&h, Some(node_id))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("removeChild"),
            Box::new(move |args| {
                let parent_key = require_node_key(args, 0, "removeChild")?;
                let child_key = require_node_key(args, 1, "removeChild")?;
                let child_id = {
                    let mut st = h.borrow_mut();
                    let parent_id = st.resolve_node_key(&parent_key)?;
                    let child_id = st.resolve_node_key(&child_key)?;
                    st.doc
                        .borrow_mut()
                        .remove_child(parent_id, child_id)
                        .map_err(map_dom_error)?;
                    let max_r = st.limits.max_mutation_records;
                    let doc_ref = Rc::clone(&st.doc);
                    st.mutation_observers.notify_child_list(
                        &doc_ref.borrow(),
                        parent_id,
                        &[],
                        &[child_id],
                        max_r,
                    );
                    st.invalidation.mark_structural();
                    st.computed_cache_dirty = true;
                    child_id
                };
                node_desc_to_js(&h, Some(child_id))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("replaceChild"),
            Box::new(move |args| {
                let parent_key = require_node_key(args, 0, "replaceChild")?;
                let new_key = require_node_key(args, 1, "replaceChild")?;
                let old_key = require_node_key(args, 2, "replaceChild")?;
                let old_id = {
                    let mut st = h.borrow_mut();
                    let parent_id = st.resolve_node_key(&parent_key)?;
                    let new_id = st.resolve_node_key(&new_key)?;
                    let old_id = st.resolve_node_key(&old_key)?;
                    st.doc
                        .borrow_mut()
                        .replace_child(parent_id, new_id, old_id)
                        .map_err(map_dom_error)?;
                    st.invalidation.mark_structural();
                    old_id
                };
                node_desc_to_js(&h, Some(old_id))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("cloneNode"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "cloneNode")?;
                let deep = to_boolean(arg_at(args, 1));
                let cloned = {
                    let st = h.borrow();
                    let id = st.resolve_node_key(&key)?;
                    let out = st
                        .doc
                        .borrow_mut()
                        .clone_node(id, deep)
                        .map_err(map_dom_error)?;
                    out
                };
                node_desc_to_js(&h, Some(cloned))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("nodeContains"),
            Box::new(move |args| {
                let a_key = require_node_key(args, 0, "contains")?;
                let Some(JsValue::String(b_key)) = args.get(1) else {
                    return Ok(JsValue::Bool(false));
                };
                let ok = {
                    let st = h.borrow();
                    let a_id = st.resolve_node_key(&a_key)?;
                    let Ok(b_id) = st.resolve_node_key(b_key) else {
                        return Ok(JsValue::Bool(false));
                    };
                    let doc = st.doc.borrow();
                    doc.contains(a_id, b_id)
                };
                Ok(JsValue::Bool(ok))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("nodeNormalize"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "normalize")?;
                let mut st = h.borrow_mut();
                let id = st.resolve_node_key(&key)?;
                st.doc.borrow_mut().normalize(id);
                st.invalidation.mark_structural();
                st.computed_cache_dirty = true;
                Ok(JsValue::Undefined)
            }),
        ));
    }

    // Element traversal helpers
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("elemChildren"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "children")?;
                let kids: Vec<NodeId> = read_node_doc(&h, &key, |doc, id| {
                    doc.children(id)
                        .filter(|&c| {
                            matches!(doc.node(c).map(|n| &n.kind), Some(NodeKind::Element(_)))
                        })
                        .collect()
                })?;
                let mut out = Vec::with_capacity(kids.len());
                for kid in kids {
                    out.push(node_desc_to_js(&h, Some(kid))?);
                }
                Ok(JsValue::Array(out))
            }),
        ));
    }
    for (name, op) in [
        ("firstElementChild", 0_u8),
        ("lastElementChild", 1_u8),
        ("nextElementSibling", 2_u8),
        ("previousElementSibling", 3_u8),
    ] {
        let h = Rc::clone(host);
        fns.push((
            String::from(name),
            Box::new(move |args| {
                let key = require_node_key(args, 0, name)?;
                let found = read_node_doc(&h, &key, |doc, id| match op {
                    0 => doc.children(id).find(|&c| doc.element_name(c).is_some()),
                    1 => doc
                        .children_rev(id)
                        .find(|&c| doc.element_name(c).is_some()),
                    2 => {
                        let mut cur = doc.next_sibling(id);
                        while let Some(s) = cur {
                            if doc.element_name(s).is_some() {
                                return Some(s);
                            }
                            cur = doc.next_sibling(s);
                        }
                        None
                    }
                    _ => {
                        let mut cur = doc.previous_sibling(id);
                        while let Some(s) = cur {
                            if doc.element_name(s).is_some() {
                                return Some(s);
                            }
                            cur = doc.previous_sibling(s);
                        }
                        None
                    }
                })?;
                node_desc_to_js(&h, found)
            }),
        ));
    }

    // innerHTML getter & setter (uses real helix-dom HTML fragment parser!)
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("innerHtmlGet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "innerHTML")?;
                let html = read_node_doc(&h, &key, Document::serialize_inner_html)?;
                Ok(JsValue::String(html))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("innerHtmlSet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "innerHTML")?;
                let markup = to_nullable_dom_string(arg_at(args, 1))?.unwrap_or_default();
                let mut st = h.borrow_mut();
                let id = st.resolve_node_key(&key)?;
                let (ns, local) = {
                    let doc = st.doc.borrow();
                    match doc.element_name(id) {
                        Some((ns, n)) => (ns, n.to_owned()),
                        None => (Namespace::Html, String::from("div")),
                    }
                };
                let ctx = FragmentContext::new(&local, ns);
                let parsed = parse_html_fragment_standalone(&ctx, &markup, ParseOptions::default());
                let (frag_doc, frag_root) = parsed.document;
                let mut doc = st.doc.borrow_mut();
                while let Some(child) = doc.first_child(id) {
                    let _ = doc.remove_child(id, child);
                }
                let kids: Vec<NodeId> = frag_doc.children(frag_root).collect();
                for kid in kids {
                    let imported = doc
                        .import_node_from(&frag_doc, kid, true)
                        .map_err(map_dom_error)?;
                    doc.append_child(id, imported).map_err(map_dom_error)?;
                }
                drop(doc);
                st.invalidation.mark_structural();
                st.computed_cache_dirty = true;
                Ok(JsValue::Undefined)
            }),
        ));
    }

    fns
}
