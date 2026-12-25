//! Stage H (Phase 14.3): Kiểm thử thu hồi Media Utility Process rảnh theo `idle_ttl`.

#![cfg(all(feature = "servo-engine", windows))]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use helix_media::{generate_test_mp4, MediaBroker, MediaEvent};

fn helix_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

fn tiny_mp4(tag: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("helix-p14-3-stageh-{tag}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("tiny.mp4");
    generate_test_mp4(&path, 320, 180, 30, 1.5).expect("gen mp4");
    let bytes = std::fs::read(&path).expect("read mp4");
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

#[test]
fn idle_startup_zero_spawn_and_zero_bytes() {
    let broker = MediaBroker::new(helix_exe());
    assert_eq!(broker.idle_ttl(), Duration::from_secs(15));
    let st = broker.stats();
    assert!(!st.running);
    assert_eq!(st.spawn_count, 0);
    assert_eq!(st.recycle_count, 0);
    assert_eq!(st.utility_private_bytes, 0);
    println!("STAGE_H_IDLE_STARTUP_OK");
}

#[test]
fn recycle_after_close_and_immediate_reopen() {
    let mp4 = tiny_mp4("recycle");
    let broker = MediaBroker::new(helix_exe());
    broker.set_idle_ttl(Duration::from_millis(400));

    let p = broker.create_player(true, false).expect("create");
    p.push_data(&mp4).expect("push");
    p.end_of_stream().expect("eof");
    p.play().expect("play");
    assert!(broker.stats().running);
    let first_pid = broker.stats().utility_pid.expect("pid 1");
    drop(p);

    // Đợi watchdog thu hồi sạch khi cả 5 invariant đều rỗng.
    let dl = Instant::now() + Duration::from_secs(4);
    while broker.stats().running && Instant::now() < dl {
        std::thread::sleep(Duration::from_millis(50));
    }
    let after = broker.stats();
    assert!(!after.running, "utility must be recycled after idle_ttl");
    assert_eq!(after.utility_private_bytes, 0);
    assert_eq!(after.recycle_count, 1);

    // Mở lại ngay sau khi recycle -> spawn tiến trình mới thành công.
    let p2 = broker.create_player(true, false).expect("reopen");
    let second_pid = broker.stats().utility_pid.expect("pid 2");
    assert!(broker.stats().running);
    assert_eq!(broker.stats().spawn_count, 2);
    drop(p2);
    broker.shutdown();
    println!(
        "STAGE_H_RECYCLE_REOPEN_OK pid1={first_pid} pid2={second_pid} recycles={}",
        after.recycle_count
    );
}

#[test]
fn active_player_never_interrupted_past_ttl() {
    let mp4 = tiny_mp4("active");
    let broker = MediaBroker::new(helix_exe());
    broker.set_idle_ttl(Duration::from_millis(300));

    let p = broker.create_player(true, false).expect("create");
    p.push_data(&mp4).expect("push");
    p.end_of_stream().expect("eof");
    p.play().expect("play");
    let orig_pid = broker.stats().utility_pid.expect("pid");

    // Giữ player mở lâu gấp >3× idle_ttl -> TUYỆT ĐỐI không được recycle.
    let until = Instant::now() + Duration::from_millis(1100);
    let mut saw_frame = false;
    while Instant::now() < until {
        if let Some(ev) = p.recv_timeout(Duration::from_millis(100)) {
            if matches!(
                ev,
                MediaEvent::VideoFrame { .. } | MediaEvent::GpuFrameReady { .. }
            ) {
                saw_frame = true;
            }
        }
    }
    let mid = broker.stats();
    assert!(mid.running, "active player must keep utility alive");
    assert_eq!(mid.utility_pid, Some(orig_pid));
    assert_eq!(mid.recycle_count, 0);
    assert!(saw_frame, "player must keep decoding frames past idle_ttl");

    drop(p);
    // Sau khi đóng, utility phải tự recycle đúng.
    let dl = Instant::now() + Duration::from_secs(4);
    while broker.stats().running && Instant::now() < dl {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!broker.stats().running);
    assert_eq!(broker.stats().recycle_count, 1);
    println!("STAGE_H_ACTIVE_PROTECTED_OK pid={orig_pid}");
}

#[test]
fn crash_during_ttl_recovers_cleanly() {
    let broker = MediaBroker::new(helix_exe());
    broker.set_idle_ttl(Duration::from_millis(400));

    let _caps = broker.query_capabilities().expect("spawn");
    let prev_crashes = broker.stats().crash_count;
    let killed = broker.terminate_utility_for_test();
    assert!(killed.is_some());

    let dl = Instant::now() + Duration::from_secs(3);
    while broker.stats().crash_count <= prev_crashes && Instant::now() < dl {
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(broker.stats().crash_count > prev_crashes);

    // Mở lại player mới ngay sau crash phải thành công và tự recycle sau TTL.
    let p = broker.create_player(true, false).expect("respawn");
    assert!(broker.stats().running);
    drop(p);
    broker.shutdown();
    assert!(!broker.stats().running);
    println!("STAGE_H_CRASH_DURING_TTL_OK");
}
