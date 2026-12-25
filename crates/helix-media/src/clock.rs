//! Audio/video synchronization clock using WASAPI hardware position or monotonic fallback.

use std::time::{Duration, Instant};

/// Action returned by [`AvSyncClock::evaluate_video_frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncDecision {
    /// Display the frame immediately.
    PresentNow,
    /// Sleep for the returned duration before presenting (bounded, zero busy waiting).
    Wait(Duration),
    /// Frame is too late relative to the audio clock; drop it to prevent A/V lag.
    DropLate,
}

/// Threshold below which a late video frame is dropped (ms).
pub const LATE_DROP_THRESHOLD_MS: f64 = -45.0;
/// Threshold above which an early video frame waits before presenting (ms).
pub const EARLY_WAIT_THRESHOLD_MS: f64 = 10.0;
/// Maximum single wait interval (ms) so pause/stop/seek stay responsive.
pub const MAX_WAIT_SLICE_MS: u64 = 50;

/// Tracks playback clock and A/V synchronization drift statistics.
#[derive(Clone, Debug)]
pub struct AvSyncClock {
    origin: Option<Instant>,
    paused_at_ms: f64,
    is_paused: bool,
    samples: u64,
    sum_abs_drift_ms: f64,
    max_abs_drift_ms: f64,
    dropped_frames: u64,
}

impl Default for AvSyncClock {
    fn default() -> Self {
        Self::new()
    }
}

impl AvSyncClock {
    /// Creates a new stopped clock anchored at `0.0 ms`.
    pub fn new() -> Self {
        Self {
            origin: None,
            paused_at_ms: 0.0,
            is_paused: true,
            samples: 0,
            sum_abs_drift_ms: 0.0,
            max_abs_drift_ms: 0.0,
            dropped_frames: 0,
        }
    }

    /// Starts or resumes the monotonic fallback clock from its paused position.
    pub fn start(&mut self) {
        if self.is_paused {
            self.origin = Some(Instant::now());
            self.is_paused = false;
        }
    }

    /// Pauses the clock, retaining current position.
    pub fn pause(&mut self) {
        if !self.is_paused {
            self.paused_at_ms = self.monotonic_ms();
            self.origin = None;
            self.is_paused = true;
        }
    }

    /// Resets the clock to an explicit seek target in milliseconds.
    pub fn reset_to_ms(&mut self, pos_ms: f64) {
        self.paused_at_ms = pos_ms.max(0.0);
        if !self.is_paused {
            self.origin = Some(Instant::now());
        }
    }

    /// Current monotonic clock position in milliseconds.
    pub fn monotonic_ms(&self) -> f64 {
        if self.is_paused {
            self.paused_at_ms
        } else {
            self.origin.map_or(self.paused_at_ms, |o| {
                self.paused_at_ms + o.elapsed().as_secs_f64() * 1000.0
            })
        }
    }

    /// Evaluates a video frame with `video_pts_ms` against `audio_clock_ms` (or monotonic clock).
    pub fn evaluate_video_frame(
        &mut self,
        video_pts_ms: f64,
        audio_clock_ms: Option<f64>,
    ) -> SyncDecision {
        let ref_ms = audio_clock_ms.unwrap_or_else(|| self.monotonic_ms());
        let drift_ms = video_pts_ms - ref_ms;
        let abs_drift = drift_ms.abs();
        self.samples += 1;
        self.sum_abs_drift_ms += abs_drift;
        if abs_drift > self.max_abs_drift_ms {
            self.max_abs_drift_ms = abs_drift;
        }

        if drift_ms < LATE_DROP_THRESHOLD_MS {
            self.dropped_frames += 1;
            SyncDecision::DropLate
        } else if drift_ms > EARLY_WAIT_THRESHOLD_MS {
            let wait_ms = (drift_ms as u64).min(MAX_WAIT_SLICE_MS);
            SyncDecision::Wait(Duration::from_millis(wait_ms))
        } else {
            SyncDecision::PresentNow
        }
    }

    /// Average absolute A/V drift observed (ms).
    pub fn avg_abs_drift_ms(&self) -> f64 {
        if self.samples == 0 {
            0.0
        } else {
            self.sum_abs_drift_ms / (self.samples as f64)
        }
    }

    /// Peak absolute A/V drift observed (ms).
    pub fn max_abs_drift_ms(&self) -> f64 {
        self.max_abs_drift_ms
    }

    /// Count of video frames dropped as too late.
    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_clock_presents_waits_and_drops_late() {
        let mut c = AvSyncClock::new();
        c.reset_to_ms(100.0);
        assert_eq!(
            c.evaluate_video_frame(102.0, Some(100.0)),
            SyncDecision::PresentNow
        );
        assert_eq!(
            c.evaluate_video_frame(130.0, Some(100.0)),
            SyncDecision::Wait(Duration::from_millis(30))
        );
        assert_eq!(
            c.evaluate_video_frame(20.0, Some(100.0)),
            SyncDecision::DropLate
        );
        assert_eq!(c.dropped_frames(), 1);
        assert!(c.max_abs_drift_ms() >= 80.0);
    }
}
