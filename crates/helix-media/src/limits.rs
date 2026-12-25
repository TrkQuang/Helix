//! Hard resource limits enforced across IPC, Media Utility Process, decoder, and frame pools.

/// Maximum size of a control (non-video-frame, non-chunk) IPC message (64 KiB).
pub const MAX_CONTROL_MSG_BYTES: usize = 64 * 1024;
/// Maximum media byte chunk sent per `PushData` IPC message (1 MiB).
pub const MAX_CHUNK_BYTES: usize = 1024 * 1024;
/// Maximum serialized IPC frame message size (16 MiB — fits 1080p BGRA8 `8.29 MB` + header).
pub const MAX_FRAME_MSG_BYTES: usize = 16 * 1024 * 1024;
/// Maximum permitted decoded video width in pixels (4K UHD).
pub const MAX_VIDEO_WIDTH: u32 = 4096;
/// Maximum permitted decoded video height in pixels (4K UHD).
pub const MAX_VIDEO_HEIGHT: u32 = 2160;
/// Maximum buffered compressed bytes per player inside the Media Utility Process (64 MiB).
pub const MAX_STREAM_BUFFER_BYTES: usize = 64 * 1024 * 1024;
/// Maximum pooled decoded frame slots per player (bounded backpressure; reduced from 4 -> 2 in Phase 14.2).
pub const MAX_FRAME_POOL_SLOTS: usize = 2;
/// Maximum concurrent active players inside one Media Utility Process.
pub const MAX_CONCURRENT_PLAYERS: usize = 8;
/// Job Object committed-memory ceiling for the Media Utility Process (512 MiB).
pub const MEDIA_UTILITY_MEMORY_LIMIT_BYTES: usize = 512 * 1024 * 1024;
/// Maximum permitted audio sample rate (Hz).
pub const MAX_AUDIO_SAMPLE_RATE: u32 = 192_000;
/// Maximum permitted audio channels.
pub const MAX_AUDIO_CHANNELS: u32 = 8;

/// Validated runtime limits for a media utility session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaLimits {
    /// Maximum compressed bytes buffered per player.
    pub max_stream_buffer_bytes: usize,
    /// Maximum concurrent players.
    pub max_concurrent_players: usize,
    /// Maximum frame pool slots per player.
    pub max_frame_pool_slots: usize,
    /// Maximum decoded video width.
    pub max_video_width: u32,
    /// Maximum decoded video height.
    pub max_video_height: u32,
    /// Maximum raw frame payload size (bytes).
    pub max_frame_bytes: usize,
}

impl Default for MediaLimits {
    fn default() -> Self {
        Self {
            max_stream_buffer_bytes: MAX_STREAM_BUFFER_BYTES,
            max_concurrent_players: MAX_CONCURRENT_PLAYERS,
            max_frame_pool_slots: MAX_FRAME_POOL_SLOTS,
            max_video_width: MAX_VIDEO_WIDTH,
            max_video_height: MAX_VIDEO_HEIGHT,
            max_frame_bytes: MAX_FRAME_MSG_BYTES,
        }
    }
}

impl MediaLimits {
    /// Checks decoded BGRA8 dimensions and returns the exact byte length on success.
    pub fn validate_video_dimensions(&self, width: u32, height: u32) -> Option<usize> {
        if width == 0
            || height == 0
            || width > self.max_video_width
            || height > self.max_video_height
        {
            return None;
        }
        let pixels = (width as usize).checked_mul(height as usize)?;
        let bytes = pixels.checked_mul(4)?;
        if bytes > self.max_frame_bytes {
            return None;
        }
        Some(bytes)
    }
}

/// Bounded reusable BGRA8 frame buffer pool (eliminates per-frame 3–8 MiB heap churn).
#[derive(Debug)]
pub struct FrameBufferPool {
    max_slots: usize,
    free: Vec<Vec<u8>>,
}

impl FrameBufferPool {
    /// Creates a new bounded pool holding at most `max_slots` buffers.
    pub fn new(max_slots: usize) -> Self {
        Self {
            max_slots: max_slots.max(1),
            free: Vec::new(),
        }
    }

    /// Acquires a buffer of exact length `byte_len`, reusing a pooled allocation when possible.
    pub fn acquire(&mut self, byte_len: usize) -> Vec<u8> {
        if let Some(mut buf) = self.free.pop() {
            buf.resize(byte_len, 0);
            return buf;
        }
        vec![0_u8; byte_len]
    }

    /// Returns a buffer to the pool, dropping it immediately if the pool is already full.
    pub fn release(&mut self, buf: Vec<u8>) {
        if self.free.len() < self.max_slots && buf.capacity() <= MAX_FRAME_MSG_BYTES {
            self.free.push(buf);
        }
    }

    /// Number of idle buffers currently retained in the pool.
    pub fn pooled_count(&self) -> usize {
        self.free.len()
    }

    /// Total heap bytes currently retained in idle pooled buffers.
    pub fn pooled_capacity_bytes(&self) -> usize {
        self.free.iter().map(Vec::capacity).sum()
    }

    /// Trims retained idle buffers down to at most `keep` slots (multi-player memory pressure).
    pub fn trim_to(&mut self, keep: usize) {
        self.max_slots = keep.max(1);
        while self.free.len() > self.max_slots {
            let _ = self.free.pop();
        }
        self.free.shrink_to_fit();
    }

    /// Releases all retained buffers immediately (tab close / pause reclamation).
    pub fn clear(&mut self) {
        self.free.clear();
        self.free.shrink_to_fit();
    }
}

/// Trạng thái vòng đời rõ ràng của một slot khung hình video (ADR-0046).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameLifecycleState {
    /// Trống, sẵn sàng cấp phát cho decoder.
    Free,
    /// Decoder đang ghi frame mới vào slot.
    Decoding,
    /// Đã decode xong, sẵn sàng gửi/tiêu thụ.
    Ready,
    /// Compositor / IPC đang giữ slot (cấm ghi đè hoặc hủy sớm).
    InUse,
    /// Đã trình chiếu xong, chờ thu hồi.
    Presented,
    /// Thu hồi do seek/hủy/tab đóng; chỉ giải phóng khi hết tham chiếu.
    Retired,
}

/// Bản ghi theo dõi một slot trong vòng đời có giới hạn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameLifecycleSlot {
    /// Chỉ số slot cố định.
    pub slot_id: usize,
    /// Trạng thái hiện tại.
    pub state: FrameLifecycleState,
    /// Thế hệ seek gắn với frame.
    pub generation: u64,
    /// Presentation timestamp (ms).
    pub pts_ms: u64,
}

/// Bộ điều phối slot có giới hạn kèm kiểm tra `generation` và backpressure (Phase 14.2).
#[derive(Debug)]
pub struct FrameSlotRing {
    slots: Vec<FrameLifecycleSlot>,
    active_generation: u64,
    dropped_backpressure: u64,
    dropped_stale: u64,
}

impl FrameSlotRing {
    /// Khởi tạo ring hữu hạn gồm `capacity` slot ở trạng thái `Free`.
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.clamp(1, 8);
        let slots = (0..cap)
            .map(|id| FrameLifecycleSlot {
                slot_id: id,
                state: FrameLifecycleState::Free,
                generation: 0,
                pts_ms: 0,
            })
            .collect();
        Self {
            slots,
            active_generation: 0,
            dropped_backpressure: 0,
            dropped_stale: 0,
        }
    }

    /// Cấp 1 slot `Free` để decode; nếu toàn bộ slot đang bận thì áp dụng backpressure.
    pub fn acquire_for_decode(&mut self, pts_ms: u64) -> Option<usize> {
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.state == FrameLifecycleState::Free)?;
        slot.state = FrameLifecycleState::Decoding;
        slot.generation = self.active_generation;
        slot.pts_ms = pts_ms;
        Some(slot.slot_id)
    }

    /// Đánh dấu backpressure khi compositor chậm hơn decoder.
    pub fn record_backpressure_drop(&mut self) {
        self.dropped_backpressure += 1;
    }

    /// Chuyển trạng thái `Decoding -> Ready` nếu đúng generation.
    pub fn mark_ready(&mut self, slot_id: usize) -> bool {
        let Some(s) = self.slots.get_mut(slot_id) else {
            return false;
        };
        if s.state != FrameLifecycleState::Decoding {
            return false;
        }
        if s.generation != self.active_generation {
            s.state = FrameLifecycleState::Free;
            self.dropped_stale += 1;
            return false;
        }
        s.state = FrameLifecycleState::Ready;
        true
    }

    /// Chuyển trạng thái `Ready -> InUse` cho consumer; từ chối nếu sai generation.
    pub fn mark_in_use(&mut self, slot_id: usize) -> bool {
        let Some(s) = self.slots.get_mut(slot_id) else {
            return false;
        };
        if s.state != FrameLifecycleState::Ready {
            return false;
        }
        if s.generation != self.active_generation {
            s.state = FrameLifecycleState::Free;
            self.dropped_stale += 1;
            return false;
        }
        s.state = FrameLifecycleState::InUse;
        true
    }

    /// Chuyển trạng thái `InUse -> Presented -> Free` khi hoàn tất hiển thị/gửi.
    pub fn finish_present(&mut self, slot_id: usize) -> bool {
        let Some(s) = self.slots.get_mut(slot_id) else {
            return false;
        };
        if s.state != FrameLifecycleState::InUse {
            return false;
        }
        s.state = FrameLifecycleState::Presented;
        s.state = FrameLifecycleState::Free;
        true
    }

    /// Tăng generation khi Seek: mọi slot `Ready`/`Decoding` cũ chuyển `Retired` (hoặc `Free`),
    /// riêng slot `InUse` được đánh dấu `Retired` chờ consumer nhả.
    pub fn advance_generation(&mut self, new_generation: u64) {
        self.active_generation = new_generation;
        for s in &mut self.slots {
            match s.state {
                FrameLifecycleState::InUse => s.state = FrameLifecycleState::Retired,
                FrameLifecycleState::Decoding
                | FrameLifecycleState::Ready
                | FrameLifecycleState::Presented => {
                    s.state = FrameLifecycleState::Free;
                    self.dropped_stale += 1;
                }
                FrameLifecycleState::Free | FrameLifecycleState::Retired => {}
            }
        }
    }

    /// Thu hồi slot `Retired` sau khi consumer hoàn tất đọc.
    pub fn release_retired(&mut self, slot_id: usize) {
        if let Some(s) = self.slots.get_mut(slot_id) {
            if s.state == FrameLifecycleState::Retired || s.state == FrameLifecycleState::InUse {
                s.state = FrameLifecycleState::Free;
            }
        }
    }

    /// Tổng số slot đang được giữ (`!= Free`).
    pub fn busy_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|s| s.state != FrameLifecycleState::Free)
            .count()
    }

    /// Trạng thái của 1 slot.
    pub fn state_of(&self, slot_id: usize) -> Option<FrameLifecycleState> {
        self.slots.get(slot_id).map(|s| s.state)
    }

    /// Số frame bị drop do backpressure.
    pub const fn dropped_backpressure(&self) -> u64 {
        self.dropped_backpressure
    }

    /// Số frame cũ bị thu hồi do đổi generation.
    pub const fn dropped_stale(&self) -> u64 {
        self.dropped_stale
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_dimension_bounds_enforced() {
        let lim = MediaLimits::default();
        assert_eq!(lim.validate_video_dimensions(854, 480), Some(854 * 480 * 4));
        assert_eq!(
            lim.validate_video_dimensions(1920, 1080),
            Some(1920 * 1080 * 4)
        );
        assert_eq!(lim.validate_video_dimensions(0, 480), None);
        assert_eq!(lim.validate_video_dimensions(8192, 4320), None);
        assert_eq!(lim.validate_video_dimensions(4096, 2160), None); // 35.3 MB > 16 MiB frame limit
    }

    #[test]
    fn frame_buffer_pool_is_bounded_and_reclaims() {
        let mut pool = FrameBufferPool::new(2);
        let b1 = pool.acquire(1024);
        let b2 = pool.acquire(1024);
        let b3 = pool.acquire(1024);
        pool.release(b1);
        pool.release(b2);
        pool.release(b3);
        assert_eq!(pool.pooled_count(), 2);
        pool.clear();
        assert_eq!(pool.pooled_count(), 0);
        assert_eq!(pool.pooled_capacity_bytes(), 0);
    }
}
