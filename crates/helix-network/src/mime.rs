//! Minimal MIME type parsing and safe extension mapping for local `file://` loads.

use std::path::Path;

/// Parsed media type (`type/subtype`) and optional `charset` parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MimeType {
    /// Lowercased `type/subtype` essence without parameters.
    pub essence: String,
    /// Optional lowercased `charset` parameter value.
    pub charset: Option<String>,
}

impl MimeType {
    /// Parses a `Content-Type` header value conservatively.
    pub fn parse(raw: &str) -> Option<Self> {
        let mut parts = raw.split(';');
        let essence = parts.next()?.trim().to_ascii_lowercase();
        let (ty, sub) = essence.split_once('/')?;
        if ty.is_empty() || sub.is_empty() || sub.contains('/') {
            return None;
        }
        let mut charset = None;
        for param in parts {
            let trimmed = param.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim().eq_ignore_ascii_case("charset") {
                    let val = v.trim().trim_matches('"').to_ascii_lowercase();
                    if !val.is_empty() {
                        charset = Some(val);
                    }
                }
            }
        }
        Some(Self { essence, charset })
    }

    /// Infers a conservative MIME type from a local file extension.
    pub fn from_extension(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        let essence = match ext.as_deref() {
            Some("html" | "htm" | "xhtml") => "text/html",
            Some("css") => "text/css",
            Some("js" | "mjs" | "cjs") => "text/javascript",
            Some("txt" | "md" | "log") => "text/plain",
            Some("json") => "application/json",
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("svg") => "image/svg+xml",
            _ => "application/octet-stream",
        };
        Self {
            essence: String::from(essence),
            charset: Some(String::from("utf-8")),
        }
    }

    /// Returns `true` for HTML / XHTML documents.
    pub fn is_html(&self) -> bool {
        matches!(self.essence.as_str(), "text/html" | "application/xhtml+xml")
    }

    /// Returns `true` for CSS stylesheets.
    pub fn is_css(&self) -> bool {
        self.essence == "text/css"
    }

    /// Returns `true` for JavaScript MIME types per WHATWG MIME Sniffing §4.3.
    pub fn is_javascript(&self) -> bool {
        matches!(
            self.essence.as_str(),
            "text/javascript"
                | "application/javascript"
                | "application/x-javascript"
                | "text/ecmascript"
                | "application/ecmascript"
                | "text/jscript"
                | "text/javascript1.0"
                | "text/javascript1.1"
                | "text/javascript1.2"
                | "text/javascript1.3"
                | "text/javascript1.4"
                | "text/javascript1.5"
                | "text/x-ecmascript"
                | "text/x-javascript"
        )
    }

    /// Returns `true` for plain text responses.
    pub fn is_plain_text(&self) -> bool {
        self.essence == "text/plain"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_type_and_charset() {
        let m = MimeType::parse("Text/HTML; charset=\"UTF-8\"").unwrap();
        assert_eq!(m.essence, "text/html");
        assert_eq!(m.charset.as_deref(), Some("utf-8"));
        assert!(m.is_html());
        assert!(!m.is_css());

        let css = MimeType::parse("text/css; charset=iso-8859-1").unwrap();
        assert!(css.is_css());
        assert_eq!(css.charset.as_deref(), Some("iso-8859-1"));

        assert!(MimeType::parse("invalid").is_none());
        assert!(MimeType::parse("a/b/c").is_none());
    }

    #[test]
    fn infers_mime_from_extension() {
        assert!(MimeType::from_extension(Path::new("index.HTML")).is_html());
        assert!(MimeType::from_extension(Path::new("style.css")).is_css());
        assert!(MimeType::from_extension(Path::new("app.js")).is_javascript());
        assert!(MimeType::from_extension(Path::new("mod.mjs")).is_javascript());
        assert!(MimeType::parse("application/javascript; charset=utf-8")
            .unwrap()
            .is_javascript());
        assert!(MimeType::from_extension(Path::new("readme.txt")).is_plain_text());
        assert_eq!(
            MimeType::from_extension(Path::new("blob.bin")).essence,
            "application/octet-stream"
        );
    }
}
