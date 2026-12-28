//! Browser-side `MediaBroker` managing the lazily spawned isolated Media Utility Process.
//!
//! Zero unsafe code in this module: Job Object containment reuses `helix_sandbox::WindowsJobObject`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use helix_sandbox::ProcessSandboxInspection;

use crate::codec::MediaCapabilities;
use crate::error::MediaError;
use crate::limits::{FrameSlotRing, MediaLimits};
use crate::pipe::{
    connect_dual_pipe_verified, generate_auth_token, unique_appcontainer_bridge_pipe_name,
    unique_local_pipe_name, DualPipeServer, PipeReader, PipeWriter,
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
const MAX_RENDERER_BRIDGE_PLAYERS: usize = 16;

/// Snapshot thống kê pipeline GPU frame trong Browser Process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuFrameRegistrySnapshot {
    /// Số pool shared texture đang đăng ký.
    pub active_pools: usize,
    /// Tổng số slot đang ở trạng thái `InUse` (WebRender đang đọc).
    pub in_use_slots: usize,
    /// Tổng số frame GPU đã được Media Utility xuất ra.
    pub gpu_frames_ready: u64,
    /// Tổng số frame GPU đã được WebRender lấy mẫu thành công.
    pub gpu_frames_presented: u64,
    /// Tổng số frame phải fallback về CPU `BGRA8`.
    pub cpu_fallback_frames: u64,
    /// Tổng số frame `BGRA8` CPU readback nhận được qua pipe.
    pub cpu_readback_frames: u64,
}

/// Một frame GPU sẵn sàng kèm `OwnedHandle` đã được Broker `DuplicateHandle` an toàn.
/// CHỈ tồn tại trong Browser Process — TUYỆT ĐỐI không gửi sang Renderer `AppContainer`.
pub struct GpuReadyFrame {
    /// ID player nguồn.
    pub player_id: u64,
    /// Chỉ số slot (`0..=3`).
    pub slot_index: u8,
    /// Thế hệ seek/pool.
    pub generation: u64,
    /// Chiều rộng frame (pixel).
    pub width: u32,
    /// Chiều cao frame (pixel).
    pub height: u32,
    /// Presentation timestamp (ms).
    pub pts_ms: u64,
    /// Metadata D3D11 (format, color space, nominal range, adapter LUID).
    pub metadata: SharedFrameMetadata,
    /// Duplicated NT handle thuộc không gian tiến trình Browser.
    pub handle: Arc<std::os::windows::io::OwnedHandle>,
}

struct GpuPoolState {
    metadata: SharedFrameMetadata,
    handles: Vec<Arc<std::os::windows::io::OwnedHandle>>,
    ring: FrameSlotRing,
    latest_ready: Option<(u8, u64, u32, u32, u64)>,
    latest_presented: bool,
    superseded: Vec<(u8, u64)>,
}

struct GpuRegistryInner {
    pools: HashMap<u64, GpuPoolState>,
    token_to_player: HashMap<u32, u64>,
    player_to_token: HashMap<u64, u32>,
    next_token: u32,
    gpu_frames_ready: u64,
    gpu_frames_presented: u64,
    cpu_fallback_frames: u64,
    cpu_readback_frames: u64,
}

/// Sổ đăng ký `DXGI SHARED_NTHANDLE` tập trung bên trong Browser Process (0 `unsafe`).
#[derive(Clone)]
pub struct GpuFrameRegistry {
    inner: Arc<Mutex<GpuRegistryInner>>,
}

impl Default for GpuFrameRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuFrameRegistry {
    /// Tạo registry rỗng.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(GpuRegistryInner {
                pools: HashMap::new(),
                token_to_player: HashMap::new(),
                player_to_token: HashMap::new(),
                next_token: 1,
                gpu_frames_ready: 0,
                gpu_frames_presented: 0,
                cpu_fallback_frames: 0,
                cpu_readback_frames: 0,
            })),
        }
    }

    /// Đăng ký pool handle đã được `DuplicateHandle` cho `player_id`.
    pub fn register_pool(
        &self,
        player_id: u64,
        metadata: SharedFrameMetadata,
        handles: Vec<std::os::windows::io::OwnedHandle>,
    ) {
        if let Ok(mut g) = self.inner.lock() {
            let count = handles.len();
            if !g.player_to_token.contains_key(&player_id) {
                let tok = g.next_token;
                g.next_token = g.next_token.wrapping_add(1).max(1);
                g.token_to_player.insert(tok, player_id);
                g.player_to_token.insert(player_id, tok);
            }
            g.pools.insert(
                player_id,
                GpuPoolState {
                    metadata,
                    handles: handles.into_iter().map(Arc::new).collect(),
                    ring: FrameSlotRing::new(count.max(1)),
                    latest_ready: None,
                    latest_presented: false,
                    superseded: Vec::new(),
                },
            );
        }
    }

    /// Ghi nhận một frame GPU mới sẵn sàng tại `slot_index` và trả về `gpu_token` 32-bit duy nhất.
    pub fn mark_frame_ready(
        &self,
        player_id: u64,
        slot_index: u8,
        generation: u64,
        width: u32,
        height: u32,
        pts_ms: u64,
    ) -> u32 {
        let Ok(mut g) = self.inner.lock() else {
            return 0;
        };
        g.gpu_frames_ready = g.gpu_frames_ready.saturating_add(1);
        let tok = if let Some(&existing) = g.player_to_token.get(&player_id) {
            existing
        } else {
            let t = g.next_token;
            g.next_token = g.next_token.wrapping_add(1).max(1);
            g.token_to_player.insert(t, player_id);
            g.player_to_token.insert(player_id, t);
            t
        };
        if let Some(pool) = g.pools.get_mut(&player_id) {
            if generation > pool.metadata.generation {
                pool.metadata.generation = generation;
                pool.ring.advance_generation(generation);
            }
            if let Some((old_slot, old_gen, _, _, _)) = pool.latest_ready {
                if !pool.latest_presented && old_slot != slot_index {
                    pool.superseded.push((old_slot, old_gen));
                }
            }
            pool.superseded.retain(|(s, _)| *s != slot_index);
            pool.latest_ready = Some((slot_index, generation, width, height, pts_ms));
            pool.latest_presented = false;
            if let Some(id) = pool.ring.acquire_for_decode(pts_ms) {
                let _ = pool.ring.mark_ready(id);
            }
        }
        tok
    }

    /// Lấy và xóa danh sách các slot bị ghi đè trước khi WebRender kịp đọc để trả key `1 -> 0`
    /// về lại Media Utility Producer (mailbox pattern, chống deadlock/timeout).
    pub fn drain_superseded_by_token(&self, gpu_token: u32) -> Vec<GpuReadyFrame> {
        let Ok(mut g) = self.inner.lock() else {
            return Vec::new();
        };
        let Some(&player_id) = g.token_to_player.get(&gpu_token) else {
            return Vec::new();
        };
        let Some(pool) = g.pools.get_mut(&player_id) else {
            return Vec::new();
        };
        let items = std::mem::take(&mut pool.superseded);
        items
            .into_iter()
            .filter_map(|(slot_idx, generation)| {
                let handle = pool.handles.get(slot_idx as usize)?.clone();
                let mut metadata = pool.metadata;
                metadata.generation = generation;
                Some(GpuReadyFrame {
                    player_id,
                    slot_index: slot_idx,
                    generation,
                    width: metadata.width,
                    height: metadata.height,
                    pts_ms: 0,
                    metadata,
                    handle,
                })
            })
            .collect()
    }

    /// Khóa slot frame GPU mới nhất theo `gpu_token` (an toàn trên mọi tiến trình con `-M`).
    pub fn acquire_latest_by_token(&self, gpu_token: u32) -> Option<GpuReadyFrame> {
        let player_id = {
            let g = self.inner.lock().ok()?;
            *g.token_to_player.get(&gpu_token)?
        };
        self.acquire_latest_for_present(player_id)
    }

    /// Ghi nhận 1 frame CPU `BGRA8` đi qua đường fallback readback.
    pub fn record_cpu_readback_frame(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.cpu_readback_frames = g.cpu_readback_frames.saturating_add(1);
        }
    }

    /// Ghi nhận 1 lần WebRender fallback sang CPU do lỗi interop / adapter / timeout.
    pub fn record_cpu_fallback(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.cpu_fallback_frames = g.cpu_fallback_frames.saturating_add(1);
        }
    }

    /// Khóa slot frame GPU mới nhất của `player_id` cho WebRender đọc (`InUse`).
    pub fn acquire_latest_for_present(&self, player_id: u64) -> Option<GpuReadyFrame> {
        let mut g = self.inner.lock().ok()?;
        let pool = g.pools.get_mut(&player_id)?;
        let (slot_idx, generation, width, height, pts_ms) = pool.latest_ready?;
        let handle = pool.handles.get(slot_idx as usize)?.clone();
        let mut metadata = pool.metadata;
        metadata.width = width;
        metadata.height = height;
        metadata.pts_ms = pts_ms;
        metadata.generation = generation;
        let _ = pool.ring.mark_in_use(slot_idx as usize);
        Some(GpuReadyFrame {
            player_id,
            slot_index: slot_idx,
            generation,
            width,
            height,
            pts_ms,
            metadata,
            handle,
        })
    }

    /// Nhả slot sau khi WebRender hoàn tất lấy mẫu (`unlock`) và tăng bộ đếm `gpu_frames_presented`.
    pub fn release_after_present(&self, player_id: u64, slot_index: u8, presented_ok: bool) {
        if let Ok(mut g) = self.inner.lock() {
            if presented_ok {
                g.gpu_frames_presented = g.gpu_frames_presented.saturating_add(1);
            }
            if let Some(pool) = g.pools.get_mut(&player_id) {
                if pool.latest_ready.is_some_and(|(s, ..)| s == slot_index) {
                    pool.latest_presented = true;
                }
                if !pool.ring.finish_present(slot_index as usize) {
                    pool.ring.release_retired(slot_index as usize);
                }
            }
        }
    }

    /// Xóa pool khi đóng player.
    pub fn remove_player(&self, player_id: u64) {
        if let Ok(mut g) = self.inner.lock() {
            g.pools.remove(&player_id);
            if let Some(tok) = g.player_to_token.remove(&player_id) {
                g.token_to_player.remove(&tok);
            }
        }
    }

    /// Xóa toàn bộ pool khi Media Utility crash hoặc idle recycle.
    pub fn clear_all(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.pools.clear();
            g.token_to_player.clear();
            g.player_to_token.clear();
        }
    }

    /// Số pool đang còn handle GPU sống trong Browser Process.
    pub fn active_pool_count(&self) -> usize {
        self.inner.lock().map_or(0, |g| g.pools.len())
    }

    /// Số slot hiện đang bị WebRender giữ (`InUse`).
    pub fn in_use_slot_count(&self) -> usize {
        self.inner.lock().map_or(0, |g| {
            g.pools
                .values()
                .map(|p| {
                    (0..p.handles.len())
                        .filter(|&i| {
                            p.ring
                                .state_of(i)
                                .is_some_and(|s| s == crate::limits::FrameLifecycleState::InUse)
                        })
                        .count()
                })
                .sum()
        })
    }

    /// Snapshot số liệu thực tế phục vụ log & kiểm thử.
    pub fn snapshot(&self) -> GpuFrameRegistrySnapshot {
        self.inner.lock().map_or_else(
            |_| GpuFrameRegistrySnapshot::default(),
            |g| {
                let in_use = g
                    .pools
                    .values()
                    .map(|p| {
                        (0..p.handles.len())
                            .filter(|&i| {
                                p.ring
                                    .state_of(i)
                                    .is_some_and(|s| s == crate::limits::FrameLifecycleState::InUse)
                            })
                            .count()
                    })
                    .sum();
                GpuFrameRegistrySnapshot {
                    active_pools: g.pools.len(),
                    in_use_slots: in_use,
                    gpu_frames_ready: g.gpu_frames_ready,
                    gpu_frames_presented: g.gpu_frames_presented,
                    cpu_fallback_frames: g.cpu_fallback_frames,
                    cpu_readback_frames: g.cpu_readback_frames,
                }
            },
        )
    }
}

const DEFAULT_IDLE_TTL: Duration = Duration::from_secs(15);
const SHUTDOWN_SEND_TIMEOUT: Duration = Duration::from_millis(250);
const SHUTDOWN_GRACEFUL_WAIT: Duration = Duration::from_secs(2);
const SHUTDOWN_IDLE_GRACEFUL_WAIT: Duration = Duration::from_millis(1500);
const SHUTDOWN_KILL_WAIT: Duration = Duration::from_millis(500);
const READER_JOIN_TIMEOUT: Duration = Duration::from_millis(500);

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
    /// Số lần Media Utility Process được thu hồi an toàn do rảnh quá `idle_ttl`.
    pub recycle_count: u64,
    /// Utility process private bytes (`0` when idle / not spawned).
    pub utility_private_bytes: u64,
    /// Utility process working set bytes (`0` when idle / not spawned).
    pub utility_working_set_bytes: u64,
}

struct LiveUtility {
    pid: u32,
    child: SandboxedMediaChild,
    writer: Option<PipeWriter>,
    reader_thread: Option<JoinHandle<()>>,
    disconnected: Arc<AtomicBool>,
}

#[derive(Default)]
struct MuteRegistry {
    /// Active broker `player_id`s owned by each client PID.
    pid_players: HashMap<u32, HashSet<u64>>,
    /// Reverse index from broker `player_id` to owning client PID.
    player_to_pid: HashMap<u64, u32>,
    /// Explicit per-PID mute overrides (takes precedence over `global_muted`).
    pid_mute_state: HashMap<u32, bool>,
    /// Default mute state applied to PIDs without an explicit override.
    global_muted: bool,
}

impl MuteRegistry {
    fn is_pid_muted(&self, pid: u32) -> bool {
        self.pid_mute_state
            .get(&pid)
            .copied()
            .unwrap_or(self.global_muted)
    }

    fn register_player(&mut self, pid: u32, player_id: u64) -> bool {
        self.pid_players.entry(pid).or_default().insert(player_id);
        self.player_to_pid.insert(player_id, pid);
        self.is_pid_muted(pid)
    }

    fn unregister_player(&mut self, player_id: u64) -> Option<u32> {
        let pid = self.player_to_pid.remove(&player_id)?;
        if let Some(set) = self.pid_players.get_mut(&pid) {
            set.remove(&player_id);
            if set.is_empty() {
                self.pid_players.remove(&pid);
            }
        }
        Some(pid)
    }

    fn set_pid_mute(&mut self, pid: u32, muted: bool) -> Vec<u64> {
        self.pid_mute_state.insert(pid, muted);
        self.pid_players
            .get(&pid)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default()
    }

    fn set_all_mute(&mut self, muted: bool) -> Vec<u64> {
        self.global_muted = muted;
        self.pid_mute_state.clear();
        self.player_to_pid.keys().copied().collect()
    }

    fn active_players_for_pid(&self, pid: u32) -> usize {
        self.pid_players.get(&pid).map_or(0, HashSet::len)
    }

    fn active_player_pids(&self) -> Vec<u32> {
        let mut pids: Vec<u32> = self.pid_players.keys().copied().collect();
        pids.sort_unstable();
        pids
    }

    fn clear_pid_mute(&mut self, pid: u32) {
        self.pid_mute_state.remove(&pid);
    }

    fn clear_pid_mute_if_idle(&mut self, pid: u32) {
        if !self.pid_players.contains_key(&pid) {
            self.pid_mute_state.remove(&pid);
        }
    }

    fn clear_active_players(&mut self) {
        self.pid_players.clear();
        self.player_to_pid.clear();
    }
}

struct BrokerInner {
    exe_path: PathBuf,
    limits: MediaLimits,
    live: Option<LiveUtility>,
    players: Arc<Mutex<HashMap<u64, SyncSender<MediaEvent>>>>,
    mute_registry: Arc<Mutex<MuteRegistry>>,
    caps_waiters: Arc<Mutex<Vec<mpsc::Sender<MediaCapabilities>>>>,
    self_sec_waiters: Arc<Mutex<Vec<mpsc::Sender<SelfSecurityReport>>>>,
    shared_frame_waiters: Arc<Mutex<Vec<mpsc::Sender<(u64, SharedFrameMetadata)>>>>,
    next_player_id: AtomicU64,
    spawn_count: u64,
    crash_count: Arc<AtomicU64>,
    recycle_count: Arc<AtomicU64>,
    pending_commands: Arc<AtomicU64>,
    idle_ttl: Duration,
    last_idle_since: Option<Instant>,
    watchdog_running: Arc<AtomicBool>,
    cached_caps: Arc<Mutex<Option<MediaCapabilities>>>,
    gpu_target: Option<(i64, bool)>,
    gpu_registry: GpuFrameRegistry,
    utility_proc_handle: Arc<Mutex<Option<(u32, usize)>>>,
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
                mute_registry: Arc::new(Mutex::new(MuteRegistry::default())),
                caps_waiters: Arc::new(Mutex::new(Vec::new())),
                self_sec_waiters: Arc::new(Mutex::new(Vec::new())),
                shared_frame_waiters: Arc::new(Mutex::new(Vec::new())),
                next_player_id: AtomicU64::new(1),
                spawn_count: 0,
                crash_count: Arc::new(AtomicU64::new(0)),
                recycle_count: Arc::new(AtomicU64::new(0)),
                pending_commands: Arc::new(AtomicU64::new(0)),
                idle_ttl: DEFAULT_IDLE_TTL,
                last_idle_since: None,
                watchdog_running: Arc::new(AtomicBool::new(false)),
                cached_caps: Arc::new(Mutex::new(None)),
                gpu_target: None,
                gpu_registry: GpuFrameRegistry::new(),
                utility_proc_handle: Arc::new(Mutex::new(None)),
            })),
        }
    }

    /// Trả về `GpuFrameRegistry` thuộc Browser Process (0 `unsafe`, không expose ra AppContainer).
    pub fn gpu_registry(&self) -> GpuFrameRegistry {
        self.inner
            .lock()
            .map_or_else(|_| GpuFrameRegistry::new(), |st| st.gpu_registry.clone())
    }

    /// Cấu hình GPU adapter LUID mục tiêu từ Browser Process để Media Utility giải mã `NV12`
    /// cùng adapter vật lý với `WindowRenderingContext`.
    pub fn configure_gpu_target(&self, adapter_luid: i64, enabled: bool) {
        let send_live = {
            let Ok(mut st) = self.inner.lock() else {
                return;
            };
            st.gpu_target = if enabled {
                Some((adapter_luid, true))
            } else {
                None
            };
            st.live.is_some()
        };
        if send_live {
            let _ = self.send_raw(MediaCommand::ConfigureGpuTarget {
                adapter_luid,
                enabled,
            });
        }
    }

    /// Cấu hình ngưỡng `idle_ttl` thu hồi Media Utility Process (mặc định `15s`).
    pub fn set_idle_ttl(&self, ttl: Duration) {
        if let Ok(mut st) = self.inner.lock() {
            st.idle_ttl = ttl;
            st.last_idle_since = None;
        }
    }

    /// Trả về `idle_ttl` hiện hành.
    pub fn idle_ttl(&self) -> Duration {
        self.inner.lock().map_or(DEFAULT_IDLE_TTL, |st| st.idle_ttl)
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
            recycle_count: st.recycle_count.load(Ordering::Relaxed),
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
        struct ProbeFileGuard(Option<PathBuf>);
        impl Drop for ProbeFileGuard {
            fn drop(&mut self) {
                if let Some(p) = self.0.take() {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
        let pid = std::process::id();
        let probe_path = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .map(|d| d.join(format!(".helix_read_probe_{pid}.tmp")));
        let _guard = ProbeFileGuard(probe_path.as_ref().and_then(|p| {
            std::fs::write(p, b"helix-read-probe")
                .ok()
                .map(|()| p.clone())
        }));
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
        self.send_raw(MediaCommand::SelfSecurityCheck { browser_pid: pid })?;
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
        let send_cmd = MediaCommand::CreatePlayer {
            player_id,
            seekable,
            enable_audio,
        };
        let send_res = match self.send_raw(send_cmd.clone()) {
            Ok(()) => Ok(()),
            Err(MediaError::Ipc(_)) => {
                // Cửa sổ đua TOCTOU khi pipe đóng ngay trước khi kernel báo `WAIT_OBJECT_0`:
                // đánh dấu `live` cũ là disconnected, respawn đúng 1 lần rồi gửi lại.
                if let Ok(st) = self.inner.lock() {
                    if let Some(ref live) = st.live {
                        live.disconnected.store(true, Ordering::Release);
                    }
                }
                self.ensure_started()?;
                self.send_raw(send_cmd)
            }
            Err(e) => Err(e),
        };
        if let Err(e) = send_res {
            let _ = self.destroy_player(player_id);
            return Err(e);
        }
        self.register_player_and_sync_mute(std::process::id(), player_id);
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
        let needs_reap = if let Some(ref mut live) = st.live {
            let still_alive = !live.disconnected.load(Ordering::Acquire)
                && matches!(live.child.try_wait(), Ok(None));
            if still_alive {
                return Ok(());
            }
            true
        } else {
            false
        };
        if needs_reap {
            // Pipe đã đóng (ví dụ D3D11/DXVA teardown đang diễn ra) hoặc process đã thoát:
            // đợi tiến trình kết thúc tối đa 2s, cưỡng bức kill nếu còn treo, rồi respawn sạch.
            if let Some(dead) = st.live.take() {
                reap_live_utility(dead, SHUTDOWN_GRACEFUL_WAIT, false);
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
                    let status = child.try_wait();
                    child.kill(1);
                    let _ = child.wait_timeout(Duration::from_millis(500));
                    return Err(MediaError::Ipc(format!("{e} (child_status={status:?})")));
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
        let gpu_registry = st.gpu_registry.clone();
        let utility_proc_handle = Arc::clone(&st.utility_proc_handle);
        let gpu_target_cfg = st.gpu_target;
        let limits = st.limits;

        if let Ok(mut ph) = utility_proc_handle.lock() {
            *ph = Some((pid, child.raw_process_handle().0 as usize));
        }

        // Re-apply Browser-chosen GPU adapter LUID immediately on spawn/respawn.
        if let Some((luid, enabled)) = gpu_target_cfg {
            let _ = write_command(
                &mut writer,
                &MediaCommand::ConfigureGpuTarget {
                    adapter_luid: luid,
                    enabled,
                },
            );
        }

        let disconnected = Arc::new(AtomicBool::new(false));
        let disconnected_rx = Arc::clone(&disconnected);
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
                    Some((gpu_registry, utility_proc_handle, gpu_target_cfg)),
                    Some(disconnected_rx),
                );
            })
            .map_err(|e| MediaError::Process(format!("spawn broker reader: {e}")))?;

        st.spawn_count += 1;
        st.last_idle_since = None;
        st.live = Some(LiveUtility {
            pid,
            child,
            writer: Some(writer),
            reader_thread: Some(rt),
            disconnected,
        });
        let should_spawn_wd = !st.watchdog_running.swap(true, Ordering::AcqRel);
        let wd_inner = Arc::clone(&self.inner);
        let wd_flag = Arc::clone(&st.watchdog_running);
        drop(st);
        if should_spawn_wd {
            let _ = thread::Builder::new()
                .name(String::from("helix-media-idle-wd"))
                .spawn(move || idle_watchdog_loop(wd_inner, wd_flag));
        }
        Ok(())
    }

    /// Sends a validated command to the live Media Utility Process.
    pub fn send_raw(&self, cmd: MediaCommand) -> Result<(), MediaError> {
        let pending = {
            let st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
            Arc::clone(&st.pending_commands)
        };
        struct PendingGuard(Arc<AtomicU64>);
        impl Drop for PendingGuard {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::AcqRel);
            }
        }
        pending.fetch_add(1, Ordering::AcqRel);
        let _guard = PendingGuard(pending);

        let mut st = self
            .inner
            .lock()
            .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
        st.last_idle_since = None;
        let Some(ref mut live) = st.live else {
            return Err(MediaError::Process(String::from(
                "media utility process not running",
            )));
        };
        let Some(ref mut writer) = live.writer else {
            return Err(MediaError::Process(String::from(
                "media utility command pipe closed",
            )));
        };
        write_command(writer, &cmd)
    }

    /// Sets the mute state for all active and future media players belonging to `pid`.
    ///
    /// Returns the number of currently active players to which `SetMute` was sent. If the media
    /// utility process is not currently running, records the preference without spawning it and
    /// returns `Ok(0)`.
    ///
    /// # Errors
    ///
    /// Returns [`MediaError`] if the broker mutex is poisoned or sending `SetMute` over IPC fails.
    pub fn set_session_mute_by_pid(&self, pid: u32, muted: bool) -> Result<usize, MediaError> {
        let (mute_reg, is_live) = {
            let st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
            (Arc::clone(&st.mute_registry), st.live.is_some())
        };
        let targets = {
            let mut reg = mute_reg
                .lock()
                .map_err(|_| MediaError::Process(String::from("mute registry mutex poisoned")))?;
            reg.set_pid_mute(pid, muted)
        };
        if !is_live || targets.is_empty() {
            return Ok(0);
        }
        let mut sent = 0_usize;
        for player_id in targets {
            self.send_raw(MediaCommand::SetMute { player_id, muted })?;
            sent += 1;
        }
        Ok(sent)
    }

    /// Sets the global mute state across all active and future media players.
    ///
    /// Clears any per-PID mute overrides and sends `SetMute` to every active player when the
    /// utility process is live. Returns the number of players updated over IPC.
    ///
    /// # Errors
    ///
    /// Returns [`MediaError`] if the broker mutex is poisoned or sending `SetMute` over IPC fails.
    pub fn set_all_mute(&self, muted: bool) -> Result<usize, MediaError> {
        let (mute_reg, is_live) = {
            let st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
            (Arc::clone(&st.mute_registry), st.live.is_some())
        };
        let targets = {
            let mut reg = mute_reg
                .lock()
                .map_err(|_| MediaError::Process(String::from("mute registry mutex poisoned")))?;
            reg.set_all_mute(muted)
        };
        if !is_live || targets.is_empty() {
            return Ok(0);
        }
        let mut sent = 0_usize;
        for player_id in targets {
            self.send_raw(MediaCommand::SetMute { player_id, muted })?;
            sent += 1;
        }
        Ok(sent)
    }

    /// Returns the number of currently active media players owned by client `pid`.
    pub fn active_players_for_pid(&self, pid: u32) -> usize {
        self.inner
            .lock()
            .ok()
            .and_then(|st| {
                st.mute_registry
                    .lock()
                    .ok()
                    .map(|reg| reg.active_players_for_pid(pid))
            })
            .unwrap_or(0)
    }

    /// Returns `true` if `pid` is currently muted (via per-PID override or global mute).
    pub fn is_pid_muted(&self, pid: u32) -> bool {
        self.inner
            .lock()
            .ok()
            .and_then(|st| st.mute_registry.lock().ok().map(|reg| reg.is_pid_muted(pid)))
            .unwrap_or(false)
    }

    /// Returns `true` if global mute is currently enabled.
    pub fn is_global_muted(&self) -> bool {
        self.inner
            .lock()
            .ok()
            .and_then(|st| st.mute_registry.lock().ok().map(|reg| reg.global_muted))
            .unwrap_or(false)
    }

    /// Returns a sorted list of client PIDs that currently own at least one active player.
    pub fn active_player_pids(&self) -> Vec<u32> {
        self.inner
            .lock()
            .ok()
            .and_then(|st| {
                st.mute_registry
                    .lock()
                    .ok()
                    .map(|reg| reg.active_player_pids())
            })
            .unwrap_or_default()
    }

    /// Clears any explicit per-PID mute override for `pid` (falling back to global mute state).
    pub fn clear_pid_mute(&self, pid: u32) {
        if let Ok(st) = self.inner.lock() {
            if let Ok(mut reg) = st.mute_registry.lock() {
                reg.clear_pid_mute(pid);
            }
        }
    }

    fn clear_pid_mute_if_idle(&self, pid: u32) {
        if let Ok(st) = self.inner.lock() {
            if let Ok(mut reg) = st.mute_registry.lock() {
                reg.clear_pid_mute_if_idle(pid);
            }
        }
    }

    fn register_player_and_sync_mute(&self, owner_pid: u32, player_id: u64) {
        self.register_player_and_sync_mute_with(owner_pid, player_id, |cmd| self.send_raw(cmd));
    }

    fn register_player_and_sync_mute_with<F>(
        &self,
        owner_pid: u32,
        player_id: u64,
        mut send_fn: F,
    ) where
        F: FnMut(MediaCommand) -> Result<(), MediaError>,
    {
        let should_mute = self
            .inner
            .lock()
            .ok()
            .and_then(|st| {
                st.mute_registry
                    .lock()
                    .ok()
                    .map(|mut reg| reg.register_player(owner_pid, player_id))
            })
            .unwrap_or(false);
        if should_mute {
            let _ = send_fn(MediaCommand::SetMute {
                player_id,
                muted: true,
            });
        }
    }

    fn destroy_player(&self, player_id: u64) -> Result<(), MediaError> {
        let (players, mute_reg, reg) = {
            let st = self
                .inner
                .lock()
                .map_err(|_| MediaError::Process(String::from("broker mutex poisoned")))?;
            (
                Arc::clone(&st.players),
                Arc::clone(&st.mute_registry),
                st.gpu_registry.clone(),
            )
        };
        reg.remove_player(player_id);
        if let Ok(mut mreg) = mute_reg.lock() {
            let _ = mreg.unregister_player(player_id);
        }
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
            st.last_idle_since = None;
            st.gpu_registry.clear_all();
            if let Ok(mut mreg) = st.mute_registry.lock() {
                mreg.clear_active_players();
            }
            if let Ok(mut ph) = st.utility_proc_handle.lock() {
                *ph = None;
            }
            st.live.take()
        };
        if let Some(live) = live_opt {
            reap_live_utility(live, SHUTDOWN_GRACEFUL_WAIT, true);
        }
    }
}

fn send_shutdown_bounded(mut writer: PipeWriter, timeout: Duration) -> bool {
    let (tx, rx) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name(String::from("helix-media-shutdown-tx"))
        .spawn(move || {
            let ok = write_command(&mut writer, &MediaCommand::Shutdown).is_ok();
            let _ = tx.send(ok);
        });
    if spawned.is_err() {
        return false;
    }
    rx.recv_timeout(timeout).unwrap_or(false)
}

fn join_thread_bounded(handle: JoinHandle<()>, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while !handle.is_finished() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let _ = handle.join();
    true
}

fn reap_live_utility(mut live: LiveUtility, graceful_wait: Duration, send_graceful_shutdown: bool) {
    let writer_opt = live.writer.take();
    let is_alive =
        !live.disconnected.load(Ordering::Acquire) && matches!(live.child.try_wait(), Ok(None));
    let mut sent_ok = false;
    if send_graceful_shutdown && is_alive {
        if let Some(writer) = writer_opt {
            sent_ok = send_shutdown_bounded(writer, SHUTDOWN_SEND_TIMEOUT);
        }
    } else {
        drop(writer_opt);
    }

    if sent_ok {
        if !live.child.wait_timeout(graceful_wait) {
            live.child.kill(1);
            let _ = live.child.wait_timeout(SHUTDOWN_KILL_WAIT);
        }
    } else if matches!(live.child.try_wait(), Ok(None)) {
        if !graceful_wait.is_zero() && !send_graceful_shutdown {
            // Disconnected pipe while child is tearing down D3D/DXVA: allow brief graceful exit first.
            if !live.child.wait_timeout(graceful_wait) {
                live.child.kill(1);
                let _ = live.child.wait_timeout(SHUTDOWN_KILL_WAIT);
            }
        } else {
            live.child.kill(1);
            let _ = live.child.wait_timeout(SHUTDOWN_KILL_WAIT);
        }
    }
    if let Some(rt) = live.reader_thread.take() {
        let _ = join_thread_bounded(rt, READER_JOIN_TIMEOUT);
    }
}

fn all_idle_invariants_hold(st: &BrokerInner) -> bool {
    let no_players = st.players.lock().is_ok_and(|m| m.is_empty());
    let no_pending = st.pending_commands.load(Ordering::Acquire) == 0;
    let no_pools = st.gpu_registry.active_pool_count() == 0;
    let no_in_use_slots = st.gpu_registry.in_use_slot_count() == 0;
    let no_waiters = st.caps_waiters.lock().is_ok_and(|v| v.is_empty())
        && st.self_sec_waiters.lock().is_ok_and(|v| v.is_empty())
        && st.shared_frame_waiters.lock().is_ok_and(|v| v.is_empty());
    no_players && no_pending && no_pools && no_in_use_slots && no_waiters
}

fn idle_watchdog_loop(inner: Arc<Mutex<BrokerInner>>, running_flag: Arc<AtomicBool>) {
    loop {
        let sleep_dur = {
            let Ok(st) = inner.lock() else {
                break;
            };
            if st.live.is_none() {
                break;
            }
            (st.idle_ttl / 4).clamp(Duration::from_millis(50), Duration::from_millis(500))
        };
        thread::sleep(sleep_dur);

        let recycle_live = {
            let Ok(mut st) = inner.lock() else {
                break;
            };
            if st.live.is_none() {
                break;
            }
            if all_idle_invariants_hold(&st) {
                let since = *st.last_idle_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= st.idle_ttl && all_idle_invariants_hold(&st) {
                    st.last_idle_since = None;
                    st.gpu_registry.clear_all();
                    if let Ok(mut ph) = st.utility_proc_handle.lock() {
                        *ph = None;
                    }
                    st.recycle_count.fetch_add(1, Ordering::Relaxed);
                    st.live.take()
                } else {
                    None
                }
            } else {
                st.last_idle_since = None;
                None
            }
        };

        if let Some(live) = recycle_live {
            reap_live_utility(live, SHUTDOWN_IDLE_GRACEFUL_WAIT, true);
            break;
        }
    }
    running_flag.store(false, Ordering::Release);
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
        Self::connect_verified(pipe_name, token_hex, None)
    }

    /// Connects and authenticates while optionally pinning `expected_server_pid` against pipe squatting.
    pub fn connect_verified(
        pipe_name: &str,
        token_hex: &str,
        expected_server_pid: Option<u32>,
    ) -> Result<Self, MediaError> {
        let token = decode_token_hex(token_hex)?;
        let (mut writer, mut reader) =
            connect_dual_pipe_verified(pipe_name, Duration::from_secs(5), expected_server_pid)?;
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
                broker_reader_loop(
                    &mut reader,
                    limits,
                    &p_c,
                    &cw_c,
                    &sw_c,
                    &sf_c,
                    &cc_c,
                    &cr_c,
                    None,
                    None,
                )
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
    let Ok((mut reader, evt_writer, client_pid)) = server.accept() else {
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

    let mut forwarders: HashMap<u64, (u64, Arc<AtomicU64>)> = HashMap::new();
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
                player_id: local_id,
                seekable,
                enable_audio,
            } => {
                if forwarders.len() >= MAX_RENDERER_BRIDGE_PLAYERS
                    || forwarders.contains_key(&local_id)
                {
                    let msg = if forwarders.contains_key(&local_id) {
                        "duplicate player_id on renderer bridge session"
                    } else {
                        "renderer bridge player limit reached"
                    };
                    if let Ok(mut w) = writer.lock() {
                        let _ = write_event(
                            &mut *w,
                            &MediaEvent::Error {
                                player_id: local_id,
                                message: String::from(msg),
                            },
                        );
                    }
                    continue;
                }
                let res = broker.ensure_started().and_then(|()| {
                    let st = broker
                        .inner
                        .lock()
                        .map_err(|_| MediaError::Process(String::from("broker poisoned")))?;
                    // Always allocate a broker-owned unique player_id so separate renderer
                    // sessions can NEVER collide with or hijack each other's event channel.
                    let broker_id = st.next_player_id.fetch_add(1, Ordering::Relaxed);
                    let (tx, rx) = mpsc::sync_channel(PLAYER_EVENT_QUEUE_BOUND);
                    {
                        let mut map = st.players.lock().map_err(|_| {
                            MediaError::Process(String::from("players map poisoned"))
                        })?;
                        if map.contains_key(&broker_id) {
                            return Err(MediaError::Ipc(String::from(
                                "broker player_id collision",
                            )));
                        }
                        map.insert(broker_id, tx);
                    }
                    let players_arc = Arc::clone(&st.players);
                    drop(st);
                    if let Err(err) = broker.send_raw(MediaCommand::CreatePlayer {
                        player_id: broker_id,
                        seekable,
                        enable_audio,
                    }) {
                        if let Ok(mut map) = players_arc.lock() {
                            map.remove(&broker_id);
                        }
                        return Err(err);
                    }
                    broker.register_player_and_sync_mute(client_pid, broker_id);
                    Ok((broker_id, rx))
                });
                match res {
                    Ok((broker_id, rx)) => {
                        let alive = Arc::new(AtomicU64::new(1));
                        forwarders.insert(local_id, (broker_id, Arc::clone(&alive)));
                        let w_c = Arc::clone(&writer);
                        let _ = thread::Builder::new()
                            .name(format!("helix-media-fwd-{broker_id}"))
                            .spawn(move || {
                                while alive.load(Ordering::Acquire) == 1 {
                                    match rx.recv_timeout(Duration::from_millis(100)) {
                                        Ok(mut ev) => {
                                            // TUYỆT ĐỐI không gửi raw DXGI handle sang Renderer AppContainer!
                                            if matches!(
                                                ev,
                                                MediaEvent::GpuSurfacePoolReady { .. }
                                                    | MediaEvent::SharedFrameExported { .. }
                                            ) {
                                                continue;
                                            }
                                            rewrite_event_player_id(&mut ev, local_id);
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
                                    player_id: local_id,
                                    message: e.to_string(),
                                },
                            );
                        }
                    }
                }
            }
            MediaCommand::DestroyPlayer {
                player_id: local_id,
            } => {
                if let Some((broker_id, a)) = forwarders.remove(&local_id) {
                    a.store(0, Ordering::Release);
                    let _ = broker.destroy_player(broker_id);
                } else if let Ok(mut w) = writer.lock() {
                    let _ = write_event(
                        &mut *w,
                        &MediaEvent::Error {
                            player_id: local_id,
                            message: String::from(
                                "unauthorized DestroyPlayer for unowned player_id",
                            ),
                        },
                    );
                }
            }
            MediaCommand::ExportSharedTestFrame { .. }
            | MediaCommand::SelfSecurityCheck { .. }
            | MediaCommand::ConfigureGpuTarget { .. } => {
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
            mut other => {
                let owner_id = match &other {
                    MediaCommand::SetInputSize { player_id, .. }
                    | MediaCommand::PushData { player_id, .. }
                    | MediaCommand::EndOfStream { player_id }
                    | MediaCommand::Play { player_id }
                    | MediaCommand::Pause { player_id }
                    | MediaCommand::Seek { player_id, .. }
                    | MediaCommand::Stop { player_id }
                    | MediaCommand::SetVolume { player_id, .. }
                    | MediaCommand::SetMute { player_id, .. } => Some(*player_id),
                    _ => None,
                };
                if let Some(local_id) = owner_id {
                    let Some(&(broker_id, _)) = forwarders.get(&local_id) else {
                        if let Ok(mut w) = writer.lock() {
                            let _ = write_event(
                                &mut *w,
                                &MediaEvent::Error {
                                    player_id: local_id,
                                    message: String::from(
                                        "unauthorized media command for unowned player_id",
                                    ),
                                },
                            );
                        }
                        continue;
                    };
                    rewrite_command_player_id(&mut other, broker_id);
                }
                let _ = broker.send_raw(other);
            }
        }
    }
    for (_local_id, (broker_id, a)) in forwarders.drain() {
        a.store(0, Ordering::Release);
        let _ = broker.destroy_player(broker_id);
    }
    broker.clear_pid_mute_if_idle(client_pid);
}

fn rewrite_command_player_id(cmd: &mut MediaCommand, new_id: u64) {
    match cmd {
        MediaCommand::CreatePlayer { player_id, .. }
        | MediaCommand::SetInputSize { player_id, .. }
        | MediaCommand::PushData { player_id, .. }
        | MediaCommand::EndOfStream { player_id }
        | MediaCommand::Play { player_id }
        | MediaCommand::Pause { player_id }
        | MediaCommand::Seek { player_id, .. }
        | MediaCommand::Stop { player_id }
        | MediaCommand::SetVolume { player_id, .. }
        | MediaCommand::SetMute { player_id, .. }
        | MediaCommand::DestroyPlayer { player_id } => *player_id = new_id,
        MediaCommand::AuthHello { .. }
        | MediaCommand::QueryCapabilities
        | MediaCommand::SelfSecurityCheck { .. }
        | MediaCommand::ExportSharedTestFrame { .. }
        | MediaCommand::ConfigureGpuTarget { .. }
        | MediaCommand::Shutdown => {}
    }
}

fn rewrite_event_player_id(ev: &mut MediaEvent, new_id: u64) {
    match ev {
        MediaEvent::PlayerCreated { player_id }
        | MediaEvent::PlayerDestroyed { player_id }
        | MediaEvent::Metadata { player_id, .. }
        | MediaEvent::VideoFrame { player_id, .. }
        | MediaEvent::GpuFrameReady { player_id, .. }
        | MediaEvent::GpuSurfacePoolReady { player_id, .. }
        | MediaEvent::Position { player_id, .. }
        | MediaEvent::StateChanged { player_id, .. }
        | MediaEvent::SeekDone { player_id, .. }
        | MediaEvent::EndOfStream { player_id }
        | MediaEvent::NeedData { player_id }
        | MediaEvent::EnoughData { player_id }
        | MediaEvent::Error { player_id, .. } => *player_id = new_id,
        MediaEvent::Metrics(m) => m.player_id = new_id,
        MediaEvent::AuthAck { .. }
        | MediaEvent::Capabilities(_)
        | MediaEvent::SelfSecurityReport(_)
        | MediaEvent::SharedFrameExported { .. }
        | MediaEvent::ShutdownAck => {}
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn broker_reader_loop(
    reader: &mut PipeReader,
    limits: MediaLimits,
    players: &Arc<Mutex<HashMap<u64, SyncSender<MediaEvent>>>>,
    caps_waiters: &Arc<Mutex<Vec<mpsc::Sender<MediaCapabilities>>>>,
    self_sec_waiters: &Arc<Mutex<Vec<mpsc::Sender<SelfSecurityReport>>>>,
    shared_frame_waiters: &Arc<Mutex<Vec<mpsc::Sender<(u64, SharedFrameMetadata)>>>>,
    cached_caps: &Arc<Mutex<Option<MediaCapabilities>>>,
    crash_count: &Arc<AtomicU64>,
    gpu_ctx: Option<(
        GpuFrameRegistry,
        Arc<Mutex<Option<(u32, usize)>>>,
        Option<(i64, bool)>,
    )>,
    disconnected: Option<Arc<AtomicBool>>,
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
            MediaEvent::GpuSurfacePoolReady {
                player_id,
                metadata,
                handles_in_utility,
            } => {
                // Nhân bản NT handle chỉ trong Browser Process và kiểm tra khớp adapter_luid.
                if let Some((ref reg, ref proc_h_arc, target_cfg)) = gpu_ctx {
                    let expected_luid = target_cfg.map_or(metadata.adapter_luid, |(l, _)| l);
                    let raw_proc_opt = proc_h_arc.lock().ok().and_then(|g| g.map(|(_pid, h)| h));
                    if let Some(raw_proc) = raw_proc_opt {
                        let src_proc =
                            windows::Win32::Foundation::HANDLE(raw_proc as *mut std::ffi::c_void);
                        let mut duped = Vec::with_capacity(handles_in_utility.len());
                        let mut ok = !handles_in_utility.is_empty();
                        for rh in handles_in_utility {
                            match duplicate_shared_handle_from_process(
                                src_proc,
                                rh,
                                expected_luid,
                                &metadata,
                            ) {
                                Ok(owned) => duped.push(owned),
                                Err(err) => {
                                    eprintln!("HELIX_GPU_POOL_REJECT player={player_id}: {err}");
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        if ok {
                            reg.register_pool(player_id, metadata, duped);
                        } else {
                            reg.record_cpu_fallback();
                        }
                    }
                }
            }
            mut other => {
                if let Some((ref reg, _, _)) = gpu_ctx {
                    match &mut other {
                        MediaEvent::GpuFrameReady {
                            player_id,
                            gpu_token,
                            slot_index,
                            generation,
                            width,
                            height,
                            pts_ms,
                        } => {
                            *gpu_token = reg.mark_frame_ready(
                                *player_id,
                                *slot_index,
                                *generation,
                                *width,
                                *height,
                                *pts_ms,
                            );
                        }
                        MediaEvent::VideoFrame { .. } => {
                            reg.record_cpu_readback_frame();
                        }
                        _ => {}
                    }
                }
                let target = match &other {
                    MediaEvent::PlayerCreated { player_id }
                    | MediaEvent::PlayerDestroyed { player_id }
                    | MediaEvent::Metadata { player_id, .. }
                    | MediaEvent::VideoFrame { player_id, .. }
                    | MediaEvent::GpuFrameReady { player_id, .. }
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
                    | MediaEvent::GpuSurfacePoolReady { .. }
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

    if let Some((ref reg, ref proc_h_arc, _)) = gpu_ctx {
        reg.clear_all();
        if let Ok(mut ph) = proc_h_arc.lock() {
            *ph = None;
        }
    }
    if let Some(ref disc) = disconnected {
        disc.store(true, Ordering::Release);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_thread_bounded_returns_true_when_thread_exits_in_time() {
        let handle = thread::spawn(|| {});
        assert!(join_thread_bounded(handle, Duration::from_millis(500)));
    }

    #[test]
    fn join_thread_bounded_stops_waiting_after_timeout() {
        let (done_tx, done_rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let _ = done_rx.recv_timeout(Duration::from_secs(2));
        });
        let start = Instant::now();
        let joined = join_thread_bounded(handle, Duration::from_millis(80));
        let elapsed = start.elapsed();
        let _ = done_tx.send(());
        assert!(
            !joined,
            "expected bounded timeout when thread is still blocked"
        );
        assert!(
            elapsed < Duration::from_millis(500),
            "bounded join exceeded timeout guard: {elapsed:?}"
        );
    }

    #[test]
    fn idle_broker_shutdown_is_bounded_and_idempotent() {
        let broker = MediaBroker::new(PathBuf::from("helix-servo-nonexistent.exe"));
        let start = Instant::now();
        broker.shutdown();
        broker.shutdown();
        let elapsed = start.elapsed();
        assert!(!broker.stats().running);
        assert!(elapsed < Duration::from_millis(200));
    }

    #[test]
    fn renderer_bridge_rejects_unowned_destroy_and_privileged_commands() {
        let broker = MediaBroker::new(PathBuf::from("helix-servo-nonexistent.exe"));
        let pipe = unique_local_pipe_name("media-bridge-test");
        let token = generate_auth_token().expect("auth token");
        let tok = encode_token_hex(&token);
        let server = DualPipeServer::create(&pipe, None).expect("create test bridge server");
        let b_srv = broker.clone();
        let srv_thread = thread::spawn(move || {
            run_renderer_bridge_session(server, token, b_srv);
        });
        let client = MediaBridgeClient::connect_verified(&pipe, &tok, Some(std::process::id()))
            .expect("connect verified bridge");
        // Unowned DestroyPlayer must be rejected without crashing.
        client
            .send_raw(MediaCommand::DestroyPlayer { player_id: 42 })
            .expect("send unowned destroy");
        // Privileged SelfSecurityCheck must be rejected.
        client
            .send_raw(MediaCommand::SelfSecurityCheck {
                browser_pid: std::process::id(),
            })
            .expect("send privileged command");
        // CreatePlayer on nonexistent utility must return Error and roll back players map cleanly.
        let (id1, rx1) = client.create_player(false, false).expect("create p1");
        let ev = rx1
            .recv_timeout(Duration::from_secs(2))
            .expect("error event for missing utility");
        assert!(
            matches!(ev, MediaEvent::Error { player_id, .. } if player_id == id1),
            "expected MediaEvent::Error for local id {id1}, got {ev:?}"
        );
        let map_empty = broker
            .inner
            .lock()
            .ok()
            .and_then(|st| st.players.lock().ok().map(|m| m.is_empty()))
            .unwrap_or(false);
        assert!(
            map_empty,
            "players map must not leak entries on CreatePlayer failure"
        );
        drop(client);
        assert!(join_thread_bounded(srv_thread, Duration::from_secs(2)));
    }

    #[test]
    fn rewrite_helpers_remap_command_and_event_player_ids() {
        let mut cmd = MediaCommand::Play { player_id: 7 };
        rewrite_command_player_id(&mut cmd, 999);
        assert!(matches!(cmd, MediaCommand::Play { player_id: 999 }));

        let mut ev = MediaEvent::PlayerCreated { player_id: 999 };
        rewrite_event_player_id(&mut ev, 7);
        assert!(matches!(ev, MediaEvent::PlayerCreated { player_id: 7 }));
    }

    #[test]
    fn mute_registry_tracks_per_pid_global_and_cleanup() {
        let mut reg = MuteRegistry::default();
        assert!(!reg.is_pid_muted(100));
        assert_eq!(reg.active_players_for_pid(100), 0);

        // Pre-mute PID 100 before any player exists; newly registered player inherits mute.
        assert!(reg.set_pid_mute(100, true).is_empty());
        assert!(reg.is_pid_muted(100));
        assert!(!reg.is_pid_muted(200));

        assert!(reg.register_player(100, 1));
        assert!(!reg.register_player(200, 2));
        assert_eq!(reg.active_players_for_pid(100), 1);
        assert_eq!(reg.active_player_pids(), vec![100, 200]);

        // Unmuting PID 100 targets only player 1.
        assert_eq!(reg.set_pid_mute(100, false), vec![1]);
        assert!(!reg.is_pid_muted(100));

        // Global mute overrides per-PID states and targets all active players.
        let mut all = reg.set_all_mute(true);
        all.sort_unstable();
        assert_eq!(all, vec![1, 2]);
        assert!(reg.is_pid_muted(100));
        assert!(reg.is_pid_muted(300));
        assert!(reg.register_player(300, 3));

        // Per-PID unmute overrides global mute for that PID only.
        assert_eq!(reg.set_pid_mute(200, false), vec![2]);
        assert!(!reg.is_pid_muted(200));
        assert!(reg.is_pid_muted(100));

        // Removing the last player for PID 100 cleans up pid_players entry.
        assert_eq!(reg.unregister_player(1), Some(100));
        assert_eq!(reg.active_players_for_pid(100), 0);
        assert_eq!(reg.active_player_pids(), vec![200, 300]);
        reg.clear_pid_mute_if_idle(100);
        assert_eq!(reg.unregister_player(2), Some(200));
        assert_eq!(reg.unregister_player(3), Some(300));
        assert!(reg.active_player_pids().is_empty());
    }

    #[test]
    fn broker_pid_mute_idle_does_not_spawn_and_propagates_init_mute_over_pipe() {
        let broker = MediaBroker::new(PathBuf::from("helix-servo-nonexistent.exe"));
        assert_eq!(broker.set_session_mute_by_pid(4242, true).expect("mute idle pid"), 0);
        assert!(broker.is_pid_muted(4242));
        assert!(!broker.is_pid_muted(4243));
        assert!(!broker.stats().running);
        assert_eq!(broker.active_players_for_pid(4242), 0);

        // Attach a loopback DualPipe pair to verify real SetMute IPC command propagation
        // when a new player is registered under an already-muted PID.
        let pipe = unique_local_pipe_name("media-mute-test");
        let server = DualPipeServer::create(&pipe, None).expect("create loopback server");
        let accept_thread = thread::spawn(move || server.accept().expect("accept loopback"));
        let (mut writer, _evt_reader) =
            connect_dual_pipe_verified(&pipe, Duration::from_secs(2), Some(std::process::id()))
                .expect("connect loopback");
        let (mut cmd_reader, _evt_writer, _client_pid) =
            accept_thread.join().expect("join accept");

        // Unmuted PID 4243 must not emit SetMute.
        broker.register_player_and_sync_mute_with(4243, 10, |cmd| write_command(&mut writer, &cmd));
        assert_eq!(broker.active_players_for_pid(4243), 1);

        // Already-muted PID 4242 must immediately emit SetMute { player_id: 11, muted: true }.
        broker.register_player_and_sync_mute_with(4242, 11, |cmd| write_command(&mut writer, &cmd));
        assert_eq!(broker.active_players_for_pid(4242), 1);
        let emitted = read_command(&mut cmd_reader).expect("read propagated SetMute");
        assert!(
            matches!(emitted, MediaCommand::SetMute { player_id: 11, muted: true }),
            "expected init SetMute for player 11, got {emitted:?}"
        );

        let _ = broker.destroy_player(10);
        let _ = broker.destroy_player(11);
        assert_eq!(broker.active_players_for_pid(4242), 0);
        assert_eq!(broker.active_players_for_pid(4243), 0);
        drop(writer);
        drop(cmd_reader);

        broker.clear_pid_mute(4242);
        assert!(!broker.is_pid_muted(4242));
        assert_eq!(broker.set_all_mute(true).expect("global mute idle"), 0);
        assert!(broker.is_global_muted());
        assert!(broker.is_pid_muted(9999));
        assert_eq!(broker.set_all_mute(false).expect("global unmute idle"), 0);
        assert!(!broker.is_global_muted());
        assert!(!broker.is_pid_muted(9999));
    }
}
