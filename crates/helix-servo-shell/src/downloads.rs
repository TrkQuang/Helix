//! Real streaming HTTP/1.1 + HTTPS download manager (`#![forbid(unsafe_code)]`).
//!
//! Uses only existing workspace dependencies (`std::net::TcpStream`, `url`, `helix-network`,
//! and optional `rustls` when `servo-engine` is enabled; falls back to `helix-network`'s
//! `rustls` + `webpki-roots` HTTPS client when `servo-engine` is disabled).

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use helix_network::{validate_redirect, HelixUrl, SchemePolicy};
#[cfg(not(feature = "servo-engine"))]
use helix_network::{CancellationSource, HttpHeader, HttpMethod, NetworkLimits};
use url::Url;

use crate::security::{is_dangerous_download_extension, sanitize_download_filename};
use crate::user_data::{
    atomic_write_text, escape_field, unescape_field, DownloadState, DownloadsStore, MAX_DOWNLOADS,
};

/// File extension appended while a download is incomplete on disk.
pub const TEMP_DOWNLOAD_EXTENSION: &str = ".helixdownload";
/// Maximum HTTP redirect hops followed per download.
pub const MAX_REDIRECT_HOPS: usize = 5;
/// Maximum concurrent download worker threads.
pub const MAX_CONCURRENT_DOWNLOADS: usize = 4;
/// Maximum response header block size accepted from a server (64 KiB).
const MAX_HEADER_BYTES: usize = 64 * 1024;
/// Maximum number of response headers accepted from a server.
const MAX_HEADERS: usize = 256;
/// Streaming read/write buffer size (16 KiB).
const STREAM_BUF_BYTES: usize = 16 * 1024;
/// Maximum fallback HTTPS body size when `servo-engine` (`rustls`) feature is disabled (128 MiB).
#[cfg(not(feature = "servo-engine"))]
const MAX_HTTPS_FALLBACK_BYTES: usize = 128 * 1024 * 1024;
/// Short socket poll timeout so pause/cancel responds quickly even on stalled connections.
const SOCKET_POLL_TIMEOUT: Duration = Duration::from_millis(200);
/// TCP connection establishment timeout.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Overall idle stall timeout when zero bytes arrive.
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum filename conflict suffix attempts (`file (1).ext` .. `file (9999).ext`).
const MAX_CONFLICT_INDEX: u32 = 9_999;

/// Lifecycle state of a managed streaming download.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TransferState {
    /// Waiting for an available worker slot.
    #[default]
    Queued,
    /// Actively transferring bytes on a background worker thread.
    Active,
    /// Paused by user with `.helixdownload` partial file retained on disk.
    Paused,
    /// Atomically finalized at `dest_path`.
    Completed,
    /// Cancelled by user (partial `.helixdownload` removed).
    Cancelled,
    /// Failed due to validation, network, protocol, or I/O error.
    Failed,
}

impl TransferState {
    /// Stable lowercase label for UI and metadata persistence.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }

    /// Maps this transfer state onto [`crate::user_data::DownloadState`] for `downloads.tsv`.
    pub const fn to_store_state(self) -> DownloadState {
        match self {
            Self::Queued | Self::Active | Self::Paused => DownloadState::Active,
            Self::Completed => DownloadState::Completed,
            Self::Cancelled => DownloadState::Cancelled,
            Self::Failed => DownloadState::Failed,
        }
    }

    /// Converts a persisted [`DownloadState`] back to [`Self`].
    pub const fn from_store_state(state: DownloadState) -> Self {
        match state {
            // Incomplete downloads loaded after restart stay paused until user resumes.
            DownloadState::Active => Self::Paused,
            DownloadState::Completed => Self::Completed,
            DownloadState::Cancelled => Self::Cancelled,
            DownloadState::Failed => Self::Failed,
        }
    }
}

/// Complete record describing a single managed download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadRecord {
    /// Monotonic download identifier.
    pub id: u64,
    /// Original requested URL.
    pub url: String,
    /// Final resolved URL after redirects.
    pub final_url: String,
    /// Sanitized filename (including conflict suffix when needed).
    pub filename: String,
    /// Destination directory path.
    pub dest_dir: PathBuf,
    /// Final destination file path.
    pub dest_path: PathBuf,
    /// Atomic temporary file path (`<dest_path>.helixdownload`).
    pub temp_path: PathBuf,
    /// Bytes written to disk so far.
    pub bytes_received: u64,
    /// Expected total bytes when reported by `Content-Length` / `Content-Range`.
    pub total_bytes: Option<u64>,
    /// Rolling transfer speed in bytes per second (`0` when not actively transferring).
    pub speed_bytes_per_sec: u64,
    /// Current lifecycle state.
    pub state: TransferState,
    /// True when the sanitized filename carries a dangerous executable/script extension.
    pub dangerous_warning: bool,
    /// True when Windows Mark-of-the-Web (`:Zone.Identifier`) ADS was written on completion.
    pub motw_applied: bool,
    /// True when the server advertised `Accept-Ranges: bytes`.
    pub accept_ranges: bool,
    /// `ETag` response header saved for `If-Range` resumption.
    pub etag: Option<String>,
    /// `Last-Modified` response header saved for `If-Range` resumption.
    pub last_modified: Option<String>,
    /// Human-readable error message when `state == TransferState::Failed`.
    pub error: Option<String>,
    /// Number of redirects followed during the latest transfer attempt.
    pub redirect_count: u8,
}

impl DownloadRecord {
    /// Progress ratio in `0.0..=1.0` when `total_bytes` is known and non-zero.
    pub fn progress_ratio(&self) -> Option<f32> {
        let total = self.total_bytes?;
        if total == 0 {
            return Some(1.0);
        }
        Some((self.bytes_received as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }

    /// True if this record has reached a terminal state (`Completed`, `Cancelled`, or `Failed`).
    pub const fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            TransferState::Completed | TransferState::Cancelled | TransferState::Failed
        )
    }
}

/// Metadata emitted when a worker receives HTTP `200`/`206` headers and starts streaming.
struct StartedInfo {
    id: u64,
    final_url: String,
    filename: Option<String>,
    dest_path: Option<PathBuf>,
    temp_path: Option<PathBuf>,
    dangerous_warning: Option<bool>,
    total_bytes: Option<u64>,
    accept_ranges: bool,
    etag: Option<String>,
    last_modified: Option<String>,
    redirect_count: u8,
    restarted: bool,
}

/// Worker-to-manager incremental update message.
enum WorkerEvent {
    Started(Box<StartedInfo>),
    Progress {
        id: u64,
        bytes_received: u64,
        total_bytes: Option<u64>,
        speed_bytes_per_sec: u64,
    },
    Paused {
        id: u64,
        bytes_received: u64,
        total_bytes: Option<u64>,
    },
    Completed {
        id: u64,
        final_url: String,
        bytes_received: u64,
        final_path: PathBuf,
        filename: String,
        motw_applied: bool,
        dangerous_warning: bool,
    },
    Cancelled {
        id: u64,
    },
    Failed {
        id: u64,
        bytes_received: u64,
        error: String,
    },
}

/// Control flags shared with an active worker thread.
#[derive(Clone)]
struct WorkerFlags {
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
}

impl WorkerFlags {
    fn new() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            pause: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// Job payload handed to a background download thread.
struct DownloadJob {
    id: u64,
    url: String,
    dest_dir: PathBuf,
    dest_path: PathBuf,
    temp_path: PathBuf,
    filename: String,
    filename_from_url: bool,
    resume_from: u64,
    accept_ranges: bool,
    etag: Option<String>,
    last_modified: Option<String>,
    flags: WorkerFlags,
    tx: mpsc::Sender<WorkerEvent>,
}

/// Bounded multi-threaded streaming download manager.
pub struct DownloadManager {
    profile_dir: PathBuf,
    default_download_dir: PathBuf,
    private_mode: bool,
    next_id: u64,
    records: Vec<DownloadRecord>,
    active_flags: HashMap<u64, WorkerFlags>,
    pending_queue: VecDeque<u64>,
    tx: mpsc::Sender<WorkerEvent>,
    rx: mpsc::Receiver<WorkerEvent>,
}

impl Drop for DownloadManager {
    fn drop(&mut self) {
        for flags in self.active_flags.values() {
            flags.pause.store(true, Ordering::Release);
        }
    }
}

impl DownloadManager {
    /// Creates a new download manager.
    ///
    /// When `private_mode == true`, zero files or directories are read from or written to
    /// `profile_dir`.
    pub fn new(profile_dir: PathBuf, default_download_dir: PathBuf, private_mode: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut mgr = Self {
            profile_dir,
            default_download_dir,
            private_mode,
            next_id: 1,
            records: Vec::new(),
            active_flags: HashMap::new(),
            pending_queue: VecDeque::new(),
            tx,
            rx,
        };
        if !private_mode {
            let _ = mgr.load_from_profile_dir();
        }
        mgr
    }

    /// True when this manager runs in private mode (zero TSV writes).
    pub const fn is_private(&self) -> bool {
        self.private_mode
    }

    /// Updates the default destination directory for subsequent downloads.
    pub fn set_default_download_dir(&mut self, dir: PathBuf) {
        self.default_download_dir = dir;
    }

    /// All tracked download records.
    pub fn records(&self) -> &[DownloadRecord] {
        &self.records
    }

    /// Looks up a download record by ID.
    pub fn get(&self, id: u64) -> Option<&DownloadRecord> {
        self.records.iter().find(|r| r.id == id)
    }

    /// Number of currently running worker threads.
    pub fn active_worker_count(&self) -> usize {
        self.active_flags.len()
    }

    /// Starts a new download into `default_download_dir`.
    ///
    /// # Errors
    /// Returns an error string if the URL scheme is forbidden or malformed.
    pub fn start(&mut self, raw_url: &str) -> Result<u64, String> {
        let dir = self.default_download_dir.clone();
        self.start_in_dir(raw_url, &dir, None)
    }

    /// Starts a new download into `dest_dir` with an optional explicit filename hint.
    ///
    /// # Errors
    /// Returns an error string if the URL fails scheme/syntax validation or directory setup fails.
    pub fn start_in_dir(
        &mut self,
        raw_url: &str,
        dest_dir: &Path,
        suggested_filename: Option<&str>,
    ) -> Result<u64, String> {
        let parsed = validate_download_url(raw_url)?;
        if !dest_dir.as_os_str().is_empty() {
            fs::create_dir_all(dest_dir).map_err(|e| format!("create download dir: {e}"))?;
        }
        let raw_name = suggested_filename
            .filter(|s| !s.trim().is_empty())
            .map_or_else(|| filename_from_url(&parsed), ToOwned::to_owned);
        let from_url = suggested_filename.is_none_or(|s| s.trim().is_empty());
        let safe_name = sanitize_download_filename(&raw_name);
        let (final_name, dest_path) = allocate_unique_path(dest_dir, &safe_name)?;
        let temp_path = temp_path_for(&dest_path);
        let dangerous_warning = is_dangerous_download_extension(&final_name);

        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.enforce_record_cap();

        self.records.push(DownloadRecord {
            id,
            url: parsed.as_str().to_owned(),
            final_url: parsed.as_str().to_owned(),
            filename: final_name,
            dest_dir: dest_dir.to_path_buf(),
            dest_path,
            temp_path,
            bytes_received: 0,
            total_bytes: None,
            speed_bytes_per_sec: 0,
            state: TransferState::Queued,
            dangerous_warning,
            motw_applied: false,
            accept_ranges: false,
            etag: None,
            last_modified: None,
            error: None,
            redirect_count: 0,
        });

        self.enqueue_or_spawn(id, from_url, 0);
        let _ = self.persist_if_allowed();
        Ok(id)
    }

    /// Requests pausing an active or queued download (retaining `.helixdownload` on disk).
    pub fn pause(&mut self, id: u64) -> bool {
        if let Some(flags) = self.active_flags.get(&id) {
            flags.pause.store(true, Ordering::Release);
            return true;
        }
        let pos = self.pending_queue.iter().position(|&q| q == id);
        if let Some(idx) = pos {
            let _ = self.pending_queue.remove(idx);
            if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                rec.state = TransferState::Paused;
                rec.speed_bytes_per_sec = 0;
            }
            let _ = self.persist_if_allowed();
            return true;
        }
        false
    }

    /// Resumes a paused download using HTTP `Range` + `If-Range` when supported.
    pub fn resume(&mut self, id: u64) -> bool {
        let Some(rec) = self.records.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        if rec.state != TransferState::Paused {
            return false;
        }
        if self.active_flags.contains_key(&id) || self.pending_queue.contains(&id) {
            return false;
        }
        let disk_len = fs::metadata(&rec.temp_path).map_or(0, |m| m.len());
        let resume_from = if rec.accept_ranges && disk_len > 0 {
            rec.bytes_received = disk_len;
            disk_len
        } else {
            rec.bytes_received = 0;
            0
        };
        rec.error = None;
        rec.state = TransferState::Queued;
        self.enqueue_or_spawn(id, false, resume_from);
        let _ = self.persist_if_allowed();
        true
    }

    /// Cancels a download and cleans up any `.helixdownload` temp file.
    pub fn cancel(&mut self, id: u64) -> bool {
        if let Some(flags) = self.active_flags.get(&id) {
            flags.cancel.store(true, Ordering::Release);
            return true;
        }
        self.pending_queue.retain(|&q| q != id);
        let Some(rec) = self.records.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        if matches!(
            rec.state,
            TransferState::Completed | TransferState::Cancelled
        ) {
            return false;
        }
        let _ = fs::remove_file(&rec.temp_path);
        rec.bytes_received = 0;
        rec.speed_bytes_per_sec = 0;
        rec.state = TransferState::Cancelled;
        rec.error = None;
        let _ = self.persist_if_allowed();
        true
    }

    /// Retries a failed or cancelled download from byte `0`.
    pub fn retry(&mut self, id: u64) -> bool {
        let Some(rec) = self.records.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        if !matches!(rec.state, TransferState::Failed | TransferState::Cancelled) {
            return false;
        }
        let _ = fs::remove_file(&rec.temp_path);
        if rec.dest_path.exists() {
            let Ok((new_name, new_dest)) = allocate_unique_path(&rec.dest_dir, &rec.filename)
            else {
                rec.error = Some(String::from("too many conflicting download filenames"));
                rec.state = TransferState::Failed;
                let _ = self.persist_if_allowed();
                return false;
            };
            rec.filename = new_name;
            rec.temp_path = temp_path_for(&new_dest);
            rec.dest_path = new_dest;
            rec.dangerous_warning = is_dangerous_download_extension(&rec.filename);
        }
        rec.bytes_received = 0;
        rec.total_bytes = None;
        rec.speed_bytes_per_sec = 0;
        rec.motw_applied = false;
        rec.accept_ranges = false;
        rec.etag = None;
        rec.last_modified = None;
        rec.error = None;
        rec.final_url = rec.url.clone();
        rec.state = TransferState::Queued;
        self.enqueue_or_spawn(id, true, 0);
        let _ = self.persist_if_allowed();
        true
    }

    /// Removes all completed, cancelled, and failed entries from the list.
    pub fn clear_completed(&mut self) -> usize {
        let before = self.records.len();
        self.records.retain(|r| !r.is_terminal());
        let removed = before - self.records.len();
        if removed > 0 {
            let _ = self.persist_if_allowed();
        }
        removed
    }

    /// Drains worker updates, spawns queued downloads if slots opened, and returns whether state changed.
    pub fn poll_updates(&mut self) -> bool {
        let mut changed = false;
        let mut persist_needed = false;
        while let Ok(ev) = self.rx.try_recv() {
            changed = true;
            match ev {
                WorkerEvent::Started(info) => {
                    let StartedInfo {
                        id,
                        final_url,
                        filename,
                        dest_path,
                        temp_path,
                        dangerous_warning,
                        total_bytes,
                        accept_ranges,
                        etag,
                        last_modified,
                        redirect_count,
                        restarted,
                    } = *info;
                    if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                        rec.final_url = final_url;
                        if let Some(name) = filename {
                            rec.filename = name;
                        }
                        if let Some(dest) = dest_path {
                            rec.dest_path = dest;
                        }
                        if let Some(tmp) = temp_path {
                            rec.temp_path = tmp;
                        }
                        if let Some(warn) = dangerous_warning {
                            rec.dangerous_warning = warn;
                        }
                        if restarted {
                            rec.bytes_received = 0;
                        }
                        if total_bytes.is_some() {
                            rec.total_bytes = total_bytes;
                        }
                        rec.accept_ranges = accept_ranges;
                        rec.etag = etag;
                        rec.last_modified = last_modified;
                        rec.redirect_count = redirect_count;
                        rec.state = TransferState::Active;
                        persist_needed = true;
                    }
                }
                WorkerEvent::Progress {
                    id,
                    bytes_received,
                    total_bytes,
                    speed_bytes_per_sec,
                } => {
                    if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                        rec.bytes_received = bytes_received;
                        if total_bytes.is_some() {
                            rec.total_bytes = total_bytes;
                        }
                        rec.speed_bytes_per_sec = speed_bytes_per_sec;
                    }
                }
                WorkerEvent::Paused {
                    id,
                    bytes_received,
                    total_bytes,
                } => {
                    self.active_flags.remove(&id);
                    if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                        rec.bytes_received = bytes_received;
                        if total_bytes.is_some() {
                            rec.total_bytes = total_bytes;
                        }
                        rec.speed_bytes_per_sec = 0;
                        rec.state = TransferState::Paused;
                        persist_needed = true;
                    }
                }
                WorkerEvent::Completed {
                    id,
                    final_url,
                    bytes_received,
                    final_path,
                    filename,
                    motw_applied,
                    dangerous_warning,
                } => {
                    self.active_flags.remove(&id);
                    if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                        rec.final_url = final_url;
                        rec.bytes_received = bytes_received;
                        rec.total_bytes = Some(bytes_received);
                        rec.speed_bytes_per_sec = 0;
                        rec.dest_path = final_path;
                        rec.filename = filename;
                        rec.motw_applied = motw_applied;
                        rec.dangerous_warning = dangerous_warning;
                        rec.state = TransferState::Completed;
                        rec.error = None;
                        persist_needed = true;
                    }
                }
                WorkerEvent::Cancelled { id } => {
                    self.active_flags.remove(&id);
                    if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                        rec.bytes_received = 0;
                        rec.speed_bytes_per_sec = 0;
                        rec.state = TransferState::Cancelled;
                        rec.error = None;
                        persist_needed = true;
                    }
                }
                WorkerEvent::Failed {
                    id,
                    bytes_received,
                    error,
                } => {
                    self.active_flags.remove(&id);
                    if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                        rec.bytes_received = bytes_received;
                        rec.speed_bytes_per_sec = 0;
                        rec.state = TransferState::Failed;
                        rec.error = Some(error);
                        persist_needed = true;
                    }
                }
            }
        }
        self.drain_pending_queue();
        if persist_needed {
            let _ = self.persist_if_allowed();
        }
        changed
    }

    /// Opens a completed download with the OS default handler (never uses `cmd /c`).
    ///
    /// # Errors
    /// Returns an error string if the record is missing, incomplete, not a regular file, or launch fails.
    pub fn open_file(&self, id: u64) -> Result<(), String> {
        let rec = self
            .get(id)
            .ok_or_else(|| String::from("download not found"))?;
        if rec.state != TransferState::Completed {
            return Err(String::from("download is not completed"));
        }
        validate_safe_local_target(&rec.dest_path)?;
        spawn_open_path(&rec.dest_path)
    }

    /// Reveals a completed download in Windows Explorer (`/select,<path>`) without shell interpolation.
    ///
    /// # Errors
    /// Returns an error string if the record is missing, incomplete, missing on disk, or launch fails.
    pub fn reveal_in_explorer(&self, id: u64) -> Result<(), String> {
        let rec = self
            .get(id)
            .ok_or_else(|| String::from("download not found"))?;
        if rec.state != TransferState::Completed {
            return Err(String::from("download is not completed"));
        }
        validate_safe_local_target(&rec.dest_path)?;
        spawn_reveal_path(&rec.dest_path)
    }

    /// Synchronizes current download records into a [`DownloadsStore`] compatible with `user_data.rs`.
    pub fn sync_to_store(&self, store: &mut DownloadsStore) {
        let text = self.serialize_tsv();
        *store = DownloadsStore::deserialize(&text);
    }

    /// Serializes records in exact 8-column `HELIX_DOWNLOADS_V1` TSV format matching `user_data.rs`.
    pub fn serialize_tsv(&self) -> String {
        let mut out = String::from("HELIX_DOWNLOADS_V1\n");
        for r in &self.records {
            let total = r
                .total_bytes
                .map_or_else(|| String::from("none"), |v| v.to_string());
            let warn = if r.dangerous_warning { "1" } else { "0" };
            out.push_str(&r.id.to_string());
            out.push('\t');
            out.push_str(&escape_field(&r.url));
            out.push('\t');
            out.push_str(&escape_field(&r.filename));
            out.push('\t');
            out.push_str(&escape_field(&r.dest_path.to_string_lossy()));
            out.push('\t');
            out.push_str(&r.bytes_received.to_string());
            out.push('\t');
            out.push_str(&total);
            out.push('\t');
            out.push_str(r.state.to_store_state().label());
            out.push('\t');
            out.push_str(warn);
            out.push('\n');
        }
        out
    }

    /// Serializes extended resume and MotW metadata into a companion TSV file.
    pub fn serialize_meta_tsv(&self) -> String {
        let mut out = String::from("HELIX_DOWNLOADS_META_V1\n");
        for r in &self.records {
            out.push_str(&r.id.to_string());
            out.push('\t');
            out.push_str(&escape_field(&r.final_url));
            out.push('\t');
            out.push_str(&escape_field(r.etag.as_deref().unwrap_or("")));
            out.push('\t');
            out.push_str(&escape_field(r.last_modified.as_deref().unwrap_or("")));
            out.push('\t');
            out.push_str(if r.accept_ranges { "1" } else { "0" });
            out.push('\t');
            out.push_str(if r.motw_applied { "1" } else { "0" });
            out.push('\t');
            out.push_str(r.state.label());
            out.push('\t');
            out.push_str(&escape_field(r.error.as_deref().unwrap_or("")));
            out.push('\n');
        }
        out
    }

    /// Saves `downloads.tsv` and `downloads.meta.tsv` unless `private_mode == true`.
    ///
    /// Returns `Ok(false)` with zero filesystem I/O when `private_mode == true`.
    ///
    /// # Errors
    /// Returns an error string on I/O failure.
    pub fn save_to_profile_dir(&self) -> Result<bool, String> {
        if self.private_mode {
            return Ok(false);
        }
        atomic_write_text(
            &self.profile_dir.join("downloads.tsv"),
            &self.serialize_tsv(),
        )?;
        atomic_write_text(
            &self.profile_dir.join("downloads.meta.tsv"),
            &self.serialize_meta_tsv(),
        )?;
        Ok(true)
    }

    /// Loads `downloads.tsv` (and optional `downloads.meta.tsv`) from `profile_dir`.
    ///
    /// # Errors
    /// Returns an error string if `downloads.tsv` is missing or unreadable.
    pub fn load_from_profile_dir(&mut self) -> Result<usize, String> {
        let store = DownloadsStore::load_from_file(&self.profile_dir.join("downloads.tsv"))?;
        let mut records = Vec::with_capacity(store.list().len());
        let mut next_id = 1_u64;
        for item in store.list() {
            next_id = next_id.max(item.id.saturating_add(1));
            let dest_dir = item
                .dest_path
                .parent()
                .map_or_else(|| self.default_download_dir.clone(), Path::to_path_buf);
            let temp_path = temp_path_for(&item.dest_path);
            records.push(DownloadRecord {
                id: item.id,
                url: item.url.clone(),
                final_url: item.url.clone(),
                filename: item.filename.clone(),
                dest_dir,
                dest_path: item.dest_path.clone(),
                temp_path,
                bytes_received: item.bytes_received,
                total_bytes: item.total_bytes,
                speed_bytes_per_sec: 0,
                state: TransferState::from_store_state(item.state),
                dangerous_warning: item.dangerous_warning,
                motw_applied: false,
                accept_ranges: false,
                etag: None,
                last_modified: None,
                error: None,
                redirect_count: 0,
            });
        }
        if let Ok(meta_text) = fs::read_to_string(self.profile_dir.join("downloads.meta.tsv")) {
            apply_meta_tsv(&mut records, &meta_text);
        }
        let count = records.len();
        self.records = records;
        self.next_id = next_id;
        Ok(count)
    }

    fn persist_if_allowed(&self) -> Result<bool, String> {
        if self.private_mode {
            return Ok(false);
        }
        self.save_to_profile_dir()
    }

    fn enforce_record_cap(&mut self) {
        while self.records.len() >= MAX_DOWNLOADS {
            if let Some(idx) = self.records.iter().position(DownloadRecord::is_terminal) {
                let _ = self.records.remove(idx);
            } else {
                break;
            }
        }
    }

    fn enqueue_or_spawn(&mut self, id: u64, filename_from_url: bool, resume_from: u64) {
        if self.active_flags.len() < MAX_CONCURRENT_DOWNLOADS {
            self.spawn_worker(id, filename_from_url, resume_from);
        } else if !self.pending_queue.contains(&id) {
            self.pending_queue.push_back(id);
        }
    }

    fn drain_pending_queue(&mut self) {
        while self.active_flags.len() < MAX_CONCURRENT_DOWNLOADS {
            let Some(next_id) = self.pending_queue.pop_front() else {
                break;
            };
            let should_start = self
                .records
                .iter()
                .find(|r| r.id == next_id)
                .is_some_and(|r| r.state == TransferState::Queued);
            if should_start {
                self.spawn_worker(next_id, true, 0);
            }
        }
    }

    fn spawn_worker(&mut self, id: u64, filename_from_url: bool, resume_from: u64) {
        let Some(rec) = self.records.iter_mut().find(|r| r.id == id) else {
            return;
        };
        let flags = WorkerFlags::new();
        let job = DownloadJob {
            id,
            url: rec.url.clone(),
            dest_dir: rec.dest_dir.clone(),
            dest_path: rec.dest_path.clone(),
            temp_path: rec.temp_path.clone(),
            filename: rec.filename.clone(),
            filename_from_url,
            resume_from,
            accept_ranges: rec.accept_ranges,
            etag: rec.etag.clone(),
            last_modified: rec.last_modified.clone(),
            flags: flags.clone(),
            tx: self.tx.clone(),
        };
        rec.state = TransferState::Active;
        self.active_flags.insert(id, flags);
        let spawned = thread::Builder::new()
            .name(format!("helix-dl-{id}"))
            .spawn(move || run_download_worker(job));
        if let Err(err) = spawned {
            self.active_flags.remove(&id);
            if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                rec.state = TransferState::Failed;
                rec.error = Some(format!("spawn worker: {err}"));
            }
        }
    }
}

fn apply_meta_tsv(records: &mut [DownloadRecord], raw: &str) {
    for line in raw.lines() {
        if line.is_empty() || line == "HELIX_DOWNLOADS_META_V1" {
            continue;
        }
        let parts: Vec<&str> = line.splitn(8, '\t').collect();
        if parts.len() != 8 {
            continue;
        }
        let Ok(id) = parts[0].parse::<u64>() else {
            continue;
        };
        let Some(rec) = records.iter_mut().find(|r| r.id == id) else {
            continue;
        };
        let final_url = unescape_field(parts[1]);
        if !final_url.is_empty() {
            rec.final_url = final_url;
        }
        let etag = unescape_field(parts[2]);
        rec.etag = (!etag.is_empty()).then_some(etag);
        let lm = unescape_field(parts[3]);
        rec.last_modified = (!lm.is_empty()).then_some(lm);
        rec.accept_ranges = parts[4] == "1";
        rec.motw_applied = parts[5] == "1";
        let err = unescape_field(parts[7]);
        rec.error = (!err.is_empty()).then_some(err);
    }
}

/// Validates that a download URL is strictly `http://` or `https://` with no control chars.
///
/// # Errors
/// Returns an error string for forbidden schemes, control characters, missing host, or malformed URLs.
pub fn validate_download_url(raw_url: &str) -> Result<Url, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(String::from("empty download URL"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(String::from("download URL contains control characters"));
    }
    let lower = trimmed.to_ascii_lowercase();
    for blocked in ["javascript:", "vbscript:", "data:", "file:", "ftp:"] {
        if lower.starts_with(blocked) {
            return Err(format!("download scheme '{blocked}' is blocked"));
        }
    }
    let parsed = Url::parse(trimmed).map_err(|e| format!("malformed download URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("unsupported download scheme '{}'", parsed.scheme()));
    }
    if !parsed.has_host() {
        return Err(String::from("download URL missing host"));
    }
    Ok(parsed)
}

/// Validates a download HTTP redirect transition, rejecting `https://` -> `http://` downgrades
/// and any non-`http`/`https` target scheme.
///
/// # Errors
/// Returns an error string if the target URL is invalid or downgrades TLS to plaintext HTTP.
pub fn validate_download_redirect(from: &Url, to: &Url) -> Result<(), String> {
    let checked_to = validate_download_url(to.as_str())?;
    if from.scheme() == "https" && checked_to.scheme() == "http" {
        return Err(String::from(
            "download redirect blocked: HTTPS to HTTP downgrade",
        ));
    }
    Ok(())
}

/// Parses a strict RFC 9112 non-negative decimal integer (rejecting signs like `+10`).
pub fn parse_strict_content_length(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok()
}

/// Parses a strict RFC 9112 hexadecimal chunk size token (rejecting signs, empty tokens, overflow).
///
/// # Errors
/// Returns an error string when the chunk size line prefix is malformed or overflows `usize`.
pub fn parse_strict_chunk_size(size_line: &str) -> Result<usize, String> {
    let size_token = size_line.split(';').next().unwrap_or("").trim();
    if size_token.is_empty() || !size_token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid chunk size '{size_token}'"));
    }
    usize::from_str_radix(size_token, 16).map_err(|_| format!("invalid chunk size '{size_token}'"))
}

/// Extracts a safe default filename from a validated URL's final path segment.
pub fn filename_from_url(url: &Url) -> String {
    let raw = url
        .path_segments()
        .and_then(|mut segs| segs.rfind(|s| !s.is_empty()))
        .map_or_else(|| String::from("download"), percent_decode_lossy);
    sanitize_download_filename(&raw)
}

/// Extracts and sanitizes a filename from an HTTP `Content-Disposition` header value.
pub fn parse_content_disposition_filename(header_value: &str) -> Option<String> {
    for part in header_value.split(';') {
        let trimmed = part.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("filename*=") {
            let offset = trimmed.len().saturating_sub(rest.len());
            if let Some(original) = trimmed.get(offset..) {
                let encoded = original
                    .split_once("''")
                    .map_or(original, |(_, val)| val)
                    .trim_matches('"');
                let decoded = percent_decode_lossy(encoded);
                if !decoded.trim().is_empty() {
                    return Some(sanitize_download_filename(&decoded));
                }
            }
        }
    }
    for part in header_value.split(';') {
        let trimmed = part.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("filename=") {
            let offset = trimmed.len().saturating_sub(rest.len());
            if let Some(original) = trimmed.get(offset..) {
                let raw = original.trim().trim_matches('"');
                if !raw.is_empty() {
                    return Some(sanitize_download_filename(raw));
                }
            }
        }
    }
    None
}

/// Computes a non-conflicting filename and path (`file.ext`, `file (1).ext`, ...).
///
/// # Errors
/// Returns an error if all slots up to `MAX_CONFLICT_INDEX` (`9_999`) are already occupied,
/// refusing to silently overwrite an existing file.
pub fn allocate_unique_path(
    dest_dir: &Path,
    safe_filename: &str,
) -> Result<(String, PathBuf), String> {
    let clean = sanitize_download_filename(safe_filename);
    let candidate = dest_dir.join(&clean);
    if !candidate.exists() && !temp_path_for(&candidate).exists() {
        return Ok((clean, candidate));
    }
    let (stem, ext) = split_stem_ext(&clean);
    for idx in 1..=MAX_CONFLICT_INDEX {
        let numbered = if ext.is_empty() {
            format!("{stem} ({idx})")
        } else {
            format!("{stem} ({idx}).{ext}")
        };
        let next = dest_dir.join(&numbered);
        if !next.exists() && !temp_path_for(&next).exists() {
            return Ok((numbered, next));
        }
    }
    Err(format!(
        "exhausted {MAX_CONFLICT_INDEX} unique filename slots for '{clean}' in '{}'",
        dest_dir.display()
    ))
}

fn temp_path_for(dest_path: &Path) -> PathBuf {
    let mut name = dest_path.as_os_str().to_os_string();
    name.push(TEMP_DOWNLOAD_EXTENSION);
    PathBuf::from(name)
}

fn split_stem_ext(filename: &str) -> (&str, &str) {
    match filename.rfind('.') {
        Some(idx) if idx > 0 && idx + 1 < filename.len() => {
            (&filename[..idx], &filename[idx + 1..])
        }
        _ => (filename, ""),
    }
}

fn percent_decode_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Returns `true` if `path` contains an NTFS Alternate Data Stream colon outside the Windows
/// drive-letter prefix (e.g. `C:\dir\file.txt:evil.exe`).
pub fn has_ntfs_ads_colon(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let bytes = text.as_bytes();
    let scan = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        &text[2..]
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        let rb = rest.as_bytes();
        if rb.len() >= 2 && rb[0].is_ascii_alphabetic() && rb[1] == b':' {
            &rest[2..]
        } else {
            rest
        }
    } else {
        text.as_ref()
    };
    scan.contains(':')
}

fn validate_safe_local_target(path: &Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    if text.contains('\0') {
        return Err(String::from("path contains NUL byte"));
    }
    if has_ntfs_ads_colon(path) {
        return Err(String::from("refusing to open NTFS alternate data stream"));
    }
    if text.ends_with(TEMP_DOWNLOAD_EXTENSION) {
        return Err(String::from("refusing to open incomplete download"));
    }
    let sym_meta = fs::symlink_metadata(path).map_err(|e| format!("file missing: {e}"))?;
    if sym_meta.file_type().is_symlink() {
        return Err(String::from("refusing to open symlink target"));
    }
    if !sym_meta.is_file() {
        return Err(String::from("target is not a regular file"));
    }
    Ok(())
}

#[cfg(windows)]
fn spawn_open_path(path: &Path) -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("open failed: {e}"))
}

#[cfg(target_os = "macos")]
fn spawn_open_path(path: &Path) -> Result<(), String> {
    std::process::Command::new("open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("open failed: {e}"))
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn spawn_open_path(path: &Path) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("open failed: {e}"))
}

#[cfg(windows)]
fn spawn_reveal_path(path: &Path) -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg(format!("/select,{}", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("reveal failed: {e}"))
}

#[cfg(target_os = "macos")]
fn spawn_reveal_path(path: &Path) -> Result<(), String> {
    std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("reveal failed: {e}"))
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn spawn_reveal_path(path: &Path) -> Result<(), String> {
    let dir = path.parent().unwrap_or(path);
    std::process::Command::new("xdg-open")
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("reveal failed: {e}"))
}

#[cfg(windows)]
fn apply_mark_of_the_web(path: &Path, host_url: &str) -> Result<(), String> {
    let ads_path = format!("{}:Zone.Identifier", path.display());
    let safe_url: String = host_url
        .chars()
        .filter(|c| !c.is_control())
        .take(2048)
        .collect();
    let payload = format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={safe_url}\r\n");
    fs::write(&ads_path, payload.as_bytes())
        .map_err(|e| format!("MotW ADS write failed ({ads_path}): {e}"))
}

#[cfg(not(windows))]
fn apply_mark_of_the_web(_path: &Path, _host_url: &str) -> Result<(), String> {
    Ok(())
}

// ---------------------------------------------------------------------------
// Background worker: HTTP/1.1 streaming (+ rustls streaming when servo-engine)
// ---------------------------------------------------------------------------

enum TransferOutcome {
    Completed {
        bytes: u64,
        final_url: String,
        filename: String,
        dest_path: PathBuf,
        dangerous_warning: bool,
        motw_applied: bool,
    },
    Paused {
        bytes: u64,
        total_bytes: Option<u64>,
    },
    Cancelled,
}

fn run_download_worker(job: DownloadJob) {
    let result = execute_download(&job);
    match result {
        Ok(TransferOutcome::Completed {
            bytes,
            final_url,
            filename,
            dest_path,
            dangerous_warning,
            motw_applied,
        }) => {
            let _ = job.tx.send(WorkerEvent::Completed {
                id: job.id,
                final_url,
                bytes_received: bytes,
                final_path: dest_path,
                filename,
                motw_applied,
                dangerous_warning,
            });
        }
        Ok(TransferOutcome::Paused { bytes, total_bytes }) => {
            let _ = job.tx.send(WorkerEvent::Paused {
                id: job.id,
                bytes_received: bytes,
                total_bytes,
            });
        }
        Ok(TransferOutcome::Cancelled) => {
            let _ = fs::remove_file(&job.temp_path);
            let _ = job.tx.send(WorkerEvent::Cancelled { id: job.id });
        }
        Err(err) => {
            let bytes = fs::metadata(&job.temp_path).map_or(0, |m| m.len());
            let _ = job.tx.send(WorkerEvent::Failed {
                id: job.id,
                bytes_received: bytes,
                error: err,
            });
        }
    }
}

#[allow(clippy::too_many_lines)]
fn execute_download(job: &DownloadJob) -> Result<TransferOutcome, String> {
    let policy = SchemePolicy::browser_default();
    let mut current_url = validate_download_url(&job.url)?;
    let mut redirect_count = 0_usize;
    let mut want_range = job.accept_ranges && job.resume_from > 0;
    let mut send_if_range = want_range;
    let mut range_retried_full = false;

    loop {
        if job.flags.cancel.load(Ordering::Acquire) {
            return Ok(TransferOutcome::Cancelled);
        }
        if job.flags.pause.load(Ordering::Acquire) {
            return Ok(TransferOutcome::Paused {
                bytes: job.resume_from,
                total_bytes: None,
            });
        }

        // On non-`servo-engine` builds, `rustls` lives inside `helix-network`, so delegate HTTPS
        // through `helix_network::http_fetch_with_options` (full TLS + redirect + range validation).
        #[cfg(not(feature = "servo-engine"))]
        if current_url.scheme() == "https" {
            return execute_https_via_helix_network(job, &current_url, &policy, want_range);
        }

        let hop_res = open_stream_and_read_head(
            &current_url,
            if want_range { job.resume_from } else { 0 },
            if send_if_range {
                job.etag.as_deref()
            } else {
                None
            },
            if send_if_range {
                job.last_modified.as_deref()
            } else {
                None
            },
            &job.flags,
        )?;

        let Some((mut reader, head, initial_body)) = hop_res else {
            return if job.flags.cancel.load(Ordering::Acquire) {
                Ok(TransferOutcome::Cancelled)
            } else {
                Ok(TransferOutcome::Paused {
                    bytes: job.resume_from,
                    total_bytes: None,
                })
            };
        };

        if matches!(head.status, 301 | 302 | 303 | 307 | 308) {
            if let Some(loc) = head.header("location") {
                redirect_count += 1;
                if redirect_count > MAX_REDIRECT_HOPS {
                    return Err(format!("too many redirects (> {MAX_REDIRECT_HOPS})"));
                }
                let next_raw = current_url
                    .join(loc.trim())
                    .map_err(|e| format!("invalid redirect Location '{loc}': {e}"))?;
                let next_checked = validate_download_url(next_raw.as_str())?;
                validate_download_redirect(&current_url, &next_checked)?;
                let from_h = HelixUrl::parse(current_url.as_str())
                    .map_err(|e| format!("redirect origin invalid: {e}"))?;
                let to_h = HelixUrl::parse(next_checked.as_str())
                    .map_err(|e| format!("redirect target invalid: {e}"))?;
                validate_redirect(&from_h, &to_h, &policy).map_err(|e| e.to_string())?;
                if next_checked.origin() != current_url.origin() {
                    send_if_range = false;
                }
                current_url = next_checked;
                continue;
            }
        }

        if head.status == 416 && want_range && !range_retried_full {
            want_range = false;
            range_retried_full = true;
            continue;
        }
        if !matches!(head.status, 200 | 206) {
            return Err(format!("HTTP {} {}", head.status, head.reason));
        }

        let accept_ranges = head
            .header("accept-ranges")
            .is_some_and(|v| v.to_ascii_lowercase().contains("bytes"));
        let etag = head.header("etag").map(ToOwned::to_owned);
        let last_modified = head.header("last-modified").map(ToOwned::to_owned);
        let is_chunked = head
            .header("transfer-encoding")
            .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
        let content_length = head.strict_content_length()?;
        if is_chunked && content_length.is_some() {
            return Err(String::from(
                "conflicting Content-Length and Transfer-Encoding: chunked",
            ));
        }

        let (append_mode, restarted, start_offset, total_bytes) =
            if head.status == 206 && want_range {
                let cr_total = head
                    .header("content-range")
                    .and_then(parse_content_range_total);
                let cr_start = head
                    .header("content-range")
                    .and_then(parse_content_range_start);
                if let Some(s) = cr_start {
                    if s != job.resume_from {
                        return Err(format!(
                            "server Content-Range offset {s} != requested {}",
                            job.resume_from
                        ));
                    }
                }
                let total =
                    cr_total.or_else(|| content_length.map(|n| n.saturating_add(job.resume_from)));
                (true, false, job.resume_from, total)
            } else {
                // Server replied 200 OK instead of 206 — restart cleanly from byte 0.
                (false, want_range, 0_u64, content_length)
            };

        let (mut active_name, mut active_dest, mut active_temp, mut dangerous) = (
            job.filename.clone(),
            job.dest_path.clone(),
            job.temp_path.clone(),
            is_dangerous_download_extension(&job.filename),
        );
        let mut renamed_paths = false;
        if job.filename_from_url && start_offset == 0 {
            if let Some(cd) = head.header("content-disposition") {
                if let Some(cd_name) = parse_content_disposition_filename(cd) {
                    if let Ok((new_name, new_dest)) = allocate_unique_path(&job.dest_dir, &cd_name)
                    {
                        if new_dest != active_dest {
                            let _ = fs::remove_file(&active_temp);
                            active_temp = temp_path_for(&new_dest);
                            active_dest = new_dest;
                            active_name = new_name;
                            dangerous = is_dangerous_download_extension(&active_name);
                            renamed_paths = true;
                        }
                    }
                }
            }
        }

        let _ = job.tx.send(WorkerEvent::Started(Box::new(StartedInfo {
            id: job.id,
            final_url: current_url.as_str().to_owned(),
            filename: renamed_paths.then_some(active_name.clone()),
            dest_path: renamed_paths.then_some(active_dest.clone()),
            temp_path: renamed_paths.then_some(active_temp.clone()),
            dangerous_warning: renamed_paths.then_some(dangerous),
            total_bytes,
            accept_ranges: accept_ranges || head.status == 206,
            etag,
            last_modified,
            redirect_count: redirect_count as u8,
            restarted,
        })));

        let mut file = if append_mode {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&active_temp)
                .map_err(|e| format!("open temp for append: {e}"))?
        } else {
            File::create(&active_temp).map_err(|e| format!("create temp file: {e}"))?
        };

        let mut tracker = SpeedTracker::new(start_offset);
        let outcome = if is_chunked {
            stream_chunked_body(
                &mut *reader,
                &initial_body,
                &mut file,
                &mut tracker,
                total_bytes,
                job,
            )?
        } else {
            stream_plain_body(
                &mut *reader,
                &initial_body,
                &mut file,
                &mut tracker,
                content_length,
                job,
            )?
        };

        match outcome {
            StreamEnd::Done(final_bytes) => {
                file.flush().map_err(|e| format!("flush temp: {e}"))?;
                file.sync_all().map_err(|e| format!("sync temp: {e}"))?;
                drop(file);
                // Apply Mark-of-the-Web ADS onto the temp file BEFORE atomic rename so the
                // final path is never exposed without ZoneId=3 on NTFS.
                let motw = match apply_mark_of_the_web(&active_temp, current_url.as_str()) {
                    Ok(()) => cfg!(windows),
                    Err(err) => {
                        if std::env::var_os("HELIX_LOG").is_some() {
                            eprintln!("HELIX_DOWNLOAD_MOTW_WARN: {err}");
                        }
                        false
                    }
                };
                let (final_name, final_path) =
                    finalize_temp_file(&job.dest_dir, &active_name, &active_temp, &active_dest)?;
                return Ok(TransferOutcome::Completed {
                    bytes: final_bytes,
                    final_url: current_url.as_str().to_owned(),
                    dangerous_warning: is_dangerous_download_extension(&final_name),
                    filename: final_name,
                    dest_path: final_path,
                    motw_applied: motw,
                });
            }
            StreamEnd::Paused(bytes) => {
                let _ = file.flush();
                return Ok(TransferOutcome::Paused { bytes, total_bytes });
            }
            StreamEnd::Cancelled => {
                drop(file);
                let _ = fs::remove_file(&active_temp);
                return Ok(TransferOutcome::Cancelled);
            }
        }
    }
}

#[cfg(not(feature = "servo-engine"))]
fn execute_https_via_helix_network(
    job: &DownloadJob,
    url: &Url,
    policy: &SchemePolicy,
    want_range: bool,
) -> Result<TransferOutcome, String> {
    let tls_cfg = helix_network::build_default_tls_config().map_err(|e| e.to_string())?;
    let helix_url = HelixUrl::parse(url.as_str()).map_err(|e| e.to_string())?;
    let mut headers = Vec::new();
    if want_range {
        headers.push(HttpHeader {
            name: String::from("range"),
            value: format!("bytes={}-", job.resume_from),
        });
        if let Some(ref etag) = job.etag {
            headers.push(HttpHeader {
                name: String::from("if-range"),
                value: etag.clone(),
            });
        } else if let Some(ref lm) = job.last_modified {
            headers.push(HttpHeader {
                name: String::from("if-range"),
                value: lm.clone(),
            });
        }
    }
    let limits = NetworkLimits {
        max_redirects: MAX_REDIRECT_HOPS,
        max_response_bytes: MAX_HTTPS_FALLBACK_BYTES,
        connect_timeout: CONNECT_TIMEOUT,
        read_timeout: IDLE_TIMEOUT,
        total_timeout: Duration::from_secs(120),
        ..NetworkLimits::default()
    };
    let cancel_src = CancellationSource::new();
    if job.flags.cancel.load(Ordering::Acquire) {
        return Ok(TransferOutcome::Cancelled);
    }
    let resp = helix_network::http_fetch_with_options(
        &helix_url,
        HttpMethod::Get,
        &headers,
        None,
        None,
        MAX_HTTPS_FALLBACK_BYTES,
        limits,
        policy,
        &tls_cfg,
        &cancel_src.token(),
    )
    .map_err(|e| e.to_string())?;

    if resp.final_url.scheme() == "http" && url.scheme() == "https" {
        return Err(String::from(
            "download redirect blocked: HTTPS to HTTP downgrade",
        ));
    }
    if !matches!(resp.status, 200 | 206) {
        return Err(format!("HTTP {} {}", resp.status, resp.reason));
    }
    let append_mode = resp.status == 206 && want_range;
    let mut file = if append_mode {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&job.temp_path)
            .map_err(|e| format!("open temp for append: {e}"))?
    } else {
        File::create(&job.temp_path).map_err(|e| format!("create temp file: {e}"))?
    };
    file.write_all(&resp.body)
        .map_err(|e| format!("write temp file: {e}"))?;
    file.flush().map_err(|e| format!("flush temp: {e}"))?;
    file.sync_all().map_err(|e| format!("sync temp: {e}"))?;
    let total = if append_mode {
        job.resume_from.saturating_add(resp.body.len() as u64)
    } else {
        resp.body.len() as u64
    };
    drop(file);
    let motw = match apply_mark_of_the_web(&job.temp_path, resp.final_url.as_str()) {
        Ok(()) => cfg!(windows),
        Err(err) => {
            if std::env::var_os("HELIX_LOG").is_some() {
                eprintln!("HELIX_DOWNLOAD_MOTW_WARN: {err}");
            }
            false
        }
    };
    let (final_name, final_path) =
        finalize_temp_file(&job.dest_dir, &job.filename, &job.temp_path, &job.dest_path)?;
    Ok(TransferOutcome::Completed {
        bytes: total,
        final_url: resp.final_url.as_str().to_owned(),
        dangerous_warning: is_dangerous_download_extension(&final_name),
        filename: final_name,
        dest_path: final_path,
        motw_applied: motw,
    })
}

fn finalize_temp_file(
    dest_dir: &Path,
    preferred_name: &str,
    temp_path: &Path,
    preferred_dest: &Path,
) -> Result<(String, PathBuf), String> {
    if !preferred_dest.exists() && fs::rename(temp_path, preferred_dest).is_ok() {
        return Ok((preferred_name.to_owned(), preferred_dest.to_path_buf()));
    }
    let (next_name, next_dest) = allocate_unique_path(dest_dir, preferred_name)?;
    fs::rename(temp_path, &next_dest).map_err(|e| format!("finalize download rename: {e}"))?;
    Ok((next_name, next_dest))
}

struct ParsedHead {
    status: u16,
    reason: String,
    headers: Vec<(String, String)>,
}

impl ParsedHead {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn strict_content_length(&self) -> Result<Option<u64>, String> {
        let mut parsed_len: Option<u64> = None;
        for (k, v) in &self.headers {
            if !k.eq_ignore_ascii_case("content-length") {
                continue;
            }
            let val = parse_strict_content_length(v)
                .ok_or_else(|| format!("malformed Content-Length header '{v}'"))?;
            if let Some(prev) = parsed_len {
                if prev != val {
                    return Err(String::from("conflicting duplicate Content-Length headers"));
                }
            } else {
                parsed_len = Some(val);
            }
        }
        Ok(parsed_len)
    }
}

type OpenedStreamHead = (Box<dyn Read>, ParsedHead, Vec<u8>);

fn open_stream_and_read_head(
    url: &Url,
    range_offset: u64,
    etag: Option<&str>,
    last_modified: Option<&str>,
    flags: &WorkerFlags,
) -> Result<Option<OpenedStreamHead>, String> {
    let host = url
        .host_str()
        .ok_or_else(|| String::from("download URL missing host"))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| String::from("download URL missing port"))?;
    let tcp = connect_tcp(host, port, flags)?;
    let _ = tcp.set_read_timeout(Some(SOCKET_POLL_TIMEOUT));
    let _ = tcp.set_write_timeout(Some(CONNECT_TIMEOUT));

    let request = build_http_get_request(url, host, port, range_offset, etag, last_modified);
    let mut reader: Box<dyn Read> = if url.scheme() == "https" {
        #[cfg(feature = "servo-engine")]
        {
            let tls_cfg = helix_network::build_default_tls_config().map_err(|e| e.to_string())?;
            let server_name = rustls::pki_types::ServerName::try_from(host.to_owned())
                .map_err(|e| format!("invalid TLS server name '{host}': {e}"))?;
            let conn = rustls::ClientConnection::new(tls_cfg, server_name)
                .map_err(|e| format!("TLS init: {e}"))?;
            let mut tls_stream = rustls::StreamOwned::new(conn, tcp);
            tls_stream
                .write_all(request.as_bytes())
                .map_err(|e| format!("TLS write request: {e}"))?;
            tls_stream
                .flush()
                .map_err(|e| format!("TLS flush request: {e}"))?;
            Box::new(tls_stream)
        }
        #[cfg(not(feature = "servo-engine"))]
        {
            return Err(String::from(
                "HTTPS streaming requires servo-engine feature",
            ));
        }
    } else {
        let mut plain = tcp;
        plain
            .write_all(request.as_bytes())
            .map_err(|e| format!("HTTP write request: {e}"))?;
        plain
            .flush()
            .map_err(|e| format!("HTTP flush request: {e}"))?;
        Box::new(plain)
    };

    let Some((head, initial)) = read_http_head(&mut *reader, flags)? else {
        return Ok(None);
    };
    Ok(Some((reader, head, initial)))
}

fn connect_tcp(host: &str, port: u16, flags: &WorkerFlags) -> Result<TcpStream, String> {
    let addrs = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolve '{host}:{port}': {e}"))?;
    let mut last_err = None;
    for addr in addrs {
        if flags.cancel.load(Ordering::Acquire) || flags.pause.load(Ordering::Acquire) {
            return Err(String::from("transfer interrupted before connect"));
        }
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_err = Some(e),
        }
    }
    Err(match last_err {
        Some(e) => format!("connect '{host}:{port}': {e}"),
        None => format!("no addresses resolved for '{host}:{port}'"),
    })
}

fn build_http_get_request(
    url: &Url,
    host: &str,
    port: u16,
    range_offset: u64,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> String {
    use std::fmt::Write as _;
    let default_port = if url.scheme() == "https" { 443 } else { 80 };
    let host_hdr = if port == default_port {
        host.to_owned()
    } else {
        format!("{host}:{port}")
    };
    let mut target = if url.path().is_empty() {
        String::from("/")
    } else {
        url.path().to_owned()
    };
    if let Some(q) = url.query() {
        target.push('?');
        target.push_str(q);
    }
    let mut req = format!(
        "GET {target} HTTP/1.1\r\nHost: {host_hdr}\r\nUser-Agent: Helix/0.1\r\nAccept: */*\r\nAccept-Encoding: identity\r\nConnection: close\r\n"
    );
    if range_offset > 0 {
        let _ = write!(req, "Range: bytes={range_offset}-\r\n");
        if let Some(tag) = etag.filter(|s| !s.chars().any(char::is_control)) {
            let _ = write!(req, "If-Range: {tag}\r\n");
        } else if let Some(lm) = last_modified.filter(|s| !s.chars().any(char::is_control)) {
            let _ = write!(req, "If-Range: {lm}\r\n");
        }
    }
    req.push_str("\r\n");
    req
}

fn read_http_head(
    reader: &mut dyn Read,
    flags: &WorkerFlags,
) -> Result<Option<(ParsedHead, Vec<u8>)>, String> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0_u8; 4096];
    let mut last_io = Instant::now();
    loop {
        if flags.cancel.load(Ordering::Acquire) || flags.pause.load(Ordering::Acquire) {
            return Ok(None);
        }
        if last_io.elapsed() > IDLE_TIMEOUT {
            return Err(String::from("timed out waiting for HTTP headers"));
        }
        match reader.read(&mut tmp) {
            Ok(0) => return Err(String::from("connection closed before headers completed")),
            Ok(n) => {
                last_io = Instant::now();
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = parse_head_bytes(&buf[..pos])?;
                    let initial = buf[pos + 4..].to_vec();
                    return Ok(Some((head, initial)));
                }
                if buf.len() > MAX_HEADER_BYTES {
                    return Err(String::from("HTTP response headers exceeded limit"));
                }
            }
            Err(e) if is_retryable_io(&e) => {}
            Err(e) => return Err(format!("read HTTP headers: {e}")),
        }
    }
}

fn parse_head_bytes(raw: &[u8]) -> Result<ParsedHead, String> {
    let text = std::str::from_utf8(raw).map_err(|_| String::from("non-UTF-8 response headers"))?;
    let mut lines = text.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| String::from("empty HTTP status line"))?;
    if !status_line.starts_with("HTTP/1.") {
        return Err(format!("unsupported HTTP status line: '{status_line}'"));
    }
    let rest = status_line
        .split_once(' ')
        .map(|(_, r)| r)
        .ok_or_else(|| String::from("missing HTTP status code"))?;
    let (code_s, reason) = rest
        .split_once(' ')
        .map_or((rest, ""), |(c, r)| (c, r.trim()));
    if code_s.len() != 3 || !code_s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid HTTP status code '{code_s}'"));
    }
    let status = code_s
        .parse::<u16>()
        .map_err(|_| format!("invalid HTTP status code '{code_s}'"))?;
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if headers.len() >= MAX_HEADERS {
            return Err(String::from("too many HTTP response headers"));
        }
        let Some((name, val)) = line.split_once(':') else {
            continue;
        };
        headers.push((name.trim().to_ascii_lowercase(), val.trim().to_owned()));
    }
    Ok(ParsedHead {
        status,
        reason: reason.to_owned(),
        headers,
    })
}

fn parse_content_range_start(value: &str) -> Option<u64> {
    let rest = value.trim().strip_prefix("bytes ")?;
    let (range_part, _) = rest.split_once('/')?;
    let (start_s, _) = range_part.split_once('-')?;
    parse_strict_content_length(start_s)
}

fn parse_content_range_total(value: &str) -> Option<u64> {
    let rest = value.trim().strip_prefix("bytes ")?;
    let (_, total_s) = rest.split_once('/')?;
    let trimmed = total_s.trim();
    if trimmed == "*" {
        None
    } else {
        parse_strict_content_length(trimmed)
    }
}

enum StreamEnd {
    Done(u64),
    Paused(u64),
    Cancelled,
}

struct SpeedTracker {
    bytes: u64,
    window_start: Instant,
    window_bytes: u64,
    last_emit: Instant,
    speed_bps: u64,
}

impl SpeedTracker {
    fn new(start_bytes: u64) -> Self {
        let now = Instant::now();
        Self {
            bytes: start_bytes,
            window_start: now,
            window_bytes: 0,
            last_emit: now,
            speed_bps: 0,
        }
    }

    fn record(&mut self, n: u64, total: Option<u64>, job: &DownloadJob) {
        self.bytes = self.bytes.saturating_add(n);
        self.window_bytes = self.window_bytes.saturating_add(n);
        let elapsed = self.window_start.elapsed();
        if elapsed >= Duration::from_millis(250) {
            let secs = elapsed.as_secs_f64().max(0.001);
            let instant_bps = (self.window_bytes as f64 / secs) as u64;
            self.speed_bps = if self.speed_bps == 0 {
                instant_bps
            } else {
                (self.speed_bps * 3 + instant_bps) / 4
            };
            self.window_start = Instant::now();
            self.window_bytes = 0;
        }
        if self.last_emit.elapsed() >= Duration::from_millis(120) {
            self.last_emit = Instant::now();
            let _ = job.tx.send(WorkerEvent::Progress {
                id: job.id,
                bytes_received: self.bytes,
                total_bytes: total,
                speed_bytes_per_sec: self.speed_bps,
            });
        }
    }
}

fn stream_plain_body(
    reader: &mut dyn Read,
    initial: &[u8],
    file: &mut File,
    tracker: &mut SpeedTracker,
    expected_len: Option<u64>,
    job: &DownloadJob,
) -> Result<StreamEnd, String> {
    let mut written_this_hop = 0_u64;
    if !initial.is_empty() {
        let take = expected_len.map_or(initial.len(), |exp| {
            let rem = exp.saturating_sub(written_this_hop);
            initial.len().min(rem as usize)
        });
        file.write_all(&initial[..take])
            .map_err(|e| format!("write temp: {e}"))?;
        written_this_hop = written_this_hop.saturating_add(take as u64);
        let total = expected_len.map(|n| n.saturating_add(tracker.bytes));
        tracker.record(take as u64, total, job);
        if expected_len.is_some_and(|exp| written_this_hop >= exp) {
            return Ok(StreamEnd::Done(tracker.bytes));
        }
    }

    let base_bytes = tracker.bytes.saturating_sub(written_this_hop);
    let total_known = expected_len.map(|n| base_bytes.saturating_add(n));
    let mut buf = [0_u8; STREAM_BUF_BYTES];
    let mut last_io = Instant::now();

    loop {
        if job.flags.cancel.load(Ordering::Acquire) {
            return Ok(StreamEnd::Cancelled);
        }
        if job.flags.pause.load(Ordering::Acquire) {
            return Ok(StreamEnd::Paused(tracker.bytes));
        }
        if last_io.elapsed() > IDLE_TIMEOUT {
            return Err(String::from("download stalled (idle timeout)"));
        }
        let max_read = expected_len.map_or(buf.len(), |exp| {
            let rem = exp.saturating_sub(written_this_hop);
            buf.len().min(rem as usize)
        });
        if max_read == 0 {
            return Ok(StreamEnd::Done(tracker.bytes));
        }
        match reader.read(&mut buf[..max_read]) {
            Ok(0) => {
                if let Some(exp) = expected_len {
                    if written_this_hop < exp {
                        return Err(format!(
                            "truncated download: received {written_this_hop} of {exp} bytes"
                        ));
                    }
                }
                return Ok(StreamEnd::Done(tracker.bytes));
            }
            Ok(n) => {
                last_io = Instant::now();
                file.write_all(&buf[..n])
                    .map_err(|e| format!("write temp: {e}"))?;
                written_this_hop = written_this_hop.saturating_add(n as u64);
                tracker.record(n as u64, total_known, job);
                if expected_len.is_some_and(|exp| written_this_hop >= exp) {
                    return Ok(StreamEnd::Done(tracker.bytes));
                }
            }
            Err(e) if is_retryable_io(&e) => {}
            Err(e) => return Err(format!("read download stream: {e}")),
        }
    }
}

struct ChunkReader<'a> {
    inner: &'a mut dyn Read,
    pending: Vec<u8>,
    pos: usize,
    last_io: Instant,
}

impl<'a> ChunkReader<'a> {
    fn new(inner: &'a mut dyn Read, initial: &[u8]) -> Self {
        Self {
            inner,
            pending: initial.to_vec(),
            pos: 0,
            last_io: Instant::now(),
        }
    }

    fn refill(&mut self, flags: &WorkerFlags) -> Result<Option<usize>, String> {
        let mut tmp = [0_u8; STREAM_BUF_BYTES];
        loop {
            if flags.cancel.load(Ordering::Acquire) || flags.pause.load(Ordering::Acquire) {
                return Ok(None);
            }
            if self.last_io.elapsed() > IDLE_TIMEOUT {
                return Err(String::from("chunked download stalled (idle timeout)"));
            }
            match self.inner.read(&mut tmp) {
                Ok(0) => return Ok(Some(0)),
                Ok(n) => {
                    self.last_io = Instant::now();
                    if self.pos > 0 {
                        self.pending.drain(0..self.pos);
                        self.pos = 0;
                    }
                    self.pending.extend_from_slice(&tmp[..n]);
                    return Ok(Some(n));
                }
                Err(e) if is_retryable_io(&e) => {}
                Err(e) => return Err(format!("read chunked stream: {e}")),
            }
        }
    }

    fn read_line_crlf(&mut self, flags: &WorkerFlags) -> Result<Option<String>, String> {
        loop {
            if let Some(rel) = self.pending[self.pos..]
                .windows(2)
                .position(|w| w == b"\r\n")
            {
                let end = self.pos + rel;
                let line = std::str::from_utf8(&self.pending[self.pos..end])
                    .map_err(|_| String::from("non-UTF-8 chunk size line"))?
                    .to_owned();
                self.pos = end + 2;
                return Ok(Some(line));
            }
            if self.pending.len() - self.pos > MAX_HEADER_BYTES {
                return Err(String::from("chunk size line too long"));
            }
            match self.refill(flags)? {
                None => return Ok(None),
                Some(0) => return Err(String::from("truncated chunk size line")),
                Some(_) => {}
            }
        }
    }

    fn read_chunk_bytes(
        &mut self,
        max: usize,
        flags: &WorkerFlags,
    ) -> Result<Option<Vec<u8>>, String> {
        if self.pos >= self.pending.len() {
            match self.refill(flags)? {
                None => return Ok(None),
                Some(0) => return Err(String::from("truncated chunk payload")),
                Some(_) => {}
            }
        }
        let avail = (self.pending.len() - self.pos).min(max);
        let slice = self.pending[self.pos..self.pos + avail].to_vec();
        self.pos += avail;
        Ok(Some(slice))
    }

    fn consume_crlf(&mut self, flags: &WorkerFlags) -> Result<bool, String> {
        while self.pending.len() - self.pos < 2 {
            match self.refill(flags)? {
                None => return Ok(false),
                Some(0) => return Err(String::from("missing CRLF after chunk payload")),
                Some(_) => {}
            }
        }
        if &self.pending[self.pos..self.pos + 2] != b"\r\n" {
            return Err(String::from("invalid chunk terminator"));
        }
        self.pos += 2;
        Ok(true)
    }
}

fn stream_chunked_body(
    reader: &mut dyn Read,
    initial: &[u8],
    file: &mut File,
    tracker: &mut SpeedTracker,
    total_bytes: Option<u64>,
    job: &DownloadJob,
) -> Result<StreamEnd, String> {
    let mut cr = ChunkReader::new(reader, initial);
    loop {
        if job.flags.cancel.load(Ordering::Acquire) {
            return Ok(StreamEnd::Cancelled);
        }
        if job.flags.pause.load(Ordering::Acquire) {
            return Ok(StreamEnd::Paused(tracker.bytes));
        }
        let Some(size_line) = cr.read_line_crlf(&job.flags)? else {
            return Ok(if job.flags.cancel.load(Ordering::Acquire) {
                StreamEnd::Cancelled
            } else {
                StreamEnd::Paused(tracker.bytes)
            });
        };
        let mut remaining = parse_strict_chunk_size(&size_line)?;
        if remaining == 0 {
            return Ok(StreamEnd::Done(tracker.bytes));
        }
        while remaining > 0 {
            let want = remaining.min(STREAM_BUF_BYTES);
            let Some(bytes) = cr.read_chunk_bytes(want, &job.flags)? else {
                return Ok(if job.flags.cancel.load(Ordering::Acquire) {
                    StreamEnd::Cancelled
                } else {
                    StreamEnd::Paused(tracker.bytes)
                });
            };
            file.write_all(&bytes)
                .map_err(|e| format!("write chunked temp: {e}"))?;
            remaining = remaining.saturating_sub(bytes.len());
            tracker.record(bytes.len() as u64, total_bytes, job);
        }
        if !cr.consume_crlf(&job.flags)? {
            return Ok(if job.flags.cancel.load(Ordering::Acquire) {
                StreamEnd::Cancelled
            } else {
                StreamEnd::Paused(tracker.bytes)
            });
        }
    }
}

fn is_retryable_io(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}
