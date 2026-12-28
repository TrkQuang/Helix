//! Persistent privacy, Clear Browsing Data, and Keyboard Shortcuts reference model.
//!
//! Strictly `#![forbid(unsafe_code)]`.

/// Time window for Clear Browsing Data (`Ctrl+Shift+Del`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ClearTimeRange {
    /// Past 1 hour.
    LastHour,
    /// Past 24 hours.
    Last24Hours,
    /// Past 7 days.
    Last7Days,
    /// All recorded data.
    #[default]
    AllTime,
}

impl ClearTimeRange {
    /// All ranges in display order.
    pub const ALL: [Self; 4] = [
        Self::LastHour,
        Self::Last24Hours,
        Self::Last7Days,
        Self::AllTime,
    ];

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::LastHour => "Last hour",
            Self::Last24Hours => "Last 24 hours",
            Self::Last7Days => "Last 7 days",
            Self::AllTime => "All time",
        }
    }

    /// Epoch millisecond cutoff (`0` means clear all entries).
    pub const fn cutoff_epoch_ms(self, now_epoch_ms: u64) -> u64 {
        match self {
            Self::LastHour => now_epoch_ms.saturating_sub(3_600_000),
            Self::Last24Hours => now_epoch_ms.saturating_sub(86_400_000),
            Self::Last7Days => now_epoch_ms.saturating_sub(7 * 86_400_000),
            Self::AllTime => 0,
        }
    }
}

/// User selection in the Clear Browsing Data dialog (`Ctrl+Shift+Del`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClearDataOptions {
    /// Time window to purge.
    pub range: ClearTimeRange,
    /// Clear browsing history.
    pub history: bool,
    /// Clear cookies & site data.
    pub cookies_and_site_data: bool,
    /// Clear HTTP/image disk cache.
    pub cache: bool,
    /// Clear download records list (does not delete downloaded files on disk).
    pub downloads: bool,
}

impl Default for ClearDataOptions {
    fn default() -> Self {
        Self {
            range: ClearTimeRange::AllTime,
            history: true,
            cookies_and_site_data: true,
            cache: true,
            downloads: true,
        }
    }
}

/// Built-in keyboard shortcuts reference table shown in Settings.
pub const KEYBOARD_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+T", "New tab"),
    ("Ctrl+W", "Close tab"),
    ("Ctrl+Shift+T", "Reopen closed tab"),
    ("Ctrl+N", "New window"),
    ("Ctrl+Shift+N", "New private window"),
    ("Ctrl+L / Ctrl+K", "Focus address bar"),
    ("F6 / Shift+F6", "Cycle focus zones"),
    ("Tab / Shift+Tab", "Move focus inside zone"),
    ("Ctrl+R / F5", "Reload page"),
    ("Ctrl+D", "Bookmark active page"),
    ("Ctrl+Shift+B", "Toggle bookmarks bar"),
    ("Ctrl+Shift+O", "Bookmarks manager"),
    ("Ctrl+H", "History"),
    ("Ctrl+J", "Downloads"),
    ("Ctrl+F", "Find in page"),
    ("Ctrl+U", "View page source"),
    ("Ctrl+S", "Save page"),
    ("Ctrl+Shift+E", "Toggle sidebar"),
    ("Ctrl+Shift+Del", "Clear browsing data"),
    ("Ctrl++ / - / 0", "Zoom in / out / reset (per domain)"),
    ("F11", "Toggle fullscreen"),
    ("F12", "Toggle DevTools"),
    ("Alt+S", "Toggle Helix Shields"),
];

/// Identifies which Settings text field currently owns `ImeFocusKind::SettingsInput`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SettingsInputTarget {
    /// No Settings input field is active.
    #[default]
    None,
    /// Filtering saved Password Vault entries.
    VaultSearch,
    /// Renaming a profile identified by `id`.
    ProfileRename(String),
}

/// Read-only view row for one profile in `Page::Profile`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRowView {
    /// Profile identifier (`[a-z0-9_-]{1..32}`).
    pub id: String,
    /// User-facing display name.
    pub name: String,
    /// Accent display label (e.g., `"Helix Purple"`).
    pub accent_name: String,
    /// Avatar badge text.
    pub avatar: String,
    /// Whether this profile is currently active in this window.
    pub is_active: bool,
    /// True when this session is an ephemeral Guest profile.
    pub is_guest: bool,
}

/// Snapshot synced from `ProfileRegistry` / `GuestProfileSession` for painting `Page::Profile`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfilesPanelView {
    /// True when running an ephemeral Guest session.
    pub is_guest: bool,
    /// Active profile identifier.
    pub active_id: String,
    /// All registered profiles (empty or single guest entry in Guest mode).
    pub profiles: Vec<ProfileRowView>,
}

/// Read-only view row for one saved credential in `Page::Passwords`.
///
/// Never stores plaintext passwords unless explicitly revealed after user confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasswordRowView {
    /// Stable entry ID inside `PasswordVault`.
    pub id: u64,
    /// Exact normalized `https://` origin.
    pub origin: String,
    /// Username or email.
    pub username: String,
    /// Revealed password when user explicitly confirmed reveal for this row only.
    pub revealed_password: Option<String>,
}

/// Pending save/update credential prompt snapshot synced from `PasswordVault::prompt_state`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingPasswordPromptView {
    /// Exact normalized `https://` origin.
    pub origin: String,
    /// Username or email.
    pub username: String,
    /// `true` when updating an existing credential, `false` for a new save.
    pub is_update: bool,
}

/// Snapshot synced from `PasswordVault` for painting `Page::Passwords`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasswordVaultPanelView {
    /// Opt-in flag (`BrowserSettings::password_manager_enabled`, default `false`).
    pub enabled: bool,
    /// True when in Private or Guest mode (zero disk writes, zero prompts).
    pub private_or_guest: bool,
    /// Active search query filter (case-insensitive substring on origin/username).
    pub search_query: String,
    /// Filtered credential summaries (metadata only unless explicitly revealed).
    pub entries: Vec<PasswordRowView>,
    /// Total entries stored in the vault before filtering.
    pub total_entries: usize,
    /// Origins marked "Never save" for this profile.
    pub never_origins: Vec<String>,
    /// Active Save/Update prompt if any.
    pub pending_prompt: Option<PendingPasswordPromptView>,
    /// True when the user clicked "Export CSV..." and must confirm the security warning.
    pub export_warning_pending: bool,
    /// Entry ID currently revealed after explicit confirmation, if any.
    pub revealed_id: Option<u64>,
}
