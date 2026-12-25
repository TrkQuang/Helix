//! Independent Windows WASAPI shared-mode audio renderer with hardware clock tracking.
//!
//! Runs exclusively on its own background thread inside the Media Utility Process so UI and
//! script threads are never blocked.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioClient, IAudioClock, IAudioRenderClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, WAVEFORMATEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

const WAVE_FORMAT_PCM_TAG: u16 = 0x0001;
const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 0x0003;
const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;

use crate::error::MediaError;

const MAX_PCM_QUEUE_SAMPLES: usize = 48_000 * 2 * 2; // ~2 seconds of stereo 48kHz float32

struct AudioSharedState {
    pcm_queue: VecDeque<f32>,
    paused: bool,
    stopped: bool,
    muted: bool,
    volume: f32,
    base_pts_ms: f64,
    frames_written: u64,
    seek_generation: u64,
    pending_reset: bool,
    reset_ack: u64,
    hw_pos_anchor: u64,
    device_rate: u32,
    device_channels: u32,
}

/// Handle to a running dedicated-thread WASAPI shared-mode audio output sink.
pub struct WasapiAudioOutput {
    state: Arc<(Mutex<AudioSharedState>, Condvar)>,
    underruns: Arc<AtomicU64>,
    hw_clock_ms: Arc<AtomicU64>,
    hw_clock_valid: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    input_rate: u32,
    input_channels: u32,
}

impl WasapiAudioOutput {
    /// Spawns a dedicated WASAPI render thread accepting interleaved float32 PCM chunks.
    pub fn start(input_rate: u32, input_channels: u32) -> Result<Self, MediaError> {
        let state = Arc::new((
            Mutex::new(AudioSharedState {
                pcm_queue: VecDeque::with_capacity(48_000 * 2),
                paused: false,
                stopped: false,
                muted: false,
                volume: 1.0,
                base_pts_ms: 0.0,
                frames_written: 0,
                seek_generation: 0,
                pending_reset: false,
                reset_ack: 0,
                hw_pos_anchor: 0,
                device_rate: input_rate.max(8000),
                device_channels: input_channels.max(1),
            }),
            Condvar::new(),
        ));
        let underruns = Arc::new(AtomicU64::new(0));
        let hw_clock_ms = Arc::new(AtomicU64::new(0));
        let hw_clock_valid = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), MediaError>>();

        let st_t = Arc::clone(&state);
        let ur_t = Arc::clone(&underruns);
        let clk_t = Arc::clone(&hw_clock_ms);
        let clk_ok_t = Arc::clone(&hw_clock_valid);

        let join = thread::Builder::new()
            .name(String::from("helix-wasapi"))
            .spawn(move || {
                audio_thread_main(st_t, ur_t, clk_t, clk_ok_t, ready_tx);
            })
            .map_err(|e| MediaError::Audio(format!("spawn wasapi thread: {e}")))?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self {
                state,
                underruns,
                hw_clock_ms,
                hw_clock_valid,
                join: Some(join),
                input_rate: input_rate.max(8000),
                input_channels: input_channels.max(1),
            }),
            Ok(Err(e)) => {
                let _ = join.join();
                Err(e)
            }
            Err(_) => {
                if let Ok(mut s) = state.0.lock() {
                    s.stopped = true;
                }
                state.1.notify_all();
                let _ = join.join();
                Err(MediaError::Audio(String::from("WASAPI init timeout")))
            }
        }
    }

    /// Queues interleaved float32 PCM samples for the current generation.
    pub fn push_samples(&self, samples: &[f32]) {
        let gen = self.current_generation();
        let _ = self.push_samples_for_generation(samples, gen);
    }

    /// Đẩy mẫu âm thanh PCM gắn với `generation`; tự động từ chối mẫu cũ sau khi Seek.
    pub fn push_samples_for_generation(&self, samples: &[f32], generation: u64) -> bool {
        if samples.is_empty() {
            return true;
        }
        let (dev_rate, dev_ch, cur_gen) = {
            let Ok(st) = self.state.0.lock() else {
                return false;
            };
            (st.device_rate, st.device_channels, st.seek_generation)
        };
        if cur_gen != generation {
            return false;
        }
        let converted = resample_and_remix(
            samples,
            self.input_rate,
            self.input_channels,
            dev_rate,
            dev_ch,
        );
        let Ok(mut st) = self.state.0.lock() else {
            return false;
        };
        if st.seek_generation != generation || st.stopped {
            return false;
        }
        while !st.stopped
            && st.seek_generation == generation
            && st.pcm_queue.len() + converted.len() > MAX_PCM_QUEUE_SAMPLES
        {
            let Ok((guard, _)) = self.state.1.wait_timeout(st, Duration::from_millis(15)) else {
                return false;
            };
            st = guard;
        }
        if st.stopped || st.seek_generation != generation {
            return false;
        }
        st.pcm_queue.extend(converted);
        self.state.1.notify_all();
        true
    }

    /// Thế hệ seek hiện tại đang được audio sink chấp nhận.
    pub fn current_generation(&self) -> u64 {
        self.state.0.lock().map_or(0, |st| st.seek_generation)
    }

    /// Số mẫu PCM đang nằm trong hàng đợi (dùng cho kiểm thử từ chối mẫu cũ).
    pub fn queued_sample_count(&self) -> usize {
        self.state.0.lock().map_or(0, |st| st.pcm_queue.len())
    }

    /// Pauses audio playback immediately.
    pub fn pause(&self) {
        if let Ok(mut st) = self.state.0.lock() {
            st.paused = true;
            self.state.1.notify_all();
        }
    }

    /// Resumes audio playback.
    pub fn resume(&self) {
        if let Ok(mut st) = self.state.0.lock() {
            st.paused = false;
            self.state.1.notify_all();
        }
    }

    /// Xóa hàng đợi PCM, yêu cầu luồng WASAPI gọi `Stop()` + `Reset()` để xả ring buffer
    /// phần cứng và neo lại `hw_pos_anchor` đồng bộ theo `generation`.
    pub fn flush_and_reset_clock(&self, pos_ms: f64, generation: u64) {
        let clamped_ms = if pos_ms.is_finite() {
            pos_ms.max(0.0)
        } else {
            0.0
        };
        let Ok(mut st) = self.state.0.lock() else {
            return;
        };
        st.pcm_queue.clear();
        st.base_pts_ms = clamped_ms;
        st.frames_written = 0;
        st.seek_generation = generation;
        st.pending_reset = true;
        self.hw_clock_ms
            .store((clamped_ms * 1000.0) as u64, Ordering::Release);
        self.state.1.notify_all();

        let deadline = std::time::Instant::now() + Duration::from_millis(500);
        while !st.stopped && st.reset_ack < generation {
            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            let Ok((guard, _)) = self.state.1.wait_timeout(st, deadline - now) else {
                return;
            };
            st = guard;
        }
    }

    /// Cập nhật mốc `base_pts_ms` không xả buffer (ví dụ sau khi căn chỉnh keyframe lúc seek).
    pub fn reanchor_base_pts_ms(&self, pos_ms: f64) {
        let clamped_ms = if pos_ms.is_finite() {
            pos_ms.max(0.0)
        } else {
            0.0
        };
        if let Ok(mut st) = self.state.0.lock() {
            st.base_pts_ms = clamped_ms;
            self.hw_clock_ms
                .store((clamped_ms * 1000.0) as u64, Ordering::Release);
        }
    }

    /// Sets linear gain (`0.0..=1.0`).
    pub fn set_volume(&self, volume: f64) {
        if let Ok(mut st) = self.state.0.lock() {
            st.volume = volume.clamp(0.0, 1.0) as f32;
        }
    }

    /// Sets mute flag.
    pub fn set_mute(&self, muted: bool) {
        if let Ok(mut st) = self.state.0.lock() {
            st.muted = muted;
        }
    }

    /// Returns current hardware-backed audio clock position in milliseconds, if active.
    pub fn clock_ms(&self) -> Option<f64> {
        if self.hw_clock_valid.load(Ordering::Acquire) {
            Some((self.hw_clock_ms.load(Ordering::Acquire) as f64) / 1000.0)
        } else {
            None
        }
    }

    /// Total WASAPI buffer underrun count observed.
    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    /// Cleanly stops the audio thread and releases all COM audio interfaces.
    pub fn stop(&mut self) {
        if let Ok(mut st) = self.state.0.lock() {
            st.stopped = true;
            st.pcm_queue.clear();
            self.state.1.notify_all();
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for WasapiAudioOutput {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Clone, Copy)]
enum MixFormatKind {
    Float32,
    Pcm16,
}

fn audio_thread_main(
    state: Arc<(Mutex<AudioSharedState>, Condvar)>,
    underruns: Arc<AtomicU64>,
    hw_clock_ms: Arc<AtomicU64>,
    hw_clock_valid: Arc<AtomicBool>,
    ready_tx: std::sync::mpsc::Sender<Result<(), MediaError>>,
) {
    // SAFETY: Dedicated worker thread owns its COM MTA apartment balanced by CoUninitialize.
    #[allow(unsafe_code)]
    let com_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let com_ok = com_hr.is_ok();

    let res = init_wasapi();
    let (client, render_client, clock, mix_fmt, dev_rate, dev_ch, buf_frames) = match res {
        Ok(tuple) => tuple,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            if com_ok {
                // SAFETY: Balanced with CoInitializeEx above.
                #[allow(unsafe_code)]
                unsafe {
                    CoUninitialize();
                }
            }
            return;
        }
    };

    if let Ok(mut st) = state.0.lock() {
        st.device_rate = dev_rate;
        st.device_channels = dev_ch;
    }

    // SAFETY: Starting initialized WASAPI audio client.
    #[allow(unsafe_code)]
    if let Err(e) = unsafe { client.Start() } {
        let _ = ready_tx.send(Err(MediaError::Audio(format!("IAudioClient::Start: {e}"))));
        if com_ok {
            // SAFETY: Balanced with CoInitializeEx above.
            #[allow(unsafe_code)]
            unsafe {
                CoUninitialize();
            }
        }
        return;
    }

    // SAFETY: Reading clock frequency once after initialization.
    #[allow(unsafe_code)]
    let clock_freq = unsafe { clock.GetFrequency().unwrap_or(0) };
    hw_clock_valid.store(clock_freq > 0, Ordering::Release);
    let _ = ready_tx.send(Ok(()));

    let mut was_paused = false;
    loop {
        let (stopped, paused, pending_reset) = match state.0.lock() {
            Ok(s) => (s.stopped, s.paused, s.pending_reset),
            Err(_) => (true, true, false),
        };
        if stopped {
            break;
        }
        if pending_reset {
            // Thực hiện Stop + Reset trên IAudioClient để xả sạch buffer phần cứng 100ms
            // (tránh phát lại âm thanh cũ và loại bỏ trôi đồng hồ BUG-14.1-SYNC-01).
            // SAFETY: `client` và `clock` là COM interfaces hợp lệ trên cùng luồng MTA sở hữu.
            #[allow(unsafe_code)]
            let anchor = unsafe {
                let _ = client.Stop();
                let _ = client.Reset();
                let mut pos: u64 = 0;
                if clock.GetPosition(&raw mut pos, None).is_ok() {
                    pos
                } else {
                    0
                }
            };
            was_paused = true;
            if let Ok(mut st) = state.0.lock() {
                st.pcm_queue.clear();
                st.frames_written = 0;
                st.hw_pos_anchor = anchor;
                st.pending_reset = false;
                st.reset_ack = st.seek_generation;
                hw_clock_ms.store((st.base_pts_ms.max(0.0) * 1000.0) as u64, Ordering::Release);
                state.1.notify_all();
            }
            if paused {
                thread::sleep(Duration::from_millis(8));
                continue;
            }
        }
        if paused != was_paused {
            // SAFETY: Pausing/resuming live IAudioClient.
            #[allow(unsafe_code)]
            unsafe {
                if paused {
                    let _ = client.Stop();
                } else {
                    let _ = client.Start();
                }
            }
            was_paused = paused;
        }
        if paused {
            thread::sleep(Duration::from_millis(12));
            continue;
        }

        // SAFETY: Querying current padding from live shared-mode IAudioClient.
        #[allow(unsafe_code)]
        let padding = unsafe { client.GetCurrentPadding().unwrap_or(0) };
        let avail_frames = buf_frames.saturating_sub(padding);
        if avail_frames > 0 {
            let mut had_underrun = false;
            // SAFETY: GetBuffer/ReleaseBuffer strictly balanced for `avail_frames`.
            #[allow(unsafe_code)]
            unsafe {
                if let Ok(ptr) = render_client.GetBuffer(avail_frames) {
                    let mut st = state
                        .0
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let total_samples = (avail_frames as usize) * (dev_ch as usize);
                    let gain = if st.muted { 0.0 } else { st.volume };
                    match mix_fmt {
                        MixFormatKind::Float32 => {
                            let dst =
                                std::slice::from_raw_parts_mut(ptr.cast::<f32>(), total_samples);
                            for slot in dst {
                                if let Some(s) = st.pcm_queue.pop_front() {
                                    *slot = (s * gain).clamp(-1.0, 1.0);
                                } else {
                                    *slot = 0.0;
                                    had_underrun = true;
                                }
                            }
                        }
                        MixFormatKind::Pcm16 => {
                            let dst =
                                std::slice::from_raw_parts_mut(ptr.cast::<i16>(), total_samples);
                            for slot in dst {
                                if let Some(s) = st.pcm_queue.pop_front() {
                                    *slot = ((s * gain).clamp(-1.0, 1.0) * 32_767.0) as i16;
                                } else {
                                    *slot = 0;
                                    had_underrun = true;
                                }
                            }
                        }
                    }
                    st.frames_written = st.frames_written.saturating_add(u64::from(avail_frames));
                    let _ = render_client.ReleaseBuffer(avail_frames, 0);
                    state.1.notify_all();
                }
            }
            if had_underrun {
                underruns.fetch_add(1, Ordering::Relaxed);
            }
        }

        if clock_freq > 0 {
            let mut pos: u64 = 0;
            // SAFETY: Valid IAudioClock queried from live IAudioClient; `pos` is stack-allocated.
            #[allow(unsafe_code)]
            if unsafe { clock.GetPosition(&raw mut pos, None) }.is_ok() {
                let (base_ms, anchor, skip) = state.0.lock().map_or((0.0, 0, true), |s| {
                    (s.base_pts_ms, s.hw_pos_anchor, s.pending_reset || s.paused)
                });
                if !skip {
                    // Nếu driver reset position về 0 nhỏ hơn `anchor`, đặt lại neo an toàn.
                    let rel_pos = if pos < anchor {
                        if let Ok(mut s) = state.0.lock() {
                            s.hw_pos_anchor = pos;
                        }
                        0
                    } else {
                        pos.saturating_sub(anchor)
                    };
                    let elapsed_ms = (rel_pos as f64) * 1000.0 / (clock_freq as f64);
                    let micros = ((base_ms + elapsed_ms).max(0.0) * 1000.0) as u64;
                    hw_clock_ms.store(micros, Ordering::Release);
                }
            }
        }

        thread::sleep(Duration::from_millis(8));
    }

    // SAFETY: Stopping IAudioClient cleanly before releasing COM interfaces.
    #[allow(unsafe_code)]
    unsafe {
        let _ = client.Stop();
    }
    drop(clock);
    drop(render_client);
    drop(client);
    if com_ok {
        // SAFETY: Balanced with CoInitializeEx above.
        #[allow(unsafe_code)]
        unsafe {
            CoUninitialize();
        }
    }
}

fn init_wasapi() -> Result<
    (
        IAudioClient,
        IAudioRenderClient,
        IAudioClock,
        MixFormatKind,
        u32,
        u32,
        u32,
    ),
    MediaError,
> {
    // SAFETY: Standard WASAPI shared-mode default render endpoint initialization.
    #[allow(unsafe_code)]
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| MediaError::Audio(format!("IMMDeviceEnumerator: {e}")))?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| MediaError::Audio(format!("GetDefaultAudioEndpoint: {e}")))?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| MediaError::Audio(format!("Activate IAudioClient: {e}")))?;
        let fmt_ptr: *mut WAVEFORMATEX = client
            .GetMixFormat()
            .map_err(|e| MediaError::Audio(format!("GetMixFormat: {e}")))?;
        if fmt_ptr.is_null() {
            return Err(MediaError::Audio(String::from("null mix format")));
        }
        let dev_rate = (*fmt_ptr).nSamplesPerSec;
        let dev_ch = u32::from((*fmt_ptr).nChannels);
        let fmt_tag = (*fmt_ptr).wFormatTag;
        let bits = (*fmt_ptr).wBitsPerSample;
        let mix_fmt = if fmt_tag == WAVE_FORMAT_IEEE_FLOAT_TAG
            || (fmt_tag == WAVE_FORMAT_EXTENSIBLE_TAG && bits == 32)
        {
            MixFormatKind::Float32
        } else if fmt_tag == WAVE_FORMAT_PCM_TAG && bits == 16 {
            MixFormatKind::Pcm16
        } else {
            MixFormatKind::Float32
        };

        let init_res = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            0,
            1_000_000, // 100 ms shared buffer
            0,
            fmt_ptr,
            None,
        );
        CoTaskMemFree(Some(fmt_ptr.cast()));
        init_res.map_err(|e| MediaError::Audio(format!("IAudioClient::Initialize: {e}")))?;

        let buf_frames = client
            .GetBufferSize()
            .map_err(|e| MediaError::Audio(format!("GetBufferSize: {e}")))?;
        let render_client: IAudioRenderClient = client
            .GetService()
            .map_err(|e| MediaError::Audio(format!("GetService(IAudioRenderClient): {e}")))?;
        let clock: IAudioClock = client
            .GetService()
            .map_err(|e| MediaError::Audio(format!("GetService(IAudioClock): {e}")))?;
        Ok((
            client,
            render_client,
            clock,
            mix_fmt,
            dev_rate,
            dev_ch,
            buf_frames,
        ))
    }
}

fn resample_and_remix(
    input: &[f32],
    in_rate: u32,
    in_ch: u32,
    out_rate: u32,
    out_ch: u32,
) -> Vec<f32> {
    let in_ch_u = in_ch.max(1) as usize;
    let out_ch_u = out_ch.max(1) as usize;
    let in_frames = input.len() / in_ch_u;
    if in_frames == 0 {
        return Vec::new();
    }
    if in_rate == out_rate && in_ch == out_ch {
        return input.to_vec();
    }
    let ratio = f64::from(in_rate) / f64::from(out_rate.max(1));
    let out_frames = ((in_frames as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_frames * out_ch_u);
    for of in 0..out_frames {
        let src_pos = (of as f64) * ratio;
        let idx0 = (src_pos.floor() as usize).min(in_frames - 1);
        let idx1 = (idx0 + 1).min(in_frames - 1);
        let frac = (src_pos - idx0 as f64) as f32;
        for oc in 0..out_ch_u {
            let ic = oc.min(in_ch_u - 1);
            let s0 = input[idx0 * in_ch_u + ic];
            let s1 = input[idx1 * in_ch_u + ic];
            out.push(s0 + (s1 - s0) * frac);
        }
    }
    out
}
