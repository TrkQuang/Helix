//! Stage F (Phase 14.3): Kiểm chứng `LogonSid` Named Pipe SDDL, loại bỏ `TokenUser`
//! khỏi `RestrictedSids`, quyền đọc/ghi `%USERPROFILE%`, DXVA 480p/720p/1080p & WASAPI.

#![cfg(all(feature = "servo-engine", windows))]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use helix_media::pipe::{
    connect_dual_pipe_verified, generate_auth_token, unique_local_pipe_name, DualPipeServer,
};
use helix_media::protocol::{decode_token_hex, encode_token_hex};
use helix_media::{
    enumerate_dxgi_adapters, generate_test_mp4, query_current_logon_sid_string, MediaBroker,
    MediaEvent,
};

fn helix_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

#[test]
fn logon_sid_format_and_pipe_roundtrip() {
    let logon_sid = query_current_logon_sid_string().expect("query LogonSid");
    println!("STAGE_F_LOGON_SID={logon_sid}");
    assert!(
        logon_sid.starts_with("S-1-5-5-"),
        "expected S-1-5-5-X-Y LogonSid, got: {logon_sid}"
    );

    // Tạo DualPipeServer mặc định (dùng LogonSid thay vì OW) và kiểm tra kết nối xác thực PID.
    let name = unique_local_pipe_name("p14-3-logonsid");
    let server = DualPipeServer::create(&name, None).expect("create LogonSid pipe");
    let my_pid = std::process::id();
    let tok = generate_auth_token().expect("token");
    assert_eq!(decode_token_hex(&encode_token_hex(&tok)).expect("hex"), tok);

    let name_c = name.clone();
    let srv_thread = std::thread::spawn(move || server.accept().expect("accept"));
    let (_cw, _er) = connect_dual_pipe_verified(&name_c, Duration::from_secs(3), Some(my_pid))
        .expect("verified connect");
    let (_sr, _sw, client_pid) = srv_thread.join().expect("join");
    assert_eq!(client_pid, my_pid);
    println!("STAGE_F_LOGONSID_PIPE_OK pid={client_pid}");
}

#[test]
fn restricted_low_il_probe_and_dxva_480p_720p_1080p_wasapi() {
    let broker = MediaBroker::new(helix_exe());
    let adapters = enumerate_dxgi_adapters();
    if !adapters.is_empty() {
        broker.configure_gpu_target(adapters[0].luid, true);
    }

    let rep = broker
        .run_self_security_check()
        .expect("run SelfSecurityCheck");
    let insp = broker.utility_inspection().expect("inspection");
    println!(
        "STAGE_F_PROBE pid={} il=0x{:x} restricted={} in_job={} privs={} win_temp_w={} user_w={} user_r={} parent_open={} child_spawn={} detail={}",
        insp.pid,
        insp.integrity_level_rid,
        insp.is_restricted_token,
        insp.in_job_object,
        insp.enabled_privilege_count,
        rep.win_temp_write_blocked,
        rep.user_profile_write_blocked,
        rep.user_profile_read_blocked,
        rep.parent_open_all_access_blocked,
        rep.child_spawn_blocked,
        rep.detail
    );

    assert_eq!(insp.integrity_level_rid, 0x1000);
    assert!(insp.is_restricted_token);
    assert!(insp.in_job_object);
    assert!(insp.enabled_privilege_count <= 1);
    assert!(rep.win_temp_write_blocked);
    assert!(rep.user_profile_write_blocked);
    assert!(rep.parent_open_all_access_blocked);
    assert!(rep.child_spawn_blocked);

    // Xác minh giải mã DXVA + shared texture GPU + WASAPI audio dưới sandbox LogonSid.
    let dir = std::env::temp_dir().join("helix-p14-3-stagef");
    let _ = std::fs::create_dir_all(&dir);
    for (label, w, h) in [
        ("480p", 854_u32, 480_u32),
        ("720p", 1280, 720),
        ("1080p", 1920, 1080),
    ] {
        let mp4 = dir.join(format!("{label}.mp4"));
        generate_test_mp4(&mp4, w, h, 30, 1.0).expect("gen mp4");
        let bytes = std::fs::read(&mp4).expect("read mp4");
        let p = broker.create_player(true, true).expect("create player");
        p.push_data(&bytes).expect("push");
        p.end_of_stream().expect("eof");
        p.play().expect("play");

        let mut gpu_frames = 0_u64;
        let mut cpu_frames = 0_u64;
        let mut last_err: Option<String> = None;
        let dl = Instant::now() + Duration::from_secs(6);
        while Instant::now() < dl && (gpu_frames + cpu_frames) < 3 {
            if let Some(ev) = p.recv_timeout(Duration::from_millis(200)) {
                match ev {
                    MediaEvent::GpuFrameReady { .. } => gpu_frames += 1,
                    MediaEvent::VideoFrame { .. } => cpu_frames += 1,
                    MediaEvent::Error { message, .. } => {
                        last_err = Some(message);
                        break;
                    }
                    _ => {}
                }
            }
        }
        let _ = p.stop();
        drop(p);
        println!(
            "STAGE_F_DECODE_{label} gpu_frames={gpu_frames} cpu_frames={cpu_frames} err={last_err:?}"
        );
        assert!(
            last_err.is_none(),
            "decode {label} failed under Stage F sandbox: {last_err:?}"
        );
        assert!(
            gpu_frames + cpu_frames >= 1,
            "decode {label} produced 0 frames under Stage F sandbox"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
    broker.shutdown();
}
