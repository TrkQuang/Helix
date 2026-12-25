//! Reproducible Phase 14.0 Stage 7 & 8 multimedia benchmark (`480p`, `720p`, `1080p` + workloads).
//!
//! Run against release `helix-servo.exe` to avoid debug-build overhead skewing numbers.

#![forbid(unsafe_code)]

#[cfg(not(all(feature = "servo-engine", windows)))]
fn main() {
    eprintln!("media_benchmark requires Windows + --features servo-engine");
}

#[cfg(all(feature = "servo-engine", windows))]
#[allow(clippy::too_many_lines)]
fn main() {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use helix_media::{generate_test_mp4, MediaBroker, MediaEvent, MediaPlayerMetrics};

    let exe = std::env::args().nth(1).map_or_else(
        || {
            let cur = std::env::current_exe().expect("current_exe");
            cur.parent().unwrap().join("helix-servo.exe")
        },
        PathBuf::from,
    );
    assert!(
        exe.is_file(),
        "helix-servo.exe not found at {}",
        exe.display()
    );

    let dir = std::env::temp_dir().join("helix-phase14-bench");
    let _ = std::fs::create_dir_all(&dir);

    let specs = [
        ("480p", 854_u32, 480_u32, 30_u32, 2.0_f32),
        ("720p", 1280_u32, 720_u32, 30_u32, 2.0_f32),
        ("1080p", 1920_u32, 1080_u32, 30_u32, 2.0_f32),
    ];

    println!("=== PHASE 14.0 MEDIA BENCHMARK (exe={}) ===", exe.display());
    println!("| Res | Size KB | Init ms | 1st Frame ms | Audio ms | Decoded | Dropped | Underruns | Avg Drift ms | Max Drift ms | HW | Util Priv MB | Util WS MB | GPU Ded MB | GPU Shared MB | Cleanup ms |");
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|");

    let broker = MediaBroker::new(exe);
    let mut cached_480p = Vec::new();

    for (label, w, h, fps, dur) in specs {
        let path = dir.join(format!("bench_{label}.mp4"));
        generate_test_mp4(&path, w, h, fps, dur).expect("generate mp4");
        let bytes = std::fs::read(&path).expect("read mp4");
        if label == "480p" {
            cached_480p.clone_from(&bytes);
        }
        let kb = bytes.len() / 1024;

        let p = broker.create_player(true, true).expect("create player");
        p.push_data(&bytes).expect("push");
        p.end_of_stream().expect("eof");
        p.play().expect("play");

        let mut peak_priv = 0_u64;
        let mut peak_ws = 0_u64;
        let mut metrics = MediaPlayerMetrics::default();
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            let st = broker.stats();
            peak_priv = peak_priv.max(st.utility_private_bytes);
            peak_ws = peak_ws.max(st.utility_working_set_bytes);
            if let Some(ev) = p.recv_timeout(Duration::from_millis(200)) {
                match ev {
                    MediaEvent::Metrics(m) => metrics = m,
                    MediaEvent::EndOfStream { .. } | MediaEvent::Error { .. } => break,
                    _ => {}
                }
            }
        }
        let t_clean = Instant::now();
        let _ = p.stop();
        drop(p);
        std::thread::sleep(Duration::from_millis(120));
        let clean_ms = t_clean.elapsed().as_secs_f64() * 1000.0;

        println!(
            "| {label} | {kb} | {:.1} | {:.1} | {:.1} | {} | {} | {} | {:.1} | {:.1} | {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.1} |",
            metrics.init_ms,
            metrics.first_frame_ms,
            metrics.audio_start_ms,
            metrics.decoded_frames,
            metrics.dropped_frames,
            metrics.audio_underruns,
            metrics.avg_abs_drift_ms,
            metrics.max_abs_drift_ms,
            metrics.hardware_decode,
            (peak_priv as f64) / (1024.0 * 1024.0),
            (peak_ws as f64) / (1024.0 * 1024.0),
            (metrics.gpu_dedicated_bytes as f64) / (1024.0 * 1024.0),
            (metrics.gpu_shared_bytes as f64) / (1024.0 * 1024.0),
            clean_ms,
        );
        let _ = std::fs::remove_file(&path);
    }

    // Workload: 3 concurrent 480p players inside the single isolated utility process.
    let mut players = Vec::new();
    for _ in 0..3 {
        let p = broker
            .create_player(true, false)
            .expect("create concurrent");
        p.push_data(&cached_480p).expect("push");
        p.end_of_stream().expect("eof");
        p.play().expect("play");
        players.push(p);
    }
    let mut peak_priv_3 = 0_u64;
    let mut peak_ws_3 = 0_u64;
    let t3 = Instant::now();
    while t3.elapsed() < Duration::from_secs(3) {
        let st = broker.stats();
        peak_priv_3 = peak_priv_3.max(st.utility_private_bytes);
        peak_ws_3 = peak_ws_3.max(st.utility_working_set_bytes);
        for p in &players {
            while p.try_recv().is_some() {}
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    drop(players);
    std::thread::sleep(Duration::from_millis(150));
    let after_close = broker.stats();
    println!(
        "WORKLOAD_3_CONCURRENT_480P: peak_priv={:.2}MB peak_ws={:.2}MB after_close_priv={:.2}MB after_close_ws={:.2}MB",
        (peak_priv_3 as f64) / (1024.0 * 1024.0),
        (peak_ws_3 as f64) / (1024.0 * 1024.0),
        (after_close.utility_private_bytes as f64) / (1024.0 * 1024.0),
        (after_close.utility_working_set_bytes as f64) / (1024.0 * 1024.0),
    );

    // Workload: 5 repeated start/stop cycles checking leak-free stability.
    let before_cyc = broker.stats();
    for _ in 0..5 {
        let p = broker.create_player(true, false).expect("cycle create");
        p.push_data(&cached_480p).expect("cycle push");
        p.end_of_stream().expect("cycle eof");
        p.play().expect("cycle play");
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(600) {
            let _ = p.recv_timeout(Duration::from_millis(100));
        }
        let _ = p.stop();
        drop(p);
    }
    std::thread::sleep(Duration::from_millis(200));
    let after_cyc = broker.stats();
    println!(
        "WORKLOAD_5_CYCLES: before_priv={:.2}MB after_priv={:.2}MB before_ws={:.2}MB after_ws={:.2}MB",
        (before_cyc.utility_private_bytes as f64) / (1024.0 * 1024.0),
        (after_cyc.utility_private_bytes as f64) / (1024.0 * 1024.0),
        (before_cyc.utility_working_set_bytes as f64) / (1024.0 * 1024.0),
        (after_cyc.utility_working_set_bytes as f64) / (1024.0 * 1024.0),
    );

    broker.shutdown();
    println!("BENCH_CLEAN_SHUTDOWN running={}", broker.stats().running);
    let _ = std::fs::remove_dir_all(&dir);
}
