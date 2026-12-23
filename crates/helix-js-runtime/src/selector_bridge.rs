//! Real CSS selector query bridge (`helix-css` + `helix-style`) for DOM `querySelector`,
//! `querySelectorAll`, `matches`, `closest`, `getElementById`, `getElementsByTagName`, and
//! `getElementsByClassName`.

use std::rc::Rc;

use helix_css::{CssLimits, Rule, SelectorList, Stylesheet};
use helix_dom::NodeId;
use helix_js::{JsError, JsHostCallback, JsValue};
use helix_js_bindings::{arg_at, require_args, to_dom_string, DomExceptionName};
use helix_style::{matches_selector_list, NoopStateProvider};

use crate::dom_bindings::{node_desc_to_js, require_node_key};
use crate::dom_host::SharedDomHost;

/// Parses a strict CSS selector list using `helix-css` (zero regex, zero second parser).
///
/// # Errors
/// Returns `SyntaxError` `DOMException` when `selector` is empty or invalid.
pub fn parse_dom_selector(selector: &str) -> Result<SelectorList, JsError> {
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        return Err(
            DomExceptionName::SyntaxError.into_js_error("selector string must not be empty")
        );
    }
    let synthetic = format!("{trimmed} {{}}");
    let sheet = Stylesheet::parse_with_limits(&synthetic, CssLimits::default());
    if sheet.rules.len() != 1 {
        return Err(
            DomExceptionName::SyntaxError.into_js_error(format!("invalid selector '{selector}'"))
        );
    }
    let Rule::Qualified(ref q) = sheet.rules[0] else {
        return Err(
            DomExceptionName::SyntaxError.into_js_error(format!("invalid selector '{selector}'"))
        );
    };
    if !q.declarations.is_empty() {
        return Err(
            DomExceptionName::SyntaxError.into_js_error(format!("invalid selector '{selector}'"))
        );
    }
    let Some(list) = q.selector_list.clone() else {
        return Err(
            DomExceptionName::SyntaxError.into_js_error(format!("invalid selector '{selector}'"))
        );
    };
    if list.0.is_empty() {
        return Err(
            DomExceptionName::SyntaxError.into_js_error(format!("invalid selector '{selector}'"))
        );
    }
    Ok(list)
}

/// Registers selector & DOM query bridge functions.
#[allow(clippy::too_many_lines)]
pub fn build_selector_bridge_fns(host: &SharedDomHost) -> Vec<(String, JsHostCallback)> {
    let mut fns: Vec<(String, JsHostCallback)> = Vec::new();

    // Document.getElementById
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("getElementById"),
            Box::new(move |args| {
                require_args("getElementById", args, 1)?;
                let target_id = to_dom_string(arg_at(args, 0))?;
                if target_id.is_empty() {
                    return Ok(JsValue::Null);
                }
                let found = {
                    let st = h.borrow();
                    st.ensure_alive()?;
                    let doc = st.doc.borrow();
                    doc.get_element_by_id(doc.root(), &target_id)
                };
                node_desc_to_js(&h, found)
            }),
        ));
    }

    // getElementsByTagName(rootKey, tag)
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("getElementsByTagName"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "getElementsByTagName")?;
                require_args("getElementsByTagName", args, 2)?;
                let tag = to_dom_string(arg_at(args, 1))?;
                let matches: Vec<NodeId> = {
                    let st = h.borrow();
                    let root = st.resolve_node_key(&key)?;
                    let doc = st.doc.borrow();
                    doc.get_elements_by_tag_name(root, &tag)
                };
                let mut out = Vec::with_capacity(matches.len());
                for id in matches {
                    out.push(node_desc_to_js(&h, Some(id))?);
                }
                Ok(JsValue::Array(out))
            }),
        ));
    }

    // getElementsByClassName(rootKey, names)
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("getElementsByClassName"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "getElementsByClassName")?;
                require_args("getElementsByClassName", args, 2)?;
                let names = to_dom_string(arg_at(args, 1))?;
                let matches: Vec<NodeId> = {
                    let st = h.borrow();
                    let root = st.resolve_node_key(&key)?;
                    let doc = st.doc.borrow();
                    doc.get_elements_by_class_name(root, &names)
                };
                let mut out = Vec::with_capacity(matches.len());
                for id in matches {
                    out.push(node_desc_to_js(&h, Some(id))?);
                }
                Ok(JsValue::Array(out))
            }),
        ));
    }

    // querySelector(rootKey, selector)
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("querySelector"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "querySelector")?;
                require_args("querySelector", args, 2)?;
                let selector = to_dom_string(arg_at(args, 1))?;
                let list = parse_dom_selector(&selector)?;
                let found = {
                    let st = h.borrow();
                    let root = st.resolve_node_key(&key)?;
                    let doc = st.doc.borrow();
                    doc.descendants_preorder(root).find(|&id| {
                        doc.element_name(id).is_some()
                            && matches_selector_list(&doc, id, &list, &NoopStateProvider, None)
                    })
                };
                node_desc_to_js(&h, found)
            }),
        ));
    }

    // querySelectorAll(rootKey, selector)
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("querySelectorAll"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "querySelectorAll")?;
                require_args("querySelectorAll", args, 2)?;
                let selector = to_dom_string(arg_at(args, 1))?;
                let list = parse_dom_selector(&selector)?;
                let matches: Vec<NodeId> = {
                    let st = h.borrow();
                    let root = st.resolve_node_key(&key)?;
                    let doc = st.doc.borrow();
                    doc.descendants_preorder(root)
                        .filter(|&id| {
                            doc.element_name(id).is_some()
                                && matches_selector_list(&doc, id, &list, &NoopStateProvider, None)
                        })
                        .collect()
                };
                let mut out = Vec::with_capacity(matches.len());
                for id in matches {
                    out.push(node_desc_to_js(&h, Some(id))?);
                }
                Ok(JsValue::Array(out))
            }),
        ));
    }

    // Element.matches(elemKey, selector)
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("elemMatches"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "matches")?;
                require_args("matches", args, 2)?;
                let selector = to_dom_string(arg_at(args, 1))?;
                let list = parse_dom_selector(&selector)?;
                let matched = {
                    let st = h.borrow();
                    let id = st.resolve_node_key(&key)?;
                    let doc = st.doc.borrow();
                    doc.element_name(id).is_some()
                        && matches_selector_list(&doc, id, &list, &NoopStateProvider, None)
                };
                Ok(JsValue::Bool(matched))
            }),
        ));
    }

    // Element.closest(elemKey, selector)
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("elemClosest"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "closest")?;
                require_args("closest", args, 2)?;
                let selector = to_dom_string(arg_at(args, 1))?;
                let list = parse_dom_selector(&selector)?;
                let found = {
                    let st = h.borrow();
                    let start = st.resolve_node_key(&key)?;
                    let doc = st.doc.borrow();
                    let mut cur = Some(start);
                    let mut hit = None;
                    while let Some(id) = cur {
                        if doc.element_name(id).is_some()
                            && matches_selector_list(&doc, id, &list, &NoopStateProvider, None)
                        {
                            hit = Some(id);
                            break;
                        }
                        cur = doc.parent_node(id);
                    }
                    hit
                };
                node_desc_to_js(&h, found)
            }),
        ));
    }

    fns
}
