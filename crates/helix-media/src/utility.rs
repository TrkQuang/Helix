//! Isolated Media Utility Process (`helix-servo.exe --media-process <pipe> <token>`).
//!
//! Enforces strict authentication, self-hardening (`StrictHandle`, `NoChildProc`),
//! `MFSTARTUP_NOSOCKET`, bounded in-memory `IMFByteStream`, bounded player count,
//! dedicated-thread WASAPI audio output, and clean resource teardown on exit or disconnect.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use helix_sandbox::apply_renderer_self_hardening;

use crate::clock::{AvSyncClock, SyncDecision, LATE_DROP_THRESHOLD_MS};
use crate::error::MediaError;
use crate::limits::{MediaLimits, MAX_STREAM_BUFFER_BYTES};
use crate::pipe::{DualPipeServer, PipeReader, PipeWriter};
use crate::protocol::{
    constant_time_eq_token, decode_token_hex, read_command, write_event,
    write_video_frame_borrowed, MediaCommand, MediaEvent, MediaPlaybackState, MediaPlayerMetrics,
    PROTOCOL_VERSION,
};
use crate::wasapi::WasapiAudioOutput;
use crate::wmf::d3d11::D3d11VideoContext;
use crate::wmf::decoder::{PacedVideoFrame, WmfSourceDecoder};
use crate::wmf::memory_stream::MemoryStreamHandle;
use crate::wmf::probe::probe_host_codecs;
use crate::wmf::shared_texture::{
    SharedGpuSurface, SharedPixelFormat, VideoColorSpace, VideoNominalRange,
};
use crate::wmf::MfGuard;

enum WorkerCtrl {
    Play,
    Pause,
    Seek(f64),
    SetVolume(f64),
    SetMute(bool),
    Stop,
}

struct UtilityPlayer {
    stream: MemoryStreamHandle,
    ctrl_tx: Option<Sender<WorkerCtrl>>,
    worker: Option<JoinHandle<()>>,
    enable_audio: bool,
    eof_received: bool,
    volume: f64,
    muted: bool,
    started: bool,
}

impl UtilityPlayer {
    fn ensure_worker_started(
        &mut self,
        player_id: u64,
        out: &Arc<Mutex<PipeWriter>>,
        limits: MediaLimits,
        shared_d3d: Option<Arc<D3d11VideoContext>>,
        low_memory_mode: bool,
        gpu_target_luid: Option<i64>,
    ) {
        if self.started {
            return;
        }
        self.started = true;
        let (tx, rx) = mpsc::channel();
        self.ctrl_tx = Some(tx);
        let stream = self.stream.clone();
        let out_c = Arc::clone(out);
        let enable_audio = self.enable_audio;
        let init_vol = self.volume;
        let init_mute = self.muted;
        let join = thread::Builder::new()
            .name(format!("helix-media-p{player_id}"))
            .spawn(move || {
                player_worker_main(
                    player_id,
                    stream,
                    rx,
                    out_c,
                    limits,
                    enable_audio,
                    init_vol,
                    init_mute,
                    shared_d3d,
                    low_memory_mode,
                    gpu_target_luid,
                );
            });
        if let Ok(h) = join {
            self.worker = Some(h);
        }
    }

    fn shutdown(&mut self) {
        self.stream.abort();
        if let Some(ref tx) = self.ctrl_tx {
            let _ = tx.send(WorkerCtrl::Stop);
        }
        if let Some(j) = self.worker.take() {
            let _ = j.join();
        }
        self.ctrl_tx = None;
    }
}

impl Drop for UtilityPlayer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Entry point executed when `helix-servo.exe` is invoked with `--media-process <pipe> <token>`.
pub fn run_media_utility_process(pipe_name: &str, token_hex: &str) -> Result<(), MediaError> {
    // Apply OS process mitigations (StrictHandle, NoChildProc, DEP/ASLR) immediately.
    let _mitigations = apply_renderer_self_hardening();

    let expected_token = decode_token_hex(token_hex)?;
    let limits = MediaLimits::default();
    let server = DualPipeServer::create(pipe_name, None)?;
    let (mut reader, evt_writer, _client_pid) = server.accept()?;
    let writer = Arc::new(Mutex::new(evt_writer));

    // Mandatory constant-time authentication handshake before any media command runs.
    let first_cmd = read_command(&mut reader)?;
    match first_cmd {
        MediaCommand::AuthHello { version, token }
            if version == PROTOCOL_VERSION && constant_time_eq_token(&token, &expected_token) =>
        {
            send_event(
                &writer,
                &MediaEvent::AuthAck {
                    ok: true,
                    reason: String::new(),
                },
            )?;
        }
        _ => {
            let _ = send_event(
                &writer,
                &MediaEvent::AuthAck {
                    ok: false,
                    reason: String::from("authentication failed"),
                },
            );
            return Err(MediaError::Unauthorized(String::from(
                "AuthHello rejected by media utility process",
            )));
        }
    }

    let mut players: HashMap<u64, UtilityPlayer> = HashMap::new();
    let result = dispatch_loop(&mut reader, &writer, &mut players, limits);

    // Guarantee full resource teardown on exit or disconnect.
    for (_, mut p) in players.drain() {
        p.shutdown();
    }
    result
}

fn acquire_shared_d3d(
    slot: &mut Option<Arc<D3d11VideoContext>>,
    target_luid: Option<i64>,
) -> Option<Arc<D3d11VideoContext>> {
    if let Some(ref existing) = slot {
        let luid_ok = target_luid.is_none_or(|t| existing.adapter_luid() == t);
        if luid_ok && existing.check_device_removed().is_ok() {
            return Some(Arc::clone(existing));
        }
    }
    let created = D3d11VideoContext::try_create_for_luid(target_luid)
        .ok()
        .map(Arc::new);
    *slot = created.clone();
    created
}

fn dispatch_loop(
    reader: &mut PipeReader,
    writer: &Arc<Mutex<PipeWriter>>,
    players: &mut HashMap<u64, UtilityPlayer>,
    limits: MediaLimits,
) -> Result<(), MediaError> {
    let mut shared_test_holder: Option<(D3d11VideoContext, SharedGpuSurface)> = None;
    // Một D3D11/DXVA device duy nhất dùng chung cho mọi player trong tiến trình utility
    // (giảm mạnh heap driver/VRAM khi mở đồng thời 3–5 luồng HD, tự thả khi 0 player).
    let mut shared_d3d: Option<Arc<D3d11VideoContext>> = None;
    let mut gpu_target_luid: Option<i64> = None;
    loop {
        let cmd = match read_command(reader) {
            Ok(c) => c,
            Err(MediaError::Ipc(_)) => return Ok(()), // Parent disconnected cleanly.
            Err(e) => {
                let _ = send_event(
                    writer,
                    &MediaEvent::Error {
                        player_id: 0,
                        message: e.to_string(),
                    },
                );
                return Err(e);
            }
        };

        match cmd {
            MediaCommand::AuthHello { .. } => {
                // F-04: AuthHello trùng lặp sau xác thực là dấu hiệu replay — đóng ngay!
                let _ = send_event(
                    writer,
                    &MediaEvent::Error {
                        player_id: 0,
                        message: String::from("duplicate AuthHello rejected; closing session"),
                    },
                );
                return Err(MediaError::Unauthorized(String::from(
                    "duplicate AuthHello replay attempt",
                )));
            }
            MediaCommand::SelfSecurityCheck { browser_pid } => {
                let report = crate::sandbox::run_self_security_probe(browser_pid);
                send_event(writer, &MediaEvent::SelfSecurityReport(report))?;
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
                // Giữ surface sống trong `shared_test_holder` cho tới lần export kế tiếp hoặc shutdown
                // để Broker `DuplicateHandle` không bao giờ gặp handle đã đóng.
                let res = export_shared_test_surface(
                    &mut shared_test_holder,
                    width,
                    height,
                    format,
                    color_space,
                    nominal_range,
                    generation,
                    luma,
                    u_val,
                    v_val,
                );
                match res {
                    Ok((raw_h, metadata)) => {
                        send_event(
                            writer,
                            &MediaEvent::SharedFrameExported {
                                raw_handle_in_utility: raw_h,
                                metadata,
                            },
                        )?;
                    }
                    Err(e) => {
                        send_event(
                            writer,
                            &MediaEvent::Error {
                                player_id: 0,
                                message: format!("ExportSharedTestFrame failed: {e}"),
                            },
                        )?;
                    }
                }
            }
            MediaCommand::ConfigureGpuTarget {
                adapter_luid,
                enabled,
            } => {
                gpu_target_luid = if enabled { Some(adapter_luid) } else { None };
                if enabled {
                    let _ = acquire_shared_d3d(&mut shared_d3d, gpu_target_luid);
                }
            }
            MediaCommand::QueryCapabilities => {
                let caps = probe_host_codecs(true);
                send_event(writer, &MediaEvent::Capabilities(caps))?;
            }
            MediaCommand::CreatePlayer {
                player_id,
                enable_audio,
                ..
            } => {
                if players.len() >= limits.max_concurrent_players
                    && !players.contains_key(&player_id)
                {
                    send_event(
                        writer,
                        &MediaEvent::Error {
                            player_id,
                            message: format!(
                                "concurrent player limit exceeded ({})",
                                limits.max_concurrent_players
                            ),
                        },
                    )?;
                    continue;
                }
                if players.contains_key(&player_id) {
                    send_event(
                        writer,
                        &MediaEvent::Error {
                            player_id,
                            message: format!("duplicate player_id {player_id} already exists"),
                        },
                    )?;
                    continue;
                }
                players.insert(
                    player_id,
                    UtilityPlayer {
                        stream: MemoryStreamHandle::new(limits.max_stream_buffer_bytes),
                        ctrl_tx: None,
                        worker: None,
                        enable_audio,
                        eof_received: false,
                        volume: 1.0,
                        muted: false,
                        started: false,
                    },
                );
                send_event(writer, &MediaEvent::PlayerCreated { player_id })?;
                send_event(writer, &MediaEvent::NeedData { player_id })?;
            }
            MediaCommand::SetInputSize {
                player_id,
                size_bytes,
            } => {
                if let Some(p) = players.get(&player_id) {
                    let capped = size_bytes.min(MAX_STREAM_BUFFER_BYTES as u64);
                    p.stream.set_declared_length(capped);
                }
            }
            MediaCommand::PushData { player_id, data } => {
                if let Some(p) = players.get(&player_id) {
                    match p.stream.push(&data) {
                        Ok(total) if total >= (limits.max_stream_buffer_bytes * 7) / 8 => {
                            let _ = send_event(writer, &MediaEvent::EnoughData { player_id });
                        }
                        Ok(_) => {}
                        Err(e) => {
                            let _ = send_event(
                                writer,
                                &MediaEvent::Error {
                                    player_id,
                                    message: e.to_string(),
                                },
                            );
                        }
                    }
                }
            }
            MediaCommand::EndOfStream { player_id } => {
                let active_count = players.len();
                let d3d = acquire_shared_d3d(&mut shared_d3d, gpu_target_luid);
                if let Some(p) = players.get_mut(&player_id) {
                    p.eof_received = true;
                    p.stream.mark_eof();
                    // Open decoder immediately on EOF so HTMLMediaElement receives MetadataUpdated
                    // (and frame #0) and transitions out of HAVE_NOTHING without requiring Play first.
                    p.ensure_worker_started(
                        player_id,
                        writer,
                        limits,
                        d3d,
                        active_count > 2,
                        gpu_target_luid,
                    );
                }
            }
            MediaCommand::Play { player_id } => {
                let active_count = players.len();
                let d3d = acquire_shared_d3d(&mut shared_d3d, gpu_target_luid);
                if let Some(p) = players.get_mut(&player_id) {
                    p.ensure_worker_started(
                        player_id,
                        writer,
                        limits,
                        d3d,
                        active_count > 2,
                        gpu_target_luid,
                    );
                    if let Some(ref tx) = p.ctrl_tx {
                        let _ = tx.send(WorkerCtrl::Play);
                    }
                }
            }
            MediaCommand::Pause { player_id } => {
                if let Some(p) = players.get(&player_id) {
                    if let Some(ref tx) = p.ctrl_tx {
                        let _ = tx.send(WorkerCtrl::Pause);
                    }
                }
            }
            MediaCommand::Seek {
                player_id,
                position_secs,
            } => {
                if let Some(p) = players.get(&player_id) {
                    if let Some(ref tx) = p.ctrl_tx {
                        let _ = tx.send(WorkerCtrl::Seek(position_secs));
                    }
                }
            }
            MediaCommand::SetVolume { player_id, volume } => {
                if let Some(p) = players.get_mut(&player_id) {
                    p.volume = volume.clamp(0.0, 1.0);
                    if let Some(ref tx) = p.ctrl_tx {
                        let _ = tx.send(WorkerCtrl::SetVolume(p.volume));
                    }
                }
            }
            MediaCommand::SetMute { player_id, muted } => {
                if let Some(p) = players.get_mut(&player_id) {
                    p.muted = muted;
                    if let Some(ref tx) = p.ctrl_tx {
                        let _ = tx.send(WorkerCtrl::SetMute(muted));
                    }
                }
            }
            MediaCommand::Stop { player_id } => {
                if let Some(p) = players.get_mut(&player_id) {
                    p.shutdown();
                    p.started = false;
                    let _ = send_event(
                        writer,
                        &MediaEvent::StateChanged {
                            player_id,
                            state: MediaPlaybackState::Stopped,
                        },
                    );
                }
            }
            MediaCommand::DestroyPlayer { player_id } => {
                if let Some(mut p) = players.remove(&player_id) {
                    p.shutdown();
                }
                if players.is_empty() {
                    shared_d3d = None;
                }
                let _ = send_event(writer, &MediaEvent::PlayerDestroyed { player_id });
            }
            MediaCommand::Shutdown => {
                for (_, mut p) in players.drain() {
                    p.shutdown();
                }
                let _ = send_event(writer, &MediaEvent::ShutdownAck);
                return Ok(());
            }
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn player_worker_main(
    player_id: u64,
    stream: MemoryStreamHandle,
    ctrl_rx: Receiver<WorkerCtrl>,
    out: Arc<Mutex<PipeWriter>>,
    limits: MediaLimits,
    enable_audio: bool,
    init_vol: f64,
    init_mute: bool,
    shared_d3d: Option<Arc<D3d11VideoContext>>,
    low_memory_mode: bool,
    gpu_target_luid: Option<i64>,
) {
    let start_all = Instant::now();
    let _mf = match MfGuard::new() {
        Ok(g) => g,
        Err(e) => {
            let _ = send_event(
                &out,
                &MediaEvent::Error {
                    player_id,
                    message: e.to_string(),
                },
            );
            return;
        }
    };

    // Attempt zero-readback NV12 shared-texture pipeline when GPU target matches adapter LUID.
    let mut gpu_ring: Option<(Arc<D3d11VideoContext>, Vec<SharedGpuSurface>, usize)> = None;
    let mut decoder = if let (Some(target_luid), Some(ref d3d_arc)) = (gpu_target_luid, &shared_d3d)
    {
        if d3d_arc.adapter_luid() == target_luid {
            match WmfSourceDecoder::open_nv12_with_d3d(&stream, limits, Arc::clone(d3d_arc)) {
                Ok(dec) if dec.metadata().has_video => {
                    let meta_v = dec.metadata();
                    let slots = if low_memory_mode { 2 } else { 3 };
                    let mut ring = Vec::with_capacity(slots);
                    let mut ok = true;
                    for _ in 0..slots {
                        match SharedGpuSurface::create(
                            d3d_arc,
                            meta_v.width,
                            meta_v.height,
                            SharedPixelFormat::Nv12,
                            dec.color_space(),
                            dec.nominal_range(),
                            0,
                        ) {
                            Ok(s) => ring.push(s),
                            Err(err) => {
                                eprintln!(
                                    "HELIX_GPU_RING_FALLBACK player={player_id}: {err}"
                                );
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok && !ring.is_empty() {
                        let pool_meta = ring[0].metadata();
                        let handles_in_utility = ring
                            .iter()
                            .map(SharedGpuSurface::raw_handle_in_owner_process)
                            .collect();
                        let _ = send_event(
                            &out,
                            &MediaEvent::GpuSurfacePoolReady {
                                player_id,
                                metadata: pool_meta,
                                handles_in_utility,
                            },
                        );
                        gpu_ring = Some((Arc::clone(d3d_arc), ring, 0));
                        dec
                    } else {
                        match WmfSourceDecoder::open_with_d3d(
                            &stream,
                            limits,
                            Some(Arc::clone(d3d_arc)),
                        ) {
                            Ok(mut d) => {
                                if low_memory_mode {
                                    d.trim_pool_to(1);
                                }
                                d
                            }
                            Err(e) => {
                                let _ = send_event(
                                    &out,
                                    &MediaEvent::Error {
                                        player_id,
                                        message: e.to_string(),
                                    },
                                );
                                let _ = send_event(
                                    &out,
                                    &MediaEvent::StateChanged {
                                        player_id,
                                        state: MediaPlaybackState::Stopped,
                                    },
                                );
                                return;
                            }
                        }
                    }
                }
                Ok(dec) => dec, // audio-only
                Err(err) => {
                    eprintln!("HELIX_GPU_DECODER_FALLBACK player={player_id}: {err}");
                    match WmfSourceDecoder::open_with_d3d(
                        &stream,
                        limits,
                        Some(Arc::clone(d3d_arc)),
                    ) {
                        Ok(mut d) => {
                            if low_memory_mode {
                                d.trim_pool_to(1);
                            }
                            d
                        }
                        Err(e) => {
                            let _ = send_event(
                                &out,
                                &MediaEvent::Error {
                                    player_id,
                                    message: e.to_string(),
                                },
                            );
                            let _ = send_event(
                                &out,
                                &MediaEvent::StateChanged {
                                    player_id,
                                    state: MediaPlaybackState::Stopped,
                                },
                            );
                            return;
                        }
                    }
                }
            }
        } else {
            eprintln!(
                "HELIX_GPU_LUID_MISMATCH_FALLBACK player={player_id}: util=0x{:x} target=0x{target_luid:x}",
                d3d_arc.adapter_luid()
            );
            match WmfSourceDecoder::open_with_d3d(&stream, limits, shared_d3d) {
                Ok(mut d) => {
                    if low_memory_mode {
                        d.trim_pool_to(1);
                    }
                    d
                }
                Err(e) => {
                    let _ = send_event(
                        &out,
                        &MediaEvent::Error {
                            player_id,
                            message: e.to_string(),
                        },
                    );
                    let _ = send_event(
                        &out,
                        &MediaEvent::StateChanged {
                            player_id,
                            state: MediaPlaybackState::Stopped,
                        },
                    );
                    return;
                }
            }
        }
    } else {
        match WmfSourceDecoder::open_with_d3d(&stream, limits, shared_d3d) {
            Ok(mut d) => {
                if low_memory_mode {
                    d.trim_pool_to(1);
                }
                d
            }
            Err(e) => {
                let _ = send_event(
                    &out,
                    &MediaEvent::Error {
                        player_id,
                        message: e.to_string(),
                    },
                );
                let _ = send_event(
                    &out,
                    &MediaEvent::StateChanged {
                        player_id,
                        state: MediaPlaybackState::Stopped,
                    },
                );
                return;
            }
        }
    };
    let init_ms = start_all.elapsed().as_secs_f64() * 1000.0;
    let meta = decoder.metadata().clone();
    let _ = send_event(
        &out,
        &MediaEvent::Metadata {
            player_id,
            metadata: meta.clone(),
        },
    );

    let mut audio_start_ms = 0.0;
    let mut audio_out = if enable_audio && meta.has_audio {
        let a_t0 = Instant::now();
        match WasapiAudioOutput::start(meta.audio_sample_rate, meta.audio_channels) {
            Ok(a) => {
                a.pause(); // Stay paused until Play arrives so pre-roll never underruns.
                a.set_volume(init_vol);
                a.set_mute(init_mute);
                audio_start_ms = a_t0.elapsed().as_secs_f64() * 1000.0;
                Some(a)
            }
            Err(_) => None, // Continue video playback honestly if audio endpoint is absent.
        }
    } else {
        None
    };

    let mut clock = AvSyncClock::new();
    let mut paused = true;
    let mut first_frame_ms = 0.0;
    let mut decoded_frames = 0_u64;
    let mut video_eof = !meta.has_video;
    let mut audio_eof = !meta.has_audio;
    let mut last_pos_emit = Instant::now();
    let mut clock_anchored = false;
    let mut seek_generation = 0_u64;

    // Decode and emit frame #0 immediately so paused <video> elements render a real frame
    // and transition cleanly to HAVE_CURRENT_DATA.
    if meta.has_video {
        if let Some((ref d3d_ctx, ref mut ring, ref mut cursor)) = gpu_ring {
            let slot_idx = *cursor % ring.len();
            match decoder.read_next_video_into_shared(
                d3d_ctx,
                &mut ring[slot_idx],
                seek_generation,
                250,
            ) {
                Ok(Some((pts_ms, _via_vram))) => {
                    decoded_frames = 1;
                    first_frame_ms = start_all.elapsed().as_secs_f64() * 1000.0;
                    *cursor = (*cursor + 1) % ring.len();
                    let _ = send_event(
                        &out,
                        &MediaEvent::GpuFrameReady {
                            player_id,
                            gpu_token: 0,
                            slot_index: slot_idx as u8,
                            generation: seek_generation,
                            width: meta.width,
                            height: meta.height,
                            pts_ms,
                        },
                    );
                }
                _ => video_eof = true,
            }
        } else if let Ok(Some(frame0)) = decoder.read_next_video_frame() {
            decoded_frames = 1;
            first_frame_ms = start_all.elapsed().as_secs_f64() * 1000.0;
            let _ = send_video_frame_borrowed(
                &out,
                player_id,
                frame0.width,
                frame0.height,
                frame0.pts_ms,
                &frame0.bgra,
            );
            decoder.recycle_frame_buffer(frame0.bgra);
        } else {
            video_eof = true;
        }
    }
    let _ = send_event(
        &out,
        &MediaEvent::Position {
            player_id,
            position_secs: 0.0,
        },
    );
    let _ = send_event(
        &out,
        &MediaEvent::StateChanged {
            player_id,
            state: MediaPlaybackState::Paused,
        },
    );

    'outer: loop {
        // Drain all pending control messages without blocking when playing.
        loop {
            let msg = if paused {
                ctrl_rx.recv().map_err(|_| TryRecvError::Disconnected)
            } else {
                ctrl_rx.try_recv()
            };
            match msg {
                Ok(WorkerCtrl::Play) => {
                    paused = false;
                    if !clock_anchored {
                        if let Some(ref a) = audio_out {
                            a.flush_and_reset_clock(0.0, seek_generation);
                        }
                        // Pre-roll audio buffer before starting the clock to prevent startup underruns.
                        for _ in 0..8 {
                            if audio_eof {
                                break;
                            }
                            if let Ok(Some(chunk)) = decoder.read_next_audio_chunk() {
                                if let Some(ref a) = audio_out {
                                    let _ = a.push_samples_for_generation(
                                        &chunk.samples,
                                        seek_generation,
                                    );
                                }
                            } else {
                                audio_eof = true;
                                if let Some(ref a) = audio_out {
                                    a.set_eof(true);
                                }
                            }
                        }
                        if let Some(ref a) = audio_out {
                            a.resume();
                        }
                        clock.reset_to_ms(0.0);
                        clock_anchored = true;
                    } else if let Some(ref a) = audio_out {
                        a.resume();
                    }
                    clock.start();
                    let _ = send_event(
                        &out,
                        &MediaEvent::StateChanged {
                            player_id,
                            state: MediaPlaybackState::Playing,
                        },
                    );
                }
                Ok(WorkerCtrl::Pause) => {
                    paused = true;
                    clock.pause();
                    if let Some(ref a) = audio_out {
                        a.pause();
                    }
                    decoder.reclaim_idle_buffers();
                    let _ = send_event(
                        &out,
                        &MediaEvent::StateChanged {
                            player_id,
                            state: MediaPlaybackState::Paused,
                        },
                    );
                }
                Ok(WorkerCtrl::Seek(pos_secs)) => {
                    let clamped_secs = if pos_secs.is_finite() {
                        pos_secs.max(0.0)
                    } else {
                        0.0
                    };
                    let requested_ms = clamped_secs * 1000.0;
                    seek_generation = seek_generation.wrapping_add(1);

                    // 1. Dừng và xả sạch WASAPI ring buffer đồng bộ TRƯỚC khi seek decoder.
                    clock.pause();
                    if let Some(ref a) = audio_out {
                        a.pause();
                        a.flush_and_reset_clock(requested_ms, seek_generation);
                    }

                    // 2. Xử lý seek vượt cuối video trước khi gọi SetCurrentPosition (tránh lỗi WMF).
                    let past_end_dur = meta.duration_ms.filter(|&dur| requested_ms >= dur as f64);
                    if let Some(dur_ms) = past_end_dur {
                        decoder.reclaim_idle_buffers();
                        clock.begin_seek(dur_ms as f64, seek_generation);
                        clock_anchored = true;
                        video_eof = true;
                        audio_eof = true;
                        if let Some(ref a) = audio_out {
                            a.set_eof(true);
                        }
                        let _ = send_event(
                            &out,
                            &MediaEvent::SeekDone {
                                player_id,
                                position_secs: (dur_ms as f64) / 1000.0,
                            },
                        );
                        continue;
                    }

                    // 3. Seek decoder & reset trạng thái EOF/generation.
                    if decoder.seek_to(clamped_secs).is_ok() {
                        decoder.reclaim_idle_buffers();
                        clock.begin_seek(requested_ms, seek_generation);
                        clock_anchored = true;
                        video_eof = !meta.has_video;
                        audio_eof = !meta.has_audio;
                        if let Some(ref a) = audio_out {
                            a.set_eof(audio_eof);
                        }

                        // 3. Nếu seek trong khoảng hợp lệ, pre-roll audio & đồng bộ keyframe PTS.
                        let mut anchor_ms = requested_ms;
                        if !audio_eof {
                            let mut skipped = 0_usize;
                            let mut pre_rolled = 0_usize;
                            let skip_cutoff_ms = (requested_ms - 40.0).max(0.0);
                            while !audio_eof && pre_rolled < 6 && skipped < 48 {
                                match decoder.read_next_audio_chunk() {
                                    Ok(Some(chunk)) => {
                                        if (chunk.pts_ms as f64) < skip_cutoff_ms {
                                            skipped += 1;
                                            continue;
                                        }
                                        if pre_rolled == 0
                                            && ((chunk.pts_ms as f64) - requested_ms).abs() > 60.0
                                        {
                                            anchor_ms = chunk.pts_ms as f64;
                                            clock.reset_to_ms(anchor_ms);
                                            if let Some(ref a) = audio_out {
                                                a.reanchor_base_pts_ms(anchor_ms);
                                            }
                                        }
                                        if let Some(ref a) = audio_out {
                                            let _ = a.push_samples_for_generation(
                                                &chunk.samples,
                                                seek_generation,
                                            );
                                        }
                                        pre_rolled += 1;
                                    }
                                    Ok(None) | Err(_) => {
                                        audio_eof = true;
                                        if let Some(ref a) = audio_out {
                                            a.set_eof(true);
                                        }
                                    }
                                }
                            }
                        }

                        // 4. Nếu đang pause (seek_while_paused), giải mã & xuất 1 frame mới rồi giữ pause.
                        if paused && !video_eof {
                            if let Some((ref d3d_ctx, ref mut ring, ref mut cursor)) = gpu_ring {
                                let slot_idx = *cursor % ring.len();
                                if let Ok(Some((pts_ms, _via_vram))) = decoder
                                    .read_next_video_into_shared(
                                        d3d_ctx,
                                        &mut ring[slot_idx],
                                        seek_generation,
                                        250,
                                    )
                                {
                                    decoded_frames += 1;
                                    *cursor = (*cursor + 1) % ring.len();
                                    let frame_pts_ms = pts_ms as f64;
                                    if (frame_pts_ms - anchor_ms).abs() > 60.0 {
                                        anchor_ms = frame_pts_ms;
                                        clock.reset_to_ms(frame_pts_ms);
                                        if let Some(ref a) = audio_out {
                                            a.reanchor_base_pts_ms(frame_pts_ms);
                                        }
                                    }
                                    let _ = send_event(
                                        &out,
                                        &MediaEvent::GpuFrameReady {
                                            player_id,
                                            gpu_token: 0,
                                            slot_index: slot_idx as u8,
                                            generation: seek_generation,
                                            width: meta.width,
                                            height: meta.height,
                                            pts_ms,
                                        },
                                    );
                                } else {
                                    video_eof = true;
                                }
                            } else if let Ok(Some(f)) = decoder.read_next_video_frame() {
                                decoded_frames += 1;
                                let frame_pts_ms = f.pts_ms as f64;
                                if (frame_pts_ms - anchor_ms).abs() > 60.0 {
                                    anchor_ms = frame_pts_ms;
                                    clock.reset_to_ms(frame_pts_ms);
                                    if let Some(ref a) = audio_out {
                                        a.reanchor_base_pts_ms(frame_pts_ms);
                                    }
                                }
                                let _ = send_video_frame_borrowed(
                                    &out, player_id, f.width, f.height, f.pts_ms, &f.bgra,
                                );
                                decoder.recycle_frame_buffer(f.bgra);
                            } else {
                                video_eof = true;
                            }
                        } else if !paused && !(video_eof && audio_eof) {
                            if let Some(ref a) = audio_out {
                                a.resume();
                            }
                            clock.start();
                        }

                        let _ = send_event(
                            &out,
                            &MediaEvent::SeekDone {
                                player_id,
                                position_secs: anchor_ms / 1000.0,
                            },
                        );
                    }
                }
                Ok(WorkerCtrl::SetVolume(v)) => {
                    if let Some(ref a) = audio_out {
                        a.set_volume(v);
                    }
                }
                Ok(WorkerCtrl::SetMute(m)) => {
                    if let Some(ref a) = audio_out {
                        a.set_mute(m);
                    }
                }
                Ok(WorkerCtrl::Stop) | Err(TryRecvError::Disconnected) => break 'outer,
                Err(TryRecvError::Empty) => break,
            }
        }

        if video_eof && audio_eof {
            // Dừng đồng hồ và WASAPI ngay khi chạm EOS để tránh trôi clock hoặc underrun giả.
            clock.pause();
            if let Some(ref a) = audio_out {
                a.pause();
            }
            let gpu = decoder.query_gpu_memory();
            let _ = send_event(
                &out,
                &MediaEvent::Metrics(MediaPlayerMetrics {
                    player_id,
                    init_ms,
                    first_frame_ms,
                    audio_start_ms,
                    decoded_frames,
                    dropped_frames: clock.dropped_frames(),
                    audio_underruns: audio_out.as_ref().map_or(0, WasapiAudioOutput::underruns),
                    avg_abs_drift_ms: clock.avg_abs_drift_ms(),
                    median_abs_drift_ms: clock.median_abs_drift_ms(),
                    p95_abs_drift_ms: clock.p95_abs_drift_ms(),
                    max_abs_drift_ms: clock.max_abs_drift_ms(),
                    drift_slope_ms_per_s: clock.drift_slope_ms_per_s(),
                    hardware_decode: decoder.is_hardware_decode(),
                    gpu_dedicated_bytes: gpu.dedicated_bytes,
                    gpu_shared_bytes: gpu.shared_bytes,
                }),
            );
            let _ = send_event(&out, &MediaEvent::EndOfStream { player_id });
            let _ = send_event(
                &out,
                &MediaEvent::StateChanged {
                    player_id,
                    state: MediaPlaybackState::Stopped,
                },
            );
            // Wait cleanly for possible post-EOF Seek or Stop rather than exiting early.
            paused = true;
            continue;
        }

        // Keep WASAPI fed ahead of video frames (up to 4 chunks per video frame iteration),
        // stopping once the bounded high-water mark (400 ms) is reached so `push_samples`
        // never blocks the video decode loop on clips longer than the 2 s queue ceiling.
        for _ in 0..4 {
            if audio_eof || audio_out.as_ref().is_some_and(|a| !a.needs_more_audio()) {
                break;
            }
            match decoder.read_next_audio_chunk() {
                Ok(Some(chunk)) => {
                    if let Some(ref a) = audio_out {
                        let _ = a.push_samples_for_generation(&chunk.samples, seek_generation);
                    }
                }
                Ok(None) => {
                    audio_eof = true;
                    if let Some(ref a) = audio_out {
                        a.set_eof(true);
                    }
                }
                Err(e) => {
                    audio_eof = true;
                    if let Some(ref a) = audio_out {
                        a.set_eof(true);
                    }
                    let _ = send_event(
                        &out,
                        &MediaEvent::Error {
                            player_id,
                            message: e.to_string(),
                        },
                    );
                }
            }
        }

        if !video_eof {
            if let Some((ref d3d_ctx, ref mut ring, ref mut cursor)) = gpu_ring {
                let slot_idx = *cursor % ring.len();
                match decoder.read_next_video_into_shared(
                    d3d_ctx,
                    &mut ring[slot_idx],
                    seek_generation,
                    250,
                ) {
                    Ok(Some((pts_ms, _via_vram))) => {
                        decoded_frames += 1;
                        if decoded_frames == 1 {
                            first_frame_ms = start_all.elapsed().as_secs_f64() * 1000.0;
                        }
                        let audio_clk = audio_out.as_ref().and_then(WasapiAudioOutput::clock_ms);
                        match clock.evaluate_video_frame_gen(
                            pts_ms as f64,
                            seek_generation,
                            audio_clk,
                        ) {
                            SyncDecision::DropLate | SyncDecision::DropStaleGeneration => {
                                // Trả lại KeyedMutex (1 -> 0) ngay cho producer, tránh cạn ring slot.
                                let _ = ring[slot_idx].acquire_sync(1, 0);
                                let _ = ring[slot_idx].release_sync(0);
                            }
                            SyncDecision::Wait(dur) => {
                                thread::sleep(dur);
                                *cursor = (*cursor + 1) % ring.len();
                                let _ = send_event(
                                    &out,
                                    &MediaEvent::GpuFrameReady {
                                        player_id,
                                        gpu_token: 0,
                                        slot_index: slot_idx as u8,
                                        generation: seek_generation,
                                        width: meta.width,
                                        height: meta.height,
                                        pts_ms,
                                    },
                                );
                            }
                            SyncDecision::PresentNow => {
                                *cursor = (*cursor + 1) % ring.len();
                                let _ = send_event(
                                    &out,
                                    &MediaEvent::GpuFrameReady {
                                        player_id,
                                        gpu_token: 0,
                                        slot_index: slot_idx as u8,
                                        generation: seek_generation,
                                        width: meta.width,
                                        height: meta.height,
                                        pts_ms,
                                    },
                                );
                            }
                        }
                        if last_pos_emit.elapsed() >= Duration::from_millis(100) {
                            last_pos_emit = Instant::now();
                            let pos_s = audio_clk.unwrap_or(pts_ms as f64) / 1000.0;
                            let _ = send_event(
                                &out,
                                &MediaEvent::Position {
                                    player_id,
                                    position_secs: pos_s.max(0.0),
                                },
                            );
                        }
                    }
                    Ok(None) => video_eof = true,
                    Err(e) if e.to_string().contains("WAIT_TIMEOUT") => {
                        *cursor = (*cursor + 1) % ring.len();
                        thread::sleep(Duration::from_millis(8));
                    }
                    Err(e) => {
                        video_eof = true;
                        let _ = send_event(
                            &out,
                            &MediaEvent::Error {
                                player_id,
                                message: e.to_string(),
                            },
                        );
                    }
                }
            } else {
                let audio_clk = audio_out.as_ref().and_then(WasapiAudioOutput::clock_ms);
                // Always decode and present the first post-seek frame cleanly before allowing
                // early readback skipping on genuinely late frames.
                let skip_ref_clk = if clock.is_discontinuity() {
                    None
                } else {
                    Some(audio_clk.unwrap_or_else(|| clock.monotonic_ms()))
                };
                match decoder.read_next_video_frame_paced(skip_ref_clk, LATE_DROP_THRESHOLD_MS) {
                    Ok(Some(PacedVideoFrame::DroppedLate { pts_ms })) => {
                        decoded_frames += 1;
                        let _ = clock.evaluate_video_frame_gen(
                            pts_ms as f64,
                            seek_generation,
                            audio_clk,
                        );
                        if last_pos_emit.elapsed() >= Duration::from_millis(100) {
                            last_pos_emit = Instant::now();
                            let pos_s = audio_clk.unwrap_or(pts_ms as f64) / 1000.0;
                            let _ = send_event(
                                &out,
                                &MediaEvent::Position {
                                    player_id,
                                    position_secs: pos_s.max(0.0),
                                },
                            );
                        }
                    }
                    Ok(Some(PacedVideoFrame::Frame(frame))) => {
                        decoded_frames += 1;
                        if decoded_frames == 1 {
                            first_frame_ms = start_all.elapsed().as_secs_f64() * 1000.0;
                        }
                        match clock.evaluate_video_frame_gen(
                            frame.pts_ms as f64,
                            seek_generation,
                            audio_clk,
                        ) {
                            SyncDecision::DropLate | SyncDecision::DropStaleGeneration => {
                                decoder.recycle_frame_buffer(frame.bgra);
                            }
                            SyncDecision::Wait(dur) => {
                                thread::sleep(dur);
                                let _ = send_video_frame_borrowed(
                                    &out,
                                    player_id,
                                    frame.width,
                                    frame.height,
                                    frame.pts_ms,
                                    &frame.bgra,
                                );
                                decoder.recycle_frame_buffer(frame.bgra);
                            }
                            SyncDecision::PresentNow => {
                                let _ = send_video_frame_borrowed(
                                    &out,
                                    player_id,
                                    frame.width,
                                    frame.height,
                                    frame.pts_ms,
                                    &frame.bgra,
                                );
                                decoder.recycle_frame_buffer(frame.bgra);
                            }
                        }
                        if last_pos_emit.elapsed() >= Duration::from_millis(100) {
                            last_pos_emit = Instant::now();
                            let pos_s = audio_clk.unwrap_or_else(|| frame.pts_ms as f64) / 1000.0;
                            let _ = send_event(
                                &out,
                                &MediaEvent::Position {
                                    player_id,
                                    position_secs: pos_s.max(0.0),
                                },
                            );
                        }
                    }
                    Ok(None) => video_eof = true,
                    Err(e) => {
                        video_eof = true;
                        let _ = send_event(
                            &out,
                            &MediaEvent::Error {
                                player_id,
                                message: e.to_string(),
                            },
                        );
                    }
                }
            }
        } else if !audio_eof {
            let audio_clk = audio_out.as_ref().and_then(WasapiAudioOutput::clock_ms);
            if last_pos_emit.elapsed() >= Duration::from_millis(100) {
                last_pos_emit = Instant::now();
                let pos_s = audio_clk.unwrap_or_else(|| clock.monotonic_ms()) / 1000.0;
                let _ = send_event(
                    &out,
                    &MediaEvent::Position {
                        player_id,
                        position_secs: pos_s.max(0.0),
                    },
                );
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    if let Some(ref mut a) = audio_out {
        a.stop();
    }
    decoder.reclaim_idle_buffers();
    drop(decoder);
}

#[allow(clippy::too_many_arguments)]
fn export_shared_test_surface(
    holder: &mut Option<(D3d11VideoContext, SharedGpuSurface)>,
    width: u32,
    height: u32,
    format: SharedPixelFormat,
    color_space: VideoColorSpace,
    nominal_range: VideoNominalRange,
    generation: u64,
    luma: u8,
    u_val: u8,
    v_val: u8,
) -> Result<(u64, crate::wmf::shared_texture::SharedFrameMetadata), MediaError> {
    let ctx = D3d11VideoContext::try_create()?;
    let mut surface = SharedGpuSurface::create(
        &ctx,
        width,
        height,
        format,
        color_space,
        nominal_range,
        generation,
    )?;
    surface.write_test_pattern(&ctx, luma, u_val, v_val, 500)?;
    surface.set_frame_timing(42, generation);
    let raw = surface.raw_handle_in_owner_process();
    let meta = surface.metadata();
    *holder = Some((ctx, surface));
    Ok((raw, meta))
}

fn send_event(out: &Arc<Mutex<PipeWriter>>, ev: &MediaEvent) -> Result<(), MediaError> {
    let mut guard = out
        .lock()
        .map_err(|_| MediaError::Ipc(String::from("writer mutex poisoned")))?;
    write_event(&mut *guard, ev)
}

fn send_video_frame_borrowed(
    out: &Arc<Mutex<PipeWriter>>,
    player_id: u64,
    width: u32,
    height: u32,
    pts_ms: u64,
    bgra: &[u8],
) -> Result<(), MediaError> {
    let mut guard = out
        .lock()
        .map_err(|_| MediaError::Ipc(String::from("writer mutex poisoned")))?;
    write_video_frame_borrowed(&mut *guard, player_id, width, height, pts_ms, bgra)
}
