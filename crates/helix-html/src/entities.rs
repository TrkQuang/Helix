//! Named and numeric HTML character reference decoding per WHATWG §13.2.5.72–80.

use crate::entities_table::{MAX_ENTITY_NAME_LEN, NAMED_ENTITIES};

/// Result of resolving a named character reference after `&`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NamedEntityMatch {
    /// First decoded Unicode scalar value.
    pub first: char,
    /// Optional second Unicode scalar value (some HTML5 entities expand to 2 code points).
    pub second: Option<char>,
    /// Number of bytes consumed after `&` (including `;` if present).
    pub consumed_bytes: usize,
    /// Whether the matched reference ended with a semicolon.
    pub ended_with_semicolon: bool,
}

/// Result of resolving a numeric character reference (`&#...;` or `&#x...;`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NumericCharRefResult {
    /// Decoded replacement character (with `U+FFFD` / Windows-1252 adjustments applied).
    pub ch: char,
    /// Optional WHATWG parse-error diagnostic code.
    pub error_code: Option<&'static str>,
}

/// Looks up the longest matching named character reference immediately following `&`.
///
/// Implements the WHATWG §13.2.5.73 attribute-value rule: when `in_attribute` is `true`
/// and the match does not end with `;`, the match is rejected if the immediately following
/// character is `=` or an ASCII alphanumeric character.
pub fn lookup_named_entity(after_amp: &str, in_attribute: bool) -> Option<NamedEntityMatch> {
    let bytes = after_amp.as_bytes();
    let max_len = bytes.len().min(MAX_ENTITY_NAME_LEN);
    if max_len == 0 {
        return None;
    }

    // Track the longest valid entry matching a prefix of `after_amp`.
    let mut best: Option<(usize, u32, u32, bool)> = None;
    let mut len = 1_usize;
    while len <= max_len {
        // Only slice on valid UTF-8 boundaries; entity keys are pure ASCII.
        if !bytes[len - 1].is_ascii() {
            break;
        }
        let candidate = &after_amp[..len];
        if let Ok(idx) = NAMED_ENTITIES.binary_search_by_key(&candidate, |e| e.0) {
            let (name, c1, c2) = NAMED_ENTITIES[idx];
            let has_semi = name.ends_with(';');
            best = Some((len, c1, c2, has_semi));
            if has_semi {
                // Once a semicolon terminates the reference, no longer match is valid.
                break;
            }
        }
        // Early stop if no entity starts with this prefix.
        let pos = NAMED_ENTITIES.partition_point(|e| e.0 < candidate);
        if pos >= NAMED_ENTITIES.len() || !NAMED_ENTITIES[pos].0.starts_with(candidate) {
            break;
        }
        len += 1;
    }

    let (consumed_bytes, c1, c2, ended_with_semicolon) = best?;
    if in_attribute && !ended_with_semicolon {
        if let Some(&next) = bytes.get(consumed_bytes) {
            if next == b'=' || next.is_ascii_alphanumeric() {
                return None;
            }
        }
    }

    let first = char::from_u32(c1)?;
    let second = if c2 != 0 { char::from_u32(c2) } else { None };
    Some(NamedEntityMatch {
        first,
        second,
        consumed_bytes,
        ended_with_semicolon,
    })
}

/// Maps Windows-1252 C1 codes (`0x80..=0x9F`) to their HTML numeric character replacements.
const fn map_c1_code(cp: u32) -> Option<char> {
    let ch = match cp {
        0x80 => '\u{20AC}',
        0x82 => '\u{201A}',
        0x83 => '\u{0192}',
        0x84 => '\u{201E}',
        0x85 => '\u{2026}',
        0x86 => '\u{2020}',
        0x87 => '\u{2021}',
        0x88 => '\u{02C6}',
        0x89 => '\u{2030}',
        0x8A => '\u{0160}',
        0x8B => '\u{2039}',
        0x8C => '\u{0152}',
        0x8E => '\u{017D}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0x98 => '\u{02DC}',
        0x99 => '\u{2122}',
        0x9A => '\u{0161}',
        0x9B => '\u{203A}',
        0x9C => '\u{0153}',
        0x9E => '\u{017E}',
        0x9F => '\u{0178}',
        _ => return None,
    };
    Some(ch)
}

fn is_noncharacter(cp: u32) -> bool {
    (0xFDD0..=0xFDEF).contains(&cp) || ((cp & 0xFFFF) == 0xFFFE) || ((cp & 0xFFFF) == 0xFFFF)
}

/// Resolves a numeric character reference code point per WHATWG §13.2.5.80.
pub fn resolve_numeric_char_ref(codepoint: u32) -> NumericCharRefResult {
    if codepoint == 0 {
        return NumericCharRefResult {
            ch: '\u{FFFD}',
            error_code: Some("html.null-character-reference"),
        };
    }
    if codepoint > 0x10_FFFF {
        return NumericCharRefResult {
            ch: '\u{FFFD}',
            error_code: Some("html.character-reference-outside-unicode-range"),
        };
    }
    if (0xD800..=0xDFFF).contains(&codepoint) {
        return NumericCharRefResult {
            ch: '\u{FFFD}',
            error_code: Some("html.surrogate-character-reference"),
        };
    }
    if let Some(mapped) = map_c1_code(codepoint) {
        return NumericCharRefResult {
            ch: mapped,
            error_code: Some("html.control-character-reference"),
        };
    }
    let ch = char::from_u32(codepoint).unwrap_or('\u{FFFD}');
    let error_code = if is_noncharacter(codepoint) {
        Some("html.noncharacter-character-reference")
    } else if codepoint == 0x0D
        || ((0x01..=0x1F).contains(&codepoint)
            && !matches!(codepoint, 0x09 | 0x0A | 0x0C))
        || (0x7F..=0x9F).contains(&codepoint)
    {
        Some("html.control-character-reference")
    } else {
        None
    };
    NumericCharRefResult { ch, error_code }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_standard_and_legacy_named_entities() {
        let amp = lookup_named_entity("amp;rest", false).unwrap();
        assert_eq!(amp.first, '&');
        assert_eq!(amp.second, None);
        assert_eq!(amp.consumed_bytes, 4);
        assert!(amp.ended_with_semicolon);

        let copy_semi = lookup_named_entity("copy;x", true).unwrap();
        assert_eq!(copy_semi.first, '\u{00A9}');
        assert_eq!(copy_semi.consumed_bytes, 5);
        assert!(copy_semi.ended_with_semicolon);

        let copy_legacy = lookup_named_entity("copy ", false).unwrap();
        assert_eq!(copy_legacy.first, '\u{00A9}');
        assert_eq!(copy_legacy.consumed_bytes, 4);
        assert!(!copy_legacy.ended_with_semicolon);

        let multi = lookup_named_entity("NotEqualTilde;", false).unwrap();
        assert_eq!(multi.first, '\u{2242}');
        assert_eq!(multi.second, Some('\u{0338}'));
    }

    #[test]
    fn attribute_rule_rejects_semicolonless_entity_before_alnum_or_eq() {
        assert!(lookup_named_entity("copy=2", true).is_none());
        assert!(lookup_named_entity("copyx", true).is_none());
        assert!(lookup_named_entity("copy2", true).is_none());
        assert!(lookup_named_entity("copy&x", true).is_some());
        assert!(lookup_named_entity("copy=2", false).is_some());
    }

    #[test]
    fn numeric_char_ref_applies_null_surrogate_overflow_and_win1252() {
        assert_eq!(resolve_numeric_char_ref(65).ch, 'A');
        assert_eq!(resolve_numeric_char_ref(65).error_code, None);
        assert_eq!(resolve_numeric_char_ref(0x1F600).ch, '😀');

        let null_res = resolve_numeric_char_ref(0);
        assert_eq!(null_res.ch, '\u{FFFD}');
        assert_eq!(null_res.error_code, Some("html.null-character-reference"));

        let sur_res = resolve_numeric_char_ref(0xD800);
        assert_eq!(sur_res.ch, '\u{FFFD}');
        assert_eq!(
            sur_res.error_code,
            Some("html.surrogate-character-reference")
        );

        let over_res = resolve_numeric_char_ref(0x11_0000);
        assert_eq!(over_res.ch, '\u{FFFD}');
        assert_eq!(
            over_res.error_code,
            Some("html.character-reference-outside-unicode-range")
        );

        assert_eq!(resolve_numeric_char_ref(0x80).ch, '€');
        assert_eq!(resolve_numeric_char_ref(0x96).ch, '–');
        assert_eq!(resolve_numeric_char_ref(0x97).ch, '—');
        assert_eq!(resolve_numeric_char_ref(0x9F).ch, 'Ÿ');
        assert_eq!(resolve_numeric_char_ref(0x81).ch, '\u{0081}');
    }
}
