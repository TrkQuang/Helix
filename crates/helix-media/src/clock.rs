//! Đồng hồ đồng bộ âm thanh/hình ảnh (`AvSyncClock`) dựa trên WASAPI hardware clock
//! hoặc đồng hồ monotonic dự phòng. Sử dụng cửa sổ trượt `VecDeque` (`2048` mẫu) để tính
//! chính xác **Median**, **P95**, **Max** và **drift slope** trong các phiên phát/soak dài,
//! kèm cơ chế `seek_generation` và `discontinuity` ngăn frame cũ gây lệch đồng hồ.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Quyết định lịch trình hiển thị frame từ [`AvSyncClock::evaluate_video_frame_gen`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncDecision {
    /// Hiển thị frame ngay lập tức.
    PresentNow,
    /// Chờ một khoảng có giới hạn trước khi hiển thị (không busy-wait).
    Wait(Duration),
    /// Frame quá trễ so với đồng hồ âm thanh; bỏ qua để không tích tụ độ trễ.
    DropLate,
    /// Frame thuộc thế hệ seek cũ; bỏ qua âm thầm không làm nhiễu thống kê drift.
    DropStaleGeneration,
}

/// Ngưỡng trễ dưới mức này sẽ drop frame video (ms).
pub const LATE_DROP_THRESHOLD_MS: f64 = -45.0;
/// Ngưỡng sớm trên mức này sẽ ngủ có giới hạn (ms).
pub const EARLY_WAIT_THRESHOLD_MS: f64 = 10.0;
/// Thời gian chờ tối đa mỗi lần để `Pause`/`Stop`/`Seek` phản hồi tức thời (ms).
pub const MAX_WAIT_SLICE_MS: u64 = 50;
/// Giới hạn số mẫu drift giữ lại trong RAM (cửa sổ trượt bounded memory).
const MAX_DRIFT_SAMPLES: usize = 2048;

/// Theo dõi đồng hồ phát, thế hệ seek và thống kê độ lệch A/V.
#[derive(Clone, Debug)]
pub struct AvSyncClock {
    origin: Option<Instant>,
    epoch_start: Instant,
    paused_at_ms: f64,
    is_paused: bool,
    seek_generation: u64,
    discontinuity: bool,
    samples: u64,
    sum_abs_drift_ms: f64,
    max_abs_drift_ms: f64,
    dropped_frames: u64,
    stale_frames_dropped: u64,
    recent_abs_drifts: VecDeque<f64>,
    recent_signed_drifts: VecDeque<(f64, f64)>, // (epoch_elapsed_s, drift_ms)
}

impl Default for AvSyncClock {
    fn default() -> Self {
        Self::new()
    }
}

impl AvSyncClock {
    /// Tạo đồng hồ dừng ở mốc `0.0 ms`, `seek_generation = 0`.
    pub fn new() -> Self {
        Self {
            origin: None,
            epoch_start: Instant::now(),
            paused_at_ms: 0.0,
            is_paused: true,
            seek_generation: 0,
            discontinuity: false,
            samples: 0,
            sum_abs_drift_ms: 0.0,
            max_abs_drift_ms: 0.0,
            dropped_frames: 0,
            stale_frames_dropped: 0,
            recent_abs_drifts: VecDeque::with_capacity(MAX_DRIFT_SAMPLES.min(256)),
            recent_signed_drifts: VecDeque::with_capacity(MAX_DRIFT_SAMPLES.min(256)),
        }
    }

    /// Bắt đầu hoặc tiếp tục đồng hồ monotonic từ vị trí đã tạm dừng.
    pub fn start(&mut self) {
        if self.is_paused {
            self.origin = Some(Instant::now());
            self.is_paused = false;
        }
    }

    /// Tạm dừng đồng hồ, giữ nguyên mốc hiện tại.
    pub fn pause(&mut self) {
        if !self.is_paused {
            self.paused_at_ms = self.monotonic_ms();
            self.origin = None;
            self.is_paused = true;
        }
    }

    /// Đặt lại đồng hồ tới mốc seek (ms).
    pub fn reset_to_ms(&mut self, pos_ms: f64) {
        self.paused_at_ms = if pos_ms.is_finite() {
            pos_ms.max(0.0)
        } else {
            0.0
        };
        if !self.is_paused {
            self.origin = Some(Instant::now());
        }
    }

    /// Đánh dấu một discontinuity do seek: tăng `seek_generation`, bật cờ `discontinuity`
    /// và neo lại mốc thời gian tới `pos_ms`.
    pub fn begin_seek(&mut self, pos_ms: f64, generation: u64) {
        self.seek_generation = generation;
        self.discontinuity = true;
        self.reset_to_ms(pos_ms);
    }

    /// Thế hệ seek hiện tại đang hợp lệ.
    pub fn seek_generation(&self) -> u64 {
        self.seek_generation
    }

    /// True nếu đồng hồ đang chờ frame hợp lệ đầu tiên sau seek.
    pub fn is_discontinuity(&self) -> bool {
        self.discontinuity
    }

    /// Xóa cờ discontinuity sau khi khung hình mới được neo thành công.
    pub fn clear_discontinuity(&mut self) {
        self.discontinuity = false;
    }

    /// Vị trí đồng hồ monotonic hiện tại (ms).
    pub fn monotonic_ms(&self) -> f64 {
        if self.is_paused {
            self.paused_at_ms
        } else {
            self.origin.map_or(self.paused_at_ms, |o| {
                self.paused_at_ms + o.elapsed().as_secs_f64() * 1000.0
            })
        }
    }

    /// Đánh giá một frame video ở thế hệ hiện tại.
    pub fn evaluate_video_frame(
        &mut self,
        video_pts_ms: f64,
        audio_clock_ms: Option<f64>,
    ) -> SyncDecision {
        let gen = self.seek_generation;
        self.evaluate_video_frame_gen(video_pts_ms, gen, audio_clock_ms)
    }

    /// Đánh giá frame video kèm kiểm tra `frame_generation`.
    ///
    /// Nếu `frame_generation != self.seek_generation`, frame bị loại bỏ ngay bằng
    /// [`SyncDecision::DropStaleGeneration`] mà không ghi vào thống kê drift.
    pub fn evaluate_video_frame_gen(
        &mut self,
        video_pts_ms: f64,
        frame_generation: u64,
        audio_clock_ms: Option<f64>,
    ) -> SyncDecision {
        if frame_generation != self.seek_generation {
            self.stale_frames_dropped += 1;
            return SyncDecision::DropStaleGeneration;
        }
        if self.discontinuity {
            self.discontinuity = false;
        }
        let ref_ms = audio_clock_ms.unwrap_or_else(|| self.monotonic_ms());
        let drift_ms = video_pts_ms - ref_ms;
        if !drift_ms.is_finite() {
            return SyncDecision::DropLate;
        }
        let abs_drift = drift_ms.abs();
        self.samples += 1;
        self.sum_abs_drift_ms += abs_drift;
        if abs_drift > self.max_abs_drift_ms {
            self.max_abs_drift_ms = abs_drift;
        }
        // Cửa sổ trượt VecDeque giữ luôn 2048 mẫu mới nhất và trục X monotonic (`epoch_start`).
        if self.recent_abs_drifts.len() >= MAX_DRIFT_SAMPLES {
            let _ = self.recent_abs_drifts.pop_front();
        }
        self.recent_abs_drifts.push_back(abs_drift);
        if self.recent_signed_drifts.len() >= MAX_DRIFT_SAMPLES {
            let _ = self.recent_signed_drifts.pop_front();
        }
        let epoch_s = self.epoch_start.elapsed().as_secs_f64();
        self.recent_signed_drifts.push_back((epoch_s, drift_ms));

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

    /// Độ lệch tuyệt đối trung bình (ms).
    pub fn avg_abs_drift_ms(&self) -> f64 {
        if self.samples == 0 {
            0.0
        } else {
            self.sum_abs_drift_ms / (self.samples as f64)
        }
    }

    /// Độ lệch tuyệt đối trung vị — Median (ms) trên cửa sổ trượt 2048 mẫu.
    pub fn median_abs_drift_ms(&self) -> f64 {
        percentile(&self.recent_abs_drifts, 0.50)
    }

    /// Độ lệch tuyệt đối phân vị thứ 95 — P95 (ms) trên cửa sổ trượt 2048 mẫu.
    pub fn p95_abs_drift_ms(&self) -> f64 {
        percentile(&self.recent_abs_drifts, 0.95)
    }

    /// Độ dốc trôi đồng hồ (ms/giây) tính trên trục thời gian monotonic (`epoch_start`).
    pub fn drift_slope_ms_per_s(&self) -> f64 {
        let n = self.recent_signed_drifts.len();
        if n < 2 {
            return 0.0;
        }
        let nf = n as f64;
        let mean_x = self.recent_signed_drifts.iter().map(|p| p.0).sum::<f64>() / nf;
        let mean_y = self.recent_signed_drifts.iter().map(|p| p.1).sum::<f64>() / nf;
        let mut num = 0.0_f64;
        let mut den = 0.0_f64;
        for &(x_s, y) in &self.recent_signed_drifts {
            let dx = x_s - mean_x;
            num += dx * (y - mean_y);
            den += dx * dx;
        }
        if den.abs() < 1e-6 {
            0.0
        } else {
            num / den
        }
    }

    /// Độ lệch tuyệt đối lớn nhất (ms).
    pub fn max_abs_drift_ms(&self) -> f64 {
        self.max_abs_drift_ms
    }

    /// Số frame video đã bỏ qua vì quá trễ.
    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames
    }

    /// Số frame cũ bị từ chối do sai `seek_generation`.
    pub fn stale_frames_dropped(&self) -> u64 {
        self.stale_frames_dropped
    }
}

fn percentile(samples: &VecDeque<f64>, p: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sorted: Vec<f64> = samples.iter().copied().collect();
    sorted.sort_by(f64::total_cmp);
    let idx = (((sorted.len() - 1) as f64) * p.clamp(0.0, 1.0)).round() as usize;
    sorted[idx]
}
