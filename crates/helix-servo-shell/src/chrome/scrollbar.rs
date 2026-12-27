//! Overlay viewport scrollbars and DPI-aware mouse wheel conversion.
//!
//! Servo `0.9.0` does not paint viewport scrollbars (`servo-layout-0.9.0/flow/mod.rs:722`),
//! and `servo-paint-0.9.0/webview_renderer.rs:1202-1209` treats `WheelEvent::delta` directly
//! as device pixels while ignoring `WheelMode::DeltaLine`. This module supplies:
//!
//! 1. Read-only scroll-metrics query JS (`SCROLLBAR_QUERY_JS`) and zero-dependency JSON parsing.
//! 2. Overlay vertical and horizontal scrollbars in the Helix Purple palette (`design::DARK` /
//!    `design::LIGHT`) with hover expansion, thumb dragging, page-step track clicks, and DPI-aware
//!    hit-testing / `tiny_skia::PixmapMut` rendering.
//! 3. `compute_wheel_delta_px` and `compute_wheel_delta_from_lines` to convert winit `LineDelta`
//!    events into `WheelMode::DeltaPixel` while passing touchpad `PixelDelta` directly.
//!
//! # Querying `SPI_GETWHEELSCROLLLINES` outside this crate
//!
//! Because `helix-servo-shell` enforces `#![forbid(unsafe_code)]`, query Windows scroll lines in
//! `helix-core` or `helix-sandbox` and pass the result to [`compute_wheel_delta_px`]:
//!
//! ```ignore
//! #[cfg(windows)]
//! pub fn system_wheel_scroll_lines() -> u32 {
//!     const SPI_GETWHEELSCROLLLINES: u32 = 0x0068;
//!     let mut lines: u32 = 3;
//!     let ok = unsafe {
//!         windows_sys::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
//!             SPI_GETWHEELSCROLLLINES,
//!             0,
//!             std::ptr::from_mut(&mut lines).cast(),
//!             0,
//!         )
//!     };
//!     if ok != 0 { lines } else { 3 }
//! }
//! ```

use helix_core::Color;
use tiny_skia::{FillRule, Paint, PathBuilder, PixmapMut, Rect, Transform};

use super::design::{DARK, LIGHT};
use super::UiRect;

/// Default Windows mouse wheel scroll setting (`SPI_GETWHEELSCROLLLINES` fallback).
pub const DEFAULT_WHEEL_SCROLL_LINES: u32 = 3;
/// Windows `WHEEL_PAGESCROLL` sentinel (`u32::MAX`) indicating one-page wheel steps.
pub const WHEEL_PAGESCROLL: u32 = u32::MAX;
/// CSS pixels scrolled per line for mouse wheel line deltas.
pub const WHEEL_CSS_PX_PER_LINE: f64 = 36.0;
/// Fraction of viewport size scrolled for a page step (track click or `WHEEL_PAGESCROLL`).
pub const PAGE_SCROLL_FACTOR: f64 = 0.875;
/// Minimum overflow (in CSS pixels) required before showing a scrollbar.
pub const OVERFLOW_EPSILON_CSS: f64 = 1.0;

/// Resting overlay scrollbar track thickness in CSS pixels.
pub const RESTING_TRACK_CSS: f32 = 8.0;
/// Expanded overlay scrollbar track thickness while hovered or dragging, in CSS pixels.
pub const HOVER_TRACK_CSS: f32 = 12.0;
/// Resting overlay thumb thickness in CSS pixels.
pub const RESTING_THUMB_CSS: f32 = 4.0;
/// Expanded overlay thumb thickness while hovered or dragging, in CSS pixels.
pub const HOVER_THUMB_CSS: f32 = 8.0;
/// Minimum thumb length in CSS pixels.
pub const MIN_THUMB_CSS: f32 = 28.0;
/// Recommended overlay strip thickness in CSS pixels for thin-strip compositing.
pub const STRIP_RESERVE_CSS: f32 = 14.0;

/// Read-only JavaScript snippet returning compact JSON `{"sw":...,"sh":...,"cw":...,"ch":...,"sx":...,"sy":...}`.
///
/// Performs no DOM mutation and is safe to pass to `WebView::evaluate_javascript`.
pub const SCROLLBAR_QUERY_JS: &str = r"(()=>{const e=document.scrollingElement||document.documentElement||document.body;const sw=e?e.scrollWidth:0;const sh=e?e.scrollHeight:0;const cw=window.innerWidth||(e?e.clientWidth:0);const ch=window.innerHeight||(e?e.clientHeight:0);const sx=window.scrollX||(e?e.scrollLeft:0);const sy=window.scrollY||(e?e.scrollTop:0);return JSON.stringify({sw:sw||0,sh:sh||0,cw:cw||0,ch:ch||0,sx:sx||0,sy:sy||0});})()";

/// Orientation of a viewport scrollbar.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ScrollbarAxis {
    /// Vertical scrollbar on the right edge.
    Vertical,
    /// Horizontal scrollbar on the bottom edge.
    Horizontal,
}

/// Viewport scroll geometry measured in CSS pixels.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ScrollbarMetrics {
    /// Total scrollable document width (`scrollWidth`).
    pub scroll_width: f64,
    /// Total scrollable document height (`scrollHeight`).
    pub scroll_height: f64,
    /// Visible viewport width (`innerWidth` / `clientWidth`).
    pub client_width: f64,
    /// Visible viewport height (`innerHeight` / `clientHeight`).
    pub client_height: f64,
    /// Current horizontal scroll offset (`scrollX` / `scrollLeft`).
    pub scroll_left: f64,
    /// Current vertical scroll offset (`scrollY` / `scrollTop`).
    pub scroll_top: f64,
}

impl ScrollbarMetrics {
    /// Parses compact JSON returned by [`SCROLLBAR_QUERY_JS`].
    ///
    /// Accepts either a raw JSON object (`{"sw":...}`) or a JSON-encoded string wrapping that
    /// object (as some `evaluate_javascript` bridges return). Rejects malformed inputs or
    /// missing required fields, and clamps negative values to `0.0` and scroll offsets to
    /// `[0.0, max_scroll]`.
    pub fn from_json(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let inner = unquote_json_string(trimmed).unwrap_or_else(|| trimmed.to_owned());
        let obj = inner.trim();
        let body = obj.strip_prefix('{')?.strip_suffix('}')?;

        let mut sw = None;
        let mut sh = None;
        let mut cw = None;
        let mut ch = None;
        let mut sx = None;
        let mut sy = None;

        for pair in body.split(',') {
            let pair = pair.trim();
            if pair.is_empty() {
                continue;
            }
            let (key_raw, val_raw) = pair.split_once(':')?;
            let key = key_raw.trim().strip_prefix('"')?.strip_suffix('"')?;
            let val: f64 = val_raw.trim().parse().ok()?;
            if !val.is_finite() {
                return None;
            }
            match key {
                "sw" => sw = Some(val),
                "sh" => sh = Some(val),
                "cw" => cw = Some(val),
                "ch" => ch = Some(val),
                "sx" => sx = Some(val),
                "sy" => sy = Some(val),
                _ => {}
            }
        }

        let scroll_width = sanitize_size(sw?);
        let scroll_height = sanitize_size(sh?);
        let client_width = sanitize_size(cw?);
        let client_height = sanitize_size(ch?);
        let max_x = (scroll_width - client_width).max(0.0);
        let max_y = (scroll_height - client_height).max(0.0);
        let scroll_left = sanitize_size(sx?).clamp(0.0, max_x);
        let scroll_top = sanitize_size(sy?).clamp(0.0, max_y);

        Some(Self {
            scroll_width,
            scroll_height,
            client_width,
            client_height,
            scroll_left,
            scroll_top,
        })
    }

    /// True if vertical content exceeds the viewport by more than [`OVERFLOW_EPSILON_CSS`].
    pub fn has_vertical_overflow(&self) -> bool {
        self.scroll_height.is_finite()
            && self.client_height.is_finite()
            && self.scroll_height > self.client_height + OVERFLOW_EPSILON_CSS
    }

    /// True if horizontal content exceeds the viewport by more than [`OVERFLOW_EPSILON_CSS`].
    pub fn has_horizontal_overflow(&self) -> bool {
        self.scroll_width.is_finite()
            && self.client_width.is_finite()
            && self.scroll_width > self.client_width + OVERFLOW_EPSILON_CSS
    }

    /// Maximum horizontal scroll offset in CSS pixels.
    pub fn max_scroll_left(&self) -> f64 {
        (sanitize_size(self.scroll_width) - sanitize_size(self.client_width)).max(0.0)
    }

    /// Maximum vertical scroll offset in CSS pixels.
    pub fn max_scroll_top(&self) -> f64 {
        (sanitize_size(self.scroll_height) - sanitize_size(self.client_height)).max(0.0)
    }
}

/// Hit-test region on the overlay scrollbars.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ScrollbarHit {
    /// Draggable vertical thumb.
    VerticalThumb,
    /// Vertical track region above the thumb (page up).
    VerticalTrackAbove,
    /// Vertical track region below the thumb (page down).
    VerticalTrackBelow,
    /// Draggable horizontal thumb.
    HorizontalThumb,
    /// Horizontal track region left of the thumb (page left).
    HorizontalTrackLeft,
    /// Horizontal track region right of the thumb (page right).
    HorizontalTrackRight,
    /// Bottom-right corner where both tracks meet.
    Corner,
}

impl ScrollbarHit {
    /// Returns the axis associated with this hit target, or `None` for [`Self::Corner`].
    pub const fn axis(self) -> Option<ScrollbarAxis> {
        match self {
            Self::VerticalThumb | Self::VerticalTrackAbove | Self::VerticalTrackBelow => {
                Some(ScrollbarAxis::Vertical)
            }
            Self::HorizontalThumb | Self::HorizontalTrackLeft | Self::HorizontalTrackRight => {
                Some(ScrollbarAxis::Horizontal)
            }
            Self::Corner => None,
        }
    }
}

/// Active scrollbar thumb drag session.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ScrollbarDrag {
    /// Axis being dragged.
    pub axis: ScrollbarAxis,
    /// Distance from thumb start edge to the grab point, in CSS pixels.
    pub grab_offset_css: f32,
    /// Document scroll offset when dragging started, in CSS pixels.
    pub start_scroll_px: f64,
}

/// Stateful overlay scrollbar controller for a single viewport.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScrollbarState {
    metrics: ScrollbarMetrics,
    hovered: Option<ScrollbarHit>,
    drag: Option<ScrollbarDrag>,
}

impl ScrollbarState {
    /// Creates a new hidden scrollbar state with zeroed metrics.
    pub fn new() -> Self {
        Self::default()
    }

    /// Updates scroll geometry from the page.
    ///
    /// Updates viewport scroll geometry and returns `true` only if any field changed.
    ///
    /// Clears hover/drag state on an axis if it is no longer overflowing.
    pub fn update_metrics(&mut self, metrics: ScrollbarMetrics) -> bool {
        let sanitized = ScrollbarMetrics {
            scroll_width: sanitize_size(metrics.scroll_width),
            scroll_height: sanitize_size(metrics.scroll_height),
            client_width: sanitize_size(metrics.client_width),
            client_height: sanitize_size(metrics.client_height),
            scroll_left: sanitize_size(metrics.scroll_left),
            scroll_top: sanitize_size(metrics.scroll_top),
        };
        let next = ScrollbarMetrics {
            scroll_left: sanitized
                .scroll_left
                .clamp(0.0, sanitized.max_scroll_left()),
            scroll_top: sanitized.scroll_top.clamp(0.0, sanitized.max_scroll_top()),
            ..sanitized
        };
        let changed = next != self.metrics;
        self.metrics = next;
        if let Some(drag) = self.drag {
            if !self.is_visible(drag.axis) {
                self.drag = None;
            }
        }
        if let Some(hit) = self.hovered {
            let keep = match hit.axis() {
                Some(axis) => self.is_visible(axis),
                None => {
                    self.is_visible(ScrollbarAxis::Vertical)
                        && self.is_visible(ScrollbarAxis::Horizontal)
                }
            };
            if !keep {
                self.hovered = None;
            }
        }
        changed
    }

    /// Returns the latest sanitized scroll metrics.
    pub const fn metrics(&self) -> ScrollbarMetrics {
        self.metrics
    }

    /// True if the scrollbar for `axis` should be visible.
    pub fn is_visible(&self, axis: ScrollbarAxis) -> bool {
        match axis {
            ScrollbarAxis::Vertical => self.metrics.has_vertical_overflow(),
            ScrollbarAxis::Horizontal => self.metrics.has_horizontal_overflow(),
        }
    }

    /// Current hovered region, if any.
    pub const fn hovered(&self) -> Option<ScrollbarHit> {
        self.hovered
    }

    /// True while dragging a scrollbar thumb.
    pub const fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Active drag state, if dragging.
    pub const fn active_drag(&self) -> Option<ScrollbarDrag> {
        self.drag
    }

    fn axis_expanded(&self, axis: ScrollbarAxis) -> bool {
        self.drag.is_some_and(|d| d.axis == axis)
            || self.hovered.is_some_and(|h| h.axis() == Some(axis))
    }

    /// Returns the visual vertical track rectangle in CSS pixels, or `None` if hidden.
    pub fn vertical_track_rect(&self, viewport_w_css: f32, viewport_h_css: f32) -> Option<UiRect> {
        if !self.is_visible(ScrollbarAxis::Vertical)
            || viewport_w_css <= 0.0
            || viewport_h_css <= 0.0
        {
            return None;
        }
        let expanded = self.axis_expanded(ScrollbarAxis::Vertical);
        let thickness = if expanded {
            HOVER_TRACK_CSS
        } else {
            RESTING_TRACK_CSS
        };
        let reserve_bottom = if self.is_visible(ScrollbarAxis::Horizontal) {
            HOVER_TRACK_CSS
        } else {
            0.0
        };
        let track_h = (viewport_h_css - reserve_bottom).max(0.0);
        if track_h <= 0.0 {
            return None;
        }
        Some(UiRect::new(
            (viewport_w_css - thickness).max(0.0),
            0.0,
            thickness.min(viewport_w_css),
            track_h,
        ))
    }

    /// Returns the visual vertical thumb rectangle in CSS pixels, or `None` if hidden.
    pub fn vertical_thumb_rect(&self, viewport_w_css: f32, viewport_h_css: f32) -> Option<UiRect> {
        let track = self.vertical_track_rect(viewport_w_css, viewport_h_css)?;
        let expanded = self.axis_expanded(ScrollbarAxis::Vertical);
        let thumb_w = (if expanded {
            HOVER_THUMB_CSS
        } else {
            RESTING_THUMB_CSS
        })
        .min(track.w);
        let thumb_x = track.x + (track.w - thumb_w) * 0.5;
        let (thumb_y, thumb_h) = compute_thumb_span(
            track.y,
            track.h,
            self.metrics.client_height,
            self.metrics.scroll_height,
            self.metrics.scroll_top,
        );
        Some(UiRect::new(thumb_x, thumb_y, thumb_w, thumb_h))
    }

    /// Returns the visual horizontal track rectangle in CSS pixels, or `None` if hidden.
    pub fn horizontal_track_rect(
        &self,
        viewport_w_css: f32,
        viewport_h_css: f32,
    ) -> Option<UiRect> {
        if !self.is_visible(ScrollbarAxis::Horizontal)
            || viewport_w_css <= 0.0
            || viewport_h_css <= 0.0
        {
            return None;
        }
        let expanded = self.axis_expanded(ScrollbarAxis::Horizontal);
        let thickness = if expanded {
            HOVER_TRACK_CSS
        } else {
            RESTING_TRACK_CSS
        };
        let reserve_right = if self.is_visible(ScrollbarAxis::Vertical) {
            HOVER_TRACK_CSS
        } else {
            0.0
        };
        let track_w = (viewport_w_css - reserve_right).max(0.0);
        if track_w <= 0.0 {
            return None;
        }
        Some(UiRect::new(
            0.0,
            (viewport_h_css - thickness).max(0.0),
            track_w,
            thickness.min(viewport_h_css),
        ))
    }

    /// Returns the visual horizontal thumb rectangle in CSS pixels, or `None` if hidden.
    pub fn horizontal_thumb_rect(
        &self,
        viewport_w_css: f32,
        viewport_h_css: f32,
    ) -> Option<UiRect> {
        let track = self.horizontal_track_rect(viewport_w_css, viewport_h_css)?;
        let expanded = self.axis_expanded(ScrollbarAxis::Horizontal);
        let thumb_h = (if expanded {
            HOVER_THUMB_CSS
        } else {
            RESTING_THUMB_CSS
        })
        .min(track.h);
        let thumb_y = track.y + (track.h - thumb_h) * 0.5;
        let (thumb_x, thumb_w) = compute_thumb_span(
            track.x,
            track.w,
            self.metrics.client_width,
            self.metrics.scroll_width,
            self.metrics.scroll_left,
        );
        Some(UiRect::new(thumb_x, thumb_y, thumb_w, thumb_h))
    }

    /// Returns the bottom-right corner rectangle when both scrollbars are visible.
    pub fn corner_rect(&self, viewport_w_css: f32, viewport_h_css: f32) -> Option<UiRect> {
        let v = self.vertical_track_rect(viewport_w_css, viewport_h_css)?;
        let h = self.horizontal_track_rect(viewport_w_css, viewport_h_css)?;
        Some(UiRect::new(v.x, h.y, v.w, h.h))
    }

    fn vertical_hit_track(&self, viewport_w_css: f32, viewport_h_css: f32) -> Option<UiRect> {
        if !self.is_visible(ScrollbarAxis::Vertical)
            || viewport_w_css <= 0.0
            || viewport_h_css <= 0.0
        {
            return None;
        }
        let reserve_bottom = if self.is_visible(ScrollbarAxis::Horizontal) {
            HOVER_TRACK_CSS
        } else {
            0.0
        };
        let track_h = (viewport_h_css - reserve_bottom).max(0.0);
        if track_h <= 0.0 {
            return None;
        }
        let w = HOVER_TRACK_CSS.min(viewport_w_css);
        Some(UiRect::new((viewport_w_css - w).max(0.0), 0.0, w, track_h))
    }

    fn horizontal_hit_track(&self, viewport_w_css: f32, viewport_h_css: f32) -> Option<UiRect> {
        if !self.is_visible(ScrollbarAxis::Horizontal)
            || viewport_w_css <= 0.0
            || viewport_h_css <= 0.0
        {
            return None;
        }
        let reserve_right = if self.is_visible(ScrollbarAxis::Vertical) {
            HOVER_TRACK_CSS
        } else {
            0.0
        };
        let track_w = (viewport_w_css - reserve_right).max(0.0);
        if track_w <= 0.0 {
            return None;
        }
        let h = HOVER_TRACK_CSS.min(viewport_h_css);
        Some(UiRect::new(0.0, (viewport_h_css - h).max(0.0), track_w, h))
    }

    /// Hit-tests CSS-pixel coordinates against the scrollbar hit regions.
    ///
    /// Uses the expanded [`HOVER_TRACK_CSS`] hit width/height to prevent flicker when the resting
    /// scrollbar expands on hover.
    pub fn hit_test(
        &self,
        viewport_w_css: f32,
        viewport_h_css: f32,
        x_css: f32,
        y_css: f32,
    ) -> Option<ScrollbarHit> {
        if !x_css.is_finite() || !y_css.is_finite() {
            return None;
        }

        if self.is_visible(ScrollbarAxis::Vertical) && self.is_visible(ScrollbarAxis::Horizontal) {
            let cw = HOVER_TRACK_CSS.min(viewport_w_css.max(0.0));
            let ch = HOVER_TRACK_CSS.min(viewport_h_css.max(0.0));
            let corner = UiRect::new(
                (viewport_w_css - cw).max(0.0),
                (viewport_h_css - ch).max(0.0),
                cw,
                ch,
            );
            if corner.contains(x_css, y_css) {
                return Some(ScrollbarHit::Corner);
            }
        }

        if let Some(track) = self.vertical_hit_track(viewport_w_css, viewport_h_css) {
            if track.contains(x_css, y_css) {
                let (thumb_y, thumb_h) = compute_thumb_span(
                    track.y,
                    track.h,
                    self.metrics.client_height,
                    self.metrics.scroll_height,
                    self.metrics.scroll_top,
                );
                return if y_css < thumb_y {
                    Some(ScrollbarHit::VerticalTrackAbove)
                } else if y_css < thumb_y + thumb_h {
                    Some(ScrollbarHit::VerticalThumb)
                } else {
                    Some(ScrollbarHit::VerticalTrackBelow)
                };
            }
        }

        if let Some(track) = self.horizontal_hit_track(viewport_w_css, viewport_h_css) {
            if track.contains(x_css, y_css) {
                let (thumb_x, thumb_w) = compute_thumb_span(
                    track.x,
                    track.w,
                    self.metrics.client_width,
                    self.metrics.scroll_width,
                    self.metrics.scroll_left,
                );
                return if x_css < thumb_x {
                    Some(ScrollbarHit::HorizontalTrackLeft)
                } else if x_css < thumb_x + thumb_w {
                    Some(ScrollbarHit::HorizontalThumb)
                } else {
                    Some(ScrollbarHit::HorizontalTrackRight)
                };
            }
        }

        None
    }

    /// Hit-tests physical pixel coordinates using `scale_factor`.
    pub fn hit_test_physical(
        &self,
        viewport_w_phys: u32,
        viewport_h_phys: u32,
        x_phys: f64,
        y_phys: f64,
        scale_factor: f64,
    ) -> Option<ScrollbarHit> {
        let scale = normalize_scale(scale_factor);
        let vw = f64::from(viewport_w_phys) / scale;
        let vh = f64::from(viewport_h_phys) / scale;
        let x = x_phys / scale;
        let y = y_phys / scale;
        self.hit_test(vw as f32, vh as f32, x as f32, y as f32)
    }

    /// Handles pointer hover or active thumb dragging in CSS pixels.
    ///
    /// Returns `Some((target_scroll_left, target_scroll_top))` when dragging produces a scroll
    /// update.
    pub fn on_pointer_move(
        &mut self,
        viewport_w_css: f32,
        viewport_h_css: f32,
        x_css: f32,
        y_css: f32,
    ) -> Option<(f64, f64)> {
        if let Some(drag) = self.drag {
            if !x_css.is_finite() || !y_css.is_finite() {
                return None;
            }
            match drag.axis {
                ScrollbarAxis::Vertical => {
                    let track = self.vertical_hit_track(viewport_w_css, viewport_h_css)?;
                    let (_, thumb_h) = compute_thumb_span(
                        track.y,
                        track.h,
                        self.metrics.client_height,
                        self.metrics.scroll_height,
                        self.metrics.scroll_top,
                    );
                    let travel = f64::from((track.h - thumb_h).max(0.0));
                    if travel <= 0.0 {
                        return None;
                    }
                    let ratio = (f64::from(y_css - drag.grab_offset_css - track.y) / travel)
                        .clamp(0.0, 1.0);
                    let next_top = ratio * self.metrics.max_scroll_top();
                    self.metrics.scroll_top = next_top;
                    return Some((self.metrics.scroll_left, next_top));
                }
                ScrollbarAxis::Horizontal => {
                    let track = self.horizontal_hit_track(viewport_w_css, viewport_h_css)?;
                    let (_, thumb_w) = compute_thumb_span(
                        track.x,
                        track.w,
                        self.metrics.client_width,
                        self.metrics.scroll_width,
                        self.metrics.scroll_left,
                    );
                    let travel = f64::from((track.w - thumb_w).max(0.0));
                    if travel <= 0.0 {
                        return None;
                    }
                    let ratio = (f64::from(x_css - drag.grab_offset_css - track.x) / travel)
                        .clamp(0.0, 1.0);
                    let next_left = ratio * self.metrics.max_scroll_left();
                    self.metrics.scroll_left = next_left;
                    return Some((next_left, self.metrics.scroll_top));
                }
            }
        }
        self.hovered = self.hit_test(viewport_w_css, viewport_h_css, x_css, y_css);
        None
    }

    /// Handles pointer press in CSS pixels.
    ///
    /// - Clicking a thumb begins a drag session (returns `None`).
    /// - Clicking a track jumps by one page step (`client_size * PAGE_SCROLL_FACTOR`) and returns
    ///   `Some((target_scroll_left, target_scroll_top))`.
    pub fn on_pointer_down(
        &mut self,
        viewport_w_css: f32,
        viewport_h_css: f32,
        x_css: f32,
        y_css: f32,
    ) -> Option<(f64, f64)> {
        let hit = self.hit_test(viewport_w_css, viewport_h_css, x_css, y_css)?;
        self.hovered = Some(hit);
        match hit {
            ScrollbarHit::VerticalThumb => {
                let track = self.vertical_hit_track(viewport_w_css, viewport_h_css)?;
                let (thumb_y, _) = compute_thumb_span(
                    track.y,
                    track.h,
                    self.metrics.client_height,
                    self.metrics.scroll_height,
                    self.metrics.scroll_top,
                );
                self.drag = Some(ScrollbarDrag {
                    axis: ScrollbarAxis::Vertical,
                    grab_offset_css: y_css - thumb_y,
                    start_scroll_px: self.metrics.scroll_top,
                });
                None
            }
            ScrollbarHit::HorizontalThumb => {
                let track = self.horizontal_hit_track(viewport_w_css, viewport_h_css)?;
                let (thumb_x, _) = compute_thumb_span(
                    track.x,
                    track.w,
                    self.metrics.client_width,
                    self.metrics.scroll_width,
                    self.metrics.scroll_left,
                );
                self.drag = Some(ScrollbarDrag {
                    axis: ScrollbarAxis::Horizontal,
                    grab_offset_css: x_css - thumb_x,
                    start_scroll_px: self.metrics.scroll_left,
                });
                None
            }
            ScrollbarHit::VerticalTrackAbove => {
                let step = self.metrics.client_height * PAGE_SCROLL_FACTOR;
                let next_top = (self.metrics.scroll_top - step).max(0.0);
                self.metrics.scroll_top = next_top;
                Some((self.metrics.scroll_left, next_top))
            }
            ScrollbarHit::VerticalTrackBelow => {
                let step = self.metrics.client_height * PAGE_SCROLL_FACTOR;
                let next_top = (self.metrics.scroll_top + step).min(self.metrics.max_scroll_top());
                self.metrics.scroll_top = next_top;
                Some((self.metrics.scroll_left, next_top))
            }
            ScrollbarHit::HorizontalTrackLeft => {
                let step = self.metrics.client_width * PAGE_SCROLL_FACTOR;
                let next_left = (self.metrics.scroll_left - step).max(0.0);
                self.metrics.scroll_left = next_left;
                Some((next_left, self.metrics.scroll_top))
            }
            ScrollbarHit::HorizontalTrackRight => {
                let step = self.metrics.client_width * PAGE_SCROLL_FACTOR;
                let next_left =
                    (self.metrics.scroll_left + step).min(self.metrics.max_scroll_left());
                self.metrics.scroll_left = next_left;
                Some((next_left, self.metrics.scroll_top))
            }
            ScrollbarHit::Corner => None,
        }
    }

    /// Ends any active thumb drag session.
    pub fn on_pointer_up(&mut self) {
        self.drag = None;
    }

    /// Clears hover state (for example when the pointer leaves the viewport).
    pub fn on_pointer_leave(&mut self) {
        if self.drag.is_none() {
            self.hovered = None;
        }
    }

    /// Composites visible overlay scrollbars into a full viewport RGBA8 buffer via `tiny_skia`.
    ///
    /// Uses premultiplied `SourceOver` blending matching `tiny_skia::PixmapMut` and the Helix
    /// Purple palette (`design::LIGHT` / `design::DARK`).
    pub fn paint_overlay(
        &self,
        buf: &mut [u8],
        width_phys: u32,
        height_phys: u32,
        scale: f32,
        light: bool,
    ) {
        if width_phys == 0 || height_phys == 0 {
            return;
        }
        let s = normalize_scale(f64::from(scale)) as f32;
        let vw = width_phys as f32 / s;
        let vh = height_phys as f32 / s;
        let Some(mut pixmap) = PixmapMut::from_bytes(buf, width_phys, height_phys) else {
            return;
        };
        let palette = if light { LIGHT } else { DARK };

        if let Some(track) = self.vertical_track_rect(vw, vh) {
            if self.axis_expanded(ScrollbarAxis::Vertical) {
                fill_rect_css(&mut pixmap, track, s, with_alpha(palette.surface, 0x88));
                fill_rect_css(
                    &mut pixmap,
                    UiRect::new(track.x, track.y, 1.0 / s, track.h),
                    s,
                    with_alpha(palette.border, 0x55),
                );
            }
            if let Some(thumb) = self.vertical_thumb_rect(vw, vh) {
                let color = thumb_color(
                    palette.muted,
                    palette.accent,
                    self.drag.is_some_and(|d| d.axis == ScrollbarAxis::Vertical),
                    self.hovered
                        .is_some_and(|h| h.axis() == Some(ScrollbarAxis::Vertical)),
                );
                fill_round_rect_css(&mut pixmap, thumb, thumb.w * 0.5, s, color);
            }
        }

        if let Some(track) = self.horizontal_track_rect(vw, vh) {
            if self.axis_expanded(ScrollbarAxis::Horizontal) {
                fill_rect_css(&mut pixmap, track, s, with_alpha(palette.surface, 0x88));
                fill_rect_css(
                    &mut pixmap,
                    UiRect::new(track.x, track.y, track.w, 1.0 / s),
                    s,
                    with_alpha(palette.border, 0x55),
                );
            }
            if let Some(thumb) = self.horizontal_thumb_rect(vw, vh) {
                let color = thumb_color(
                    palette.muted,
                    palette.accent,
                    self.drag
                        .is_some_and(|d| d.axis == ScrollbarAxis::Horizontal),
                    self.hovered
                        .is_some_and(|h| h.axis() == Some(ScrollbarAxis::Horizontal)),
                );
                fill_round_rect_css(&mut pixmap, thumb, thumb.h * 0.5, s, color);
            }
        }

        if let Some(corner) = self.corner_rect(vw, vh) {
            if self.axis_expanded(ScrollbarAxis::Vertical)
                || self.axis_expanded(ScrollbarAxis::Horizontal)
            {
                fill_rect_css(&mut pixmap, corner, s, with_alpha(palette.surface, 0x99));
            }
        }
    }

    /// Renders only the vertical right-edge overlay strip into a compact RGBA8 buffer.
    ///
    /// Returns `false` if the vertical scrollbar is hidden or the buffer is invalid.
    pub fn paint_vertical_strip(
        &self,
        buf: &mut [u8],
        strip_width_phys: u32,
        height_phys: u32,
        scale: f32,
        light: bool,
    ) -> bool {
        if !self.is_visible(ScrollbarAxis::Vertical) || strip_width_phys == 0 || height_phys == 0 {
            return false;
        }
        let s = normalize_scale(f64::from(scale)) as f32;
        let strip_w_css = strip_width_phys as f32 / s;
        let vh = height_phys as f32 / s;
        let Some(mut pixmap) = PixmapMut::from_bytes(buf, strip_width_phys, height_phys) else {
            return false;
        };
        let palette = if light { LIGHT } else { DARK };
        if let Some(track) = self.vertical_track_rect(strip_w_css, vh) {
            if self.axis_expanded(ScrollbarAxis::Vertical) {
                fill_rect_css(&mut pixmap, track, s, with_alpha(palette.surface, 0x88));
            }
            if let Some(thumb) = self.vertical_thumb_rect(strip_w_css, vh) {
                let color = thumb_color(
                    palette.muted,
                    palette.accent,
                    self.drag.is_some_and(|d| d.axis == ScrollbarAxis::Vertical),
                    self.hovered
                        .is_some_and(|h| h.axis() == Some(ScrollbarAxis::Vertical)),
                );
                fill_round_rect_css(&mut pixmap, thumb, thumb.w * 0.5, s, color);
                return true;
            }
        }
        false
    }

    /// Renders only the horizontal bottom-edge overlay strip into a compact RGBA8 buffer.
    ///
    /// Returns `false` if the horizontal scrollbar is hidden or the buffer is invalid.
    pub fn paint_horizontal_strip(
        &self,
        buf: &mut [u8],
        width_phys: u32,
        strip_height_phys: u32,
        scale: f32,
        light: bool,
    ) -> bool {
        if !self.is_visible(ScrollbarAxis::Horizontal) || width_phys == 0 || strip_height_phys == 0
        {
            return false;
        }
        let s = normalize_scale(f64::from(scale)) as f32;
        let vw = width_phys as f32 / s;
        let strip_h_css = strip_height_phys as f32 / s;
        let Some(mut pixmap) = PixmapMut::from_bytes(buf, width_phys, strip_height_phys) else {
            return false;
        };
        let palette = if light { LIGHT } else { DARK };
        if let Some(track) = self.horizontal_track_rect(vw, strip_h_css) {
            if self.axis_expanded(ScrollbarAxis::Horizontal) {
                fill_rect_css(&mut pixmap, track, s, with_alpha(palette.surface, 0x88));
            }
            if let Some(thumb) = self.horizontal_thumb_rect(vw, strip_h_css) {
                let color = thumb_color(
                    palette.muted,
                    palette.accent,
                    self.drag
                        .is_some_and(|d| d.axis == ScrollbarAxis::Horizontal),
                    self.hovered
                        .is_some_and(|h| h.axis() == Some(ScrollbarAxis::Horizontal)),
                );
                fill_round_rect_css(&mut pixmap, thumb, thumb.h * 0.5, s, color);
                return true;
            }
        }
        false
    }
}

/// Converts winit `LineDelta` values into device-pixel scroll deltas for `WheelMode::DeltaPixel`.
///
/// Matches Windows wheel semantics:
/// - `system_scroll_lines == 0`: wheel disabled, returns `(0.0, 0.0)`.
/// - `system_scroll_lines == WHEEL_PAGESCROLL` (`u32::MAX`): scrolls one page
///   (`viewport_height_css * PAGE_SCROLL_FACTOR * scale_factor`) vertically per notch.
/// - Otherwise: `line * system_scroll_lines * WHEEL_CSS_PX_PER_LINE * scale_factor`.
pub fn compute_wheel_delta_from_lines(
    line_dx: f64,
    line_dy: f64,
    scale_factor: f64,
    system_scroll_lines: u32,
    viewport_height_css: f64,
) -> (f64, f64) {
    if system_scroll_lines == 0 {
        return (0.0, 0.0);
    }
    let scale = normalize_scale(scale_factor);
    let dx_in = if line_dx.is_finite() { line_dx } else { 0.0 };
    let dy_in = if line_dy.is_finite() { line_dy } else { 0.0 };

    if system_scroll_lines == WHEEL_PAGESCROLL {
        let vh = sanitize_size(viewport_height_css);
        let vy = dy_in * vh * PAGE_SCROLL_FACTOR * scale;
        let hx = dx_in * f64::from(DEFAULT_WHEEL_SCROLL_LINES) * WHEEL_CSS_PX_PER_LINE * scale;
        return (hx, vy);
    }

    let step = f64::from(system_scroll_lines) * WHEEL_CSS_PX_PER_LINE * scale;
    (dx_in * step, dy_in * step)
}

/// Computes device-pixel wheel deltas for `WheelMode::DeltaPixel`.
///
/// When precision touchpad `pixel_dx` or `pixel_dy` is provided, it is passed through directly.
/// Otherwise `line_dx` / `line_dy` are converted via [`compute_wheel_delta_from_lines`].
#[allow(clippy::too_many_arguments)]
pub fn compute_wheel_delta_px(
    line_dx: f64,
    line_dy: f64,
    pixel_dx: Option<f64>,
    pixel_dy: Option<f64>,
    scale_factor: f64,
    system_scroll_lines: u32,
    viewport_height_css: f64,
) -> (f64, f64) {
    if pixel_dx.is_some() || pixel_dy.is_some() {
        let px = pixel_dx.filter(|v| v.is_finite()).unwrap_or(0.0);
        let py = pixel_dy.filter(|v| v.is_finite()).unwrap_or(0.0);
        return (px, py);
    }
    compute_wheel_delta_from_lines(
        line_dx,
        line_dy,
        scale_factor,
        system_scroll_lines,
        viewport_height_css,
    )
}

/// Builds a safe instant `window.scrollTo(...)` call for scrollbar dragging or track clicks.
///
/// Non-finite and negative coordinates are clamped to `0.0`.
pub fn scroll_target_js(x: f64, y: f64) -> String {
    let sx = sanitize_size(x);
    let sy = sanitize_size(y);
    format!("window.scrollTo({{left:{sx:.2},top:{sy:.2},behavior:'instant'}});")
}

fn sanitize_size(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn normalize_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale.max(0.1)
    } else {
        1.0
    }
}

fn unquote_json_string(input: &str) -> Option<String> {
    let body = input.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                _ => return None,
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn compute_thumb_span(
    track_start: f32,
    track_len: f32,
    client_size: f64,
    scroll_size: f64,
    scroll_offset: f64,
) -> (f32, f32) {
    if track_len <= 0.0 || scroll_size <= 0.0 || client_size <= 0.0 {
        return (track_start, 0.0);
    }
    let ratio = (client_size / scroll_size).clamp(0.0, 1.0) as f32;
    let thumb_len = (track_len * ratio).max(MIN_THUMB_CSS).min(track_len);
    let max_scroll = (scroll_size - client_size).max(0.0);
    let pos_ratio = if max_scroll > 0.0 {
        (scroll_offset / max_scroll).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let travel = (track_len - thumb_len).max(0.0);
    (track_start + travel * pos_ratio, thumb_len)
}

const fn with_alpha(c: Color, a: u8) -> Color {
    Color::rgba(c.r, c.g, c.b, a)
}

const fn thumb_color(muted: Color, accent: Color, dragging: bool, hovered: bool) -> Color {
    if dragging {
        with_alpha(accent, 0xff)
    } else if hovered {
        with_alpha(accent, 0xd8)
    } else {
        with_alpha(muted, 0x99)
    }
}

fn fill_rect_css(pixmap: &mut PixmapMut<'_>, rect: UiRect, scale: f32, color: Color) {
    let Some(bounds) = Rect::from_ltrb(
        (rect.x * scale).round(),
        (rect.y * scale).round(),
        ((rect.x + rect.w) * scale).round(),
        ((rect.y + rect.h) * scale).round(),
    ) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    pixmap.fill_rect(bounds, &paint, Transform::identity(), None);
}

fn fill_round_rect_css(
    pixmap: &mut PixmapMut<'_>,
    rect: UiRect,
    radius: f32,
    scale: f32,
    color: Color,
) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let r = radius.min(rect.w.min(rect.h) * 0.5);
    if r <= 0.0 {
        fill_rect_css(pixmap, rect, scale, color);
        return;
    }
    let k = r * 0.552_284_8;
    let x = rect.x;
    let y = rect.y;
    let right = x + rect.w;
    let bottom = y + rect.h;
    let mut b = PathBuilder::new();
    b.move_to(x + r, y);
    b.line_to(right - r, y);
    b.cubic_to(right - r + k, y, right, y + r - k, right, y + r);
    b.line_to(right, bottom - r);
    b.cubic_to(
        right,
        bottom - r + k,
        right - r + k,
        bottom,
        right - r,
        bottom,
    );
    b.line_to(x + r, bottom);
    b.cubic_to(x + r - k, bottom, x, bottom - r + k, x, bottom - r);
    b.line_to(x, y + r);
    b.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    b.close();
    if let Some(path) = b.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(color.r, color.g, color.b, color.a);
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::from_scale(scale, scale),
            None,
        );
    }
}
