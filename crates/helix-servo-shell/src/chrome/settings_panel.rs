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
