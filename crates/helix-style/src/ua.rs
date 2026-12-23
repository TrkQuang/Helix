//! Minimal standards-oriented HTML User-Agent stylesheet.

use helix_css::Stylesheet;

/// Default CSS rules applied at [`crate::CascadeOrigin::UserAgent`].
pub const HTML_UA_CSS: &str = r"
head, style, script, meta, link, title, template {
    display: none;
}
html, body, div, section, article, aside, header, footer, main, nav,
p, ul, ol, li, dl, dt, dd, figure, figcaption, blockquote, pre, hr,
h1, h2, h3, h4, h5, h6, form, fieldset, address {
    display: block;
}
h1 { font-size: 32px; font-weight: bold; margin: 16px 0; }
h2 { font-size: 24px; font-weight: bold; margin: 14px 0; }
h3 { font-size: 18.72px; font-weight: bold; margin: 12px 0; }
h4 { font-size: 16px; font-weight: bold; margin: 10px 0; }
h5 { font-size: 13.28px; font-weight: bold; margin: 8px 0; }
h6 { font-size: 10.72px; font-weight: bold; margin: 8px 0; }
b, strong { font-weight: bold; }
pre { white-space: pre; }
table { display: table; }
tr { display: table-row; }
td, th { display: table-cell; }
li { display: list-item; }
";

/// Parses and returns the default HTML User-Agent [`Stylesheet`].
pub fn html_ua_stylesheet() -> Stylesheet {
    Stylesheet::parse(HTML_UA_CSS)
}
