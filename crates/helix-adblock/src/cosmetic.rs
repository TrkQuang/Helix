//! Safe, CSS-only cosmetic filter plan generation and selector sanitization.

use adblock::Engine;

/// Maximum number of CSS hiding selectors emitted in a single [`CosmeticPlan`].
pub const MAX_COSMETIC_SELECTORS: usize = 512;

/// Maximum allowed length in bytes for a single CSS hiding selector.
const MAX_SELECTOR_LEN: usize = 512;

/// Sanitized cosmetic CSS hiding plan for a page navigation.
#[derive(Clone, Debug, Default)]
pub struct CosmeticPlan {
    /// Combined CSS stylesheet text (`selector1, selector2 { display: none !important; }`).
    pub css_text: String,
    /// Number of sanitized selectors included in [`Self::css_text`].
    pub selector_count: usize,
    /// True if a `$generichide` exception rule matched the page URL.
    pub generic_hide: bool,
    /// True if the engine surfaced a scriptlet injection or unsupported procedural action
    /// that Helix intentionally skipped instead of executing arbitrary code.
    pub unsupported_scriptlet_skipped: bool,
}

/// Validates and trims a single CSS selector produced by `adblock-rust`.
///
/// Rejects empty selectors, overly long selectors, control characters, and any token
/// capable of breaking out of a `{ display: none !important; }` rule or loading external
/// resources (`{`, `}`, `<`, `>`, `;`, `url(`, `@import`, `expression(`).
pub fn sanitize_selector(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SELECTOR_LEN {
        return None;
    }

    for ch in trimmed.chars() {
        if matches!(ch, '{' | '}' | '<' | '>' | ';' | '\\' | '\0' | '\r' | '\n') {
            return None;
        }
    }

    if trimmed.contains("/*") || trimmed.contains("*/") {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("url(") || lower.contains("@import") || lower.contains("expression(") {
        return None;
    }

    Some(trimmed.to_string())
}

/// Generates a sanitized [`CosmeticPlan`] for `page_url` using `engine.url_cosmetic_resources`.
///
/// Arbitrary remote scriptlets returned in `injected_script` are never emitted or executed;
/// [`CosmeticPlan::unsupported_scriptlet_skipped`] is set to `true` whenever a scriptlet or
/// non-CSS procedural action is detected.
pub fn build_cosmetic_plan(
    engine: &Engine,
    page_url: &str,
    known_scriptlet_host: bool,
) -> CosmeticPlan {
    let resources = engine.url_cosmetic_resources(page_url);
    let has_scriptlet = !resources.injected_script.is_empty()
        || !resources.procedural_actions.is_empty()
        || known_scriptlet_host;

    let mut selectors: Vec<String> = resources
        .hide_selectors
        .into_iter()
        .filter_map(|raw| sanitize_selector(&raw))
        .collect();

    selectors.sort();
    selectors.dedup();
    selectors.truncate(MAX_COSMETIC_SELECTORS);

    let selector_count = selectors.len();
    let css_text = if selectors.is_empty() {
        String::new()
    } else {
        format!("{} {{ display: none !important; }}\n", selectors.join(", "))
    };

    CosmeticPlan {
        css_text,
        selector_count,
        generic_hide: resources.generichide,
        unsupported_scriptlet_skipped: has_scriptlet,
    }
}

/// Extracts lowercased hostnames from `##+js(` rules in raw filter text so Helix can flag
/// `unsupported_scriptlet_skipped` even when no `ResourceStorage` scriptlet body is registered.
pub fn collect_scriptlet_hosts(raw_rules: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    for line in raw_rules.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('!') {
            continue;
        }
        if let Some((domain_part, rest)) = trimmed.split_once("##+js(") {
            if !rest.is_empty() {
                for raw_host in domain_part.split(',') {
                    let trimmed_host = raw_host.trim();
                    if trimmed_host.starts_with('~') {
                        continue;
                    }
                    let host = trimmed_host.to_ascii_lowercase();
                    if !host.is_empty() {
                        hosts.push(host);
                    }
                }
            }
        }
    }
    hosts.sort();
    hosts.dedup();
    hosts
}
