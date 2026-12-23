//! Element classification helpers for HTML tree construction.

use crate::token::{DoctypeToken, Namespace};

/// Returns `true` for HTML void elements that cannot have children.
pub fn is_void_element(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "basefont"
            | "bgsound"
            | "br"
            | "col"
            | "embed"
            | "frame"
            | "hr"
            | "img"
            | "input"
            | "keygen"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// Returns `true` for HTML elements that close implicitly when a sibling/parent closes.
pub fn is_implied_end_tag(name: &str) -> bool {
    matches!(
        name,
        "dd" | "dt" | "li" | "optgroup" | "option" | "p" | "rb" | "rp" | "rt" | "rtc"
    )
}

/// Returns `true` for elements considered "formatting" by the tree builder.
pub fn is_formatting_element(name: &str) -> bool {
    matches!(
        name,
        "a" | "b"
            | "big"
            | "code"
            | "em"
            | "font"
            | "i"
            | "nobr"
            | "s"
            | "small"
            | "strike"
            | "strong"
            | "tt"
            | "u"
    )
}

/// Returns `true` for HTML heading elements `h1`..`h6`.
pub fn is_heading(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

/// Returns `true` for elements that stop table foster-parenting fallback / form scoping.
pub fn is_table_context(name: &str) -> bool {
    matches!(name, "table" | "tbody" | "tfoot" | "thead" | "tr")
}

/// Returns `true` for elements that close `<p>` and act as blocks in `in body`.
pub fn closes_p_element(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "center"
            | "details"
            | "dialog"
            | "dir"
            | "div"
            | "dl"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "header"
            | "hgroup"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "search"
            | "section"
            | "summary"
            | "ul"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "pre"
            | "listing"
            | "form"
            | "plaintext"
            | "table"
            | "hr"
            | "xmp"
    )
}

/// Returns `true` for elements in the "special" parsing category (HTML namespace).
pub fn is_special(ns: Namespace, name: &str) -> bool {
    match ns {
        Namespace::Html => matches!(
            name,
            "address"
                | "applet"
                | "area"
                | "article"
                | "aside"
                | "base"
                | "basefont"
                | "bgsound"
                | "blockquote"
                | "body"
                | "br"
                | "button"
                | "caption"
                | "center"
                | "col"
                | "colgroup"
                | "dd"
                | "details"
                | "dir"
                | "div"
                | "dl"
                | "dt"
                | "embed"
                | "fieldset"
                | "figcaption"
                | "figure"
                | "footer"
                | "form"
                | "frame"
                | "frameset"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "head"
                | "header"
                | "hgroup"
                | "hr"
                | "html"
                | "iframe"
                | "img"
                | "input"
                | "keygen"
                | "li"
                | "link"
                | "listing"
                | "main"
                | "marquee"
                | "menu"
                | "meta"
                | "nav"
                | "noembed"
                | "noframes"
                | "noscript"
                | "object"
                | "ol"
                | "p"
                | "param"
                | "plaintext"
                | "pre"
                | "script"
                | "search"
                | "section"
                | "select"
                | "source"
                | "style"
                | "summary"
                | "table"
                | "tbody"
                | "td"
                | "template"
                | "textarea"
                | "tfoot"
                | "th"
                | "thead"
                | "title"
                | "tr"
                | "track"
                | "ul"
                | "wbr"
                | "xmp"
        ),
        Namespace::MathMl => {
            matches!(name, "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml")
        }
        Namespace::Svg => matches!(name, "foreignobject" | "desc" | "title"),
    }
}

/// Base element-scope boundary predicate (shared across scope queries).
pub fn is_base_scope_boundary(ns: Namespace, name: &str) -> bool {
    match ns {
        Namespace::Html => matches!(
            name,
            "applet"
                | "caption"
                | "html"
                | "table"
                | "td"
                | "th"
                | "marquee"
                | "object"
                | "template"
        ),
        Namespace::MathMl => {
            matches!(name, "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml")
        }
        Namespace::Svg => matches!(name, "foreignobject" | "desc" | "title"),
    }
}

/// Returns `true` if a `DOCTYPE` token requires quirks mode.
pub fn is_quirks_doctype(dt: &DoctypeToken) -> bool {
    if dt.force_quirks {
        return true;
    }
    if dt.name.as_deref() != Some("html") {
        return true;
    }
    if let Some(pub_id) = dt.public_id.as_deref() {
        let lower = pub_id.to_ascii_lowercase();
        if lower.starts_with("-//w3c//dtd html 4.0 frameset//")
            || lower.starts_with("-//w3c//dtd html 4.0 transitional//")
            || lower.starts_with("-//w3c//dtd html 3.2")
            || lower.starts_with("-//w3c//dtd html 2.0")
            || lower.starts_with("-//ietf//dtd html")
            || lower.starts_with("+//silmaril//dtd html pro v0r11 19970101//")
            || lower.starts_with("-//as//dtd html 3.0 aswedit")
            || lower.starts_with("-//advasoft ltd//dtd html 3.0")
            || lower.starts_with("-//softquad software//dtd hotmetal pro")
            || lower == "-//w3c//dtd xhtml 1.0 frameset//"
            || lower == "-//w3c//dtd xhtml 1.0 transitional//"
        {
            return true;
        }
    }
    false
}

/// Returns `true` for raw-text elements in `<head>` or `<body>`.
pub fn is_rawtext_element(name: &str) -> bool {
    matches!(name, "style" | "xmp" | "iframe" | "noembed" | "noframes")
}

/// Returns `true` for RCDATA elements.
pub fn is_rcdata_element(name: &str) -> bool {
    matches!(name, "title" | "textarea")
}

/// Returns `true` for elements that strip a single leading newline immediately after opening.
pub fn strips_leading_newline(name: &str) -> bool {
    matches!(name, "pre" | "listing" | "textarea")
}

/// Returns `true` for elements whose text content must be ignored for whitespace-only checks.
pub fn is_ascii_ws_str(s: &str) -> bool {
    s.bytes()
        .all(|b| matches!(b, b'\t' | b'\n' | b'\x0C' | b'\r' | b' '))
}
