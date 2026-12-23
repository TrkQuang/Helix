//! Zero-dependency parsers for upstream `html5lib-tests` `.test` (JSON) and `.dat` fixtures.

use std::collections::BTreeMap;

/// Minimal JSON value sufficient for `html5lib-tests` tokenizer fixtures.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Arr(a) => Some(a.as_slice()),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Self::Obj(o) => Some(o),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    has_unpaired_surrogate: bool,
}

/// Parses a JSON string, returning `(value, had_unpaired_utf16_surrogate)`.
pub fn parse_json(src: &str) -> Result<(Json, bool), String> {
    let mut p = JsonParser {
        bytes: src.as_bytes(),
        pos: 0,
        has_unpaired_surrogate: false,
    };
    p.skip_ws();
    let val = p.parse_value()?;
    p.skip_ws();
    Ok((val, p.has_unpaired_surrogate))
}

impl JsonParser<'_> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'"') => self.parse_string().map(Json::Str),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_object(),
            Some(b't') => self.expect_lit(b"true", Json::Bool(true)),
            Some(b'f') => self.expect_lit(b"false", Json::Bool(false)),
            Some(b'n') => self.expect_lit(b"null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            other => Err(format!(
                "unexpected json byte {other:?} at offset {}",
                self.pos
            )),
        }
    }

    fn expect_lit(&mut self, lit: &[u8], val: Json) -> Result<Json, String> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(format!("expected literal at {}", self.pos))
        }
    }

    fn parse_number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|e| e.to_string())?;
        let n = s.parse::<f64>().map_err(|e| e.to_string())?;
        Ok(Json::Num(n))
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        if self.pos + 4 > self.bytes.len() {
            return Err(String::from("truncated \\uXXXX escape"));
        }
        let s = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|e| e.to_string())?;
        self.pos += 4;
        u16::from_str_radix(s, 16).map_err(|e| e.to_string())
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.pos += 1; // opening '"'
        let mut out = String::new();
        while let Some(&b) = self.bytes.get(self.pos) {
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = *self
                        .bytes
                        .get(self.pos)
                        .ok_or_else(|| String::from("truncated escape"))?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\x08'),
                        b'f' => out.push('\x0C'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let u = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&u) {
                                if self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u") {
                                    let saved = self.pos;
                                    self.pos += 2;
                                    let lo = self.parse_hex4()?;
                                    if (0xDC00..=0xDFFF).contains(&lo) {
                                        let cp = 0x1_0000
                                            + ((u32::from(u) - 0xD800) << 10)
                                            + (u32::from(lo) - 0xDC00);
                                        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                                    } else {
                                        self.pos = saved;
                                        self.has_unpaired_surrogate = true;
                                        out.push('\u{FFFD}');
                                    }
                                } else {
                                    self.has_unpaired_surrogate = true;
                                    out.push('\u{FFFD}');
                                }
                            } else if (0xDC00..=0xDFFF).contains(&u) {
                                self.has_unpaired_surrogate = true;
                                out.push('\u{FFFD}');
                            } else {
                                out.push(char::from_u32(u32::from(u)).unwrap_or('\u{FFFD}'));
                            }
                        }
                        other => return Err(format!("unknown escape \\{}", other as char)),
                    }
                }
                _ if b < 0x80 => out.push(b as char),
                _ => {
                    // Decode UTF-8 multi-byte sequence starting at self.pos - 1.
                    let start = self.pos - 1;
                    let width = if b & 0xE0 == 0xC0 {
                        2
                    } else if b & 0xF0 == 0xE0 {
                        3
                    } else {
                        4
                    };
                    let slice = self
                        .bytes
                        .get(start..start + width)
                        .ok_or_else(|| String::from("truncated utf8"))?;
                    let ch = std::str::from_utf8(slice)
                        .map_err(|e| e.to_string())?
                        .chars()
                        .next()
                        .unwrap();
                    self.pos = start + width;
                    out.push(ch);
                }
            }
        }
        Err(String::from("unterminated json string"))
    }

    fn parse_array(&mut self) -> Result<Json, String> {
        self.pos += 1; // '['
        let mut arr = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(arr));
        }
        loop {
            arr.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Arr(arr));
                }
                other => return Err(format!("expected ',' or ']', got {other:?}")),
            }
        }
    }

    fn parse_object(&mut self) -> Result<Json, String> {
        self.pos += 1; // '{'
        let mut obj = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(obj));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("expected object key at {}", self.pos));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at {}", self.pos));
            }
            self.pos += 1;
            let val = self.parse_value()?;
            obj.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Obj(obj));
                }
                other => return Err(format!("expected ',' or '}}', got {other:?}")),
            }
        }
    }
}

/// Decodes `doubleEscaped` `\uXXXX` sequences in `html5lib-tests` tokenizer files.
/// Returns `None` if an unpaired UTF-16 surrogate is encountered.
pub fn unescape_double(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'u') && i + 6 <= bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 2..i + 6]).ok()?;
            let u = u16::from_str_radix(hex, 16).ok()?;
            i += 6;
            if (0xD800..=0xDBFF).contains(&u) {
                if bytes.get(i) == Some(&b'\\')
                    && bytes.get(i + 1) == Some(&b'u')
                    && i + 6 <= bytes.len()
                {
                    let hex2 = std::str::from_utf8(&bytes[i + 2..i + 6]).ok()?;
                    let lo = u16::from_str_radix(hex2, 16).ok()?;
                    if (0xDC00..=0xDFFF).contains(&lo) {
                        i += 6;
                        let cp = 0x1_0000
                            + ((u32::from(u) - 0xD800) << 10)
                            + (u32::from(lo) - 0xDC00);
                        out.push(char::from_u32(cp)?);
                        continue;
                    }
                }
                return None;
            }
            if (0xDC00..=0xDFFF).contains(&u) {
                return None;
            }
            out.push(char::from_u32(u32::from(u))?);
        } else {
            let ch = s[i..].chars().next()?;
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    Some(out)
}

/// A single test case extracted from a `.dat` tree-construction fixture.
#[derive(Debug)]
pub struct DatTestCase {
    pub data: String,
    pub document: String,
    pub is_fragment: bool,
    pub script_on: bool,
    #[allow(dead_code)]
    pub script_off: bool,
}

/// Parses all test cases from a WPT/html5lib `.dat` file.
pub fn parse_dat_file(src: &str) -> Vec<DatTestCase> {
    let mut cases = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0_usize;

    while i < lines.len() {
        if lines[i] != "#data" {
            i += 1;
            continue;
        }
        i += 1;
        let mut data_lines = Vec::new();
        while i < lines.len() && !is_section_header(lines[i]) {
            data_lines.push(lines[i]);
            i += 1;
        }
        let mut is_fragment = false;
        let mut script_on = false;
        let mut script_off = false;
        let mut doc_lines = Vec::new();

        while i < lines.len() && lines[i] != "#data" {
            match lines[i] {
                "#document-fragment" => {
                    is_fragment = true;
                    i += 1;
                    while i < lines.len() && !is_section_header(lines[i]) {
                        i += 1;
                    }
                }
                "#script-on" => {
                    script_on = true;
                    i += 1;
                }
                "#script-off" => {
                    script_off = true;
                    i += 1;
                }
                "#document" => {
                    i += 1;
                    while i < lines.len() && !is_section_header(lines[i]) {
                        if !lines[i].is_empty() {
                            doc_lines.push(lines[i]);
                        }
                        i += 1;
                    }
                }
                _ => {
                    i += 1;
                }
            }
        }

        cases.push(DatTestCase {
            data: data_lines.join("\n"),
            document: doc_lines.join("\n"),
            is_fragment,
            script_on,
            script_off,
        });
    }
    cases
}

fn is_section_header(line: &str) -> bool {
    matches!(
        line,
        "#data"
            | "#description"
            | "#errors"
            | "#new-errors"
            | "#document-fragment"
            | "#script-on"
            | "#script-off"
            | "#document"
    )
}
