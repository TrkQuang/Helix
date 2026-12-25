//! Reproducible Phase 14.1 Release (`thin-LTO`) multimedia benchmark (`480p`, `720p`, `1080p`,
//! `3x480p`, `5 mixed`, pause/resume/seek, repeated cycles, and `--soak-secs` continuous soak).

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

    let args: Vec<String> = std::env::args().collect();
    let mut exe_arg: Option<PathBuf> = None;
    let mut soak_secs: u64 = 0;
    let mut save_480p: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--soak-secs" {
            if let Some(v) = args.get(i + 1) {
                soak_secs = v.parse().unwrap_or(0);
                i += 2;
                continue;
            }
        } else if args[i] == "--save-480p" {
            if let Some(v) = args.get(i + 1) {
                save_480p = Some(PathBuf::from(v));
                i += 2;
                continue;
            }
        } else if exe_arg.is_none() {
            exe_arg = Some(PathBuf::from(&args[i]));
        }
        i += 1;
    }

    if let Some(out_mp4) = save_480p {
        generate_test_mp4(&out_mp4, 854, 480, 30, 10.0).expect("generate 10s 480p fixture");
        println!("SAVED_480P={}", out_mp4.display());
        return;
    }

    let exe = exe_arg.unwrap_or_else(|| {
        let cur = std::env::current_exe().expect("current_exe");
        cur.parent().unwrap().join("helix-servo.exe")
    });
    assert!(
        exe.is_file(),
        "helix-servo.exe not found at {}",
        exe.display()
    );

    let dir = std::env::temp_dir().join("helix-phase14-1-bench");
    let _ = std::fs::create_dir_all(&dir);
    let broker = MediaBroker::new(exe.clone());

    if soak_secs > 0 {
        run_soak(&broker, &dir, soak_secs);
        broker.shutdown();
        println!("SOAK_CLEAN_SHUTDOWN running={}", broker.stats().running);
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }

    let specs = [
        ("480p", 854_u32, 480_u32, 30_u32, 3.0_f32),
        ("720p", 1280_u32, 720_u32, 30_u32, 3.0_f32),
        ("1080p", 1920_u32, 1080_u32, 30_u32, 3.0_f32),
    ];

    println!(
        "=== PHASE 14.1 RELEASE MEDIA BENCHMARK (exe={}) ===",
        exe.display()
    );
    println!("| Res | Size KB | Init ms | 1st Frame ms | Audio ms | Decoded | Dropped | Underruns | Avg ms | Med ms | P95 ms | Max ms | Slope ms/s | CPU % | HW | Util Priv MB | Util WS MB | GPU Ded MB | GPU Shr MB | Clean ms |");
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|");

    let mut cached_480p = Vec::new();
    let mut cached_720p = Vec::new();
    let mut cached_1080p = Vec::new();

    for (label, w, h, fps, dur) in specs {
        let path = dir.join(format!("bench_{label}.mp4"));
        generate_test_mp4(&path, w, h, fps, dur).expect("generate mp4");
        let bytes = std::fs::read(&path).expect("read mp4");
        let _ = std::fs::remove_file(&path);
        match label {
            "480p" => cached_480p.clone_from(&bytes),
            "720p" => cached_720p.clone_from(&bytes),
            "1080p" => cached_1080p.clone_from(&bytes),
            _ => {}
        }
        let kb = bytes.len() / 1024;

        let p = broker.create_player(true, true).expect("create player");
        let cpu0 = broker.query_utility_cpu_time_100ns().unwrap_or(0);
        let wall0 = Instant::now();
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
            if let Some(ev) = p.recv_timeout(Duration::from_millis(150)) {
                match ev {
                    MediaEvent::Metrics(m) => metrics = m,
                    MediaEvent::EndOfStream { .. } | MediaEvent::Error { .. } => break,
                    _ => {}
                }
            }
        }
        let wall_s = wall0.elapsed().as_secs_f64().max(0.001);
        let cpu1 = broker.query_utility_cpu_time_100ns().unwrap_or(cpu0);
        let cpu_pct = ((cpu1.saturating_sub(cpu0) as f64) / 10_000_000.0) / wall_s * 100.0;

        let t_clean = Instant::now();
        let _ = p.stop();
        drop(p);
        std::thread::sleep(Duration::from_millis(150));
        let clean_ms = t_clean.elapsed().as_secs_f64() * 1000.0;

        println!(
            "| {label} | {kb} | {:.1} | {:.1} | {:.1} | {} | {} | {} | {:.1} | {:.1} | {:.1} | {:.1} | {:.3} | {:.1} | {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.1} |",
            metrics.init_ms,
            metrics.first_frame_ms,
            metrics.audio_start_ms,
            metrics.decoded_frames,
            metrics.dropped_frames,
            metrics.audio_underruns,
            metrics.avg_abs_drift_ms,
            metrics.median_abs_drift_ms,
            metrics.p95_abs_drift_ms,
            metrics.max_abs_drift_ms,
            metrics.drift_slope_ms_per_s,
            cpu_pct,
            metrics.hardware_decode,
            (peak_priv as f64) / (1024.0 * 1024.0),
            (peak_ws as f64) / (1024.0 * 1024.0),
            (metrics.gpu_dedicated_bytes as f64) / (1024.0 * 1024.0),
            (metrics.gpu_shared_bytes as f64) / (1024.0 * 1024.0),
            clean_ms,
        );
    }

    if let Some(insp) = broker.utility_inspection() {
        println!(
            "BENCH_SANDBOX_TOKEN pid={} il=0x{:x} restricted={} in_job={} enabled_privs={:?}",
            insp.pid,
            insp.integrity_level_rid,
            insp.is_restricted_token,
            insp.in_job_object,
            insp.enabled_privilege_names
        );
    }

    // Workload: pause / resume / seek timing on 480p.
    {
        let p = broker.create_player(true, true).expect("prs create");
        p.push_data(&cached_480p).expect("prs push");
        p.end_of_stream().expect("prs eof");
        p.play().expect("prs play");
        let t_wait = Instant::now();
        while t_wait.elapsed() < Duration::from_secs(3) {
            if let Some(MediaEvent::VideoFrame { .. }) = p.recv_timeout(Duration::from_millis(100))
            {
                break;
            }
        }
        let t_pause = Instant::now();
        let _ = p.pause();
        let pause_cmd_ms = t_pause.elapsed().as_secs_f64() * 1000.0;
        let t_seek = Instant::now();
        let _ = p.seek(1.0);
        let mut seek_ack_ms = -1.0_f64;
        while t_seek.elapsed() < Duration::from_secs(3) {
            if let Some(MediaEvent::SeekDone { .. }) = p.recv_timeout(Duration::from_millis(100)) {
                seek_ack_ms = t_seek.elapsed().as_secs_f64() * 1000.0;
                break;
            }
        }
        let _ = p.play();
        std::thread::sleep(Duration::from_millis(300));
        let _ = p.stop();
        drop(p);
        println!(
            "WORKLOAD_PAUSE_RESUME_SEEK: pause_cmd={pause_cmd_ms:.2}ms seek_ack={seek_ack_ms:.1}ms"
        );
    }

    // Workload: 3 concurrent 480p players inside the single Low-IL utility process.
    run_concurrent_workload(
        &broker,
        "WORKLOAD_3_CONCURRENT_480P",
        &[&cached_480p, &cached_480p, &cached_480p],
        Duration::from_secs(3),
    );

    // Workload: 5 mixed streams (1x1080p + 2x720p + 2x480p).
    run_concurrent_workload(
        &broker,
        "WORKLOAD_5_MIXED",
        &[
            &cached_1080p,
            &cached_720p,
            &cached_720p,
            &cached_480p,
            &cached_480p,
        ],
        Duration::from_secs(3),
    );

    // Workload: 10 repeated start/stop cycles checking leak-free stability.
    std::thread::sleep(Duration::from_millis(250));
    let before_cyc = broker.stats();
    for _ in 0..10 {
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
    std::thread::sleep(Duration::from_millis(250));
    let after_cyc = broker.stats();
    println!(
        "WORKLOAD_10_CYCLES: before_priv={:.2}MB after_priv={:.2}MB before_ws={:.2}MB after_ws={:.2}MB delta_priv={:+.2}MB",
        (before_cyc.utility_private_bytes as f64) / (1024.0 * 1024.0),
        (after_cyc.utility_private_bytes as f64) / (1024.0 * 1024.0),
        (before_cyc.utility_working_set_bytes as f64) / (1024.0 * 1024.0),
        (after_cyc.utility_working_set_bytes as f64) / (1024.0 * 1024.0),
        ((i128::from(after_cyc.utility_private_bytes)
            - i128::from(before_cyc.utility_private_bytes)) as f64)
            / (1024.0 * 1024.0),
    );

    broker.shutdown();
    println!("BENCH_CLEAN_SHUTDOWN running={}", broker.stats().running);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(all(feature = "servo-engine", windows))]
fn run_concurrent_workload(
    broker: &helix_media::MediaBroker,
    label: &str,
    streams: &[&[u8]],
    hold: std::time::Duration,
) {
    use std::time::{Duration, Instant};

    let cpu0 = broker.query_utility_cpu_time_100ns().unwrap_or(0);
    let t0 = Instant::now();
    let mut players = Vec::with_capacity(streams.len());
    for bytes in streams {
        let p = broker
            .create_player(true, false)
            .expect("create concurrent");
        p.push_data(bytes).expect("push");
        p.end_of_stream().expect("eof");
        p.play().expect("play");
        players.push(p);
    }
    let mut peak_priv = 0_u64;
    let mut peak_ws = 0_u64;
    while t0.elapsed() < hold {
        let st = broker.stats();
        peak_priv = peak_priv.max(st.utility_private_bytes);
        peak_ws = peak_ws.max(st.utility_working_set_bytes);
        for p in &players {
            while p.try_recv().is_some() {}
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let cpu1 = broker.query_utility_cpu_time_100ns().unwrap_or(cpu0);
    let wall_s = t0.elapsed().as_secs_f64().max(0.001);
    let cpu_pct = ((cpu1.saturating_sub(cpu0) as f64) / 10_000_000.0) / wall_s * 100.0;
    for p in &players {
        let _ = p.stop();
    }
    drop(players);
    std::thread::sleep(Duration::from_millis(250));
    let after = broker.stats();
    println!(
        "{label}: count={} peak_priv={:.2}MB peak_ws={:.2}MB after_close_priv={:.2}MB after_close_ws={:.2}MB cpu_pct={cpu_pct:.1}%",
        streams.len(),
        (peak_priv as f64) / (1024.0 * 1024.0),
        (peak_ws as f64) / (1024.0 * 1024.0),
        (after.utility_private_bytes as f64) / (1024.0 * 1024.0),
        (after.utility_working_set_bytes as f64) / (1024.0 * 1024.0),
    );
}

#[cfg(all(feature = "servo-engine", windows))]
fn run_soak(broker: &helix_media::MediaBroker, dir: &std::path::Path, soak_secs: u64) {
    use std::time::{Duration, Instant};

    use helix_media::{generate_test_mp4, MediaEvent, MediaPlayerMetrics};

    let path = dir.join("soak_480p.mp4");
    generate_test_mp4(&path, 854, 480, 30, 10.0).expect("generate 10s soak mp4");
    let bytes = std::fs::read(&path).expect("read soak mp4");
    let _ = std::fs::remove_file(&path);

    let p = broker.create_player(true, true).expect("soak create");
    p.push_data(&bytes).expect("soak push");
    p.end_of_stream().expect("soak eof");
    p.play().expect("soak play");

    let pid = broker.stats().utility_pid.unwrap_or(0);
    println!("=== PHASE 14.1 CONTINUOUS SOAK ({soak_secs}s, 480p H.264+AAC, pid={pid}) ===");
    println!("| Elapsed s | Util Priv MB | Util WS MB | CPU % | Decoded | Dropped | Underruns | Med Drift ms | P95 Drift ms | Max Drift ms | Slope ms/s | Loops |");
    println!("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");

    let t_start = Instant::now();
    let mut next_report = Duration::from_secs(30);
    let mut last_cpu = broker.query_utility_cpu_time_100ns().unwrap_or(0);
    let mut last_wall = Instant::now();
    let mut total_decoded = 0_u64;
    let mut total_dropped = 0_u64;
    let mut total_underruns = 0_u64;
    let mut last_metrics = MediaPlayerMetrics::default();
    let mut loops = 1_u64;

    while t_start.elapsed() < Duration::from_secs(soak_secs) {
        if let Some(ev) = p.recv_timeout(Duration::from_millis(200)) {
            match ev {
                MediaEvent::Metrics(m) => {
                    last_metrics = m;
                }
                MediaEvent::EndOfStream { .. } => {
                    total_decoded = total_decoded.saturating_add(last_metrics.decoded_frames);
                    total_dropped = total_dropped.saturating_add(last_metrics.dropped_frames);
                    total_underruns = total_underruns.saturating_add(last_metrics.audio_underruns);
                    loops += 1;
                    let _ = p.seek(0.0);
                    let _ = p.play();
                }
                MediaEvent::Error { message, .. } => {
                    println!(
                        "SOAK_ERROR elapsed={:.1}s msg={message}",
                        t_start.elapsed().as_secs_f64()
                    );
                    break;
                }
                _ => {}
            }
        }
        if t_start.elapsed() >= next_report || t_start.elapsed() >= Duration::from_secs(soak_secs) {
            let st = broker.stats();
            let cpu_now = broker.query_utility_cpu_time_100ns().unwrap_or(last_cpu);
            let dt = last_wall.elapsed().as_secs_f64().max(0.001);
            let cpu_pct = ((cpu_now.saturating_sub(last_cpu) as f64) / 10_000_000.0) / dt * 100.0;
            last_cpu = cpu_now;
            last_wall = Instant::now();
            println!(
                "| {:.0} | {:.2} | {:.2} | {:.1} | {} | {} | {} | {:.1} | {:.1} | {:.1} | {:.3} | {loops} |",
                t_start.elapsed().as_secs_f64(),
                (st.utility_private_bytes as f64) / (1024.0 * 1024.0),
                (st.utility_working_set_bytes as f64) / (1024.0 * 1024.0),
                cpu_pct,
                total_decoded.saturating_add(last_metrics.decoded_frames),
                total_dropped.saturating_add(last_metrics.dropped_frames),
                total_underruns.saturating_add(last_metrics.audio_underruns),
                last_metrics.median_abs_drift_ms,
                last_metrics.p95_abs_drift_ms,
                last_metrics.max_abs_drift_ms,
                last_metrics.drift_slope_ms_per_s,
            );
            next_report += Duration::from_secs(30);
        }
    }
    let _ = p.stop();
    drop(p);
    let final_pid = broker.stats().utility_pid.unwrap_or(0);
    println!("SOAK_DONE start_pid={pid} end_pid={final_pid} loops={loops}");
}
