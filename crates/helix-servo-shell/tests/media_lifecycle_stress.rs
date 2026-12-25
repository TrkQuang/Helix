//! Stage H 100-cycle media lifecycle leak test and mid-playback crash recovery
//! verifying Low-IL Restricted Token sandbox preservation across auto-respawn.
#![cfg(all(feature = "servo-engine", windows))]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use helix_media::{generate_test_mp4, MediaBroker, MediaEvent};

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

#[test]
#[allow(clippy::too_many_lines)]
fn lifecycle_100_cycles_bounded_memory_and_crash_recovery_low_il() {
    let dir = std::env::temp_dir().join("helix-phase14-1-stress");
    let _ = std::fs::create_dir_all(&dir);
    let mp4_path = dir.join("stress_480p.mp4");
    generate_test_mp4(&mp4_path, 854, 480, 30, 0.5).expect("generate 480p stress MP4");
    let mp4_bytes = std::fs::read(&mp4_path).expect("read stress MP4");
    let _ = std::fs::remove_file(&mp4_path);

    let broker = MediaBroker::new(exe_path());
    let _ = broker.query_capabilities().expect("initial caps");
    let orig_insp = broker.utility_inspection().expect("initial insp");
    assert_eq!(orig_insp.integrity_level_rid, 0x1000);
    assert!(orig_insp.is_restricted_token);
    assert!(orig_insp.in_job_object);

    // Warm-up 5 cycles before recording baseline private bytes.
    for _ in 0..5 {
        let p = broker.create_player(true, false).expect("warmup create");
        p.push_data(&mp4_bytes).expect("warmup push");
        p.end_of_stream().expect("warmup eof");
        p.play().expect("warmup play");
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(400) {
            if let Some(MediaEvent::VideoFrame { .. } | MediaEvent::Error { .. }) =
                p.recv_timeout(Duration::from_millis(100))
            {
                break;
            }
        }
        let _ = p.stop();
        drop(p);
    }
    std::thread::sleep(Duration::from_millis(250));
    let baseline = broker.stats();
    let baseline_priv_mb = (baseline.utility_private_bytes as f64) / (1024.0 * 1024.0);
    let baseline_ws_mb = (baseline.utility_working_set_bytes as f64) / (1024.0 * 1024.0);
    println!(
        "STRESS_BASELINE pid={:?} priv={baseline_priv_mb:.2}MB ws={baseline_ws_mb:.2}MB",
        baseline.utility_pid
    );

    let mut max_priv_mb = baseline_priv_mb;
    let start = Instant::now();
    for cycle in 1..=100_usize {
        let p = broker.create_player(true, false).expect("cycle create");
        p.push_data(&mp4_bytes).expect("cycle push");
        p.end_of_stream().expect("cycle eof");
        p.play().expect("cycle play");

        let mut got_frame = false;
        let dl = Instant::now() + Duration::from_secs(6);
        while Instant::now() < dl {
            if let Some(ev) = p.recv_timeout(Duration::from_millis(100)) {
                match ev {
                    MediaEvent::VideoFrame { .. } => {
                        got_frame = true;
                        break;
                    }
                    MediaEvent::Error { message, .. } => {
                        panic!("cycle {cycle} unexpected media error: {message}");
                    }
                    MediaEvent::EndOfStream { .. } => break,
                    _ => {}
                }
            }
        }
        assert!(got_frame, "cycle {cycle} did not decode a video frame");
        let _ = p.pause();
        let _ = p.seek(0.1);
        let _ = p.play();
        let _ = p.stop();
        drop(p);

        if cycle % 10 == 0 {
            std::thread::sleep(Duration::from_millis(60));
            let st = broker.stats();
            let p_mb = (st.utility_private_bytes as f64) / (1024.0 * 1024.0);
            let w_mb = (st.utility_working_set_bytes as f64) / (1024.0 * 1024.0);
            max_priv_mb = max_priv_mb.max(p_mb);
            println!(
                "STRESS_CYCLE {cycle:3}/100 pid={:?} priv={p_mb:.2}MB ws={w_mb:.2}MB elapsed={:.1}s",
                st.utility_pid,
                start.elapsed().as_secs_f64()
            );
        }
    }

    std::thread::sleep(Duration::from_millis(300));
    let after = broker.stats();
    let after_priv_mb = (after.utility_private_bytes as f64) / (1024.0 * 1024.0);
    let after_ws_mb = (after.utility_working_set_bytes as f64) / (1024.0 * 1024.0);
    let growth_mb = after_priv_mb - baseline_priv_mb;
    println!(
        "STRESS_100_DONE baseline={baseline_priv_mb:.2}MB after={after_priv_mb:.2}MB peak={max_priv_mb:.2}MB growth={growth_mb:+.2}MB after_ws={after_ws_mb:.2}MB elapsed={:.1}s",
        start.elapsed().as_secs_f64()
    );
    assert_eq!(
        after.utility_pid, baseline.utility_pid,
        "utility PID must remain stable across 100 cycles"
    );
    // Reject unbounded leak (> 64 MiB growth over 100 cycles of 480p H.264 decode).
    assert!(
        growth_mb < 64.0,
        "excessive private memory growth after 100 cycles: {growth_mb:.2}MB"
    );

    // Mid-playback forced utility crash & Low-IL auto-respawn verification.
    let active = broker.create_player(true, false).expect("pre-crash player");
    active.push_data(&mp4_bytes).expect("pre-crash push");
    active.end_of_stream().expect("pre-crash eof");
    active.play().expect("pre-crash play");
    let _ = active.recv_timeout(Duration::from_millis(600));
    let dead_pid = broker
        .terminate_utility_for_test()
        .expect("terminate utility mid-playback");
    drop(active);
    std::thread::sleep(Duration::from_millis(350));

    let recovered = broker
        .create_player(true, false)
        .expect("auto-respawn after mid-playback crash");
    let new_insp = broker
        .utility_inspection()
        .expect("respawned utility inspection");
    assert_ne!(new_insp.pid, dead_pid);
    assert_eq!(new_insp.integrity_level_rid, 0x1000);
    assert!(new_insp.is_restricted_token);
    assert!(new_insp.in_job_object);
    println!(
        "CRASH_RECOVERY_OK dead_pid={dead_pid} new_pid={} il=0x{:x} restricted={} in_job={} crashes={}",
        new_insp.pid,
        new_insp.integrity_level_rid,
        new_insp.is_restricted_token,
        new_insp.in_job_object,
        broker.stats().crash_count
    );
    drop(recovered);
    broker.shutdown();
    assert!(!broker.stats().running);
    let _ = std::fs::remove_dir_all(&dir);
}
