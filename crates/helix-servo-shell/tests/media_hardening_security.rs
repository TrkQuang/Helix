//! Stage K security hardening, IPC negative tests, self-isolation probe,
//! deterministic protocol fuzzing (2,500+ inputs), and clock/limits verification.
#![cfg(all(feature = "servo-engine", windows))]

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use helix_media::limits::MAX_FRAME_MSG_BYTES;
use helix_media::pipe::{connect_dual_pipe, generate_auth_token, unique_local_pipe_name};
use helix_media::protocol::{
    decode_command, decode_event, encode_command, encode_event, encode_token_hex, read_event,
    write_command, MediaCommand, MediaEvent, MediaPlaybackState, AUTH_TOKEN_LEN, PROTOCOL_VERSION,
};
use helix_media::{AvSyncClock, FrameBufferPool, MediaBroker, MediaLimits, SyncDecision};

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

struct Xorshift64(u64);

impl Xorshift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, max_exclusive: usize) -> usize {
        if max_exclusive == 0 {
            0
        } else {
            (self.next_u64() as usize) % max_exclusive
        }
    }

    fn fill_bytes(&mut self, out: &mut [u8]) {
        for b in out.iter_mut() {
            *b = (self.next_u64() & 0xFF) as u8;
        }
    }
}

#[test]
fn live_low_il_sandbox_token_and_self_security_probe() {
    let broker = MediaBroker::new(exe_path());
    let _caps = broker.query_capabilities().expect("spawn & probe caps");

    let insp = broker
        .utility_inspection()
        .expect("utility inspection must be available");
    println!(
        "KERNEL_INSPECT pid={} il=0x{:x} restricted={} in_job={} appcontainer={} strict={} no_child={} enabled_privs={:?}",
        insp.pid,
        insp.integrity_level_rid,
        insp.is_restricted_token,
        insp.in_job_object,
        insp.is_app_container,
        insp.strict_handle_check,
        insp.no_child_process,
        insp.enabled_privilege_names
    );
    assert_eq!(insp.integrity_level_rid, 0x1000, "expected Low IL (0x1000)");
    assert!(
        insp.is_restricted_token,
        "expected TokenIsRestricted == true"
    );
    assert!(insp.in_job_object, "expected utility inside Job Object");
    assert!(
        insp.enabled_privilege_count <= 1,
        "unexpected enabled privileges: {:?}",
        insp.enabled_privilege_names
    );

    let report = broker
        .run_self_security_check()
        .expect("run SelfSecurityCheck inside live Low-IL utility");
    println!(
        "SELF_SECURITY_PROBE win_temp_blocked={} user_profile_blocked={} parent_open_blocked={} child_spawn_blocked={} il=0x{:x} restricted={} in_job={} detail={}",
        report.win_temp_write_blocked,
        report.user_profile_write_blocked,
        report.parent_open_all_access_blocked,
        report.child_spawn_blocked,
        report.self_integrity_rid,
        report.self_is_restricted,
        report.self_in_job,
        report.detail
    );
    assert!(
        report.win_temp_write_blocked,
        "Low-IL utility must be blocked from writing C:\\Windows\\Temp"
    );
    assert!(
        report.user_profile_write_blocked,
        "Low-IL utility must be blocked from writing user profile"
    );
    assert!(
        report.parent_open_all_access_blocked,
        "Low-IL utility must be blocked from OpenProcess(PROCESS_ALL_ACCESS, browser_pid)"
    );
    assert!(
        report.child_spawn_blocked,
        "Low-IL utility must be blocked from spawning cmd.exe"
    );
    assert_eq!(report.self_integrity_rid, 0x1000);
    assert!(report.self_is_restricted);
    assert!(report.self_in_job);

    broker.shutdown();
    assert!(!broker.stats().running);
}

#[test]
fn ipc_replay_duplicate_player_and_invalid_field_rejection() {
    // 1. Duplicate AuthHello replay must close session immediately and exit non-zero.
    let pipe = unique_local_pipe_name("replay-auth");
    let tok = generate_auth_token().expect("token");
    let mut child = Command::new(exe_path())
        .arg("--media-process")
        .arg(&pipe)
        .arg(encode_token_hex(&tok))
        .spawn()
        .expect("spawn utility");
    let (mut w, mut r) = connect_dual_pipe(&pipe, Duration::from_secs(5)).expect("connect");
    let hello = MediaCommand::AuthHello {
        version: PROTOCOL_VERSION,
        token: tok,
    };
    write_command(&mut w, &hello).expect("first hello");
    assert!(matches!(
        read_event(&mut r, &MediaLimits::default()),
        Ok(MediaEvent::AuthAck { ok: true, .. })
    ));
    write_command(&mut w, &hello).expect("replay hello");
    let second_ev = read_event(&mut r, &MediaLimits::default());
    println!("REPLAY_AUTH_RESULT: {second_ev:?}");
    let status = child.wait().expect("wait replay child");
    assert!(
        !status.success(),
        "duplicate AuthHello replay must terminate utility with non-zero exit"
    );

    // 2. Duplicate live CreatePlayer with same player_id must emit Error cleanly.
    let broker = MediaBroker::new(exe_path());
    let p1 = broker.create_player(true, false).expect("create p1");
    let pid_before = broker.stats().utility_pid.expect("utility pid");
    broker
        .send_raw(MediaCommand::CreatePlayer {
            player_id: p1.id(),
            seekable: true,
            enable_audio: false,
        })
        .expect("send duplicate CreatePlayer");
    let mut saw_dup_err = false;
    let dl = Instant::now() + Duration::from_secs(3);
    while Instant::now() < dl {
        if let Some(MediaEvent::Error { message, .. }) = p1.recv_timeout(Duration::from_millis(200))
        {
            if message.to_ascii_lowercase().contains("duplicate")
                || message.to_ascii_lowercase().contains("already")
            {
                println!("DUP_CREATE_PLAYER_REJECTED: {message}");
                saw_dup_err = true;
                break;
            }
        }
    }
    assert!(saw_dup_err, "expected duplicate CreatePlayer error");
    assert_eq!(broker.stats().utility_pid, Some(pid_before));
    drop(p1);
    broker.shutdown();

    // 3. Direct codec rejection of player_id==0, NaN/Inf, 0x0 and 8192x4320 frames, truncation.
    let limits = MediaLimits::default();
    for bad_cmd in [
        vec![0x14, 0, 0, 0, 0, 0, 0, 0, 0], // Play(player_id=0)
        vec![0x12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], // PushData(player_id=0)
        vec![0x1A, 0, 0, 0, 0, 0, 0, 0, 0], // DestroyPlayer(player_id=0)
        {
            // Seek with NaN
            let mut v = vec![0x16];
            v.extend_from_slice(&1_u64.to_le_bytes());
            v.extend_from_slice(&f64::NAN.to_le_bytes());
            v
        },
        {
            // SetVolume with +Inf
            let mut v = vec![0x18];
            v.extend_from_slice(&1_u64.to_le_bytes());
            v.extend_from_slice(&f64::INFINITY.to_le_bytes());
            v
        },
        vec![0x14, 1, 2, 3], // truncated Play
        vec![0xFF],          // invalid opcode
        Vec::new(),          // empty payload
    ] {
        assert!(
            decode_command(&bad_cmd).is_err(),
            "expected decode_command error for {bad_cmd:?}"
        );
    }

    // VideoFrame 0x0 and 8192x4320 (exceeds 4K limit)
    for (w_px, h_px) in [(0_u32, 0_u32), (8192, 4320)] {
        let mut frame = vec![0x22];
        frame.extend_from_slice(&1_u64.to_le_bytes());
        frame.extend_from_slice(&w_px.to_le_bytes());
        frame.extend_from_slice(&h_px.to_le_bytes());
        frame.extend_from_slice(&0_u64.to_le_bytes());
        assert!(
            decode_event(&frame, &limits).is_err(),
            "expected VideoFrame rejection for {w_px}x{h_px}"
        );
    }
    const {
        assert!(MAX_FRAME_MSG_BYTES > 1024);
    }
}

#[test]
fn deterministic_ipc_protocol_fuzz_2500_inputs_zero_panics() {
    let mut rng = Xorshift64(0x1410_CAFE_BABE_1337);
    let limits = MediaLimits::default();

    let seed_cmds = [
        encode_command(&MediaCommand::AuthHello {
            version: PROTOCOL_VERSION,
            token: [0x42; AUTH_TOKEN_LEN],
        })
        .unwrap(),
        encode_command(&MediaCommand::CreatePlayer {
            player_id: 7,
            seekable: true,
            enable_audio: true,
        })
        .unwrap(),
        encode_command(&MediaCommand::Seek {
            player_id: 7,
            position_secs: 1.25,
        })
        .unwrap(),
    ];
    let seed_evts = [
        encode_event(&MediaEvent::StateChanged {
            player_id: 7,
            state: MediaPlaybackState::Playing,
        })
        .unwrap(),
        encode_event(&MediaEvent::Error {
            player_id: 7,
            message: String::from("test err"),
        })
        .unwrap(),
    ];

    let mut cmd_ok = 0_usize;
    let mut evt_ok = 0_usize;
    for i in 0..2500_usize {
        let buf = if i % 2 == 0 {
            let len = rng.next_usize(512);
            let mut b = vec![0_u8; len];
            rng.fill_bytes(&mut b);
            b
        } else {
            let base = if i % 4 == 1 {
                &seed_cmds[i % seed_cmds.len()]
            } else {
                &seed_evts[i % seed_evts.len()]
            };
            let mut b = base.clone();
            if !b.is_empty() {
                let flips = 1 + rng.next_usize(4);
                for _ in 0..flips {
                    let idx = rng.next_usize(b.len());
                    b[idx] ^= (1_u8 << (rng.next_usize(8) as u32)).max(1);
                }
                if i % 6 == 3 {
                    let cut = rng.next_usize(b.len());
                    b.truncate(cut);
                }
            }
            b
        };
        if decode_command(&buf).is_ok() {
            cmd_ok += 1;
        }
        if decode_event(&buf, &limits).is_ok() {
            evt_ok += 1;
        }
    }
    println!("FUZZ_2500_OK: cmd_accepted={cmd_ok} evt_accepted={evt_ok}");
}

#[test]
fn av_sync_clock_drift_stats_and_buffer_pool_limits() {
    let mut clk = AvSyncClock::new();
    clk.reset_to_ms(0.0);
    clk.start();
    let d0 = clk.evaluate_video_frame(0.0, None);
    assert!(matches!(d0, SyncDecision::PresentNow));
    assert_eq!(clk.dropped_frames(), 0);
    assert!(clk.avg_abs_drift_ms().is_finite());
    assert!(clk.median_abs_drift_ms().is_finite());
    assert!(clk.p95_abs_drift_ms().is_finite());
    assert!(clk.drift_slope_ms_per_s().is_finite());

    // Simulate a sequence of audio-master drift samples and verify Median/P95/Max/slope.
    let _ = clk.evaluate_video_frame(10.0, Some(15.0));
    let _ = clk.evaluate_video_frame(30.0, Some(50.0));
    let late = clk.evaluate_video_frame(0.0, Some(200.0));
    assert!(matches!(late, SyncDecision::DropLate));
    assert!(clk.dropped_frames() >= 1);
    assert!(clk.max_abs_drift_ms() >= clk.p95_abs_drift_ms());
    assert!(clk.p95_abs_drift_ms() >= clk.median_abs_drift_ms());

    let mut pool = FrameBufferPool::new(2);
    let b1 = pool.acquire(1024);
    assert_eq!(b1.len(), 1024);
    pool.release(b1);
    let b2 = pool.acquire(1024);
    assert_eq!(b2.len(), 1024);
    pool.clear();

    let limits = MediaLimits::default();
    assert!(limits.validate_video_dimensions(854, 480).is_some());
    assert!(limits.validate_video_dimensions(0, 480).is_none());
    assert!(limits.validate_video_dimensions(8192, 4320).is_none());
}
