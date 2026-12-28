//! Safe, bounded binary IPC protocol between Browser Process, Renderer, and Media Utility Process.
//!
//! Wire format per frame: `[u32 LE payload_len][u8 tag][payload_bytes...]`.
//! All lengths, tags, strings, and dimensions are validated strictly before allocation.

use std::io::{Read, Write};

use crate::codec::{CodecCapability, CodecSupportLevel, MediaCapabilities};
use crate::error::MediaError;
use crate::limits::{MediaLimits, MAX_CHUNK_BYTES, MAX_CONTROL_MSG_BYTES, MAX_FRAME_MSG_BYTES};
use crate::sandbox::SelfSecurityReport;
use crate::wmf::shared_texture::{
    SharedFrameMetadata, SharedPixelFormat, VideoColorSpace, VideoNominalRange,
};

/// Protocol version header checked during handshake.
pub const PROTOCOL_VERSION: u32 = 1;
/// Size of the CSPRNG authentication token in bytes.
pub const AUTH_TOKEN_LEN: usize = 32;

const TAG_AUTH_HELLO: u8 = 0x01;
const TAG_AUTH_ACK: u8 = 0x02;

const TAG_CMD_QUERY_CAPS: u8 = 0x10;
const TAG_CMD_CREATE_PLAYER: u8 = 0x11;
const TAG_CMD_PUSH_DATA: u8 = 0x12;
const TAG_CMD_END_OF_STREAM: u8 = 0x13;
const TAG_CMD_PLAY: u8 = 0x14;
const TAG_CMD_PAUSE: u8 = 0x15;
const TAG_CMD_SEEK: u8 = 0x16;
const TAG_CMD_STOP: u8 = 0x17;
const TAG_CMD_SET_VOLUME: u8 = 0x18;
const TAG_CMD_SET_MUTE: u8 = 0x19;
const TAG_CMD_DESTROY_PLAYER: u8 = 0x1A;
const TAG_CMD_SET_INPUT_SIZE: u8 = 0x1B;
const TAG_CMD_SELF_SECURITY_CHECK: u8 = 0x1C;
const TAG_CMD_EXPORT_SHARED_TEST_FRAME: u8 = 0x1D;
const TAG_CMD_CONFIGURE_GPU_TARGET: u8 = 0x1E;
const TAG_CMD_SHUTDOWN: u8 = 0x1F;

const TAG_EVT_CAPABILITIES: u8 = 0x20;
const TAG_EVT_METADATA: u8 = 0x21;
const TAG_EVT_VIDEO_FRAME: u8 = 0x22;
const TAG_EVT_POSITION: u8 = 0x23;
const TAG_EVT_STATE_CHANGED: u8 = 0x24;
const TAG_EVT_SEEK_DONE: u8 = 0x25;
const TAG_EVT_END_OF_STREAM: u8 = 0x26;
const TAG_EVT_ERROR: u8 = 0x27;
const TAG_EVT_NEED_DATA: u8 = 0x28;
const TAG_EVT_ENOUGH_DATA: u8 = 0x29;
const TAG_EVT_PLAYER_CREATED: u8 = 0x2A;
const TAG_EVT_METRICS: u8 = 0x2B;
const TAG_EVT_PLAYER_DESTROYED: u8 = 0x2C;
const TAG_EVT_SELF_SECURITY_REPORT: u8 = 0x2D;
const TAG_EVT_SHARED_FRAME_EXPORTED: u8 = 0x2E;
const TAG_EVT_SHUTDOWN_ACK: u8 = 0x2F;
const TAG_EVT_GPU_SURFACE_POOL_READY: u8 = 0x30;
const TAG_EVT_GPU_FRAME_READY: u8 = 0x31;

/// Playback lifecycle state reported over IPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MediaPlaybackState {
    /// Stopped / idle.
    Stopped = 0,
    /// Buffering input data.
    Buffering = 1,
    /// Paused with resources held.
    Paused = 2,
    /// Actively decoding and presenting frames/audio.
    Playing = 3,
}

impl MediaPlaybackState {
    fn from_u8(v: u8) -> Result<Self, MediaError> {
        match v {
            0 => Ok(Self::Stopped),
            1 => Ok(Self::Buffering),
            2 => Ok(Self::Paused),
            3 => Ok(Self::Playing),
            other => Err(MediaError::InvalidMessage(format!(
                "invalid playback state byte {other}"
            ))),
        }
    }
}

/// Decoded media stream metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaMetadata {
    /// Duration in milliseconds if known.
    pub duration_ms: Option<u64>,
    /// Video width in pixels (`0` for audio-only).
    pub width: u32,
    /// Video height in pixels (`0` for audio-only).
    pub height: u32,
    /// True if stream supports seeking.
    pub is_seekable: bool,
    /// True if a video track was found.
    pub has_video: bool,
    /// True if an audio track was found.
    pub has_audio: bool,
    /// Audio sample rate (Hz), `0` if audio-absent.
    pub audio_sample_rate: u32,
    /// Audio channel count, `0` if audio-absent.
    pub audio_channels: u32,
    /// Container / format label (e.g. `"mp4"`, `"wav"`).
    pub format: String,
}

/// Runtime telemetry snapshot from the Media Utility Process.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MediaPlayerMetrics {
    /// Player identifier.
    pub player_id: u64,
    /// Decoder initialization time in milliseconds.
    pub init_ms: f64,
    /// First decoded video frame latency in milliseconds.
    pub first_frame_ms: f64,
    /// Audio startup latency in milliseconds.
    pub audio_start_ms: f64,
    /// Total video frames decoded.
    pub decoded_frames: u64,
    /// Total late video frames dropped by A/V sync.
    pub dropped_frames: u64,
    /// Total WASAPI buffer underruns observed.
    pub audio_underruns: u64,
    /// Average absolute A/V drift in milliseconds.
    pub avg_abs_drift_ms: f64,
    /// Median absolute A/V drift in milliseconds.
    pub median_abs_drift_ms: f64,
    /// 95th-percentile absolute A/V drift in milliseconds.
    pub p95_abs_drift_ms: f64,
    /// Peak absolute A/V drift in milliseconds.
    pub max_abs_drift_ms: f64,
    /// Linear drift slope in ms/s.
    pub drift_slope_ms_per_s: f64,
    /// True if DXVA/D3D11 hardware video decode was active.
    pub hardware_decode: bool,
    /// Dedicated GPU video memory used by DXGI adapter (bytes, `0` if unavailable).
    pub gpu_dedicated_bytes: u64,
    /// Shared GPU memory used by DXGI adapter (bytes, `0` if unavailable).
    pub gpu_shared_bytes: u64,
}

/// Commands sent from Browser Broker (or authenticated Renderer client) to Media Utility Process.
#[derive(Clone, Debug, PartialEq)]
pub enum MediaCommand {
    /// Authentication handshake sent immediately after pipe connect.
    AuthHello {
        /// Protocol version (`PROTOCOL_VERSION`).
        version: u32,
        /// 32-byte CSPRNG session token.
        token: [u8; AUTH_TOKEN_LEN],
    },
    /// Query live OS MFT codec capabilities.
    QueryCapabilities,
    /// Allocate a new isolated player instance.
    CreatePlayer {
        /// Caller-assigned player identifier.
        player_id: u64,
        /// Hint whether input stream is seekable.
        seekable: bool,
        /// Enable real Windows WASAPI audio playback (`false` for headless decode benchmarks).
        enable_audio: bool,
    },
    /// Inform utility process of known total stream byte length.
    SetInputSize {
        /// Target player ID.
        player_id: u64,
        /// Known content length in bytes.
        size_bytes: u64,
    },
    /// Push a bounded chunk of compressed media bytes into the in-memory `IMFByteStream`.
    PushData {
        /// Target player ID.
        player_id: u64,
        /// Raw container bytes (`<= MAX_CHUNK_BYTES`).
        data: Vec<u8>,
    },
    /// Signal end of compressed input stream.
    EndOfStream {
        /// Target player ID.
        player_id: u64,
    },
    /// Start or resume playback.
    Play {
        /// Target player ID.
        player_id: u64,
    },
    /// Pause playback while retaining decoder state.
    Pause {
        /// Target player ID.
        player_id: u64,
    },
    /// Seek to absolute position in seconds.
    Seek {
        /// Target player ID.
        player_id: u64,
        /// Target position in seconds.
        position_secs: f64,
    },
    /// Stop playback and release decoder/audio resources for this player.
    Stop {
        /// Target player ID.
        player_id: u64,
    },
    /// Set linear audio volume (`0.0..=1.0`).
    SetVolume {
        /// Target player ID.
        player_id: u64,
        /// Linear gain clamped to `[0.0, 1.0]`.
        volume: f64,
    },
    /// Mute or unmute audio output.
    SetMute {
        /// Target player ID.
        player_id: u64,
        /// True to mute.
        muted: bool,
    },
    /// Destroy player completely and reclaim all buffers.
    DestroyPlayer {
        /// Target player ID.
        player_id: u64,
    },
    /// Run OS-level self-isolation probes inside the live Media Utility Process.
    SelfSecurityCheck {
        /// Browser parent PID to test `OpenProcess(PROCESS_ALL_ACCESS)` against.
        browser_pid: u32,
    },
    /// PoC Phase 14.2: yêu cầu tiến trình Media Utility Low-IL tạo 1 D3D11 shared texture
    /// (`SHARED_NTHANDLE | SHARED_KEYEDMUTEX`) và gửi handle thô cho Broker nhân bản an toàn.
    ExportSharedTestFrame {
        /// Chiều rộng texture.
        width: u32,
        /// Chiều cao texture.
        height: u32,
        /// Định dạng pixel (`Nv12` / `Bgra8`).
        format: SharedPixelFormat,
        /// Không gian màu YCbCr.
        color_space: VideoColorSpace,
        /// Dải màu Limited / Full.
        nominal_range: VideoNominalRange,
        /// Thế hệ frame.
        generation: u64,
        /// Giá trị kênh Y (hoặc R với BGRA8).
        luma: u8,
        /// Giá trị kênh U (hoặc G với BGRA8).
        u_val: u8,
        /// Giá trị kênh V (hoặc B với BGRA8).
        v_val: u8,
    },
    /// Cấu hình GPU adapter LUID mục tiêu từ Browser Process (cấm Renderer gọi qua bridge).
    ConfigureGpuTarget {
        /// LUID của GPU adapter sở hữu `WindowRenderingContext`.
        adapter_luid: i64,
        /// Bật/tắt chế độ giải mã `NV12` VRAM shared-texture.
        enabled: bool,
    },
    /// Request clean shutdown of the Media Utility Process.
    Shutdown,
}

/// Events sent from Media Utility Process back to Browser Broker / Renderer.
#[derive(Clone, Debug, PartialEq)]
pub enum MediaEvent {
    /// Response to [`MediaCommand::AuthHello`].
    AuthAck {
        /// True if token and protocol version matched.
        ok: bool,
        /// Optional failure reason.
        reason: String,
    },
    /// Live host codec capability matrix.
    Capabilities(MediaCapabilities),
    /// Confirmation that player slot was allocated.
    PlayerCreated {
        /// Created player ID.
        player_id: u64,
    },
    /// Parsed media metadata from `IMFSourceReader`.
    Metadata {
        /// Source player ID.
        player_id: u64,
        /// Stream metadata.
        metadata: MediaMetadata,
    },
    /// Decoded `BGRA8` video frame ready for WebRender upload.
    VideoFrame {
        /// Source player ID.
        player_id: u64,
        /// Frame width in pixels.
        width: u32,
        /// Frame height in pixels.
        height: u32,
        /// Presentation timestamp in milliseconds.
        pts_ms: u64,
        /// Exact `width * height * 4` BGRA8 pixel buffer.
        bgra: Vec<u8>,
    },
    /// Current playback position update in seconds.
    Position {
        /// Source player ID.
        player_id: u64,
        /// Position in seconds.
        position_secs: f64,
    },
    /// Playback state transition.
    StateChanged {
        /// Source player ID.
        player_id: u64,
        /// New state.
        state: MediaPlaybackState,
    },
    /// Seek completed at `position_secs`.
    SeekDone {
        /// Source player ID.
        player_id: u64,
        /// Settled position in seconds.
        position_secs: f64,
    },
    /// Playback reached end of stream.
    EndOfStream {
        /// Source player ID.
        player_id: u64,
    },
    /// Player requests more compressed bytes.
    NeedData {
        /// Source player ID.
        player_id: u64,
    },
    /// Player buffer reached high-water mark.
    EnoughData {
        /// Source player ID.
        player_id: u64,
    },
    /// Playback or decoder error (isolated to this player or utility session).
    Error {
        /// Source player ID (`0` for utility-level errors).
        player_id: u64,
        /// Bounded error description.
        message: String,
    },
    /// Updated telemetry snapshot.
    Metrics(MediaPlayerMetrics),
    /// Confirmed synchronous teardown of a player instance.
    PlayerDestroyed {
        /// Destroyed player ID.
        player_id: u64,
    },
    /// Live self-security verification results from inside the sandboxed utility process.
    SelfSecurityReport(SelfSecurityReport),
    /// NT handle thuộc tiến trình utility và metadata đi kèm để Broker `DuplicateHandle`.
    SharedFrameExported {
        /// Giá trị handle trong không gian PID của Media Utility Process.
        raw_handle_in_utility: u64,
        /// Metadata đầy đủ để Broker xác minh adapter LUID và descriptor.
        metadata: SharedFrameMetadata,
    },
    /// Danh sách NT handle của vòng `SharedGpuSurface` (2 slot) để Broker nhân bản an toàn.
    /// TUYỆT ĐỐI KHÔNG chuyển tiếp sự kiện này sang Renderer `AppContainer`!
    GpuSurfacePoolReady {
        /// ID player nguồn.
        player_id: u64,
        /// Metadata chung của toàn bộ slot (format, color space, adapter LUID, kích thước).
        metadata: SharedFrameMetadata,
        /// Các raw NT handle trong không gian PID của Media Utility (tối đa 4).
        handles_in_utility: Vec<u64>,
    },
    /// Thông báo metadata một frame GPU đã sẵn sàng trong `GpuFrameRegistry` (0 pixel bytes!).
    GpuFrameReady {
        /// ID player nguồn.
        player_id: u64,
        /// Token 32-bit duy nhất toàn Browser do Broker đóng dấu (cho `VideoFrameData::Texture(u32)`).
        gpu_token: u32,
        /// Chỉ số slot trong vòng ring (`0..=3`).
        slot_index: u8,
        /// Thế hệ seek/pool để chống hiển thị frame cũ.
        generation: u64,
        /// Chiều rộng frame (pixel).
        width: u32,
        /// Chiều cao frame (pixel).
        height: u32,
        /// Presentation timestamp (ms).
        pts_ms: u64,
    },
    /// Utility process acknowledged shutdown.
    ShutdownAck,
}

/// Constant-time 32-byte token comparison to prevent timing side channels.
pub fn constant_time_eq_token(a: &[u8; AUTH_TOKEN_LEN], b: &[u8; AUTH_TOKEN_LEN]) -> bool {
    let mut diff = 0_u8;
    for i in 0..AUTH_TOKEN_LEN {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Encodes a 32-byte token as lowercase hex.
pub fn encode_token_hex(token: &[u8; AUTH_TOKEN_LEN]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(AUTH_TOKEN_LEN * 2);
    for &b in token {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Decodes a 64-char hex string into a 32-byte auth token.
pub fn decode_token_hex(s: &str) -> Result<[u8; AUTH_TOKEN_LEN], MediaError> {
    if s.len() != AUTH_TOKEN_LEN * 2 {
        return Err(MediaError::Unauthorized(String::from(
            "invalid auth token length",
        )));
    }
    let bytes = s.as_bytes();
    let mut out = [0_u8; AUTH_TOKEN_LEN];
    for i in 0..AUTH_TOKEN_LEN {
        let hi = from_hex(bytes[i * 2])?;
        let lo = from_hex(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Ok(out)
}

fn from_hex(b: u8) -> Result<u8, MediaError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(MediaError::Unauthorized(String::from(
            "invalid hex character in auth token",
        ))),
    }
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], MediaError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| MediaError::InvalidMessage(String::from("cursor overflow")))?;
        if end > self.buf.len() {
            return Err(MediaError::InvalidMessage(String::from(
                "truncated IPC payload",
            )));
        }
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, MediaError> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, MediaError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            v => Err(MediaError::InvalidMessage(format!("invalid bool byte {v}"))),
        }
    }

    fn take_array<const N: usize>(&mut self) -> Result<[u8; N], MediaError> {
        let slice = self.take(N)?;
        slice.try_into().map_err(|_| {
            MediaError::InvalidMessage(format!("expected {N} bytes, got {}", slice.len()))
        })
    }

    fn u32(&mut self) -> Result<u32, MediaError> {
        let b: [u8; 4] = self.take_array()?;
        Ok(u32::from_le_bytes(b))
    }

    fn u64(&mut self) -> Result<u64, MediaError> {
        let b: [u8; 8] = self.take_array()?;
        Ok(u64::from_le_bytes(b))
    }

    fn f64(&mut self) -> Result<f64, MediaError> {
        let b: [u8; 8] = self.take_array()?;
        let v = f64::from_le_bytes(b);
        if !v.is_finite() {
            return Err(MediaError::InvalidMessage(String::from(
                "non-finite float in IPC payload",
            )));
        }
        Ok(v)
    }

    fn string(&mut self, max_len: usize) -> Result<String, MediaError> {
        let len = self.u32()? as usize;
        if len > max_len {
            return Err(MediaError::LimitExceeded {
                resource: "ipc_string_len",
                actual: len,
                limit: max_len,
            });
        }
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| MediaError::InvalidMessage(String::from("invalid UTF-8 string")))
    }

    fn finish(&self) -> Result<(), MediaError> {
        if self.pos != self.buf.len() {
            return Err(MediaError::InvalidMessage(format!(
                "trailing {} bytes in IPC message",
                self.buf.len() - self.pos
            )));
        }
        Ok(())
    }
}

fn push_str(out: &mut Vec<u8>, s: &str, max_len: usize) -> Result<(), MediaError> {
    if s.len() > max_len {
        return Err(MediaError::LimitExceeded {
            resource: "ipc_string_len",
            actual: s.len(),
            limit: max_len,
        });
    }
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

/// Writes one length-prefixed frame enforcing `max_bytes`.
pub fn write_frame<W: Write>(
    writer: &mut W,
    payload: &[u8],
    max_bytes: usize,
) -> Result<(), MediaError> {
    if payload.is_empty() || payload.len() > max_bytes {
        return Err(MediaError::LimitExceeded {
            resource: "ipc_frame_bytes",
            actual: payload.len(),
            limit: max_bytes,
        });
    }
    let len_bytes = (payload.len() as u32).to_le_bytes();
    writer
        .write_all(&len_bytes)
        .map_err(|e| MediaError::Ipc(e.to_string()))?;
    writer
        .write_all(payload)
        .map_err(|e| MediaError::Ipc(e.to_string()))?;
    writer.flush().map_err(|e| MediaError::Ipc(e.to_string()))
}

/// Reads one length-prefixed frame enforcing `max_bytes` before allocation.
pub fn read_frame<R: Read>(reader: &mut R, max_bytes: usize) -> Result<Vec<u8>, MediaError> {
    let mut len_buf = [0_u8; 4];
    reader
        .read_exact(&mut len_buf)
        .map_err(|e| MediaError::Ipc(e.to_string()))?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 {
        return Err(MediaError::InvalidMessage(String::from("empty IPC frame")));
    }
    if len > max_bytes {
        return Err(MediaError::LimitExceeded {
            resource: "ipc_frame_bytes",
            actual: len,
            limit: max_bytes,
        });
    }
    let mut buf = vec![0_u8; len];
    reader
        .read_exact(&mut buf)
        .map_err(|e| MediaError::Ipc(e.to_string()))?;
    Ok(buf)
}

/// Serializes and writes a [`MediaCommand`].
pub fn write_command<W: Write>(writer: &mut W, cmd: &MediaCommand) -> Result<(), MediaError> {
    let payload = encode_command(cmd)?;
    let cap = match cmd {
        MediaCommand::PushData { .. } => MAX_CHUNK_BYTES + 32,
        _ => MAX_CONTROL_MSG_BYTES,
    };
    write_frame(writer, &payload, cap)
}

/// Reads and strictly validates a [`MediaCommand`].
pub fn read_command<R: Read>(reader: &mut R) -> Result<MediaCommand, MediaError> {
    let buf = read_frame(reader, MAX_CHUNK_BYTES + 32)?;
    decode_command(&buf)
}

/// Encodes a [`MediaCommand`] into validated bytes.
pub fn encode_command(cmd: &MediaCommand) -> Result<Vec<u8>, MediaError> {
    let mut out = Vec::with_capacity(64);
    match cmd {
        MediaCommand::AuthHello { version, token } => {
            out.push(TAG_AUTH_HELLO);
            out.extend_from_slice(&version.to_le_bytes());
            out.extend_from_slice(token);
        }
        MediaCommand::QueryCapabilities => out.push(TAG_CMD_QUERY_CAPS),
        MediaCommand::CreatePlayer {
            player_id,
            seekable,
            enable_audio,
        } => {
            out.push(TAG_CMD_CREATE_PLAYER);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.push(u8::from(*seekable));
            out.push(u8::from(*enable_audio));
        }
        MediaCommand::SetInputSize {
            player_id,
            size_bytes,
        } => {
            out.push(TAG_CMD_SET_INPUT_SIZE);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.extend_from_slice(&size_bytes.to_le_bytes());
        }
        MediaCommand::PushData { player_id, data } => {
            if data.len() > MAX_CHUNK_BYTES {
                return Err(MediaError::LimitExceeded {
                    resource: "push_data_chunk",
                    actual: data.len(),
                    limit: MAX_CHUNK_BYTES,
                });
            }
            out.push(TAG_CMD_PUSH_DATA);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(data);
        }
        MediaCommand::EndOfStream { player_id } => {
            out.push(TAG_CMD_END_OF_STREAM);
            out.extend_from_slice(&player_id.to_le_bytes());
        }
        MediaCommand::Play { player_id } => {
            out.push(TAG_CMD_PLAY);
            out.extend_from_slice(&player_id.to_le_bytes());
        }
        MediaCommand::Pause { player_id } => {
            out.push(TAG_CMD_PAUSE);
            out.extend_from_slice(&player_id.to_le_bytes());
        }
        MediaCommand::Seek {
            player_id,
            position_secs,
        } => {
            if !position_secs.is_finite() || *position_secs < 0.0 {
                return Err(MediaError::InvalidMessage(String::from(
                    "invalid seek position",
                )));
            }
            out.push(TAG_CMD_SEEK);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.extend_from_slice(&position_secs.to_le_bytes());
        }
        MediaCommand::Stop { player_id } => {
            out.push(TAG_CMD_STOP);
            out.extend_from_slice(&player_id.to_le_bytes());
        }
        MediaCommand::SetVolume { player_id, volume } => {
            let clamped = if volume.is_finite() {
                volume.clamp(0.0, 1.0)
            } else {
                return Err(MediaError::InvalidMessage(String::from(
                    "non-finite volume",
                )));
            };
            out.push(TAG_CMD_SET_VOLUME);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.extend_from_slice(&clamped.to_le_bytes());
        }
        MediaCommand::SetMute { player_id, muted } => {
            out.push(TAG_CMD_SET_MUTE);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.push(u8::from(*muted));
        }
        MediaCommand::DestroyPlayer { player_id } => {
            out.push(TAG_CMD_DESTROY_PLAYER);
            out.extend_from_slice(&player_id.to_le_bytes());
        }
        MediaCommand::SelfSecurityCheck { browser_pid } => {
            out.push(TAG_CMD_SELF_SECURITY_CHECK);
            out.extend_from_slice(&browser_pid.to_le_bytes());
        }
        MediaCommand::ExportSharedTestFrame {
            width,
            height,
            format,
            color_space,
            nominal_range,
            generation,
            luma,
            u_val,
            v_val,
        } => {
            out.push(TAG_CMD_EXPORT_SHARED_TEST_FRAME);
            out.extend_from_slice(&width.to_le_bytes());
            out.extend_from_slice(&height.to_le_bytes());
            out.push(*format as u8);
            out.push(*color_space as u8);
            out.push(*nominal_range as u8);
            out.extend_from_slice(&generation.to_le_bytes());
            out.push(*luma);
            out.push(*u_val);
            out.push(*v_val);
        }
        MediaCommand::ConfigureGpuTarget {
            adapter_luid,
            enabled,
        } => {
            out.push(TAG_CMD_CONFIGURE_GPU_TARGET);
            out.extend_from_slice(&adapter_luid.to_le_bytes());
            out.push(u8::from(*enabled));
        }
        MediaCommand::Shutdown => out.push(TAG_CMD_SHUTDOWN),
    }
    Ok(out)
}

/// Decodes and strictly validates a [`MediaCommand`] payload.
pub fn decode_command(payload: &[u8]) -> Result<MediaCommand, MediaError> {
    let mut cur = Cursor::new(payload);
    let tag = cur.u8()?;
    let cmd = match tag {
        TAG_AUTH_HELLO => {
            let version = cur.u32()?;
            let token: [u8; AUTH_TOKEN_LEN] = cur.take_array()?;
            MediaCommand::AuthHello { version, token }
        }
        TAG_CMD_QUERY_CAPS => MediaCommand::QueryCapabilities,
        TAG_CMD_CREATE_PLAYER => {
            let player_id = require_nonzero_player_id(cur.u64()?)?;
            MediaCommand::CreatePlayer {
                player_id,
                seekable: cur.bool()?,
                enable_audio: cur.bool()?,
            }
        }
        TAG_CMD_SET_INPUT_SIZE => MediaCommand::SetInputSize {
            player_id: require_nonzero_player_id(cur.u64()?)?,
            size_bytes: cur.u64()?,
        },
        TAG_CMD_PUSH_DATA => {
            let player_id = require_nonzero_player_id(cur.u64()?)?;
            let len = cur.u32()? as usize;
            if len > MAX_CHUNK_BYTES {
                return Err(MediaError::LimitExceeded {
                    resource: "push_data_chunk",
                    actual: len,
                    limit: MAX_CHUNK_BYTES,
                });
            }
            let data = cur.take(len)?.to_vec();
            MediaCommand::PushData { player_id, data }
        }
        TAG_CMD_END_OF_STREAM => MediaCommand::EndOfStream {
            player_id: require_nonzero_player_id(cur.u64()?)?,
        },
        TAG_CMD_PLAY => MediaCommand::Play {
            player_id: require_nonzero_player_id(cur.u64()?)?,
        },
        TAG_CMD_PAUSE => MediaCommand::Pause {
            player_id: require_nonzero_player_id(cur.u64()?)?,
        },
        TAG_CMD_SEEK => {
            let player_id = require_nonzero_player_id(cur.u64()?)?;
            let position_secs = cur.f64()?;
            if position_secs < 0.0 {
                return Err(MediaError::InvalidMessage(String::from(
                    "negative seek position",
                )));
            }
            MediaCommand::Seek {
                player_id,
                position_secs,
            }
        }
        TAG_CMD_STOP => MediaCommand::Stop {
            player_id: require_nonzero_player_id(cur.u64()?)?,
        },
        TAG_CMD_SET_VOLUME => {
            let player_id = require_nonzero_player_id(cur.u64()?)?;
            let volume = cur.f64()?.clamp(0.0, 1.0);
            MediaCommand::SetVolume { player_id, volume }
        }
        TAG_CMD_SET_MUTE => MediaCommand::SetMute {
            player_id: require_nonzero_player_id(cur.u64()?)?,
            muted: cur.bool()?,
        },
        TAG_CMD_DESTROY_PLAYER => MediaCommand::DestroyPlayer {
            player_id: require_nonzero_player_id(cur.u64()?)?,
        },
        TAG_CMD_SELF_SECURITY_CHECK => MediaCommand::SelfSecurityCheck {
            browser_pid: cur.u32()?,
        },
        TAG_CMD_EXPORT_SHARED_TEST_FRAME => MediaCommand::ExportSharedTestFrame {
            width: cur.u32()?,
            height: cur.u32()?,
            format: SharedPixelFormat::from_u8(cur.u8()?)?,
            color_space: VideoColorSpace::from_u8(cur.u8()?)?,
            nominal_range: VideoNominalRange::from_u8(cur.u8()?)?,
            generation: cur.u64()?,
            luma: cur.u8()?,
            u_val: cur.u8()?,
            v_val: cur.u8()?,
        },
        TAG_CMD_CONFIGURE_GPU_TARGET => MediaCommand::ConfigureGpuTarget {
            adapter_luid: i64::from_le_bytes(cur.take_array()?),
            enabled: cur.bool()?,
        },
        TAG_CMD_SHUTDOWN => MediaCommand::Shutdown,
        other => {
            return Err(MediaError::InvalidMessage(format!(
                "unknown command tag 0x{other:02x}"
            )));
        }
    };
    cur.finish()?;
    Ok(cmd)
}

/// Serializes and writes a [`MediaEvent`].
pub fn write_event<W: Write>(writer: &mut W, ev: &MediaEvent) -> Result<(), MediaError> {
    let payload = encode_event(ev)?;
    let cap = match ev {
        MediaEvent::VideoFrame { .. } => MAX_FRAME_MSG_BYTES + 64,
        _ => MAX_CONTROL_MSG_BYTES,
    };
    write_frame(writer, &payload, cap)
}

/// Ghi trực tiếp sự kiện `VideoFrame` từ slice `&[u8]` (tránh move/drop `Vec<u8>` để tái sử
/// dụng ngay trong `FrameBufferPool` ở Media Utility Process).
pub fn write_video_frame_borrowed<W: Write>(
    writer: &mut W,
    player_id: u64,
    width: u32,
    height: u32,
    pts_ms: u64,
    bgra: &[u8],
) -> Result<(), MediaError> {
    if bgra.len() > MAX_FRAME_MSG_BYTES {
        return Err(MediaError::LimitExceeded {
            resource: "video_frame_bytes",
            actual: bgra.len(),
            limit: MAX_FRAME_MSG_BYTES,
        });
    }
    let payload_len = 1 + 8 + 4 + 4 + 8 + bgra.len();
    let total_len = payload_len as u32;
    let map_io = |e: std::io::Error| MediaError::Ipc(format!("pipe write frame failed: {e}"));
    writer.write_all(&total_len.to_le_bytes()).map_err(map_io)?;
    let mut header = [0_u8; 25];
    header[0] = TAG_EVT_VIDEO_FRAME;
    header[1..9].copy_from_slice(&player_id.to_le_bytes());
    header[9..13].copy_from_slice(&width.to_le_bytes());
    header[13..17].copy_from_slice(&height.to_le_bytes());
    header[17..25].copy_from_slice(&pts_ms.to_le_bytes());
    writer.write_all(&header).map_err(map_io)?;
    writer.write_all(bgra).map_err(map_io)?;
    writer.flush().map_err(map_io)?;
    Ok(())
}

/// Reads and strictly validates a [`MediaEvent`].
pub fn read_event<R: Read>(reader: &mut R, limits: &MediaLimits) -> Result<MediaEvent, MediaError> {
    let buf = read_frame(reader, limits.max_frame_bytes + 64)?;
    decode_event(&buf, limits)
}

/// Encodes a [`MediaEvent`] into validated bytes.
#[allow(clippy::too_many_lines)]
pub fn encode_event(ev: &MediaEvent) -> Result<Vec<u8>, MediaError> {
    let mut out = Vec::with_capacity(64);
    match ev {
        MediaEvent::AuthAck { ok, reason } => {
            out.push(TAG_AUTH_ACK);
            out.push(u8::from(*ok));
            push_str(&mut out, reason, 512)?;
        }
        MediaEvent::Capabilities(caps) => {
            out.push(TAG_EVT_CAPABILITIES);
            out.push(u8::from(caps.sandboxed_probe));
            out.extend_from_slice(&(caps.codecs.len() as u32).to_le_bytes());
            for c in &caps.codecs {
                push_str(&mut out, &c.name, 64)?;
                out.push(c.support as u8);
                out.push(u8::from(c.hardware_accelerated));
                push_str(&mut out, &c.detail, 256)?;
            }
        }
        MediaEvent::PlayerCreated { player_id } => {
            out.push(TAG_EVT_PLAYER_CREATED);
            out.extend_from_slice(&player_id.to_le_bytes());
        }
        MediaEvent::Metadata {
            player_id,
            metadata,
        } => {
            out.push(TAG_EVT_METADATA);
            out.extend_from_slice(&player_id.to_le_bytes());
            match metadata.duration_ms {
                Some(d) => {
                    out.push(1);
                    out.extend_from_slice(&d.to_le_bytes());
                }
                None => out.push(0),
            }
            out.extend_from_slice(&metadata.width.to_le_bytes());
            out.extend_from_slice(&metadata.height.to_le_bytes());
            out.push(u8::from(metadata.is_seekable));
            out.push(u8::from(metadata.has_video));
            out.push(u8::from(metadata.has_audio));
            out.extend_from_slice(&metadata.audio_sample_rate.to_le_bytes());
            out.extend_from_slice(&metadata.audio_channels.to_le_bytes());
            push_str(&mut out, &metadata.format, 64)?;
        }
        MediaEvent::VideoFrame {
            player_id,
            width,
            height,
            pts_ms,
            bgra,
        } => {
            let expected = (*width as usize)
                .checked_mul(*height as usize)
                .and_then(|p| p.checked_mul(4))
                .ok_or_else(|| MediaError::InvalidMessage(String::from("frame size overflow")))?;
            if bgra.len() != expected || expected > MAX_FRAME_MSG_BYTES {
                return Err(MediaError::LimitExceeded {
                    resource: "video_frame_bytes",
                    actual: bgra.len(),
                    limit: MAX_FRAME_MSG_BYTES,
                });
            }
            out.reserve(25 + bgra.len());
            out.push(TAG_EVT_VIDEO_FRAME);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.extend_from_slice(&width.to_le_bytes());
            out.extend_from_slice(&height.to_le_bytes());
            out.extend_from_slice(&pts_ms.to_le_bytes());
            out.extend_from_slice(bgra);
        }
        MediaEvent::Position {
            player_id,
            position_secs,
        } => {
            out.push(TAG_EVT_POSITION);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.extend_from_slice(&position_secs.to_le_bytes());
        }
        MediaEvent::StateChanged { player_id, state } => {
            out.push(TAG_EVT_STATE_CHANGED);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.push(*state as u8);
        }
        MediaEvent::SeekDone {
            player_id,
            position_secs,
        } => {
            out.push(TAG_EVT_SEEK_DONE);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.extend_from_slice(&position_secs.to_le_bytes());
        }
        MediaEvent::EndOfStream { player_id } => {
            out.push(TAG_EVT_END_OF_STREAM);
            out.extend_from_slice(&player_id.to_le_bytes());
        }
        MediaEvent::NeedData { player_id } => {
            out.push(TAG_EVT_NEED_DATA);
            out.extend_from_slice(&player_id.to_le_bytes());
        }
        MediaEvent::EnoughData { player_id } => {
            out.push(TAG_EVT_ENOUGH_DATA);
            out.extend_from_slice(&player_id.to_le_bytes());
        }
        MediaEvent::Error { player_id, message } => {
            out.push(TAG_EVT_ERROR);
            out.extend_from_slice(&player_id.to_le_bytes());
            push_str(&mut out, message, 1024)?;
        }
        MediaEvent::Metrics(m) => {
            out.push(TAG_EVT_METRICS);
            out.extend_from_slice(&m.player_id.to_le_bytes());
            out.extend_from_slice(&m.init_ms.to_le_bytes());
            out.extend_from_slice(&m.first_frame_ms.to_le_bytes());
            out.extend_from_slice(&m.audio_start_ms.to_le_bytes());
            out.extend_from_slice(&m.decoded_frames.to_le_bytes());
            out.extend_from_slice(&m.dropped_frames.to_le_bytes());
            out.extend_from_slice(&m.audio_underruns.to_le_bytes());
            out.extend_from_slice(&m.avg_abs_drift_ms.to_le_bytes());
            out.extend_from_slice(&m.median_abs_drift_ms.to_le_bytes());
            out.extend_from_slice(&m.p95_abs_drift_ms.to_le_bytes());
            out.extend_from_slice(&m.max_abs_drift_ms.to_le_bytes());
            out.extend_from_slice(&m.drift_slope_ms_per_s.to_le_bytes());
            out.push(u8::from(m.hardware_decode));
            out.extend_from_slice(&m.gpu_dedicated_bytes.to_le_bytes());
            out.extend_from_slice(&m.gpu_shared_bytes.to_le_bytes());
        }
        MediaEvent::PlayerDestroyed { player_id } => {
            out.push(TAG_EVT_PLAYER_DESTROYED);
            out.extend_from_slice(&player_id.to_le_bytes());
        }
        MediaEvent::SelfSecurityReport(r) => {
            out.push(TAG_EVT_SELF_SECURITY_REPORT);
            out.push(u8::from(r.win_temp_write_blocked));
            out.push(u8::from(r.user_profile_write_blocked));
            out.push(u8::from(r.user_profile_read_blocked));
            out.push(u8::from(r.parent_open_all_access_blocked));
            out.push(u8::from(r.child_spawn_blocked));
            out.extend_from_slice(&r.self_integrity_rid.to_le_bytes());
            out.push(u8::from(r.self_is_restricted));
            out.push(u8::from(r.self_in_job));
            push_str(&mut out, &r.detail, 1024)?;
        }
        MediaEvent::SharedFrameExported {
            raw_handle_in_utility,
            metadata,
        } => {
            out.push(TAG_EVT_SHARED_FRAME_EXPORTED);
            out.extend_from_slice(&raw_handle_in_utility.to_le_bytes());
            out.extend_from_slice(&metadata.width.to_le_bytes());
            out.extend_from_slice(&metadata.height.to_le_bytes());
            out.extend_from_slice(&metadata.pts_ms.to_le_bytes());
            out.extend_from_slice(&metadata.generation.to_le_bytes());
            out.push(metadata.format as u8);
            out.push(metadata.color_space as u8);
            out.push(metadata.nominal_range as u8);
            out.extend_from_slice(&metadata.adapter_luid.to_le_bytes());
            out.extend_from_slice(&metadata.y_stride.to_le_bytes());
            out.extend_from_slice(&metadata.uv_stride.to_le_bytes());
        }
        MediaEvent::GpuSurfacePoolReady {
            player_id,
            metadata,
            handles_in_utility,
        } => {
            if handles_in_utility.len() > 4 {
                return Err(MediaError::LimitExceeded {
                    resource: "gpu_surface_pool_handles",
                    actual: handles_in_utility.len(),
                    limit: 4,
                });
            }
            out.push(TAG_EVT_GPU_SURFACE_POOL_READY);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.extend_from_slice(&metadata.width.to_le_bytes());
            out.extend_from_slice(&metadata.height.to_le_bytes());
            out.extend_from_slice(&metadata.pts_ms.to_le_bytes());
            out.extend_from_slice(&metadata.generation.to_le_bytes());
            out.push(metadata.format as u8);
            out.push(metadata.color_space as u8);
            out.push(metadata.nominal_range as u8);
            out.extend_from_slice(&metadata.adapter_luid.to_le_bytes());
            out.extend_from_slice(&metadata.y_stride.to_le_bytes());
            out.extend_from_slice(&metadata.uv_stride.to_le_bytes());
            out.push(handles_in_utility.len() as u8);
            for h in handles_in_utility {
                out.extend_from_slice(&h.to_le_bytes());
            }
        }
        MediaEvent::GpuFrameReady {
            player_id,
            gpu_token,
            slot_index,
            generation,
            width,
            height,
            pts_ms,
        } => {
            out.push(TAG_EVT_GPU_FRAME_READY);
            out.extend_from_slice(&player_id.to_le_bytes());
            out.extend_from_slice(&gpu_token.to_le_bytes());
            out.push(*slot_index);
            out.extend_from_slice(&generation.to_le_bytes());
            out.extend_from_slice(&width.to_le_bytes());
            out.extend_from_slice(&height.to_le_bytes());
            out.extend_from_slice(&pts_ms.to_le_bytes());
        }
        MediaEvent::ShutdownAck => out.push(TAG_EVT_SHUTDOWN_ACK),
    }
    Ok(out)
}

/// Decodes and strictly validates a [`MediaEvent`] payload.
#[allow(clippy::too_many_lines)]
pub fn decode_event(payload: &[u8], limits: &MediaLimits) -> Result<MediaEvent, MediaError> {
    let mut cur = Cursor::new(payload);
    let tag = cur.u8()?;
    let ev = match tag {
        TAG_AUTH_ACK => MediaEvent::AuthAck {
            ok: cur.bool()?,
            reason: cur.string(512)?,
        },
        TAG_EVT_CAPABILITIES => {
            let sandboxed_probe = cur.bool()?;
            let count = cur.u32()? as usize;
            if count > 64 {
                return Err(MediaError::LimitExceeded {
                    resource: "capabilities_count",
                    actual: count,
                    limit: 64,
                });
            }
            let mut codecs = Vec::with_capacity(count);
            for _ in 0..count {
                let name = cur.string(64)?;
                let support = CodecSupportLevel::from_u8(cur.u8()?)?;
                let hardware_accelerated = cur.bool()?;
                let detail = cur.string(256)?;
                codecs.push(CodecCapability {
                    name,
                    support,
                    hardware_accelerated,
                    detail,
                });
            }
            MediaEvent::Capabilities(MediaCapabilities {
                sandboxed_probe,
                codecs,
            })
        }
        TAG_EVT_PLAYER_CREATED => MediaEvent::PlayerCreated {
            player_id: cur.u64()?,
        },
        TAG_EVT_METADATA => {
            let player_id = cur.u64()?;
            let has_dur = cur.bool()?;
            let duration_ms = if has_dur { Some(cur.u64()?) } else { None };
            MediaEvent::Metadata {
                player_id,
                metadata: MediaMetadata {
                    duration_ms,
                    width: cur.u32()?,
                    height: cur.u32()?,
                    is_seekable: cur.bool()?,
                    has_video: cur.bool()?,
                    has_audio: cur.bool()?,
                    audio_sample_rate: cur.u32()?,
                    audio_channels: cur.u32()?,
                    format: cur.string(64)?,
                },
            }
        }
        TAG_EVT_VIDEO_FRAME => {
            let player_id = cur.u64()?;
            let width = cur.u32()?;
            let height = cur.u32()?;
            let pts_ms = cur.u64()?;
            let expected = limits.validate_video_dimensions(width, height).ok_or(
                MediaError::LimitExceeded {
                    resource: "video_frame_dimensions",
                    actual: (width as usize).saturating_mul(height as usize),
                    limit: limits.max_frame_bytes,
                },
            )?;
            let bgra = cur.take(expected)?.to_vec();
            MediaEvent::VideoFrame {
                player_id,
                width,
                height,
                pts_ms,
                bgra,
            }
        }
        TAG_EVT_POSITION => MediaEvent::Position {
            player_id: cur.u64()?,
            position_secs: cur.f64()?,
        },
        TAG_EVT_STATE_CHANGED => MediaEvent::StateChanged {
            player_id: cur.u64()?,
            state: MediaPlaybackState::from_u8(cur.u8()?)?,
        },
        TAG_EVT_SEEK_DONE => MediaEvent::SeekDone {
            player_id: cur.u64()?,
            position_secs: cur.f64()?,
        },
        TAG_EVT_END_OF_STREAM => MediaEvent::EndOfStream {
            player_id: cur.u64()?,
        },
        TAG_EVT_NEED_DATA => MediaEvent::NeedData {
            player_id: cur.u64()?,
        },
        TAG_EVT_ENOUGH_DATA => MediaEvent::EnoughData {
            player_id: cur.u64()?,
        },
        TAG_EVT_ERROR => MediaEvent::Error {
            player_id: cur.u64()?,
            message: cur.string(1024)?,
        },
        TAG_EVT_METRICS => MediaEvent::Metrics(MediaPlayerMetrics {
            player_id: cur.u64()?,
            init_ms: cur.f64()?,
            first_frame_ms: cur.f64()?,
            audio_start_ms: cur.f64()?,
            decoded_frames: cur.u64()?,
            dropped_frames: cur.u64()?,
            audio_underruns: cur.u64()?,
            avg_abs_drift_ms: cur.f64()?,
            median_abs_drift_ms: cur.f64()?,
            p95_abs_drift_ms: cur.f64()?,
            max_abs_drift_ms: cur.f64()?,
            drift_slope_ms_per_s: cur.f64()?,
            hardware_decode: cur.bool()?,
            gpu_dedicated_bytes: cur.u64()?,
            gpu_shared_bytes: cur.u64()?,
        }),
        TAG_EVT_PLAYER_DESTROYED => MediaEvent::PlayerDestroyed {
            player_id: cur.u64()?,
        },
        TAG_EVT_SELF_SECURITY_REPORT => MediaEvent::SelfSecurityReport(SelfSecurityReport {
            win_temp_write_blocked: cur.bool()?,
            user_profile_write_blocked: cur.bool()?,
            user_profile_read_blocked: cur.bool()?,
            parent_open_all_access_blocked: cur.bool()?,
            child_spawn_blocked: cur.bool()?,
            self_integrity_rid: cur.u32()?,
            self_is_restricted: cur.bool()?,
            self_in_job: cur.bool()?,
            detail: cur.string(1024)?,
        }),
        TAG_EVT_SHARED_FRAME_EXPORTED => MediaEvent::SharedFrameExported {
            raw_handle_in_utility: cur.u64()?,
            metadata: SharedFrameMetadata {
                width: cur.u32()?,
                height: cur.u32()?,
                pts_ms: cur.u64()?,
                generation: cur.u64()?,
                format: SharedPixelFormat::from_u8(cur.u8()?)?,
                color_space: VideoColorSpace::from_u8(cur.u8()?)?,
                nominal_range: VideoNominalRange::from_u8(cur.u8()?)?,
                adapter_luid: i64::from_le_bytes(cur.take_array()?),
                y_stride: cur.u32()?,
                uv_stride: cur.u32()?,
            },
        },
        TAG_EVT_GPU_SURFACE_POOL_READY => {
            let player_id = cur.u64()?;
            let metadata = SharedFrameMetadata {
                width: cur.u32()?,
                height: cur.u32()?,
                pts_ms: cur.u64()?,
                generation: cur.u64()?,
                format: SharedPixelFormat::from_u8(cur.u8()?)?,
                color_space: VideoColorSpace::from_u8(cur.u8()?)?,
                nominal_range: VideoNominalRange::from_u8(cur.u8()?)?,
                adapter_luid: i64::from_le_bytes(cur.take_array()?),
                y_stride: cur.u32()?,
                uv_stride: cur.u32()?,
            };
            let count = cur.u8()? as usize;
            if count > 4 {
                return Err(MediaError::LimitExceeded {
                    resource: "gpu_surface_pool_handles",
                    actual: count,
                    limit: 4,
                });
            }
            let mut handles_in_utility = Vec::with_capacity(count);
            for _ in 0..count {
                handles_in_utility.push(cur.u64()?);
            }
            MediaEvent::GpuSurfacePoolReady {
                player_id,
                metadata,
                handles_in_utility,
            }
        }
        TAG_EVT_GPU_FRAME_READY => MediaEvent::GpuFrameReady {
            player_id: cur.u64()?,
            gpu_token: cur.u32()?,
            slot_index: cur.u8()?,
            generation: cur.u64()?,
            width: cur.u32()?,
            height: cur.u32()?,
            pts_ms: cur.u64()?,
        },
        TAG_EVT_SHUTDOWN_ACK => MediaEvent::ShutdownAck,
        other => {
            return Err(MediaError::InvalidMessage(format!(
                "unknown event tag 0x{other:02x}"
            )));
        }
    };
    cur.finish()?;
    Ok(ev)
}

fn require_nonzero_player_id(id: u64) -> Result<u64, MediaError> {
    if id == 0 {
        return Err(MediaError::InvalidMessage(String::from(
            "player_id must be non-zero",
        )));
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_and_event_roundtrip() {
        let token = [0xA5_u8; AUTH_TOKEN_LEN];
        let cmd = MediaCommand::AuthHello {
            version: PROTOCOL_VERSION,
            token,
        };
        let bytes = encode_command(&cmd).unwrap();
        assert_eq!(decode_command(&bytes).unwrap(), cmd);

        let seek = MediaCommand::Seek {
            player_id: 7,
            position_secs: 12.5,
        };
        assert_eq!(
            decode_command(&encode_command(&seek).unwrap()).unwrap(),
            seek
        );

        let ev = MediaEvent::VideoFrame {
            player_id: 7,
            width: 2,
            height: 2,
            pts_ms: 33,
            bgra: vec![0xFF; 16],
        };
        let ev_bytes = encode_event(&ev).unwrap();
        assert_eq!(
            decode_event(&ev_bytes, &MediaLimits::default()).unwrap(),
            ev
        );
    }

    #[test]
    fn rejects_invalid_tag_oversized_chunk_and_bad_token_hex() {
        assert!(decode_command(&[0xFE]).is_err());
        assert!(decode_command(&[]).is_err());
        assert!(decode_event(&[0xFF], &MediaLimits::default()).is_err());
        assert!(encode_command(&MediaCommand::PushData {
            player_id: 1,
            data: vec![0; MAX_CHUNK_BYTES + 1],
        })
        .is_err());
        assert!(decode_token_hex("short").is_err());
        assert!(decode_token_hex(&"z".repeat(64)).is_err());
        let tok = [0x3c; AUTH_TOKEN_LEN];
        let hex = encode_token_hex(&tok);
        assert!(constant_time_eq_token(
            &tok,
            &decode_token_hex(&hex).unwrap()
        ));
        let mut wrong = tok;
        wrong[15] ^= 1;
        assert!(!constant_time_eq_token(&tok, &wrong));
    }

    #[test]
    fn rejects_oversized_frame_header_before_alloc() {
        let big_len = (MAX_FRAME_MSG_BYTES + 1024) as u32;
        let bytes = big_len.to_le_bytes();
        let mut cursor = std::io::Cursor::new(bytes);
        assert!(matches!(
            read_frame(&mut cursor, MAX_FRAME_MSG_BYTES),
            Err(MediaError::LimitExceeded { .. })
        ));
    }
}
