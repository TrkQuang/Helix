//! Pull-based CSS Syntax Level 3 tokenizer (§4.3).

use helix_core::{Diagnostic, DiagnosticSink, HelixError, Severity, SourcePos, Span, Subsystem};

use crate::limits::CssLimits;
use crate::tokenizer::escape::{
    is_hex_digit, is_ident_code_point, is_non_printable, is_valid_escape, is_whitespace,
    sanitize_escaped_code_point, would_start_ident_sequence, would_start_number,
};
use crate::tokenizer::token::{Token, TokenKind};

/// Pull-based CSS Syntax Level 3 tokenizer with bounded diagnostics and resource ceilings.
#[derive(Debug)]
pub struct Tokenizer<'a> {
    input: &'a str,
    offset: usize,
    line: u32,
    column: u32,
    limits: CssLimits,
    tokens_emitted: usize,
    diagnostics: DiagnosticSink,
    aborted: Option<HelixError>,
}

impl<'a> Tokenizer<'a> {
    /// Creates a tokenizer using default [`CssLimits`].
    pub fn new(input: &'a str) -> Self {
        Self::with_limits(input, CssLimits::default())
    }

    /// Creates a tokenizer enforcing the supplied [`CssLimits`].
    pub fn with_limits(input: &'a str, limits: CssLimits) -> Self {
        let aborted = limits.check_stylesheet_bytes(input.len()).err();
        let mut diagnostics = DiagnosticSink::new(limits.max_diagnostics);
        if let Some(ref err) = aborted {
            diagnostics.record(Diagnostic {
                subsystem: Subsystem::Css,
                severity: Severity::Error,
                code: "css.limit-exceeded",
                message: err.to_string(),
                span: None,
            });
        }
        Self {
            input,
            offset: 0,
            line: 1,
            column: 1,
            limits,
            tokens_emitted: 0,
            diagnostics,
            aborted,
        }
    }

    /// Returns the bounded diagnostic sink populated during tokenization.
    pub fn diagnostics(&self) -> &DiagnosticSink {
        &self.diagnostics
    }

    /// Consumes the tokenizer and returns its diagnostic sink and any fatal limit error.
    pub fn into_parts(self) -> (DiagnosticSink, Option<HelixError>) {
        (self.diagnostics, self.aborted)
    }

    /// Returns any fatal [`HelixError`] that halted tokenization.
    pub fn aborted(&self) -> Option<&HelixError> {
        self.aborted.as_ref()
    }

    /// Tokenizes the entire input stream into a `Vec<Token>` (excluding trailing `Eof`).
    pub fn tokenize_all(&mut self) -> Vec<Token> {
        let mut out = Vec::new();
        loop {
            let tok = self.next_token();
            if tok.is_eof() {
                break;
            }
            out.push(tok);
        }
        out
    }

    /// Consumes and returns the next CSS [`Token`]. Returns [`TokenKind::Eof`] at end of input
    /// or after a fatal limit error.
    #[allow(clippy::too_many_lines)]
    pub fn next_token(&mut self) -> Token {
        if self.aborted.is_some() {
            return self.eof_token();
        }
        if !self.consume_comments() {
            return self.eof_token();
        }
        let start = self.pos();
        let Some(ch) = self.consume_char() else {
            return self.eof_token();
        };

        let kind = match ch {
            c if is_whitespace(c) => {
                while self.peek_char(0).is_some_and(is_whitespace) {
                    self.consume_char();
                }
                TokenKind::Whitespace
            }
            '"' | '\'' => self.consume_string_token(ch),
            '#' => {
                let c0 = self.peek_char(0);
                let c1 = self.peek_char(1);
                if c0.is_some_and(is_ident_code_point)
                    || matches!(c0, Some('\\')) && is_valid_escape('\\', c1)
                {
                    let is_id = would_start_ident_sequence(c0, c1, self.peek_char(2));
                    let value = self.consume_ident_sequence();
                    TokenKind::Hash { value, is_id }
                } else {
                    TokenKind::Delim('#')
                }
            }
            '(' => TokenKind::LeftParen,
            ')' => TokenKind::RightParen,
            '+' => {
                if would_start_number(Some('+'), self.peek_char(0), self.peek_char(1)) {
                    self.consume_numeric_token(Some('+'))
                } else {
                    TokenKind::Delim('+')
                }
            }
            ',' => TokenKind::Comma,
            '-' => {
                if would_start_number(Some('-'), self.peek_char(0), self.peek_char(1)) {
                    self.consume_numeric_token(Some('-'))
                } else if self.peek_char(0) == Some('-') && self.peek_char(1) == Some('>') {
                    self.consume_char();
                    self.consume_char();
                    TokenKind::Cdc
                } else if would_start_ident_sequence(
                    Some('-'),
                    self.peek_char(0),
                    self.peek_char(1),
                ) {
                    self.consume_ident_like_token(Some('-'))
                } else {
                    TokenKind::Delim('-')
                }
            }
            '.' => {
                if would_start_number(Some('.'), self.peek_char(0), self.peek_char(1)) {
                    self.consume_numeric_token(Some('.'))
                } else {
                    TokenKind::Delim('.')
                }
            }
            ':' => TokenKind::Colon,
            ';' => TokenKind::Semicolon,
            '<' => {
                if self.peek_char(0) == Some('!')
                    && self.peek_char(1) == Some('-')
                    && self.peek_char(2) == Some('-')
                {
                    self.consume_char();
                    self.consume_char();
                    self.consume_char();
                    TokenKind::Cdo
                } else {
                    TokenKind::Delim('<')
                }
            }
            '@' => {
                if would_start_ident_sequence(
                    self.peek_char(0),
                    self.peek_char(1),
                    self.peek_char(2),
                ) {
                    TokenKind::AtKeyword(self.consume_ident_sequence())
                } else {
                    TokenKind::Delim('@')
                }
            }
            '[' => TokenKind::LeftSquare,
            '\\' => {
                if is_valid_escape('\\', self.peek_char(0)) {
                    self.consume_ident_like_token(Some('\\'))
                } else {
                    self.emit_error(
                        "css.bad-escape",
                        "invalid escape sequence before newline or EOF",
                        start.offset,
                    );
                    TokenKind::Delim('\\')
                }
            }
            ']' => TokenKind::RightSquare,
            '{' => TokenKind::LeftCurly,
            '}' => TokenKind::RightCurly,
            c if c.is_ascii_digit() => self.consume_numeric_token(Some(c)),
            c if is_ident_start(c) => self.consume_ident_like_token(Some(c)),
            other => TokenKind::Delim(other),
        };

        self.tokens_emitted = self.tokens_emitted.saturating_add(1);
        if let Err(err) = self.limits.check_tokens(self.tokens_emitted) {
            self.emit_error("css.limit-exceeded", &err.to_string(), start.offset);
            self.aborted = Some(err);
            return self.eof_token();
        }
        Token::new(kind, Span::new(start.offset, self.offset), start)
    }

    fn eof_token(&self) -> Token {
        let p = self.pos();
        Token::new(TokenKind::Eof, Span::new(p.offset, p.offset), p)
    }

    fn pos(&self) -> SourcePos {
        SourcePos {
            offset: self.offset,
            line: self.line,
            column: self.column,
        }
    }

    fn emit_error(&mut self, code: &'static str, msg: &str, start_offset: usize) {
        self.diagnostics.record(Diagnostic {
            subsystem: Subsystem::Css,
            severity: Severity::Error,
            code,
            message: msg.to_owned(),
            span: Some(Span::new(start_offset, self.offset)),
        });
    }

    /// Reads the next preprocessed char at `self.offset + extra` without advancing.
    fn decode_at(&self, byte_offset: usize) -> Option<(char, usize)> {
        let rest = self.input.get(byte_offset..)?;
        let ch = rest.chars().next()?;
        match ch {
            '\r' => {
                if rest.as_bytes().get(1) == Some(&b'\n') {
                    Some(('\n', 2))
                } else {
                    Some(('\n', 1))
                }
            }
            '\x0C' => Some(('\n', ch.len_utf8())),
            '\0' => Some(('\u{FFFD}', ch.len_utf8())),
            other => Some((other, other.len_utf8())),
        }
    }

    fn peek_char(&self, n: usize) -> Option<char> {
        let mut off = self.offset;
        for _ in 0..n {
            let (_, len) = self.decode_at(off)?;
            off += len;
        }
        self.decode_at(off).map(|(c, _)| c)
    }

    fn consume_char(&mut self) -> Option<char> {
        let (ch, len) = self.decode_at(self.offset)?;
        self.offset += len;
        if ch == '\n' {
            self.line = self.line.saturating_add(1);
            self.column = 1;
        } else {
            self.column = self.column.saturating_add(1);
        }
        Some(ch)
    }

    fn consume_comments(&mut self) -> bool {
        while self.peek_char(0) == Some('/') && self.peek_char(1) == Some('*') {
            let start = self.offset;
            self.consume_char();
            self.consume_char();
            let mut closed = false;
            while let Some(c) = self.consume_char() {
                if c == '*' && self.peek_char(0) == Some('/') {
                    self.consume_char();
                    closed = true;
                    break;
                }
            }
            if !closed {
                self.emit_error(
                    "css.unclosed-comment",
                    "unclosed CSS comment before EOF",
                    start,
                );
                return false;
            }
        }
        true
    }

    fn consume_escaped_code_point(&mut self) -> char {
        let Some(first) = self.consume_char() else {
            self.emit_error(
                "css.eof-in-escape",
                "unexpected EOF in escape sequence",
                self.offset,
            );
            return '\u{FFFD}';
        };
        if !is_hex_digit(first) {
            return first;
        }
        let mut val: u32 = first.to_digit(16).unwrap_or(0);
        for _ in 0..5 {
            if let Some(d) = self.peek_char(0).and_then(|c| c.to_digit(16)) {
                self.consume_char();
                val = (val << 4) | d;
            } else {
                break;
            }
        }
        if self.peek_char(0).is_some_and(is_whitespace) {
            self.consume_char();
        }
        sanitize_escaped_code_point(val)
    }

    fn consume_string_token(&mut self, ending: char) -> TokenKind {
        let start = self.offset.saturating_sub(1);
        let mut out = String::new();
        while let Some(ch) = self.consume_char() {
            if ch == ending {
                return TokenKind::String(out);
            }
            match ch {
                '\n' => {
                    // Reconsume newline: emit error and return BadString without swallowing '\n'.
                    self.offset = self.offset.saturating_sub(1);
                    if self.input.as_bytes().get(self.offset.saturating_sub(1)) == Some(&b'\r')
                        && self.input.as_bytes().get(self.offset) == Some(&b'\n')
                    {
                        self.offset = self.offset.saturating_sub(1);
                    }
                    self.line = self.line.saturating_sub(1);
                    self.emit_error(
                        "css.newline-in-string",
                        "unescaped newline in CSS string",
                        start,
                    );
                    return TokenKind::BadString;
                }
                '\\' => match self.peek_char(0) {
                    None => {
                        self.emit_error(
                            "css.eof-in-string",
                            "unexpected EOF after escape in string",
                            start,
                        );
                        return TokenKind::String(out);
                    }
                    Some('\n') => {
                        self.consume_char();
                    }
                    Some(_) => {
                        out.push(self.consume_escaped_code_point());
                    }
                },
                other => out.push(other),
            }
        }
        self.emit_error("css.eof-in-string", "unclosed CSS string before EOF", start);
        TokenKind::String(out)
    }

    fn consume_ident_sequence_with_first(&mut self, first: Option<char>) -> String {
        let mut out = String::new();
        if let Some(ch) = first {
            if ch == '\\' {
                out.push(self.consume_escaped_code_point());
            } else {
                out.push(ch);
            }
        }
        loop {
            match self.peek_char(0) {
                Some(c) if is_ident_code_point(c) => {
                    self.consume_char();
                    out.push(c);
                }
                Some('\\') if is_valid_escape('\\', self.peek_char(1)) => {
                    self.consume_char();
                    out.push(self.consume_escaped_code_point());
                }
                _ => break,
            }
        }
        out
    }

    fn consume_ident_sequence(&mut self) -> String {
        self.consume_ident_sequence_with_first(None)
    }

    fn consume_ident_like_token(&mut self, first: Option<char>) -> TokenKind {
        let name = self.consume_ident_sequence_with_first(first);
        if self.peek_char(0) == Some('(') {
            self.consume_char();
            if name.eq_ignore_ascii_case("url") {
                // Skip up to leading whitespace to check whether this is a quoted string url("...").
                let mut probe = self.offset;
                while let Some((c, len)) = self.decode_at(probe) {
                    if is_whitespace(c) {
                        probe += len;
                    } else {
                        break;
                    }
                }
                let next_non_ws = self.decode_at(probe).map(|(c, _)| c);
                if matches!(next_non_ws, Some('"' | '\'')) {
                    return TokenKind::Function(name);
                }
                return self.consume_url_token();
            }
            return TokenKind::Function(name);
        }
        TokenKind::Ident(name)
    }

    fn consume_url_token(&mut self) -> TokenKind {
        let start = self.offset;
        while self.peek_char(0).is_some_and(is_whitespace) {
            self.consume_char();
        }
        let mut out = String::new();
        while let Some(ch) = self.consume_char() {
            match ch {
                ')' => return TokenKind::Url(out),
                c if is_whitespace(c) => {
                    while self.peek_char(0).is_some_and(is_whitespace) {
                        self.consume_char();
                    }
                    match self.peek_char(0) {
                        Some(')') => {
                            self.consume_char();
                            return TokenKind::Url(out);
                        }
                        None => {
                            self.emit_error("css.eof-in-url", "unclosed url() before EOF", start);
                            return TokenKind::Url(out);
                        }
                        Some(_) => {
                            self.emit_error(
                                "css.bad-url",
                                "unexpected token after whitespace inside url()",
                                start,
                            );
                            self.consume_bad_url_remnants();
                            return TokenKind::BadUrl;
                        }
                    }
                }
                '"' | '\'' | '(' => {
                    self.emit_error(
                        "css.bad-url",
                        "invalid character inside unquoted url()",
                        start,
                    );
                    self.consume_bad_url_remnants();
                    return TokenKind::BadUrl;
                }
                c if is_non_printable(c) => {
                    self.emit_error(
                        "css.bad-url",
                        "non-printable character inside unquoted url()",
                        start,
                    );
                    self.consume_bad_url_remnants();
                    return TokenKind::BadUrl;
                }
                '\\' => {
                    if is_valid_escape('\\', self.peek_char(0)) {
                        out.push(self.consume_escaped_code_point());
                    } else {
                        self.emit_error("css.bad-url", "invalid escape inside url()", start);
                        self.consume_bad_url_remnants();
                        return TokenKind::BadUrl;
                    }
                }
                other => out.push(other),
            }
        }
        self.emit_error("css.eof-in-url", "unclosed url() before EOF", start);
        TokenKind::Url(out)
    }

    fn consume_bad_url_remnants(&mut self) {
        while let Some(ch) = self.consume_char() {
            if ch == ')' {
                return;
            }
            if ch == '\\' && is_valid_escape('\\', self.peek_char(0)) {
                let _ = self.consume_escaped_code_point();
            }
        }
    }

    fn consume_numeric_token(&mut self, first: Option<char>) -> TokenKind {
        let mut repr = String::new();
        let mut is_integer = true;
        let mut has_sign = false;
        if let Some(ch) = first {
            if matches!(ch, '+' | '-') {
                has_sign = true;
            } else if ch == '.' {
                is_integer = false;
            }
            repr.push(ch);
        }
        while let Some(ch) = self.peek_char(0) {
            if ch.is_ascii_digit() {
                self.consume_char();
                repr.push(ch);
            } else {
                break;
            }
        }
        if is_integer
            && self.peek_char(0) == Some('.')
            && self.peek_char(1).is_some_and(|c| c.is_ascii_digit())
        {
            self.consume_char();
            repr.push('.');
            is_integer = false;
            while let Some(ch) = self.peek_char(0) {
                if ch.is_ascii_digit() {
                    self.consume_char();
                    repr.push(ch);
                } else {
                    break;
                }
            }
        }
        if matches!(self.peek_char(0), Some('e' | 'E')) {
            let c1 = self.peek_char(1);
            let c2 = self.peek_char(2);
            let has_exp = c1.is_some_and(|c| c.is_ascii_digit())
                || (matches!(c1, Some('+' | '-')) && c2.is_some_and(|c| c.is_ascii_digit()));
            if has_exp {
                self.consume_char();
                repr.push('e');
                is_integer = false;
                if matches!(self.peek_char(0), Some('+' | '-')) {
                    if let Some(sign) = self.consume_char() {
                        repr.push(sign);
                    }
                }
                while let Some(ch) = self.peek_char(0) {
                    if ch.is_ascii_digit() {
                        self.consume_char();
                        repr.push(ch);
                    } else {
                        break;
                    }
                }
            }
        }

        let value = repr.parse::<f64>().unwrap_or(0.0);
        let int_value = if is_integer {
            repr.parse::<i64>().ok()
        } else {
            None
        };

        if would_start_ident_sequence(self.peek_char(0), self.peek_char(1), self.peek_char(2)) {
            let unit = self.consume_ident_sequence();
            TokenKind::Dimension {
                value,
                int_value,
                unit,
            }
        } else if self.peek_char(0) == Some('%') {
            self.consume_char();
            TokenKind::Percentage { value, int_value }
        } else {
            TokenKind::Number {
                value,
                int_value,
                has_sign,
            }
        }
    }
}

fn is_ident_start(ch: char) -> bool {
    crate::tokenizer::escape::is_ident_start(ch)
}
