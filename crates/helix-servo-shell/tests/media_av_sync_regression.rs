//! Stage C — Bộ kiểm thử hồi quy đồng bộ Âm thanh – Hình ảnh (`BUG-14.1-SYNC-01`).
//!
//! Kiểm chứng toàn bộ vòng đời clock, `WASAPI Stop()+Reset()`, `seek_generation`,
//! `discontinuity`, loại bỏ mẫu âm thanh / khung hình thế hệ cũ và seek lặp 30 giây thực tế.
#![cfg(all(feature = "servo-engine", windows))]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use helix_media::wasapi::WasapiAudioOutput;
use helix_media::{
    generate_test_mp4, AvSyncClock, MediaBroker, MediaEvent, MediaPlaybackState,
    MediaPlayerMetrics, SyncDecision,
};

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

fn load_480p_mp4(name: &str, dur_secs: f32) -> Vec<u8> {
    let dir = std::env::temp_dir().join("helix-phase14-2-avsync");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(name);
    generate_test_mp4(&path, 854, 480, 30, dur_secs).expect("generate 480p H.264+AAC MP4");
    let bytes = std::fs::read(&path).expect("read MP4");
    let _ = std::fs::remove_file(&path);
    bytes
}

#[test]
fn seek_loop_resync_30s() {
    let mp4 = load_480p_mp4("loop_30s.mp4", 3.0);
    let broker = MediaBroker::new(exe_path());
    let player = broker.create_player(true, true).expect("create player");
    player.push_data(&mp4).expect("push");
    player.end_of_stream().expect("eof");
    player.play().expect("play");

    let start = Instant::now();
    let target = Duration::from_secs(32);
    let mut loops = 1_u64;
    let mut last_metrics = MediaPlayerMetrics::default();
    let mut last_pos_s = 0.0_f64;
    let mut max_priv_mb = 0.0_f64;
    let mut min_priv_mb = f64::MAX;

    while start.elapsed() < target {
        if let Some(ev) = player.recv_timeout(Duration::from_millis(200)) {
            match ev {
                MediaEvent::Metrics(m) => {
                    last_metrics = m;
                }
                MediaEvent::Position { position_secs, .. } => {
                    last_pos_s = position_secs;
                }
                MediaEvent::EndOfStream { .. } => {
                    loops += 1;
                    let st = broker.stats();
                    let p_mb = (st.utility_private_bytes as f64) / (1024.0 * 1024.0);
                    max_priv_mb = max_priv_mb.max(p_mb);
                    min_priv_mb = min_priv_mb.min(p_mb);
                    println!(
                        "SEEK_LOOP_30S loop={loops} elapsed={:.1}s decoded={} dropped={} underruns={} avg={:.1}ms med={:.1}ms p95={:.1}ms max={:.1}ms slope={:.3}ms/s priv={p_mb:.2}MB",
                        start.elapsed().as_secs_f64(),
                        last_metrics.decoded_frames,
                        last_metrics.dropped_frames,
                        last_metrics.audio_underruns,
                        last_metrics.avg_abs_drift_ms,
                        last_metrics.median_abs_drift_ms,
                        last_metrics.p95_abs_drift_ms,
                        last_metrics.max_abs_drift_ms,
                        last_metrics.drift_slope_ms_per_s,
                    );
                    player.seek(0.0).expect("seek(0.0)");
                    player.play().expect("resume after seek");
                }
                MediaEvent::Error { message, .. } => panic!("unexpected playback error: {message}"),
                _ => {}
            }
        }
    }

    let _ = player.stop();
    drop(player);
    let end_pid = broker.stats().utility_pid;
    broker.shutdown();
    assert!(!broker.stats().running);
    assert!(loops >= 6, "expected >= 6 full loops in 32s, got {loops}");
    assert!(end_pid.is_some());
    println!(
        "SEEK_LOOP_30S_SUMMARY loops={loops} last_pos={last_pos_s:.2}s decoded={} dropped={} underruns={} med={:.1}ms p95={:.1}ms max={:.1}ms slope={:.3}ms/s priv_min={min_priv_mb:.2}MB priv_max={max_priv_mb:.2}MB",
        last_metrics.decoded_frames,
        last_metrics.dropped_frames,
        last_metrics.audio_underruns,
        last_metrics.median_abs_drift_ms,
        last_metrics.p95_abs_drift_ms,
        last_metrics.max_abs_drift_ms,
        last_metrics.drift_slope_ms_per_s,
    );
    // Xác nhận không còn drift tăng tuyến tính kiểu BUG-14.1-SYNC-01 (-986.6 ms/s / 287,461 ms!).
    assert!(
        last_metrics.drift_slope_ms_per_s.abs() < 50.0,
        "linear drift slope runaway detected: {:.3} ms/s",
        last_metrics.drift_slope_ms_per_s
    );
    assert!(
        last_metrics.max_abs_drift_ms < 5000.0,
        "max drift exploded across loops: {:.1} ms",
        last_metrics.max_abs_drift_ms
    );
}

#[test]
fn seek_middle_resync() {
    let mp4 = load_480p_mp4("seek_mid.mp4", 3.0);
    let broker = MediaBroker::new(exe_path());
    let p = broker.create_player(true, true).expect("create");
    p.push_data(&mp4).unwrap();
    p.end_of_stream().unwrap();
    p.play().unwrap();

    let t0 = Instant::now();
    let mut got_frame = false;
    while t0.elapsed() < Duration::from_secs(5) {
        if let Some(MediaEvent::VideoFrame { .. }) = p.recv_timeout(Duration::from_millis(150)) {
            got_frame = true;
            break;
        }
    }
    assert!(got_frame);
    p.seek(1.5).unwrap();
    let mut seek_pos = None;
    let mut post_frame_pts = None;
    let t1 = Instant::now();
    while t1.elapsed() < Duration::from_secs(6) {
        if let Some(ev) = p.recv_timeout(Duration::from_millis(150)) {
            match ev {
                MediaEvent::SeekDone { position_secs, .. } => seek_pos = Some(position_secs),
                MediaEvent::VideoFrame { pts_ms, .. } if seek_pos.is_some() => {
                    post_frame_pts = Some(pts_ms);
                    break;
                }
                _ => {}
            }
        }
    }
    println!("SEEK_MIDDLE_OK seek_pos={seek_pos:?} post_frame_pts_ms={post_frame_pts:?}");
    assert!(seek_pos.is_some());
    assert!(post_frame_pts.is_some());
    drop(p);
    broker.shutdown();
}

#[test]
fn seek_end_resync() {
    let mp4 = load_480p_mp4("seek_end.mp4", 2.0);
    let broker = MediaBroker::new(exe_path());
    let p = broker.create_player(true, true).expect("create");
    p.push_data(&mp4).unwrap();
    p.end_of_stream().unwrap();
    p.play().unwrap();
    std::thread::sleep(Duration::from_millis(400));

    // Seek sát/quá cuối video phải trả SeekDone + EOS sạch mà không treo.
    p.seek(2.5).unwrap();
    let mut saw_seek_done = false;
    let mut saw_eos = false;
    let dl = Instant::now() + Duration::from_secs(6);
    while Instant::now() < dl {
        if let Some(ev) = p.recv_timeout(Duration::from_millis(150)) {
            match ev {
                MediaEvent::SeekDone { .. } => saw_seek_done = true,
                MediaEvent::EndOfStream { .. } => {
                    saw_eos = true;
                    if saw_seek_done {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    println!("SEEK_END_OK seek_done={saw_seek_done} eos={saw_eos}");
    assert!(saw_seek_done, "missing SeekDone on seek past end");
    assert!(saw_eos, "missing EndOfStream after seek past end");
    drop(p);
    broker.shutdown();
}

#[test]
fn rapid_seek_stress() {
    let mp4 = load_480p_mp4("rapid_seek.mp4", 3.0);
    let broker = MediaBroker::new(exe_path());
    let p = broker.create_player(true, true).expect("create");
    let orig_pid = broker.stats().utility_pid;
    p.push_data(&mp4).unwrap();
    p.end_of_stream().unwrap();
    p.play().unwrap();

    let targets = [0.5, 2.0, 0.0, 1.2, 0.3, 2.2, 0.0, 1.0, 0.2, 1.8, 0.0, 0.8];
    for &t in &targets {
        p.seek(t).unwrap();
    }
    let mut seek_acks = 0_usize;
    let dl = Instant::now() + Duration::from_secs(10);
    while Instant::now() < dl && seek_acks < targets.len() {
        if let Some(MediaEvent::SeekDone { .. }) = p.recv_timeout(Duration::from_millis(150)) {
            seek_acks += 1;
        }
    }
    println!("RAPID_SEEK_STRESS acks={seek_acks}/{}", targets.len());
    assert_eq!(seek_acks, targets.len(), "not all rapid seeks completed");
    assert_eq!(broker.stats().utility_pid, orig_pid);
    drop(p);
    broker.shutdown();
}

#[test]
fn seek_while_paused() {
    let mp4 = load_480p_mp4("seek_paused.mp4", 3.0);
    let broker = MediaBroker::new(exe_path());
    let p = broker.create_player(true, true).expect("create");
    p.push_data(&mp4).unwrap();
    p.end_of_stream().unwrap();

    // Đợi frame #0 ở trạng thái Paused rồi seek khi vẫn đang pause.
    let mut saw_frame0 = false;
    let dl0 = Instant::now() + Duration::from_secs(6);
    while Instant::now() < dl0 {
        if let Some(MediaEvent::VideoFrame { .. }) = p.recv_timeout(Duration::from_millis(150)) {
            saw_frame0 = true;
            break;
        }
    }
    assert!(saw_frame0);
    p.seek(1.0).unwrap();
    let mut saw_seek_frame = false;
    let mut saw_seek_done = false;
    let mut turned_playing = false;
    let dl1 = Instant::now() + Duration::from_secs(6);
    while Instant::now() < dl1 {
        if let Some(ev) = p.recv_timeout(Duration::from_millis(150)) {
            match ev {
                MediaEvent::VideoFrame { .. } => saw_seek_frame = true,
                MediaEvent::SeekDone { .. } => {
                    saw_seek_done = true;
                    break;
                }
                MediaEvent::StateChanged {
                    state: MediaPlaybackState::Playing,
                    ..
                } => turned_playing = true,
                _ => {}
            }
        }
    }
    println!(
        "SEEK_WHILE_PAUSED frame={saw_seek_frame} done={saw_seek_done} playing={turned_playing}"
    );
    assert!(saw_seek_done);
    assert!(saw_seek_frame, "seek_while_paused must emit updated frame");
    assert!(!turned_playing, "seek_while_paused must stay paused");
    drop(p);
    broker.shutdown();
}

#[test]
fn seek_after_resume() {
    let mp4 = load_480p_mp4("seek_resume.mp4", 3.0);
    let broker = MediaBroker::new(exe_path());
    let p = broker.create_player(true, true).expect("create");
    p.push_data(&mp4).unwrap();
    p.end_of_stream().unwrap();
    p.play().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    p.pause().unwrap();
    std::thread::sleep(Duration::from_millis(150));
    p.play().unwrap();
    p.seek(0.2).unwrap();

    let mut saw_done = false;
    let mut saw_eos = false;
    let dl = Instant::now() + Duration::from_secs(8);
    while Instant::now() < dl {
        if let Some(ev) = p.recv_timeout(Duration::from_millis(150)) {
            match ev {
                MediaEvent::SeekDone { .. } => saw_done = true,
                MediaEvent::EndOfStream { .. } => {
                    saw_eos = true;
                    break;
                }
                MediaEvent::Error { message, .. } => panic!("unexpected error: {message}"),
                _ => {}
            }
        }
    }
    println!("SEEK_AFTER_RESUME done={saw_done} eos={saw_eos}");
    assert!(saw_done && saw_eos);
    drop(p);
    broker.shutdown();
}

#[test]
fn seek_during_audio_buffering() {
    let mp4 = load_480p_mp4("seek_buf.mp4", 2.0);
    let broker = MediaBroker::new(exe_path());
    let p = broker.create_player(true, true).expect("create");
    p.push_data(&mp4).unwrap();
    p.end_of_stream().unwrap();
    p.play().unwrap();
    // Seek ngay lập tức trong khi audio pre-roll vừa bắt đầu.
    p.seek(0.0).unwrap();

    let mut saw_done = false;
    let mut metrics = MediaPlayerMetrics::default();
    let dl = Instant::now() + Duration::from_secs(8);
    while Instant::now() < dl {
        if let Some(ev) = p.recv_timeout(Duration::from_millis(150)) {
            match ev {
                MediaEvent::SeekDone { .. } => saw_done = true,
                MediaEvent::Metrics(m) => metrics = m,
                MediaEvent::EndOfStream { .. } => break,
                _ => {}
            }
        }
    }
    println!(
        "SEEK_DURING_BUFFERING done={saw_done} dropped={} underruns={}",
        metrics.dropped_frames, metrics.audio_underruns
    );
    assert!(saw_done);
    drop(p);
    broker.shutdown();
}

#[test]
fn seek_after_media_process_restart() {
    let mp4 = load_480p_mp4("seek_restart.mp4", 2.0);
    let broker = MediaBroker::new(exe_path());
    let p1 = broker.create_player(true, true).expect("p1");
    p1.push_data(&mp4).unwrap();
    p1.end_of_stream().unwrap();
    p1.play().unwrap();
    let _ = p1.recv_timeout(Duration::from_millis(500));
    let dead_pid = broker.terminate_utility_for_test().expect("kill utility");
    drop(p1);
    std::thread::sleep(Duration::from_millis(300));

    let p2 = broker.create_player(true, true).expect("p2 respawn");
    let new_pid = broker.stats().utility_pid.expect("new pid");
    assert_ne!(dead_pid, new_pid);
    p2.push_data(&mp4).unwrap();
    p2.end_of_stream().unwrap();
    p2.play().unwrap();
    p2.seek(0.5).unwrap();
    let mut saw_done = false;
    let dl = Instant::now() + Duration::from_secs(8);
    while Instant::now() < dl {
        if let Some(MediaEvent::SeekDone { .. }) = p2.recv_timeout(Duration::from_millis(150)) {
            saw_done = true;
            break;
        }
    }
    println!("SEEK_AFTER_RESTART dead={dead_pid} new={new_pid} done={saw_done}");
    assert!(saw_done);
    drop(p2);
    broker.shutdown();
}

#[test]
fn old_frame_generation_rejection() {
    let mut clk = AvSyncClock::new();
    clk.start();
    clk.begin_seek(1000.0, 2);
    assert_eq!(clk.seek_generation(), 2);
    assert!(clk.is_discontinuity());

    // Frame từ generation 0 và 1 phải bị loại bỏ mà không tăng dropped_frames hay drift.
    assert_eq!(
        clk.evaluate_video_frame_gen(500.0, 0, Some(1000.0)),
        SyncDecision::DropStaleGeneration
    );
    assert_eq!(
        clk.evaluate_video_frame_gen(900.0, 1, Some(1000.0)),
        SyncDecision::DropStaleGeneration
    );
    assert_eq!(clk.stale_frames_dropped(), 2);
    assert_eq!(clk.dropped_frames(), 0);
    assert_eq!(clk.max_abs_drift_ms(), 0.0);

    // Frame đầu tiên đúng generation 2 xóa cờ discontinuity.
    assert_eq!(
        clk.evaluate_video_frame_gen(1000.0, 2, Some(1000.0)),
        SyncDecision::PresentNow
    );
    assert!(!clk.is_discontinuity());
}

#[test]
fn old_audio_sample_rejection() {
    let Ok(audio) = WasapiAudioOutput::start(48_000, 2) else {
        println!("WASAPI_UNAVAILABLE: skipping old_audio_sample_rejection");
        return;
    };
    audio.pause();
    audio.flush_and_reset_clock(0.0, 3);
    assert_eq!(audio.current_generation(), 3);
    assert_eq!(audio.queued_sample_count(), 0);

    let samples = vec![0.1_f32; 960];
    assert!(
        !audio.push_samples_for_generation(&samples, 1),
        "stale gen 1 samples must be rejected"
    );
    assert!(
        !audio.push_samples_for_generation(&samples, 2),
        "stale gen 2 samples must be rejected"
    );
    assert_eq!(audio.queued_sample_count(), 0);

    assert!(
        audio.push_samples_for_generation(&samples, 3),
        "current gen 3 samples must be accepted"
    );
    assert_eq!(audio.queued_sample_count(), 960);
    audio.flush_and_reset_clock(500.0, 4);
    assert_eq!(audio.queued_sample_count(), 0);
    println!("OLD_AUDIO_SAMPLE_REJECTION_OK gen=3->4");
}

#[test]
fn repeated_pause_resume_sync() {
    let mp4 = load_480p_mp4("pause_resume.mp4", 3.0);
    let broker = MediaBroker::new(exe_path());
    let p = broker.create_player(true, true).expect("create");
    p.push_data(&mp4).unwrap();
    p.end_of_stream().unwrap();
    p.play().unwrap();

    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(220));
        p.pause().unwrap();
        std::thread::sleep(Duration::from_millis(120));
        p.play().unwrap();
    }

    let mut metrics = MediaPlayerMetrics::default();
    let dl = Instant::now() + Duration::from_secs(8);
    while Instant::now() < dl {
        if let Some(ev) = p.recv_timeout(Duration::from_millis(150)) {
            match ev {
                MediaEvent::Metrics(m) => metrics = m,
                MediaEvent::EndOfStream { .. } => break,
                MediaEvent::Error { message, .. } => panic!("unexpected error: {message}"),
                _ => {}
            }
        }
    }
    println!(
        "REPEATED_PAUSE_RESUME_OK decoded={} dropped={} underruns={} med={:.1}ms p95={:.1}ms max={:.1}ms",
        metrics.decoded_frames,
        metrics.dropped_frames,
        metrics.audio_underruns,
        metrics.median_abs_drift_ms,
        metrics.p95_abs_drift_ms,
        metrics.max_abs_drift_ms,
    );
    assert!(metrics.decoded_frames >= 10);
    drop(p);
    broker.shutdown();
}
