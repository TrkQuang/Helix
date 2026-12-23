//! Discovery of `<link rel="stylesheet">` URLs and `<title>` text from a parsed DOM.

use helix_dom::Document;
use helix_html::Namespace;
use helix_network::HelixUrl;

/// Extracts the text content of the first connected HTML `<title>` element.
pub fn extract_document_title(doc: &Document) -> String {
    for node in doc.descendants_preorder(doc.root()) {
        if matches!(doc.element_name(node), Some((Namespace::Html, "title"))) {
            let text = doc.text_content(node);
            let trimmed = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
    }
    String::new()
}

/// Discovers external `<link rel="stylesheet" href="...">` URLs in document order,
/// resolving each `href` relative to `base_url` and capping at `max_count`.
pub fn discover_stylesheet_links(
    doc: &Document,
    base_url: &HelixUrl,
    max_count: usize,
) -> (Vec<HelixUrl>, Vec<String>) {
    let mut urls = Vec::new();
    let mut warnings = Vec::new();

    for node in doc.descendants_preorder(doc.root()) {
        if !matches!(doc.element_name(node), Some((Namespace::Html, "link"))) {
            continue;
        }
        let Some(rel) = doc.get_attribute(node, "rel") else {
            continue;
        };
        let is_stylesheet = rel
            .split_ascii_whitespace()
            .any(|tok| tok.eq_ignore_ascii_case("stylesheet"));
        if !is_stylesheet {
            continue;
        }
        let Some(href) = doc.get_attribute(node, "href") else {
            continue;
        };
        let trimmed = href.trim();
        if trimmed.is_empty() {
            continue;
        }
        if urls.len() >= max_count {
            warnings.push(format!(
                "stylesheet limit ({max_count}) reached; skipping '{trimmed}'"
            ));
            break;
        }
        match base_url.resolve_relative(trimmed) {
            Ok(resolved) => urls.push(resolved),
            Err(err) => warnings.push(format!("invalid stylesheet href '{trimmed}': {err}")),
        }
    }
    (urls, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_title_and_resolves_stylesheets_in_order() {
        let html = r#"<html><head>
            <title>  Helix   Browser  </title>
            <link rel="ICON" href="/fav.ico">
            <link rel="alternate stylesheet" href="/alt.css">
            <link rel="stylesheet" href="../css/base.css">
        </head><body></body></html>"#;
        let doc = Document::parse_html(html).document;
        assert_eq!(extract_document_title(&doc), "Helix Browser");
        let base = HelixUrl::parse("http://localhost:8000/pages/index.html").unwrap();
        let (links, warns) = discover_stylesheet_links(&doc, &base, 8);
        assert_eq!(warns, Vec::<String>::new());
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].as_str(), "http://localhost:8000/alt.css");
        assert_eq!(links[1].as_str(), "http://localhost:8000/css/base.css");
    }
}
