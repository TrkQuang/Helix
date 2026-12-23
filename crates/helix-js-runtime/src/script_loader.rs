//! HTML `<script>` discovery and classification per WHATWG HTML Standard §4.12.1.1.

use helix_dom::Document;
use helix_html::Namespace;
use helix_network::{HelixUrl, MimeType};

use crate::diagnostics::{JsDiagnostic, JsDiagnosticKind};

/// Scheduling classification of a discovered `<script>` element.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ScriptExecutionMode {
    /// Inline classic script (document order).
    ClassicInline,
    /// External classic script without `defer`/`async` (document order).
    ClassicExternal,
    /// External classic script with `defer` (runs after classic scripts in document order).
    ClassicDefer,
    /// External classic script with `async` (runs when fetched).
    ClassicAsync,
    /// ECMAScript module (`type="module"`); never executed as classic script in Phase 9.
    Module,
}

/// Discovered `<script>` descriptor extracted from a parsed DOM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredScript {
    /// 0-based order of discovery in the DOM tree.
    pub order: usize,
    /// Classification mode.
    pub mode: ScriptExecutionMode,
    /// Resolved external URL when `src` is present.
    pub src_url: Option<HelixUrl>,
    /// Inline script text content when `src` is absent.
    pub inline_source: String,
    /// Label used in stack traces and diagnostics.
    pub label: String,
}

/// Discovers `<script>` elements in document order, respecting `max_scripts`.
///
/// Non-JavaScript `type` attributes (e.g. `application/json`, `text/template`) are skipped
/// cleanly per HTML Standard §4.12.1.1.
pub fn discover_scripts(
    doc: &Document,
    base_url: &HelixUrl,
    max_scripts: usize,
) -> (Vec<DiscoveredScript>, Vec<JsDiagnostic>) {
    let mut scripts = Vec::new();
    let mut diagnostics = Vec::new();
    let mut order = 0_usize;

    for node in doc.descendants_preorder(doc.root()) {
        if !matches!(doc.element_name(node), Some((Namespace::Html, "script"))) {
            continue;
        }
        let type_attr = doc.get_attribute(node, "type").map(str::trim);
        let is_module = type_attr.is_some_and(|t| t.eq_ignore_ascii_case("module"));

        if !is_module {
            if let Some(t) = type_attr {
                if !t.is_empty() && !is_classic_script_type(t) {
                    // Non-executable data block (e.g. JSON-LD, importmap, template).
                    continue;
                }
            }
        }

        if scripts.len() >= max_scripts {
            diagnostics.push(JsDiagnostic::new(
                JsDiagnosticKind::ResourceLimitExceeded,
                format!("script limit ({max_scripts}) reached; skipping remaining scripts"),
            ));
            break;
        }

        let src_attr = doc
            .get_attribute(node, "src")
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let has_async = doc.has_attribute(node, "async");
        let has_defer = doc.has_attribute(node, "defer");

        if is_module {
            let src_url = src_attr.and_then(|raw| base_url.resolve_relative(raw).ok());
            let label = src_url.as_ref().map_or_else(
                || format!("inline-module#{order}"),
                |u| u.as_str().to_owned(),
            );
            scripts.push(DiscoveredScript {
                order,
                mode: ScriptExecutionMode::Module,
                src_url,
                inline_source: if src_attr.is_some() {
                    String::new()
                } else {
                    doc.text_content(node)
                },
                label,
            });
            order += 1;
            continue;
        }

        if let Some(raw_src) = src_attr {
            match base_url.resolve_relative(raw_src) {
                Ok(url) => {
                    let mode = if has_async {
                        ScriptExecutionMode::ClassicAsync
                    } else if has_defer {
                        ScriptExecutionMode::ClassicDefer
                    } else {
                        ScriptExecutionMode::ClassicExternal
                    };
                    let label = url.as_str().to_owned();
                    scripts.push(DiscoveredScript {
                        order,
                        mode,
                        src_url: Some(url),
                        inline_source: String::new(),
                        label,
                    });
                    order += 1;
                }
                Err(err) => {
                    diagnostics.push(
                        JsDiagnostic::new(
                            JsDiagnosticKind::ParseError,
                            format!("invalid script src '{raw_src}': {err}"),
                        )
                        .with_source(raw_src),
                    );
                }
            }
        } else {
            let text = doc.text_content(node);
            if !text.trim().is_empty() {
                scripts.push(DiscoveredScript {
                    order,
                    mode: ScriptExecutionMode::ClassicInline,
                    src_url: None,
                    inline_source: text,
                    label: format!("inline-script#{order}"),
                });
                order += 1;
            }
        }
    }

    (scripts, diagnostics)
}

fn is_classic_script_type(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    MimeType::parse(&lower).is_some_and(|m| m.is_javascript())
}
