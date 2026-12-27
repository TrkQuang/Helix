//! Zero-regex Netscape Bookmark HTML importer/exporter (`#![forbid(unsafe_code)]`).
//!
//! Compatible with bookmarks exported from Brave, Chrome, Edge, and Firefox (`<!DOCTYPE NETSCAPE-Bookmark-file-1>`).
//! Rejects dangerous URL schemes (allows only `http://`, `https://`, and `ftp://`) and bounds total entries.

use crate::user_data::{BookmarkEntry, BookmarksStore, MAX_BOOKMARKS};

/// Maximum HTML input bytes accepted during import (8 MiB).
pub const MAX_BOOKMARKS_HTML_BYTES: usize = 8 * 1024 * 1024;

/// Summary returned after importing a Netscape bookmarks HTML document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookmarkImportReport {
    /// Count of newly inserted bookmarks.
    pub imported: usize,
    /// Count of duplicate URLs skipped.
    pub duplicates_skipped: usize,
    /// Count of unsafe or malformed URLs rejected.
    pub rejected: usize,
}

/// Escapes HTML text/attribute special characters.
fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Decodes common HTML entities in a single bounded pass.
fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(rel_end) = bytes[i..].iter().take(12).position(|&b| b == b';') {
                let ent = &input[i + 1..i + rel_end];
                let decoded = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" | "#39" => Some('\''),
                    "nbsp" => Some(' '),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
                    }
                    _ if ent.starts_with('#') => {
                        ent[1..].parse::<u32>().ok().and_then(char::from_u32)
                    }
                    _ => None,
                };
                if let Some(ch) = decoded {
                    out.push(ch);
                    i += rel_end + 1;
                    continue;
                }
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Extracts an attribute value (case-insensitive name) from an HTML start tag slice.
fn extract_attr(tag_attrs: &str, attr_name: &str) -> Option<String> {
    let lower = tag_attrs.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let mut search_from = 0;
    while let Some(pos) = lower[search_from..].find(&needle) {
        let abs = search_from + pos;
        let prev_ok = abs == 0
            || lower.as_bytes()[abs - 1].is_ascii_whitespace()
            || lower.as_bytes()[abs - 1] == b'"'
            || lower.as_bytes()[abs - 1] == b'\'';
        if prev_ok {
            let val_start = abs + needle.len();
            let rest = &tag_attrs[val_start..];
            if let Some(after_q) = rest.strip_prefix('"') {
                let end = after_q.find('"')?;
                return Some(decode_html_entities(&after_q[..end]));
            }
            if let Some(after_q) = rest.strip_prefix('\'') {
                let end = after_q.find('\'')?;
                return Some(decode_html_entities(&after_q[..end]));
            }
            let end = rest
                .find(|c: char| c.is_ascii_whitespace() || c == '>')
                .unwrap_or(rest.len());
            return Some(decode_html_entities(&rest[..end]));
        }
        search_from = abs + needle.len();
    }
    None
}

/// Checks whether an imported bookmark URL uses an allowed web scheme.
fn is_allowed_bookmark_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("ftp://"))
        && url::Url::parse(trimmed).is_ok()
}

/// Exports `store` as a standard Netscape Bookmark HTML file string (importable by Brave/Chrome/Firefox).
pub fn export_bookmarks_html(store: &BookmarksStore) -> String {
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
         <!-- This is an automatically generated file by Helix Browser. -->\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
         <TITLE>Bookmarks</TITLE>\n\
         <H1>Bookmarks</H1>\n\
         <DL><p>\n",
    );
    let folders = store.folders();
    for folder in &folders {
        let items: Vec<&BookmarkEntry> = store
            .list()
            .iter()
            .filter(|b| b.folder == *folder)
            .collect();
        if items.is_empty() {
            continue;
        }
        if !folder.is_empty() {
            out.push_str("    <DT><H3>");
            out.push_str(&escape_html(folder));
            out.push_str("</H3>\n    <DL><p>\n");
        }
        let indent = if folder.is_empty() {
            "    "
        } else {
            "        "
        };
        for b in items {
            let add_sec = b.added_epoch_ms / 1000;
            out.push_str(indent);
            out.push_str("<DT><A HREF=\"");
            out.push_str(&escape_html(&b.url));
            out.push_str("\" ADD_DATE=\"");
            out.push_str(&add_sec.to_string());
            out.push_str("\">");
            out.push_str(&escape_html(&b.title));
            out.push_str("</A>\n");
        }
        if !folder.is_empty() {
            out.push_str("    </DL><p>\n");
        }
    }
    out.push_str("</DL><p>\n");
    out
}

/// Imports Netscape Bookmark HTML into `store` using a bounded zero-regex state machine.
pub fn import_bookmarks_html(store: &mut BookmarksStore, html: &str) -> BookmarkImportReport {
    let mut report = BookmarkImportReport::default();
    if html.len() > MAX_BOOKMARKS_HTML_BYTES {
        report.rejected += 1;
        return report;
    }
    let mut folder_stack: Vec<String> = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut pos = 0_usize;

    while pos < lower.len() {
        let Some(rel_lt) = lower[pos..].find('<') else {
            break;
        };
        let lt = pos + rel_lt;
        let Some(rel_gt) = lower[lt..].find('>') else {
            break;
        };
        let gt = lt + rel_gt;
        let tag_raw = &html[lt + 1..gt];
        let tag_lower = &lower[lt + 1..gt];
        let trimmed_lower = tag_lower.trim_start();
        pos = gt + 1;

        if trimmed_lower.starts_with("/dl") {
            let _ = folder_stack.pop();
            continue;
        }
        if trimmed_lower.starts_with("h3") {
            if let Some(rel_end) = lower[pos..].find("</h3") {
                let raw_name = &html[pos..pos + rel_end];
                let name = decode_html_entities(raw_name.trim());
                let safe_name: String = name.chars().take(64).collect();
                if folder_stack.len() < 8 {
                    folder_stack.push(safe_name);
                }
                pos += rel_end + 4;
            }
            continue;
        }
        if trimmed_lower.starts_with('a')
            && trimmed_lower
                .as_bytes()
                .get(1)
                .is_some_and(u8::is_ascii_whitespace)
        {
            let href = extract_attr(tag_raw, "href");
            let add_ms = extract_attr(tag_raw, "add_date")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map_or(0, |s| s.saturating_mul(1000));
            let title = if let Some(rel_end) = lower[pos..].find("</a") {
                let t = decode_html_entities(html[pos..pos + rel_end].trim());
                pos += rel_end + 3;
                t
            } else {
                String::new()
            };
            let Some(url) = href else {
                report.rejected += 1;
                continue;
            };
            if !is_allowed_bookmark_url(&url) {
                report.rejected += 1;
                continue;
            }
            if store.is_bookmarked(&url) {
                report.duplicates_skipped += 1;
                continue;
            }
            if store.len() >= MAX_BOOKMARKS {
                report.rejected += 1;
                break;
            }
            let folder = folder_stack.last().map_or("", String::as_str).to_owned();
            if store.add_with_meta(&url, &title, &folder, add_ms) {
                report.imported += 1;
            } else {
                report.duplicates_skipped += 1;
            }
        }
    }
    report
}
