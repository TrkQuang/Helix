//! Body, select, template, frameset, and trailing insertion modes.

use helix_core::HelixError;

use crate::token::{Namespace, Token};
use crate::tree_builder::adoption::run_adoption_agency;
use crate::tree_builder::state::{BuilderState, FormattingEntry};
use crate::tree_builder::tags::{
    closes_p_element, is_ascii_ws_str, is_formatting_element, is_heading, is_special,
    is_void_element, strips_leading_newline,
};
use crate::tree_builder::InsertionMode;
use crate::tree_sink::TreeSink;

fn is_foreign_breakout_tag(tag: &crate::token::TagToken) -> bool {
    if matches!(
        tag.name.as_str(),
        "b" | "big"
            | "blockquote"
            | "body"
            | "br"
            | "center"
            | "code"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "em"
            | "embed"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "head"
            | "hr"
            | "i"
            | "img"
            | "li"
            | "listing"
            | "menu"
            | "meta"
            | "nobr"
            | "ol"
            | "p"
            | "pre"
            | "ruby"
            | "s"
            | "small"
            | "span"
            | "strong"
            | "strike"
            | "sub"
            | "sup"
            | "table"
            | "tt"
            | "u"
            | "ul"
            | "var"
    ) {
        return true;
    }
    tag.name == "font"
        && tag
            .attrs
            .iter()
            .any(|a| matches!(a.name.as_str(), "color" | "face" | "size"))
}

fn adjust_svg_tag_name(name: &str) -> &str {
    match name {
        "foreignobject" => "foreignObject",
        "lineargradient" => "linearGradient",
        "radialgradient" => "radialGradient",
        "clippath" => "clipPath",
        "textpath" => "textPath",
        "altglyph" => "altGlyph",
        "animatecolor" => "animateColor",
        "animatemotion" => "animateMotion",
        "animatetransform" => "animateTransform",
        "fecomponenttransfer" => "feComponentTransfer",
        "fecomposite" => "feComposite",
        "fedisplacementmap" => "feDisplacementMap",
        "fegaussianblur" => "feGaussianBlur",
        "femerge" => "feMerge",
        "femergenode" => "feMergeNode",
        "fespotlight" => "feSpotLight",
        "glyphref" => "glyphRef",
        "patterncontentunits" => "patternContentUnits",
        "viewbox" => "viewBox",
        other => other,
    }
}

enum ForeignOutcome {
    Consumed,
    Fallthrough,
}

fn handle_foreign_content<S: TreeSink>(
    state: &mut BuilderState<S>,
    ns: Namespace,
    token: &Token,
) -> Result<ForeignOutcome, HelixError> {
    match token {
        Token::Characters(text) => {
            let mut cleaned = String::with_capacity(text.len());
            for ch in text.chars() {
                if ch == '\0' {
                    state.err("html.unexpected-null-character", "null in foreign content");
                    cleaned.push('\u{FFFD}');
                } else {
                    cleaned.push(ch);
                }
            }
            if !is_ascii_ws_str(&cleaned) {
                state.frameset_ok = false;
            }
            state.insert_text(&cleaned)?;
            Ok(ForeignOutcome::Consumed)
        }
        Token::Comment(data) => {
            state.insert_comment(data)?;
            Ok(ForeignOutcome::Consumed)
        }
        Token::Doctype(_) => {
            state.err("html.doctype-in-foreign", "doctype in foreign content");
            Ok(ForeignOutcome::Consumed)
        }
        Token::StartTag(tag) => {
            if is_foreign_breakout_tag(tag) {
                while let Some(&top) = state.open_elements.last() {
                    let Some((top_ns, top_name)) = state.sink.elem_name(top) else {
                        break;
                    };
                    let is_integration = (top_ns == Namespace::Svg
                        && matches!(top_name, "foreignObject" | "desc" | "title"))
                        || (top_ns == Namespace::MathMl && top_name == "annotation-xml");
                    if top_ns == Namespace::Html || is_integration {
                        break;
                    }
                    state.open_elements.pop();
                }
                return Ok(ForeignOutcome::Fallthrough);
            }
            let mut adjusted = tag.clone();
            if ns == Namespace::Svg {
                adjust_svg_tag_name(&tag.name).clone_into(&mut adjusted.name);
            }
            state.insert_element(&adjusted, ns)?;
            if adjusted.self_closing {
                state.open_elements.pop();
            }
            Ok(ForeignOutcome::Consumed)
        }
        Token::EndTag(tag) => {
            let mut idx = state.open_elements.len();
            while idx > 0 {
                idx -= 1;
                let node = state.open_elements[idx];
                let Some((node_ns, node_name)) = state.sink.elem_name(node) else {
                    break;
                };
                if node_ns == Namespace::Html {
                    return Ok(ForeignOutcome::Fallthrough);
                }
                if node_name.eq_ignore_ascii_case(&tag.name) {
                    state.open_elements.truncate(idx);
                    return Ok(ForeignOutcome::Consumed);
                }
            }
            Ok(ForeignOutcome::Consumed)
        }
        Token::Eof => Ok(ForeignOutcome::Fallthrough),
    }
}

/// Handles tokens in `InBody` mode (routing foreign SVG/MathML content when active).
#[allow(clippy::too_many_lines)]
pub fn handle_in_body<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    if let Some((ns, cur_name)) = state.current().and_then(|h| state.elem_info(h)) {
        if ns != Namespace::Html {
            let cur_is_html_integration = (ns == Namespace::Svg
                && matches!(cur_name, "foreignObject" | "desc" | "title"))
                || (ns == Namespace::MathMl && cur_name == "annotation-xml");
            if !cur_is_html_integration
                && matches!(
                    handle_foreign_content(state, ns, &token)?,
                    ForeignOutcome::Consumed
                )
            {
                return Ok(None);
            }
        }
    }

    match token {
        Token::Characters(mut text) => {
            if state.skip_next_newline {
                state.skip_next_newline = false;
                if text.starts_with('\n') {
                    text.remove(0);
                }
            }
            if text.is_empty() {
                return Ok(None);
            }
            state.reconstruct_active_formatting()?;
            // Strip null characters in HTML body content.
            if text.contains('\0') {
                state.err("html.unexpected-null-character", "null in body");
                text.retain(|c| c != '\0');
            }
            if !text.is_empty() {
                if !is_ascii_ws_str(&text) {
                    state.frameset_ok = false;
                }
                state.insert_text(&text)?;
            }
            Ok(None)
        }
        Token::Comment(data) => {
            state.insert_comment(&data)?;
            Ok(None)
        }
        Token::Doctype(_) => {
            state.err("html.unexpected-doctype", "doctype in body");
            Ok(None)
        }
        Token::StartTag(tag) => {
            let name = tag.name.as_str();
            match name {
                "html" => {
                    state.err("html.duplicate-html-start", "unexpected <html>");
                    if let Some(&html) = state.open_elements.first() {
                        state.sink.add_attrs_if_missing(html, tag.attrs);
                    }
                    Ok(None)
                }
                "body" => {
                    state.err("html.duplicate-body-start", "unexpected <body>");
                    if state.open_elements.len() >= 2 {
                        let body = state.open_elements[1];
                        if state.sink.elem_name(body) == Some((Namespace::Html, "body")) {
                            state.frameset_ok = false;
                            state.sink.add_attrs_if_missing(body, tag.attrs);
                        }
                    }
                    Ok(None)
                }
                "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script"
                | "style" | "template" | "title" => {
                    crate::tree_builder::handle_in_head(state, Token::StartTag(tag))
                }
                "p" | "address" | "article" | "aside" | "blockquote" | "center" | "details"
                | "dialog" | "dir" | "div" | "dl" | "fieldset" | "figcaption" | "figure"
                | "footer" | "header" | "hgroup" | "main" | "menu" | "nav" | "ol" | "search"
                | "section" | "summary" | "ul" => {
                    state.close_p_if_in_button_scope();
                    state.insert_element(&tag, Namespace::Html)?;
                    Ok(None)
                }
                h if is_heading(h) => {
                    state.close_p_if_in_button_scope();
                    if state
                        .current()
                        .and_then(|c| state.elem_info(c))
                        .is_some_and(|(ns, n)| ns == Namespace::Html && is_heading(n))
                    {
                        state.err("html.nested-heading", "nested heading closed");
                        state.open_elements.pop();
                    }
                    state.insert_element(&tag, Namespace::Html)?;
                    Ok(None)
                }
                "pre" | "listing" => {
                    state.close_p_if_in_button_scope();
                    state.insert_element(&tag, Namespace::Html)?;
                    state.skip_next_newline = true;
                    state.frameset_ok = false;
                    Ok(None)
                }
                "form" => {
                    if state.form_element.is_some() {
                        state.err("html.nested-form", "ignored nested <form>");
                        return Ok(None);
                    }
                    state.close_p_if_in_button_scope();
                    let h = state.insert_element(&tag, Namespace::Html)?;
                    state.form_element = Some(h);
                    Ok(None)
                }
                "li" => {
                    state.frameset_ok = false;
                    for &node in state.open_elements.iter().rev() {
                        let Some((ns, n)) = state.sink.elem_name(node) else {
                            continue;
                        };
                        if ns == Namespace::Html && n == "li" {
                            state.generate_implied_end_tags(Some("li"));
                            state.pop_until_html("li");
                            break;
                        }
                        if is_special(ns, n) && !matches!(n, "address" | "div" | "p") {
                            break;
                        }
                    }
                    state.close_p_if_in_button_scope();
                    state.insert_element(&tag, Namespace::Html)?;
                    Ok(None)
                }
                "dd" | "dt" => {
                    state.frameset_ok = false;
                    for &node in state.open_elements.iter().rev() {
                        let Some((ns, n)) = state.sink.elem_name(node) else {
                            continue;
                        };
                        if ns == Namespace::Html && matches!(n, "dd" | "dt") {
                            let target = if n == "dd" { "dd" } else { "dt" };
                            state.generate_implied_end_tags(Some(target));
                            state.pop_until_html(target);
                            break;
                        }
                        if is_special(ns, n) && !matches!(n, "address" | "div" | "p") {
                            break;
                        }
                    }
                    state.close_p_if_in_button_scope();
                    state.insert_element(&tag, Namespace::Html)?;
                    Ok(None)
                }
                "button" => {
                    if state.in_scope("button") {
                        state.err("html.nested-button", "closed previous <button>");
                        state.generate_implied_end_tags(None);
                        state.pop_until_html("button");
                    }
                    state.reconstruct_active_formatting()?;
                    state.insert_element(&tag, Namespace::Html)?;
                    state.frameset_ok = false;
                    Ok(None)
                }
                "a" => {
                    if let Some(prev_a) = state.active_formatting.iter().rev().find_map(|e| match e
                    {
                        FormattingEntry::Element { handle, name, .. } if name == "a" => {
                            Some(*handle)
                        }
                        FormattingEntry::Marker | FormattingEntry::Element { .. } => None,
                    }) {
                        // Only run if no marker separates the previous <a>.
                        let marker_after = state
                            .active_formatting
                            .iter()
                            .rev()
                            .any(|e| matches!(e, FormattingEntry::Marker));
                        if !marker_after || state.active_formatting.iter().rev().take_while(|e| !matches!(e, FormattingEntry::Marker)).any(|e| matches!(e, FormattingEntry::Element { handle, .. } if *handle == prev_a)) {
                            run_adoption_agency(state, "a")?;
                            state.active_formatting.retain(|e| {
                                !matches!(e, FormattingEntry::Element { handle, .. } if *handle == prev_a)
                            });
                            state.open_elements.retain(|&h| h != prev_a);
                        }
                    }
                    state.reconstruct_active_formatting()?;
                    let h = state.insert_element(&tag, Namespace::Html)?;
                    state.push_active_formatting(h, &tag);
                    Ok(None)
                }
                fmt if is_formatting_element(fmt) => {
                    state.reconstruct_active_formatting()?;
                    let h = state.insert_element(&tag, Namespace::Html)?;
                    state.push_active_formatting(h, &tag);
                    Ok(None)
                }
                "table" => {
                    state.close_p_if_in_button_scope();
                    state.insert_element(&tag, Namespace::Html)?;
                    state.frameset_ok = false;
                    state.mode = InsertionMode::InTable;
                    Ok(None)
                }
                "hr" => {
                    state.close_p_if_in_button_scope();
                    state.insert_void_element(&tag)?;
                    state.frameset_ok = false;
                    Ok(None)
                }
                "area" | "br" | "embed" | "img" | "keygen" | "wbr" => {
                    state.reconstruct_active_formatting()?;
                    state.insert_void_element(&tag)?;
                    state.frameset_ok = false;
                    Ok(None)
                }
                "input" => {
                    let is_hidden = tag
                        .attrs
                        .iter()
                        .any(|a| a.name == "type" && a.value.eq_ignore_ascii_case("hidden"));
                    state.reconstruct_active_formatting()?;
                    state.insert_void_element(&tag)?;
                    if !is_hidden {
                        state.frameset_ok = false;
                    }
                    Ok(None)
                }
                "param" | "source" | "track" => {
                    state.insert_void_element(&tag)?;
                    Ok(None)
                }
                "select" => {
                    state.reconstruct_active_formatting()?;
                    state.insert_element(&tag, Namespace::Html)?;
                    state.frameset_ok = false;
                    state.mode = if matches!(
                        state.mode,
                        InsertionMode::InTable
                            | InsertionMode::InCaption
                            | InsertionMode::InTableBody
                            | InsertionMode::InRow
                            | InsertionMode::InCell
                    ) {
                        InsertionMode::InSelectInTable
                    } else {
                        InsertionMode::InSelect
                    };
                    Ok(None)
                }
                "optgroup" | "option" => {
                    if state.current_is("option") {
                        state.open_elements.pop();
                    }
                    state.reconstruct_active_formatting()?;
                    state.insert_element(&tag, Namespace::Html)?;
                    Ok(None)
                }
                "textarea" => {
                    state.insert_element(&tag, Namespace::Html)?;
                    state.skip_next_newline = true;
                    state.frameset_ok = false;
                    state.original_mode = state.mode;
                    state.mode = InsertionMode::Text;
                    Ok(None)
                }
                "xmp" => {
                    state.close_p_if_in_button_scope();
                    state.reconstruct_active_formatting()?;
                    state.frameset_ok = false;
                    state.insert_element(&tag, Namespace::Html)?;
                    state.original_mode = state.mode;
                    state.mode = InsertionMode::Text;
                    Ok(None)
                }
                "iframe" | "noembed" => {
                    state.frameset_ok = false;
                    state.insert_element(&tag, Namespace::Html)?;
                    state.original_mode = state.mode;
                    state.mode = InsertionMode::Text;
                    Ok(None)
                }
                "plaintext" => {
                    state.close_p_if_in_button_scope();
                    state.insert_element(&tag, Namespace::Html)?;
                    Ok(None)
                }
                "svg" => {
                    state.reconstruct_active_formatting()?;
                    let h = state.insert_element(&tag, Namespace::Svg)?;
                    if tag.self_closing {
                        state.open_elements.pop();
                        let _ = h;
                    }
                    Ok(None)
                }
                "math" => {
                    state.reconstruct_active_formatting()?;
                    let h = state.insert_element(&tag, Namespace::MathMl)?;
                    if tag.self_closing {
                        state.open_elements.pop();
                        let _ = h;
                    }
                    Ok(None)
                }
                "applet" | "marquee" | "object" => {
                    state.reconstruct_active_formatting()?;
                    state.insert_element(&tag, Namespace::Html)?;
                    state.push_formatting_marker();
                    state.frameset_ok = false;
                    Ok(None)
                }
                "frameset" => {
                    if state.frameset_ok && state.open_elements.len() >= 2 {
                        let body = state.open_elements[1];
                        state.sink.remove_from_parent(body);
                        state.open_elements.truncate(1);
                        state.insert_element(&tag, Namespace::Html)?;
                        state.mode = InsertionMode::InFrameset;
                    }
                    Ok(None)
                }
                _ => {
                    state.reconstruct_active_formatting()?;
                    if closes_p_element(name) {
                        state.close_p_if_in_button_scope();
                    }
                    let ns = state
                        .current()
                        .and_then(|c| state.elem_info(c))
                        .map_or(Namespace::Html, |(ns, _)| ns);
                    let _ = state.insert_element(&tag, ns)?;
                    if ns != Namespace::Html && tag.self_closing {
                        state.open_elements.pop();
                    }
                    if strips_leading_newline(name) {
                        state.skip_next_newline = true;
                    }
                    if is_void_element(name) {
                        state.open_elements.pop();
                    }
                    Ok(None)
                }
            }
        }
        Token::EndTag(tag) => handle_in_body_end_tag(state, &tag.name),
        Token::Eof => Ok(None),
    }
}

#[allow(clippy::too_many_lines)]
fn handle_in_body_end_tag<S: TreeSink>(
    state: &mut BuilderState<S>,
    name: &str,
) -> Result<Option<Token>, HelixError> {
    match name {
        "body" => {
            if state.in_scope("body") {
                state.mode = InsertionMode::AfterBody;
            }
            Ok(None)
        }
        "html" => {
            if state.in_scope("body") {
                state.mode = InsertionMode::AfterBody;
                return Ok(Some(Token::EndTag(crate::token::TagToken {
                    name: String::from("html"),
                    self_closing: false,
                    attrs: Vec::new(),
                })));
            }
            Ok(None)
        }
        "p" => {
            if !state.in_button_scope("p") {
                state.err("html.unmatched-p-end", "implicit <p></p>");
                state.insert_simple_element("p", Namespace::Html)?;
            }
            state.generate_implied_end_tags(Some("p"));
            state.pop_until_html("p");
            Ok(None)
        }
        "li" => {
            if state.in_list_item_scope("li") {
                state.generate_implied_end_tags(Some("li"));
                state.pop_until_html("li");
            }
            Ok(None)
        }
        "dd" | "dt" => {
            if state.in_scope(name) {
                state.generate_implied_end_tags(Some(name));
                state.pop_until_html(name);
            }
            Ok(None)
        }
        "form" => {
            let node = state.form_element.take();
            if let Some(form) = node {
                if state.in_scope("form") {
                    state.generate_implied_end_tags(None);
                    state.open_elements.retain(|&h| h != form);
                }
            }
            Ok(None)
        }
        h if is_heading(h) => {
            if state.heading_in_scope() {
                state.generate_implied_end_tags(None);
                state.pop_until_any(is_heading);
            }
            Ok(None)
        }
        "address" | "article" | "aside" | "blockquote" | "button" | "center" | "details"
        | "dialog" | "dir" | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer"
        | "header" | "hgroup" | "listing" | "main" | "menu" | "nav" | "ol" | "pre" | "search"
        | "section" | "summary" | "ul" => {
            if state.in_scope(name) {
                state.generate_implied_end_tags(None);
                state.pop_until_html(name);
            }
            Ok(None)
        }
        "applet" | "marquee" | "object" => {
            if state.in_scope(name) {
                state.generate_implied_end_tags(None);
                state.pop_until_html(name);
                state.clear_active_formatting_to_marker();
            }
            Ok(None)
        }
        fmt if is_formatting_element(fmt) => {
            run_adoption_agency(state, fmt)?;
            Ok(None)
        }
        "template" => {
            crate::tree_builder::handle_in_head(
                state,
                Token::EndTag(crate::token::TagToken {
                    name: String::from("template"),
                    self_closing: false,
                    attrs: Vec::new(),
                }),
            )
        }
        "br" => {
            state.err("html.unexpected-br-end-tag", "treated </br> as <br>");
            state.reconstruct_active_formatting()?;
            state.insert_void_element(&crate::token::TagToken {
                name: String::from("br"),
                self_closing: false,
                attrs: Vec::new(),
            })?;
            state.frameset_ok = false;
            Ok(None)
        }
        _ => {
            // Generic "any other end tag" rule.
            for idx in (0..state.open_elements.len()).rev() {
                let node = state.open_elements[idx];
                let Some((ns, el_name)) = state.sink.elem_name(node) else {
                    continue;
                };
                if el_name == name {
                    state.generate_implied_end_tags(Some(name));
                    state.open_elements.truncate(idx);
                    break;
                }
                if is_special(ns, el_name) {
                    state.err("html.unexpected-end-tag", "special blocked end tag");
                    break;
                }
            }
            Ok(None)
        }
    }
}

/// Handles tokens in `InSelect` and `InSelectInTable` modes.
pub fn handle_in_select<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
    in_table: bool,
) -> Result<Option<Token>, HelixError> {
    if in_table {
        match &token {
            Token::StartTag(t) | Token::EndTag(t)
                if matches!(
                    t.name.as_str(),
                    "caption" | "table" | "tbody" | "tfoot" | "thead" | "tr" | "td" | "th"
                ) =>
            {
                if state.in_select_scope("select") {
                    state.pop_until_html("select");
                    state.reset_insertion_mode();
                    return Ok(Some(token));
                }
                return Ok(None);
            }
            _ => {}
        }
    }
    match token {
        Token::Characters(mut text) => {
            text.retain(|c| c != '\0');
            if !text.is_empty() {
                state.insert_text(&text)?;
            }
            Ok(None)
        }
        Token::Comment(data) => {
            state.insert_comment(&data)?;
            Ok(None)
        }
        Token::StartTag(tag) if tag.name == "option" => {
            if state.current_is("option") {
                state.open_elements.pop();
            }
            state.insert_element(&tag, Namespace::Html)?;
            Ok(None)
        }
        Token::StartTag(tag) if tag.name == "optgroup" => {
            if state.current_is("option") {
                state.open_elements.pop();
            }
            if state.current_is("optgroup") {
                state.open_elements.pop();
            }
            state.insert_element(&tag, Namespace::Html)?;
            Ok(None)
        }
        Token::EndTag(tag) if tag.name == "option" => {
            if state.current_is("option") {
                state.open_elements.pop();
            }
            Ok(None)
        }
        Token::EndTag(tag) if tag.name == "optgroup" => {
            if state.current_is("option")
                && state
                    .open_elements
                    .len()
                    .checked_sub(2)
                    .and_then(|i| state.elem_info(state.open_elements[i]))
                    == Some((Namespace::Html, "optgroup"))
            {
                state.open_elements.pop();
            }
            if state.current_is("optgroup") {
                state.open_elements.pop();
            }
            Ok(None)
        }
        Token::EndTag(tag) if tag.name == "select" => {
            if state.in_select_scope("select") {
                state.pop_until_html("select");
                state.reset_insertion_mode();
            }
            Ok(None)
        }
        Token::StartTag(tag) if tag.name == "select" => {
            if state.in_select_scope("select") {
                state.pop_until_html("select");
                state.reset_insertion_mode();
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

/// Handles tokens in `AfterBody` mode.
pub fn handle_after_body<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Characters(ref text) if is_ascii_ws_str(text) => handle_in_body(state, token),
        Token::Comment(data) => {
            if let Some(&html) = state.open_elements.first() {
                let c = state.sink.create_comment(&data)?;
                state.sink.append_node(html, c)?;
            }
            Ok(None)
        }
        Token::EndTag(tag) if tag.name == "html" => {
            state.mode = InsertionMode::AfterAfterBody;
            Ok(None)
        }
        Token::Eof => Ok(None),
        other => {
            state.err("html.unexpected-token-after-body", "back to in-body");
            state.mode = InsertionMode::InBody;
            Ok(Some(other))
        }
    }
}

/// Handles tokens in `InFrameset` mode.
pub fn handle_in_frameset<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Characters(text) => {
            let ws: String = text
                .chars()
                .filter(|c| matches!(c, '\t' | '\n' | '\x0C' | ' '))
                .collect();
            if !ws.is_empty() {
                state.insert_text(&ws)?;
            }
            Ok(None)
        }
        Token::Comment(data) => {
            state.insert_comment(&data)?;
            Ok(None)
        }
        Token::StartTag(tag) if tag.name == "frameset" => {
            state.insert_element(&tag, Namespace::Html)?;
            Ok(None)
        }
        Token::EndTag(tag) if tag.name == "frameset" => {
            if !state.current_is("html") {
                state.open_elements.pop();
                if !state.current_is("frameset") {
                    state.mode = InsertionMode::AfterFrameset;
                }
            }
            Ok(None)
        }
        Token::StartTag(tag) if tag.name == "frame" => {
            state.insert_void_element(&tag)?;
            Ok(None)
        }
        _ => Ok(None),
    }
}

/// Handles tokens in `AfterFrameset` / `AfterAfterBody` / `AfterAfterFrameset`.
pub fn handle_after_after<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Comment(data) => {
            let root = state.sink.document();
            let c = state.sink.create_comment(&data)?;
            state.sink.append_node(root, c)?;
            Ok(None)
        }
        Token::Characters(ref text) if is_ascii_ws_str(text) => handle_in_body(state, token),
        Token::Eof => Ok(None),
        other => {
            if state.mode == InsertionMode::AfterFrameset {
                if let Token::EndTag(ref t) = other {
                    if t.name == "html" {
                        state.mode = InsertionMode::AfterAfterFrameset;
                        return Ok(None);
                    }
                }
                return Ok(None);
            }
            state.mode = InsertionMode::InBody;
            Ok(Some(other))
        }
    }
}
