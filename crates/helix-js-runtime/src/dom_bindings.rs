//! Bridge function registrations connecting `Node`, `Document`, `Element`, `Text`, `Comment`,
//! `DocumentFragment`, and `DocumentType` directly to `helix_dom::Document`.

use std::rc::Rc;

use helix_dom::{Document, NodeId, NodeKind};
use helix_js::{JsError, JsHostCallback, JsValue};
use helix_js_bindings::{
    arg_at, require_args, to_dom_string, to_nullable_dom_string, DomExceptionName,
};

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
                let changed = st.doc.borrow_mut().set_node_value(id, &val);
                if changed {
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
                st.doc
                    .borrow_mut()
                    .set_text_content(id, &val)
                    .map_err(|e| {
                        DomExceptionName::InvalidStateError.into_js_error(e.to_string())
                    })?;
                st.invalidation.mark_structural();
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
                st.doc
                    .borrow_mut()
                    .set_attribute(id, &name, &value)
                    .map_err(|e| {
                        DomExceptionName::InvalidCharacterError.into_js_error(e.to_string())
                    })?;
                st.invalidation.mark_structural();
                Ok(JsValue::Undefined)
            }),
        ));
    }

    fns
}
