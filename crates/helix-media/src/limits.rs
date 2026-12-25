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
/// Maximum pooled decoded frame slots per player (bounded backpressure).
pub const MAX_FRAME_POOL_SLOTS: usize = 4;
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

    /// Releases all retained buffers immediately (tab close / pause reclamation).
    pub fn clear(&mut self) {
        self.free.clear();
        self.free.shrink_to_fit();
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
