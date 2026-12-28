//! Persistent user profile storage for Helix Browser (`#![forbid(unsafe_code)]`, zero new deps).
//!
//! Stores bookmarks, bounded browsing history, download records, browser settings, and session
//! snapshots using a strict tab-escaped line format with atomic temp-file + rename commits.
//! When `private_mode == true`, all disk writes are completely skipped.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::chrome::{resolve_omnibox_with_search_base, NEW_TAB_URL};
use crate::types::{ServoShellConfig, ServoTab};

/// Maximum entries retained in [`HistoryStore`].
pub const MAX_HISTORY_ENTRIES: usize = 1_000;
/// Maximum entries retained in [`BookmarksStore`].
pub const MAX_BOOKMARKS: usize = 2_000;
/// Maximum entries retained in [`DownloadsStore`].
pub const MAX_DOWNLOADS: usize = 500;
/// Maximum open tabs persisted in [`SessionSnapshot`].
pub const MAX_SESSION_TABS: usize = 100;
/// Maximum bytes allowed for a single serialized store file (8 MiB).
pub const MAX_STORE_FILE_BYTES: usize = 8 * 1024 * 1024;
/// Minimum allowed page zoom percentage.
pub const MIN_ZOOM_PCT: u16 = 50;
/// Maximum allowed page zoom percentage.
pub const MAX_ZOOM_PCT: u16 = 300;
/// Default page zoom percentage.
pub const DEFAULT_ZOOM_PCT: u16 = 100;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Current Unix epoch timestamp in milliseconds (returns `0` if clock precedes epoch).
fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Escapes `\`, `\t`, `\n`, and `\r` so fields stay safely single-line TSV.
pub fn escape_field(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out
}

/// Reverses [`escape_field`] in a single safe pass.
pub fn unescape_field(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') | None => out.push('\\'),
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Writes `content` atomically to `path` via sibling `.tmp` + `sync_all()` + `rename()`.
///
/// # Errors
/// Returns an error string if the payload exceeds [`MAX_STORE_FILE_BYTES`] or any I/O fails.
pub fn atomic_write_text(path: &Path, content: &str) -> Result<(), String> {
    if content.len() > MAX_STORE_FILE_BYTES {
        return Err(format!(
            "store payload exceeds limit ({} > {MAX_STORE_FILE_BYTES} bytes)",
            content.len()
        ));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
        }
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("store.tsv");
    let tmp_path = path.with_file_name(format!("{file_name}.{}.{seq}.tmp", std::process::id()));

    let write_res = (|| -> Result<(), String> {
        let mut f = File::create(&tmp_path).map_err(|e| format!("create tmp: {e}"))?;
        f.write_all(content.as_bytes())
            .map_err(|e| format!("write tmp: {e}"))?;
        f.sync_all().map_err(|e| format!("sync tmp: {e}"))?;
        drop(f);
        fs::rename(&tmp_path, path).map_err(|e| format!("rename tmp: {e}"))?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

/// Reads a UTF-8 store file if its size is within [`MAX_STORE_FILE_BYTES`].
///
/// # Errors
/// Returns an error string if the file is missing, oversized, or unreadable.
fn read_bounded_text(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| format!("metadata: {e}"))?;
    let max_u64 = u64::try_from(MAX_STORE_FILE_BYTES).unwrap_or(u64::MAX);
    if meta.len() > max_u64 {
        return Err(format!(
            "store file exceeds limit ({} > {MAX_STORE_FILE_BYTES} bytes)",
            meta.len()
        ));
    }
    fs::read_to_string(path).map_err(|e| format!("read: {e}"))
}

/// Configurable omnibox search engines.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SearchEngine {
    /// Brave Search.
    Brave,
    /// `DuckDuckGo` privacy-first search.
    #[default]
    DuckDuckGo,
    /// Google Search.
    Google,
    /// Microsoft Bing.
    Bing,
    /// Startpage private Google proxy.
    Startpage,
}

impl SearchEngine {
    /// All supported search engines in display order.
    pub const fn all() -> &'static [Self] {
        &[
            Self::Brave,
            Self::DuckDuckGo,
            Self::Google,
            Self::Bing,
            Self::Startpage,
        ]
    }

    /// Stable human-readable label used in settings persistence and UI.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Brave => "brave",
            Self::DuckDuckGo => "duckduckgo",
            Self::Google => "google",
            Self::Bing => "bing",
            Self::Startpage => "startpage",
        }
    }

    /// Display name shown in menus and settings.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Brave => "Brave Search",
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Google => "Google",
            Self::Bing => "Bing",
            Self::Startpage => "Startpage",
        }
    }

    /// Parses a persisted label (case-insensitive), falling back to [`Self::DuckDuckGo`].
    pub fn from_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "brave" => Self::Brave,
            "google" => Self::Google,
            "bing" => Self::Bing,
            "startpage" => Self::Startpage,
            _ => Self::DuckDuckGo,
        }
    }

    /// Query URL prefix ending in `q=` (or `query=`).
    pub const fn url_prefix(self) -> &'static str {
        match self {
            Self::Brave => "https://search.brave.com/search?q=",
            Self::DuckDuckGo => "https://duckduckgo.com/?q=",
            Self::Google => "https://www.google.com/search?q=",
            Self::Bing => "https://www.bing.com/search?q=",
            Self::Startpage => "https://www.startpage.com/sp/search?query=",
        }
    }

    /// Builds a percent-encoded search URL for `query`.
    pub fn search_url(self, query: &str) -> String {
        resolve_omnibox_with_search_base(query, self.url_prefix())
    }
}

/// One saved bookmark entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookmarkEntry {
    /// Target URL.
    pub url: String,
    /// Display title.
    pub title: String,
    /// Optional folder name (empty string = root bookmarks bar).
    pub folder: String,
    /// Creation timestamp (Unix epoch ms).
    pub added_epoch_ms: u64,
}

/// Persistent bookmark collection with V2 folder support and V1 migration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookmarksStore {
    entries: Vec<BookmarkEntry>,
}

impl BookmarksStore {
    /// Creates an empty bookmark store.
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Adds a bookmark to the root folder if not already present. Returns `true` if inserted.
    pub fn add(&mut self, url: &str, title: &str) -> bool {
        self.add_in_folder(url, title, "")
    }

    /// Adds a bookmark inside `folder` if not already present.
    pub fn add_in_folder(&mut self, url: &str, title: &str, folder: &str) -> bool {
        self.add_with_meta(url, title, folder, now_epoch_ms())
    }

    /// Adds a bookmark with explicit folder and creation timestamp.
    pub fn add_with_meta(
        &mut self,
        url: &str,
        title: &str,
        folder: &str,
        added_epoch_ms: u64,
    ) -> bool {
        let trimmed_url = url.trim();
        if trimmed_url.is_empty() || self.is_bookmarked(trimmed_url) {
            return false;
        }
        if self.entries.len() >= MAX_BOOKMARKS {
            let _ = self.entries.remove(0);
        }
        let clean_title = if title.trim().is_empty() {
            trimmed_url.to_owned()
        } else {
            title.trim().to_owned()
        };
        let clean_folder: String = folder.trim().chars().take(64).collect();
        self.entries.push(BookmarkEntry {
            url: trimmed_url.to_owned(),
            title: clean_title,
            folder: clean_folder,
            added_epoch_ms,
        });
        true
    }

    /// Edits the title and folder of the bookmark matching `url`. Returns `true` if updated.
    pub fn edit(&mut self, url: &str, new_title: &str, new_folder: &str) -> bool {
        let trimmed = url.trim();
        let Some(entry) = self.entries.iter_mut().find(|b| b.url == trimmed) else {
            return false;
        };
        if !new_title.trim().is_empty() {
            new_title.trim().clone_into(&mut entry.title);
        }
        entry.folder = new_folder.trim().chars().take(64).collect();
        true
    }

    /// Moves a bookmark matching `url` into `folder`.
    pub fn move_to_folder(&mut self, url: &str, folder: &str) -> bool {
        let trimmed = url.trim();
        let Some(entry) = self.entries.iter_mut().find(|b| b.url == trimmed) else {
            return false;
        };
        entry.folder = folder.trim().chars().take(64).collect();
        true
    }

    /// Returns unique folder names in encounter order (always includes `""` if root items exist).
    pub fn folders(&self) -> Vec<String> {
        let mut out = Vec::new();
        for b in &self.entries {
            if !out.contains(&b.folder) {
                out.push(b.folder.clone());
            }
        }
        out
    }

    /// Returns all bookmarks belonging to `folder`.
    pub fn list_in_folder(&self, folder: &str) -> Vec<&BookmarkEntry> {
        self.entries.iter().filter(|b| b.folder == folder).collect()
    }

    /// Removes the bookmark matching `url`. Returns `true` if removed.
    pub fn remove(&mut self, url: &str) -> bool {
        let trimmed = url.trim();
        let before = self.entries.len();
        self.entries.retain(|b| b.url != trimmed);
        self.entries.len() != before
    }

    /// Toggles bookmark state for `url`. Returns `true` if now bookmarked.
    pub fn toggle(&mut self, url: &str, title: &str) -> bool {
        if self.is_bookmarked(url) {
            self.remove(url);
            false
        } else {
            self.add(url, title)
        }
    }

    /// Returns `true` if `url` is currently bookmarked.
    pub fn is_bookmarked(&self, url: &str) -> bool {
        let trimmed = url.trim();
        self.entries.iter().any(|b| b.url == trimmed)
    }

    /// All saved bookmarks in insertion order.
    pub fn list(&self) -> &[BookmarkEntry] {
        &self.entries
    }

    /// Number of saved bookmarks.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if no bookmarks are saved.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Removes all bookmarks.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Serializes bookmarks to bounded V2 TSV text (with folder column).
    pub fn serialize(&self) -> String {
        let mut out = String::from("HELIX_BOOKMARKS_V2\n");
        for b in &self.entries {
            out.push_str(&escape_field(&b.url));
            out.push('\t');
            out.push_str(&escape_field(&b.title));
            out.push('\t');
            out.push_str(&b.added_epoch_ms.to_string());
            out.push('\t');
            out.push_str(&escape_field(&b.folder));
            out.push('\n');
        }
        out
    }

    /// Parses bookmarks from V2 or legacy V1 TSV text.
    pub fn deserialize(raw: &str) -> Self {
        let mut store = Self::new();
        for line in raw.lines() {
            if line.is_empty() || line == "HELIX_BOOKMARKS_V1" || line == "HELIX_BOOKMARKS_V2" {
                continue;
            }
            let parts: Vec<&str> = line.splitn(4, '\t').collect();
            if parts.len() < 3 {
                continue;
            }
            let url = unescape_field(parts[0]);
            if url.trim().is_empty() || store.is_bookmarked(&url) {
                continue;
            }
            let title = unescape_field(parts[1]);
            let added_epoch_ms = parts[2].parse::<u64>().unwrap_or(0);
            let folder = parts.get(3).map_or_else(String::new, |f| unescape_field(f));
            if store.entries.len() < MAX_BOOKMARKS {
                store.entries.push(BookmarkEntry {
                    url,
                    title,
                    folder,
                    added_epoch_ms,
                });
            }
        }
        store
    }

    /// Persists bookmarks atomically unless `private_mode` is `true`.
    ///
    /// Returns `Ok(false)` without touching disk in private mode.
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_to_file(&self, path: &Path, private_mode: bool) -> Result<bool, String> {
        if private_mode {
            return Ok(false);
        }
        atomic_write_text(path, &self.serialize())?;
        Ok(true)
    }

    /// Loads bookmarks from `path`.
    ///
    /// # Errors
    /// Returns an error string if the file cannot be read or exceeds bounds.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let text = read_bounded_text(path)?;
        Ok(Self::deserialize(&text))
    }
}

/// One browsing history visit record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    /// Visited URL.
    pub url: String,
    /// Document title at visit time.
    pub title: String,
    /// Visit timestamp (Unix epoch ms).
    pub visited_epoch_ms: u64,
}

/// Bounded persistent browsing history store (max [`MAX_HISTORY_ENTRIES`] items).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryStore {
    entries: Vec<HistoryEntry>,
}

impl HistoryStore {
    /// Creates an empty history store.
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Records a visit unless `private_mode == true` or `url` is blank/`helix://newtab`.
    pub fn record_visit(&mut self, url: &str, title: &str, private_mode: bool) {
        if private_mode {
            return;
        }
        let trimmed = url.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(NEW_TAB_URL) {
            return;
        }
        let clean_title = if title.trim().is_empty() {
            trimmed.to_owned()
        } else {
            title.trim().to_owned()
        };
        self.entries.push(HistoryEntry {
            url: trimmed.to_owned(),
            title: clean_title,
            visited_epoch_ms: now_epoch_ms(),
        });
        if self.entries.len() > MAX_HISTORY_ENTRIES {
            let overflow = self.entries.len() - MAX_HISTORY_ENTRIES;
            self.entries.drain(0..overflow);
        }
    }

    /// Case-insensitive search across URL and title, returned newest-first.
    pub fn search(&self, query: &str) -> Vec<&HistoryEntry> {
        let needle = query.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .rev()
            .filter(|e| {
                needle.is_empty()
                    || e.url.to_ascii_lowercase().contains(&needle)
                    || e.title.to_ascii_lowercase().contains(&needle)
            })
            .collect()
    }

    /// Deletes a single history entry by its slice index. Returns `true` if removed.
    pub fn remove_at(&mut self, index: usize) -> bool {
        if index < self.entries.len() {
            let _ = self.entries.remove(index);
            return true;
        }
        false
    }

    /// Purges all entries visited at or after `cutoff_epoch_ms` (`0` clears everything).
    pub fn purge_since(&mut self, cutoff_epoch_ms: u64) -> usize {
        let before = self.entries.len();
        if cutoff_epoch_ms == 0 {
            self.entries.clear();
        } else {
            self.entries
                .retain(|e| e.visited_epoch_ms < cutoff_epoch_ms);
        }
        before.saturating_sub(self.entries.len())
    }

    /// Returns history entries grouped by coarse age bucket (newest first):
    /// `("Today", ...)`, `("Yesterday", ...)`, `("Last 7 days", ...)`, `("Older", ...)`.
    pub fn group_by_day(&self, now_ms: u64) -> Vec<(&'static str, Vec<(usize, &HistoryEntry)>)> {
        const DAY_MS: u64 = 86_400_000;
        let mut today = Vec::new();
        let mut yesterday = Vec::new();
        let mut week = Vec::new();
        let mut older = Vec::new();
        for (idx, e) in self.entries.iter().enumerate().rev() {
            let age = now_ms.saturating_sub(e.visited_epoch_ms);
            if age < DAY_MS {
                today.push((idx, e));
            } else if age < DAY_MS * 2 {
                yesterday.push((idx, e));
            } else if age < DAY_MS * 7 {
                week.push((idx, e));
            } else {
                older.push((idx, e));
            }
        }
        let mut out = Vec::new();
        if !today.is_empty() {
            out.push(("Today", today));
        }
        if !yesterday.is_empty() {
            out.push(("Yesterday", yesterday));
        }
        if !week.is_empty() {
            out.push(("Last 7 days", week));
        }
        if !older.is_empty() {
            out.push(("Older", older));
        }
        out
    }

    /// Clears all recorded history entries.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Ordered slice of recorded visits (oldest to newest).
    pub fn list(&self) -> &[HistoryEntry] {
        &self.entries
    }

    /// Number of recorded visits.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if history is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Serializes history to bounded TSV text.
    pub fn serialize(&self) -> String {
        let mut out = String::from("HELIX_HISTORY_V1\n");
        for e in &self.entries {
            out.push_str(&escape_field(&e.url));
            out.push('\t');
            out.push_str(&escape_field(&e.title));
            out.push('\t');
            out.push_str(&e.visited_epoch_ms.to_string());
            out.push('\n');
        }
        out
    }

    /// Parses history from TSV text, preserving [`MAX_HISTORY_ENTRIES`].
    pub fn deserialize(raw: &str) -> Self {
        let mut store = Self::new();
        for line in raw.lines() {
            if line.is_empty() || line == "HELIX_HISTORY_V1" {
                continue;
            }
            let mut parts = line.splitn(3, '\t');
            let (Some(url_raw), Some(title_raw), Some(ts_raw)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let url = unescape_field(url_raw);
            if url.trim().is_empty() {
                continue;
            }
            let title = unescape_field(title_raw);
            let visited_epoch_ms = ts_raw.parse::<u64>().unwrap_or(0);
            store.entries.push(HistoryEntry {
                url,
                title,
                visited_epoch_ms,
            });
        }
        if store.entries.len() > MAX_HISTORY_ENTRIES {
            let overflow = store.entries.len() - MAX_HISTORY_ENTRIES;
            store.entries.drain(0..overflow);
        }
        store
    }

    /// Persists history atomically unless `private_mode` is `true`.
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_to_file(&self, path: &Path, private_mode: bool) -> Result<bool, String> {
        if private_mode {
            return Ok(false);
        }
        atomic_write_text(path, &self.serialize())?;
        Ok(true)
    }

    /// Loads history from `path`.
    ///
    /// # Errors
    /// Returns an error string if the file cannot be read or exceeds bounds.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let text = read_bounded_text(path)?;
        Ok(Self::deserialize(&text))
    }
}

/// Lifecycle state of a tracked download item.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DownloadState {
    /// Download currently in progress.
    Active,
    /// Download completed cleanly.
    Completed,
    /// Download cancelled by user.
    Cancelled,
    /// Download failed due to network or I/O error.
    Failed,
}

impl DownloadState {
    /// Stable label for serialization and UI.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }

    /// Parses a persisted state label.
    pub fn from_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "active" => Self::Active,
            "completed" => Self::Completed,
            "cancelled" => Self::Cancelled,
            _ => Self::Failed,
        }
    }
}

/// Tracked download record metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadItem {
    /// Monotonic download identifier.
    pub id: u64,
    /// Source URL.
    pub url: String,
    /// Sanitized file name.
    pub filename: String,
    /// Destination path on disk.
    pub dest_path: PathBuf,
    /// Bytes received so far.
    pub bytes_received: u64,
    /// Expected total bytes when reported by server.
    pub total_bytes: Option<u64>,
    /// Current download state.
    pub state: DownloadState,
    /// True when the filename carries a potentially dangerous executable/script extension.
    pub dangerous_warning: bool,
}

/// Bounded persistent download history store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadsStore {
    next_id: u64,
    items: Vec<DownloadItem>,
}

impl Default for DownloadsStore {
    fn default() -> Self {
        Self::new()
    }
}

impl DownloadsStore {
    /// Creates an empty downloads store.
    pub const fn new() -> Self {
        Self {
            next_id: 1,
            items: Vec::new(),
        }
    }

    /// Records a new active download and returns its monotonic ID.
    pub fn record_download(
        &mut self,
        url: &str,
        filename: &str,
        dest_path: PathBuf,
        total_bytes: Option<u64>,
        dangerous_warning: bool,
    ) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        if self.items.len() >= MAX_DOWNLOADS {
            if let Some(idx) = self
                .items
                .iter()
                .position(|i| i.state != DownloadState::Active)
            {
                let _ = self.items.remove(idx);
            } else {
                let _ = self.items.remove(0);
            }
        }
        self.items.push(DownloadItem {
            id,
            url: url.trim().to_owned(),
            filename: filename.trim().to_owned(),
            dest_path,
            bytes_received: 0,
            total_bytes,
            state: DownloadState::Active,
            dangerous_warning,
        });
        id
    }

    /// Updates byte counts and state for download `id`.
    pub fn update_progress(
        &mut self,
        id: u64,
        bytes_received: u64,
        total_bytes: Option<u64>,
        state: DownloadState,
    ) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return false;
        };
        item.bytes_received = bytes_received;
        if total_bytes.is_some() {
            item.total_bytes = total_bytes;
        }
        item.state = state;
        true
    }

    /// Marks an active download as cancelled.
    pub fn cancel(&mut self, id: u64) -> bool {
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return false;
        };
        if item.state != DownloadState::Active {
            return false;
        }
        item.state = DownloadState::Cancelled;
        true
    }

    /// Removes download record `id`.
    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.id != id);
        self.items.len() != before
    }

    /// Looks up a download item by `id`.
    pub fn get(&self, id: u64) -> Option<&DownloadItem> {
        self.items.iter().find(|i| i.id == id)
    }

    /// All tracked download records.
    pub fn list(&self) -> &[DownloadItem] {
        &self.items
    }

    /// Number of tracked downloads.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// True if no downloads are tracked.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Removes all download records.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Serializes download records to bounded TSV text.
    pub fn serialize(&self) -> String {
        let mut out = String::from("HELIX_DOWNLOADS_V1\n");
        for i in &self.items {
            let total = i
                .total_bytes
                .map_or_else(|| String::from("none"), |v| v.to_string());
            let warn = if i.dangerous_warning { "1" } else { "0" };
            out.push_str(&i.id.to_string());
            out.push('\t');
            out.push_str(&escape_field(&i.url));
            out.push('\t');
            out.push_str(&escape_field(&i.filename));
            out.push('\t');
            out.push_str(&escape_field(&i.dest_path.to_string_lossy()));
            out.push('\t');
            out.push_str(&i.bytes_received.to_string());
            out.push('\t');
            out.push_str(&total);
            out.push('\t');
            out.push_str(i.state.label());
            out.push('\t');
            out.push_str(warn);
            out.push('\n');
        }
        out
    }

    /// Parses download records from TSV text.
    pub fn deserialize(raw: &str) -> Self {
        let mut store = Self::new();
        for line in raw.lines() {
            if line.is_empty() || line == "HELIX_DOWNLOADS_V1" {
                continue;
            }
            let parts: Vec<&str> = line.splitn(8, '\t').collect();
            if parts.len() != 8 {
                continue;
            }
            let Ok(id) = parts[0].parse::<u64>() else {
                continue;
            };
            let url = unescape_field(parts[1]);
            let filename = unescape_field(parts[2]);
            let dest_path = PathBuf::from(unescape_field(parts[3]));
            let bytes_received = parts[4].parse::<u64>().unwrap_or(0);
            let total_bytes = if parts[5] == "none" {
                None
            } else {
                parts[5].parse::<u64>().ok()
            };
            let state = DownloadState::from_label(parts[6]);
            let dangerous_warning = parts[7] == "1";
            store.next_id = store.next_id.max(id.saturating_add(1));
            if store.items.len() < MAX_DOWNLOADS {
                store.items.push(DownloadItem {
                    id,
                    url,
                    filename,
                    dest_path,
                    bytes_received,
                    total_bytes,
                    state,
                    dangerous_warning,
                });
            }
        }
        store
    }

    /// Persists download records atomically unless `private_mode` is `true`.
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_to_file(&self, path: &Path, private_mode: bool) -> Result<bool, String> {
        if private_mode {
            return Ok(false);
        }
        atomic_write_text(path, &self.serialize())?;
        Ok(true)
    }

    /// Loads download records from `path`.
    ///
    /// # Errors
    /// Returns an error string if the file cannot be read or exceeds bounds.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let text = read_bounded_text(path)?;
        Ok(Self::deserialize(&text))
    }
}

/// Chrome appearance preference. System follows the current window theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Appearance {
    /// Follow Windows.
    #[default]
    System,
    /// Always dark.
    Dark,
    /// Always light.
    Light,
}

/// User-configurable browser settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserSettings {
    /// Preferred browser chrome palette.
    pub theme: Appearance,
    /// Show the bookmarks shelf at startup.
    pub bookmarks_bar: bool,
    /// Active omnibox search engine.
    pub search_engine: SearchEngine,
    /// Page zoom percentage clamped to `50..=300`.
    pub zoom_pct: u16,
    /// Default homepage URL.
    pub homepage: String,
    /// Whether to restore previous non-private tabs on launch.
    pub restore_session: bool,
    /// Default download directory.
    pub download_dir: PathBuf,
    /// Enable Brave-style Memory Saver background tab discarding (default `true`).
    pub memory_saver_enabled: bool,
    /// Idle seconds before Memory Saver discards an eligible background tab (default `300`).
    pub memory_saver_idle_secs: u64,
    /// Total process-tree Private Bytes threshold (MiB) triggering aggressive discarding on 8 GB hosts.
    pub memory_saver_threshold_mb: u64,
    /// Opt-in encrypted Password Vault (default `false` — never stores credentials unless enabled).
    pub password_manager_enabled: bool,
    /// Opt-in read-only HTTPS update checker (default `false` — never phones home unless enabled).
    pub check_updates_opt_in: bool,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            theme: Appearance::System,
            bookmarks_bar: false,
            search_engine: SearchEngine::DuckDuckGo,
            zoom_pct: DEFAULT_ZOOM_PCT,
            homepage: String::from(NEW_TAB_URL),
            restore_session: true,
            download_dir: default_download_dir(),
            memory_saver_enabled: true,
            memory_saver_idle_secs: 180,
            memory_saver_threshold_mb: 1024,
            password_manager_enabled: false,
            check_updates_opt_in: false,
        }
    }
}

impl BrowserSettings {
    /// Clamps and updates `zoom_pct` into `50..=300`.
    pub fn set_zoom_pct(&mut self, pct: u16) -> u16 {
        self.zoom_pct = pct.clamp(MIN_ZOOM_PCT, MAX_ZOOM_PCT);
        self.zoom_pct
    }

    /// Steps zoom up along standard browser increments (max `300%`).
    pub fn zoom_in(&mut self) -> u16 {
        const STEPS: &[u16] = &[50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300];
        let next = STEPS
            .iter()
            .copied()
            .find(|&s| s > self.zoom_pct)
            .unwrap_or(MAX_ZOOM_PCT);
        self.zoom_pct = next;
        next
    }

    /// Steps zoom down along standard browser increments (min `50%`).
    pub fn zoom_out(&mut self) -> u16 {
        const STEPS: &[u16] = &[50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300];
        let prev = STEPS
            .iter()
            .rev()
            .copied()
            .find(|&s| s < self.zoom_pct)
            .unwrap_or(MIN_ZOOM_PCT);
        self.zoom_pct = prev;
        prev
    }

    /// Resets zoom percentage back to `100%`.
    pub fn reset_zoom(&mut self) -> u16 {
        self.zoom_pct = DEFAULT_ZOOM_PCT;
        DEFAULT_ZOOM_PCT
    }

    /// Returns the floating-point zoom factor corresponding to `zoom_pct`.
    pub fn zoom_factor(&self) -> f32 {
        f32::from(self.zoom_pct.clamp(MIN_ZOOM_PCT, MAX_ZOOM_PCT)) / 100.0
    }

    /// Serializes settings to bounded `key=value` text.
    pub fn serialize(&self) -> String {
        let restore = if self.restore_session {
            "true"
        } else {
            "false"
        };
        format!(
            "HELIX_SETTINGS_V1\ntheme={:?}\nbookmarks_bar={}\nsearch_engine={}\nzoom_pct={}\nhomepage={}\nrestore_session={restore}\ndownload_dir={}\nmemory_saver_enabled={}\nmemory_saver_idle_secs={}\nmemory_saver_threshold_mb={}\npassword_manager_enabled={}\ncheck_updates_opt_in={}\n",
            self.theme, self.bookmarks_bar, escape_field(self.search_engine.label()),
            self.zoom_pct.clamp(MIN_ZOOM_PCT, MAX_ZOOM_PCT),
            escape_field(&self.homepage),
            escape_field(&self.download_dir.to_string_lossy()),
            self.memory_saver_enabled,
            self.memory_saver_idle_secs.clamp(30, 86_400),
            self.memory_saver_threshold_mb.clamp(256, 32_768),
            self.password_manager_enabled,
            self.check_updates_opt_in,
        )
    }

    /// Parses settings from `key=value` text, clamping invalid values safely.
    pub fn deserialize(raw: &str) -> Self {
        let mut settings = Self::default();
        for line in raw.lines() {
            if line.is_empty() || line == "HELIX_SETTINGS_V1" {
                continue;
            }
            let Some((key, val_raw)) = line.split_once('=') else {
                continue;
            };
            let val = unescape_field(val_raw);
            match key.trim() {
                "theme" => {
                    settings.theme = match val.as_str() {
                        "Dark" => Appearance::Dark,
                        "Light" => Appearance::Light,
                        _ => Appearance::System,
                    }
                }
                "bookmarks_bar" => settings.bookmarks_bar = val == "true",
                "search_engine" => settings.search_engine = SearchEngine::from_label(&val),
                "zoom_pct" => {
                    if let Ok(pct) = val.trim().parse::<u16>() {
                        settings.set_zoom_pct(pct);
                    }
                }
                "homepage" if !val.trim().is_empty() => {
                    val.trim().clone_into(&mut settings.homepage);
                }
                "restore_session" => {
                    settings.restore_session = val.trim().eq_ignore_ascii_case("true");
                }
                "download_dir" if !val.trim().is_empty() => {
                    settings.download_dir = PathBuf::from(val.trim());
                }
                "memory_saver_enabled" => {
                    settings.memory_saver_enabled = val.trim().eq_ignore_ascii_case("true");
                }
                "memory_saver_idle_secs" => {
                    if let Ok(n) = val.trim().parse::<u64>() {
                        settings.memory_saver_idle_secs = n.clamp(30, 86_400);
                    }
                }
                "memory_saver_threshold_mb" => {
                    if let Ok(n) = val.trim().parse::<u64>() {
                        settings.memory_saver_threshold_mb = n.clamp(256, 32_768);
                    }
                }
                "password_manager_enabled" => {
                    settings.password_manager_enabled = val.trim().eq_ignore_ascii_case("true");
                }
                "check_updates_opt_in" => {
                    settings.check_updates_opt_in = val.trim().eq_ignore_ascii_case("true");
                }
                _ => {}
            }
        }
        settings
    }

    /// Persists settings atomically unless `private_mode` is `true`.
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_to_file(&self, path: &Path, private_mode: bool) -> Result<bool, String> {
        if private_mode {
            return Ok(false);
        }
        atomic_write_text(path, &self.serialize())?;
        Ok(true)
    }

    /// Loads settings from `path`.
    ///
    /// # Errors
    /// Returns an error string if the file cannot be read or exceeds bounds.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let text = read_bounded_text(path)?;
        Ok(Self::deserialize(&text))
    }
}

/// Snapshot of non-private open tabs for session restore.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionSnapshot {
    /// Open tab URLs (private tabs excluded).
    pub urls: Vec<String>,
    /// Optional pinned flag aligned with `urls`.
    pub pinned: Vec<bool>,
    /// Optional tab group id aligned with `urls`.
    pub group_ids: Vec<Option<u64>>,
    /// Active tab index within `urls`.
    pub active_index: usize,
}

impl SessionSnapshot {
    /// Builds a snapshot from live tabs while strictly excluding private tabs.
    pub fn from_tabs(tabs: &[ServoTab], active_index: usize) -> Self {
        let mut urls = Vec::new();
        let mut pinned = Vec::new();
        let mut group_ids = Vec::new();
        let mut mapped_active = 0_usize;
        let mut found_active = false;
        for (i, tab) in tabs.iter().enumerate() {
            if tab.is_private || tab.destroyed {
                continue;
            }
            if urls.len() >= MAX_SESSION_TABS {
                break;
            }
            if i == active_index {
                mapped_active = urls.len();
                found_active = true;
            }
            urls.push(tab.nav.url.clone());
            pinned.push(false);
            group_ids.push(tab.group_id);
        }
        if !found_active {
            mapped_active = urls.len().saturating_sub(1);
        }
        Self {
            urls,
            pinned,
            group_ids,
            active_index: mapped_active,
        }
    }

    /// Builds a snapshot preserving the leading `pinned_count` pinned tabs and group IDs.
    pub fn from_tabs_with_pinned(
        tabs: &[ServoTab],
        active_index: usize,
        pinned_count: usize,
    ) -> Self {
        let mut snap = Self::from_tabs(tabs, active_index);
        let mut out_idx = 0_usize;
        for (i, tab) in tabs.iter().enumerate() {
            if tab.is_private || tab.destroyed {
                continue;
            }
            if out_idx < snap.pinned.len() {
                snap.pinned[out_idx] = i < pinned_count;
            }
            out_idx += 1;
        }
        snap
    }

    /// Serializes session snapshot to bounded line format.
    pub fn serialize(&self) -> String {
        let mut out = format!("HELIX_SESSION_V2\nactive={}\n", self.active_index);
        for (i, url) in self.urls.iter().take(MAX_SESSION_TABS).enumerate() {
            let p = if self.pinned.get(i).copied().unwrap_or(false) {
                "1"
            } else {
                "0"
            };
            let g = self
                .group_ids
                .get(i)
                .copied()
                .flatten()
                .map_or_else(String::new, |id| id.to_string());
            out.push_str("tab2=");
            out.push_str(p);
            out.push('\t');
            out.push_str(&g);
            out.push('\t');
            out.push_str(&escape_field(url));
            out.push('\n');
        }
        out
    }

    /// Parses a session snapshot from V2 or legacy V1 line format.
    pub fn deserialize(raw: &str) -> Self {
        let mut urls = Vec::new();
        let mut pinned = Vec::new();
        let mut group_ids = Vec::new();
        let mut active_index = 0_usize;
        for line in raw.lines() {
            if let Some(val) = line.strip_prefix("active=") {
                active_index = val.trim().parse::<usize>().unwrap_or(0);
            } else if let Some(val) = line.strip_prefix("tab2=") {
                let mut parts = val.splitn(3, '\t');
                let (Some(p_s), Some(g_s), Some(u_s)) = (parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                let url = unescape_field(u_s);
                if !url.trim().is_empty() && urls.len() < MAX_SESSION_TABS {
                    urls.push(url);
                    pinned.push(p_s == "1");
                    group_ids.push(g_s.trim().parse::<u64>().ok());
                }
            } else if let Some(val) = line.strip_prefix("tab=") {
                let url = unescape_field(val);
                if !url.trim().is_empty() && urls.len() < MAX_SESSION_TABS {
                    urls.push(url);
                    pinned.push(false);
                    group_ids.push(None);
                }
            }
        }
        if urls.is_empty() {
            active_index = 0;
        } else {
            active_index = active_index.min(urls.len() - 1);
        }
        Self {
            urls,
            pinned,
            group_ids,
            active_index,
        }
    }

    /// Persists the session snapshot atomically unless `private_mode` is `true`.
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_to_file(&self, path: &Path, private_mode: bool) -> Result<bool, String> {
        if private_mode {
            return Ok(false);
        }
        atomic_write_text(path, &self.serialize())?;
        Ok(true)
    }

    /// Loads a session snapshot from `path`.
    ///
    /// # Errors
    /// Returns an error string if the file cannot be read or exceeds bounds.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let text = read_bounded_text(path)?;
        Ok(Self::deserialize(&text))
    }
}

/// Aggregated profile storage owned by the browser shell.
#[derive(Clone, Debug)]
pub struct UserProfileStore {
    /// Directory containing persisted profile files.
    pub profile_dir: PathBuf,
    /// When `true`, zero files or directories are created or written on disk.
    pub private_mode: bool,
    /// Saved bookmarks.
    pub bookmarks: BookmarksStore,
    /// Bounded browsing history.
    pub history: HistoryStore,
    /// Tracked downloads.
    pub downloads: DownloadsStore,
    /// User preferences.
    pub settings: BrowserSettings,
    /// Last saved or loaded session snapshot.
    pub session: SessionSnapshot,
    /// Saved Reading List items.
    pub reading_list: crate::user_data_extra::ReadingListStore,
    /// Customizable New Tab Page Speed Dial tiles.
    pub top_sites: crate::user_data_extra::TopSitesStore,
    /// Per-domain zoom overrides.
    pub site_zoom: crate::user_data_extra::SiteZoomStore,
    /// Per-domain permission overrides.
    pub site_permissions: crate::user_data_extra::SitePermissionsStore,
    /// Lifetime Shields stats shown on the New Tab Page.
    pub shields_stats: crate::user_data_extra::ShieldsLifetimeStats,
}

impl UserProfileStore {
    /// Opens a profile directory, loading any existing stores safely.
    ///
    /// Corrupt or missing files fall back to empty/default stores without panicking.
    /// When `private_mode == true`, nothing is ever written back to disk.
    pub fn open(profile_dir: PathBuf, private_mode: bool) -> Self {
        if private_mode {
            return Self {
                profile_dir,
                private_mode: true,
                bookmarks: BookmarksStore::new(),
                history: HistoryStore::new(),
                downloads: DownloadsStore::new(),
                settings: BrowserSettings::default(),
                session: SessionSnapshot::default(),
                reading_list: crate::user_data_extra::ReadingListStore::new(),
                top_sites: crate::user_data_extra::TopSitesStore::with_defaults(),
                site_zoom: crate::user_data_extra::SiteZoomStore::new(),
                site_permissions: crate::user_data_extra::SitePermissionsStore::new(),
                shields_stats: crate::user_data_extra::ShieldsLifetimeStats::default(),
            };
        }
        let bookmarks =
            BookmarksStore::load_from_file(&profile_dir.join("bookmarks.tsv")).unwrap_or_default();
        let history =
            HistoryStore::load_from_file(&profile_dir.join("history.tsv")).unwrap_or_default();
        let downloads =
            DownloadsStore::load_from_file(&profile_dir.join("downloads.tsv")).unwrap_or_default();
        let settings =
            BrowserSettings::load_from_file(&profile_dir.join("settings.cfg")).unwrap_or_default();
        let session =
            SessionSnapshot::load_from_file(&profile_dir.join("session.cfg")).unwrap_or_default();
        let reading_list = crate::user_data_extra::ReadingListStore::load_from_file(
            &profile_dir.join("reading_list.tsv"),
        )
        .unwrap_or_default();
        let top_sites = crate::user_data_extra::TopSitesStore::load_from_file(
            &profile_dir.join("top_sites.tsv"),
        )
        .unwrap_or_default();
        let site_zoom = crate::user_data_extra::SiteZoomStore::load_from_file(
            &profile_dir.join("site_zoom.tsv"),
        )
        .unwrap_or_default();
        let site_permissions = crate::user_data_extra::SitePermissionsStore::load_from_file(
            &profile_dir.join("site_permissions.tsv"),
        )
        .unwrap_or_default();
        let shields_stats = crate::user_data_extra::ShieldsLifetimeStats::load_from_file(
            &profile_dir.join("shields_stats.cfg"),
        )
        .unwrap_or_default();
        Self {
            profile_dir,
            private_mode: false,
            bookmarks,
            history,
            downloads,
            settings,
            session,
            reading_list,
            top_sites,
            site_zoom,
            site_permissions,
            shields_stats,
        }
    }

    /// Saves all profile stores atomically. Returns `Ok(false)` with zero I/O in private mode.
    ///
    /// # Errors
    /// Returns the first I/O error encountered while persisting stores.
    pub fn save_all(&self) -> Result<bool, String> {
        if self.private_mode {
            return Ok(false);
        }
        self.bookmarks
            .save_to_file(&self.profile_dir.join("bookmarks.tsv"), false)?;
        self.history
            .save_to_file(&self.profile_dir.join("history.tsv"), false)?;
        self.downloads
            .save_to_file(&self.profile_dir.join("downloads.tsv"), false)?;
        self.settings
            .save_to_file(&self.profile_dir.join("settings.cfg"), false)?;
        self.session
            .save_to_file(&self.profile_dir.join("session.cfg"), false)?;
        self.reading_list
            .save_to_file(&self.profile_dir.join("reading_list.tsv"), false)?;
        self.top_sites
            .save_to_file(&self.profile_dir.join("top_sites.tsv"), false)?;
        self.site_zoom
            .save_to_file(&self.profile_dir.join("site_zoom.tsv"), false)?;
        self.site_permissions
            .save_to_file(&self.profile_dir.join("site_permissions.tsv"), false)?;
        self.shields_stats
            .save_to_file(&self.profile_dir.join("shields_stats.cfg"), false)?;
        Ok(true)
    }

    /// Saves the Reading List store immediately (skipped in private mode).
    pub fn save_reading_list(&self) -> Result<bool, String> {
        self.reading_list.save_to_file(
            &self.profile_dir.join("reading_list.tsv"),
            self.private_mode,
        )
    }

    /// Saves the Top Sites store immediately (skipped in private mode).
    pub fn save_top_sites(&self) -> Result<bool, String> {
        self.top_sites
            .save_to_file(&self.profile_dir.join("top_sites.tsv"), self.private_mode)
    }

    /// Saves per-domain zoom overrides immediately (skipped in private mode).
    pub fn save_site_zoom(&self) -> Result<bool, String> {
        self.site_zoom
            .save_to_file(&self.profile_dir.join("site_zoom.tsv"), self.private_mode)
    }

    /// Saves per-domain permission overrides immediately (skipped in private mode).
    pub fn save_site_permissions(&self) -> Result<bool, String> {
        self.site_permissions.save_to_file(
            &self.profile_dir.join("site_permissions.tsv"),
            self.private_mode,
        )
    }

    /// Saves cumulative Shields statistics immediately (skipped in private mode).
    pub fn save_shields_stats(&self) -> Result<bool, String> {
        self.shields_stats.save_to_file(
            &self.profile_dir.join("shields_stats.cfg"),
            self.private_mode,
        )
    }

    /// Saves only bookmarks immediately (skipped in private mode).
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_bookmarks(&self) -> Result<bool, String> {
        self.bookmarks
            .save_to_file(&self.profile_dir.join("bookmarks.tsv"), self.private_mode)
    }

    /// Saves only history immediately (skipped in private mode).
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_history(&self) -> Result<bool, String> {
        self.history
            .save_to_file(&self.profile_dir.join("history.tsv"), self.private_mode)
    }

    /// Saves only download records immediately (skipped in private mode).
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_downloads(&self) -> Result<bool, String> {
        self.downloads
            .save_to_file(&self.profile_dir.join("downloads.tsv"), self.private_mode)
    }

    /// Saves only browser settings immediately (skipped in private mode).
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_settings(&self) -> Result<bool, String> {
        self.settings
            .save_to_file(&self.profile_dir.join("settings.cfg"), self.private_mode)
    }

    /// Saves only the session snapshot immediately (skipped in private mode).
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_session(&self) -> Result<bool, String> {
        self.session
            .save_to_file(&self.profile_dir.join("session.cfg"), self.private_mode)
    }
}

/// Returns the platform-appropriate default profile directory for Helix Browser.
///
/// Resolves to `%LOCALAPPDATA%\HelixBrowser\Default` on Windows.
pub fn default_profile_dir() -> PathBuf {
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("HelixBrowser").join("Default");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("helix-browser").join("Default");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("helix-browser")
                .join("Default");
        }
    }
    PathBuf::from(".helix-profile").join("Default")
}

/// Resolves the effective profile directory from an optional `--user-data-dir` path.
///
/// Falls back to [`default_profile_dir`] when `configured` is `None` or empty.
pub fn resolve_profile_dir(configured: Option<&Path>) -> PathBuf {
    configured
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(default_profile_dir, Path::to_path_buf)
}

/// Resolves startup tab URLs and the initial active index for a shell launch.
///
/// Explicit URLs (`config.initial_urls`) always take precedence. Otherwise, restores
/// `profile.session` when `!config.new_window`, `!config.private_browsing`,
/// `profile.settings.restore_session`, and at least one saved tab exists.
pub fn resolve_startup_tabs(
    config: &ServoShellConfig,
    profile: &UserProfileStore,
) -> (Vec<String>, usize) {
    if !config.initial_urls.is_empty() {
        let active = config.initial_urls.len().saturating_sub(1);
        return (config.initial_urls.clone(), active);
    }
    if !config.new_window
        && !config.private_browsing
        && profile.settings.restore_session
        && !profile.session.urls.is_empty()
    {
        let urls = profile.session.urls.clone();
        let active = profile
            .session
            .active_index
            .min(urls.len().saturating_sub(1));
        return (urls, active);
    }
    if !config.new_window && !config.private_browsing && valid_homepage(&profile.settings.homepage)
    {
        return (vec![profile.settings.homepage.clone()], 0);
    }
    (vec![String::from(NEW_TAB_URL)], 0)
}

pub(crate) fn valid_homepage(raw: &str) -> bool {
    raw.len() <= 2048
        && url::Url::parse(raw).is_ok_and(|u| {
            matches!(u.scheme(), "https" | "http")
                && u.has_host()
                && u.username().is_empty()
                && u.password().is_none()
        })
}

/// Returns the platform-appropriate default download directory.
pub fn default_download_dir() -> PathBuf {
    #[cfg(windows)]
    if let Ok(profile) = std::env::var("USERPROFILE") {
        return PathBuf::from(profile).join("Downloads");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join("Downloads");
    }
    PathBuf::from("Downloads")
}
