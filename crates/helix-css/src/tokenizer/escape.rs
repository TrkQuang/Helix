//! CSS Syntax Level 3 §4.2–§4.3.7 character classification and escape decoding.

/// Returns `true` if `ch` is CSS whitespace (space, tab, or newline).
pub const fn is_whitespace(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n')
}

/// Returns `true` if `ch` is a CSS newline (after stream preprocessing).
pub const fn is_newline(ch: char) -> bool {
    ch == '\n'
}

/// Returns `true` if `ch` is an ASCII hex digit.
pub const fn is_hex_digit(ch: char) -> bool {
    ch.is_ascii_hexdigit()
}

/// Returns `true` if `ch` is non-printable per CSS Syntax 3 §4.2.
pub const fn is_non_printable(ch: char) -> bool {
    matches!(ch as u32, 0x00..=0x08 | 0x0B | 0x0E..=0x1F | 0x7F)
}

/// Returns `true` if `ch` is an ident-start code point per CSS Syntax 3 §4.2.
pub fn is_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || !ch.is_ascii()
}

/// Returns `true` if `ch` is an ident code point per CSS Syntax 3 §4.2.
pub fn is_ident_code_point(ch: char) -> bool {
    is_ident_start(ch) || ch.is_ascii_digit() || ch == '-'
}

/// Returns `true` if the pair `(first, second)` starts a valid CSS escape sequence (§4.3.8).
pub const fn is_valid_escape(first: char, second: Option<char>) -> bool {
    if first != '\\' {
        return false;
    }
    !matches!(second, Some('\n'))
}

/// Checks whether up to 3 lookahead characters would start an ident sequence (§4.3.9).
pub fn would_start_ident_sequence(c1: Option<char>, c2: Option<char>, c3: Option<char>) -> bool {
    match c1 {
        Some('-') => match c2 {
            Some('-') => true,
            Some(ch) if is_ident_start(ch) => true,
            Some('\\') => is_valid_escape('\\', c3),
            _ => false,
        },
        Some('\\') => is_valid_escape('\\', c2),
        Some(ch) => is_ident_start(ch),
        None => false,
    }
}

/// Checks whether up to 3 lookahead characters would start a number (§4.3.10).
pub const fn would_start_number(c1: Option<char>, c2: Option<char>, c3: Option<char>) -> bool {
    match c1 {
        Some('+' | '-') => match c2 {
            Some(ch) if ch.is_ascii_digit() => true,
            Some('.') => matches!(c3, Some(d) if d.is_ascii_digit()),
            _ => false,
        },
        Some('.') => matches!(c2, Some(d) if d.is_ascii_digit()),
        Some(ch) => ch.is_ascii_digit(),
        None => false,
    }
}

/// Converts a raw decoded escape value to a valid Unicode scalar value per §4.3.7.
pub fn sanitize_escaped_code_point(value: u32) -> char {
    if value == 0 || (0xD800..=0xDFFF).contains(&value) || value > 0x0010_FFFF {
        '\u{FFFD}'
    } else {
        char::from_u32(value).unwrap_or('\u{FFFD}')
    }
}
