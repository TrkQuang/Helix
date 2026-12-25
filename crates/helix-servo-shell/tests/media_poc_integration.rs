//! Stage 5 & 10 real out-of-process Media `PoC`, lifecycle, and security negative tests.
#![cfg(all(feature = "servo-engine", windows))]

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use helix_media::limits::{MAX_CONCURRENT_PLAYERS, MAX_FRAME_MSG_BYTES};
use helix_media::pipe::{connect_dual_pipe, generate_auth_token, unique_local_pipe_name};
use helix_media::protocol::{
    encode_token_hex, read_event, write_command, write_frame, MediaCommand, MediaEvent,
    MediaPlaybackState, AUTH_TOKEN_LEN, PROTOCOL_VERSION,
};
use helix_media::{
    generate_test_mp4, generate_test_wav, MediaBroker, MediaLimits, MediaPlayerMetrics,
};

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

fn frame_hash(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

fn temp_asset(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("helix-phase14-tests");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(name)
}

#[test]
#[allow(clippy::too_many_lines)]
fn real_mp4_and_wav_playback_pause_seek_stop_and_cleanup() {
    let mp4_path = temp_asset("poc_480p.mp4");
    let wav_path = temp_asset("poc_440hz.wav");
    generate_test_mp4(&mp4_path, 854, 480, 30, 1.5).expect("generate 480p H.264+AAC MP4");
    generate_test_wav(&wav_path, 48_000, 0.8).expect("generate 48kHz PCM WAV");
    let mp4_bytes = std::fs::read(&mp4_path).expect("read MP4");
    let wav_bytes = std::fs::read(&wav_path).expect("read WAV");
    assert!(mp4_bytes.len() > 1024);
    assert!(wav_bytes.len() > 1024);

    let broker = MediaBroker::new(exe_path());
    // Lazy spawn guarantee: zero utility process until media is requested.
    assert!(!broker.stats().running);

    let player = broker
        .create_player(true, true)
        .expect("create isolated player");
    assert!(broker.stats().running);
    player.push_data(&mp4_bytes).expect("push MP4");
    player.end_of_stream().expect("eof MP4");
    player.play().expect("play MP4");

    let mut got_meta = false;
    let mut saw_playing = false;
    let mut frame_hashes = Vec::new();
    let mut metrics: Option<MediaPlayerMetrics> = None;
    let mut saw_pause = false;
    let mut saw_seek_done = false;
    let mut sent_pause_seek = false;

    let deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < deadline {
        let Some(ev) = player.recv_timeout(Duration::from_millis(500)) else {
            continue;
        };
        match ev {
            MediaEvent::Metadata { metadata, .. } => {
                assert!(metadata.has_video, "expected H.264 video track");
                assert!(metadata.has_audio, "expected AAC audio track");
                assert_eq!((metadata.width, metadata.height), (854, 480));
                assert!(metadata.duration_ms.unwrap_or(0) >= 1000);
                got_meta = true;
            }
            MediaEvent::StateChanged { state, .. } => {
                if state == MediaPlaybackState::Playing {
                    saw_playing = true;
                } else if state == MediaPlaybackState::Paused {
                    saw_pause = true;
                }
            }
            MediaEvent::VideoFrame {
                width,
                height,
                bgra,
                ..
            } => {
                assert_eq!((width, height), (854, 480));
                assert_eq!(bgra.len(), 854 * 480 * 4);
                let h = frame_hash(&bgra);
                if frame_hashes.last().copied() != Some(h) {
                    frame_hashes.push(h);
                }
                if frame_hashes.len() == 4 && !sent_pause_seek {
                    sent_pause_seek = true;
                    player.pause().expect("pause");
                    player.set_volume(0.5).expect("volume");
                    player.set_mute(true).expect("mute");
                    player.seek(0.25).expect("seek");
                    player.play().expect("resume");
                }
            }
            MediaEvent::SeekDone { .. } => {
                saw_seek_done = true;
            }
            MediaEvent::Metrics(m) => {
                metrics = Some(m);
            }
            MediaEvent::EndOfStream { .. } => break,
            MediaEvent::Error { message, .. } => panic!("unexpected MP4 playback error: {message}"),
            _ => {}
        }
    }

    assert!(got_meta, "missing MP4 metadata");
    assert!(saw_playing, "missing Playing state");
    assert!(
        frame_hashes.len() >= 3,
        "expected >= 3 distinct animated frames (not static), got {}",
        frame_hashes.len()
    );
    assert!(saw_pause, "missing Paused state transition");
    assert!(saw_seek_done, "missing SeekDone event");
    let m = metrics.expect("expected metrics at EOS");
    assert!(
        m.decoded_frames >= 10,
        "decoded_frames={}",
        m.decoded_frames
    );
    eprintln!(
        "MP4_POC_OK: init={:.1}ms first_frame={:.1}ms audio_start={:.1}ms decoded={} dropped={} underruns={} avg_drift={:.1}ms hw={}",
        m.init_ms,
        m.first_frame_ms,
        m.audio_start_ms,
        m.decoded_frames,
        m.dropped_frames,
        m.audio_underruns,
        m.avg_abs_drift_ms,
        m.hardware_decode
    );
    player.stop().expect("stop MP4");
    drop(player);

    // Real WAV PCM audio-only playback test.
    let wav_player = broker.create_player(true, true).expect("create WAV player");
    wav_player.push_data(&wav_bytes).expect("push WAV");
    wav_player.end_of_stream().expect("eof WAV");
    wav_player.play().expect("play WAV");
    let mut wav_meta = false;
    let mut wav_eos = false;
    let wav_deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < wav_deadline {
        let Some(ev) = wav_player.recv_timeout(Duration::from_millis(500)) else {
            continue;
        };
        match ev {
            MediaEvent::Metadata { metadata, .. } => {
                assert!(metadata.has_audio);
                assert_eq!(metadata.audio_sample_rate, 48_000);
                wav_meta = true;
            }
            MediaEvent::EndOfStream { .. } => {
                wav_eos = true;
                break;
            }
            MediaEvent::Error { message, .. } => panic!("unexpected WAV error: {message}"),
            _ => {}
        }
    }
    assert!(wav_meta, "missing WAV metadata");
    assert!(wav_eos, "missing WAV EOS");
    drop(wav_player);

    broker.shutdown();
    assert!(!broker.stats().running);
    let _ = std::fs::remove_file(&mp4_path);
    let _ = std::fs::remove_file(&wav_path);
}

#[test]
#[allow(clippy::too_many_lines)]
fn security_negative_tests_auth_malformed_limits_and_crash_recovery() {
    // 1. Unauthorized AuthHello with wrong 32-byte token must be rejected cleanly.
    let pipe = unique_local_pipe_name("unauth-test");
    let real_tok = generate_auth_token().unwrap();
    let real_hex = encode_token_hex(&real_tok);
    let mut child = Command::new(exe_path())
        .arg("--media-process")
        .arg(&pipe)
        .arg(&real_hex)
        .spawn()
        .expect("spawn utility for unauth test");
    let (mut w, mut r) = connect_dual_pipe(&pipe, Duration::from_secs(5)).expect("connect");
    let mut wrong_tok = [0_u8; AUTH_TOKEN_LEN];
    wrong_tok[0] = real_tok[0] ^ 0xFF;
    write_command(
        &mut w,
        &MediaCommand::AuthHello {
            version: PROTOCOL_VERSION,
            token: wrong_tok,
        },
    )
    .expect("send bad AuthHello");
    match read_event(&mut r, &MediaLimits::default()) {
        Ok(MediaEvent::AuthAck { ok: false, .. }) => {}
        other => panic!("expected AuthAck(ok=false), got {other:?}"),
    }
    let status = child.wait().expect("wait rejected child");
    assert!(!status.success(), "unauthorized utility must exit non-zero");

    // 2. Oversized IPC frame header rejected before allocation.
    let pipe2 = unique_local_pipe_name("oversized-test");
    let tok2 = generate_auth_token().unwrap();
    let mut child2 = Command::new(exe_path())
        .arg("--media-process")
        .arg(&pipe2)
        .arg(encode_token_hex(&tok2))
        .spawn()
        .expect("spawn utility for oversized test");
    let (mut w2, mut r2) = connect_dual_pipe(&pipe2, Duration::from_secs(5)).expect("connect");
    write_command(
        &mut w2,
        &MediaCommand::AuthHello {
            version: PROTOCOL_VERSION,
            token: tok2,
        },
    )
    .unwrap();
    assert!(matches!(
        read_event(&mut r2, &MediaLimits::default()),
        Ok(MediaEvent::AuthAck { ok: true, .. })
    ));
    let huge_len = (MAX_FRAME_MSG_BYTES + 4096) as u32;
    let _ = std::io::Write::write_all(&mut w2, &huge_len.to_le_bytes());
    let _ = std::io::Write::flush(&mut w2);
    let _ = read_event(&mut r2, &MediaLimits::default());
    let st2 = child2.wait().expect("wait oversized child");
    assert!(!st2.success(), "oversized message must abort cleanly");

    // 3. Invalid raw opcode rejected cleanly.
    let pipe3 = unique_local_pipe_name("bad-opcode");
    let tok3 = generate_auth_token().unwrap();
    let mut child3 = Command::new(exe_path())
        .arg("--media-process")
        .arg(&pipe3)
        .arg(encode_token_hex(&tok3))
        .spawn()
        .expect("spawn utility for bad opcode");
    let (mut w3, mut r3) = connect_dual_pipe(&pipe3, Duration::from_secs(5)).expect("connect");
    write_command(
        &mut w3,
        &MediaCommand::AuthHello {
            version: PROTOCOL_VERSION,
            token: tok3,
        },
    )
    .unwrap();
    assert!(matches!(
        read_event(&mut r3, &MediaLimits::default()),
        Ok(MediaEvent::AuthAck { ok: true, .. })
    ));
    write_frame(&mut w3, &[0xFE, 0x01, 0x02], 1024).unwrap();
    assert!(matches!(
        read_event(&mut r3, &MediaLimits::default()),
        Ok(MediaEvent::Error { .. })
    ));
    let _ = child3.wait();

    // 4. Malformed garbage MP4, concurrent player limit, and forced crash recovery + respawn.
    let broker = MediaBroker::new(exe_path());
    let bad = broker.create_player(true, false).expect("bad player");
    bad.push_data(b"ftypFAKEGARBAGE\x00\xFF\xDE\xAD\xBE\xEF")
        .unwrap();
    bad.end_of_stream().unwrap();
    bad.play().unwrap();
    let mut saw_err = false;
    let dl = Instant::now() + Duration::from_secs(5);
    while Instant::now() < dl {
        if let Some(MediaEvent::Error { .. }) = bad.recv_timeout(Duration::from_millis(300)) {
            saw_err = true;
            break;
        }
    }
    assert!(
        saw_err,
        "malformed MP4 must yield Error without crashing utility"
    );
    drop(bad);

    // Resource exhaustion: exceed MAX_CONCURRENT_PLAYERS cleanly.
    let mut live_players = Vec::new();
    for _ in 0..MAX_CONCURRENT_PLAYERS {
        live_players.push(broker.create_player(true, false).expect("within limit"));
    }
    let extra = broker.create_player(true, false).expect("extra request");
    let mut saw_limit_err = false;
    let ldl = Instant::now() + Duration::from_secs(3);
    while Instant::now() < ldl {
        if let Some(MediaEvent::Error { message, .. }) =
            extra.recv_timeout(Duration::from_millis(200))
        {
            if message.contains("limit exceeded") {
                saw_limit_err = true;
                break;
            }
        }
    }
    assert!(saw_limit_err, "expected concurrent player limit error");
    drop(extra);
    drop(live_players);

    // Forced crash recovery + automatic respawn.
    let old_pid = broker
        .terminate_utility_for_test()
        .expect("utility must be running");
    std::thread::sleep(Duration::from_millis(300));
    let caps = broker
        .query_capabilities()
        .expect("broker must respawn automatically after utility crash");
    assert!(caps.sandboxed_probe);
    let broker_state = broker.stats();
    assert!(
        broker_state.spawn_count >= 2,
        "spawn_count={}",
        broker_state.spawn_count
    );
    assert!(
        broker_state.crash_count >= 1,
        "crash_count={}",
        broker_state.crash_count
    );
    assert_ne!(broker_state.utility_pid, Some(old_pid));
    broker.shutdown();
    assert!(!broker.stats().running);
}
