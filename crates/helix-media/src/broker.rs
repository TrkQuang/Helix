//! Browser-side `MediaBroker` managing the lazily spawned isolated Media Utility Process.
//!
//! Zero unsafe code in this module: Job Object containment reuses `helix_sandbox::WindowsJobObject`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use helix_sandbox::ProcessSandboxInspection;

use crate::codec::MediaCapabilities;
use crate::error::MediaError;
use crate::limits::MediaLimits;
use crate::pipe::{
    connect_dual_pipe, connect_dual_pipe_verified, generate_auth_token,
    unique_appcontainer_bridge_pipe_name, unique_local_pipe_name, DualPipeServer, PipeReader,
    PipeWriter,
};
use crate::protocol::{
    constant_time_eq_token, decode_token_hex, encode_token_hex, read_command, read_event,
    write_command, write_event, MediaCommand, MediaEvent, AUTH_TOKEN_LEN, PROTOCOL_VERSION,
};
use crate::sandbox::{spawn_sandboxed_media_process, SandboxedMediaChild, SelfSecurityReport};
use crate::wmf::shared_texture::{
    duplicate_shared_handle_from_process, SharedFrameMetadata, SharedPixelFormat, VideoColorSpace,
    VideoNominalRange,
};

const PLAYER_EVENT_QUEUE_BOUND: usize = 16;

/// Observable health and resource metrics for the isolated Media Utility Process.
#[derive(Clone, Debug, Default)]
pub struct MediaBrokerStats {
    /// True if a media utility child process is currently running.
    pub running: bool,
    /// PID of the active utility process, if running.
    pub utility_pid: Option<u32>,
    /// Number of times the utility process was spawned.
    pub spawn_count: u64,
    /// Number of unexpected utility crashes observed and cleaned up.
    pub crash_count: u64,
    /// Utility process private bytes (`0` when idle / not spawned).
    pub utility_private_bytes: u64,
    /// Utility process working set bytes (`0` when idle / not spawned).
    pub utility_working_set_bytes: u64,
}

struct LiveUtility {
    pid: u32,
    child: SandboxedMediaChild,
    writer: PipeWriter,
    reader_thread: Option<JoinHandle<()>>,
}

struct BrokerInner {
    exe_path: PathBuf,
    limits: MediaLimits,
    live: Option<LiveUtility>,
    players: Arc<Mutex<HashMap<u64, SyncSender<MediaEvent>>>>,
    caps_waiters: Arc<Mutex<Vec<mpsc::Sender<MediaCapabilities>>>>,
    self_sec_waiters: Arc<Mutex<Vec<mpsc::Sender<SelfSecurityReport>>>>,
    shared_frame_waiters: Arc<Mutex<Vec<mpsc::Sender<(u64, SharedFrameMetadata)>>>>,
    next_player_id: AtomicU64,
    spawn_count: u64,
    crash_count: Arc<AtomicU64>,
    cached_caps: Arc<Mutex<Option<MediaCapabilities>>>,
}

/// Safe handle for one isolated player session inside the Media Utility Process.
pub struct MediaPlayerClient {
    player_id: u64,
    broker: MediaBroker,
    events: Receiver<MediaEvent>,
}

impl MediaPlayerClient {
    /// Unique player identifier.
    pub fn id(&self) -> u64 {
        self.player_id
    }

    /// Sends a command targeting this player to the isolated Media Utility Process.
    pub fn send(&self, cmd: MediaCommand) -> Result<(), MediaError> {
        self.broker.send_raw(cmd)
    }

    /// Pushes a compressed byte chunk (automatically splits chunks `> 1 MiB`).
    pub fn push_data(&self, data: &[u8]) -> Result<(), MediaError> {
        for chunk in data.chunks(crate::limits::MAX_CHUNK_BYTES) {
            self.broker.send_raw(MediaCommand::PushData {
                player_id: self.player_id,
                data: chunk.to_vec(),
            })?;
        }
        Ok(())
    }

    /// Marks end of compressed stream.
    pub fn end_of_stream(&self) -> Result<(), MediaError> {
        self.broker.send_raw(MediaCommand::EndOfStream {
            player_id: self.player_id,
        })
    }

    /// Starts or resumes playback.
    pub fn play(&self) -> Result<(), MediaError> {
        self.broker.send_raw(MediaCommand::Play {
            player_id: self.player_id,
        })
    }

    /// Pauses playback.
    pub fn pause(&self) -> Result<(), MediaError> {
        self.broker.send_raw(MediaCommand::Pause {
            player_id: self.player_id,
        })
    }

    /// Seeks to `position_secs`.
    pub fn seek(&self, position_secs: f64) -> Result<(), MediaError> {
        self.broker.send_raw(MediaCommand::Seek {
            player_id: self.player_id,
            position_secs,
        })
    }

    /// Stops playback and releases decoder/audio resources.
    pub fn stop(&self) -> Result<(), MediaError> {
        self.broker.send_raw(MediaCommand::Stop {
            player_id: self.player_id,
        })
    }

    /// Sets linear gain (`0.0..=1.0`).
    pub fn set_volume(&self, volume: f64) -> Result<(), MediaError> {
        self.broker.send_raw(MediaCommand::SetVolume {
            player_id: self.player_id,
            volume,
        })
    }

    /// Sets mute flag.
    pub fn set_mute(&self, muted: bool) -> Result<(), MediaError> {
        self.broker.send_raw(MediaCommand::SetMute {
            player_id: self.player_id,
            muted,
        })
    }

    /// Non-blocking poll for the next decoded frame or event.
    pub fn try_recv(&self) -> Option<MediaEvent> {
        self.events.try_recv().ok()
    }

    /// Blocking receive with timeout for the next decoded frame or event.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<MediaEvent> {
        self.events.recv_timeout(timeout).ok()
    }
}

impl Drop for MediaPlayerClient {
    fn drop(&mut self) {
        let _ = self.broker.destroy_player(self.player_id);
    }
}

/// Lazily spawned, Job-Object-hardened Browser-side broker for the Media Utility Process.
#[derive(Clone)]
pub struct MediaBroker {
    inner: Arc<Mutex<BrokerInner>>,
}

impl MediaBroker {
    /// Creates an idle broker (spawns **zero** processes until media is actually requested).
    pub fn new(exe_path: PathBuf) -> Self {
        Self {
            inner: Arc::new(Mutex::new(BrokerInner {
                exe_path,
                limits: MediaLimits::default(),
                live: None,
                players: Arc::new(Mutex::new(HashMap::new())),
                caps_waiters: Arc::new(Mutex::new(Vec::new())),
                self_sec_waiters: Arc::new(Mutex::new(Vec::new())),
                shared_frame_waiters: Arc::new(Mutex::new(Vec::new())),
                next_player_id: AtomicU64::new(1),
                spawn_count: 0,
                crash_count: Arc::new(AtomicU64::new(0)),
                cached_caps: Arc::new(Mutex::new(None)),
            })),
        }
    }

    /// Returns live process health and RAM metrics without spawning a process.
    pub fn stats(&self) -> MediaBrokerStats {
        let Ok(st) = self.inner.lock() else {
            return MediaBrokerStats::default();
        };
        let (running, utility_pid, priv_b, ws_b) = if let Some(ref live) = st.live {
            let (p, w) = live.child.query_memory();
            (true, Some(live.pid), p, w)
        } else {
            (false, None, 0, 0)
        };
        MediaBrokerStats {
            running,
            utility_pid,
            spawn_count: st.spawn_count,
            crash_count: st.crash_count.load(Ordering::Relaxed),
            utility_private_bytes: priv_b,
            utility_working_set_bytes: ws_b,
        }
    }

    /// Trả về báo cáo kernel token trực tiếp của tiến trình Media Utility đang chạy.
    pub fn utility_inspection(&self) -> Option<ProcessSandboxInspection> {
        self.inner
            .lock()
            .ok()
            .and_then(|st| st.live.as_ref().map(|l| l.child.inspection.clone()))
    }

    /// Trả về thời gian CPU tích lũy (100ns) của tiến trình Media Utility đang chạy.
    pub fn query_utility_cpu_time_100ns(&self) -> Option<u64> {
        self.inner.lock().ok().and_then(|st| {
            st.live
                .as_ref()
                .and_then(|l| l.child.query_cpu_time_100ns())
        })
    }

    /// Chạy kiểm tra tự cô lập trực tiếp bên trong tiến trình Media Utility Low-IL đang sống.
    pub fn run_self_security_check(&self) -> Result<SelfSecurityReport, MediaError> {
        self.ensure_started()?;
        let (tx, rx) = mpsc::channel();
        {
            let st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
            if let Ok(mut waiters) = st.self_sec_waiters.lock() {
                waiters.push(tx);
            };
        }
        self.send_raw(MediaCommand::SelfSecurityCheck {
            browser_pid: std::process::id(),
        })?;
        rx.recv_timeout(Duration::from_secs(10)).map_err(|_| {
            MediaError::Process(String::from("timed out waiting for SelfSecurityReport"))
        })
    }

    /// PoC Phase 14.2: yêu cầu Media Utility Low-IL tạo shared texture, sau đó Broker dùng
    /// `DuplicateHandle` trên `process_handle` do chính Broker sở hữu để nhân bản NT handle
    /// sang tiến trình Browser (kiểm tra khớp `adapter_luid`).
    #[allow(clippy::too_many_arguments)]
    pub fn request_and_duplicate_shared_test_frame(
        &self,
        width: u32,
        height: u32,
        format: SharedPixelFormat,
        color_space: VideoColorSpace,
        nominal_range: VideoNominalRange,
        generation: u64,
        luma: u8,
        u_val: u8,
        v_val: u8,
        consumer_adapter_luid: i64,
    ) -> Result<(std::os::windows::io::OwnedHandle, SharedFrameMetadata), MediaError> {
        self.ensure_started()?;
        let (tx, rx) = mpsc::channel();
        {
            let st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
            if let Ok(mut waiters) = st.shared_frame_waiters.lock() {
                waiters.push(tx);
            };
        }
        self.send_raw(MediaCommand::ExportSharedTestFrame {
            width,
            height,
            format,
            color_space,
            nominal_range,
            generation,
            luma,
            u_val,
            v_val,
        })?;
        let (raw_h, meta) = rx.recv_timeout(Duration::from_secs(10)).map_err(|_| {
            MediaError::Process(String::from("timed out waiting for SharedFrameExported"))
        })?;
        let st = self
            .inner
            .lock()
            .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
        let Some(ref live) = st.live else {
            return Err(MediaError::Process(String::from(
                "media utility exited before DuplicateHandle",
            )));
        };
        let dup = duplicate_shared_handle_from_process(
            live.child.raw_process_handle(),
            raw_h,
            consumer_adapter_luid,
            &meta,
        )?;
        Ok((dup, meta))
    }

    /// Queries host codec capabilities inside the isolated Media Utility Process (cached).
    pub fn query_capabilities(&self) -> Result<MediaCapabilities, MediaError> {
        {
            let st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
            if let Ok(c) = st.cached_caps.lock() {
                if let Some(ref caps) = *c {
                    return Ok(caps.clone());
                }
            };
        }
        self.ensure_started()?;
        let (tx, rx) = mpsc::channel();
        {
            let st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
            if let Ok(mut waiters) = st.caps_waiters.lock() {
                waiters.push(tx);
            };
        }
        self.send_raw(MediaCommand::QueryCapabilities)?;
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| MediaError::Process(String::from("timed out querying media capabilities")))
    }

    /// Allocates a new isolated media player inside the Media Utility Process.
    pub fn create_player(
        &self,
        seekable: bool,
        enable_audio: bool,
    ) -> Result<MediaPlayerClient, MediaError> {
        self.ensure_started()?;
        let (player_id, events) = {
            let st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
            let id = st.next_player_id.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = mpsc::sync_channel(PLAYER_EVENT_QUEUE_BOUND);
            if let Ok(mut map) = st.players.lock() {
                map.insert(id, tx);
            }
            (id, rx)
        };
        if let Err(e) = self.send_raw(MediaCommand::CreatePlayer {
            player_id,
            seekable,
            enable_audio,
        }) {
            let _ = self.destroy_player(player_id);
            return Err(e);
        }
        Ok(MediaPlayerClient {
            player_id,
            broker: self.clone(),
            events,
        })
    }

    /// Ensures the isolated Media Utility Process is running under Restricted Token + Low IL
    /// + Job Object (fail-closed), respawning cleanly after a crash.
    pub fn ensure_started(&self) -> Result<(), MediaError> {
        let mut st = self
            .inner
            .lock()
            .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
        if let Some(ref mut live) = st.live {
            match live.child.try_wait() {
                Ok(None) => return Ok(()),
                _ => {
                    // Dead utility process — reap and respawn cleanly.
                    let _ = live.child.wait_timeout(Duration::from_millis(500));
                    if let Some(rt) = live.reader_thread.take() {
                        let _ = rt.join();
                    }
                    st.live = None;
                }
            }
        }

        let pipe_name = unique_local_pipe_name("media");
        let token = generate_auth_token()?;
        let token_hex = encode_token_hex(&token);

        // Fail-closed spawn: Restricted Token (DISABLE_MAX_PRIVILEGE | LUA_TOKEN) + Low IL (0x1000)
        // + bInheritHandles=FALSE + Job Object + kernel token verification BEFORE instruction #0.
        let child = spawn_sandboxed_media_process(&st.exe_path, &pipe_name, &token_hex)?;
        let pid = child.pid();

        // F-03: Xác minh GetNamedPipeServerProcessId trên CẢ 2 pipe khớp đúng `pid` vừa spawn.
        let (mut writer, mut reader) =
            match connect_dual_pipe_verified(&pipe_name, Duration::from_secs(5), Some(pid)) {
                Ok(pair) => pair,
                Err(e) => {
                    child.kill(1);
                    let _ = child.wait_timeout(Duration::from_millis(500));
                    return Err(e);
                }
            };

        // Complete mandatory authentication handshake before returning.
        if let Err(e) = write_command(
            &mut writer,
            &MediaCommand::AuthHello {
                version: PROTOCOL_VERSION,
                token,
            },
        ) {
            child.kill(1);
            let _ = child.wait_timeout(Duration::from_millis(500));
            return Err(e);
        }
        match read_event(&mut reader, &st.limits) {
            Ok(MediaEvent::AuthAck { ok: true, .. }) => {}
            other => {
                child.kill(1);
                let _ = child.wait_timeout(Duration::from_millis(500));
                return Err(MediaError::Unauthorized(format!(
                    "media utility handshake failed: {other:?}"
                )));
            }
        }

        let players_map = Arc::clone(&st.players);
        let caps_waiters = Arc::clone(&st.caps_waiters);
        let self_sec_waiters = Arc::clone(&st.self_sec_waiters);
        let shared_frame_waiters = Arc::clone(&st.shared_frame_waiters);
        let cached_caps = Arc::clone(&st.cached_caps);
        let crash_count = Arc::clone(&st.crash_count);
        let limits = st.limits;

        let rt = thread::Builder::new()
            .name(String::from("helix-media-broker-rx"))
            .spawn(move || {
                broker_reader_loop(
                    &mut reader,
                    limits,
                    &players_map,
                    &caps_waiters,
                    &self_sec_waiters,
                    &shared_frame_waiters,
                    &cached_caps,
                    &crash_count,
                );
            })
            .map_err(|e| MediaError::Process(format!("spawn broker reader: {e}")))?;

        st.spawn_count += 1;
        st.live = Some(LiveUtility {
            pid,
            child,
            writer,
            reader_thread: Some(rt),
        });
        Ok(())
    }

    /// Sends a validated command to the live Media Utility Process.
    pub fn send_raw(&self, cmd: MediaCommand) -> Result<(), MediaError> {
        let mut st = self
            .inner
            .lock()
            .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
        let Some(ref mut live) = st.live else {
            return Err(MediaError::Process(String::from(
                "media utility process not running",
            )));
        };
        write_command(&mut live.writer, &cmd)
    }

    fn destroy_player(&self, player_id: u64) -> Result<(), MediaError> {
        let players = {
            let st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
            Arc::clone(&st.players)
        };
        if let Ok(mut map) = players.lock() {
            map.remove(&player_id);
        }
        let _ = self.send_raw(MediaCommand::DestroyPlayer { player_id });
        Ok(())
    }

    /// Force-terminates the current Media Utility Process (for crash-recovery negative tests).
    pub fn terminate_utility_for_test(&self) -> Option<u32> {
        let mut st = self.inner.lock().ok()?;
        let live = st.live.as_mut()?;
        let pid = live.pid;
        live.child.kill(1);
        Some(pid)
    }

    /// Opens an authenticated exact-SID AppContainer bridge pipe so one sandboxed
    /// content process can safely request media decode via this Browser Broker.
    ///
    /// Returns `(pipe_name, token_hex)` to pass via explicit child environment variables.
    pub fn open_renderer_bridge(
        &self,
        appcontainer_sid: &str,
    ) -> Result<(String, String), MediaError> {
        let pipe_name = unique_appcontainer_bridge_pipe_name("media-ac");
        let token = generate_auth_token()?;
        let token_hex = encode_token_hex(&token);
        let server = DualPipeServer::create(&pipe_name, Some(appcontainer_sid))?;
        let broker = self.clone();
        let _ = thread::Builder::new()
            .name(String::from("helix-media-ac-bridge"))
            .spawn(move || {
                run_renderer_bridge_session(server, token, broker);
            });
        Ok((pipe_name, token_hex))
    }

    /// Cleanly shuts down the Media Utility Process and reaps it (`0` orphan processes).
    pub fn shutdown(&self) {
        let live_opt = {
            let Ok(mut st) = self.inner.lock() else {
                return;
            };
            st.live.take()
        };
        if let Some(mut live) = live_opt {
            let _ = write_command(&mut live.writer, &MediaCommand::Shutdown);
            if !live.child.wait_timeout(Duration::from_secs(2)) {
                live.child.kill(1);
                let _ = live.child.wait_timeout(Duration::from_millis(500));
            }
            if let Some(rt) = live.reader_thread.take() {
                let _ = rt.join();
            }
        }
    }
}

/// Client handle used inside a zero-capability AppContainer content process to talk
/// to the Browser Broker's authenticated `\\.\pipe\LOCAL\helix-media-ac-*` bridge.
#[derive(Clone)]
pub struct MediaBridgeClient {
    inner: Arc<Mutex<BridgeInner>>,
}

struct BridgeInner {
    writer: PipeWriter,
    players: Arc<Mutex<HashMap<u64, SyncSender<MediaEvent>>>>,
    caps_waiters: Arc<Mutex<Vec<mpsc::Sender<MediaCapabilities>>>>,
    cached_caps: Arc<Mutex<Option<MediaCapabilities>>>,
    next_id: AtomicU64,
    _reader: Option<JoinHandle<()>>,
}

impl MediaBridgeClient {
    /// Connects and authenticates to the Browser Broker's exact-SID media bridge pipe.
    pub fn connect(pipe_name: &str, token_hex: &str) -> Result<Self, MediaError> {
        let token = decode_token_hex(token_hex)?;
        let (mut writer, mut reader) = connect_dual_pipe(pipe_name, Duration::from_secs(5))?;
        write_command(
            &mut writer,
            &MediaCommand::AuthHello {
                version: PROTOCOL_VERSION,
                token,
            },
        )?;
        let limits = MediaLimits::default();
        match read_event(&mut reader, &limits) {
            Ok(MediaEvent::AuthAck { ok: true, .. }) => {}
            other => {
                return Err(MediaError::Unauthorized(format!(
                    "media bridge auth failed: {other:?}"
                )));
            }
        }
        let players = Arc::new(Mutex::new(HashMap::new()));
        let caps_waiters = Arc::new(Mutex::new(Vec::new()));
        let self_sec_waiters = Arc::new(Mutex::new(Vec::new()));
        let cached_caps = Arc::new(Mutex::new(None));
        let crash = Arc::new(AtomicU64::new(0));
        let p_c = Arc::clone(&players);
        let cw_c = Arc::clone(&caps_waiters);
        let sw_c = Arc::clone(&self_sec_waiters);
        let sf_c: Arc<Mutex<Vec<mpsc::Sender<(u64, SharedFrameMetadata)>>>> =
            Arc::new(Mutex::new(Vec::new()));
        let cc_c = Arc::clone(&cached_caps);
        let cr_c = Arc::clone(&crash);
        let rt = thread::Builder::new()
            .name(String::from("helix-media-bridge-rx"))
            .spawn(move || {
                broker_reader_loop(&mut reader, limits, &p_c, &cw_c, &sw_c, &sf_c, &cc_c, &cr_c)
            })
            .map_err(|e| MediaError::Ipc(format!("spawn bridge reader: {e}")))?;

        let base_id = (std::process::id() as u64) << 32;
        Ok(Self {
            inner: Arc::new(Mutex::new(BridgeInner {
                writer,
                players,
                caps_waiters,
                cached_caps,
                next_id: AtomicU64::new(base_id | 1),
                _reader: Some(rt),
            })),
        })
    }

    /// Queries host codec capabilities via the Browser Broker (cached).
    pub fn query_capabilities(&self) -> Result<MediaCapabilities, MediaError> {
        let rx = {
            let mut st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Ipc(String::from("bridge poisoned")))?;
            if let Ok(c) = st.cached_caps.lock() {
                if let Some(ref caps) = *c {
                    return Ok(caps.clone());
                }
            };
            let (tx, rx) = mpsc::channel();
            if let Ok(mut w) = st.caps_waiters.lock() {
                w.push(tx);
            };
            write_command(&mut st.writer, &MediaCommand::QueryCapabilities)?;
            rx
        };
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| MediaError::Ipc(String::from("capability query timeout")))
    }

    /// Opens a remote player multiplexed through the Browser Broker.
    pub fn create_player(
        &self,
        seekable: bool,
        enable_audio: bool,
    ) -> Result<(u64, Receiver<MediaEvent>), MediaError> {
        let mut st = self
            .inner
            .lock()
            .map_err(|_| MediaError::Ipc(String::from("bridge poisoned")))?;
        let id = st.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::sync_channel(PLAYER_EVENT_QUEUE_BOUND);
        if let Ok(mut map) = st.players.lock() {
            map.insert(id, tx);
        };
        write_command(
            &mut st.writer,
            &MediaCommand::CreatePlayer {
                player_id: id,
                seekable,
                enable_audio,
            },
        )?;
        Ok((id, rx))
    }

    /// Sends a command over the authenticated bridge pipe.
    pub fn send_raw(&self, cmd: MediaCommand) -> Result<(), MediaError> {
        let mut st = self
            .inner
            .lock()
            .map_err(|_| MediaError::Ipc(String::from("bridge poisoned")))?;
        write_command(&mut st.writer, &cmd)
    }

    /// Unregisters a local player event slot and destroys the remote player.
    pub fn destroy_player(&self, id: u64) {
        if let Ok(mut st) = self.inner.lock() {
            if let Ok(mut map) = st.players.lock() {
                map.remove(&id);
            };
            let _ = write_command(
                &mut st.writer,
                &MediaCommand::DestroyPlayer { player_id: id },
            );
        }
    }
}

fn run_renderer_bridge_session(
    server: DualPipeServer,
    expected_token: [u8; AUTH_TOKEN_LEN],
    broker: MediaBroker,
) {
    let Ok((mut reader, evt_writer, _client_pid)) = server.accept() else {
        return;
    };
    let writer = Arc::new(Mutex::new(evt_writer));
    match read_command(&mut reader) {
        Ok(MediaCommand::AuthHello { version, token })
            if version == PROTOCOL_VERSION && constant_time_eq_token(&token, &expected_token) =>
        {
            if let Ok(mut w) = writer.lock() {
                if write_event(
                    &mut *w,
                    &MediaEvent::AuthAck {
                        ok: true,
                        reason: String::new(),
                    },
                )
                .is_err()
                {
                    return;
                }
            }
        }
        _ => {
            if let Ok(mut w) = writer.lock() {
                let _ = write_event(
                    &mut *w,
                    &MediaEvent::AuthAck {
                        ok: false,
                        reason: String::from("unauthorized renderer bridge client"),
                    },
                );
            }
            return;
        }
    }

    let mut forwarders: HashMap<u64, Arc<AtomicU64>> = HashMap::new();
    while let Ok(cmd) = read_command(&mut reader) {
        match cmd {
            MediaCommand::AuthHello { .. } | MediaCommand::Shutdown => {
                // Renderers are never allowed to shut down the shared Media Utility Process.
                break;
            }
            MediaCommand::QueryCapabilities => {
                let resp = match broker.query_capabilities() {
                    Ok(caps) => MediaEvent::Capabilities(caps),
                    Err(e) => MediaEvent::Error {
                        player_id: 0,
                        message: e.to_string(),
                    },
                };
                if let Ok(mut w) = writer.lock() {
                    let _ = write_event(&mut *w, &resp);
                }
            }
            MediaCommand::CreatePlayer {
                player_id,
                seekable,
                enable_audio,
            } => {
                let res = broker.ensure_started().and_then(|()| {
                    let st = broker
                        .inner
                        .lock()
                        .map_err(|_| MediaError::Process(String::from("broker poisoned")))?;
                    let (tx, rx) = mpsc::sync_channel(PLAYER_EVENT_QUEUE_BOUND);
                    if let Ok(mut map) = st.players.lock() {
                        map.insert(player_id, tx);
                    };
                    drop(st);
                    broker.send_raw(MediaCommand::CreatePlayer {
                        player_id,
                        seekable,
                        enable_audio,
                    })?;
                    Ok(rx)
                });
                match res {
                    Ok(rx) => {
                        let alive = Arc::new(AtomicU64::new(1));
                        forwarders.insert(player_id, Arc::clone(&alive));
                        let w_c = Arc::clone(&writer);
                        let _ = thread::Builder::new()
                            .name(format!("helix-media-fwd-{player_id}"))
                            .spawn(move || {
                                while alive.load(Ordering::Acquire) == 1 {
                                    match rx.recv_timeout(Duration::from_millis(100)) {
                                        Ok(ev) => {
                                            if let Ok(mut w) = w_c.lock() {
                                                if write_event(&mut *w, &ev).is_err() {
                                                    break;
                                                }
                                            }
                                        }
                                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                                    }
                                }
                            });
                    }
                    Err(e) => {
                        if let Ok(mut w) = writer.lock() {
                            let _ = write_event(
                                &mut *w,
                                &MediaEvent::Error {
                                    player_id,
                                    message: e.to_string(),
                                },
                            );
                        }
                    }
                }
            }
            MediaCommand::DestroyPlayer { player_id } => {
                if let Some(a) = forwarders.remove(&player_id) {
                    a.store(0, Ordering::Release);
                }
                let _ = broker.destroy_player(player_id);
            }
            MediaCommand::ExportSharedTestFrame { .. } | MediaCommand::SelfSecurityCheck { .. } => {
                // Từ chối tuyệt đối các lệnh kiểm tra/handle đặc quyền từ Renderer AppContainer.
                if let Ok(mut w) = writer.lock() {
                    let _ = write_event(
                        &mut *w,
                        &MediaEvent::Error {
                            player_id: 0,
                            message: String::from(
                                "unauthorized privileged broker command from renderer",
                            ),
                        },
                    );
                }
            }
            other => {
                let _ = broker.send_raw(other);
            }
        }
    }
    for (id, a) in forwarders.drain() {
        a.store(0, Ordering::Release);
        let _ = broker.destroy_player(id);
    }
}

fn broker_reader_loop(
    reader: &mut PipeReader,
    limits: MediaLimits,
    players: &Arc<Mutex<HashMap<u64, SyncSender<MediaEvent>>>>,
    caps_waiters: &Arc<Mutex<Vec<mpsc::Sender<MediaCapabilities>>>>,
    self_sec_waiters: &Arc<Mutex<Vec<mpsc::Sender<SelfSecurityReport>>>>,
    shared_frame_waiters: &Arc<Mutex<Vec<mpsc::Sender<(u64, SharedFrameMetadata)>>>>,
    cached_caps: &Arc<Mutex<Option<MediaCapabilities>>>,
    crash_count: &Arc<AtomicU64>,
) {
    let mut graceful = false;
    while let Ok(ev) = read_event(reader, &limits) {
        match ev {
            MediaEvent::ShutdownAck => {
                graceful = true;
                break;
            }
            MediaEvent::Capabilities(caps) => {
                if let Ok(mut c) = cached_caps.lock() {
                    *c = Some(caps.clone());
                }
                if let Ok(mut w) = caps_waiters.lock() {
                    for tx in w.drain(..) {
                        let _ = tx.send(caps.clone());
                    }
                }
            }
            MediaEvent::SelfSecurityReport(rep) => {
                if let Ok(mut w) = self_sec_waiters.lock() {
                    for tx in w.drain(..) {
                        let _ = tx.send(rep.clone());
                    }
                }
            }
            MediaEvent::SharedFrameExported {
                raw_handle_in_utility,
                metadata,
            } => {
                if let Ok(mut w) = shared_frame_waiters.lock() {
                    for tx in w.drain(..) {
                        let _ = tx.send((raw_handle_in_utility, metadata));
                    }
                }
            }
            other => {
                let target = match &other {
                    MediaEvent::PlayerCreated { player_id }
                    | MediaEvent::PlayerDestroyed { player_id }
                    | MediaEvent::Metadata { player_id, .. }
                    | MediaEvent::VideoFrame { player_id, .. }
                    | MediaEvent::Position { player_id, .. }
                    | MediaEvent::StateChanged { player_id, .. }
                    | MediaEvent::SeekDone { player_id, .. }
                    | MediaEvent::EndOfStream { player_id }
                    | MediaEvent::NeedData { player_id }
                    | MediaEvent::EnoughData { player_id }
                    | MediaEvent::Error { player_id, .. } => Some(*player_id),
                    MediaEvent::Metrics(m) => Some(m.player_id),
                    MediaEvent::AuthAck { .. }
                    | MediaEvent::Capabilities(_)
                    | MediaEvent::SelfSecurityReport(_)
                    | MediaEvent::SharedFrameExported { .. }
                    | MediaEvent::ShutdownAck => None,
                };
                if let Some(id) = target {
                    if let Ok(map) = players.lock() {
                        if let Some(tx) = map.get(&id) {
                            // Bounded send prevents a slow tab from exhausting browser RAM.
                            let _ = tx.try_send(other);
                        }
                    }
                }
            }
        }
    }

    if !graceful {
        crash_count.fetch_add(1, Ordering::Relaxed);
        if let Ok(map) = players.lock() {
            for (&id, tx) in map.iter() {
                let _ = tx.try_send(MediaEvent::Error {
                    player_id: id,
                    message: String::from("media utility process disconnected unexpectedly"),
                });
            }
        }
    }
}
