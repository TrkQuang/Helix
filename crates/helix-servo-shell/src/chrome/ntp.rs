//! Customizable Brave-style New Tab Page (NTP) state & widget toggles.
//!
//! Displays real Helix Shields lifetime statistics, editable Top Sites / Speed Dial tiles,
//! clock, quick search bar, and a distinct Private browsing view. Strictly `#![forbid(unsafe_code)]`.

/// Toggleable widgets on the New Tab Page.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NtpPrefs {
    /// Show Helix Shields lifetime statistics card (blocked count, est. data & time saved).
    pub show_stats: bool,
    /// Show Top Sites / Speed Dial tiles.
    pub show_top_sites: bool,
    /// Show local clock badge.
    pub show_clock: bool,
    /// Show centered search bar shortcut.
    pub show_search: bool,
}

impl Default for NtpPrefs {
    fn default() -> Self {
        Self {
            show_stats: true,
            show_top_sites: true,
            show_clock: true,
            show_search: true,
        }
    }
}

/// Formats estimated bytes saved cleanly (`B`, `KiB`, `MiB`, `GiB`).
pub fn format_bytes_saved(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats estimated time saved cleanly (`ms`, `s`, `m`).
pub fn format_time_saved(ms: u64) -> String {
    if ms >= 60_000 {
        format!("{:.1} min", ms as f64 / 60_000.0)
    } else if ms >= 1_000 {
        format!("{:.1} s", ms as f64 / 1_000.0)
    } else {
        format!("{ms} ms")
    }
}

/// Builds a lightweight UTC/local HH:MM clock label without extra crates.
pub fn current_clock_hhmm() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let hh = (secs / 3600) % 24;
    let mm = (secs / 60) % 60;
    format!("{hh:02}:{mm:02} UTC")
}
