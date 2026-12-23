//! Headless-testable browser runtime orchestrating Helix Phases 1–7 and `helix-network`.
//!
//! Contains zero `wgpu` and zero `winit` dependencies so navigation, lifecycle, input,
//! hit testing, scrolling, frame scheduling, and Chrome UI logic run cleanly without a display.

#![forbid(unsafe_code)]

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

pub use chrome_ui::{
    build_chrome_display_list, build_error_page_html, escape_html, BrowserChromeState,
    ChromeAction, ChromeHitTarget, DEFAULT_CHROME_HEIGHT,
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
