//! `#![forbid(unsafe_code)]` Servo `0.9.0` `servo_media::Backend` backed by Helix's
//! isolated out-of-process Windows Media Foundation utility process (`helix-media`).
//!
//! Zero upstream Servo patches are required: `install_helix_media_backend()` populates
//! `ServoMedia`'s `OnceLock` before `ServoBuilder::build()` and before
//! `servo::run_content_process()`.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use helix_media::{
    CodecSupportLevel, MediaBridgeClient, MediaBroker, MediaCapabilities, MediaCommand, MediaEvent,
    MediaPlaybackState,
};
use malloc_size_of::MallocSizeOf;
use servo_base::generic_channel::GenericCallback;
use servo_media::audio::context::{AudioContext, AudioContextOptions};
use servo_media::audio::sink::AudioSinkError;
use servo_media::player::audio::AudioRenderer;
use servo_media::player::context::PlayerGLContext;
use servo_media::player::metadata::Metadata;
use servo_media::player::video::{Buffer, VideoFrame, VideoFrameData, VideoFrameRenderer};
use servo_media::player::{PlaybackState, Player, PlayerError, PlayerEvent, StreamType};
use servo_media::streams::capture::MediaTrackConstraintSet;
use servo_media::streams::device_monitor::MediaDeviceMonitor;
use servo_media::streams::registry::MediaStreamId;
use servo_media::streams::{MediaOutput, MediaSocket, MediaStreamType};
use servo_media::traits::{ClientContextId, MediaInstance, MediaInstanceError};
use servo_media::webrtc::{WebRtcController, WebRtcSignaller};
use servo_media::{Backend, ServoMedia, SupportsMediaType};
use servo_media_dummy::DummyBackend;

/// Environment variable passing the authenticated `AppContainer` media bridge pipe path.
pub const ENV_MEDIA_PIPE: &str = "HELIX_MEDIA_PIPE";
/// Environment variable passing the 64-hex-char CSPRNG auth token for the media bridge.
pub const ENV_MEDIA_TOKEN: &str = "HELIX_MEDIA_TOKEN";
/// Environment variable pinning the Browser Broker PID for `GetNamedPipeServerProcessId`.
pub const ENV_MEDIA_BROKER_PID: &str = "HELIX_MEDIA_BROKER_PID";
/// Environment variable enabling zero-copy GPU `VideoFrameData::Texture` mode in children.
pub const ENV_GPU_MEDIA: &str = "HELIX_GPU_MEDIA";

static NEXT_LOCAL_PLAYER_ID: AtomicUsize = AtomicUsize::new(1);
static GLOBAL_BROKER: OnceLock<Mutex<Option<MediaBroker>>> = OnceLock::new();
static GPU_MEDIA_ENABLED: AtomicBool = AtomicBool::new(false);

/// Enables or disables GPU `VideoFrameData::Texture` emission in this process.
pub fn set_gpu_media_enabled(enabled: bool) {
    GPU_MEDIA_ENABLED.store(enabled, Ordering::Release);
}

/// Returns true when GPU zero-copy media mode is enabled (via API or `HELIX_GPU_MEDIA=1`).
pub fn is_gpu_media_enabled() -> bool {
    GPU_MEDIA_ENABLED.load(Ordering::Acquire)
        || std::env::var(ENV_GPU_MEDIA).is_ok_and(|v| v == "1")
}

/// Registers the Browser-process [`MediaBroker`] used by in-process mode and cleanup.
pub fn set_global_broker(broker: MediaBroker) {
    let slot = GLOBAL_BROKER.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = slot.lock() {
        *g = Some(broker);
    }
}

/// Returns the Browser-process [`MediaBroker`] if registered.
pub fn get_global_broker() -> Option<MediaBroker> {
    GLOBAL_BROKER
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
}

/// Shuts down the Browser-process [`MediaBroker`] cleanly (`0` orphan utility processes).
pub fn shutdown_global_broker() {
    if let Some(broker) = get_global_broker() {
        broker.shutdown();
    }
}

/// Mutes or unmutes all active and future WASAPI HTML5 media players owned by `pid`.
///
/// # Errors
/// Returns an error string if the Browser-process [`MediaBroker`] is unavailable or fails.
pub fn set_session_mute_by_pid(pid: u32, muted: bool) -> Result<usize, String> {
    let broker =
        get_global_broker().ok_or_else(|| String::from("media broker unavailable"))?;
    broker
        .set_session_mute_by_pid(pid, muted)
        .map_err(|e| e.to_string())
}

/// Mutes or unmutes all active and future WASAPI HTML5 media players across all sessions.
///
/// # Errors
/// Returns an error string if the Browser-process [`MediaBroker`] is unavailable or fails.
pub fn set_all_mute(muted: bool) -> Result<usize, String> {
    let broker =
        get_global_broker().ok_or_else(|| String::from("media broker unavailable"))?;
    broker.set_all_mute(muted).map_err(|e| e.to_string())
}

/// Clears remembered per-PID mute state once a content process is no longer referenced by any tab.
pub fn clear_pid_mute(pid: u32) {
    if let Some(broker) = get_global_broker() {
        broker.clear_pid_mute(pid);
    }
}

/// Installs [`HelixServoMediaBackend`] into `ServoMedia`'s global `OnceLock` and waits
/// synchronously so Servo never races to initialize `DummyBackend`.
pub fn install_helix_media_backend() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        ServoMedia::init_with_backend(|| Box::new(HelixServoMediaBackend::new()));
        // Force synchronous completion so Servo's later `init::<DummyBackend>()` is a no-op.
        let _ = ServoMedia::get();
    });
}

enum Transport {
    /// `AppContainer` content process talking to Browser Broker over `\\.\pipe\LOCAL\helix-media-ac-*`.
    Bridge(MediaBridgeClient),
    /// In-process / Browser Process talking directly to the shared `MediaBroker`.
    Direct(MediaBroker),
}

impl Clone for Transport {
    fn clone(&self) -> Self {
        match self {
            Self::Bridge(b) => Self::Bridge(b.clone()),
            Self::Direct(d) => Self::Direct(d.clone()),
        }
    }
}

impl Transport {
    fn connect_lazy() -> Result<Self, String> {
        if let (Ok(pipe), Ok(tok)) = (
            std::env::var(ENV_MEDIA_PIPE),
            std::env::var(ENV_MEDIA_TOKEN),
        ) {
            if !pipe.is_empty() && !tok.is_empty() {
                let expected_pid = std::env::var(ENV_MEDIA_BROKER_PID)
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .filter(|&p| p != 0);
                return MediaBridgeClient::connect_verified(&pipe, &tok, expected_pid)
                    .map(Self::Bridge)
                    .map_err(|e| e.to_string());
            }
        }
        if let Some(broker) = get_global_broker() {
            return Ok(Self::Direct(broker));
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let broker = MediaBroker::new(exe);
        set_global_broker(broker.clone());
        Ok(Self::Direct(broker))
    }

    fn query_capabilities(&self) -> Result<MediaCapabilities, String> {
        match self {
            Self::Bridge(b) => b.query_capabilities().map_err(|e| e.to_string()),
            Self::Direct(d) => d.query_capabilities().map_err(|e| e.to_string()),
        }
    }
}

struct RawBgraBuffer(Arc<Vec<u8>>);

impl MallocSizeOf for RawBgraBuffer {
    fn size_of(&self, _ops: &mut malloc_size_of::MallocSizeOfOps) -> usize {
        self.0.len()
    }
}

impl Buffer for RawBgraBuffer {
    fn to_vec(&self) -> Option<VideoFrameData> {
        Some(VideoFrameData::Raw(Arc::clone(&self.0)))
    }
}

/// Zero-copy token buffer carrying a Browser-assigned 32-bit `gpu_token` (0 pixel bytes!).
struct GpuTextureToken(u32);

impl MallocSizeOf for GpuTextureToken {
    fn size_of(&self, _ops: &mut malloc_size_of::MallocSizeOfOps) -> usize {
        std::mem::size_of::<Self>()
    }
}

impl Buffer for GpuTextureToken {
    fn to_vec(&self) -> Option<VideoFrameData> {
        Some(VideoFrameData::Texture(self.0))
    }
}

/// Custom `servo_media::Backend` powered by isolated out-of-process Windows Media Foundation.
///
/// WebRTC, `MediaStream`, and `WebAudio` remain honestly delegated to `DummyBackend`
/// in Phase 14.0.
pub struct HelixServoMediaBackend {
    fallback: DummyBackend,
    transport: OnceLock<Result<Transport, String>>,
    caps: OnceLock<MediaCapabilities>,
}

impl HelixServoMediaBackend {
    /// Creates a lazy backend (spawns zero child processes during initialization).
    pub fn new() -> Self {
        Self {
            fallback: DummyBackend,
            transport: OnceLock::new(),
            caps: OnceLock::new(),
        }
    }

    fn ensure_transport(&self) -> Result<Transport, String> {
        self.transport.get_or_init(Transport::connect_lazy).clone()
    }

    fn capabilities(&self) -> &MediaCapabilities {
        self.caps.get_or_init(|| {
            match self.ensure_transport().and_then(|t| t.query_capabilities()) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("HELIX_MEDIA_CAP_ERROR: {e}");
                    MediaCapabilities::default()
                }
            }
        })
    }
}

impl Default for HelixServoMediaBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Backend for HelixServoMediaBackend {
    fn create_player(
        &self,
        _id: &ClientContextId,
        stream_type: StreamType,
        sender: GenericCallback<PlayerEvent>,
        video_renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
        _audio_renderer: Option<Arc<Mutex<dyn AudioRenderer>>>,
        _gl_context: Box<dyn PlayerGLContext>,
    ) -> Arc<Mutex<dyn Player>> {
        let local_id = NEXT_LOCAL_PLAYER_ID.fetch_add(1, Ordering::Relaxed);
        let seekable = matches!(stream_type, StreamType::Seekable);
        let transport = self.ensure_transport().ok();
        Arc::new(Mutex::new(HelixServoPlayer::new(
            local_id,
            seekable,
            transport,
            sender,
            video_renderer,
        )))
    }

    fn create_audiostream(&self) -> MediaStreamId {
        self.fallback.create_audiostream()
    }

    fn create_videostream(&self) -> MediaStreamId {
        self.fallback.create_videostream()
    }

    fn create_stream_output(&self) -> Box<dyn MediaOutput> {
        self.fallback.create_stream_output()
    }

    fn create_stream_and_socket(
        &self,
        ty: MediaStreamType,
    ) -> (Box<dyn MediaSocket>, MediaStreamId) {
        self.fallback.create_stream_and_socket(ty)
    }

    fn create_audioinput_stream(&self, set: MediaTrackConstraintSet) -> Option<MediaStreamId> {
        self.fallback.create_audioinput_stream(set)
    }

    fn create_videoinput_stream(&self, set: MediaTrackConstraintSet) -> Option<MediaStreamId> {
        self.fallback.create_videoinput_stream(set)
    }

    fn create_audio_context(
        &self,
        id: &ClientContextId,
        options: AudioContextOptions,
    ) -> Result<Arc<Mutex<AudioContext>>, AudioSinkError> {
        self.fallback.create_audio_context(id, options)
    }

    fn create_webrtc(&self, signaller: Box<dyn WebRtcSignaller>) -> WebRtcController {
        self.fallback.create_webrtc(signaller)
    }

    fn can_play_type(&self, media_type: &str) -> SupportsMediaType {
        match self.capabilities().can_play_type(media_type) {
            CodecSupportLevel::Probably => SupportsMediaType::Probably,
            CodecSupportLevel::Maybe => SupportsMediaType::Maybe,
            CodecSupportLevel::Unsupported => SupportsMediaType::No,
        }
    }

    fn get_device_monitor(&self) -> Box<dyn MediaDeviceMonitor> {
        self.fallback.get_device_monitor()
    }
}

enum PlayerSession {
    Bridge { id: u64, bridge: MediaBridgeClient },
    Direct { id: u64, broker: MediaBroker },
}

impl PlayerSession {
    fn id(&self) -> u64 {
        match self {
            Self::Bridge { id, .. } | Self::Direct { id, .. } => *id,
        }
    }

    fn send(&self, cmd: MediaCommand) -> Result<(), PlayerError> {
        let res = match self {
            Self::Bridge { bridge, .. } => bridge.send_raw(cmd),
            Self::Direct { broker, .. } => broker.send_raw(cmd),
        };
        res.map_err(|e| PlayerError::Backend(e.to_string()))
    }

    fn destroy(&self) {
        match self {
            Self::Bridge { id, bridge } => bridge.destroy_player(*id),
            Self::Direct { id, broker } => {
                let _ = broker.send_raw(MediaCommand::DestroyPlayer { player_id: *id });
            }
        }
    }
}

struct HelixServoPlayer {
    local_id: usize,
    seekable: bool,
    transport: Option<Transport>,
    session: Mutex<Option<PlayerSession>>,
    sender: GenericCallback<PlayerEvent>,
    video_renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
    paused: AtomicBool,
    muted: AtomicBool,
    volume_bits: AtomicU64,
    rate_bits: AtomicU64,
    duration_ms: Arc<AtomicU64>,
    alive: Arc<AtomicBool>,
}

impl MallocSizeOf for HelixServoPlayer {
    fn size_of(&self, _ops: &mut malloc_size_of::MallocSizeOfOps) -> usize {
        std::mem::size_of::<Self>()
    }
}

impl HelixServoPlayer {
    fn new(
        local_id: usize,
        seekable: bool,
        transport: Option<Transport>,
        sender: GenericCallback<PlayerEvent>,
        video_renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
    ) -> Self {
        Self {
            local_id,
            seekable,
            transport,
            session: Mutex::new(None),
            sender,
            video_renderer,
            paused: AtomicBool::new(true),
            muted: AtomicBool::new(false),
            volume_bits: AtomicU64::new(1.0_f64.to_bits()),
            rate_bits: AtomicU64::new(1.0_f64.to_bits()),
            duration_ms: Arc::new(AtomicU64::new(0)),
            alive: Arc::new(AtomicBool::new(true)),
        }
    }

    fn ensure_session(&self) -> Result<(u64, PlayerSession), PlayerError> {
        let mut guard = self
            .session
            .lock()
            .map_err(|_| PlayerError::Backend(String::from("session mutex poisoned")))?;
        if let Some(ref existing) = *guard {
            let cloned = match existing {
                PlayerSession::Bridge { id, bridge } => PlayerSession::Bridge {
                    id: *id,
                    bridge: bridge.clone(),
                },
                PlayerSession::Direct { id, broker } => PlayerSession::Direct {
                    id: *id,
                    broker: broker.clone(),
                },
            };
            return Ok((cloned.id(), cloned));
        }
        let Some(ref transport) = self.transport else {
            return Err(PlayerError::Backend(String::from(
                "media transport unavailable",
            )));
        };

        let (session, rx_direct, rx_bridge) = match transport {
            Transport::Bridge(bridge) => {
                let (id, rx) = bridge
                    .create_player(self.seekable, true)
                    .map_err(|e| PlayerError::Backend(e.to_string()))?;
                (
                    PlayerSession::Bridge {
                        id,
                        bridge: bridge.clone(),
                    },
                    None,
                    Some(rx),
                )
            }
            Transport::Direct(broker) => {
                let client = broker
                    .create_player(self.seekable, true)
                    .map_err(|e| PlayerError::Backend(e.to_string()))?;
                let id = client.id();
                (
                    PlayerSession::Direct {
                        id,
                        broker: broker.clone(),
                    },
                    Some(client),
                    None,
                )
            }
        };

        let sender = self.sender.clone();
        let vr = self.video_renderer.clone();
        let alive = Arc::clone(&self.alive);
        let dur_slot = Arc::clone(&self.duration_ms);
        let _ = thread::Builder::new()
            .name(format!("helix-media-pump-{}", session.id()))
            .spawn(move || {
                while alive.load(Ordering::Acquire) {
                    let ev_opt = if let Some(ref rx) = rx_bridge {
                        rx.recv_timeout(Duration::from_millis(50)).ok()
                    } else if let Some(ref client) = rx_direct {
                        client.recv_timeout(Duration::from_millis(50))
                    } else {
                        break;
                    };
                    if let Some(ev) = ev_opt {
                        dispatch_event(ev, &sender, vr.as_ref(), &dur_slot);
                    }
                }
            });

        let id = session.id();
        let ret = match &session {
            PlayerSession::Bridge { id, bridge } => PlayerSession::Bridge {
                id: *id,
                bridge: bridge.clone(),
            },
            PlayerSession::Direct { id, broker } => PlayerSession::Direct {
                id: *id,
                broker: broker.clone(),
            },
        };
        *guard = Some(session);
        Ok((id, ret))
    }
}

fn dispatch_event(
    ev: MediaEvent,
    sender: &GenericCallback<PlayerEvent>,
    video_renderer: Option<&Arc<Mutex<dyn VideoFrameRenderer>>>,
    dur_ms: &AtomicU64,
) {
    match ev {
        MediaEvent::Metadata { metadata, .. } => {
            let duration = metadata.duration_ms.map(Duration::from_millis);
            if let Some(ms) = metadata.duration_ms {
                dur_ms.store(ms, Ordering::Release);
            }
            let _ = sender.send(PlayerEvent::MetadataUpdated(Metadata {
                duration,
                width: metadata.width,
                height: metadata.height,
                format: metadata.format,
                is_seekable: metadata.is_seekable,
                video_tracks: if metadata.has_video {
                    vec![String::from("video-0")]
                } else {
                    Vec::new()
                },
                audio_tracks: if metadata.has_audio {
                    vec![String::from("audio-0")]
                } else {
                    Vec::new()
                },
                is_live: !metadata.is_seekable,
                title: None,
            }));
            let _ = sender.send(PlayerEvent::DurationChanged(duration));
        }
        MediaEvent::GpuFrameReady {
            gpu_token,
            width,
            height,
            ..
        } => {
            if let Some(vr) = video_renderer {
                let buf = Arc::new(GpuTextureToken(gpu_token));
                if let Some(frame) = VideoFrame::new(width as i32, height as i32, buf) {
                    if let Ok(mut renderer) = vr.lock() {
                        renderer.render(frame);
                    }
                    let _ = sender.send(PlayerEvent::VideoFrameUpdated);
                }
            }
        }
        MediaEvent::VideoFrame {
            width,
            height,
            bgra,
            ..
        } => {
            if let Some(vr) = video_renderer {
                let buf = Arc::new(RawBgraBuffer(Arc::new(bgra)));
                if let Some(frame) = VideoFrame::new(width as i32, height as i32, buf) {
                    if let Ok(mut guard) = vr.lock() {
                        guard.render(frame);
                    }
                    let _ = sender.send(PlayerEvent::VideoFrameUpdated);
                }
            }
        }
        MediaEvent::Position { position_secs, .. } => {
            let _ = sender.send(PlayerEvent::PositionChanged(position_secs));
        }
        MediaEvent::StateChanged { state, .. } => {
            let mapped = match state {
                MediaPlaybackState::Stopped => PlaybackState::Stopped,
                MediaPlaybackState::Buffering => PlaybackState::Buffering,
                MediaPlaybackState::Paused => PlaybackState::Paused,
                MediaPlaybackState::Playing => PlaybackState::Playing,
            };
            let _ = sender.send(PlayerEvent::StateChanged(mapped));
        }
        MediaEvent::SeekDone { position_secs, .. } => {
            let _ = sender.send(PlayerEvent::SeekDone(position_secs));
        }
        MediaEvent::EndOfStream { .. } => {
            let _ = sender.send(PlayerEvent::EndOfStream);
        }
        MediaEvent::NeedData { .. } => {
            let _ = sender.send(PlayerEvent::NeedData);
        }
        MediaEvent::EnoughData { .. } => {
            let _ = sender.send(PlayerEvent::EnoughData);
        }
        MediaEvent::Error { message, .. } => {
            let _ = sender.send(PlayerEvent::Error(message));
        }
        MediaEvent::AuthAck { .. }
        | MediaEvent::Capabilities(_)
        | MediaEvent::PlayerCreated { .. }
        | MediaEvent::PlayerDestroyed { .. }
        | MediaEvent::SelfSecurityReport(_)
        | MediaEvent::SharedFrameExported { .. }
        | MediaEvent::GpuSurfacePoolReady { .. }
        | MediaEvent::Metrics(_)
        | MediaEvent::ShutdownAck => {}
    }
}

impl MediaInstance for HelixServoPlayer {
    fn get_id(&self) -> usize {
        self.local_id
    }

    fn mute(&self, val: bool) -> Result<(), MediaInstanceError> {
        let _ = self.set_mute(val);
        Ok(())
    }

    fn suspend(&self) -> Result<(), MediaInstanceError> {
        let _ = self.pause();
        Ok(())
    }

    fn resume(&self) -> Result<(), MediaInstanceError> {
        let _ = self.play();
        Ok(())
    }
}

impl Player for HelixServoPlayer {
    fn play(&self) -> Result<(), PlayerError> {
        let (id, s) = self.ensure_session()?;
        self.paused.store(false, Ordering::Release);
        s.send(MediaCommand::Play { player_id: id })
    }

    fn pause(&self) -> Result<(), PlayerError> {
        self.paused.store(true, Ordering::Release);
        if let Ok(guard) = self.session.lock() {
            if let Some(ref s) = *guard {
                return s.send(MediaCommand::Pause { player_id: s.id() });
            }
        }
        Ok(())
    }

    fn paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    fn can_resume(&self) -> bool {
        true
    }

    fn stop(&self) -> Result<(), PlayerError> {
        self.paused.store(true, Ordering::Release);
        if let Ok(guard) = self.session.lock() {
            if let Some(ref s) = *guard {
                return s.send(MediaCommand::Stop { player_id: s.id() });
            }
        }
        Ok(())
    }

    fn seek(&self, time: f64) -> Result<(), PlayerError> {
        let (id, s) = self.ensure_session()?;
        s.send(MediaCommand::Seek {
            player_id: id,
            position_secs: time.max(0.0),
        })
    }

    fn seekable(&self) -> Vec<Range<f64>> {
        let ms = self.duration_ms.load(Ordering::Acquire);
        if self.seekable && ms > 0 {
            vec![0.0..(ms as f64 / 1000.0)]
        } else {
            Vec::new()
        }
    }

    fn set_mute(&self, muted: bool) -> Result<(), PlayerError> {
        self.muted.store(muted, Ordering::Release);
        if let Ok(guard) = self.session.lock() {
            if let Some(ref s) = *guard {
                return s.send(MediaCommand::SetMute {
                    player_id: s.id(),
                    muted,
                });
            }
        }
        Ok(())
    }

    fn muted(&self) -> bool {
        self.muted.load(Ordering::Acquire)
    }

    fn set_volume(&self, volume: f64) -> Result<(), PlayerError> {
        let clamped = volume.clamp(0.0, 1.0);
        self.volume_bits.store(clamped.to_bits(), Ordering::Release);
        if let Ok(guard) = self.session.lock() {
            if let Some(ref s) = *guard {
                return s.send(MediaCommand::SetVolume {
                    player_id: s.id(),
                    volume: clamped,
                });
            }
        }
        Ok(())
    }

    fn volume(&self) -> f64 {
        f64::from_bits(self.volume_bits.load(Ordering::Acquire))
    }

    fn set_input_size(&self, size: u64) -> Result<(), PlayerError> {
        let (id, s) = self.ensure_session()?;
        s.send(MediaCommand::SetInputSize {
            player_id: id,
            size_bytes: size,
        })?;
        // Unlock Servo's BufferedDataSource (it waits for PlayerEvent::NeedData before
        // calling push_data / end_of_stream).
        let _ = self.sender.send(PlayerEvent::NeedData);
        Ok(())
    }

    fn set_seekable(&self, _seekable: bool) -> Result<(), PlayerError> {
        Ok(())
    }

    fn set_download_buffering_enabled(&self, _enabled: bool) -> Result<(), PlayerError> {
        Ok(())
    }

    fn set_playback_rate(&self, playback_rate: f64) -> Result<(), PlayerError> {
        if playback_rate.is_finite() && playback_rate > 0.0 {
            self.rate_bits
                .store(playback_rate.to_bits(), Ordering::Release);
        }
        Ok(())
    }

    fn playback_rate(&self) -> f64 {
        f64::from_bits(self.rate_bits.load(Ordering::Acquire))
    }

    fn push_data(&self, data: Vec<u8>) -> Result<(), PlayerError> {
        let (id, s) = self.ensure_session()?;
        for chunk in data.chunks(helix_media::limits::MAX_CHUNK_BYTES) {
            s.send(MediaCommand::PushData {
                player_id: id,
                data: chunk.to_vec(),
            })?;
        }
        Ok(())
    }

    fn end_of_stream(&self) -> Result<(), PlayerError> {
        if let Ok(guard) = self.session.lock() {
            if let Some(ref s) = *guard {
                return s.send(MediaCommand::EndOfStream { player_id: s.id() });
            }
        }
        Ok(())
    }

    fn buffered(&self) -> Vec<Range<f64>> {
        self.seekable()
    }

    fn set_stream(&self, _stream: &MediaStreamId, _only_stream: bool) -> Result<(), PlayerError> {
        Err(PlayerError::SetStreamFailed)
    }

    fn render_use_gl(&self) -> bool {
        is_gpu_media_enabled()
    }

    fn set_audio_track(&self, _stream_index: i32, _enabled: bool) -> Result<(), PlayerError> {
        Ok(())
    }

    fn set_video_track(&self, _stream_index: i32, _enabled: bool) -> Result<(), PlayerError> {
        Ok(())
    }
}

impl Drop for HelixServoPlayer {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        if let Ok(mut guard) = self.session.lock() {
            if let Some(s) = guard.take() {
                s.destroy();
            }
        }
    }
}
