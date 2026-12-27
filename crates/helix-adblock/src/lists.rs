//! Filter list metadata, bundled default rulesets, safe local loading, and update validation.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adblock::lists::{parse_filter, FilterFormat, ParseOptions, ParsedLine, RuleTypes};
use url::Url;

/// Maximum permitted size in bytes for any local or remote filter list (32 MiB).
pub const MAX_LIST_BYTES: usize = 32 * 1024 * 1024;

/// Maximum permitted wall-clock timeout for a background HTTPS list fetch.
pub const UPDATE_TIMEOUT: Duration = Duration::from_secs(15);

/// Optional caller-supplied HTTPS fetcher callback: `(url, timeout, max_bytes) -> Result<body, err>`.
///
/// Keeping transport pluggable allows `helix-adblock` to avoid pulling conflicting TLS/HTTP
/// stacks (e.g., `ring` vs `aws-lc-rs`) into `helix-servo-shell`. When no fetcher is attached,
/// [`crate::HelixShieldsService::trigger_background_update`] honestly reports that live HTTPS
/// fetching is not configured rather than fabricating a successful download.
pub type ListFetcher = Arc<dyn Fn(&str, Duration, usize) -> Result<String, String> + Send + Sync>;

/// Metadata describing a single bundled, cached, or local filter list.
#[derive(Clone, Debug)]
pub struct FilterListMeta {
    /// Stable identifier for the list (e.g., `"easylist-core"`).
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Canonical HTTPS source URL for updates (empty for local-only files).
    pub source_url: String,
    /// Whether this list is currently included in compiled engines.
    pub enabled: bool,
    /// Count of successfully parsed valid filter rules in this list.
    pub rule_count: usize,
    /// Unix epoch timestamp (milliseconds) of the last successful update or load.
    pub last_updated_ms: u64,
    /// Version or revision tag associated with this list payload.
    pub version: String,
    /// Human-readable status string (never fakes a remote download).
    pub status: String,
}

/// Logical bucket determining which engine and parser format a list compiles into.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ListKind {
    /// Standard ABP/uBO ad-blocking and cosmetic rules (compiled into the ad engine).
    AdStandard,
    /// Standard ABP/uBO privacy/tracking rules (compiled into the tracking engine).
    TrackingStandard,
    /// Hosts-format (`0.0.0.0 host` / `127.0.0.1 host`) ad domains (compiled into the ad engine).
    Hosts,
}

impl ListKind {
    /// Returns the `adblock-rust` [`ParseOptions`] appropriate for this list kind.
    pub fn parse_options(self) -> ParseOptions {
        let format = match self {
            Self::Hosts => FilterFormat::Hosts,
            Self::AdStandard | Self::TrackingStandard => FilterFormat::Standard,
        };
        ParseOptions {
            format,
            rule_types: RuleTypes::All,
            ..ParseOptions::default()
        }
    }
}

/// Internal record pairing public metadata with validated raw rules.
#[derive(Clone, Debug)]
pub struct LoadedList {
    /// Public metadata snapshot.
    pub meta: FilterListMeta,
    /// Target engine and parser format.
    pub kind: ListKind,
    /// Validated UTF-8 rules text.
    pub raw_rules: String,
}

/// Compact default ad-blocking and cosmetic ruleset modeled after `EasyList` syntax.
/// Preserves essential `YouTube`, Google account, and Google Fonts endpoints.
pub const EASYLIST_CORE_RULES: &str = "\
! Title: Helix EasyList Core
! Version: 2026.12.26-core
! Homepage: https://easylist.to/
! License: CC BY-SA 3.0 / GPLv3+ (synthetic compact starter rules; see THIRD-PARTY-LICENSES.md)
! --- Essential allow exceptions (YouTube playback, auth, fonts) ---
@@||googlevideo.com^
@@||youtubei.googleapis.com^
@@||www.youtube.com/youtubei/
@@||s.ytimg.com^
@@||i.ytimg.com^
@@||accounts.google.com^
@@||fonts.googleapis.com^
@@||fonts.gstatic.com^
@@||www.gstatic.com^
! --- Core ad-serving domains ---
||doubleclick.net^
||googlesyndication.com^
||googleadservices.com^
||adservice.google.com^
||pagead2.googlesyndication.com^
||tpc.googlesyndication.com^
||ads.pubmatic.com^
||adnxs.com^
||rubiconproject.com^
||casalemedia.com^
||openx.net^
||criteo.com^$third-party
||criteo.net^$third-party
||taboola.com^$third-party
||outbrain.com^$third-party
||moatads.com^
||amazon-adsystem.com^$third-party
||advertising.com^
||adroll.com^$third-party
||adsrvr.org^
||yieldmo.com^
||media.net^$third-party
||zedo.com^
||popads.net^
||propellerads.com^
||revcontent.com^$third-party
||mgid.com^$third-party
||serving-sys.com^
||adform.net^
||ads.yahoo.com^
||ads.linkedin.com^
||ads-twitter.com^
||static.ads-twitter.com^
! --- Common ad resource patterns ---
/ads/banner.$image
/pagead/js/adsbygoogle.js$script
/adserver/$subdocument
||cdn.ads-example.net^$script
! --- Representative cosmetic element hiding rules ---
##ins.adsbygoogle
##div[id^=\"google_ads_\"]
##div[id^=\"div-gpt-ad\"]
##iframe[src*=\"doubleclick.net\"]
##iframe[src*=\"googlesyndication.com\"]
##aside[aria-label*=\"advertisement\" i]
##div[data-ad-slot]
youtube.com##ytd-ad-slot-renderer
youtube.com##ytd-in-feed-ad-layout-renderer
youtube.com##ytd-banner-promo-renderer
youtube.com###player-ads
youtube.com###masthead-ad
";

/// Compact default tracking-protection ruleset modeled after `EasyPrivacy` syntax.
/// Kept distinct from ad-only domains so tracking protection toggles independently.
pub const EASYPRIVACY_CORE_RULES: &str = "\
! Title: Helix EasyPrivacy Core
! Version: 2026.12.26-core
! Homepage: https://easylist.to/
! License: CC BY-SA 3.0 / GPLv3+ (synthetic compact starter rules; see THIRD-PARTY-LICENSES.md)
! --- Essential allow exceptions (YouTube playback, auth, fonts) ---
@@||googlevideo.com^
@@||youtubei.googleapis.com^
@@||www.youtube.com/youtubei/
@@||s.ytimg.com^
@@||i.ytimg.com^
@@||accounts.google.com^
@@||fonts.googleapis.com^
@@||fonts.gstatic.com^
! --- Analytics & telemetry domains ---
||google-analytics.com^
||ssl.google-analytics.com^
||googletagmanager.com^$third-party
||scorecardresearch.com^
||quantserve.com^
||hotjar.com^$third-party
||mixpanel.com^$third-party
||segment.io^$third-party
||segment.com^$third-party
||amplitude.com^$third-party
||fullstory.com^$third-party
||mouseflow.com^$third-party
||crazyegg.com^$third-party
||newrelic.com^$third-party
||nr-data.net^
||chartbeat.com^$third-party
||chartbeat.net^
||branch.io^$third-party
||appsflyer.com^$third-party
||adjust.com^$third-party
||connect.facebook.net^$third-party
||analytics.tiktok.com^
||bat.bing.com^
||pixel.wp.com^$image
||pixel.rubiconproject.com^$image
||beacon.krxd.net^
||tags.tiqcdn.com^$third-party
||log.pinterest.com^
||tr.snapchat.com^
||events.telemetry.invalid^$ping
! --- Tracking query/path patterns ---
/collect?v=1&$xmlhttprequest
/pixel.gif?$image,third-party
/beacon/track$ping
";

/// Compact default hosts-format ad domain list (parsed with `FilterFormat::Hosts`).
/// Contains only ad/malvertising hosts so `tracking_protection_enabled` stays independent.
pub const HOSTS_CORE_RULES: &str = "\
# Helix Hosts Core (hosts-format ad domains)
# License: MIT (synthetic sample hosts list; see THIRD-PARTY-LICENSES.md)
0.0.0.0 ad.doubleclick.net
0.0.0.0 stats.g.doubleclick.net
0.0.0.0 ads.exoclick.com
0.0.0.0 syndicate.realsrv.com
0.0.0.0 banner.adserver.invalid
0.0.0.0 adtrack.popunder.invalid
127.0.0.1 adframe.example.invalid
127.0.0.1 adpixel.example.invalid
127.0.0.1 clickserve.dartsearch.net
0.0.0.0 adserver.adtechus.com
0.0.0.0 ads.mopub.com
0.0.0.0 admob.com
0.0.0.0 a.pub.network
";

/// Returns the current Unix epoch timestamp in milliseconds (0 if clock precedes epoch).
pub fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Validates raw UTF-8 filter list bytes against size, NUL/binary, and UTF-8 rules.
///
/// # Errors
///
/// Returns an error if `bytes` is empty, exceeds [`MAX_LIST_BYTES`], contains NUL bytes,
/// or is not valid UTF-8.
pub fn validate_list_bytes(bytes: &[u8]) -> Result<&str, String> {
    if bytes.is_empty() {
        return Err("Filter list payload is empty".to_string());
    }
    if bytes.len() > MAX_LIST_BYTES {
        return Err(format!(
            "Filter list exceeds maximum size of {MAX_LIST_BYTES} bytes"
        ));
    }
    if bytes.contains(&0) {
        return Err("Filter list contains NUL bytes (binary input rejected)".to_string());
    }
    std::str::from_utf8(bytes).map_err(|err| format!("Filter list is not valid UTF-8: {err}"))
}

/// Validates a filter list string and returns the count of successfully parsed rules.
pub fn count_valid_rules(raw_rules: &str, kind: ListKind) -> usize {
    let opts = kind.parse_options();
    raw_rules
        .lines()
        .filter(|line| {
            matches!(
                parse_filter(line, false, opts),
                Ok(ParsedLine::Network(_) | ParsedLine::Cosmetic(_))
            )
        })
        .count()
}

/// Validates that a remote filter list update URL uses strict `https://`.
///
/// # Errors
///
/// Returns an error if `raw_url` cannot be parsed, does not use the `https` scheme, or
/// is missing a host.
pub fn validate_https_update_url(raw_url: &str) -> Result<String, String> {
    let parsed = Url::parse(raw_url.trim())
        .map_err(|err| format!("Invalid filter list URL '{raw_url}': {err}"))?;
    if parsed.scheme() != "https" {
        return Err(format!(
            "Refusing non-HTTPS filter list URL scheme '{}'",
            parsed.scheme()
        ));
    }
    if parsed.host_str().is_none() {
        return Err("Filter list URL is missing a host".to_string());
    }
    Ok(parsed.to_string())
}

/// Safely loads a local filter list file, enforcing the 32 MiB cap, UTF-8 check, and NUL rejection.
///
/// # Errors
///
/// Returns an error if the file cannot be read, exceeds [`MAX_LIST_BYTES`], fails byte validation,
/// or contains zero valid filter rules.
pub fn load_local_list_file(path: &Path) -> Result<LoadedList, String> {
    use std::io::Read;

    let file = fs::File::open(path)
        .map_err(|err| format!("Failed to open filter list '{}': {err}", path.display()))?;
    let mut bytes = Vec::new();
    let max_read = (MAX_LIST_BYTES as u64).saturating_add(1);
    file.take(max_read)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("Failed to read filter list '{}': {err}", path.display()))?;
    if bytes.len() > MAX_LIST_BYTES {
        return Err(format!(
            "Filter list '{}' exceeds maximum size of {MAX_LIST_BYTES} bytes",
            path.display()
        ));
    }
    let text = validate_list_bytes(&bytes)?;
    let kind = detect_local_list_kind(path, text);
    let rule_count = count_valid_rules(text, kind);
    if rule_count == 0 {
        return Err(format!(
            "Filter list '{}' contained no valid filter rules",
            path.display()
        ));
    }

    let file_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("local-list");
    let id = sanitize_list_id(file_stem);

    Ok(LoadedList {
        meta: FilterListMeta {
            id: id.clone(),
            name: format!("Local: {file_stem}"),
            source_url: String::new(),
            enabled: true,
            rule_count,
            last_updated_ms: current_epoch_ms(),
            version: "local".to_string(),
            status: format!("Loaded local file ({rule_count} rules)"),
        },
        kind,
        raw_rules: text.to_string(),
    })
}

/// Writes `content` to `target` atomically via a sibling `.tmp` file and rename.
///
/// # Errors
///
/// Returns an error if parent directories cannot be created, `target` lacks a valid filename,
/// or creating, writing, syncing, or renaming the temporary file fails.
pub fn atomic_write_file(target: &Path, content: &[u8]) -> Result<(), String> {
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create directory '{}': {err}", parent.display()))?;
    }

    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    let tmp_name = match target.file_name().and_then(|n| n.to_str()) {
        Some(name) => format!("{name}.{pid}.{seq}.tmp"),
        None => return Err("Invalid target filename for atomic write".to_string()),
    };
    let tmp_path = target.with_file_name(tmp_name);

    {
        let mut file = fs::File::create(&tmp_path).map_err(|err| {
            format!(
                "Failed to create temporary file '{}': {err}",
                tmp_path.display()
            )
        })?;
        if let Err(err) = file.write_all(content).and_then(|()| file.sync_all()) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Failed to write temporary file '{}': {err}",
                tmp_path.display()
            ));
        }
    }

    fs::rename(&tmp_path, target).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        format!("Failed to atomically replace '{}': {err}", target.display())
    })
}

/// Returns the cached disk path for a persisted filter list update.
pub fn cached_list_path(storage_dir: &Path, list_id: &str) -> PathBuf {
    storage_dir
        .join("lists")
        .join(format!("{}.txt", sanitize_list_id(list_id)))
}

/// Loads the bundled default lists, applying any valid cached updates from `storage_dir`
/// (when provided) and any valid `extra_list_paths`.
pub fn load_initial_lists(
    storage_dir: Option<&Path>,
    extra_list_paths: &[PathBuf],
) -> Vec<LoadedList> {
    let mut lists = vec![
        bundled_list(
            "easylist-core",
            "EasyList Core",
            "https://easylist.to/easylist/easylist.txt",
            ListKind::AdStandard,
            EASYLIST_CORE_RULES,
        ),
        bundled_list(
            "easyprivacy-core",
            "EasyPrivacy Core",
            "https://easylist.to/easylist/easyprivacy.txt",
            ListKind::TrackingStandard,
            EASYPRIVACY_CORE_RULES,
        ),
        bundled_list(
            "hosts-core",
            "Hosts Core",
            "https://raw.githubusercontent.com/StevenBlack/hosts/master/hosts",
            ListKind::Hosts,
            HOSTS_CORE_RULES,
        ),
        bundled_list(
            "abpvn-core",
            "ABPVN Vietnamese Core",
            "https://abpvn.com/filter/abpvn-Iad9I.txt",
            ListKind::AdStandard,
            crate::privacy::ABPVN_CORE_RULES,
        ),
    ];

    if let Some(dir) = storage_dir {
        let custom_path = dir.join("custom_filters.txt");
        if custom_path.is_file() {
            let custom_rules = crate::privacy::load_custom_rules_file(&custom_path);
            let count = count_valid_rules(&custom_rules, ListKind::AdStandard);
            if count > 0 {
                lists.push(LoadedList {
                    meta: FilterListMeta {
                        id: String::from("custom-filters"),
                        name: String::from("Custom Filter Rules"),
                        source_url: String::new(),
                        enabled: true,
                        rule_count: count,
                        last_updated_ms: current_epoch_ms(),
                        version: String::from("local"),
                        status: format!("Custom rules ({count} valid)"),
                    },
                    kind: ListKind::AdStandard,
                    raw_rules: custom_rules,
                });
            }
        }
    }

    if let Some(dir) = storage_dir {
        for list in &mut lists {
            let cached = cached_list_path(dir, &list.meta.id);
            if cached.is_file() {
                if let Ok(bytes) = fs::read(&cached) {
                    if let Ok(text) = validate_list_bytes(&bytes) {
                        let count = count_valid_rules(text, list.kind);
                        if count > 0 {
                            list.raw_rules = text.to_string();
                            list.meta.rule_count = count;
                            list.meta.version = "cached".to_string();
                            list.meta.status = format!("Loaded cached update ({count} rules)");
                        }
                    }
                }
            }
        }
    }

    for path in extra_list_paths {
        if let Ok(extra) = load_local_list_file(path) {
            lists.push(extra);
        }
    }

    lists
}

fn bundled_list(
    id: &str,
    name: &str,
    source_url: &str,
    kind: ListKind,
    raw_rules: &str,
) -> LoadedList {
    let rule_count = count_valid_rules(raw_rules, kind);
    LoadedList {
        meta: FilterListMeta {
            id: id.to_string(),
            name: name.to_string(),
            source_url: source_url.to_string(),
            enabled: true,
            rule_count,
            last_updated_ms: 0,
            version: "2026.12.26-core".to_string(),
            status: format!("Bundled ({rule_count} rules)"),
        },
        kind,
        raw_rules: raw_rules.to_string(),
    }
}

fn detect_local_list_kind(path: &Path, text: &str) -> ListKind {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.contains("host") {
        return ListKind::Hosts;
    }
    if name.contains("privacy") || name.contains("tracker") {
        return ListKind::TrackingStandard;
    }
    let mut hosts_lines = 0usize;
    let mut non_comment = 0usize;
    for line in text.lines().take(32) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('#') {
            continue;
        }
        non_comment += 1;
        if trimmed.starts_with("0.0.0.0 ") || trimmed.starts_with("127.0.0.1 ") {
            hosts_lines += 1;
        }
    }
    if non_comment > 0 && hosts_lines * 2 >= non_comment {
        ListKind::Hosts
    } else {
        ListKind::AdStandard
    }
}

fn sanitize_list_id(raw: &str) -> String {
    let out: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    if out.is_empty() {
        "custom-list".to_string()
    } else {
        out
    }
}
