//! Isolated Servo `0.9.0` browser shell crate for Helix Browser (Phase 13.1).
//!
//! Strictly enforces `#![forbid(unsafe_code)]` and keeps all Servo, Surfman, `SpiderMonkey`,
//! and `WebRender` types private to `engine` (behind optional feature `servo-engine`).
//! All other Helix crates interact solely with Helix-owned types exported here.

#![forbid(unsafe_code)]

pub mod chrome;
#[cfg(feature = "servo-engine")]
mod engine;
#[cfg(all(feature = "servo-engine", windows))]
pub mod gpu_media;
pub mod input;
#[cfg(feature = "servo-engine")]
pub mod media_backend;
pub mod memory_profiler;
pub mod metrics;
pub mod security;
pub mod tabs;
pub mod types;
pub mod user_data;
pub mod window;

pub use chrome::{
    BrowserChromeState, ChromeAction, ChromeHitTarget, CursorHint, KeyCode, Modifiers, ResizeEdge,
    TabUiInfo, WindowCommand, DEFAULT_CHROME_HEIGHT, NEW_TAB_TITLE, NEW_TAB_URL,
};

pub use input::{
    match_browser_shortcut, route_key_down, route_pointer, BrowserShortcut, FocusTarget, KeyRoute,
    PointerRoute,
};
pub use metrics::ShellMetricsSnapshot;
pub use security::HelixNavigationGate;
pub use tabs::TabRegistry;
pub use types::{
    format_help_text, format_version_text, parse_cli_args, CapturedScreenshot, CliAction,
    FrameLifecycleState, NavigationDecision, RenderingMode, ServoNavigationRequest,
    ServoNavigationState, ServoShellConfig, ServoShellError, ServoTab, ServoTabEvent, ServoTabId,
    ShellRunReport, TabLoadStatus, TabRunSummary,
};
pub use user_data::{
    default_profile_dir, resolve_profile_dir, resolve_startup_tabs, BookmarkEntry, BookmarksStore,
    BrowserSettings, DownloadItem, DownloadState, DownloadsStore, HistoryEntry, HistoryStore,
    SearchEngine, SessionSnapshot, UserProfileStore,
};
pub use window::{is_servo_engine_compiled, run_servo_browser_window, run_servo_headless};

#[cfg(feature = "servo-engine")]
pub use engine::{run_content_process_entry, ServoShell};
#[cfg(feature = "servo-engine")]
pub use helix_adblock;
