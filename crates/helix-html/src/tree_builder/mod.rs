//! HTML tree construction stage implementing WHATWG §13.2.6 insertion modes.

mod adoption;
mod body;
mod state;
mod tables;
mod tags;

use helix_core::{DiagnosticSink, HelixError, ResourceLimits};

use crate::token::{Namespace, QuirksMode, Token};
use crate::tokenizer::{Tokenizer, TokenizerState};
use crate::tree_builder::state::BuilderState;
use crate::tree_builder::tags::{
    is_ascii_ws_str, is_quirks_doctype, is_rawtext_element, is_rcdata_element,
};
use crate::tree_sink::TreeSink;
use crate::FragmentContext;

/// Current tree-builder insertion mode.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum InsertionMode {
    /// Initial mode before the root element.
    #[default]
    Initial,
    /// Before `<html>`.
    BeforeHtml,
    /// Before `<head>`.
    BeforeHead,
    /// Inside `<head>`.
    InHead,
    /// Inside `<noscript>` within `<head>`.
    InHeadNoscript,
    /// After `<head>`.
    AfterHead,
    /// Main body content mode.
    InBody,
    /// Raw text / RCDATA / script text collection mode.
    Text,
    /// Inside `<table>`.
    InTable,
    /// Collecting character tokens encountered inside a table.
    InTableText,
    /// Inside `<caption>`.
    InCaption,
    /// Inside `<colgroup>`.
    InColumnGroup,
    /// Inside `<thead>`, `<tbody>`, or `<tfoot>`.
    InTableBody,
    /// Inside `<tr>`.
    InRow,
    /// Inside `<td>` or `<th>`.
    InCell,
    /// Inside `<select>`.
    InSelect,
    /// Inside `<select>` within a table.
    InSelectInTable,
    /// Inside `<template>`.
    InTemplate,
    /// After `</body>`.
    AfterBody,
    /// Inside `<frameset>`.
    InFrameset,
    /// After `</frameset>`.
    AfterFrameset,
    /// After `</html>`.
    AfterAfterBody,
    /// After `</html>` in frameset mode.
    AfterAfterFrameset,
}

/// Builds a DOM tree inside a [`TreeSink`] from tokens emitted by [`Tokenizer`].
#[derive(Debug)]
pub struct TreeBuilder<S: TreeSink> {
    state: BuilderState<S>,
}

impl<S: TreeSink> TreeBuilder<S> {
    /// Creates a new tree builder targeting `sink`.
    pub fn new(sink: S, limits: ResourceLimits, scripting_enabled: bool) -> Self {
        Self {
            state: BuilderState::new(sink, limits, scripting_enabled),
        }
    }

    /// Creates a fragment tree builder per WHATWG §13.4 and returns `(builder, synthetic_root)`.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError`] if creating the synthetic root element exceeds resource limits.
    pub fn new_fragment(
        sink: S,
        limits: ResourceLimits,
        scripting_enabled: bool,
        context: FragmentContext,
    ) -> Result<(Self, S::Handle), HelixError> {
        let mut state = BuilderState::new(sink, limits, scripting_enabled);
        let root_elem = state
            .sink
            .create_element("html", Namespace::Html, Vec::new())?;
        state.open_elements.push(root_elem);

        let result_root = if context.namespace == Namespace::Html {
            if context.tag_name == "template" {
                state.template_modes.push(InsertionMode::InTemplate);
            }
            root_elem
        } else {
            let foreign =
                state
                    .sink
                    .create_element(&context.tag_name, context.namespace, Vec::new())?;
            state.sink.append_node(root_elem, foreign)?;
            state.open_elements.push(foreign);
            foreign
        };

        state.fragment_context = Some(context);
        state.reset_insertion_mode();
        if state
            .fragment_context
            .as_ref()
            .is_some_and(|c| c.namespace == Namespace::Html && c.tag_name == "title")
            || state
                .fragment_context
                .as_ref()
                .is_some_and(|c| c.namespace == Namespace::Html && c.tag_name == "textarea")
            || state
                .fragment_context
                .as_ref()
                .is_some_and(|c| c.namespace == Namespace::Html && c.tag_name == "style")
            || state
                .fragment_context
                .as_ref()
                .is_some_and(|c| c.namespace == Namespace::Html && c.tag_name == "script")
            || state
                .fragment_context
                .as_ref()
                .is_some_and(|c| c.namespace == Namespace::Html && c.tag_name == "plaintext")
        {
            state.original_mode = state.mode;
            state.mode = InsertionMode::Text;
        }
        Ok((Self { state }, result_root))
    }

    /// Processes a single token, optionally updating the tokenizer state for rawtext/rcdata/script.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError`] if DOM depth or node count exceeds configured [`ResourceLimits`].
    pub fn process_token(
        &mut self,
        token: Token,
        tokenizer: &mut Tokenizer<'_>,
    ) -> Result<(), HelixError> {
        let mut pending = Some(token);
        let mut reprocess_guard = 0_u32;

        while let Some(tok) = pending.take() {
            reprocess_guard += 1;
            if reprocess_guard > 64 {
                self.state
                    .err("html.reprocess-limit", "reprocess limit hit");
                break;
            }
            let cur_in_html = self
                .state
                .current()
                .and_then(|h| self.state.elem_info(h))
                .is_none_or(|(ns, _)| ns == Namespace::Html);
            if cur_in_html {
                if let Token::StartTag(ref tag) = tok {
                    match tag.name.as_str() {
                        "script" => tokenizer.set_state(TokenizerState::ScriptData),
                        "plaintext" => tokenizer.set_state(TokenizerState::Plaintext),
                        n if is_rcdata_element(n) => tokenizer.set_state(TokenizerState::Rcdata),
                        n if is_rawtext_element(n) => tokenizer.set_state(TokenizerState::Rawtext),
                        "noscript" if self.state.scripting_enabled => {
                            tokenizer.set_state(TokenizerState::Rawtext);
                        }
                        _ => {}
                    }
                }
            }

            pending = self.dispatch(tok)?;
        }

        let in_foreign = self
            .state
            .current()
            .and_then(|h| self.state.elem_info(h))
            .is_some_and(|(ns, _)| ns != Namespace::Html);
        tokenizer.set_in_foreign_content(in_foreign);
        Ok(())
    }

    fn dispatch(&mut self, token: Token) -> Result<Option<Token>, HelixError> {
        match self.state.mode {
            InsertionMode::Initial => handle_initial(&mut self.state, token),
            InsertionMode::BeforeHtml => handle_before_html(&mut self.state, token),
            InsertionMode::BeforeHead => handle_before_head(&mut self.state, token),
            InsertionMode::InHead => handle_in_head(&mut self.state, token),
            InsertionMode::InHeadNoscript => handle_in_head_noscript(&mut self.state, token),
            InsertionMode::AfterHead => handle_after_head(&mut self.state, token),
            InsertionMode::InBody => body::handle_in_body(&mut self.state, token),
            InsertionMode::InTemplate => handle_in_template(&mut self.state, token),
            InsertionMode::Text => handle_text(&mut self.state, token),
            InsertionMode::InTable => tables::handle_in_table(&mut self.state, token),
            InsertionMode::InTableText => tables::handle_in_table_text(&mut self.state, token),
            InsertionMode::InCaption => tables::handle_in_caption(&mut self.state, token),
            InsertionMode::InColumnGroup => tables::handle_in_colgroup(&mut self.state, token),
            InsertionMode::InTableBody => tables::handle_in_table_body(&mut self.state, token),
            InsertionMode::InRow => tables::handle_in_row(&mut self.state, token),
            InsertionMode::InCell => tables::handle_in_cell(&mut self.state, token),
            InsertionMode::InSelect => body::handle_in_select(&mut self.state, token, false),
            InsertionMode::InSelectInTable => body::handle_in_select(&mut self.state, token, true),
            InsertionMode::AfterBody => body::handle_after_body(&mut self.state, token),
            InsertionMode::InFrameset => body::handle_in_frameset(&mut self.state, token),
            InsertionMode::AfterFrameset
            | InsertionMode::AfterAfterBody
            | InsertionMode::AfterAfterFrameset => body::handle_after_after(&mut self.state, token),
        }
    }

    /// Returns and clears the most recently closed non-template HTML `<script>` element handle.
    pub fn take_completed_script(&mut self) -> Option<S::Handle> {
        self.state.completed_script.take()
    }

    /// Swaps the underlying sink in place (used by incremental parsers sharing a `Document` with JS).
    pub fn swap_sink(&mut self, sink: S) -> S {
        std::mem::replace(&mut self.state.sink, sink)
    }

    /// Returns a shared reference to the active sink.
    pub const fn sink(&self) -> &S {
        &self.state.sink
    }

    /// Finishes tree construction and returns the sink plus builder diagnostics.
    pub fn finish(self) -> (S, DiagnosticSink) {
        (self.state.sink, self.state.diagnostics)
    }
}

fn handle_initial<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Characters(ref text) if is_ascii_ws_str(text) => Ok(None),
        Token::Comment(data) => {
            let root = state.sink.document();
            let c = state.sink.create_comment(&data)?;
            state.sink.append_node(root, c)?;
            Ok(None)
        }
        Token::Doctype(dt) => {
            let root = state.sink.document();
            let node = state.sink.create_doctype(
                dt.name.as_deref(),
                dt.public_id.as_deref(),
                dt.system_id.as_deref(),
            )?;
            state.sink.append_node(root, node)?;
            let quirks = if is_quirks_doctype(&dt) {
                QuirksMode::Quirks
            } else {
                QuirksMode::NoQuirks
            };
            state.sink.set_quirks_mode(quirks);
            state.mode = InsertionMode::BeforeHtml;
            Ok(None)
        }
        other => {
            state.err("html.missing-doctype", "missing DOCTYPE; quirks mode");
            state.sink.set_quirks_mode(QuirksMode::Quirks);
            state.mode = InsertionMode::BeforeHtml;
            Ok(Some(other))
        }
    }
}

fn handle_before_html<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Doctype(_) => Ok(None),
        Token::Comment(data) => {
            let root = state.sink.document();
            let c = state.sink.create_comment(&data)?;
            state.sink.append_node(root, c)?;
            Ok(None)
        }
        Token::Characters(ref text) if is_ascii_ws_str(text) => Ok(None),
        Token::StartTag(tag) if tag.name == "html" => {
            let html = state
                .sink
                .create_element("html", Namespace::Html, tag.attrs)?;
            let root = state.sink.document();
            state.sink.append_node(root, html)?;
            state.open_elements.push(html);
            state.mode = InsertionMode::BeforeHead;
            Ok(None)
        }
        Token::EndTag(ref t) if !matches!(t.name.as_str(), "head" | "body" | "html" | "br") => {
            Ok(None)
        }
        other => {
            let html = state
                .sink
                .create_element("html", Namespace::Html, Vec::new())?;
            let root = state.sink.document();
            state.sink.append_node(root, html)?;
            state.open_elements.push(html);
            state.mode = InsertionMode::BeforeHead;
            Ok(Some(other))
        }
    }
}

fn handle_before_head<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Characters(ref text) if is_ascii_ws_str(text) => Ok(None),
        Token::Comment(data) => {
            state.insert_comment(&data)?;
            Ok(None)
        }
        Token::Doctype(_) => Ok(None),
        Token::StartTag(tag) if tag.name == "html" => {
            body::handle_in_body(state, Token::StartTag(tag))
        }
        Token::StartTag(tag) if tag.name == "head" => {
            let head = state.insert_element(&tag, Namespace::Html)?;
            state.head_element = Some(head);
            state.mode = InsertionMode::InHead;
            Ok(None)
        }
        Token::EndTag(ref t) if !matches!(t.name.as_str(), "head" | "body" | "html" | "br") => {
            Ok(None)
        }
        other => {
            let head = state.insert_simple_element("head", Namespace::Html)?;
            state.head_element = Some(head);
            state.mode = InsertionMode::InHead;
            Ok(Some(other))
        }
    }
}

pub(super) fn handle_in_head<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Characters(ref text) if is_ascii_ws_str(text) => {
            state.insert_text(text)?;
            Ok(None)
        }
        Token::Comment(data) => {
            state.insert_comment(&data)?;
            Ok(None)
        }
        Token::Doctype(_) => Ok(None),
        Token::StartTag(tag) => match tag.name.as_str() {
            "html" => body::handle_in_body(state, Token::StartTag(tag)),
            "base" | "basefont" | "bgsound" | "link" | "meta" => {
                state.insert_void_element(&tag)?;
                Ok(None)
            }
            "title" | "style" | "noframes" | "script" => {
                state.insert_element(&tag, Namespace::Html)?;
                state.original_mode = state.mode;
                state.mode = InsertionMode::Text;
                Ok(None)
            }
            "noscript" => {
                state.insert_element(&tag, Namespace::Html)?;
                if state.scripting_enabled {
                    state.original_mode = state.mode;
                    state.mode = InsertionMode::Text;
                } else {
                    state.mode = InsertionMode::InHeadNoscript;
                }
                Ok(None)
            }
            "template" => {
                state.insert_element(&tag, Namespace::Html)?;
                state.push_formatting_marker();
                state.frameset_ok = false;
                state.template_modes.push(InsertionMode::InTemplate);
                state.mode = InsertionMode::InTemplate;
                Ok(None)
            }
            "head" => Ok(None),
            _ => {
                state.open_elements.pop();
                state.mode = InsertionMode::AfterHead;
                Ok(Some(Token::StartTag(tag)))
            }
        },
        Token::EndTag(tag) => match tag.name.as_str() {
            "head" => {
                state.open_elements.pop();
                state.mode = InsertionMode::AfterHead;
                Ok(None)
            }
            "body" | "html" | "br" => {
                state.open_elements.pop();
                state.mode = InsertionMode::AfterHead;
                Ok(Some(Token::EndTag(tag)))
            }
            "template" => {
                if state
                    .open_elements
                    .iter()
                    .any(|&h| state.sink.elem_name(h) == Some((Namespace::Html, "template")))
                {
                    state.generate_implied_end_tags(None);
                    state.pop_until_html("template");
                    state.clear_active_formatting_to_marker();
                    state.template_modes.pop();
                    state.reset_insertion_mode();
                }
                Ok(None)
            }
            _ => Ok(None),
        },
        other => {
            state.open_elements.pop();
            state.mode = InsertionMode::AfterHead;
            Ok(Some(other))
        }
    }
}

fn handle_in_head_noscript<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::EndTag(tag) if tag.name == "noscript" => {
            state.open_elements.pop();
            state.mode = InsertionMode::InHead;
            Ok(None)
        }
        Token::Characters(ref text) if is_ascii_ws_str(text) => handle_in_head(state, token),
        Token::Comment(_) => handle_in_head(state, token),
        Token::StartTag(ref t)
            if matches!(
                t.name.as_str(),
                "basefont" | "bgsound" | "link" | "meta" | "noframes" | "style"
            ) =>
        {
            handle_in_head(state, token)
        }
        other => {
            state.open_elements.pop();
            state.mode = InsertionMode::InHead;
            Ok(Some(other))
        }
    }
}

fn handle_after_head<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Characters(ref text) if is_ascii_ws_str(text) => {
            state.insert_text(text)?;
            Ok(None)
        }
        Token::Comment(data) => {
            state.insert_comment(&data)?;
            Ok(None)
        }
        Token::Doctype(_) => Ok(None),
        Token::StartTag(tag) => match tag.name.as_str() {
            "html" => body::handle_in_body(state, Token::StartTag(tag)),
            "body" => {
                state.insert_element(&tag, Namespace::Html)?;
                state.frameset_ok = false;
                state.mode = InsertionMode::InBody;
                Ok(None)
            }
            "frameset" => {
                state.insert_element(&tag, Namespace::Html)?;
                state.mode = InsertionMode::InFrameset;
                Ok(None)
            }
            "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style"
            | "template" | "title" => {
                if let Some(head) = state.head_element {
                    state.open_elements.push(head);
                    let re = handle_in_head(state, Token::StartTag(tag))?;
                    state.open_elements.retain(|&h| h != head);
                    Ok(re)
                } else {
                    Ok(None)
                }
            }
            "head" => Ok(None),
            _ => {
                state.insert_simple_element("body", Namespace::Html)?;
                state.mode = InsertionMode::InBody;
                Ok(Some(Token::StartTag(tag)))
            }
        },
        other => {
            state.insert_simple_element("body", Namespace::Html)?;
            state.mode = InsertionMode::InBody;
            Ok(Some(other))
        }
    }
}

fn handle_in_template<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match &token {
        Token::StartTag(tag) => match tag.name.as_str() {
            "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style"
            | "template" | "title" => handle_in_head(state, token),
            "caption" | "colgroup" | "tbody" | "tfoot" | "thead" => {
                state.template_modes.pop();
                state.template_modes.push(InsertionMode::InTable);
                state.mode = InsertionMode::InTable;
                Ok(Some(token))
            }
            "col" => {
                state.template_modes.pop();
                state.template_modes.push(InsertionMode::InColumnGroup);
                state.mode = InsertionMode::InColumnGroup;
                Ok(Some(token))
            }
            "tr" => {
                state.template_modes.pop();
                state.template_modes.push(InsertionMode::InTableBody);
                state.mode = InsertionMode::InTableBody;
                Ok(Some(token))
            }
            "td" | "th" => {
                state.template_modes.pop();
                state.template_modes.push(InsertionMode::InRow);
                state.mode = InsertionMode::InRow;
                Ok(Some(token))
            }
            _ => {
                state.template_modes.pop();
                state.template_modes.push(InsertionMode::InBody);
                state.mode = InsertionMode::InBody;
                Ok(Some(token))
            }
        },
        Token::EndTag(tag) if tag.name == "template" => handle_in_head(state, token),
        Token::EndTag(_) => Ok(None),
        Token::Eof => {
            if state
                .open_elements
                .iter()
                .any(|&h| state.sink.elem_name(h) == Some((Namespace::Html, "template")))
            {
                state.pop_until_html("template");
                state.clear_active_formatting_to_marker();
                state.template_modes.pop();
                state.reset_insertion_mode();
                Ok(Some(token))
            } else {
                Ok(None)
            }
        }
        _ => body::handle_in_body(state, token),
    }
}

fn handle_text<S: TreeSink>(
    state: &mut BuilderState<S>,
    token: Token,
) -> Result<Option<Token>, HelixError> {
    match token {
        Token::Characters(mut text) => {
            if state.skip_next_newline {
                state.skip_next_newline = false;
                if text.starts_with('\n') {
                    text.remove(0);
                }
            }
            state.insert_text(&text)?;
            Ok(None)
        }
        Token::EndTag(_) => {
            let popped = state.open_elements.pop();
            state.mode = state.original_mode;
            if state.fragment_context.is_none() {
                if let Some(h) = popped {
                    let is_script = state.elem_info(h) == Some((Namespace::Html, "script"));
                    let inside_template = state
                        .open_elements
                        .iter()
                        .any(|&open| state.elem_info(open) == Some((Namespace::Html, "template")));
                    if is_script && !inside_template {
                        state.completed_script = Some(h);
                    }
                }
            }
            Ok(None)
        }
        Token::Eof => {
            state.err("html.eof-in-text", "unexpected EOF in rawtext/script");
            state.open_elements.pop();
            state.mode = state.original_mode;
            Ok(Some(Token::Eof))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use crate::token::QuirksMode;
    use crate::{parse_document, parse_document_with_options, ParseOptions};
    use helix_core::ResourceLimits;

    #[test]
    fn builds_skeleton_and_handles_implied_tags() {
        let res = parse_document("<p>One<p>Two");
        assert!(res.aborted.is_none());
        res.document.validate_invariants().unwrap();
        assert_eq!(
            res.document.to_html5lib_tree_string(),
            "| <html>\n|   <head>\n|   <body>\n|     <p>\n|       \"One\"\n|     <p>\n|       \"Two\""
        );
    }

    #[test]
    fn handles_adoption_agency_and_foster_parenting() {
        let res = parse_document("<b>1<p>2</b>3</p>");
        res.document.validate_invariants().unwrap();
        assert_eq!(
            res.document.to_html5lib_tree_string(),
            "| <html>\n|   <head>\n|   <body>\n|     <b>\n|       \"1\"\n|     <p>\n|       <b>\n|         \"2\"\n|       \"3\""
        );

        let fostered = parse_document("<table>abc<tr><td>1");
        fostered.document.validate_invariants().unwrap();
        let tree = fostered.document.to_html5lib_tree_string();
        assert!(tree.contains("|     \"abc\"\n|     <table>"));
        assert!(tree.contains("|       <tbody>"));
    }

    #[test]
    fn detects_quirks_and_enforces_dom_depth_limit() {
        let no_dt = parse_document("<p>hi</p>");
        assert_eq!(no_dt.document.quirks_mode(), QuirksMode::Quirks);

        let html5 = parse_document("<!DOCTYPE html><p>hi</p>");
        assert_eq!(html5.document.quirks_mode(), QuirksMode::NoQuirks);

        let deep = "<div>".repeat(40);
        let opts = ParseOptions {
            limits: ResourceLimits {
                max_dom_depth: 10,
                ..ResourceLimits::default()
            },
            ..ParseOptions::default()
        };
        let limited = parse_document_with_options(&deep, opts);
        assert!(limited.aborted.is_some());
    }

    #[test]
    fn parses_fragments_across_html_rcdata_rawtext_table_and_svg_contexts() {
        use crate::{parse_fragment_into_sink, FragmentContext, HtmlDocument, TreeSink};

        let div_res = parse_fragment_into_sink(
            "<p>hi <b>there</b>",
            &FragmentContext::html("div"),
            HtmlDocument::new(),
            ParseOptions::default(),
        );
        let (doc, root) = div_res.document;
        assert_eq!(doc.node(root).unwrap().children.len(), 1);

        let tr_res = parse_fragment_into_sink(
            "<td>A</td><td>B</td>",
            &FragmentContext::html("tr"),
            HtmlDocument::new(),
            ParseOptions::default(),
        );
        let (doc, root) = tr_res.document;
        assert_eq!(doc.node(root).unwrap().children.len(), 2);

        let textarea_res = parse_fragment_into_sink(
            "<b>literal &amp;</b>",
            &FragmentContext::html("textarea"),
            HtmlDocument::new(),
            ParseOptions::default(),
        );
        let (doc, root) = textarea_res.document;
        assert_eq!(doc.node(root).unwrap().children.len(), 1);
        let child = doc.node(root).unwrap().children[0];
        assert!(matches!(
            &doc.node(child).unwrap().kind,
            crate::NodeKind::Text(t) if t == "<b>literal &</b>"
        ));

        let style_res = parse_fragment_into_sink(
            "a > b & c",
            &FragmentContext::html("style"),
            HtmlDocument::new(),
            ParseOptions::default(),
        );
        let (doc, root) = style_res.document;
        let child = doc.node(root).unwrap().children[0];
        assert!(matches!(
            &doc.node(child).unwrap().kind,
            crate::NodeKind::Text(t) if t == "a > b & c"
        ));

        let svg_res = parse_fragment_into_sink(
            "<rect width=\"10\"/>",
            &FragmentContext::new("svg", crate::Namespace::Svg),
            HtmlDocument::new(),
            ParseOptions::default(),
        );
        let (doc, root) = svg_res.document;
        let child = doc.node(root).unwrap().children[0];
        assert_eq!(doc.elem_name(child), Some((crate::Namespace::Svg, "rect")));
    }
}
