//! Table-related insertion modes (`InTable`, `InTableText`, `InCaption`, `InColumnGroup`,
//! `InTableBody`, `InRow`, `InCell`).

use helix_core::HelixError;

use crate::token::{Namespace, Token};
use crate::tree_builder::state::BuilderState;
use crate::tree_builder::tags::is_ascii_ws_str;
use crate::tree_builder::InsertionMode;
use crate::tree_sink::TreeSink;

/// Handles tokens in `InTable` mode.
#[allow(clippy::too_many_lines)]
pub fn handle_in_table<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Characters(text) => {
            if state
                .current()
                .and_then(|h| state.elem_info(h))
                .is_some_and(|(ns, n)| {
                    ns == Namespace::Html
                        && matches!(n, "table" | "tbody" | "tfoot" | "thead" | "tr")
                })
            {
                state.pending_table_chars.clear();
                state.pending_table_chars.push_str(&text);
                state.original_mode = state.mode;
                state.mode = InsertionMode::InTableText;
                return Ok(None);
            }
            foster_through_body(state, Token::Characters(text))
        }
        Token::Comment(data) => {
            state.insert_comment(&data)?;
            Ok(None)
        }
        Token::Doctype(_) => {
            state.err("html.doctype-in-table", "unexpected doctype in table");
            Ok(None)
        }
        Token::StartTag(tag) => match tag.name.as_str() {
            "caption" => {
                state.clear_stack_back_to(&["table"]);
                state.push_formatting_marker();
                state.insert_element(&tag, Namespace::Html)?;
                state.mode = InsertionMode::InCaption;
                Ok(None)
            }
            "colgroup" => {
                state.clear_stack_back_to(&["table"]);
                state.insert_element(&tag, Namespace::Html)?;
                state.mode = InsertionMode::InColumnGroup;
                Ok(None)
            }
            "col" => {
                state.clear_stack_back_to(&["table"]);
                state.insert_simple_element("colgroup", Namespace::Html)?;
                state.mode = InsertionMode::InColumnGroup;
                Ok(Some(Token::StartTag(tag)))
            }
            "tbody" | "tfoot" | "thead" => {
                state.clear_stack_back_to(&["table"]);
                state.insert_element(&tag, Namespace::Html)?;
                state.mode = InsertionMode::InTableBody;
                Ok(None)
            }
            "td" | "th" | "tr" => {
                state.clear_stack_back_to(&["table"]);
                state.insert_simple_element("tbody", Namespace::Html)?;
                state.mode = InsertionMode::InTableBody;
                Ok(Some(Token::StartTag(tag)))
            }
            "table" => {
                state.err("html.nested-table-start", "implicit close of table");
                if state.in_table_scope("table") {
                    state.pop_until_html("table");
                    state.reset_insertion_mode();
                    return Ok(Some(Token::StartTag(tag)));
                }
                Ok(None)
            }
            "style" | "script" | "template" => {
                crate::tree_builder::handle_in_head(state, Token::StartTag(tag))
            }
            "input"
                if tag
                    .attrs
                    .iter()
                    .any(|a| a.name == "type" && a.value.eq_ignore_ascii_case("hidden")) =>
            {
                state.insert_void_element(&tag)?;
                Ok(None)
            }
            "form" => {
                if state.form_element.is_none() {
                    let h = state.insert_element(&tag, Namespace::Html)?;
                    state.form_element = Some(h);
                    state.open_elements.pop();
                }
                Ok(None)
            }
            _ => foster_through_body(state, Token::StartTag(tag)),
        },
        Token::EndTag(tag) => match tag.name.as_str() {
            "table" => {
                if state.in_table_scope("table") {
                    state.pop_until_html("table");
                    state.reset_insertion_mode();
                }
                Ok(None)
            }
            "template" => crate::tree_builder::handle_in_head(state, Token::EndTag(tag)),
            "body" | "caption" | "col" | "colgroup" | "html" | "tbody" | "td" | "tfoot" | "th"
            | "thead" | "tr" => {
                state.err("html.unexpected-end-tag", "ignored table end tag");
                Ok(None)
            }
            _ => foster_through_body(state, Token::EndTag(tag)),
        },
        Token::Eof => Ok(None),
    }
}

/// Flushes accumulated table characters using foster parenting if any non-whitespace appears.
pub fn handle_in_table_text<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    if let Token::Characters(text) = token {
        state.pending_table_chars.push_str(&text);
        return Ok(None);
    }

    let pending = std::mem::take(&mut state.pending_table_chars);
    if !pending.is_empty() {
        if is_ascii_ws_str(&pending) {
            state.insert_text(&pending)?;
        } else {
            state.err("html.foster-parented-text", "non-ws text inside table");
            let prev = state.foster_parenting;
            state.foster_parenting = true;
            state.reconstruct_active_formatting()?;
            state.insert_text(&pending)?;
            state.foster_parenting = prev;
            state.frameset_ok = false;
        }
    }
    state.mode = state.original_mode;
    Ok(Some(token))
}

/// Handles tokens in `InCaption` mode.
pub fn handle_in_caption<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match &token {
        Token::EndTag(tag) if tag.name == "caption" => {
            close_caption(state);
            Ok(None)
        }
        Token::StartTag(tag)
            if matches!(
                tag.name.as_str(),
                "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr"
            ) =>
        {
            if close_caption(state) {
                Ok(Some(token))
            } else {
                Ok(None)
            }
        }
        Token::EndTag(tag) if tag.name == "table" => {
            if close_caption(state) {
                Ok(Some(token))
            } else {
                Ok(None)
            }
        }
        _ => crate::tree_builder::body::handle_in_body(state, token),
    }
}

fn close_caption<S: TreeSink>(state: &mut BuilderState<S>) -> bool {
    if !state.in_table_scope("caption") {
        return false;
    }
    state.generate_implied_end_tags(None);
    state.pop_until_html("caption");
    state.clear_active_formatting_to_marker();
    state.mode = InsertionMode::InTable;
    true
}

/// Handles tokens in `InColumnGroup` mode.
pub fn handle_in_colgroup<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Characters(text) => {
            let ws_len = text
                .bytes()
                .take_while(|b| matches!(b, b'\t' | b'\n' | b'\x0C' | b' '))
                .count();
            if ws_len > 0 {
                state.insert_text(&text[..ws_len])?;
            }
            if ws_len < text.len() && state.current_is("colgroup") {
                state.open_elements.pop();
                state.mode = InsertionMode::InTable;
                return Ok(Some(Token::Characters(text[ws_len..].to_owned())));
            }
            Ok(None)
        }
        Token::Comment(data) => {
            state.insert_comment(&data)?;
            Ok(None)
        }
        Token::StartTag(tag) if tag.name == "col" => {
            state.insert_void_element(&tag)?;
            Ok(None)
        }
        Token::StartTag(tag) if tag.name == "html" => {
            crate::tree_builder::body::handle_in_body(state, Token::StartTag(tag))
        }
        Token::EndTag(tag) if tag.name == "colgroup" => {
            if state.current_is("colgroup") {
                state.open_elements.pop();
                state.mode = InsertionMode::InTable;
            }
            Ok(None)
        }
        Token::EndTag(tag) if tag.name == "col" => Ok(None),
        Token::Eof => Ok(None),
        other => {
            if state.current_is("colgroup") {
                state.open_elements.pop();
                state.mode = InsertionMode::InTable;
                return Ok(Some(other));
            }
            Ok(None)
        }
    }
}

/// Handles tokens in `InTableBody` (`tbody`, `thead`, `tfoot`) mode.
pub fn handle_in_table_body<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::StartTag(tag) if tag.name == "tr" => {
            state.clear_stack_back_to(&["tbody", "tfoot", "thead"]);
            state.insert_element(&tag, Namespace::Html)?;
            state.mode = InsertionMode::InRow;
            Ok(None)
        }
        Token::StartTag(tag) if matches!(tag.name.as_str(), "td" | "th") => {
            state.clear_stack_back_to(&["tbody", "tfoot", "thead"]);
            state.insert_simple_element("tr", Namespace::Html)?;
            state.mode = InsertionMode::InRow;
            Ok(Some(Token::StartTag(tag)))
        }
        Token::StartTag(tag)
            if matches!(
                tag.name.as_str(),
                "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead"
            ) =>
        {
            if state.in_table_scope("tbody")
                || state.in_table_scope("thead")
                || state.in_table_scope("tfoot")
            {
                state.clear_stack_back_to(&["tbody", "tfoot", "thead"]);
                state.open_elements.pop();
                state.mode = InsertionMode::InTable;
                return Ok(Some(Token::StartTag(tag)));
            }
            Ok(None)
        }
        Token::EndTag(tag) if matches!(tag.name.as_str(), "tbody" | "tfoot" | "thead") => {
            if state.in_table_scope(&tag.name) {
                state.clear_stack_back_to(&["tbody", "tfoot", "thead"]);
                state.open_elements.pop();
                state.mode = InsertionMode::InTable;
            }
            Ok(None)
        }
        Token::EndTag(tag) if tag.name == "table" => {
            if state.in_table_scope("tbody")
                || state.in_table_scope("thead")
                || state.in_table_scope("tfoot")
            {
                state.clear_stack_back_to(&["tbody", "tfoot", "thead"]);
                state.open_elements.pop();
                state.mode = InsertionMode::InTable;
                return Ok(Some(Token::EndTag(tag)));
            }
            Ok(None)
        }
        other => handle_in_table(state, other),
    }
}

/// Handles tokens in `InRow` (`tr`) mode.
pub fn handle_in_row<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::StartTag(tag) if matches!(tag.name.as_str(), "td" | "th") => {
            state.clear_stack_back_to(&["tr"]);
            state.insert_element(&tag, Namespace::Html)?;
            state.mode = InsertionMode::InCell;
            state.push_formatting_marker();
            Ok(None)
        }
        Token::EndTag(tag) if tag.name == "tr" => {
            if state.in_table_scope("tr") {
                state.clear_stack_back_to(&["tr"]);
                state.open_elements.pop();
                state.mode = InsertionMode::InTableBody;
            }
            Ok(None)
        }
        Token::StartTag(tag)
            if matches!(
                tag.name.as_str(),
                "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr"
            ) =>
        {
            if state.in_table_scope("tr") {
                state.clear_stack_back_to(&["tr"]);
                state.open_elements.pop();
                state.mode = InsertionMode::InTableBody;
                return Ok(Some(Token::StartTag(tag)));
            }
            Ok(None)
        }
        Token::EndTag(tag)
            if matches!(tag.name.as_str(), "table" | "tbody" | "tfoot" | "thead") =>
        {
            if state.in_table_scope("tr") {
                state.clear_stack_back_to(&["tr"]);
                state.open_elements.pop();
                state.mode = InsertionMode::InTableBody;
                return Ok(Some(Token::EndTag(tag)));
            }
            Ok(None)
        }
        other => handle_in_table(state, other),
    }
}

/// Handles tokens in `InCell` (`td`, `th`) mode.
pub fn handle_in_cell<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match &token {
        Token::EndTag(tag) if matches!(tag.name.as_str(), "td" | "th") => {
            if state.in_table_scope(&tag.name) {
                state.generate_implied_end_tags(None);
                state.pop_until_html(&tag.name);
                state.clear_active_formatting_to_marker();
                state.mode = InsertionMode::InRow;
            }
            Ok(None)
        }
        Token::StartTag(tag)
            if matches!(
                tag.name.as_str(),
                "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr"
            ) =>
        {
            if close_cell(state) {
                Ok(Some(token))
            } else {
                Ok(None)
            }
        }
        Token::EndTag(tag)
            if matches!(
                tag.name.as_str(),
                "table" | "tbody" | "tfoot" | "thead" | "tr"
            ) =>
        {
            if state.in_table_scope(&tag.name) && close_cell(state) {
                Ok(Some(token))
            } else {
                Ok(None)
            }
        }
        _ => crate::tree_builder::body::handle_in_body(state, token),
    }
}

fn close_cell<S: TreeSink>(state: &mut BuilderState<S>) -> bool {
    state.generate_implied_end_tags(None);
    if state.in_table_scope("td") {
        state.pop_until_html("td");
    } else if state.in_table_scope("th") {
        state.pop_until_html("th");
    } else {
        return false;
    }
    state.clear_active_formatting_to_marker();
    state.mode = InsertionMode::InRow;
    true
}

fn foster_through_body<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    let prev = state.foster_parenting;
    state.foster_parenting = true;
    let reprocess = crate::tree_builder::body::handle_in_body(state, token)?;
    state.foster_parenting = prev;
    Ok(reprocess)
}
