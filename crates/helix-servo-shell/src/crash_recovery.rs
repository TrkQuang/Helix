//! Dirty-exit crash recovery marker, recovery banner, and per-tab crash state.
//!
//! Strictly `#![forbid(unsafe_code)]`, zero regex, zero disk writes in private/guest mode.
//! Persists `<profile_dir>/session_health.tsv` atomically on startup (`state=running`)
//! and clean shutdown (`state=clean`).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::user_data::{atomic_write_text, SessionSnapshot};

/// File name inside `<profile_dir>` tracking clean vs dirty browser exit state.
pub const SESSION_HEALTH_FILE: &str = "session_health.tsv";

/// Maximum file size permitted when reading `session_health.tsv`.
const MAX_HEALTH_FILE_BYTES: usize = 4096;

/// Maximum tab URLs carried in a [`CrashRecoveryBanner`].
pub const MAX_RECOVERY_URLS: usize = 100;

/// Vietnamese banner message shown after an unclean shutdown.
pub const CRASH_BANNER_MESSAGE_VI: &str =
    "Helix vừa đóng đột ngột — Khôi phục các tab trước đó?";

/// Vietnamese restore button label.
pub const CRASH_BANNER_RESTORE_VI: &str = "Khôi phục";

/// Vietnamese dismiss button label.
pub const CRASH_BANNER_DISMISS_VI: &str = "Bỏ qua";

/// Vietnamese tab-crash reload button label.
pub const TAB_CRASH_RELOAD_VI: &str = "Tải lại tab";

/// Vietnamese tab-crash title label.
pub const TAB_CRASH_TITLE_VI: &str = "Tab này đã gặp sự cố";

/// Vietnamese tab-crash subtitle explaining sibling tabs remain unaffected.
pub const TAB_CRASH_SUBTITLE_VI: &str =
    "Các tab khác vẫn hoạt động bình thường. Bạn có thể tải lại tab này.";

/// Exit health state recorded in `session_health.tsv`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ExitHealthState {
    /// Browser session is currently running (if observed on next launch, previous exit was dirty).
    Running,
    /// Browser shut down cleanly.
    #[default]
    Clean,
}

impl ExitHealthState {
    /// Stable lowercase TSV label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Clean => "clean",
        }
    }

    /// Parses a persisted state label.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "running" => Some(Self::Running),
            "clean" => Some(Self::Clean),
            _ => None,
        }
    }
}

/// Atomic health marker persisted to `<profile_dir>/session_health.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionHealthMarker {
    /// Recorded session state (`running` while active, `clean` after graceful exit).
    pub state: ExitHealthState,
    /// Process ID that wrote the marker.
    pub pid: u32,
    /// Unix epoch timestamp in seconds when the marker was written.
    pub timestamp_secs: u64,
}

impl SessionHealthMarker {
    /// Creates a `running` marker for the current process and timestamp.
    pub fn running_now(pid: u32) -> Self {
        Self {
            state: ExitHealthState::Running,
            pid,
            timestamp_secs: now_epoch_secs(),
        }
    }

    /// Creates a `clean` marker for the current process and timestamp.
    pub fn clean_now(pid: u32) -> Self {
        Self {
            state: ExitHealthState::Clean,
            pid,
            timestamp_secs: now_epoch_secs(),
        }
    }

    /// Returns `true` when this marker indicates the previous browser session crashed or was killed.
    pub const fn is_dirty_exit(&self) -> bool {
        matches!(self.state, ExitHealthState::Running)
    }

    /// Serializes the marker into single-line TSV format (`state=...\tpid=...\tts=...\n`).
    pub fn serialize(&self) -> String {
        format!(
            "state={}\tpid={}\tts={}\n",
            self.state.as_str(),
            self.pid,
            self.timestamp_secs
        )
    }

    /// Parses a `session_health.tsv` payload.
    ///
    /// Returns `None` if `state` is missing or invalid.
    pub fn deserialize(raw: &str) -> Option<Self> {
        let line = raw.lines().find(|l| !l.trim().is_empty())?;
        let mut state: Option<ExitHealthState> = None;
        let mut pid = 0_u32;
        let mut ts = 0_u64;
        for field in line.split('\t') {
            let Some((k, v)) = field.split_once('=') else {
                continue;
            };
            match k.trim() {
                "state" => state = ExitHealthState::parse(v),
                "pid" => pid = v.trim().parse::<u32>().unwrap_or(0),
                "ts" => ts = v.trim().parse::<u64>().unwrap_or(0),
                _ => {}
            }
        }
        Some(Self {
            state: state?,
            pid,
            timestamp_secs: ts,
        })
    }

    /// Full path to `session_health.tsv` inside `profile_dir`.
    pub fn file_path(profile_dir: &Path) -> std::path::PathBuf {
        profile_dir.join(SESSION_HEALTH_FILE)
    }

    /// Reads the existing marker from `<profile_dir>/session_health.tsv`, if present and bounded.
    pub fn load_from_dir(profile_dir: &Path) -> Option<Self> {
        let path = Self::file_path(profile_dir);
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.file_type().is_symlink() || meta.len() > MAX_HEALTH_FILE_BYTES as u64 {
            return None;
        }
        let text = std::fs::read_to_string(&path).ok()?;
        Self::deserialize(&text)
    }

    /// Persists the marker atomically unless `private_mode` or `is_guest` is `true`.
    ///
    /// Returns `Ok(false)` with zero filesystem I/O in Private or Guest mode.
    pub fn save_to_dir(
        &self,
        profile_dir: &Path,
        private_mode: bool,
        is_guest: bool,
    ) -> Result<bool, String> {
        if private_mode || is_guest {
            return Ok(false);
        }
        let path = Self::file_path(profile_dir);
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(String::from(
                "refusing to overwrite symlinked session_health.tsv",
            ));
        }
        atomic_write_text(&path, &self.serialize())?;
        Ok(true)
    }

    /// Checks whether the previous exit in `profile_dir` was dirty and immediately marks
    /// the current session as `running` (skipped completely in Private or Guest mode).
    ///
    /// Returns `Some(previous_marker)` when the previous session exited uncleanly.
    pub fn check_and_mark_running(
        profile_dir: &Path,
        pid: u32,
        private_mode: bool,
        is_guest: bool,
    ) -> Result<Option<Self>, String> {
        if private_mode || is_guest {
            return Ok(None);
        }
        let prev = Self::load_from_dir(profile_dir);
        let current = Self::running_now(pid);
        current.save_to_dir(profile_dir, false, false)?;
        Ok(prev.filter(Self::is_dirty_exit))
    }

    /// Marks the session as cleanly closed (no-op in Private or Guest mode).
    pub fn mark_clean(
        profile_dir: &Path,
        pid: u32,
        private_mode: bool,
        is_guest: bool,
    ) -> Result<bool, String> {
        Self::clean_now(pid).save_to_dir(profile_dir, private_mode, is_guest)
    }
}

/// Recovery prompt banner displayed after a dirty shutdown when restorable tabs exist.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashRecoveryBanner {
    /// Number of restorable tabs from the previous session.
    pub tab_count: usize,
    /// Filtered restorable tab URLs from the previous session.
    pub previous_urls: Vec<String>,
    /// Whether the banner is currently visible in the browser chrome.
    pub visible: bool,
}

impl CrashRecoveryBanner {
    /// Hidden empty banner.
    pub const fn hidden() -> Self {
        Self {
            tab_count: 0,
            previous_urls: Vec::new(),
            visible: false,
        }
    }

    /// Evaluates whether the crash recovery banner should be displayed on startup.
    ///
    /// Returns a hidden banner in Private/Guest mode, when the previous exit was clean,
    /// or when no restorable non-empty URLs exist.
    pub fn from_startup(
        previous_was_dirty: bool,
        private_mode: bool,
        is_guest: bool,
        snapshot: &SessionSnapshot,
    ) -> Self {
        if !previous_was_dirty || private_mode || is_guest {
            return Self::hidden();
        }
        let urls: Vec<String> = snapshot
            .urls
            .iter()
            .map(|u| u.trim())
            .filter(|u| !u.is_empty())
            .take(MAX_RECOVERY_URLS)
            .map(str::to_owned)
            .collect();
        if urls.is_empty() {
            return Self::hidden();
        }
        Self {
            tab_count: urls.len(),
            previous_urls: urls,
            visible: true,
        }
    }

    /// Localized prompt text shown inside the banner.
    pub const fn message_vi(&self) -> &'static str {
        CRASH_BANNER_MESSAGE_VI
    }

    /// Dismisses the banner without restoring tabs.
    pub fn dismiss(&mut self) {
        self.visible = false;
    }

    /// Consumes and hides the banner, returning the saved URLs to restore.
    pub fn take_urls_to_restore(&mut self) -> Vec<String> {
        self.visible = false;
        self.tab_count = 0;
        std::mem::take(&mut self.previous_urls)
    }
}

/// Per-tab crash state rendered as the Helix Purple Tab-Crash Surface.
///
/// Stored per tab ID so sibling tabs continue functioning unaffected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabCrashState {
    /// Identifier of the crashed tab.
    pub tab_id: u64,
    /// Bounded human-readable crash reason (sanitized single line).
    pub reason: String,
}

impl TabCrashState {
    /// Constructs a sanitized tab crash record (caps reason to 240 chars, removes control chars).
    pub fn new(tab_id: u64, reason: &str) -> Self {
        let cleaned: String = reason
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(240)
            .collect();
        let trimmed = cleaned.trim();
        Self {
            tab_id,
            reason: if trimmed.is_empty() {
                String::from("Renderer process exited unexpectedly")
            } else {
                trimmed.to_owned()
            },
        }
    }

    /// Primary headline for the Tab-Crash Surface.
    pub const fn title_vi(&self) -> &'static str {
        TAB_CRASH_TITLE_VI
    }

    /// Reassurance subtitle explaining other tabs remain healthy.
    pub const fn subtitle_vi(&self) -> &'static str {
        TAB_CRASH_SUBTITLE_VI
    }

    /// Clickable button label that triggers reloading only this tab.
    pub const fn reload_label_vi(&self) -> &'static str {
        TAB_CRASH_RELOAD_VI
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
