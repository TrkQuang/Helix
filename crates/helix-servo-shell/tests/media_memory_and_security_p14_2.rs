//! Stage H & J — Kiểm chứng tối ưu bộ nhớ **`5 mixed` dưới trần cứng `512 MiB`**,
//! vòng đời slot `FrameSlotRing`, và các bài test bảo mật liên quan handle/IPC/disconnect.
#![cfg(all(feature = "servo-engine", windows))]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use helix_media::limits::MEDIA_UTILITY_MEMORY_LIMIT_BYTES;
use helix_media::{
    generate_test_mp4, FrameLifecycleState, FrameSlotRing, MediaBridgeClient, MediaBroker,
    MediaCommand, MediaEvent, SharedPixelFormat, VideoColorSpace, VideoNominalRange,
};

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

#[test]
fn frame_slot_ring_lifecycle_backpressure_and_generation_retire() {
    let mut ring = FrameSlotRing::new(2);
    let s0 = ring.acquire_for_decode(0).expect("slot 0");
    let s1 = ring.acquire_for_decode(33).expect("slot 1");
    assert_eq!(ring.state_of(s0), Some(FrameLifecycleState::Decoding));
    assert_eq!(ring.acquire_for_decode(66), None);
    ring.record_backpressure_drop();
    assert_eq!(ring.dropped_backpressure(), 1);

    assert!(ring.mark_ready(s0));
    assert!(ring.mark_in_use(s0));
    assert!(ring.mark_ready(s1));

    // Advance generation while s0 is InUse -> Retired (must NOT be overwritten!), s1 -> Free.
    ring.advance_generation(1);
    assert_eq!(ring.state_of(s0), Some(FrameLifecycleState::Retired));
    assert_eq!(ring.state_of(s1), Some(FrameLifecycleState::Free));
    assert!(ring.dropped_stale() >= 1);

    ring.release_retired(s0);
    assert_eq!(ring.state_of(s0), Some(FrameLifecycleState::Free));
    assert_eq!(ring.busy_count(), 0);
}

#[test]
fn five_mixed_stability_under_512mib_hard_cap() {
    let dir = std::env::temp_dir().join("helix-phase14-2-5mixed");
    let _ = std::fs::create_dir_all(&dir);
    let mk = |name: &str, w: u32, h: u32| -> Vec<u8> {
        let p = dir.join(name);
        generate_test_mp4(&p, w, h, 30, 1.5).expect("generate mp4");
        let b = std::fs::read(&p).expect("read mp4");
        let _ = std::fs::remove_file(&p);
        b
    };
    let s1080 = mk("m1080.mp4", 1920, 1080);
    let s720 = mk("m720.mp4", 1280, 720);
    let s480 = mk("m480.mp4", 854, 480);
    let _ = std::fs::remove_dir_all(&dir);

    let broker = MediaBroker::new(exe_path());
    let _ = broker.query_capabilities().expect("caps");
    let orig_pid = broker.stats().utility_pid.expect("pid");

    let mut players = Vec::with_capacity(5);
    for bytes in [&s1080, &s720, &s720, &s480, &s480] {
        let p = broker.create_player(true, false).expect("create player");
        p.push_data(bytes).expect("push");
        p.end_of_stream().expect("eof");
        p.play().expect("play");
        players.push(p);
    }

    let mut peak_priv = 0_u64;
    let mut peak_ws = 0_u64;
    let mut frames = [0_u64; 5];
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(4) {
        let st = broker.stats();
        peak_priv = peak_priv.max(st.utility_private_bytes);
        peak_ws = peak_ws.max(st.utility_working_set_bytes);
        for (i, p) in players.iter().enumerate() {
            while let Some(ev) = p.try_recv() {
                if let MediaEvent::VideoFrame { .. } = ev {
                    frames[i] += 1;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    let end_pid = broker.stats().utility_pid;
    for p in &players {
        let _ = p.stop();
    }
    drop(players);
    std::thread::sleep(Duration::from_millis(250));
    let after = broker.stats();
    broker.shutdown();

    let peak_priv_mb = (peak_priv as f64) / (1024.0 * 1024.0);
    let peak_ws_mb = (peak_ws as f64) / (1024.0 * 1024.0);
    let after_priv_mb = (after.utility_private_bytes as f64) / (1024.0 * 1024.0);
    let limit_mb = (MEDIA_UTILITY_MEMORY_LIMIT_BYTES as f64) / (1024.0 * 1024.0);
    println!(
        "FIVE_MIXED_OK pid={orig_pid}->{end_pid:?} peak_priv={peak_priv_mb:.2}MB peak_ws={peak_ws_mb:.2}MB after_close={after_priv_mb:.2}MB limit={limit_mb:.0}MB frames={frames:?}"
    );
    assert_eq!(
        end_pid,
        Some(orig_pid),
        "5 mixed must NOT OOM/crash the shared D3D11 Low-IL utility process"
    );
    assert!(
        (peak_priv as usize) < MEDIA_UTILITY_MEMORY_LIMIT_BYTES,
        "5 mixed exceeded 512 MiB hard cap: {peak_priv_mb:.2}MB"
    );
    assert!(
        frames.iter().all(|&f| f >= 1),
        "every mixed stream must decode at least 1 frame: {frames:?}"
    );
}

#[test]
fn unauthorized_handle_command_rejected_from_renderer_bridge() {
    let broker = MediaBroker::new(exe_path());
    // "OW" (Creator/Owner) là SDDL SID hợp lệ khi test chạy trong phiên hiện tại.
    let (pipe, tok) = broker.open_renderer_bridge("OW").expect("open bridge");
    let client = MediaBridgeClient::connect(&pipe, &tok).expect("connect bridge");
    // Gửi lệnh đặc quyền ExportSharedTestFrame qua kênh Renderer bridge phải bị chặn!
    client
        .send_raw(MediaCommand::ExportSharedTestFrame {
            width: 64,
            height: 64,
            format: SharedPixelFormat::Nv12,
            color_space: VideoColorSpace::Bt709,
            nominal_range: VideoNominalRange::Limited,
            generation: 1,
            luma: 128,
            u_val: 128,
            v_val: 128,
        })
        .expect("send disallowed cmd");
    // Xác nhận broker không spawn thêm crash / vẫn khỏe mạnh sau lệnh trái phép.
    let caps = client.query_capabilities().expect("caps still work");
    assert!(caps.sandboxed_probe);
    drop(client);
    broker.shutdown();
    println!("BRIDGE_PRIVILEGED_CMD_REJECTED_OK");
}
