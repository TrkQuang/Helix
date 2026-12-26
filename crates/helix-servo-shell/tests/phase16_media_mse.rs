//! Phase 16 WP C: Real non-DRM media decode, honest codec/MSE/EME probes,
//! concurrent multi-video playback, seek/pause/resume, EOS, and GPU pool cleanup tests.
#![cfg(all(feature = "servo-engine", windows))]
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use helix_media::{
    generate_test_mp4, generate_test_wav, CodecSupportLevel, MediaBroker, MediaEvent,
    MediaMetadata, MediaPlaybackState, MediaPlayerMetrics,
};

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

fn temp_asset(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("helix-phase16-media");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(name)
}

fn drive_to_eos(
    broker: &MediaBroker,
    bytes: &[u8],
    timeout: Duration,
) -> (
    Option<MediaMetadata>,
    MediaPlayerMetrics,
    bool,
    Option<String>,
) {
    let player = broker.create_player(true, false).expect("create player");
    if !bytes.is_empty() {
        player.push_data(bytes).expect("push data");
    }
    player.end_of_stream().expect("end_of_stream");
    player.play().expect("play");

    let mut meta = None;
    let mut metrics = MediaPlayerMetrics::default();
    let mut eos = false;
    let mut err_msg = None;
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let Some(ev) = player.recv_timeout(Duration::from_millis(200)) else {
            continue;
        };
        match ev {
            MediaEvent::Metadata { metadata, .. } => meta = Some(metadata),
            MediaEvent::Metrics(m) => metrics = m,
            MediaEvent::EndOfStream { .. } => {
                eos = true;
                break;
            }
            MediaEvent::Error { message, .. } => {
                err_msg = Some(message);
                break;
            }
            _ => {}
        }
    }
    let _ = player.stop();
    drop(player);
    (meta, metrics, eos, err_msg)
}

#[test]
fn real_mp4_480p_720p_1080p_and_wav_decode() {
    let broker = MediaBroker::new(exe_path());

    for (label, w, h) in [
        ("480p", 854_u32, 480_u32),
        ("720p", 1280_u32, 720_u32),
        ("1080p", 1920_u32, 1080_u32),
    ] {
        let path = temp_asset(&format!("p16_{label}.mp4"));
        generate_test_mp4(&path, w, h, 30, 1.0).expect("generate test mp4");
        let bytes = std::fs::read(&path).expect("read test mp4");
        let _ = std::fs::remove_file(&path);

        let (meta, metrics, eos, err) = drive_to_eos(&broker, &bytes, Duration::from_secs(15));
        let meta = meta.unwrap_or_else(|| panic!("{label} missing metadata; err={err:?}"));
        assert!(
            meta.has_video && meta.has_audio,
            "{label} missing A/V tracks"
        );
        assert_eq!((meta.width, meta.height), (w, h));
        assert!(eos, "{label} did not reach EOS; err={err:?}");
        assert!(
            metrics.decoded_frames >= 10,
            "{label} decoded too few frames: {}",
            metrics.decoded_frames
        );
        println!(
            "P16_MEDIA_DECODE {label}: {}x{} decoded={} dropped={} hw={} eos={eos}",
            meta.width,
            meta.height,
            metrics.decoded_frames,
            metrics.dropped_frames,
            metrics.hardware_decode
        );
    }

    let wav_path = temp_asset("p16_48k.wav");
    generate_test_wav(&wav_path, 48_000, 0.5).expect("generate wav");
    let wav_bytes = std::fs::read(&wav_path).expect("read wav");
    let _ = std::fs::remove_file(&wav_path);

    let (wav_meta, _wav_metrics, wav_eos, wav_err) =
        drive_to_eos(&broker, &wav_bytes, Duration::from_secs(10));
    let wav_meta = wav_meta.unwrap_or_else(|| panic!("WAV missing metadata; err={wav_err:?}"));
    assert!(wav_meta.has_audio && !wav_meta.has_video);
    assert!(wav_eos, "WAV did not reach EOS; err={wav_err:?}");

    let snap = broker.gpu_registry().snapshot();
    assert_eq!(snap.active_pools, 0, "expected active_pools=0 after decode");
    assert_eq!(snap.in_use_slots, 0, "expected in_use_slots=0 after decode");
    broker.shutdown();
    assert!(!broker.stats().running);
}

#[test]
fn honest_codec_and_mse_eme_drm_matrix() {
    let broker = MediaBroker::new(exe_path());
    let caps = broker.query_capabilities().expect("query capabilities");
    assert!(
        caps.sandboxed_probe,
        "capability probe must run inside sandbox"
    );

    for probe in [
        "video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\"",
        "audio/mp4; codecs=\"mp4a.40.2\"",
        "audio/wav",
        "video/webm",
        "video/webm; codecs=\"vp8, vorbis\"",
        "video/webm; codecs=\"vp9, opus\"",
        "audio/ogg; codecs=\"opus\"",
        "video/mp4; codecs=\"av01.0.04M.08\"",
    ] {
        let level = caps.can_play_type(probe);
        println!("P16_CODEC_PROBE {probe} => {:?}", level.as_html_str());
    }

    // Verified non-DRM baseline formats must succeed honestly.
    assert_eq!(
        caps.can_play_type("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\""),
        CodecSupportLevel::Probably
    );
    assert_eq!(caps.can_play_type("audio/wav"), CodecSupportLevel::Probably);

    // WebM container is unverified end-to-end in WMF pipeline: never overclaim "probably".
    assert_ne!(
        caps.can_play_type("video/webm; codecs=\"vp9, opus\""),
        CodecSupportLevel::Probably
    );
    assert_ne!(
        caps.can_play_type("video/webm; codecs=\"vp8, vorbis\""),
        CodecSupportLevel::Probably
    );

    // Adaptive streaming / DRM / unsupported containers must honestly report Unsupported ("").
    for unsupported in [
        "application/vnd.apple.mpegurl",
        "application/dash+xml",
        "video/x-matroska",
        "application/x-widevine",
        "application/x-playready",
        "video/mp4; codecs=\"bogus.99\"",
    ] {
        assert_eq!(
            caps.can_play_type(unsupported),
            CodecSupportLevel::Unsupported,
            "must not fake support for {unsupported}"
        );
        assert_eq!(caps.can_play_type(unsupported).as_html_str(), "");
    }

    let snap = broker.gpu_registry().snapshot();
    assert_eq!(snap.active_pools, 0);
    assert_eq!(snap.in_use_slots, 0);
    broker.shutdown();
}

#[test]
fn multi_video_concurrent_pause_resume_seek_and_cleanup() {
    let mp4_path = temp_asset("p16_concurrent_480p.mp4");
    generate_test_mp4(&mp4_path, 854, 480, 30, 2.0).expect("generate 2s mp4");
    let mp4_bytes = std::fs::read(&mp4_path).expect("read mp4");
    let _ = std::fs::remove_file(&mp4_path);

    let broker = MediaBroker::new(exe_path());
    let p1 = broker.create_player(true, false).expect("create player 1");
    let p2 = broker.create_player(true, false).expect("create player 2");

    for p in [&p1, &p2] {
        p.push_data(&mp4_bytes).expect("push mp4");
        p.end_of_stream().expect("eof");
        p.play().expect("play");
    }

    let mut p1_frames = 0_u64;
    let mut p2_frames = 0_u64;
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(6) && (p1_frames < 5 || p2_frames < 5) {
        if let Some(MediaEvent::VideoFrame { .. } | MediaEvent::GpuFrameReady { .. }) =
            p1.recv_timeout(Duration::from_millis(60))
        {
            p1_frames += 1;
        }
        if let Some(MediaEvent::VideoFrame { .. } | MediaEvent::GpuFrameReady { .. }) =
            p2.recv_timeout(Duration::from_millis(60))
        {
            p2_frames += 1;
        }
    }
    assert!(
        p1_frames >= 3 && p2_frames >= 3,
        "concurrent decode stalled: p1={p1_frames}, p2={p2_frames}"
    );

    // Pause / resume cycle on p1.
    p1.pause().expect("pause p1");
    let mut saw_paused = false;
    let tp = Instant::now();
    while tp.elapsed() < Duration::from_secs(3) {
        if let Some(MediaEvent::StateChanged {
            state: MediaPlaybackState::Paused,
            ..
        }) = p1.recv_timeout(Duration::from_millis(80))
        {
            saw_paused = true;
            break;
        }
    }
    assert!(saw_paused, "p1 did not transition to Paused");
    p1.play().expect("resume p1");

    // Repeated seek cycle on p1 and drive to EOS.
    let mut seeks_done = 0_u32;
    let mut saw_eos = false;
    for target in [1.0_f64, 0.2_f64, 0.0_f64] {
        p1.seek(target).expect("seek p1");
        let ts = Instant::now();
        while ts.elapsed() < Duration::from_secs(4) {
            if let Some(MediaEvent::SeekDone { .. }) = p1.recv_timeout(Duration::from_millis(100)) {
                seeks_done += 1;
                break;
            }
        }
    }
    assert_eq!(seeks_done, 3, "expected 3 SeekDone acknowledgements");

    p1.play().expect("play p1 to EOS");
    let te = Instant::now();
    while te.elapsed() < Duration::from_secs(10) {
        if let Some(MediaEvent::EndOfStream { .. }) = p1.recv_timeout(Duration::from_millis(150)) {
            saw_eos = true;
            break;
        }
    }
    assert!(saw_eos, "p1 did not reach EOS after repeated seeks");

    let _ = p1.stop();
    let _ = p2.stop();
    drop(p1);
    drop(p2);

    let snap = broker.gpu_registry().snapshot();
    assert_eq!(snap.active_pools, 0, "GPU pool leaked: {snap:?}");
    assert_eq!(snap.in_use_slots, 0, "GPU slot leaked: {snap:?}");
    broker.shutdown();
    assert!(!broker.stats().running);
}

#[test]
fn malformed_input_fails_gracefully_and_recovers() {
    let broker = MediaBroker::new(exe_path());
    let garbage = b"NOT_A_VALID_MP4_OR_WAV_STREAM_PHASE16";
    let (_meta, _metrics, eos, err) = drive_to_eos(&broker, garbage, Duration::from_secs(6));
    assert!(!eos, "garbage bytes must not falsely reach EOS");
    assert!(err.is_some(), "garbage bytes must report an Error event");

    // Utility must remain alive and decode valid WAV immediately afterward.
    let wav_path = temp_asset("p16_recover.wav");
    generate_test_wav(&wav_path, 48_000, 0.3).expect("generate recovery wav");
    let wav_bytes = std::fs::read(&wav_path).expect("read recovery wav");
    let _ = std::fs::remove_file(&wav_path);

    let (meta, _m, ok_eos, ok_err) = drive_to_eos(&broker, &wav_bytes, Duration::from_secs(8));
    assert!(
        meta.is_some() && ok_eos && ok_err.is_none(),
        "recovery WAV failed: {ok_err:?}"
    );

    let snap = broker.gpu_registry().snapshot();
    assert_eq!(snap.active_pools, 0);
    assert_eq!(snap.in_use_slots, 0);
    broker.shutdown();
}
