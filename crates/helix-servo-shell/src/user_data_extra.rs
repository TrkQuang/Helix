//! Additional Brave-grade per-profile stores (`#![forbid(unsafe_code)]`, atomic `.tmp` + rename,
//! strict `--private` zero-disk-write invariant):
//! - [`ReadingListStore`]
//! - [`TopSitesStore`]
//! - [`SiteZoomStore`]
//! - [`SitePermissionsStore`]
//! - [`ShieldsLifetimeStats`]

use std::collections::HashMap;
use std::path::Path;

use crate::user_data::{
    atomic_write_text, escape_field, unescape_field, DEFAULT_ZOOM_PCT, MAX_STORE_FILE_BYTES,
    MAX_ZOOM_PCT, MIN_ZOOM_PCT,
};

const MAX_READING_LIST: usize = 500;
const MAX_TOP_SITES: usize = 16;
const MAX_ZOOM_DOMAINS: usize = 500;
const MAX_PERMISSION_DOMAINS: usize = 500;

/// Normalizes a URL or host string to a lowercase domain key (empty string if invalid).
pub fn normalize_domain_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains("://") {
        if let Ok(u) = url::Url::parse(trimmed) {
            return u
                .host_str()
                .map_or_else(String::new, str::to_ascii_lowercase);
        }
        return String::new();
    }
    trimmed
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn read_bounded(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("metadata: {e}"))?;
    let max_u64 = u64::try_from(MAX_STORE_FILE_BYTES).unwrap_or(u64::MAX);
    if meta.len() > max_u64 {
        return Err(String::from("store file exceeds limit"));
    }
    std::fs::read_to_string(path).map_err(|e| format!("read: {e}"))
}

/// One saved item in the browser Reading List.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadingListItem {
    /// Target page URL.
    pub url: String,
    /// Display title.
    pub title: String,
    /// True once marked as read by the user.
    pub read: bool,
    /// Creation timestamp (Unix epoch ms).
    pub added_epoch_ms: u64,
}

/// Persistent Reading List store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadingListStore {
    items: Vec<ReadingListItem>,
}

impl ReadingListStore {
    /// Creates an empty reading list.
    pub const fn new() -> Self {
        Self { items: Vec::new() }
    }

    /// Adds a URL to the reading list if absent.
    pub fn add(&mut self, url: &str, title: &str, added_epoch_ms: u64) -> bool {
        let u = url.trim();
        if u.is_empty() || self.items.iter().any(|i| i.url == u) {
            return false;
        }
        if self.items.len() >= MAX_READING_LIST {
            let _ = self.items.remove(0);
        }
        let t = if title.trim().is_empty() {
            u.to_owned()
        } else {
            title.trim().to_owned()
        };
        self.items.push(ReadingListItem {
            url: u.to_owned(),
            title: t,
            read: false,
            added_epoch_ms,
        });
        true
    }

    /// Removes `url` from the reading list.
    pub fn remove(&mut self, url: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.url != url.trim());
        self.items.len() != before
    }

    /// Toggles read/unread status for `url`.
    pub fn toggle_read(&mut self, url: &str) -> Option<bool> {
        let item = self.items.iter_mut().find(|i| i.url == url.trim())?;
        item.read = !item.read;
        Some(item.read)
    }

    /// All reading list items.
    pub fn list(&self) -> &[ReadingListItem] {
        &self.items
    }

    /// Count of unread items.
    pub fn unread_count(&self) -> usize {
        self.items.iter().filter(|i| !i.read).count()
    }

    /// Serializes to TSV.
    pub fn serialize(&self) -> String {
        let mut out = String::from("HELIX_READING_LIST_V1\n");
        for i in &self.items {
            out.push_str(&escape_field(&i.url));
            out.push('\t');
            out.push_str(&escape_field(&i.title));
            out.push('\t');
            out.push_str(if i.read { "1" } else { "0" });
            out.push('\t');
            out.push_str(&i.added_epoch_ms.to_string());
            out.push('\n');
        }
        out
    }

    /// Parses from TSV.
    pub fn deserialize(raw: &str) -> Self {
        let mut store = Self::new();
        for line in raw.lines() {
            if line.is_empty() || line == "HELIX_READING_LIST_V1" {
                continue;
            }
            let parts: Vec<&str> = line.splitn(4, '\t').collect();
            if parts.len() != 4 {
                continue;
            }
            let url = unescape_field(parts[0]);
            let title = unescape_field(parts[1]);
            let read = parts[2] == "1";
            let ts = parts[3].parse::<u64>().unwrap_or(0);
            if store.add(&url, &title, ts) {
                if let Some(last) = store.items.last_mut() {
                    last.read = read;
                }
            }
        }
        store
    }

    /// Saves atomically unless `private_mode` is `true`.
    pub fn save_to_file(&self, path: &Path, private_mode: bool) -> Result<bool, String> {
        if private_mode {
            return Ok(false);
        }
        atomic_write_text(path, &self.serialize())?;
        Ok(true)
    }

    /// Loads from file.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        Ok(Self::deserialize(&read_bounded(path)?))
    }
}

/// One customizable New Tab Page Speed Dial tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopSiteItem {
    /// Destination URL.
    pub url: String,
    /// Short display title.
    pub title: String,
    /// True when pinned by the user.
    pub pinned: bool,
}

/// Persistent Top Sites / Speed Dial store for the New Tab Page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopSitesStore {
    items: Vec<TopSiteItem>,
}

impl Default for TopSitesStore {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl TopSitesStore {
    /// Default starter tiles matching Helix's classic NTP.
    pub fn with_defaults() -> Self {
        Self {
            items: vec![
                TopSiteItem {
                    url: "https://github.com/".into(),
                    title: "GitHub".into(),
                    pinned: true,
                },
                TopSiteItem {
                    url: "https://www.youtube.com/".into(),
                    title: "YouTube".into(),
                    pinned: true,
                },
                TopSiteItem {
                    url: "https://developer.mozilla.org/".into(),
                    title: "MDN".into(),
                    pinned: true,
                },
                TopSiteItem {
                    url: "https://www.google.com/".into(),
                    title: "Google".into(),
                    pinned: true,
                },
                TopSiteItem {
                    url: "https://search.brave.com/".into(),
                    title: "Brave Search".into(),
                    pinned: false,
                },
            ],
        }
    }

    /// Adds a custom Speed Dial tile.
    pub fn add(&mut self, url: &str, title: &str, pinned: bool) -> bool {
        let u = url.trim();
        if u.is_empty() || self.items.len() >= MAX_TOP_SITES {
            return false;
        }
        if self.items.iter().any(|i| i.url == u) {
            return false;
        }
        let t: String = if title.trim().is_empty() {
            u.chars().take(24).collect()
        } else {
            title.trim().chars().take(24).collect()
        };
        self.items.push(TopSiteItem {
            url: u.to_owned(),
            title: t,
            pinned,
        });
        true
    }

    /// Updates title/URL of tile `index`.
    pub fn edit(&mut self, index: usize, url: &str, title: &str) -> bool {
        let Some(item) = self.items.get_mut(index) else {
            return false;
        };
        if !url.trim().is_empty() {
            url.trim().clone_into(&mut item.url);
        }
        if !title.trim().is_empty() {
            item.title = title.trim().chars().take(24).collect();
        }
        true
    }

    /// Toggles pinned flag on tile `index`.
    pub fn toggle_pin(&mut self, index: usize) -> bool {
        let Some(item) = self.items.get_mut(index) else {
            return false;
        };
        item.pinned = !item.pinned;
        item.pinned
    }

    /// Removes tile `index`.
    pub fn remove(&mut self, index: usize) -> bool {
        if index < self.items.len() {
            let _ = self.items.remove(index);
            return true;
        }
        false
    }

    /// Ordered slice of tiles.
    pub fn list(&self) -> &[TopSiteItem] {
        &self.items
    }

    /// Serializes to TSV.
    pub fn serialize(&self) -> String {
        let mut out = String::from("HELIX_TOPSITES_V1\n");
        for i in &self.items {
            out.push_str(if i.pinned { "1" } else { "0" });
            out.push('\t');
            out.push_str(&escape_field(&i.title));
            out.push('\t');
            out.push_str(&escape_field(&i.url));
            out.push('\n');
        }
        out
    }

    /// Parses from TSV.
    pub fn deserialize(raw: &str) -> Self {
        let mut items = Vec::new();
        for line in raw.lines() {
            if line.is_empty() || line == "HELIX_TOPSITES_V1" {
                continue;
            }
            let parts: Vec<&str> = line.splitn(3, '\t').collect();
            if parts.len() != 3 {
                continue;
            }
            let pinned = parts[0] == "1";
            let title = unescape_field(parts[1]);
            let url = unescape_field(parts[2]);
            if !url.trim().is_empty() && items.len() < MAX_TOP_SITES {
                items.push(TopSiteItem { url, title, pinned });
            }
        }
        if items.is_empty() {
            Self::with_defaults()
        } else {
            Self { items }
        }
    }

    /// Saves atomically unless `private_mode` is `true`.
    pub fn save_to_file(&self, path: &Path, private_mode: bool) -> Result<bool, String> {
        if private_mode {
            return Ok(false);
        }
        atomic_write_text(path, &self.serialize())?;
        Ok(true)
    }

    /// Loads from file.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        Ok(Self::deserialize(&read_bounded(path)?))
    }
}

/// Per-domain page zoom persistence (`50..=300%`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiteZoomStore {
    entries: HashMap<String, u16>,
}

impl SiteZoomStore {
    /// Creates an empty zoom map.
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    /// Returns stored zoom percentage for `url_or_host`, or `default_pct` if unset.
    pub fn get(&self, url_or_host: &str, default_pct: u16) -> u16 {
        let key = normalize_domain_key(url_or_host);
        if key.is_empty() {
            return default_pct.clamp(MIN_ZOOM_PCT, MAX_ZOOM_PCT);
        }
        self.entries
            .get(&key)
            .copied()
            .unwrap_or(default_pct)
            .clamp(MIN_ZOOM_PCT, MAX_ZOOM_PCT)
    }

    /// Stores zoom percentage for `url_or_host`. Removes entry if equal to `DEFAULT_ZOOM_PCT`.
    pub fn set(&mut self, url_or_host: &str, pct: u16) {
        let key = normalize_domain_key(url_or_host);
        if key.is_empty() {
            return;
        }
        let clamped = pct.clamp(MIN_ZOOM_PCT, MAX_ZOOM_PCT);
        if clamped == DEFAULT_ZOOM_PCT {
            let _ = self.entries.remove(&key);
            return;
        }
        if !self.entries.contains_key(&key) && self.entries.len() >= MAX_ZOOM_DOMAINS {
            if let Some(first) = self.entries.keys().next().cloned() {
                let _ = self.entries.remove(&first);
            }
        }
        self.entries.insert(key, clamped);
    }

    /// Resets stored zoom for `url_or_host` back to default.
    pub fn reset(&mut self, url_or_host: &str) {
        let key = normalize_domain_key(url_or_host);
        let _ = self.entries.remove(&key);
    }

    /// Number of domains with custom zoom overrides.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if no overrides exist.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Serializes to TSV.
    pub fn serialize(&self) -> String {
        let mut keys: Vec<&String> = self.entries.keys().collect();
        keys.sort();
        let mut out = String::from("HELIX_SITE_ZOOM_V1\n");
        for k in keys {
            out.push_str(&escape_field(k));
            out.push('\t');
            out.push_str(&self.entries[k].to_string());
            out.push('\n');
        }
        out
    }

    /// Parses from TSV.
    pub fn deserialize(raw: &str) -> Self {
        let mut store = Self::new();
        for line in raw.lines() {
            if line.is_empty() || line == "HELIX_SITE_ZOOM_V1" {
                continue;
            }
            if let Some((k, v)) = line.split_once('\t') {
                if let Ok(pct) = v.trim().parse::<u16>() {
                    store.set(&unescape_field(k), pct);
                }
            }
        }
        store
    }

    /// Saves atomically unless `private_mode` is `true`.
    pub fn save_to_file(&self, path: &Path, private_mode: bool) -> Result<bool, String> {
        if private_mode {
            return Ok(false);
        }
        atomic_write_text(path, &self.serialize())?;
        Ok(true)
    }

    /// Loads from file.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        Ok(Self::deserialize(&read_bounded(path)?))
    }
}

/// Site permission categories managed by Helix.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PermissionKind {
    /// Popup windows (`window.open`).
    Popups,
    /// Desktop notifications.
    Notifications,
    /// Async clipboard read/write.
    Clipboard,
    /// Media autoplay with sound.
    Autoplay,
    /// Geolocation API.
    Geolocation,
}

impl PermissionKind {
    /// All categories in display order.
    pub const ALL: [Self; 5] = [
        Self::Popups,
        Self::Notifications,
        Self::Clipboard,
        Self::Autoplay,
        Self::Geolocation,
    ];

    /// Stable persistence label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Popups => "popups",
            Self::Notifications => "notifications",
            Self::Clipboard => "clipboard",
            Self::Autoplay => "autoplay",
            Self::Geolocation => "geolocation",
        }
    }

    /// Parses a persisted label.
    pub fn from_label(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "popups" => Some(Self::Popups),
            "notifications" => Some(Self::Notifications),
            "clipboard" => Some(Self::Clipboard),
            "autoplay" => Some(Self::Autoplay),
            "geolocation" => Some(Self::Geolocation),
            _ => None,
        }
    }

    /// Safe default policy for an unseen domain (always `Ask` or `Deny`, never `Allow`).
    pub const fn default_decision(self) -> PermissionDecision {
        match self {
            Self::Popups | Self::Autoplay => PermissionDecision::Deny,
            Self::Notifications | Self::Clipboard | Self::Geolocation => PermissionDecision::Ask,
        }
    }
}

/// Per-origin decision for a site permission.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum PermissionDecision {
    /// Prompt or fall back to safe refusal when no prompt UI is active.
    #[default]
    Ask,
    /// Explicitly allowed by user.
    Allow,
    /// Explicitly denied.
    Deny,
}

impl PermissionDecision {
    /// Stable label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }

    /// Parses a persisted label.
    pub fn from_label(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "allow" => Self::Allow,
            "deny" => Self::Deny,
            _ => Self::Ask,
        }
    }
}

/// Per-domain site permissions store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SitePermissionsStore {
    rules: HashMap<(String, PermissionKind), PermissionDecision>,
}

impl SitePermissionsStore {
    /// Creates an empty store.
    pub fn new() -> Self {
        Self {
            rules: HashMap::new(),
        }
    }

    /// Resolves effective permission decision for `url_or_host` and `kind`.
    pub fn get(&self, url_or_host: &str, kind: PermissionKind) -> PermissionDecision {
        let key = normalize_domain_key(url_or_host);
        if key.is_empty() {
            return PermissionDecision::Deny;
        }
        self.rules
            .get(&(key, kind))
            .copied()
            .unwrap_or_else(|| kind.default_decision())
    }

    /// Stores an explicit decision for `url_or_host` and `kind`.
    pub fn set(&mut self, url_or_host: &str, kind: PermissionKind, decision: PermissionDecision) {
        let key = normalize_domain_key(url_or_host);
        if key.is_empty() {
            return;
        }
        if decision == kind.default_decision() {
            let _ = self.rules.remove(&(key, kind));
            return;
        }
        if self.rules.len() >= MAX_PERMISSION_DOMAINS * 5 {
            if let Some(first) = self.rules.keys().next().cloned() {
                let _ = self.rules.remove(&first);
            }
        }
        self.rules.insert((key, kind), decision);
    }

    /// Clears all overrides for `url_or_host`.
    pub fn reset_site(&mut self, url_or_host: &str) {
        let key = normalize_domain_key(url_or_host);
        self.rules.retain(|(d, _), _| d != &key);
    }

    /// Serializes to TSV.
    pub fn serialize(&self) -> String {
        let mut out = String::from("HELIX_PERMISSIONS_V1\n");
        let mut rows: Vec<_> = self.rules.iter().collect();
        rows.sort_by(|a, b| a.0 .0.cmp(&b.0 .0).then(a.0 .1.label().cmp(b.0 .1.label())));
        for ((domain, kind), dec) in rows {
            out.push_str(&escape_field(domain));
            out.push('\t');
            out.push_str(kind.label());
            out.push('\t');
            out.push_str(dec.label());
            out.push('\n');
        }
        out
    }

    /// Parses from TSV.
    pub fn deserialize(raw: &str) -> Self {
        let mut store = Self::new();
        for line in raw.lines() {
            if line.is_empty() || line == "HELIX_PERMISSIONS_V1" {
                continue;
            }
            let parts: Vec<&str> = line.splitn(3, '\t').collect();
            if parts.len() != 3 {
                continue;
            }
            if let Some(kind) = PermissionKind::from_label(parts[1]) {
                store.set(
                    &unescape_field(parts[0]),
                    kind,
                    PermissionDecision::from_label(parts[2]),
                );
            }
        }
        store
    }

    /// Saves atomically unless `private_mode` is `true`.
    pub fn save_to_file(&self, path: &Path, private_mode: bool) -> Result<bool, String> {
        if private_mode {
            return Ok(false);
        }
        atomic_write_text(path, &self.serialize())?;
        Ok(true)
    }

    /// Loads from file.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        Ok(Self::deserialize(&read_bounded(path)?))
    }
}

/// Cumulative Brave-style Shields statistics displayed on the New Tab Page.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ShieldsLifetimeStats {
    /// Total ads & trackers blocked across sessions.
    pub total_blocked: u64,
    /// Estimated bandwidth saved in bytes (conservative 45 KiB average per blocked resource).
    pub est_bytes_saved: u64,
    /// Estimated page-load time saved in milliseconds (50 ms average per blocked request).
    pub est_time_saved_ms: u64,
}

impl ShieldsLifetimeStats {
    /// Records `count` newly blocked ad/tracker requests.
    pub fn record_blocked(&mut self, count: u64) {
        self.total_blocked = self.total_blocked.saturating_add(count);
        self.est_bytes_saved = self
            .est_bytes_saved
            .saturating_add(count.saturating_mul(45 * 1024));
        self.est_time_saved_ms = self
            .est_time_saved_ms
            .saturating_add(count.saturating_mul(50));
    }

    /// Serializes to key=value text.
    pub fn serialize(&self) -> String {
        format!(
            "HELIX_SHIELDS_STATS_V1\ntotal_blocked={}\nest_bytes_saved={}\nest_time_saved_ms={}\n",
            self.total_blocked, self.est_bytes_saved, self.est_time_saved_ms
        )
    }

    /// Parses from key=value text.
    pub fn deserialize(raw: &str) -> Self {
        let mut s = Self::default();
        for line in raw.lines() {
            if let Some((k, v)) = line.split_once('=') {
                if let Ok(n) = v.trim().parse::<u64>() {
                    match k.trim() {
                        "total_blocked" => s.total_blocked = n,
                        "est_bytes_saved" => s.est_bytes_saved = n,
                        "est_time_saved_ms" => s.est_time_saved_ms = n,
                        _ => {}
                    }
                }
            }
        }
        s
    }

    /// Saves atomically unless `private_mode` is `true`.
    pub fn save_to_file(&self, path: &Path, private_mode: bool) -> Result<bool, String> {
        if private_mode {
            return Ok(false);
        }
        atomic_write_text(path, &self.serialize())?;
        Ok(true)
    }

    /// Loads from file.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        Ok(Self::deserialize(&read_bounded(path)?))
    }
}
