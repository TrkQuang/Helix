//! Invalidation coalescing frame scheduler and frame-time diagnostics.

/// Highest-cost pipeline stage required for the next scheduled frame.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum FrameUpdateKind {
    /// Nothing changed — skip frame completely (zero CPU/GPU work).
    #[default]
    None,
    /// Only Chrome UI overlay changed — reuse cached content display items if possible.
    CompositeOnly,
    /// Scroll offsets changed — rebuild `DisplayList` without style/layout recalculation.
    PaintOnly,
    /// Paint-only CSS properties changed (e.g. `color`, `background-color`, `opacity`) —
    /// restyle and refresh box styles + `DisplayList` without running layout.
    StyleAndPaint,
    /// Viewport resized or box dirtied — re-run layout + paint without restyling.
    LayoutAndPaint,
    /// DOM, stylesheet, or interactive `:hover`/`:active`/`:focus` changed — full restyle→layout→paint.
    FullStyleAndLayout,
}

/// Cumulative runtime scheduling and timing telemetry.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct FrameDiagnostics {
    /// Frames skipped because nothing was dirty.
    pub idle_skips: u64,
    /// Total frames emitted.
    pub frames_rendered: u64,
    /// Frames that only recomposited Chrome / existing content.
    pub composite_only_frames: u64,
    /// Frames that rebuilt `DisplayList` without relayout (e.g. scrolling).
    pub paint_only_frames: u64,
    /// Frames that restyled and repainted without running layout (paint-only inline styles).
    pub style_and_paint_frames: u64,
    /// Frames that re-ran layout + paint (e.g. viewport resize).
    pub layout_frames: u64,
    /// Frames that re-ran style + layout + paint.
    pub full_restyle_frames: u64,
    /// Most recent frame preparation duration in nanoseconds.
    pub last_frame_ns: u64,
    /// Cumulative frame preparation time in nanoseconds.
    pub total_frame_ns: u64,
}

impl FrameDiagnostics {
    /// Average frame preparation time in milliseconds.
    pub fn avg_frame_ms(&self) -> f64 {
        if self.frames_rendered == 0 {
            0.0
        } else {
            (self.total_frame_ns as f64 / self.frames_rendered as f64) / 1e6
        }
    }

    /// Most recent frame preparation time in milliseconds.
    pub fn last_frame_ms(&self) -> f64 {
        self.last_frame_ns as f64 / 1e6
    }
}

/// Coalesces multiple invalidations into a single minimal frame update.
#[derive(Clone, Debug, Default)]
pub struct FrameScheduler {
    pending: FrameUpdateKind,
    diagnostics: FrameDiagnostics,
}

impl FrameScheduler {
    /// Creates an idle frame scheduler.
    pub const fn new() -> Self {
        Self {
            pending: FrameUpdateKind::None,
            diagnostics: FrameDiagnostics {
                idle_skips: 0,
                frames_rendered: 0,
                composite_only_frames: 0,
                paint_only_frames: 0,
                style_and_paint_frames: 0,
                layout_frames: 0,
                full_restyle_frames: 0,
                last_frame_ns: 0,
                total_frame_ns: 0,
            },
        }
    }

    /// Elevates the pending update level to at least `kind`.
    pub fn invalidate(&mut self, kind: FrameUpdateKind) {
        if kind > self.pending {
            self.pending = kind;
        }
    }

    /// Returns `true` when at least one update is queued.
    pub fn needs_redraw(&self) -> bool {
        self.pending != FrameUpdateKind::None
    }

    /// Peeks at the highest pending update level without clearing it.
    pub const fn pending(&self) -> FrameUpdateKind {
        self.pending
    }

    /// Atomically takes and clears the coalesced update level.
    pub fn take_pending(&mut self) -> FrameUpdateKind {
        let out = self.pending;
        self.pending = FrameUpdateKind::None;
        if out == FrameUpdateKind::None {
            self.diagnostics.idle_skips += 1;
        }
        out
    }

    /// Records completion telemetry for an executed frame.
    pub fn record_frame(&mut self, kind: FrameUpdateKind, duration_ns: u64) {
        if kind == FrameUpdateKind::None {
            self.diagnostics.idle_skips += 1;
            return;
        }
        self.diagnostics.frames_rendered += 1;
        self.diagnostics.last_frame_ns = duration_ns;
        self.diagnostics.total_frame_ns =
            self.diagnostics.total_frame_ns.saturating_add(duration_ns);
        match kind {
            FrameUpdateKind::None => {}
            FrameUpdateKind::CompositeOnly => self.diagnostics.composite_only_frames += 1,
            FrameUpdateKind::PaintOnly => self.diagnostics.paint_only_frames += 1,
            FrameUpdateKind::StyleAndPaint => self.diagnostics.style_and_paint_frames += 1,
            FrameUpdateKind::LayoutAndPaint => self.diagnostics.layout_frames += 1,
            FrameUpdateKind::FullStyleAndLayout => self.diagnostics.full_restyle_frames += 1,
        }
    }

    /// Returns cumulative scheduling diagnostics.
    pub const fn diagnostics(&self) -> &FrameDiagnostics {
        &self.diagnostics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_to_highest_stage_and_tracks_idle_skips() {
        let mut s = FrameScheduler::new();
        assert!(!s.needs_redraw());
        assert_eq!(s.take_pending(), FrameUpdateKind::None);
        assert_eq!(s.diagnostics().idle_skips, 1);

        s.invalidate(FrameUpdateKind::CompositeOnly);
        s.invalidate(FrameUpdateKind::LayoutAndPaint);
        s.invalidate(FrameUpdateKind::PaintOnly);
        assert_eq!(s.pending(), FrameUpdateKind::LayoutAndPaint);
        let taken = s.take_pending();
        s.record_frame(taken, 2_000_000);
        assert_eq!(s.diagnostics().layout_frames, 1);
        assert!(!s.needs_redraw());
    }
}
