//! Brave-style privacy primitives for Helix Shields (`#![forbid(unsafe_code)]`, zero regex).
//!
//! Provides:
//! - [`ShieldsLevel`] (`Standard`, `Aggressive`, `Off`)
//! - [`ABPVN_CORE_RULES`] (compact Vietnamese starter ruleset; see `THIRD-PARTY-LICENSES.md`)
//! - [`upgrade_to_https_if_eligible`] (HTTPS-Only upgrade exempting localhost & private IPs)
//! - [`strip_tracking_parameters`] (strips `fbclid`, `gclid`, `yclid`, `mc_eid`, `utm_*`, etc.)

use std::net::IpAddr;
use std::path::Path;

use url::Url;

use crate::lists::atomic_write_file;

/// Maximum size for user-authored custom filter rules (`2 MiB`).
pub const MAX_CUSTOM_RULES_BYTES: usize = 2 * 1024 * 1024;

/// Per-site or default Helix Shields filtering aggressiveness.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShieldsLevel {
    /// Shields disabled for the site.
    Off,
    /// Balanced blocking of third-party ads and trackers (default).
    #[default]
    Standard,
    /// Aggressive blocking including stricter cross-site rules & tracking protections.
    Aggressive,
}

impl ShieldsLevel {
    /// Stable persisted label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Standard => "standard",
            Self::Aggressive => "aggressive",
        }
    }

    /// Parses a persisted label (case-insensitive), defaulting to [`Self::Standard`].
    pub fn from_label(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" => Self::Off,
            "aggressive" => Self::Aggressive,
            _ => Self::Standard,
        }
    }

    /// Cycles `Off -> Standard -> Aggressive -> Off`.
    #[must_use]
    pub const fn cycle(self) -> Self {
        match self {
            Self::Off => Self::Standard,
            Self::Standard => Self::Aggressive,
            Self::Aggressive => Self::Off,
        }
    }
}

/// Compact starter Vietnamese filter list modeled after ABPVN syntax.
/// See `THIRD-PARTY-LICENSES.md` for attribution notes.
pub const ABPVN_CORE_RULES: &str = "\
! Title: Helix ABPVN Core (Vietnamese)
! Version: 2026.12.28-core
! Homepage: https://abpvn.com/
! License: MIT / CC BY-SA 3.0 (compact starter rules; see THIRD-PARTY-LICENSES.md)
||admicro.vn^
||adi.admicro.vn^
||adnxs.vn^
||ants.vn^
||eclick.vn^
||novanet.vn^
||ambientdigitalgroup.com^
||polyad.net^
||yomedia.vn^
||adpia.vn^
||accesstrade.vn^$third-party
||pop.vn^$third-party
||sspapi.zenyou.market^
||la2.vnecdn.net^
||adp.vnecdn.net^
||imasdk.googleapis.com^
||amcdn.vn^
||contineljs.com^
||deqik.com^
||newsroom.bi^$third-party
||prod.uidapi.com^
||sdk.mrf.io^
||onthe.io^
##div[id^=\"admicro_\"]
##div[id^=\"ads_zone_\"]
##div.box-quang-cao
##div.ad-container-vn
##iframe[src*=\"admicro.vn\"]
";

/// Tracking query parameters stripped cleanly without regex.
const TRACKING_PARAMS_EXACT: &[&str] = &[
    "fbclid",
    "gclid",
    "gclsrc",
    "dclid",
    "yclid",
    "mc_eid",
    "mc_cid",
    "msclkid",
    "igshid",
    "twclid",
    "ttclid",
    "s_cid",
    "vero_id",
    "oly_anon_id",
    "oly_enc_id",
    "rb_clickid",
    "_hsenc",
    "_hsmi",
];

fn is_tracking_param_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("utm_") || TRACKING_PARAMS_EXACT.contains(&lower.as_str())
}

fn is_private_or_local_host(host: &str) -> bool {
    let clean = host
        .trim_matches(|c| c == '[' || c == ']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty()
        || clean == "localhost"
        || clean.ends_with(".localhost")
        || clean.strip_suffix(".local").is_some()
        || clean.ends_with(".internal")
    {
        return true;
    }
    if let Ok(ip) = clean.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
            }
            IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified() || v6.is_unique_local(),
        };
    }
    false
}

/// Returns `Some(https_url)` when HTTPS-Only mode should upgrade an `http://` URL.
///
/// Exempts `localhost`, loopback/RFC1918/link-local IPs, `.local`, `file://`, `about:`, `helix://`.
pub fn upgrade_to_https_if_eligible(raw_url: &str) -> Option<String> {
    let mut parsed = Url::parse(raw_url.trim()).ok()?;
    if parsed.scheme() != "http" {
        return None;
    }
    let host = parsed.host_str()?;
    if is_private_or_local_host(host) {
        return None;
    }
    if parsed.set_scheme("https").is_err() {
        return None;
    }
    if parsed.port() == Some(80) {
        let _ = parsed.set_port(None);
    }
    Some(parsed.to_string())
}

/// Strips known tracking query parameters (`fbclid`, `gclid`, `yclid`, `mc_eid`, `utm_*`, etc.).
///
/// Returns `Some(cleaned_url)` only if at least one parameter was removed.
pub fn strip_tracking_parameters(raw_url: &str) -> Option<String> {
    let mut parsed = Url::parse(raw_url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let query = parsed.query()?;
    if query.is_empty() {
        return None;
    }
    let mut kept = Vec::new();
    let mut removed = false;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let key = pair.split_once('=').map_or(pair, |(k, _)| k);
        if is_tracking_param_name(key) {
            removed = true;
        } else {
            kept.push(pair);
        }
    }
    if !removed {
        return None;
    }
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        let joined = kept.join("&");
        parsed.set_query(Some(&joined));
    }
    Some(parsed.to_string())
}

/// Loads user-authored custom filter rules from disk (bounded to [`MAX_CUSTOM_RULES_BYTES`]).
///
/// Uses a bounded `Read::take` rather than relying solely on `metadata().len()` to avoid
/// TOCTOU growth between stat and read.
pub fn load_custom_rules_file(path: &Path) -> String {
    use std::io::Read as _;

    let Ok(file) = std::fs::File::open(path) else {
        return String::new();
    };
    let max_u64 = u64::try_from(MAX_CUSTOM_RULES_BYTES).unwrap_or(u64::MAX);
    let mut buf = Vec::new();
    if file.take(max_u64.saturating_add(1)).read_to_end(&mut buf).is_err() {
        return String::new();
    }
    if buf.len() > MAX_CUSTOM_RULES_BYTES {
        return String::new();
    }
    String::from_utf8(buf).unwrap_or_default()
}

/// Saves user-authored custom filter rules atomically unless `private_mode` is `true`.
///
/// # Errors
/// Returns an error if the rules exceed [`MAX_CUSTOM_RULES_BYTES`] or disk write fails.
pub fn save_custom_rules_file(
    path: &Path,
    rules: &str,
    private_mode: bool,
) -> Result<bool, String> {
    if private_mode {
        return Ok(false);
    }
    if rules.len() > MAX_CUSTOM_RULES_BYTES {
        return Err(format!(
            "Custom filter rules exceed {MAX_CUSTOM_RULES_BYTES} bytes"
        ));
    }
    if rules.as_bytes().contains(&0) {
        return Err(String::from(
            "Custom filter rules must not contain NUL bytes",
        ));
    }
    atomic_write_file(path, rules.as_bytes())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use adblock::lists::{FilterSet, ParseOptions};
    use adblock::request::Request;
    use adblock::Engine;

    use super::ABPVN_CORE_RULES;

    fn build_abpvn_engine() -> Engine {
        let mut fs = FilterSet::new(true);
        fs.add_filter_list(ABPVN_CORE_RULES.to_owned(), ParseOptions::default());
        Engine::new_with_filter_set(fs)
    }

    #[test]
    fn abpvn_core_blocks_verified_vn_trackers_without_cdn_false_positives() {
        let engine = build_abpvn_engine();

        let should_block = [
            (
                "https://la2.vnecdn.net/adp_banner.js",
                "https://vnexpress.net/",
                "script",
            ),
            (
                "https://adp.vnecdn.net/fopt.js",
                "https://vnexpress.net/",
                "script",
            ),
            (
                "https://imasdk.googleapis.com/js/sdkloader/ima3.js",
                "https://vnexpress.net/",
                "script",
            ),
            (
                "https://static.amcdn.vn/core/analytics.js",
                "https://thanhnien.vn/",
                "script",
            ),
            (
                "https://contineljs.com/lgnews.js",
                "https://thanhnien.vn/",
                "script",
            ),
            (
                "https://deqik.com/tag.js",
                "https://thanhnien.vn/",
                "script",
            ),
            (
                "https://events.newsroom.bi/ingest.v1.php",
                "https://thanhnien.vn/",
                "xmlhttprequest",
            ),
            (
                "https://prod.uidapi.com/v2/token/generate",
                "https://thanhnien.vn/",
                "xmlhttprequest",
            ),
            (
                "https://sdk.mrf.io/statics/marfeel-sdk.js",
                "https://thanhnien.vn/",
                "script",
            ),
            (
                "https://cdn.onthe.io/io.js",
                "https://thanhnien.vn/",
                "script",
            ),
        ];

        for (url, source, rtype) in should_block {
            let req = Request::new(url, source, rtype, "get").expect("valid request");
            let res = engine.check_network_request(&req);
            assert!(
                res.should_block(),
                "expected ABPVN_CORE_RULES to block {url} (from {source}, {rtype})"
            );
        }

        let must_allow = [
            (
                "https://s1.vnecdn.net/app.js",
                "https://vnexpress.net/",
                "script",
            ),
            (
                "https://thanhnien.mediacdn.vn/main.css",
                "https://thanhnien.vn/",
                "stylesheet",
            ),
            (
                "https://js.aiservice.vn/script.js",
                "https://thanhnien.vn/",
                "script",
            ),
            (
                "https://events.newsroom.bi/app.js",
                "https://newsroom.bi/",
                "script",
            ),
        ];

        for (url, source, rtype) in must_allow {
            let req = Request::new(url, source, rtype, "get").expect("valid request");
            let res = engine.check_network_request(&req);
            assert!(
                !res.should_block(),
                "expected ABPVN_CORE_RULES to allow {url} (from {source}, {rtype})"
            );
        }
    }
}
