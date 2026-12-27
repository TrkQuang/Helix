//! Core Helix Shields service wrapping Brave `adblock-rust` (`0.14.0`).

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::thread;
use std::time::Instant;

use adblock::lists::FilterSet;
use adblock::request::Request;
use adblock::Engine;
use url::Url;

use crate::cosmetic::{build_cosmetic_plan, collect_scriptlet_hosts, CosmeticPlan};
use crate::lists::{
    atomic_write_file, cached_list_path, count_valid_rules, current_epoch_ms, load_initial_lists,
    validate_https_update_url, validate_list_bytes, FilterListMeta, ListFetcher, ListKind,
    LoadedList, MAX_LIST_BYTES, UPDATE_TIMEOUT,
};
use crate::stats::{ShieldsStatsSnapshot, StatsTracker};

/// Filename used to persist Shields preferences inside `storage_dir`.
pub const CONFIG_FILE_NAME: &str = "shields_config.cfg";

/// Subresource classification passed to [`HelixShieldsService::evaluate_network_request`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum HelixResourceType {
    /// Top-level HTML document navigation.
    Document,
    /// JavaScript module or classic script.
    Script,
    /// Raster or vector image resource.
    Image,
    /// CSS stylesheet resource.
    Stylesheet,
    /// Web font resource.
    Font,
    /// Audio or video media resource.
    Media,
    /// `XMLHttpRequest` network call.
    Xhr,
    /// `fetch()` API network call.
    Fetch,
    /// Embedded `<iframe>` / `<frame>` subdocument.
    Subdocument,
    /// Legacy plugin/object subresource.
    Object,
    /// WebSocket upgrade connection.
    WebSocket,
    /// Beacon / `<a ping>` diagnostic request.
    Ping,
    /// Unclassified resource type.
    Other,
}

impl HelixResourceType {
    /// Returns the exact `adblock-rust` content type token for this resource kind.
    pub const fn as_adblock_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Script => "script",
            Self::Image => "image",
            Self::Stylesheet => "stylesheet",
            Self::Font => "font",
            Self::Media => "media",
            Self::Xhr => "xmlhttprequest",
            Self::Fetch => "fetch",
            Self::Subdocument => "subdocument",
            Self::Object => "object",
            Self::WebSocket => "websocket",
            Self::Ping => "ping",
            Self::Other => "other",
        }
    }

    /// Returns a human-readable label used in telemetry snapshots and UI breakdowns.
    pub const fn as_label(self) -> &'static str {
        match self {
            Self::Document => "Document",
            Self::Script => "Script",
            Self::Image => "Image",
            Self::Stylesheet => "Stylesheet",
            Self::Font => "Font",
            Self::Media => "Media",
            Self::Xhr => "XHR",
            Self::Fetch => "Fetch",
            Self::Subdocument => "Subdocument",
            Self::Object => "Object",
            Self::WebSocket => "WebSocket",
            Self::Ping => "Ping",
            Self::Other => "Other",
        }
    }
}

/// Persisted configuration for Helix Shields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShieldsConfig {
    /// Enables ad-blocking rules (`easylist-core`, `hosts-core`, and ad local lists).
    pub adblock_enabled: bool,
    /// Enables tracking-protection rules (`easyprivacy-core` and privacy local lists).
    pub tracking_protection_enabled: bool,
    /// Enables sanitized CSS cosmetic filtering.
    pub cosmetic_filtering_enabled: bool,
    /// Enables automatic HTTPS upgrades for eligible non-local `http://` URLs.
    pub https_only_enabled: bool,
    /// Blocks third-party cookies when supported by the network layer.
    pub block_third_party_cookies: bool,
    /// Trims cross-origin `Referer` headers to origin-only.
    pub trim_cross_origin_referrer: bool,
    /// Strips tracking query parameters (`fbclid`, `gclid`, `yclid`, `utm_*`, etc.).
    pub strip_tracking_params: bool,
    /// Includes the bundled ABPVN Vietnamese filter ruleset.
    pub abpvn_enabled: bool,
    /// Normalized lowercase hostnames where Shields is disabled.
    pub allowlisted_hosts: Vec<String>,
    /// Normalized lowercase hostnames where JavaScript execution/loading is blocked.
    pub block_scripts_hosts: Vec<String>,
    /// Per-host filtering level overrides (`Standard`, `Aggressive`, `Off`).
    pub site_levels: Vec<(String, crate::privacy::ShieldsLevel)>,
}

impl Default for ShieldsConfig {
    fn default() -> Self {
        Self {
            adblock_enabled: true,
            tracking_protection_enabled: true,
            cosmetic_filtering_enabled: true,
            https_only_enabled: true,
            block_third_party_cookies: true,
            trim_cross_origin_referrer: true,
            strip_tracking_params: true,
            abpvn_enabled: true,
            allowlisted_hosts: Vec::new(),
            block_scripts_hosts: Vec::new(),
            site_levels: Vec::new(),
        }
    }
}

impl ShieldsConfig {
    /// Returns `true` if `host` (or any of its parent domains) is allowlisted.
    pub fn is_host_allowlisted(&self, host: &str) -> bool {
        let Some(normalized) = Self::normalize_host(host) else {
            return false;
        };
        self.allowlisted_hosts.iter().any(|entry| {
            normalized == *entry
                || normalized
                    .strip_suffix(entry.as_str())
                    .is_some_and(|prefix| prefix.ends_with('.'))
        })
    }

    /// Normalizes a hostname or URL string into a lowercase hostname without port or trailing dot.
    ///
    /// Returns `None` for empty inputs or non-host schemes (`about:`, `data:`, `blob:`, `file:`).
    pub fn normalize_host(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }

        if trimmed.contains("://") {
            let parsed = Url::parse(trimmed).ok()?;
            return match parsed.scheme() {
                "http" | "https" | "ws" | "wss" => parsed.host_str().and_then(clean_hostname),
                _ => None,
            };
        }

        // Reject scheme-only opaque URIs like `about:blank` or `data:text/html,...`.
        if let Some((prefix, rest)) = trimmed.split_once(':') {
            let looks_like_port = !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
            let looks_like_ipv6 = trimmed.starts_with('[');
            if !looks_like_port && !looks_like_ipv6 && !prefix.contains('.') {
                return None;
            }
        }

        let synthetic = format!("https://{trimmed}");
        let parsed = Url::parse(&synthetic).ok()?;
        parsed.host_str().and_then(clean_hostname)
    }

    fn to_config_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "adblock_enabled={}", self.adblock_enabled);
        let _ = writeln!(
            out,
            "tracking_protection_enabled={}",
            self.tracking_protection_enabled
        );
        let _ = writeln!(
            out,
            "cosmetic_filtering_enabled={}",
            self.cosmetic_filtering_enabled
        );
        let _ = writeln!(out, "https_only_enabled={}", self.https_only_enabled);
        let _ = writeln!(
            out,
            "block_third_party_cookies={}",
            self.block_third_party_cookies
        );
        let _ = writeln!(
            out,
            "trim_cross_origin_referrer={}",
            self.trim_cross_origin_referrer
        );
        let _ = writeln!(out, "strip_tracking_params={}", self.strip_tracking_params);
        let _ = writeln!(out, "abpvn_enabled={}", self.abpvn_enabled);
        for host in &self.allowlisted_hosts {
            let _ = writeln!(out, "allowlist={host}");
        }
        for host in &self.block_scripts_hosts {
            let _ = writeln!(out, "block_scripts={host}");
        }
        for (host, level) in &self.site_levels {
            let _ = writeln!(out, "site_level={host}:{}", level.label());
        }
        out
    }

    fn from_config_text(text: &str) -> Self {
        let mut cfg = Self::default();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = trimmed.split_once('=') {
                match key.trim() {
                    "adblock_enabled" => {
                        if let Some(val) = parse_bool(value) {
                            cfg.adblock_enabled = val;
                        }
                    }
                    "tracking_protection_enabled" => {
                        if let Some(val) = parse_bool(value) {
                            cfg.tracking_protection_enabled = val;
                        }
                    }
                    "cosmetic_filtering_enabled" => {
                        if let Some(val) = parse_bool(value) {
                            cfg.cosmetic_filtering_enabled = val;
                        }
                    }
                    "https_only_enabled" => {
                        if let Some(val) = parse_bool(value) {
                            cfg.https_only_enabled = val;
                        }
                    }
                    "block_third_party_cookies" => {
                        if let Some(val) = parse_bool(value) {
                            cfg.block_third_party_cookies = val;
                        }
                    }
                    "trim_cross_origin_referrer" => {
                        if let Some(val) = parse_bool(value) {
                            cfg.trim_cross_origin_referrer = val;
                        }
                    }
                    "strip_tracking_params" => {
                        if let Some(val) = parse_bool(value) {
                            cfg.strip_tracking_params = val;
                        }
                    }
                    "abpvn_enabled" => {
                        if let Some(val) = parse_bool(value) {
                            cfg.abpvn_enabled = val;
                        }
                    }
                    "allowlist" => {
                        if let Some(host) = Self::normalize_host(value) {
                            if !cfg.allowlisted_hosts.contains(&host) {
                                cfg.allowlisted_hosts.push(host);
                            }
                        }
                    }
                    "block_scripts" => {
                        if let Some(host) = Self::normalize_host(value) {
                            if !cfg.block_scripts_hosts.contains(&host) {
                                cfg.block_scripts_hosts.push(host);
                            }
                        }
                    }
                    "site_level" => {
                        if let Some((h, lvl)) = value.split_once(':') {
                            if let Some(host) = Self::normalize_host(h) {
                                let level = crate::privacy::ShieldsLevel::from_label(lvl);
                                if let Some(slot) =
                                    cfg.site_levels.iter_mut().find(|(k, _)| k == &host)
                                {
                                    slot.1 = level;
                                } else {
                                    cfg.site_levels.push((host, level));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        cfg.allowlisted_hosts.sort();
        cfg.block_scripts_hosts.sort();
        cfg
    }

    /// Returns `true` if script blocking is enabled for `host` (or any parent domain).
    pub fn is_scripts_blocked_for_host(&self, host: &str) -> bool {
        let Some(normalized) = Self::normalize_host(host) else {
            return false;
        };
        self.block_scripts_hosts.iter().any(|entry| {
            normalized == *entry
                || normalized
                    .strip_suffix(entry.as_str())
                    .is_some_and(|prefix| prefix.ends_with('.'))
        })
    }

    /// Returns the effective [`crate::privacy::ShieldsLevel`] for `host`.
    pub fn site_level(&self, host: &str) -> crate::privacy::ShieldsLevel {
        if self.is_host_allowlisted(host) {
            return crate::privacy::ShieldsLevel::Off;
        }
        let Some(normalized) = Self::normalize_host(host) else {
            return crate::privacy::ShieldsLevel::Standard;
        };
        self.site_levels
            .iter()
            .find(|(k, _)| k == &normalized)
            .map_or(crate::privacy::ShieldsLevel::Standard, |(_, lvl)| *lvl)
    }
}

/// Outcome of evaluating a single network request against Helix Shields.
#[derive(Clone, Debug)]
pub struct BlockDecision {
    /// `true` if the request should be cancelled/blocked.
    pub blocked: bool,
    /// Original blocking filter rule line, when available (`FilterSet::new(true)`).
    pub matched_rule: Option<String>,
    /// Original exception rule line (`@@...`), when an exception matched.
    pub exception_rule: Option<String>,
    /// Resource type classification used for the evaluation.
    pub resource_type: HelixResourceType,
    /// Normalized first-party host associated with the originating page.
    pub first_party_host: Option<String>,
    /// Wall-clock evaluation latency in nanoseconds.
    pub latency_ns: u64,
}

struct CompiledEngines {
    ad_engine: Engine,
    tracking_engine: Engine,
    scriptlet_hosts: Vec<String>,
    total_rule_count: usize,
    load_ms: u64,
}

impl CompiledEngines {
    fn compile(lists: &[LoadedList]) -> Self {
        let start = Instant::now();
        let mut ad_set = FilterSet::new(true);
        let mut tracking_set = FilterSet::new(true);
        let mut total_rule_count = 0usize;
        let mut scriptlet_hosts = Vec::new();

        for list in lists {
            if !list.meta.enabled {
                continue;
            }
            let opts = list.kind.parse_options();
            total_rule_count += list.meta.rule_count;
            match list.kind {
                ListKind::AdStandard | ListKind::Hosts => {
                    if list.kind == ListKind::AdStandard {
                        scriptlet_hosts.extend(collect_scriptlet_hosts(&list.raw_rules));
                    }
                    ad_set.add_filter_list(list.raw_rules.clone(), opts);
                }
                ListKind::TrackingStandard => {
                    tracking_set.add_filter_list(list.raw_rules.clone(), opts);
                }
            }
        }

        scriptlet_hosts.sort();
        scriptlet_hosts.dedup();

        let ad_engine = Engine::new_with_filter_set(ad_set);
        let tracking_engine = Engine::new_with_filter_set(tracking_set);
        let load_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);

        Self {
            ad_engine,
            tracking_engine,
            scriptlet_hosts,
            total_rule_count,
            load_ms,
        }
    }

    fn empty() -> Self {
        Self {
            ad_engine: Engine::default(),
            tracking_engine: Engine::default(),
            scriptlet_hosts: Vec::new(),
            total_rule_count: 0,
            load_ms: 0,
        }
    }

    fn has_scriptlet_rule_for_host(&self, host: &str) -> bool {
        self.scriptlet_hosts.iter().any(|entry| {
            host == entry
                || host
                    .strip_suffix(entry.as_str())
                    .is_some_and(|prefix| prefix.ends_with('.'))
        })
    }
}

struct ServiceInner {
    storage_dir: Option<PathBuf>,
    private_mode: bool,
    config: RwLock<ShieldsConfig>,
    config_io_lock: Mutex<()>,
    update_lock: Mutex<()>,
    engines: RwLock<Arc<CompiledEngines>>,
    lists: RwLock<Vec<LoadedList>>,
    update_status: RwLock<String>,
    update_in_progress: AtomicBool,
    fetcher: RwLock<Option<ListFetcher>>,
    stats: StatsTracker,
}

/// Shared, thread-safe Shields service (`Arc`-backed; safe to clone across all tabs).
#[derive(Clone)]
pub struct HelixShieldsService {
    inner: Arc<ServiceInner>,
}

impl HelixShieldsService {
    /// Initializes Shields with bundled defaults, optional persisted config/cache from
    /// `storage_dir`, and optional `extra_list_paths`.
    ///
    /// When `private_mode` is `true`, no writes are ever performed to disk.
    pub fn new(
        storage_dir: Option<PathBuf>,
        private_mode: bool,
        extra_list_paths: &[PathBuf],
    ) -> Self {
        let loaded_config = storage_dir
            .as_deref()
            .map_or_default(load_config_from_dir);
        let mut lists = load_initial_lists(storage_dir.as_deref(), extra_list_paths);
        for list in &mut lists {
            if list.meta.id == "abpvn-core" {
                list.meta.enabled = loaded_config.abpvn_enabled;
            }
        }
        let compiled = Arc::new(CompiledEngines::compile(&lists));
        let stats = StatsTracker::new(compiled.total_rule_count, compiled.load_ms);
        let initial_status = if private_mode {
            "Private mode active (bundled rules; disk writes disabled)".to_string()
        } else {
            format!(
                "Ready ({} lists, {} active rules)",
                lists.len(),
                compiled.total_rule_count
            )
        };

        Self {
            inner: Arc::new(ServiceInner {
                storage_dir,
                private_mode,
                config: RwLock::new(loaded_config),
                config_io_lock: Mutex::new(()),
                update_lock: Mutex::new(()),
                engines: RwLock::new(compiled),
                lists: RwLock::new(lists),
                update_status: RwLock::new(initial_status),
                update_in_progress: AtomicBool::new(false),
                fetcher: RwLock::new(None),
                stats,
            }),
        }
    }

    /// Creates a disabled, zero-rule Shields service (useful for tests or safe fallback).
    pub fn new_disabled(private_mode: bool) -> Self {
        let config = ShieldsConfig {
            adblock_enabled: false,
            tracking_protection_enabled: false,
            cosmetic_filtering_enabled: false,
            https_only_enabled: false,
            block_third_party_cookies: false,
            trim_cross_origin_referrer: false,
            strip_tracking_params: false,
            abpvn_enabled: false,
            allowlisted_hosts: Vec::new(),
            block_scripts_hosts: Vec::new(),
            site_levels: Vec::new(),
        };
        let compiled = Arc::new(CompiledEngines::empty());
        Self {
            inner: Arc::new(ServiceInner {
                storage_dir: None,
                private_mode,
                config: RwLock::new(config),
                config_io_lock: Mutex::new(()),
                update_lock: Mutex::new(()),
                engines: RwLock::new(compiled),
                lists: RwLock::new(Vec::new()),
                update_status: RwLock::new("Shields disabled".to_string()),
                update_in_progress: AtomicBool::new(false),
                fetcher: RwLock::new(None),
                stats: StatsTracker::new(0, 0),
            }),
        }
    }

    /// Attaches or clears the HTTPS fetcher used by [`Self::trigger_background_update`].
    pub fn set_fetcher(&self, fetcher: Option<ListFetcher>) {
        let mut guard = self
            .inner
            .fetcher
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *guard = fetcher;
    }

    /// Returns a clone of the current [`ShieldsConfig`].
    pub fn config(&self) -> ShieldsConfig {
        self.inner
            .config
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Enables or disables ad-blocking rules and persists the config unless in private mode.
    ///
    /// # Errors
    ///
    /// Returns an error if persisting `shields_config.cfg` to disk fails.
    pub fn set_adblock_enabled(&self, enabled: bool) -> Result<(), String> {
        self.mutate_config(|cfg| cfg.adblock_enabled = enabled)
    }

    /// Enables or disables tracking-protection rules and persists the config unless in private mode.
    ///
    /// # Errors
    ///
    /// Returns an error if persisting `shields_config.cfg` to disk fails.
    pub fn set_tracking_protection_enabled(&self, enabled: bool) -> Result<(), String> {
        self.mutate_config(|cfg| cfg.tracking_protection_enabled = enabled)
    }

    /// Enables or disables cosmetic CSS filtering and persists the config unless in private mode.
    ///
    /// # Errors
    ///
    /// Returns an error if persisting `shields_config.cfg` to disk fails.
    pub fn set_cosmetic_filtering_enabled(&self, enabled: bool) -> Result<(), String> {
        self.mutate_config(|cfg| cfg.cosmetic_filtering_enabled = enabled)
    }

    /// Sets per-site Shields filtering level (`Standard`, `Aggressive`, or `Off`).
    ///
    /// # Errors
    /// Returns an error if `host_or_url` is invalid or disk persistence fails.
    pub fn set_site_shields_level(
        &self,
        host_or_url: &str,
        level: crate::privacy::ShieldsLevel,
    ) -> Result<crate::privacy::ShieldsLevel, String> {
        let host = ShieldsConfig::normalize_host(host_or_url)
            .ok_or_else(|| format!("Invalid host or URL: '{host_or_url}'"))?;
        self.mutate_config(|cfg| {
            if level == crate::privacy::ShieldsLevel::Off {
                if !cfg.allowlisted_hosts.contains(&host) {
                    cfg.allowlisted_hosts.push(host.clone());
                    cfg.allowlisted_hosts.sort();
                }
            } else {
                cfg.allowlisted_hosts.retain(|entry| entry != &host);
            }
            if let Some(slot) = cfg.site_levels.iter_mut().find(|(k, _)| k == &host) {
                slot.1 = level;
            } else {
                cfg.site_levels.push((host.clone(), level));
            }
        })?;
        Ok(level)
    }

    /// Toggles HTTPS-Only upgrade mode.
    ///
    /// # Errors
    /// Returns an error if disk persistence fails.
    pub fn set_https_only_enabled(&self, enabled: bool) -> Result<(), String> {
        self.mutate_config(|cfg| cfg.https_only_enabled = enabled)
    }

    /// Toggles third-party cookie blocking.
    ///
    /// # Errors
    /// Returns an error if disk persistence fails.
    pub fn set_block_third_party_cookies(&self, enabled: bool) -> Result<(), String> {
        self.mutate_config(|cfg| cfg.block_third_party_cookies = enabled)
    }

    /// Toggles cross-origin `Referer` header trimming.
    ///
    /// # Errors
    /// Returns an error if disk persistence fails.
    pub fn set_trim_cross_origin_referrer(&self, enabled: bool) -> Result<(), String> {
        self.mutate_config(|cfg| cfg.trim_cross_origin_referrer = enabled)
    }

    /// Toggles tracking query-parameter stripping (`fbclid`, `gclid`, `utm_*`, etc.).
    ///
    /// # Errors
    /// Returns an error if disk persistence fails.
    pub fn set_strip_tracking_params(&self, enabled: bool) -> Result<(), String> {
        self.mutate_config(|cfg| cfg.strip_tracking_params = enabled)
    }

    /// Toggles bundled ABPVN Vietnamese ruleset, recompiles engines, and persists config.
    ///
    /// # Errors
    /// Returns an error if disk persistence fails.
    pub fn set_abpvn_enabled(&self, enabled: bool) -> Result<(), String> {
        self.mutate_config(|cfg| cfg.abpvn_enabled = enabled)?;
        let _update_guard = self
            .inner
            .update_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut candidate_lists = self
            .inner
            .lists
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for list in &mut candidate_lists {
            if list.meta.id == "abpvn-core" {
                list.meta.enabled = enabled;
            }
        }
        let new_engines = Arc::new(CompiledEngines::compile(&candidate_lists));
        let new_rule_count = new_engines.total_rule_count;
        let new_load_ms = new_engines.load_ms;
        {
            let mut engines_guard = self
                .inner
                .engines
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            let mut lists_guard = self
                .inner
                .lists
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            *engines_guard = new_engines;
            *lists_guard = candidate_lists;
        }
        self.inner
            .stats
            .update_engine_metrics(new_rule_count, new_load_ms);
        Ok(())
    }

    /// Saves user-authored custom filter rules (`custom_filters.txt`, skipped in private mode),
    /// recompiles the ad engine, and returns the number of valid rules loaded.
    ///
    /// # Errors
    /// Returns an error if rules fail validation or disk persistence fails.
    pub fn save_custom_rules(&self, raw_rules: &str) -> Result<usize, String> {
        let count = count_valid_rules(raw_rules, ListKind::AdStandard);
        if !self.inner.private_mode {
            if let Some(ref dir) = self.inner.storage_dir {
                let path = dir.join("custom_filters.txt");
                let _ = crate::privacy::save_custom_rules_file(&path, raw_rules, false)?;
            }
        }
        let _update_guard = self
            .inner
            .update_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut candidate_lists = self
            .inner
            .lists
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        candidate_lists.retain(|l| l.meta.id != "custom-filters");
        if count > 0 {
            candidate_lists.push(LoadedList {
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
                raw_rules: raw_rules.to_owned(),
            });
        }
        let new_engines = Arc::new(CompiledEngines::compile(&candidate_lists));
        let new_rule_count = new_engines.total_rule_count;
        let new_load_ms = new_engines.load_ms;
        {
            let mut engines_guard = self
                .inner
                .engines
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            let mut lists_guard = self
                .inner
                .lists
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            *engines_guard = new_engines;
            *lists_guard = candidate_lists;
        }
        self.inner
            .stats
            .update_engine_metrics(new_rule_count, new_load_ms);
        Ok(count)
    }

    /// Sets per-site script blocking for `host_or_url`.
    ///
    /// # Errors
    /// Returns an error if `host_or_url` is invalid or disk persistence fails.
    pub fn set_block_scripts_for_site(
        &self,
        host_or_url: &str,
        blocked: bool,
    ) -> Result<bool, String> {
        let host = ShieldsConfig::normalize_host(host_or_url)
            .ok_or_else(|| format!("Invalid host or URL: '{host_or_url}'"))?;
        self.mutate_config(|cfg| {
            if blocked {
                if !cfg.block_scripts_hosts.contains(&host) {
                    cfg.block_scripts_hosts.push(host.clone());
                    cfg.block_scripts_hosts.sort();
                }
            } else {
                cfg.block_scripts_hosts.retain(|entry| entry != &host);
            }
        })?;
        Ok(blocked)
    }

    /// Sets whether `host_or_url` is allowlisted (Shields disabled for that host).
    ///
    /// Returns the resulting allowlist state (`true` if now allowlisted).
    ///
    /// # Errors
    ///
    /// Returns an error if `host_or_url` cannot be normalized to a valid hostname or if
    /// persisting `shields_config.cfg` to disk fails.
    pub fn set_site_allowlisted(
        &self,
        host_or_url: &str,
        allowlisted: bool,
    ) -> Result<bool, String> {
        let host = ShieldsConfig::normalize_host(host_or_url)
            .ok_or_else(|| format!("Invalid host or URL: '{host_or_url}'"))?;
        self.mutate_config(|cfg| {
            if allowlisted {
                if !cfg.allowlisted_hosts.contains(&host) {
                    cfg.allowlisted_hosts.push(host.clone());
                    cfg.allowlisted_hosts.sort();
                }
            } else {
                cfg.allowlisted_hosts.retain(|entry| entry != &host);
            }
        })?;
        Ok(allowlisted)
    }

    /// Toggles Shields for `host_or_url`.
    ///
    /// Returns `true` if Shields is now ENABLED for that host, `false` if allowlisted.
    ///
    /// # Errors
    ///
    /// Returns an error if `host_or_url` cannot be normalized to a valid hostname or if
    /// persisting `shields_config.cfg` to disk fails.
    pub fn toggle_site_shields(&self, host_or_url: &str) -> Result<bool, String> {
        let host = ShieldsConfig::normalize_host(host_or_url)
            .ok_or_else(|| format!("Invalid host or URL: '{host_or_url}'"))?;
        let currently_allowlisted = self.config().is_host_allowlisted(&host);
        let new_allowlisted = !currently_allowlisted;
        self.set_site_allowlisted(&host, new_allowlisted)?;
        Ok(!new_allowlisted)
    }

    /// Returns `true` if Shields is active (at least one feature enabled and host not allowlisted)
    /// for `page_url`.
    pub fn is_shields_active_for_url(&self, page_url: &str) -> bool {
        let cfg = self.config();
        if !cfg.adblock_enabled
            && !cfg.tracking_protection_enabled
            && !cfg.cosmetic_filtering_enabled
        {
            return false;
        }
        let Some(host) = ShieldsConfig::normalize_host(page_url) else {
            return false;
        };
        !cfg.is_host_allowlisted(&host)
    }

    /// Evaluates whether a network request should be blocked by Shields.
    #[allow(clippy::too_many_lines)]
    pub fn evaluate_network_request(
        &self,
        request_url: &str,
        first_party_url: &str,
        resource_type: HelixResourceType,
        is_main_frame: bool,
    ) -> BlockDecision {
        let start = Instant::now();
        let first_party_host = ShieldsConfig::normalize_host(first_party_url);

        if is_main_frame || resource_type == HelixResourceType::Document {
            return self.finish_decision(false, None, None, resource_type, first_party_host, start);
        }

        let cfg = self.config();
        if !cfg.adblock_enabled && !cfg.tracking_protection_enabled {
            return self.finish_decision(false, None, None, resource_type, first_party_host, start);
        }

        if let Some(ref host) = first_party_host {
            if cfg.is_host_allowlisted(host) {
                return self.finish_decision(
                    false,
                    None,
                    None,
                    resource_type,
                    first_party_host,
                    start,
                );
            }
            if resource_type == HelixResourceType::Script && cfg.is_scripts_blocked_for_host(host) {
                return self.finish_decision(
                    true,
                    Some(String::from("helix-block-scripts")),
                    None,
                    resource_type,
                    first_party_host,
                    start,
                );
            }
        } else if !first_party_url.trim().is_empty() {
            // Non-HTTP(S) first-party contexts (about:, data:, blob:, file:, helix:) stay untouched.
            return self.finish_decision(false, None, None, resource_type, first_party_host, start);
        }

        let source_for_adblock = match &first_party_host {
            Some(host) if !first_party_url.contains("://") => format!("https://{host}/"),
            Some(_) => first_party_url.to_string(),
            None => String::new(),
        };
        let Ok(request) = Request::new(
            request_url,
            &source_for_adblock,
            resource_type.as_adblock_str(),
            "get",
        ) else {
            return self.finish_decision(false, None, None, resource_type, first_party_host, start);
        };

        if !request.is_supported {
            return self.finish_decision(false, None, None, resource_type, first_party_host, start);
        }

        // Clone the Arc and immediately release the lock before matching.
        let engines = Arc::clone(
            &self
                .inner
                .engines
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        );

        let mut ad_exception: Option<String> = None;
        if cfg.adblock_enabled {
            let result = engines.ad_engine.check_network_request(&request);
            if result.should_block() {
                return self.finish_decision(
                    true,
                    result.filter.and_then(|f| f.raw_line),
                    result.exception.and_then(|e| e.raw_line),
                    resource_type,
                    first_party_host,
                    start,
                );
            }
            ad_exception = result.exception.and_then(|e| e.raw_line);
        }

        let mut tracking_exception: Option<String> = None;
        if cfg.tracking_protection_enabled {
            let result = engines.tracking_engine.check_network_request(&request);
            if result.should_block() {
                // Honor cross-list `@@` exception rules from the ad engine unless `$important`.
                if cfg.adblock_enabled && !result.important {
                    let cross = engines
                        .ad_engine
                        .check_network_request_subset(&request, true, true);
                    if let Some(exc) = cross.exception {
                        return self.finish_decision(
                            false,
                            result.filter.and_then(|f| f.raw_line),
                            exc.raw_line,
                            resource_type,
                            first_party_host,
                            start,
                        );
                    }
                }
                return self.finish_decision(
                    true,
                    result.filter.and_then(|f| f.raw_line),
                    result.exception.and_then(|e| e.raw_line),
                    resource_type,
                    first_party_host,
                    start,
                );
            }
            tracking_exception = result.exception.and_then(|e| e.raw_line);
        }

        self.finish_decision(
            false,
            None,
            ad_exception.or(tracking_exception),
            resource_type,
            first_party_host,
            start,
        )
    }

    /// Generates a sanitized, CSS-only [`CosmeticPlan`] for `page_url`.
    pub fn cosmetic_plan_for_url(&self, page_url: &str) -> CosmeticPlan {
        let cfg = self.config();
        if !cfg.cosmetic_filtering_enabled {
            return CosmeticPlan::default();
        }
        let Some(host) = ShieldsConfig::normalize_host(page_url) else {
            return CosmeticPlan::default();
        };
        if cfg.is_host_allowlisted(&host) {
            return CosmeticPlan::default();
        }

        let engines = Arc::clone(
            &self
                .inner
                .engines
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let known_scriptlet = engines.has_scriptlet_rule_for_host(&host);
        build_cosmetic_plan(&engines.ad_engine, page_url, known_scriptlet)
    }

    /// Records a cosmetic CSS injection event in telemetry.
    pub fn record_cosmetic_injection(&self) {
        self.inner.stats.record_cosmetic_injection();
    }

    /// Returns a snapshot of Shields telemetry and match latency percentiles.
    pub fn stats_snapshot(&self) -> ShieldsStatsSnapshot {
        self.inner.stats.snapshot()
    }

    /// Returns the total blocked request count for `host_or_url`.
    pub fn site_blocked_count(&self, host_or_url: &str) -> u64 {
        let Some(host) = ShieldsConfig::normalize_host(host_or_url) else {
            return 0;
        };
        self.inner.stats.site_blocked_count(&host)
    }

    /// Returns metadata for all loaded filter lists.
    pub fn filter_lists(&self) -> Vec<FilterListMeta> {
        self.inner
            .lists
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|l| l.meta.clone())
            .collect()
    }

    /// Returns the latest filter list update status message.
    pub fn update_status(&self) -> String {
        self.inner
            .update_status
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Starts a non-blocking background filter list update check.
    ///
    /// Returns `false` if in `private_mode` or if an update is already running.
    /// Only `https://` source URLs are accepted, bounded by a 15s timeout and 32 MiB cap.
    /// When no [`ListFetcher`] is configured via [`Self::set_fetcher`], the updater records
    /// an honest status message without fabricating a download.
    pub fn trigger_background_update(&self) -> bool {
        if self.inner.private_mode {
            self.set_update_status("Background updates disabled in private mode");
            return false;
        }
        if self
            .inner
            .update_in_progress
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }

        let service = self.clone();
        self.set_update_status("Checking filter list updates...");
        let spawn_result = thread::Builder::new()
            .name("helix-shields-updater".to_string())
            .spawn(move || {
                service.run_background_update();
                service
                    .inner
                    .update_in_progress
                    .store(false, Ordering::Release);
            });

        if spawn_result.is_err() {
            self.inner
                .update_in_progress
                .store(false, Ordering::Release);
            self.set_update_status("Failed to spawn background update thread");
            return false;
        }
        true
    }

    /// Validates `raw_rules`, persists it atomically (unless in private mode), rebuilds the
    /// compiled engines outside read locks, and atomically swaps them in.
    ///
    /// On any validation failure (unknown `list_id`, empty, NUL/binary, oversized, or zero valid
    /// rules), returns `Err` and leaves the previous valid list, disk file, and engine untouched.
    ///
    /// # Errors
    ///
    /// Returns an error if `raw_rules` fails validation (empty, exceeds 32 MiB, contains NUL bytes,
    /// invalid UTF-8, or contains zero valid rules), if `list_id` is unknown, or if atomic disk
    /// persistence fails in non-private mode.
    pub fn apply_validated_list_update(
        &self,
        list_id: &str,
        raw_rules: &str,
        version: &str,
    ) -> Result<usize, String> {
        let validated = validate_list_bytes(raw_rules.as_bytes())?;
        // Serialize list mutations so concurrent updates cannot lose writes or produce split state.
        let _update_guard = self
            .inner
            .update_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);

        // Stage candidate list snapshot outside engine write lock.
        let (candidate_lists, kind, rule_count) = {
            let mut lists = self
                .inner
                .lists
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let Some(target) = lists.iter_mut().find(|l| l.meta.id == list_id) else {
                return Err(format!("Unknown filter list id '{list_id}'"));
            };
            let count = count_valid_rules(validated, target.kind);
            if count == 0 {
                return Err(format!(
                    "Update for '{list_id}' contained no valid filter rules; keeping previous list"
                ));
            }
            target.raw_rules = validated.to_string();
            target.meta.rule_count = count;
            target.meta.version = if version.trim().is_empty() {
                "updated".to_string()
            } else {
                version.trim().to_string()
            };
            target.meta.last_updated_ms = current_epoch_ms();
            target.meta.status = format!("Updated ({count} rules)");
            let kind = target.kind;
            (lists, kind, count)
        };

        // Persist atomically before swapping when not in private mode.
        if !self.inner.private_mode {
            if let Some(ref dir) = self.inner.storage_dir {
                let target_path = cached_list_path(dir, list_id);
                atomic_write_file(&target_path, validated.as_bytes())?;
            }
        }

        // Compile new engine outside reader locks so concurrent request matching stays lock-free.
        let new_engines = Arc::new(CompiledEngines::compile(&candidate_lists));
        let new_rule_count = new_engines.total_rule_count;
        let new_load_ms = new_engines.load_ms;

        // Acquire both write locks together (consistent lock order) to prevent split-state reads.
        {
            let mut engines_guard = self
                .inner
                .engines
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            let mut lists_guard = self
                .inner
                .lists
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            *engines_guard = new_engines;
            *lists_guard = candidate_lists;
        }

        self.inner
            .stats
            .update_engine_metrics(new_rule_count, new_load_ms);
        self.set_update_status(format!("Updated {list_id} ({rule_count} rules, {kind:?})"));
        Ok(rule_count)
    }

    fn run_background_update(&self) {
        let fetcher = self
            .inner
            .fetcher
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();

        let Some(fetch_fn) = fetcher else {
            let msg = "Update fetcher not configured (bundled/local rules active)";
            self.set_all_list_status_if_remote(msg);
            self.set_update_status(msg);
            return;
        };

        let targets: Vec<(String, String)> = self
            .filter_lists()
            .into_iter()
            .filter(|meta| !meta.source_url.is_empty())
            .map(|meta| (meta.id, meta.source_url))
            .collect();

        let mut updated = 0usize;
        let mut errors = 0usize;

        for (id, raw_url) in targets {
            let url = match validate_https_update_url(&raw_url) {
                Ok(u) => u,
                Err(err) => {
                    errors += 1;
                    self.set_list_status(&id, format!("Rejected URL: {err}"));
                    continue;
                }
            };

            match fetch_fn(&url, UPDATE_TIMEOUT, MAX_LIST_BYTES) {
                Ok(body) => {
                    let version = format!("updated-{}", current_epoch_ms());
                    if let Err(err) = self.apply_validated_list_update(&id, &body, &version) {
                        errors += 1;
                        self.set_list_status(&id, format!("Validation failed: {err}"));
                    } else {
                        updated += 1;
                    }
                }
                Err(err) => {
                    errors += 1;
                    self.set_list_status(&id, format!("Fetch failed: {err}"));
                }
            }
        }

        self.set_update_status(format!(
            "Update check finished: {updated} updated, {errors} failed"
        ));
    }

    fn mutate_config(&self, f: impl FnOnce(&mut ShieldsConfig)) -> Result<(), String> {
        let _io_guard = self
            .inner
            .config_io_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let next = {
            let mut next = self
                .inner
                .config
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            f(&mut next);
            next
        };
        // Perform atomic disk I/O (including sync_all) outside the config read/write lock
        // so concurrent evaluate_network_request callers never stall on disk latency.
        if !self.inner.private_mode {
            if let Some(ref dir) = self.inner.storage_dir {
                let path = dir.join(CONFIG_FILE_NAME);
                atomic_write_file(&path, next.to_config_text().as_bytes())?;
            }
        }
        let mut guard = self
            .inner
            .config
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *guard = next;
        Ok(())
    }

    fn finish_decision(
        &self,
        blocked: bool,
        matched_rule: Option<String>,
        exception_rule: Option<String>,
        resource_type: HelixResourceType,
        first_party_host: Option<String>,
        start: Instant,
    ) -> BlockDecision {
        let latency_ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.inner.stats.record_evaluation(
            blocked,
            resource_type.as_label(),
            first_party_host.as_deref(),
            latency_ns,
        );
        BlockDecision {
            blocked,
            matched_rule,
            exception_rule,
            resource_type,
            first_party_host,
            latency_ns,
        }
    }

    fn set_update_status(&self, msg: impl Into<String>) {
        let mut guard = self
            .inner
            .update_status
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *guard = msg.into();
    }

    fn set_list_status(&self, list_id: &str, status: String) {
        let mut guard = self
            .inner
            .lists
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(list) = guard.iter_mut().find(|l| l.meta.id == list_id) {
            list.meta.status = status;
        }
    }

    fn set_all_list_status_if_remote(&self, status: &str) {
        let mut guard = self
            .inner
            .lists
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        for list in guard.iter_mut() {
            if !list.meta.source_url.is_empty() {
                list.meta.status = status.to_string();
            }
        }
    }
}

fn load_config_from_dir(storage_dir: &Path) -> ShieldsConfig {
    let path = storage_dir.join(CONFIG_FILE_NAME);
    let Ok(text) = fs::read_to_string(path) else {
        return ShieldsConfig::default();
    };
    ShieldsConfig::from_config_text(&text)
}

fn clean_hostname(host: &str) -> Option<String> {
    let trimmed = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}
