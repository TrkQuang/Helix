//! Isolated Servo `0.9.0` browser shell crate for Helix Browser (Phase 13.1).
//!
//! Strictly enforces `#![forbid(unsafe_code)]` and keeps all Servo, Surfman, `SpiderMonkey`,
//! and `WebRender` types private to `engine` (behind optional feature `servo-engine`).
//! All other Helix crates interact solely with Helix-owned types exported here.

#![forbid(unsafe_code)]

pub mod chrome;
pub mod crash_recovery;
pub mod diagnostics_page;
pub mod downloads;
#[cfg(feature = "servo-engine")]
mod engine;
#[cfg(all(feature = "servo-engine", windows))]
pub mod gpu_media;
pub mod ime;
pub mod input;
#[cfg(feature = "servo-engine")]
pub mod media_backend;
pub mod memory_profiler;
pub mod metrics;
pub mod profiles;
pub mod security;
pub mod tabs;
pub mod types;
pub mod update_check;
pub mod user_data;
pub mod user_data_extra;
pub mod vault;
pub mod window;

pub use chrome::devtools::{
    DevToolsAction, DevToolsBoxMetrics, DevToolsConsoleEntry, DevToolsConsoleLevel,
    DevToolsDomNode, DevToolsElementDetails, DevToolsHitTarget, DevToolsInputFocus,
    DevToolsInputState, DevToolsLayout, DevToolsNetworkEntry, DevToolsNetworkStatus, DevToolsState,
    DevToolsTab, TabDevToolsData,
};
pub use chrome::{
    BrowserChromeState, ChromeAction, ChromeHitTarget, CursorHint, KeyCode, Modifiers, ResizeEdge,
    TabUiInfo, WindowCommand, DEFAULT_CHROME_HEIGHT, NEW_TAB_TITLE, NEW_TAB_URL,
};
pub use downloads::{
    allocate_unique_path, filename_from_url, parse_content_disposition_filename,
    validate_download_url, DownloadManager, DownloadRecord, TransferState,
};
pub use ime::{
    apply_preedit_display, normalize_input_text, ImeAction, ImeCompositionState, ImeFocusKind,
    ImeInputEvent, KeyTextDecision, PreeditDisplay, ServoCompState, VK_PACKET, VK_PROCESSKEY,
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
pub use user_data_extra::{
    normalize_domain_key, PermissionDecision, PermissionKind, ReadingListItem, ReadingListStore,
    ShieldsLifetimeStats, SitePermissionsStore, SiteZoomStore, TopSiteItem, TopSitesStore,
};
pub use window::{is_servo_engine_compiled, run_servo_browser_window, run_servo_headless};

#[cfg(feature = "servo-engine")]
pub use engine::{run_content_process_entry, ServoShell};
#[cfg(feature = "servo-engine")]
pub use helix_adblock;
