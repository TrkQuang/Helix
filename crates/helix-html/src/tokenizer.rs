//! State-machine HTML tokenizer aligned with WHATWG HTML §13.2.5.

use std::borrow::Cow;
use std::collections::VecDeque;

use helix_core::{Diagnostic, DiagnosticSink, HelixError, Severity, Subsystem};

use crate::entities::{lookup_named_entity, resolve_numeric_char_ref};
use crate::token::{Attribute, DoctypeToken, TagToken, Token};

/// Active state of the HTML tokenizer state machine.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TokenizerState {
    /// Default text content state.
    #[default]
    Data,
    /// RCDATA state (`<title>`, `<textarea>`).
    Rcdata,
    /// RAWTEXT state (`<style>`, `<xmp>`, `<iframe>`, etc.).
    Rawtext,
    /// Script data state (`<script>`).
    ScriptData,
    /// PLAINTEXT state (`<plaintext>`).
    Plaintext,
    /// Tag open (`<`).
    TagOpen,
    /// End tag open (`</`).
    EndTagOpen,
    /// Tag name state.
    TagName,
    /// Self-closing start tag (`/`).
    SelfClosingStartTag,
    /// Before attribute name.
    BeforeAttributeName,
    /// Attribute name.
    AttributeName,
    /// After attribute name.
    AfterAttributeName,
    /// Before attribute value.
    BeforeAttributeValue,
    /// Double-quoted attribute value.
    AttributeValueDoubleQuoted,
    /// Single-quoted attribute value.
    AttributeValueSingleQuoted,
    /// Unquoted attribute value.
    AttributeValueUnquoted,
    /// After quoted attribute value.
    AfterAttributeValueQuoted,
    /// Bogus comment state.
    BogusComment,
    /// Markup declaration open (`<!`).
    MarkupDeclarationOpen,
    /// Comment start (`<!--`).
    CommentStart,
    /// Comment start dash (`<!---`).
    CommentStartDash,
    /// Comment body.
    Comment,
    /// Comment less-than sign.
    CommentLessThanSign,
    /// Comment less-than sign bang.
    CommentLessThanSignBang,
    /// Comment less-than sign bang dash.
    CommentLessThanSignBangDash,
    /// Comment less-than sign bang dash dash.
    CommentLessThanSignBangDashDash,
    /// Comment end dash.
    CommentEndDash,
    /// Comment end.
    CommentEnd,
    /// Comment end bang (`--!`).
    CommentEndBang,
    /// DOCTYPE state.
    Doctype,
    /// Before DOCTYPE name.
    BeforeDoctypeName,
    /// DOCTYPE name.
    DoctypeName,
    /// After DOCTYPE name.
    AfterDoctypeName,
    /// After DOCTYPE PUBLIC keyword.
    AfterDoctypePublicKeyword,
    /// Before DOCTYPE PUBLIC identifier.
    BeforeDoctypePublicIdentifier,
    /// Double-quoted DOCTYPE PUBLIC identifier.
    DoctypePublicIdentifierDoubleQuoted,
    /// Single-quoted DOCTYPE PUBLIC identifier.
    DoctypePublicIdentifierSingleQuoted,
    /// After DOCTYPE PUBLIC identifier.
    AfterDoctypePublicIdentifier,
    /// Between DOCTYPE PUBLIC and SYSTEM identifiers.
    BetweenDoctypePublicAndSystemIdentifiers,
    /// After DOCTYPE SYSTEM keyword.
    AfterDoctypeSystemKeyword,
    /// Before DOCTYPE SYSTEM identifier.
    BeforeDoctypeSystemIdentifier,
    /// Double-quoted DOCTYPE SYSTEM identifier.
    DoctypeSystemIdentifierDoubleQuoted,
    /// Single-quoted DOCTYPE SYSTEM identifier.
    DoctypeSystemIdentifierSingleQuoted,
    /// After DOCTYPE SYSTEM identifier.
    AfterDoctypeSystemIdentifier,
    /// Bogus DOCTYPE state.
    BogusDoctype,
    /// CDATA section state.
    CdataSection,
    /// CDATA section bracket (`]`).
    CdataSectionBracket,
    /// CDATA section end (`]]`).
    CdataSectionEnd,
    /// RCDATA `<`.
    RcdataLessThanSign,
    /// RCDATA `</`.
    RcdataEndTagOpen,
    /// RCDATA end tag name.
    RcdataEndTagName,
    /// RAWTEXT `<`.
    RawtextLessThanSign,
    /// RAWTEXT `</`.
    RawtextEndTagOpen,
    /// RAWTEXT end tag name.
    RawtextEndTagName,
    /// Script `<`.
    ScriptDataLessThanSign,
    /// Script `</`.
    ScriptDataEndTagOpen,
    /// Script end tag name.
    ScriptDataEndTagName,
    /// Script escape start (`<!`).
    ScriptDataEscapeStart,
    /// Script escape start dash (`<!-`).
    ScriptDataEscapeStartDash,
    /// Script escaped.
    ScriptDataEscaped,
    /// Script escaped dash.
    ScriptDataEscapedDash,
    /// Script escaped dash dash.
    ScriptDataEscapedDashDash,
    /// Script escaped `<`.
    ScriptDataEscapedLessThanSign,
    /// Script escaped `</`.
    ScriptDataEscapedEndTagOpen,
    /// Script escaped end tag name.
    ScriptDataEscapedEndTagName,
    /// Script double-escaped start.
    ScriptDataDoubleEscapeStart,
    /// Script double-escaped.
    ScriptDataDoubleEscaped,
    /// Script double-escaped dash.
    ScriptDataDoubleEscapedDash,
    /// Script double-escaped dash dash.
    ScriptDataDoubleEscapedDashDash,
    /// Script double-escaped `<`.
    ScriptDataDoubleEscapedLessThanSign,
    /// Script double-escaped end.
    ScriptDataDoubleEscapeEnd,
}

/// Configuration options for [`Tokenizer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenizerOptions {
    /// Initial state (defaults to [`TokenizerState::Data`]).
    pub initial_state: TokenizerState,
    /// Optional last emitted start tag name (for RCDATA/RAWTEXT/Script tests).
    pub last_start_tag: Option<String>,
    /// Maximum diagnostics retained.
    pub max_diagnostics: usize,
    /// Maximum emitted tokens before stopping.
    pub max_tokens: usize,
    /// Enables `<![CDATA[...]]>` recognition when inside SVG/MathML foreign content.
    pub in_foreign_content: bool,
}

impl Default for TokenizerOptions {
    fn default() -> Self {
        Self {
            initial_state: TokenizerState::Data,
            last_start_tag: None,
            max_diagnostics: 1_000,
            max_tokens: 2_000_000,
            in_foreign_content: false,
        }
    }
}

#[derive(Debug)]
struct TagBuilder {
    is_end: bool,
    name: String,
    self_closing: bool,
    attrs: Vec<Attribute>,
    cur_attr_name: String,
    cur_attr_val: String,
    in_attr: bool,
}

impl TagBuilder {
    fn new(is_end: bool) -> Self {
        Self {
            is_end,
            name: String::new(),
            self_closing: false,
            attrs: Vec::new(),
            cur_attr_name: String::new(),
            cur_attr_val: String::new(),
            in_attr: false,
        }
    }

    fn finish_attr(&mut self, diagnostics: &mut DiagnosticSink) {
        if !self.in_attr {
            return;
        }
        self.in_attr = false;
        if self.attrs.iter().any(|a| a.name == self.cur_attr_name) {
            record_err(diagnostics, "html.duplicate-attribute", "duplicate attr");
            self.cur_attr_name.clear();
            self.cur_attr_val.clear();
            return;
        }
        self.attrs.push(Attribute {
            name: std::mem::take(&mut self.cur_attr_name),
            value: std::mem::take(&mut self.cur_attr_val),
        });
    }

    fn into_token(mut self, diagnostics: &mut DiagnosticSink) -> Token {
        self.finish_attr(diagnostics);
        if self.is_end {
            if !self.attrs.is_empty() {
                record_err(
                    diagnostics,
                    "html.end-tag-with-attributes",
                    "end tag has attributes",
                );
            }
            if self.self_closing {
                record_err(
                    diagnostics,
                    "html.end-tag-with-trailing-solidus",
                    "end tag has trailing solidus",
                );
            }
            Token::EndTag(TagToken {
                name: self.name,
                self_closing: self.self_closing,
                attrs: self.attrs,
            })
        } else {
            Token::StartTag(TagToken {
                name: self.name,
                self_closing: self.self_closing,
                attrs: self.attrs,
            })
        }
    }
}

/// Pull-based HTML tokenizer operating on a borrowed or owned UTF-8 input stream.
#[derive(Debug)]
pub struct Tokenizer<'a> {
    input: Cow<'a, str>,
    pos: usize,
    state: TokenizerState,
    last_start_tag: Option<String>,
    in_foreign_content: bool,
    diagnostics: DiagnosticSink,
    max_tokens: usize,
    emitted_tokens: usize,
    token_limit_hit: bool,
    eof_emitted: bool,
    pending: VecDeque<Token>,
    text_buf: String,
    temp_buf: String,
    comment_buf: String,
    tag: Option<TagBuilder>,
    doctype: Option<DoctypeToken>,
}

fn record_err(sink: &mut DiagnosticSink, code: &'static str, message: &str) {
    sink.record(Diagnostic {
        subsystem: Subsystem::Html,
        severity: Severity::Warning,
        code,
        message: message.to_owned(),
        span: None,
    });
}

fn is_ws(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\x0C' | ' ')
}

impl<'a> Tokenizer<'a> {
    /// Creates a tokenizer with default options starting in [`TokenizerState::Data`].
    pub fn new(input: &'a str) -> Self {
        Self::with_options(input, TokenizerOptions::default())
    }

    /// Creates a tokenizer with explicit options over a borrowed input slice.
    pub fn with_options(input: &'a str, options: TokenizerOptions) -> Self {
        Self::from_cow(Cow::Borrowed(input), options)
    }

    /// Creates a `'static` tokenizer owning its input string (used for incremental parsing
    /// and `document.write()` splicing at the tokenizer cursor).
    pub fn with_options_owned(input: String, options: TokenizerOptions) -> Tokenizer<'static> {
        Tokenizer::from_cow(Cow::Owned(input), options)
    }

    fn from_cow(input: Cow<'a, str>, options: TokenizerOptions) -> Self {
        Self {
            input,
            pos: 0,
            state: options.initial_state,
            last_start_tag: options.last_start_tag,
            in_foreign_content: options.in_foreign_content,
            diagnostics: DiagnosticSink::new(options.max_diagnostics),
            max_tokens: options.max_tokens,
            emitted_tokens: 0,
            token_limit_hit: false,
            eof_emitted: false,
            pending: VecDeque::new(),
            text_buf: String::new(),
            temp_buf: String::new(),
            comment_buf: String::new(),
            tag: None,
            doctype: None,
        }
    }

    /// Inserts `html` directly at the current insertion cursor (used by `document.write()`).
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when the combined input exceeds `max_bytes`.
    pub fn insert_at_cursor(&mut self, html: &str, max_bytes: usize) -> Result<(), HelixError> {
        if html.is_empty() {
            return Ok(());
        }
        let actual = self.input.len().saturating_add(html.len());
        if actual > max_bytes {
            return Err(HelixError::LimitExceeded {
                resource: "html_input_bytes",
                actual,
                limit: max_bytes,
            });
        }
        self.input.to_mut().insert_str(self.pos, html);
        Ok(())
    }

    /// Overrides the tokenizer state (used by [`crate::TreeBuilder`] for rawtext/rcdata/script).
    pub fn set_state(&mut self, state: TokenizerState) {
        self.state = state;
    }

    /// Updates foreign-content flag (enables CDATA sections in SVG/MathML).
    pub fn set_in_foreign_content(&mut self, flag: bool) {
        self.in_foreign_content = flag;
    }

    /// Returns `true` if token emission hit `max_tokens`.
    pub fn token_limit_exceeded(&self) -> bool {
        self.token_limit_hit
    }

    /// Consumes the tokenizer and returns collected diagnostics.
    pub fn into_diagnostics(self) -> DiagnosticSink {
        self.diagnostics
    }

    /// Returns the next token from the input stream.
    pub fn next_token(&mut self) -> Token {
        loop {
            if let Some(tok) = self.pending.pop_front() {
                if self.emitted_tokens >= self.max_tokens {
                    self.token_limit_hit = true;
                    return Token::Eof;
                }
                self.emitted_tokens += 1;
                if matches!(tok, Token::Eof) {
                    self.eof_emitted = true;
                }
                return tok;
            }
            if self.eof_emitted {
                return Token::Eof;
            }
            self.step();
        }
    }

    fn err(&mut self, code: &'static str, msg: &str) {
        record_err(&mut self.diagnostics, code, msg);
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.input[self.pos..].chars().next()?;
        self.pos += ch.len_utf8();
        if ch == '\r' {
            if self.input[self.pos..].starts_with('\n') {
                self.pos += 1;
            }
            return Some('\n');
        }
        Some(ch)
    }

    fn peek_rest(&self) -> &str {
        &self.input[self.pos..]
    }

    fn starts_with_ci(&self, prefix: &str) -> bool {
        let rest = self.peek_rest();
        if rest.len() < prefix.len() {
            return false;
        }
        rest.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    }

    fn starts_with_exact(&self, prefix: &str) -> bool {
        self.peek_rest().starts_with(prefix)
    }

    fn consume_bytes(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.input.len());
    }

    fn push_char(&mut self, ch: char) {
        self.text_buf.push(ch);
    }

    fn push_str(&mut self, s: &str) {
        self.text_buf.push_str(s);
    }

    fn flush_text(&mut self) {
        if !self.text_buf.is_empty() {
            let text = std::mem::take(&mut self.text_buf);
            self.pending.push_back(Token::Characters(text));
        }
    }

    fn emit(&mut self, tok: Token) {
        self.flush_text();
        if let Token::StartTag(ref t) = tok {
            self.last_start_tag = Some(t.name.clone());
        }
        self.pending.push_back(tok);
    }

    fn emit_current_tag(&mut self) {
        if let Some(tag) = self.tag.take() {
            let tok = tag.into_token(&mut self.diagnostics);
            self.emit(tok);
        }
    }

    fn emit_current_comment(&mut self) {
        let data = std::mem::take(&mut self.comment_buf);
        self.emit(Token::Comment(data));
    }

    fn emit_current_doctype(&mut self) {
        let dt = self.doctype.take().unwrap_or_default();
        self.emit(Token::Doctype(dt));
    }

    fn emit_eof(&mut self) {
        self.flush_text();
        self.pending.push_back(Token::Eof);
    }

    fn is_appropriate_end_tag(&self) -> bool {
        self.last_start_tag
            .as_deref()
            .is_some_and(|last| self.temp_buf.eq_ignore_ascii_case(last))
    }

    /// Consumes a character reference starting immediately after `&`.
    /// Returns decoded text (1 or 2 chars) to append to text or attribute value.
    fn consume_char_ref(&mut self, in_attribute: bool) -> String {
        let rest = self.peek_rest();
        if rest.is_empty() {
            return String::from("&");
        }
        let first = rest.chars().next().unwrap();
        if matches!(first, '\t' | '\n' | '\x0C' | ' ' | '<' | '&') {
            return String::from("&");
        }
        if first == '#' {
            return self.consume_numeric_char_ref();
        }
        if let Some(m) = lookup_named_entity(rest, in_attribute) {
            self.consume_bytes(m.consumed_bytes);
            if !m.ended_with_semicolon {
                self.err(
                    "html.missing-semicolon-after-character-reference",
                    "missing semicolon",
                );
            }
            let mut out = String::with_capacity(8);
            out.push(m.first);
            if let Some(s) = m.second {
                out.push(s);
            }
            return out;
        }
        // Ambiguous ampersand — check if an ASCII alnum sequence ends in `;`.
        if let Some(semi) = rest.find(';') {
            let body = &rest[..semi];
            if !body.is_empty() && body.bytes().all(|b| b.is_ascii_alphanumeric()) {
                self.err("html.unknown-named-character-reference", "unknown entity");
            }
        }
        String::from("&")
    }

    fn consume_numeric_char_ref(&mut self) -> String {
        let rest = &self.peek_rest()[1..]; // skip '#'
        let (is_hex, digits_src) = if rest.starts_with('x') || rest.starts_with('X') {
            (true, &rest[1..])
        } else {
            (false, rest)
        };
        let mut digit_count = 0_usize;
        let mut value = 0_u32;
        for b in digits_src.bytes() {
            let d = if is_hex {
                match b {
                    b'0'..=b'9' => Some(u32::from(b - b'0')),
                    b'a'..=b'f' => Some(u32::from(b - b'a' + 10)),
                    b'A'..=b'F' => Some(u32::from(b - b'A' + 10)),
                    _ => None,
                }
            } else if b.is_ascii_digit() {
                Some(u32::from(b - b'0'))
            } else {
                None
            };
            if let Some(dv) = d {
                value = value
                    .saturating_mul(if is_hex { 16 } else { 10 })
                    .saturating_add(dv);
                digit_count += 1;
            } else {
                break;
            }
        }
        if digit_count == 0 {
            self.err(
                "html.absence-of-digits-in-numeric-character-reference",
                "no digits in numeric char ref",
            );
            return String::from("&");
        }
        let header_len = 1 + usize::from(is_hex);
        self.consume_bytes(header_len + digit_count);
        if self.peek_rest().starts_with(';') {
            self.consume_bytes(1);
        } else {
            self.err(
                "html.missing-semicolon-after-character-reference",
                "missing semicolon",
            );
        }
        let resolved = resolve_numeric_char_ref(value);
        if let Some(code) = resolved.error_code {
            self.err(code, "invalid numeric character reference");
        }
        resolved.ch.to_string()
    }

    fn push_attr_str(&mut self, s: &str) {
        if let Some(tag) = self.tag.as_mut() {
            tag.cur_attr_val.push_str(s);
        }
    }

    fn step(&mut self) {
        use TokenizerState as S;
        match self.state {
            S::Data => self.step_data(),
            S::Rcdata => self.step_rcdata(),
            S::Rawtext => self.step_rawtext(),
            S::ScriptData => self.step_script_data(),
            S::Plaintext => self.step_plaintext(),
            S::TagOpen => self.step_tag_open(),
            S::EndTagOpen => self.step_end_tag_open(),
            S::TagName => self.step_tag_name(),
            S::SelfClosingStartTag => self.step_self_closing_start_tag(),
            S::BeforeAttributeName
            | S::AttributeName
            | S::AfterAttributeName
            | S::BeforeAttributeValue
            | S::AttributeValueDoubleQuoted
            | S::AttributeValueSingleQuoted
            | S::AttributeValueUnquoted
            | S::AfterAttributeValueQuoted => self.step_attribute_state(),
            S::BogusComment
            | S::MarkupDeclarationOpen
            | S::CommentStart
            | S::CommentStartDash
            | S::Comment
            | S::CommentLessThanSign
            | S::CommentLessThanSignBang
            | S::CommentLessThanSignBangDash
            | S::CommentLessThanSignBangDashDash
            | S::CommentEndDash
            | S::CommentEnd
            | S::CommentEndBang => self.step_comment_state(),
            S::Doctype
            | S::BeforeDoctypeName
            | S::DoctypeName
            | S::AfterDoctypeName
            | S::AfterDoctypePublicKeyword
            | S::BeforeDoctypePublicIdentifier
            | S::DoctypePublicIdentifierDoubleQuoted
            | S::DoctypePublicIdentifierSingleQuoted
            | S::AfterDoctypePublicIdentifier
            | S::BetweenDoctypePublicAndSystemIdentifiers
            | S::AfterDoctypeSystemKeyword
            | S::BeforeDoctypeSystemIdentifier
            | S::DoctypeSystemIdentifierDoubleQuoted
            | S::DoctypeSystemIdentifierSingleQuoted
            | S::AfterDoctypeSystemIdentifier
            | S::BogusDoctype => self.step_doctype_state(),
            S::CdataSection | S::CdataSectionBracket | S::CdataSectionEnd => {
                self.step_cdata_state();
            }
            S::RcdataLessThanSign
            | S::RcdataEndTagOpen
            | S::RcdataEndTagName
            | S::RawtextLessThanSign
            | S::RawtextEndTagOpen
            | S::RawtextEndTagName => self.step_rcdata_rawtext_end(),
            _ => self.step_script_states(),
        }
    }

    fn step_data(&mut self) {
        match self.next_char() {
            Some('&') => {
                let s = self.consume_char_ref(false);
                self.push_str(&s);
            }
            Some('<') => self.state = TokenizerState::TagOpen,
            Some('\0') => {
                self.err("html.unexpected-null-character", "null in data");
                self.push_char('\0');
            }
            Some(ch) => self.push_char(ch),
            None => self.emit_eof(),
        }
    }

    fn step_rcdata(&mut self) {
        match self.next_char() {
            Some('&') => {
                let s = self.consume_char_ref(false);
                self.push_str(&s);
            }
            Some('<') => self.state = TokenizerState::RcdataLessThanSign,
            Some('\0') => {
                self.err("html.unexpected-null-character", "null in rcdata");
                self.push_char('\u{FFFD}');
            }
            Some(ch) => self.push_char(ch),
            None => self.emit_eof(),
        }
    }

    fn step_rawtext(&mut self) {
        match self.next_char() {
            Some('<') => self.state = TokenizerState::RawtextLessThanSign,
            Some('\0') => {
                self.err("html.unexpected-null-character", "null in rawtext");
                self.push_char('\u{FFFD}');
            }
            Some(ch) => self.push_char(ch),
            None => self.emit_eof(),
        }
    }

    fn step_script_data(&mut self) {
        match self.next_char() {
            Some('<') => self.state = TokenizerState::ScriptDataLessThanSign,
            Some('\0') => {
                self.err("html.unexpected-null-character", "null in script");
                self.push_char('\u{FFFD}');
            }
            Some(ch) => self.push_char(ch),
            None => self.emit_eof(),
        }
    }

    fn step_plaintext(&mut self) {
        match self.next_char() {
            Some('\0') => {
                self.err("html.unexpected-null-character", "null in plaintext");
                self.push_char('\u{FFFD}');
            }
            Some(ch) => self.push_char(ch),
            None => self.emit_eof(),
        }
    }

    fn step_tag_open(&mut self) {
        let saved_pos = self.pos;
        match self.next_char() {
            Some('!') => self.state = TokenizerState::MarkupDeclarationOpen,
            Some('/') => self.state = TokenizerState::EndTagOpen,
            Some(ch) if ch.is_ascii_alphabetic() => {
                let mut tb = TagBuilder::new(false);
                tb.name.push(ch.to_ascii_lowercase());
                self.tag = Some(tb);
                self.state = TokenizerState::TagName;
            }
            Some('?') => {
                self.err(
                    "html.unexpected-question-mark-instead-of-tag-name",
                    "unexpected '?'",
                );
                self.comment_buf.clear();
                self.comment_buf.push('?');
                self.state = TokenizerState::BogusComment;
            }
            Some(_) => {
                self.pos = saved_pos;
                self.err("html.invalid-first-character-of-tag-name", "bad tag start");
                self.push_char('<');
                self.state = TokenizerState::Data;
            }
            None => {
                self.err("html.eof-before-tag-name", "eof before tag name");
                self.push_char('<');
                self.emit_eof();
            }
        }
    }

    fn step_end_tag_open(&mut self) {
        let saved_pos = self.pos;
        match self.next_char() {
            Some(ch) if ch.is_ascii_alphabetic() => {
                let mut tb = TagBuilder::new(true);
                tb.name.push(ch.to_ascii_lowercase());
                self.tag = Some(tb);
                self.state = TokenizerState::TagName;
            }
            Some('>') => {
                self.err("html.missing-end-tag-name", "empty end tag");
                self.state = TokenizerState::Data;
            }
            Some(_) => {
                self.pos = saved_pos;
                self.err("html.invalid-first-character-of-tag-name", "bad end tag");
                self.comment_buf.clear();
                self.state = TokenizerState::BogusComment;
            }
            None => {
                self.err("html.eof-before-tag-name", "eof in end tag open");
                self.push_str("</");
                self.emit_eof();
            }
        }
    }

    fn step_tag_name(&mut self) {
        match self.next_char() {
            Some(ch) if is_ws(ch) => self.state = TokenizerState::BeforeAttributeName,
            Some('/') => self.state = TokenizerState::SelfClosingStartTag,
            Some('>') => {
                self.state = TokenizerState::Data;
                self.emit_current_tag();
            }
            Some('\0') => {
                self.err("html.unexpected-null-character", "null in tag name");
                if let Some(t) = self.tag.as_mut() {
                    t.name.push('\u{FFFD}');
                }
            }
            Some(ch) => {
                if let Some(t) = self.tag.as_mut() {
                    t.name.push(ch.to_ascii_lowercase());
                }
            }
            None => {
                self.err("html.eof-in-tag", "eof in tag name");
                self.emit_eof();
            }
        }
    }

    fn step_self_closing_start_tag(&mut self) {
        let saved_pos = self.pos;
        match self.next_char() {
            Some('>') => {
                if let Some(t) = self.tag.as_mut() {
                    t.self_closing = true;
                }
                self.state = TokenizerState::Data;
                self.emit_current_tag();
            }
            Some(_) => {
                self.pos = saved_pos;
                self.err(
                    "html.unexpected-solidus-in-tag",
                    "unexpected '/' in start tag",
                );
                self.state = TokenizerState::BeforeAttributeName;
            }
            None => {
                self.err("html.eof-in-tag", "eof in self-closing tag");
                self.emit_eof();
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn step_attribute_state(&mut self) {
        use TokenizerState as S;
        match self.state {
            S::BeforeAttributeName => {
                let saved = self.pos;
                match self.next_char() {
                    Some(ch) if is_ws(ch) => {}
                    Some('/' | '>') | None => {
                        self.pos = saved;
                        self.state = S::AfterAttributeName;
                    }
                    Some('=') => {
                        self.err("html.unexpected-equals-sign-before-attribute-name", "'='");
                        if let Some(t) = self.tag.as_mut() {
                            t.in_attr = true;
                            t.cur_attr_name.push('=');
                        }
                        self.state = S::AttributeName;
                    }
                    Some('\0') => {
                        self.err("html.unexpected-null-character", "null before attr name");
                        if let Some(t) = self.tag.as_mut() {
                            t.in_attr = true;
                            t.cur_attr_name.push('\u{FFFD}');
                        }
                        self.state = S::AttributeName;
                    }
                    Some(ch) => {
                        if let Some(t) = self.tag.as_mut() {
                            t.in_attr = true;
                            t.cur_attr_name.push(ch.to_ascii_lowercase());
                        }
                        self.state = S::AttributeName;
                    }
                }
            }
            S::AttributeName => match self.next_char() {
                Some(ch) if is_ws(ch) => self.state = S::AfterAttributeName,
                Some('/') => {
                    if let Some(t) = self.tag.as_mut() {
                        t.finish_attr(&mut self.diagnostics);
                    }
                    self.state = S::SelfClosingStartTag;
                }
                Some('=') => self.state = S::BeforeAttributeValue,
                Some('>') => {
                    self.state = S::Data;
                    self.emit_current_tag();
                }
                Some('\0') => {
                    self.err("html.unexpected-null-character", "null in attr name");
                    if let Some(t) = self.tag.as_mut() {
                        t.cur_attr_name.push('\u{FFFD}');
                    }
                }
                Some(ch) => {
                    if matches!(ch, '"' | '\'' | '<') {
                        self.err("html.unexpected-character-in-attribute-name", "bad attr ch");
                    }
                    if let Some(t) = self.tag.as_mut() {
                        t.cur_attr_name.push(ch.to_ascii_lowercase());
                    }
                }
                None => {
                    self.err("html.eof-in-tag", "eof in attr name");
                    self.emit_eof();
                }
            },
            S::AfterAttributeName => {
                let saved = self.pos;
                match self.next_char() {
                    Some(ch) if is_ws(ch) => {}
                    Some('/') => {
                        if let Some(t) = self.tag.as_mut() {
                            t.finish_attr(&mut self.diagnostics);
                        }
                        self.state = S::SelfClosingStartTag;
                    }
                    Some('=') => self.state = S::BeforeAttributeValue,
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_current_tag();
                    }
                    Some(_) => {
                        self.pos = saved;
                        if let Some(t) = self.tag.as_mut() {
                            t.finish_attr(&mut self.diagnostics);
                        }
                        self.state = S::BeforeAttributeName;
                    }
                    None => {
                        self.err("html.eof-in-tag", "eof after attr name");
                        self.emit_eof();
                    }
                }
            }
            S::BeforeAttributeValue => {
                let saved = self.pos;
                match self.next_char() {
                    Some(ch) if is_ws(ch) => {}
                    Some('"') => self.state = S::AttributeValueDoubleQuoted,
                    Some('\'') => self.state = S::AttributeValueSingleQuoted,
                    Some('>') => {
                        self.err("html.missing-attribute-value", "missing attr value");
                        self.state = S::Data;
                        self.emit_current_tag();
                    }
                    Some(_) => {
                        self.pos = saved;
                        self.state = S::AttributeValueUnquoted;
                    }
                    None => {
                        self.err("html.eof-in-tag", "eof before attr value");
                        self.emit_eof();
                    }
                }
            }
            S::AttributeValueDoubleQuoted => match self.next_char() {
                Some('"') => {
                    if let Some(t) = self.tag.as_mut() {
                        t.finish_attr(&mut self.diagnostics);
                    }
                    self.state = S::AfterAttributeValueQuoted;
                }
                Some('&') => {
                    let s = self.consume_char_ref(true);
                    self.push_attr_str(&s);
                }
                Some('\0') => {
                    self.err("html.unexpected-null-character", "null in attr value");
                    self.push_attr_str("\u{FFFD}");
                }
                Some(ch) => {
                    if let Some(t) = self.tag.as_mut() {
                        t.cur_attr_val.push(ch);
                    }
                }
                None => {
                    self.err("html.eof-in-tag", "eof in double-quoted attr");
                    self.emit_eof();
                }
            },
            S::AttributeValueSingleQuoted => match self.next_char() {
                Some('\'') => {
                    if let Some(t) = self.tag.as_mut() {
                        t.finish_attr(&mut self.diagnostics);
                    }
                    self.state = S::AfterAttributeValueQuoted;
                }
                Some('&') => {
                    let s = self.consume_char_ref(true);
                    self.push_attr_str(&s);
                }
                Some('\0') => {
                    self.err("html.unexpected-null-character", "null in attr value");
                    self.push_attr_str("\u{FFFD}");
                }
                Some(ch) => {
                    if let Some(t) = self.tag.as_mut() {
                        t.cur_attr_val.push(ch);
                    }
                }
                None => {
                    self.err("html.eof-in-tag", "eof in single-quoted attr");
                    self.emit_eof();
                }
            },
            S::AttributeValueUnquoted => match self.next_char() {
                Some(ch) if is_ws(ch) => {
                    if let Some(t) = self.tag.as_mut() {
                        t.finish_attr(&mut self.diagnostics);
                    }
                    self.state = S::BeforeAttributeName;
                }
                Some('&') => {
                    let s = self.consume_char_ref(true);
                    self.push_attr_str(&s);
                }
                Some('>') => {
                    self.state = S::Data;
                    self.emit_current_tag();
                }
                Some('\0') => {
                    self.err("html.unexpected-null-character", "null in unquoted attr");
                    self.push_attr_str("\u{FFFD}");
                }
                Some(ch) => {
                    if matches!(ch, '"' | '\'' | '<' | '=' | '`') {
                        self.err(
                            "html.unexpected-character-in-unquoted-attribute-value",
                            "bad unquoted attr char",
                        );
                    }
                    if let Some(t) = self.tag.as_mut() {
                        t.cur_attr_val.push(ch);
                    }
                }
                None => {
                    self.err("html.eof-in-tag", "eof in unquoted attr");
                    self.emit_eof();
                }
            },
            S::AfterAttributeValueQuoted => {
                let saved = self.pos;
                match self.next_char() {
                    Some(ch) if is_ws(ch) => self.state = S::BeforeAttributeName,
                    Some('/') => self.state = S::SelfClosingStartTag,
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_current_tag();
                    }
                    Some(_) => {
                        self.pos = saved;
                        self.err(
                            "html.missing-whitespace-between-attributes",
                            "missing whitespace between attributes",
                        );
                        self.state = S::BeforeAttributeName;
                    }
                    None => {
                        self.err("html.eof-in-tag", "eof after quoted attr");
                        self.emit_eof();
                    }
                }
            }
            _ => unreachable!(),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn step_comment_state(&mut self) {
        use TokenizerState as S;
        match self.state {
            S::MarkupDeclarationOpen => {
                if self.starts_with_exact("--") {
                    self.consume_bytes(2);
                    self.comment_buf.clear();
                    self.state = S::CommentStart;
                } else if self.starts_with_ci("DOCTYPE") {
                    self.consume_bytes(7);
                    self.state = S::Doctype;
                } else if self.starts_with_exact("[CDATA[") {
                    self.consume_bytes(7);
                    if self.in_foreign_content {
                        self.state = S::CdataSection;
                    } else {
                        self.err("html.cdata-in-html-content", "CDATA in HTML content");
                        self.comment_buf.clear();
                        self.comment_buf.push_str("[CDATA[");
                        self.state = S::BogusComment;
                    }
                } else {
                    self.err("html.incorrectly-opened-comment", "bad markup decl");
                    self.comment_buf.clear();
                    self.state = S::BogusComment;
                }
            }
            S::BogusComment => match self.next_char() {
                Some('>') => {
                    self.state = S::Data;
                    self.emit_current_comment();
                }
                Some('\0') => {
                    self.err("html.unexpected-null-character", "null in bogus comment");
                    self.comment_buf.push('\u{FFFD}');
                }
                Some(ch) => self.comment_buf.push(ch),
                None => {
                    self.emit_current_comment();
                    self.emit_eof();
                }
            },
            S::CommentStart => {
                let saved = self.pos;
                match self.next_char() {
                    Some('-') => self.state = S::CommentStartDash,
                    Some('>') => {
                        self.err("html.abrupt-closing-of-empty-comment", "abrupt comment");
                        self.state = S::Data;
                        self.emit_current_comment();
                    }
                    Some(_) | None => {
                        self.pos = saved;
                        self.state = S::Comment;
                    }
                }
            }
            S::CommentStartDash => {
                let saved = self.pos;
                match self.next_char() {
                    Some('-') => self.state = S::CommentEnd,
                    Some('>') => {
                        self.err("html.abrupt-closing-of-empty-comment", "abrupt comment");
                        self.state = S::Data;
                        self.emit_current_comment();
                    }
                    None => {
                        self.err("html.eof-in-comment", "eof in comment");
                        self.emit_current_comment();
                        self.emit_eof();
                    }
                    Some(_) => {
                        self.pos = saved;
                        self.comment_buf.push('-');
                        self.state = S::Comment;
                    }
                }
            }
            S::Comment => match self.next_char() {
                Some('<') => {
                    self.comment_buf.push('<');
                    self.state = S::CommentLessThanSign;
                }
                Some('-') => self.state = S::CommentEndDash,
                Some('\0') => {
                    self.err("html.unexpected-null-character", "null in comment");
                    self.comment_buf.push('\u{FFFD}');
                }
                Some(ch) => self.comment_buf.push(ch),
                None => {
                    self.err("html.eof-in-comment", "eof in comment");
                    self.emit_current_comment();
                    self.emit_eof();
                }
            },
            S::CommentLessThanSign => {
                let saved = self.pos;
                match self.next_char() {
                    Some('!') => {
                        self.comment_buf.push('!');
                        self.state = S::CommentLessThanSignBang;
                    }
                    Some('<') => self.comment_buf.push('<'),
                    Some(_) | None => {
                        self.pos = saved;
                        self.state = S::Comment;
                    }
                }
            }
            S::CommentLessThanSignBang => {
                let saved = self.pos;
                if self.next_char() == Some('-') {
                    self.state = S::CommentLessThanSignBangDash;
                } else {
                    self.pos = saved;
                    self.state = S::Comment;
                }
            }
            S::CommentLessThanSignBangDash => {
                let saved = self.pos;
                if self.next_char() == Some('-') {
                    self.state = S::CommentLessThanSignBangDashDash;
                } else {
                    self.pos = saved;
                    self.state = S::CommentEndDash;
                }
            }
            S::CommentLessThanSignBangDashDash => {
                let saved = self.pos;
                match self.next_char() {
                    Some('>') | None => {
                        self.pos = saved;
                        self.state = S::CommentEnd;
                    }
                    Some(_) => {
                        self.pos = saved;
                        self.err("html.nested-comment", "nested comment");
                        self.state = S::CommentEnd;
                    }
                }
            }
            S::CommentEndDash => {
                let saved = self.pos;
                match self.next_char() {
                    Some('-') => self.state = S::CommentEnd,
                    None => {
                        self.err("html.eof-in-comment", "eof in comment end dash");
                        self.emit_current_comment();
                        self.emit_eof();
                    }
                    Some(_) => {
                        self.pos = saved;
                        self.comment_buf.push('-');
                        self.state = S::Comment;
                    }
                }
            }
            S::CommentEnd => {
                let saved = self.pos;
                match self.next_char() {
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_current_comment();
                    }
                    Some('!') => self.state = S::CommentEndBang,
                    Some('-') => self.comment_buf.push('-'),
                    None => {
                        self.err("html.eof-in-comment", "eof in comment end");
                        self.emit_current_comment();
                        self.emit_eof();
                    }
                    Some(_) => {
                        self.pos = saved;
                        self.comment_buf.push_str("--");
                        self.state = S::Comment;
                    }
                }
            }
            S::CommentEndBang => {
                let saved = self.pos;
                match self.next_char() {
                    Some('-') => {
                        self.comment_buf.push_str("--!");
                        self.state = S::CommentEndDash;
                    }
                    Some('>') => {
                        self.err("html.incorrectly-closed-comment", "--!> comment close");
                        self.state = S::Data;
                        self.emit_current_comment();
                    }
                    None => {
                        self.err("html.eof-in-comment", "eof in comment end bang");
                        self.emit_current_comment();
                        self.emit_eof();
                    }
                    Some(_) => {
                        self.pos = saved;
                        self.comment_buf.push_str("--!");
                        self.state = S::Comment;
                    }
                }
            }
            _ => unreachable!(),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn step_doctype_state(&mut self) {
        use TokenizerState as S;
        match self.state {
            S::Doctype => {
                let saved = self.pos;
                match self.next_char() {
                    Some(ch) if is_ws(ch) => self.state = S::BeforeDoctypeName,
                    Some('>') => {
                        self.pos = saved;
                        self.state = S::BeforeDoctypeName;
                    }
                    None => {
                        self.err("html.eof-in-doctype", "eof in doctype");
                        self.doctype = Some(DoctypeToken {
                            force_quirks: true,
                            ..Default::default()
                        });
                        self.emit_current_doctype();
                        self.emit_eof();
                    }
                    Some(_) => {
                        self.pos = saved;
                        self.err(
                            "html.missing-whitespace-before-doctype-name",
                            "missing ws before doctype name",
                        );
                        self.state = S::BeforeDoctypeName;
                    }
                }
            }
            S::BeforeDoctypeName => match self.next_char() {
                Some(ch) if is_ws(ch) => {}
                Some('\0') => {
                    self.err("html.unexpected-null-character", "null in doctype name");
                    self.doctype = Some(DoctypeToken {
                        name: Some(String::from("\u{FFFD}")),
                        ..Default::default()
                    });
                    self.state = S::DoctypeName;
                }
                Some('>') => {
                    self.err("html.missing-doctype-name", "missing doctype name");
                    self.doctype = Some(DoctypeToken {
                        force_quirks: true,
                        ..Default::default()
                    });
                    self.state = S::Data;
                    self.emit_current_doctype();
                }
                Some(ch) => {
                    self.doctype = Some(DoctypeToken {
                        name: Some(ch.to_ascii_lowercase().to_string()),
                        ..Default::default()
                    });
                    self.state = S::DoctypeName;
                }
                None => {
                    self.err("html.eof-in-doctype", "eof before doctype name");
                    self.doctype = Some(DoctypeToken {
                        force_quirks: true,
                        ..Default::default()
                    });
                    self.emit_current_doctype();
                    self.emit_eof();
                }
            },
            S::DoctypeName => match self.next_char() {
                Some(ch) if is_ws(ch) => self.state = S::AfterDoctypeName,
                Some('>') => {
                    self.state = S::Data;
                    self.emit_current_doctype();
                }
                Some('\0') => {
                    self.err("html.unexpected-null-character", "null in doctype name");
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.name.get_or_insert_with(String::new).push('\u{FFFD}');
                    }
                }
                Some(ch) => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.name
                            .get_or_insert_with(String::new)
                            .push(ch.to_ascii_lowercase());
                    }
                }
                None => {
                    self.err("html.eof-in-doctype", "eof in doctype name");
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.emit_current_doctype();
                    self.emit_eof();
                }
            },
            S::AfterDoctypeName => {
                if self.peek_rest().is_empty() {
                    self.err("html.eof-in-doctype", "eof after doctype name");
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.emit_current_doctype();
                    self.emit_eof();
                } else if self.starts_with_ci("PUBLIC") {
                    self.consume_bytes(6);
                    self.state = S::AfterDoctypePublicKeyword;
                } else if self.starts_with_ci("SYSTEM") {
                    self.consume_bytes(6);
                    self.state = S::AfterDoctypeSystemKeyword;
                } else {
                    match self.next_char() {
                        Some(ch) if is_ws(ch) => {}
                        Some('>') => {
                            self.state = S::Data;
                            self.emit_current_doctype();
                        }
                        Some(_) => {
                            self.err("html.invalid-character-sequence-after-doctype-name", "bad");
                            if let Some(dt) = self.doctype.as_mut() {
                                dt.force_quirks = true;
                            }
                            self.state = S::BogusDoctype;
                        }
                        None => {}
                    }
                }
            }
            S::AfterDoctypePublicKeyword => match self.next_char() {
                Some(ch) if is_ws(ch) => self.state = S::BeforeDoctypePublicIdentifier,
                Some('"') => {
                    self.err("html.missing-whitespace-after-doctype-public-keyword", "ws");
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.public_id = Some(String::new());
                    }
                    self.state = S::DoctypePublicIdentifierDoubleQuoted;
                }
                Some('\'') => {
                    self.err("html.missing-whitespace-after-doctype-public-keyword", "ws");
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.public_id = Some(String::new());
                    }
                    self.state = S::DoctypePublicIdentifierSingleQuoted;
                }
                Some('>') => {
                    self.err("html.missing-doctype-public-identifier", "missing pub id");
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.state = S::Data;
                    self.emit_current_doctype();
                }
                Some(_) => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.state = S::BogusDoctype;
                }
                None => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.emit_current_doctype();
                    self.emit_eof();
                }
            },
            S::BeforeDoctypePublicIdentifier => match self.next_char() {
                Some(ch) if is_ws(ch) => {}
                Some('"') => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.public_id = Some(String::new());
                    }
                    self.state = S::DoctypePublicIdentifierDoubleQuoted;
                }
                Some('\'') => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.public_id = Some(String::new());
                    }
                    self.state = S::DoctypePublicIdentifierSingleQuoted;
                }
                Some('>') => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.state = S::Data;
                    self.emit_current_doctype();
                }
                Some(_) => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.state = S::BogusDoctype;
                }
                None => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.emit_current_doctype();
                    self.emit_eof();
                }
            },
            S::DoctypePublicIdentifierDoubleQuoted | S::DoctypePublicIdentifierSingleQuoted => {
                let quote = if self.state == S::DoctypePublicIdentifierDoubleQuoted {
                    '"'
                } else {
                    '\''
                };
                match self.next_char() {
                    Some(ch) if ch == quote => self.state = S::AfterDoctypePublicIdentifier,
                    Some('\0') => {
                        if let Some(dt) = self.doctype.as_mut() {
                            dt.public_id
                                .get_or_insert_with(String::new)
                                .push('\u{FFFD}');
                        }
                    }
                    Some('>') => {
                        if let Some(dt) = self.doctype.as_mut() {
                            dt.force_quirks = true;
                        }
                        self.state = S::Data;
                        self.emit_current_doctype();
                    }
                    Some(ch) => {
                        if let Some(dt) = self.doctype.as_mut() {
                            dt.public_id.get_or_insert_with(String::new).push(ch);
                        }
                    }
                    None => {
                        if let Some(dt) = self.doctype.as_mut() {
                            dt.force_quirks = true;
                        }
                        self.emit_current_doctype();
                        self.emit_eof();
                    }
                }
            }
            S::AfterDoctypePublicIdentifier => match self.next_char() {
                Some(ch) if is_ws(ch) => {
                    self.state = S::BetweenDoctypePublicAndSystemIdentifiers;
                }
                Some('>') => {
                    self.state = S::Data;
                    self.emit_current_doctype();
                }
                Some('"') => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.system_id = Some(String::new());
                    }
                    self.state = S::DoctypeSystemIdentifierDoubleQuoted;
                }
                Some('\'') => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.system_id = Some(String::new());
                    }
                    self.state = S::DoctypeSystemIdentifierSingleQuoted;
                }
                Some(_) => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.state = S::BogusDoctype;
                }
                None => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.emit_current_doctype();
                    self.emit_eof();
                }
            },
            S::BetweenDoctypePublicAndSystemIdentifiers
            | S::AfterDoctypeSystemKeyword
            | S::BeforeDoctypeSystemIdentifier => match self.next_char() {
                Some(ch) if is_ws(ch) => {
                    if self.state == S::AfterDoctypeSystemKeyword {
                        self.state = S::BeforeDoctypeSystemIdentifier;
                    }
                }
                Some('>') => {
                    if self.state != S::BetweenDoctypePublicAndSystemIdentifiers {
                        if let Some(dt) = self.doctype.as_mut() {
                            dt.force_quirks = true;
                        }
                    }
                    self.state = S::Data;
                    self.emit_current_doctype();
                }
                Some('"') => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.system_id = Some(String::new());
                    }
                    self.state = S::DoctypeSystemIdentifierDoubleQuoted;
                }
                Some('\'') => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.system_id = Some(String::new());
                    }
                    self.state = S::DoctypeSystemIdentifierSingleQuoted;
                }
                Some(_) => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.state = S::BogusDoctype;
                }
                None => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.emit_current_doctype();
                    self.emit_eof();
                }
            },
            S::DoctypeSystemIdentifierDoubleQuoted | S::DoctypeSystemIdentifierSingleQuoted => {
                let quote = if self.state == S::DoctypeSystemIdentifierDoubleQuoted {
                    '"'
                } else {
                    '\''
                };
                match self.next_char() {
                    Some(ch) if ch == quote => self.state = S::AfterDoctypeSystemIdentifier,
                    Some('\0') => {
                        if let Some(dt) = self.doctype.as_mut() {
                            dt.system_id
                                .get_or_insert_with(String::new)
                                .push('\u{FFFD}');
                        }
                    }
                    Some('>') => {
                        if let Some(dt) = self.doctype.as_mut() {
                            dt.force_quirks = true;
                        }
                        self.state = S::Data;
                        self.emit_current_doctype();
                    }
                    Some(ch) => {
                        if let Some(dt) = self.doctype.as_mut() {
                            dt.system_id.get_or_insert_with(String::new).push(ch);
                        }
                    }
                    None => {
                        if let Some(dt) = self.doctype.as_mut() {
                            dt.force_quirks = true;
                        }
                        self.emit_current_doctype();
                        self.emit_eof();
                    }
                }
            }
            S::AfterDoctypeSystemIdentifier => match self.next_char() {
                Some(ch) if is_ws(ch) => {}
                Some('>') => {
                    self.state = S::Data;
                    self.emit_current_doctype();
                }
                Some(_) => {
                    self.err(
                        "html.unexpected-character-after-doctype-system-identifier",
                        "unexpected char after doctype sys id",
                    );
                    self.state = S::BogusDoctype;
                }
                None => {
                    if let Some(dt) = self.doctype.as_mut() {
                        dt.force_quirks = true;
                    }
                    self.emit_current_doctype();
                    self.emit_eof();
                }
            },
            S::BogusDoctype => match self.next_char() {
                Some('>') => {
                    self.state = S::Data;
                    self.emit_current_doctype();
                }
                Some('\0') => {
                    self.err("html.unexpected-null-character", "null in bogus doctype");
                }
                Some(_) => {}
                None => {
                    self.emit_current_doctype();
                    self.emit_eof();
                }
            },
            _ => unreachable!(),
        }
    }

    fn step_cdata_state(&mut self) {
        use TokenizerState as S;
        match self.state {
            S::CdataSection => match self.next_char() {
                Some(']') => self.state = S::CdataSectionBracket,
                Some(ch) => self.push_char(ch),
                None => {
                    self.err("html.eof-in-cdata", "eof in cdata");
                    self.emit_eof();
                }
            },
            S::CdataSectionBracket => {
                let saved = self.pos;
                if self.next_char() == Some(']') {
                    self.state = S::CdataSectionEnd;
                } else {
                    self.pos = saved;
                    self.push_char(']');
                    self.state = S::CdataSection;
                }
            }
            S::CdataSectionEnd => {
                let saved = self.pos;
                match self.next_char() {
                    Some(']') => self.push_char(']'),
                    Some('>') => self.state = S::Data,
                    Some(_) | None => {
                        self.pos = saved;
                        self.push_str("]]");
                        self.state = S::CdataSection;
                    }
                }
            }
            _ => unreachable!(),
        }
    }

    fn step_rcdata_rawtext_end(&mut self) {
        use TokenizerState as S;
        let is_rcdata = matches!(
            self.state,
            S::RcdataLessThanSign | S::RcdataEndTagOpen | S::RcdataEndTagName
        );
        let base_state = if is_rcdata { S::Rcdata } else { S::Rawtext };
        let open_state = if is_rcdata {
            S::RcdataEndTagOpen
        } else {
            S::RawtextEndTagOpen
        };
        let name_state = if is_rcdata {
            S::RcdataEndTagName
        } else {
            S::RawtextEndTagName
        };

        if self.state == S::RcdataLessThanSign || self.state == S::RawtextLessThanSign {
            let saved = self.pos;
            if self.next_char() == Some('/') {
                self.temp_buf.clear();
                self.state = open_state;
            } else {
                self.pos = saved;
                self.push_char('<');
                self.state = base_state;
            }
        } else if self.state == open_state {
            let saved = self.pos;
            match self.next_char() {
                Some(ch) if ch.is_ascii_alphabetic() => {
                    let mut tb = TagBuilder::new(true);
                    tb.name.push(ch.to_ascii_lowercase());
                    self.tag = Some(tb);
                    self.temp_buf.push(ch);
                    self.state = name_state;
                }
                _ => {
                    self.pos = saved;
                    self.push_str("</");
                    self.state = base_state;
                }
            }
        } else {
            let saved = self.pos;
            match self.next_char() {
                Some(ch) if is_ws(ch) && self.is_appropriate_end_tag() => {
                    self.state = S::BeforeAttributeName;
                }
                Some('/') if self.is_appropriate_end_tag() => {
                    self.state = S::SelfClosingStartTag;
                }
                Some('>') if self.is_appropriate_end_tag() => {
                    self.state = S::Data;
                    self.emit_current_tag();
                }
                Some(ch) if ch.is_ascii_alphabetic() => {
                    if let Some(t) = self.tag.as_mut() {
                        t.name.push(ch.to_ascii_lowercase());
                    }
                    self.temp_buf.push(ch);
                }
                _ => {
                    self.pos = saved;
                    self.tag = None;
                    let fallback = std::mem::take(&mut self.temp_buf);
                    self.push_str("</");
                    self.push_str(&fallback);
                    self.state = base_state;
                }
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn step_script_states(&mut self) {
        use TokenizerState as S;
        match self.state {
            S::ScriptDataLessThanSign => {
                let saved = self.pos;
                match self.next_char() {
                    Some('/') => {
                        self.temp_buf.clear();
                        self.state = S::ScriptDataEndTagOpen;
                    }
                    Some('!') => {
                        self.push_str("<!");
                        self.state = S::ScriptDataEscapeStart;
                    }
                    _ => {
                        self.pos = saved;
                        self.push_char('<');
                        self.state = S::ScriptData;
                    }
                }
            }
            S::ScriptDataEndTagOpen | S::ScriptDataEscapedEndTagOpen => {
                let is_esc = self.state == S::ScriptDataEscapedEndTagOpen;
                let saved = self.pos;
                match self.next_char() {
                    Some(ch) if ch.is_ascii_alphabetic() => {
                        let mut tb = TagBuilder::new(true);
                        tb.name.push(ch.to_ascii_lowercase());
                        self.tag = Some(tb);
                        self.temp_buf.push(ch);
                        self.state = if is_esc {
                            S::ScriptDataEscapedEndTagName
                        } else {
                            S::ScriptDataEndTagName
                        };
                    }
                    _ => {
                        self.pos = saved;
                        self.push_str("</");
                        self.state = if is_esc {
                            S::ScriptDataEscaped
                        } else {
                            S::ScriptData
                        };
                    }
                }
            }
            S::ScriptDataEndTagName | S::ScriptDataEscapedEndTagName => {
                let is_esc = self.state == S::ScriptDataEscapedEndTagName;
                let saved = self.pos;
                match self.next_char() {
                    Some(ch) if is_ws(ch) && self.is_appropriate_end_tag() => {
                        self.state = S::BeforeAttributeName;
                    }
                    Some('/') if self.is_appropriate_end_tag() => {
                        self.state = S::SelfClosingStartTag;
                    }
                    Some('>') if self.is_appropriate_end_tag() => {
                        self.state = S::Data;
                        self.emit_current_tag();
                    }
                    Some(ch) if ch.is_ascii_alphabetic() => {
                        if let Some(t) = self.tag.as_mut() {
                            t.name.push(ch.to_ascii_lowercase());
                        }
                        self.temp_buf.push(ch);
                    }
                    _ => {
                        self.pos = saved;
                        self.tag = None;
                        let fallback = std::mem::take(&mut self.temp_buf);
                        self.push_str("</");
                        self.push_str(&fallback);
                        self.state = if is_esc {
                            S::ScriptDataEscaped
                        } else {
                            S::ScriptData
                        };
                    }
                }
            }
            S::ScriptDataEscapeStart => {
                let saved = self.pos;
                if self.next_char() == Some('-') {
                    self.push_char('-');
                    self.state = S::ScriptDataEscapeStartDash;
                } else {
                    self.pos = saved;
                    self.state = S::ScriptData;
                }
            }
            S::ScriptDataEscapeStartDash => {
                let saved = self.pos;
                if self.next_char() == Some('-') {
                    self.push_char('-');
                    self.state = S::ScriptDataEscapedDashDash;
                } else {
                    self.pos = saved;
                    self.state = S::ScriptData;
                }
            }
            S::ScriptDataEscaped => match self.next_char() {
                Some('-') => {
                    self.push_char('-');
                    self.state = S::ScriptDataEscapedDash;
                }
                Some('<') => self.state = S::ScriptDataEscapedLessThanSign,
                Some('\0') => {
                    self.err("html.unexpected-null-character", "null in escaped script");
                    self.push_char('\u{FFFD}');
                }
                Some(ch) => self.push_char(ch),
                None => {
                    self.err("html.eof-in-script-html-comment-like-text", "eof in script");
                    self.emit_eof();
                }
            },
            S::ScriptDataEscapedDash => match self.next_char() {
                Some('-') => {
                    self.push_char('-');
                    self.state = S::ScriptDataEscapedDashDash;
                }
                Some('<') => self.state = S::ScriptDataEscapedLessThanSign,
                Some('\0') => {
                    self.push_char('\u{FFFD}');
                    self.state = S::ScriptDataEscaped;
                }
                Some(ch) => {
                    self.push_char(ch);
                    self.state = S::ScriptDataEscaped;
                }
                None => self.emit_eof(),
            },
            S::ScriptDataEscapedDashDash => match self.next_char() {
                Some('-') => self.push_char('-'),
                Some('<') => self.state = S::ScriptDataEscapedLessThanSign,
                Some('>') => {
                    self.push_char('>');
                    self.state = S::ScriptData;
                }
                Some('\0') => {
                    self.push_char('\u{FFFD}');
                    self.state = S::ScriptDataEscaped;
                }
                Some(ch) => {
                    self.push_char(ch);
                    self.state = S::ScriptDataEscaped;
                }
                None => self.emit_eof(),
            },
            S::ScriptDataEscapedLessThanSign => {
                let saved = self.pos;
                match self.next_char() {
                    Some('/') => {
                        self.temp_buf.clear();
                        self.state = S::ScriptDataEscapedEndTagOpen;
                    }
                    Some(ch) if ch.is_ascii_alphabetic() => {
                        self.temp_buf.clear();
                        self.temp_buf.push(ch.to_ascii_lowercase());
                        self.push_char('<');
                        self.push_char(ch);
                        self.state = S::ScriptDataDoubleEscapeStart;
                    }
                    _ => {
                        self.pos = saved;
                        self.push_char('<');
                        self.state = S::ScriptDataEscaped;
                    }
                }
            }
            S::ScriptDataDoubleEscapeStart | S::ScriptDataDoubleEscapeEnd => {
                let is_start = self.state == S::ScriptDataDoubleEscapeStart;
                let saved = self.pos;
                match self.next_char() {
                    Some(ch) if is_ws(ch) || ch == '/' || ch == '>' => {
                        self.push_char(ch);
                        let is_script = self.temp_buf == "script";
                        self.state = match (is_start, is_script) {
                            (true, true) | (false, false) => S::ScriptDataDoubleEscaped,
                            (true, false) | (false, true) => S::ScriptDataEscaped,
                        };
                    }
                    Some(ch) if ch.is_ascii_alphabetic() => {
                        self.temp_buf.push(ch.to_ascii_lowercase());
                        self.push_char(ch);
                    }
                    _ => {
                        self.pos = saved;
                        self.state = if is_start {
                            S::ScriptDataEscaped
                        } else {
                            S::ScriptDataDoubleEscaped
                        };
                    }
                }
            }
            S::ScriptDataDoubleEscaped => match self.next_char() {
                Some('-') => {
                    self.push_char('-');
                    self.state = S::ScriptDataDoubleEscapedDash;
                }
                Some('<') => {
                    self.push_char('<');
                    self.state = S::ScriptDataDoubleEscapedLessThanSign;
                }
                Some('\0') => self.push_char('\u{FFFD}'),
                Some(ch) => self.push_char(ch),
                None => self.emit_eof(),
            },
            S::ScriptDataDoubleEscapedDash => match self.next_char() {
                Some('-') => {
                    self.push_char('-');
                    self.state = S::ScriptDataDoubleEscapedDashDash;
                }
                Some('<') => {
                    self.push_char('<');
                    self.state = S::ScriptDataDoubleEscapedLessThanSign;
                }
                Some('\0') => {
                    self.push_char('\u{FFFD}');
                    self.state = S::ScriptDataDoubleEscaped;
                }
                Some(ch) => {
                    self.push_char(ch);
                    self.state = S::ScriptDataDoubleEscaped;
                }
                None => self.emit_eof(),
            },
            S::ScriptDataDoubleEscapedDashDash => match self.next_char() {
                Some('-') => self.push_char('-'),
                Some('<') => {
                    self.push_char('<');
                    self.state = S::ScriptDataDoubleEscapedLessThanSign;
                }
                Some('>') => {
                    self.push_char('>');
                    self.state = S::ScriptData;
                }
                Some('\0') => {
                    self.push_char('\u{FFFD}');
                    self.state = S::ScriptDataDoubleEscaped;
                }
                Some(ch) => {
                    self.push_char(ch);
                    self.state = S::ScriptDataDoubleEscaped;
                }
                None => self.emit_eof(),
            },
            S::ScriptDataDoubleEscapedLessThanSign => {
                let saved = self.pos;
                if self.next_char() == Some('/') {
                    self.temp_buf.clear();
                    self.push_char('/');
                    self.state = S::ScriptDataDoubleEscapeEnd;
                } else {
                    self.pos = saved;
                    self.state = S::ScriptDataDoubleEscaped;
                }
            }
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokenize;

    #[test]
    fn tokenizes_basic_tags_and_attributes() {
        let (toks, _) = tokenize(
            "<DIV id=\"main\" class='a b' data-x=val disabled id=\"dup\"/>Hi",
            TokenizerOptions::default(),
        );
        assert_eq!(
            toks,
            vec![
                Token::StartTag(TagToken {
                    name: String::from("div"),
                    self_closing: true,
                    attrs: vec![
                        Attribute::new("id", "main"),
                        Attribute::new("class", "a b"),
                        Attribute::new("data-x", "val"),
                        Attribute::new("disabled", ""),
                    ],
                }),
                Token::Characters(String::from("Hi")),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn tokenizes_comments_and_abrupt_closings() {
        let (toks, _) = tokenize(
            "<!-- ok --><!--><!---><!-- x --!>",
            TokenizerOptions::default(),
        );
        assert_eq!(
            toks,
            vec![
                Token::Comment(String::from(" ok ")),
                Token::Comment(String::new()),
                Token::Comment(String::new()),
                Token::Comment(String::from(" x ")),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn tokenizes_rcdata_rawtext_and_script_double_escape() {
        let opts = TokenizerOptions {
            initial_state: TokenizerState::ScriptData,
            last_start_tag: Some(String::from("script")),
            ..TokenizerOptions::default()
        };
        let (toks, _) = tokenize("<!-- <script></script> -->ok</script>", opts);
        assert_eq!(
            toks,
            vec![
                Token::Characters(String::from("<!-- <script></script> -->ok")),
                Token::EndTag(TagToken {
                    name: String::from("script"),
                    self_closing: false,
                    attrs: vec![],
                }),
                Token::Eof,
            ]
        );
    }
}
