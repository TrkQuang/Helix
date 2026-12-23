//! Headless-testable browser runtime orchestrating Helix Phases 1–7 and `helix-network`.
//!
//! Contains zero `wgpu` and zero `winit` dependencies so navigation, lifecycle, input,
//! hit testing, scrolling, frame scheduling, and Chrome UI logic run cleanly without a display.

#![forbid(unsafe_code)]

pub mod chrome_render;
pub mod chrome_ui;
pub mod css_links;
pub mod error;
pub mod history;
pub mod hit_test;
pub mod input;
pub mod lifecycle;
pub mod limits;
pub mod runtime;
pub mod scheduler;
pub mod viewport;

pub use chrome_render::{build_chrome_display_list, build_new_tab_display_list};
pub use chrome_ui::{
    build_error_page_html, default_bookmarks, default_shortcuts, escape_html,
    resolve_omnibox_or_search, ActiveOverlay, BookmarkItem, BrowserChromeState, ChromeAction,
    ChromeHitTarget, CursorHint, NtpTheme, OverlayItemId, ResizeEdge, SearchEngine, ShortcutItem,
    SidebarTab, TabUiInfo, WindowCommand, BOOKMARKS_BAR_HEIGHT, DEFAULT_CHROME_HEIGHT,
    NAV_BAR_HEIGHT, NEW_TAB_TITLE, NEW_TAB_URL, NTP_SEARCH_PLACEHOLDER, OMNIBOX_PLACEHOLDER,
    SHORTCUTS_PER_PAGE, SIDEBAR_WIDTH, TAB_BAR_HEIGHT,
};
pub use css_links::{discover_stylesheet_links, extract_document_title};
pub use error::RuntimeError;
pub use history::{HistoryEntry, SessionHistory};
pub use hit_test::{hit_test_document, HitTestResult};
pub use input::{InputEvent, InputState, KeyCode, Modifiers, MouseButton, ScrollDelta};
pub use lifecycle::{DocumentLifecycleState, DocumentSession, NavigationId};
pub use limits::RuntimeLimits;
pub use runtime::{BrowserRuntime, CompositeFrame, NavigationOutcome};
pub use scheduler::{FrameDiagnostics, FrameScheduler, FrameUpdateKind};
pub use viewport::BrowserViewport;
