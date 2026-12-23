//! Unified defensive limits governing the interactive browser runtime.

use helix_core::{HelixError, ResourceLimits};
use helix_css::CssLimits;
use helix_js::JsRuntimeLimits;
use helix_layout::LayoutLimits;
use helix_network::NetworkLimits;
use helix_paint::PaintLimits;

/// Aggregated resource limits enforced across navigation, parsing, layout, paint, and UI.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RuntimeLimits {
    /// Core HTML/DOM resource limits.
    pub dom: ResourceLimits,
    /// CSS parser & selector limits.
    pub css: CssLimits,
    /// Layout box/fragment limits.
    pub layout: LayoutLimits,
    /// Paint display-list & raster limits.
    pub paint: PaintLimits,
    /// Networking, TLS, redirect, and concurrency limits.
    pub network: NetworkLimits,
    /// JavaScript VM execution, heap, stack, script, and microtask limits.
    pub js: JsRuntimeLimits,
    /// Maximum entries kept in [`crate::SessionHistory`].
    pub max_navigation_history: usize,
    /// Maximum external `<link rel="stylesheet">` fetches per document.
    pub max_stylesheets_per_document: usize,
    /// Maximum queued UI input events before dropping excess.
    pub max_pending_ui_events: usize,
    /// Maximum permitted image width in pixels.
    pub max_image_width: u32,
    /// Maximum permitted image height in pixels.
    pub max_image_height: u32,
}

impl Default for RuntimeLimits {
    fn default() -> Self {
        Self {
            dom: ResourceLimits::default(),
            css: CssLimits::default(),
            layout: LayoutLimits::default(),
            paint: PaintLimits::default(),
            network: NetworkLimits::default(),
            js: JsRuntimeLimits::default(),
            max_navigation_history: 100,
            max_stylesheets_per_document: 32,
            max_pending_ui_events: 512,
            max_image_width: 8_192,
            max_image_height: 8_192,
        }
    }
}

impl RuntimeLimits {
    /// Validates stylesheet count against `max_stylesheets_per_document`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_stylesheets_per_document`.
    pub const fn check_stylesheets(self, actual: usize) -> Result<(), HelixError> {
        if actual > self.max_stylesheets_per_document {
            Err(HelixError::LimitExceeded {
                resource: "runtime_stylesheets_per_document",
                actual,
                limit: self.max_stylesheets_per_document,
            })
        } else {
            Ok(())
        }
    }

    /// Validates queued UI event count against `max_pending_ui_events`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_pending_ui_events`.
    pub const fn check_pending_ui_events(self, actual: usize) -> Result<(), HelixError> {
        if actual > self.max_pending_ui_events {
            Err(HelixError::LimitExceeded {
                resource: "runtime_pending_ui_events",
                actual,
                limit: self.max_pending_ui_events,
            })
        } else {
            Ok(())
        }
    }

    /// Validates history entry count against `max_navigation_history`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_navigation_history`.
    pub const fn check_history_len(self, actual: usize) -> Result<(), HelixError> {
        if actual > self.max_navigation_history {
            Err(HelixError::LimitExceeded {
                resource: "runtime_navigation_history",
                actual,
                limit: self.max_navigation_history,
            })
        } else {
            Ok(())
        }
    }
}
