//! Benchmark Release (`thin-LTO`) Phase 14.2:
//! - Mặc định: `480p`/`720p`/`1080p`, `pause/resume/seek`, `3×480p`, `5 mixed` (< 512 MiB), `10 cycles`.
//! - `--seek-loop-secs N`: soak lặp `Seek(0.0)` kiểm chứng `BUG-14.1-SYNC-01` (không cộng dồn đôi).
//! - `--soak-res <480p|720p|1080p>`: chọn độ phân giải video cho soak loop (mặc định `480p`).
//! - `--soak-mp4 <path>`: dùng file MP4 có sẵn thay vì sinh video tổng hợp khi chạy soak loop.
//! - `--d3d11-bench`: so sánh 5 pipeline (A) BGRA8 CPU copy, (B) NV12 shared texture (0 CPU copy),
//!   (C) NV12 shared + GPU `ID3D11VideoProcessor` BGRA8, (D) BGRA8 shared texture, (E) Software CPU fallback.
//! - `--save-480p <path>`: sinh fixture hợp pháp 480p 2.5s cho so sánh HTTP với Brave.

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

    use helix_media::{
        generate_test_mp4, generate_test_wav, MediaBroker, MediaEvent, MediaPlayerMetrics,
    };

    let args: Vec<String> = std::env::args().collect();
    let mut exe_arg: Option<PathBuf> = None;
    let mut seek_loop_secs: u64 = 0;
    let mut soak_res = String::from("480p");
    let mut soak_mp4: Option<PathBuf> = None;
    let mut run_d3d11 = false;
    let mut save_480p: Option<PathBuf> = None;
    let mut save_mp4: Option<(PathBuf, u32, u32, f32)> = None;
    let mut save_wav: Option<(PathBuf, f32)> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--seek-loop-secs" | "--soak-secs" => {
                if let Some(v) = args.get(i + 1) {
                    seek_loop_secs = v.parse().unwrap_or(0);
                    i += 2;
                    continue;
                }
            }
            "--soak-res" => {
                if let Some(v) = args.get(i + 1) {
                    soak_res = v.to_ascii_lowercase();
                    i += 2;
                    continue;
                }
            }
            "--soak-mp4" => {
                if let Some(v) = args.get(i + 1) {
                    soak_mp4 = Some(PathBuf::from(v));
                    i += 2;
                    continue;
                }
            }
            "--d3d11-bench" => {
                run_d3d11 = true;
                i += 1;
                continue;
            }
            "--save-480p" => {
                if let Some(v) = args.get(i + 1) {
                    save_480p = Some(PathBuf::from(v));
                    i += 2;
                    continue;
                }
            }
            "--save-mp4" => {
                if let (Some(p), Some(w), Some(h), Some(s)) = (
                    args.get(i + 1),
                    args.get(i + 2),
                    args.get(i + 3),
                    args.get(i + 4),
                ) {
                    save_mp4 = Some((
                        PathBuf::from(p),
                        w.parse().unwrap_or(1280),
                        h.parse().unwrap_or(720),
                        s.parse().unwrap_or(3.0),
                    ));
                    i += 5;
                    continue;
                }
            }
            "--save-wav" => {
                if let (Some(p), Some(s)) = (args.get(i + 1), args.get(i + 2)) {
                    save_wav = Some((PathBuf::from(p), s.parse().unwrap_or(2.0)));
                    i += 3;
                    continue;
                }
            }
            _ => {
                if exe_arg.is_none() {
                    exe_arg = Some(PathBuf::from(&args[i]));
                }
            }
        }
        i += 1;
    }

    if let Some(out_mp4) = save_480p {
        generate_test_mp4(&out_mp4, 854, 480, 30, 2.5).expect("generate 2.5s 480p fixture");
        println!("SAVED_480P={}", out_mp4.display());
        return;
    }
    if let Some((out_mp4, w, h, secs)) = save_mp4 {
        generate_test_mp4(&out_mp4, w, h, 30, secs).expect("generate mp4 fixture");
        println!("SAVED_MP4={} ({w}x{h} {secs}s)", out_mp4.display());
        return;
    }
    if let Some((out_wav, secs)) = save_wav {
        generate_test_wav(&out_wav, 44_100, secs).expect("generate wav fixture");
        println!("SAVED_WAV={} ({secs}s)", out_wav.display());
        return;
    }

    let dir = std::env::temp_dir().join("helix-phase14-2-bench");
    let _ = std::fs::create_dir_all(&dir);

    if run_d3d11 {
        run_d3d11_pipeline_comparison(&dir);
        let _ = std::fs::remove_dir_all(&dir);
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
    let broker = MediaBroker::new(exe.clone());

    if seek_loop_secs > 0 {
        let (soak_w, soak_h) = match soak_res.as_str() {
            "480p" => (854_u32, 480_u32),
            "720p" => (1280_u32, 720_u32),
            "1080p" => (1920_u32, 1080_u32),
            other => {
                eprintln!("Invalid --soak-res '{other}' (expected one of: 480p, 720p, 1080p)");
                broker.shutdown();
                let _ = std::fs::remove_dir_all(&dir);
                std::process::exit(2);
            }
        };
        if let Some(ref mp4_path) = soak_mp4 {
            if !mp4_path.is_file() {
                eprintln!("--soak-mp4 file not found: {}", mp4_path.display());
                broker.shutdown();
                let _ = std::fs::remove_dir_all(&dir);
                std::process::exit(2);
            }
        }
        run_seek_loop_soak(
            &broker,
            &dir,
            seek_loop_secs,
            &soak_res,
            soak_w,
            soak_h,
            soak_mp4.as_deref(),
        );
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
        "=== PHASE 14.2 RELEASE MEDIA BENCHMARK (exe={}) ===",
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

        // Warm-up run (chỉ 1 lượt ngắn) để đo chính xác steady-state.
        {
            let wp = broker.create_player(true, false).expect("warmup");
            wp.push_data(&bytes).expect("wp push");
            wp.end_of_stream().expect("wp eof");
            wp.play().expect("wp play");
            let _ = wp.recv_timeout(Duration::from_millis(500));
            let _ = wp.stop();
        }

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

    // Pause / Resume / Seek timing trên 480p.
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

    run_concurrent_workload(
        &broker,
        "WORKLOAD_3_CONCURRENT_480P",
        &[&cached_480p, &cached_480p, &cached_480p],
        Duration::from_secs(3),
    );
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
        Duration::from_secs(4),
    );

    std::thread::sleep(Duration::from_millis(250));
    let before_cyc = broker.stats();
    for _ in 0..10 {
        let p = broker.create_player(true, false).expect("cycle create");
        p.push_data(&cached_480p).expect("cycle push");
        p.end_of_stream().expect("cycle eof");
        p.play().expect("cycle play");
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(500) {
            let _ = p.recv_timeout(Duration::from_millis(100));
        }
        let _ = p.stop();
        drop(p);
    }
    std::thread::sleep(Duration::from_millis(250));
    let after_cyc = broker.stats();
    println!(
        "WORKLOAD_10_CYCLES: before_pid={:?} after_pid={:?} before_priv={:.2}MB after_priv={:.2}MB before_ws={:.2}MB after_ws={:.2}MB delta_priv={:+.2}MB",
        before_cyc.utility_pid,
        after_cyc.utility_pid,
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

    let pid_before = broker.stats().utility_pid;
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
    let mut frames_total = 0_u64;
    while t0.elapsed() < hold {
        let st = broker.stats();
        peak_priv = peak_priv.max(st.utility_private_bytes);
        peak_ws = peak_ws.max(st.utility_working_set_bytes);
        for p in &players {
            while let Some(ev) = p.try_recv() {
                if matches!(ev, helix_media::MediaEvent::VideoFrame { .. }) {
                    frames_total += 1;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let cpu1 = broker.query_utility_cpu_time_100ns().unwrap_or(cpu0);
    let wall_s = t0.elapsed().as_secs_f64().max(0.001);
    let cpu_pct = ((cpu1.saturating_sub(cpu0) as f64) / 10_000_000.0) / wall_s * 100.0;
    let pid_after = broker.stats().utility_pid;
    for p in &players {
        let _ = p.stop();
    }
    drop(players);
    std::thread::sleep(Duration::from_millis(250));
    let after = broker.stats();
    println!(
        "{label}: count={} pid={pid_before:?}->{pid_after:?} frames={frames_total} peak_priv={:.2}MB peak_ws={:.2}MB after_close_priv={:.2}MB after_close_ws={:.2}MB cpu_pct={cpu_pct:.1}%",
        streams.len(),
        (peak_priv as f64) / (1024.0 * 1024.0),
        (peak_ws as f64) / (1024.0 * 1024.0),
        (after.utility_private_bytes as f64) / (1024.0 * 1024.0),
        (after.utility_working_set_bytes as f64) / (1024.0 * 1024.0),
    );
}

#[cfg(all(feature = "servo-engine", windows))]
#[allow(clippy::too_many_lines)]
fn run_seek_loop_soak(
    broker: &helix_media::MediaBroker,
    dir: &std::path::Path,
    soak_secs: u64,
    res_label: &str,
    width: u32,
    height: u32,
    external_mp4: Option<&std::path::Path>,
) {
    use std::time::{Duration, Instant};

    use helix_media::{generate_test_mp4, MediaEvent, MediaPlayerMetrics};

    let (bytes, source_desc) = if let Some(mp4_path) = external_mp4 {
        let data = std::fs::read(mp4_path).expect("read external --soak-mp4");
        (data, format!("file={}", mp4_path.display()))
    } else {
        let path = dir.join(format!("soak_{res_label}.mp4"));
        generate_test_mp4(&path, width, height, 30, 3.0).expect("generate 3s soak mp4");
        let data = std::fs::read(&path).expect("read soak mp4");
        let _ = std::fs::remove_file(&path);
        (data, format!("synthetic={width}x{height}@30fps,3.0s"))
    };

    let p = broker.create_player(true, true).expect("soak create");
    p.push_data(&bytes).expect("soak push");
    p.end_of_stream().expect("soak eof");
    p.play().expect("soak play");

    let pid = broker.stats().utility_pid.unwrap_or(0);
    let step_s = if soak_secs <= 60 { 10 } else { 30 };
    println!(
        "=== PHASE 16 MEDIA SEEK-LOOP SOAK ({soak_secs}s, {res_label} {width}x{height} H.264+AAC loop, {source_desc}, bytes={}, pid={pid}) ===",
        bytes.len()
    );
    println!("| Elapsed s | Util Priv MB | Util WS MB | Util WS Priv MB | CPU % | GPU Ded MB | GPU Shr MB | Threads | Handles | Decoded | Dropped | Underruns | Med Drift ms | P95 Drift ms | Max Drift ms | Slope ms/s | Loops |");
    println!(
        "|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    );

    let sample_row = |elapsed_s: f64,
                      cpu_pct: f64,
                      metrics: &MediaPlayerMetrics,
                      loops: u64,
                      broker: &helix_media::MediaBroker|
     -> (u64, u64, u64, u32, u32, u64, u64) {
        let st = broker.stats();
        let active_pid = st.utility_pid.unwrap_or(pid);
        let det = if active_pid > 0 {
            helix_sandbox::query_process_memory_detailed(active_pid)
        } else {
            None
        };
        let priv_b = det
            .as_ref()
            .map_or(st.utility_private_bytes, |d| d.private_bytes);
        let ws_b = det
            .as_ref()
            .map_or(st.utility_working_set_bytes, |d| d.working_set_bytes);
        let ws_priv_b = det.as_ref().map_or(0, |d| d.working_set_private_bytes);
        let threads = det.as_ref().map_or(0, |d| d.thread_count);
        let handles = det.as_ref().map_or(0, |d| d.handle_count);
        let ws_priv_str = if det.is_some() {
            format!("{:.2}", (ws_priv_b as f64) / (1024.0 * 1024.0))
        } else {
            String::from("N/A")
        };
        let gpu_avail = metrics.gpu_dedicated_bytes > 0 || metrics.gpu_shared_bytes > 0;
        let gpu_ded_str = if gpu_avail {
            format!(
                "{:.2}",
                (metrics.gpu_dedicated_bytes as f64) / (1024.0 * 1024.0)
            )
        } else {
            String::from("N/A")
        };
        let gpu_shr_str = if gpu_avail {
            format!(
                "{:.2}",
                (metrics.gpu_shared_bytes as f64) / (1024.0 * 1024.0)
            )
        } else {
            String::from("N/A")
        };
        println!(
            "| {elapsed_s:.0} | {:.2} | {:.2} | {ws_priv_str} | {cpu_pct:.1} | {gpu_ded_str} | {gpu_shr_str} | {threads} | {handles} | {} | {} | {} | {:.1} | {:.1} | {:.1} | {:.3} | {loops} |",
            (priv_b as f64) / (1024.0 * 1024.0),
            (ws_b as f64) / (1024.0 * 1024.0),
            metrics.decoded_frames,
            metrics.dropped_frames,
            metrics.audio_underruns,
            metrics.median_abs_drift_ms,
            metrics.p95_abs_drift_ms,
            metrics.max_abs_drift_ms,
            metrics.drift_slope_ms_per_s,
        );
        (
            priv_b,
            ws_b,
            ws_priv_b,
            threads,
            handles,
            metrics.gpu_dedicated_bytes,
            metrics.gpu_shared_bytes,
        )
    };

    let t_start = Instant::now();
    let mut last_cpu = broker.query_utility_cpu_time_100ns().unwrap_or(0);
    let mut last_wall = Instant::now();
    let mut last_metrics = MediaPlayerMetrics::default();
    let mut loops = 1_u64;
    let mut errors = 0_u64;

    // Emit T=0s baseline immediately after play().
    let (start_priv, start_ws, start_ws_priv, _, _, start_gpu_ded, start_gpu_shr) =
        sample_row(0.0, 0.0, &last_metrics, loops, broker);
    let mut peak_priv = start_priv;
    let mut peak_ws = start_ws;
    let mut peak_ws_priv = start_ws_priv;
    let mut peak_threads = 0_u32;
    let mut peak_handles = 0_u32;
    let mut peak_gpu_ded = start_gpu_ded;
    let mut peak_gpu_shr = start_gpu_shr;
    let mut end_priv = start_priv;
    let mut end_ws = start_ws;
    let mut end_ws_priv = start_ws_priv;
    let mut last_reported_s = 0_u64;
    let mut next_report = Duration::from_secs(step_s);

    while t_start.elapsed() < Duration::from_secs(soak_secs) {
        if let Some(ev) = p.recv_timeout(Duration::from_millis(200)) {
            match ev {
                MediaEvent::Metrics(m) => last_metrics = m,
                MediaEvent::EndOfStream { .. } => {
                    loops += 1;
                    let _ = p.seek(0.0);
                    let _ = p.play();
                }
                MediaEvent::Error { message, .. } => {
                    errors += 1;
                    println!(
                        "SOAK_ERROR elapsed={:.1}s msg={message}",
                        t_start.elapsed().as_secs_f64()
                    );
                    break;
                }
                _ => {}
            }
        }
        let elapsed = t_start.elapsed();
        if elapsed >= next_report {
            let cpu_now = broker.query_utility_cpu_time_100ns().unwrap_or(last_cpu);
            let dt = last_wall.elapsed().as_secs_f64().max(0.001);
            let cpu_pct = ((cpu_now.saturating_sub(last_cpu) as f64) / 10_000_000.0) / dt * 100.0;
            last_cpu = cpu_now;
            last_wall = Instant::now();
            let (pb, wb, wpb, thr, hnd, gded, gshr) =
                sample_row(elapsed.as_secs_f64(), cpu_pct, &last_metrics, loops, broker);
            peak_priv = peak_priv.max(pb);
            peak_ws = peak_ws.max(wb);
            peak_ws_priv = peak_ws_priv.max(wpb);
            peak_threads = peak_threads.max(thr);
            peak_handles = peak_handles.max(hnd);
            peak_gpu_ded = peak_gpu_ded.max(gded);
            peak_gpu_shr = peak_gpu_shr.max(gshr);
            end_priv = pb;
            end_ws = wb;
            end_ws_priv = wpb;
            last_reported_s = elapsed.as_secs();
            next_report += Duration::from_secs(step_s);
        }
    }

    // Guarantee a final T=soak_secs row even if recv_timeout crossed the deadline.
    let total_elapsed = t_start.elapsed();
    if total_elapsed.as_secs() > last_reported_s {
        let cpu_now = broker.query_utility_cpu_time_100ns().unwrap_or(last_cpu);
        let dt = last_wall.elapsed().as_secs_f64().max(0.001);
        let cpu_pct = ((cpu_now.saturating_sub(last_cpu) as f64) / 10_000_000.0) / dt * 100.0;
        let (pb, wb, wpb, thr, hnd, gded, gshr) = sample_row(
            total_elapsed.as_secs_f64(),
            cpu_pct,
            &last_metrics,
            loops,
            broker,
        );
        peak_priv = peak_priv.max(pb);
        peak_ws = peak_ws.max(wb);
        peak_ws_priv = peak_ws_priv.max(wpb);
        peak_threads = peak_threads.max(thr);
        peak_handles = peak_handles.max(hnd);
        peak_gpu_ded = peak_gpu_ded.max(gded);
        peak_gpu_shr = peak_gpu_shr.max(gshr);
        end_priv = pb;
        end_ws = wb;
        end_ws_priv = wpb;
    }

    let delta_priv_mb =
        ((i128::from(end_priv) - i128::from(start_priv)) as f64) / (1024.0 * 1024.0);
    let delta_ws_mb = ((i128::from(end_ws) - i128::from(start_ws)) as f64) / (1024.0 * 1024.0);
    let delta_ws_priv_mb =
        ((i128::from(end_ws_priv) - i128::from(start_ws_priv)) as f64) / (1024.0 * 1024.0);
    let mins = (total_elapsed.as_secs_f64() / 60.0).max(0.001);
    let growth_priv_mb_per_min = delta_priv_mb / mins;
    let peak_gpu_avail = peak_gpu_ded > 0 || peak_gpu_shr > 0;
    let peak_gpu_ded_str = if peak_gpu_avail {
        format!("{:.2}", (peak_gpu_ded as f64) / (1024.0 * 1024.0))
    } else {
        String::from("N/A")
    };
    let peak_gpu_shr_str = if peak_gpu_avail {
        format!("{:.2}", (peak_gpu_shr as f64) / (1024.0 * 1024.0))
    } else {
        String::from("N/A")
    };
    let _ = p.stop();
    drop(p);
    let final_pid = broker.stats().utility_pid.unwrap_or(0);
    println!(
        "SOAK_SUMMARY res={res_label} width={width} height={height} elapsed_s={:.1} start_priv_mb={:.2} end_priv_mb={:.2} peak_priv_mb={:.2} delta_priv_mb={delta_priv_mb:+.2} growth_mb_per_min={growth_priv_mb_per_min:+.2} start_ws_mb={:.2} end_ws_mb={:.2} peak_ws_mb={:.2} delta_ws_mb={delta_ws_mb:+.2} peak_ws_priv_mb={:.2} delta_ws_priv_mb={delta_ws_priv_mb:+.2} peak_threads={peak_threads} peak_handles={peak_handles} peak_gpu_ded_mb={peak_gpu_ded_str} peak_gpu_shr_mb={peak_gpu_shr_str} decoded={} dropped={} underruns={} loops={loops} hw_decode={} p95_drift_ms={:.1} max_drift_ms={:.1} errors={errors}",
        total_elapsed.as_secs_f64(),
        (start_priv as f64) / (1024.0 * 1024.0),
        (end_priv as f64) / (1024.0 * 1024.0),
        (peak_priv as f64) / (1024.0 * 1024.0),
        (start_ws as f64) / (1024.0 * 1024.0),
        (end_ws as f64) / (1024.0 * 1024.0),
        (peak_ws as f64) / (1024.0 * 1024.0),
        (peak_ws_priv as f64) / (1024.0 * 1024.0),
        last_metrics.decoded_frames,
        last_metrics.dropped_frames,
        last_metrics.audio_underruns,
        last_metrics.hardware_decode,
        last_metrics.p95_abs_drift_ms,
        last_metrics.max_abs_drift_ms,
    );
    println!("SOAK_DONE start_pid={pid} end_pid={final_pid} loops={loops}");
}

#[cfg(all(feature = "servo-engine", windows))]
#[allow(clippy::too_many_lines)]
fn run_d3d11_pipeline_comparison(dir: &std::path::Path) {
    use std::time::Instant;

    use helix_media::wmf::memory_stream::MemoryStreamHandle;
    use helix_media::wmf::MfGuard;
    use helix_media::{
        enumerate_dxgi_adapters, generate_test_mp4, D3d11Nv12Converter, D3d11VideoContext,
        ImportedSharedTexture, MediaLimits, SharedGpuSurface, SharedPixelFormat, VideoColorSpace,
        VideoNominalRange, WmfNv12GpuDecoder,
    };

    let _mf = MfGuard::new().expect("MFGuard");
    let prod = D3d11VideoContext::try_create().expect("prod D3D11");
    let cons = D3d11VideoContext::try_create_for_luid(Some(prod.adapter_luid())).expect("cons");

    println!(
        "=== PHASE 14.2 D3D11 5-PIPELINE COMPARISON (adapter=\"{}\", luid=0x{:x}) ===",
        prod.adapter_description(),
        prod.adapter_luid()
    );
    for a in enumerate_dxgi_adapters() {
        println!(
            "ADAPTER [{}] \"{}\" luid=0x{:x} vram={}MB sw={}",
            a.index,
            a.description,
            a.luid,
            a.dedicated_vram_bytes / (1024 * 1024),
            a.is_software
        );
    }
    println!("| Res | Pipeline | Frames | Med ms | P95 ms | Min ms | Max ms | FPS | Copy BW MiB/s | GPU Ded MB | GPU Shr MB |");
    println!("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|");

    for (label, w, h) in [
        ("480p", 854_u32, 480_u32),
        ("720p", 1280, 720),
        ("1080p", 1920, 1080),
    ] {
        let p = dir.join(format!("d3d11_{label}.mp4"));
        generate_test_mp4(&p, w, h, 30, 1.5).expect("generate mp4");
        let bytes = std::fs::read(&p).expect("read mp4");
        let _ = std::fs::remove_file(&p);
        let bgra_bytes = f64::from(w) * f64::from(h) * 4.0;
        let nv12_bytes = f64::from(w) * f64::from(h) * 1.5;

        // (A) BGRA8 CPU copy pipeline (HW DXVA decode -> RGB32 readback)
        measure_bgra_decoder(label, "A: BGRA8 CPU (HW)", &bytes, true, bgra_bytes, &prod);
        // (E) Software CPU fallback
        measure_bgra_decoder(label, "E: Software CPU", &bytes, false, bgra_bytes, &prod);

        // (B) NV12 D3D11 shared texture (0 CPU copy!)
        {
            let st = MemoryStreamHandle::new(MediaLimits::default().max_stream_buffer_bytes);
            st.push(&bytes).unwrap();
            st.mark_eof();
            let dec = WmfNv12GpuDecoder::open(&st, &prod, MediaLimits::default()).unwrap();
            let mut surf = SharedGpuSurface::create(
                &prod,
                w,
                h,
                SharedPixelFormat::Nv12,
                dec.color_space(),
                dec.nominal_range(),
                1,
            )
            .unwrap();
            let imp =
                ImportedSharedTexture::open(&cons, surf.as_handle(), surf.metadata()).unwrap();
            let mut times = Vec::with_capacity(45);
            let mut vram_frames = 0_usize;
            while let Ok(Some((_pts, via_vram))) =
                dec.decode_next_into_shared(&prod, &mut surf, 1, 500)
            {
                let t0 = Instant::now();
                imp.acquire_sync(1, 500).unwrap();
                imp.release_sync(0).unwrap();
                if via_vram {
                    vram_frames += 1;
                }
                times.push(t0.elapsed().as_secs_f64() * 1000.0);
                if times.len() >= 30 {
                    break;
                }
            }
            // Also measure full decode+copy VRAM latency separately:
            let st2 = MemoryStreamHandle::new(MediaLimits::default().max_stream_buffer_bytes);
            st2.push(&bytes).unwrap();
            st2.mark_eof();
            let dec2 = WmfNv12GpuDecoder::open(&st2, &prod, MediaLimits::default()).unwrap();
            let mut full_ms = Vec::with_capacity(30);
            let t_all = Instant::now();
            // Warm-up 1 frame
            let _ = dec2.decode_next_into_shared(&prod, &mut surf, 1, 500);
            if imp.acquire_sync(1, 500).is_ok() {
                let _ = imp.release_sync(0);
            }
            while full_ms.len() < 30 {
                let t0 = Instant::now();
                let Ok(Some(_)) = dec2.decode_next_into_shared(&prod, &mut surf, 1, 500) else {
                    break;
                };
                imp.acquire_sync(1, 500).unwrap();
                imp.release_sync(0).unwrap();
                full_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            let elapsed_s = t_all.elapsed().as_secs_f64().max(0.001);
            let gpu = prod.query_memory_usage();
            let tag = format!("B: NV12 Shared (vram={vram_frames}/30)");
            print_timing_row(
                label,
                &tag,
                &full_ms,
                (full_ms.len() as f64) / elapsed_s,
                nv12_bytes * 30.0 / (1024.0 * 1024.0),
                gpu.dedicated_bytes,
                gpu.shared_bytes,
            );

            // (C) NV12 shared + GPU VideoProcessor BGRA8 conversion
            let st3 = MemoryStreamHandle::new(MediaLimits::default().max_stream_buffer_bytes);
            st3.push(&bytes).unwrap();
            st3.mark_eof();
            let dec3 = WmfNv12GpuDecoder::open(&st3, &prod, MediaLimits::default()).unwrap();
            let converter = D3d11Nv12Converter::new(&cons, w, h).unwrap();
            let dst_bgra = SharedGpuSurface::create(
                &cons,
                w,
                h,
                SharedPixelFormat::Bgra8,
                VideoColorSpace::Bt709,
                VideoNominalRange::Full,
                1,
            )
            .unwrap();
            let mut conv_ms = Vec::with_capacity(30);
            let mut use_shared_dst = true;
            let t_c = Instant::now();
            while conv_ms.len() < 30 {
                let t0 = Instant::now();
                let Ok(Some(_)) = dec3.decode_next_into_shared(&prod, &mut surf, 1, 500) else {
                    break;
                };
                imp.acquire_sync(1, 500).unwrap();
                if use_shared_dst {
                    dst_bgra.acquire_sync(0, 500).unwrap();
                    let res =
                        converter.convert_into(imp.texture(), dst_bgra.texture(), surf.metadata());
                    dst_bgra.release_sync(0).unwrap();
                    if let Err(err) = res {
                        eprintln!(
                            "NOTE Pipeline C ({label}): shared dst VideoProcessorBlt failed ({err}); falling back to local compositor RT"
                        );
                        use_shared_dst = false;
                        let _ = converter
                            .convert_to_bgra(&cons, imp.texture(), surf.metadata())
                            .unwrap();
                    }
                } else {
                    let _ = converter
                        .convert_to_bgra(&cons, imp.texture(), surf.metadata())
                        .unwrap();
                }
                imp.release_sync(0).unwrap();
                conv_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            let gpu_c = prod.query_memory_usage();
            let c_tag = if use_shared_dst {
                "C: NV12+GPU VP (shared)"
            } else {
                "C: NV12+GPU VP (local RT)"
            };
            print_timing_row(
                label,
                c_tag,
                &conv_ms,
                (conv_ms.len() as f64) / t_c.elapsed().as_secs_f64().max(0.001),
                0.0, // 0 CPU copy bytes!
                gpu_c.dedicated_bytes,
                gpu_c.shared_bytes,
            );
        }

        // (D) BGRA8 shared texture upload/sync overhead (30 frames)
        {
            let mut bgra_surf = SharedGpuSurface::create(
                &prod,
                w,
                h,
                SharedPixelFormat::Bgra8,
                VideoColorSpace::Bt709,
                VideoNominalRange::Full,
                1,
            )
            .unwrap();
            let imp =
                ImportedSharedTexture::open(&cons, bgra_surf.as_handle(), bgra_surf.metadata())
                    .unwrap();
            let mut d_ms = Vec::with_capacity(30);
            let t_d = Instant::now();
            for frame_i in 0..30_u64 {
                let t0 = Instant::now();
                bgra_surf.acquire_sync(0, 500).unwrap();
                bgra_surf.set_frame_timing(frame_i * 33, 1);
                bgra_surf.release_sync(1).unwrap();
                imp.acquire_sync(1, 500).unwrap();
                imp.release_sync(0).unwrap();
                d_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            let gpu_d = prod.query_memory_usage();
            print_timing_row(
                label,
                "D: BGRA8 Shared sync",
                &d_ms,
                30.0 / t_d.elapsed().as_secs_f64().max(0.001),
                bgra_bytes * 30.0 / (1024.0 * 1024.0),
                gpu_d.dedicated_bytes,
                gpu_d.shared_bytes,
            );
        }
    }
}

#[cfg(all(feature = "servo-engine", windows))]
fn measure_bgra_decoder(
    res: &str,
    tag: &str,
    bytes: &[u8],
    try_hw: bool,
    frame_bytes: f64,
    gpu_probe: &helix_media::D3d11VideoContext,
) {
    use std::time::Instant;

    use helix_media::wmf::decoder::WmfSourceDecoder;
    use helix_media::wmf::memory_stream::MemoryStreamHandle;
    use helix_media::MediaLimits;

    let st = MemoryStreamHandle::new(MediaLimits::default().max_stream_buffer_bytes);
    st.push(bytes).unwrap();
    st.mark_eof();
    let mut dec = WmfSourceDecoder::open(&st, MediaLimits::default(), try_hw).unwrap();
    // Warm-up 1 frame
    if let Ok(Some(f)) = dec.read_next_video_frame() {
        dec.recycle_frame_buffer(f.bgra);
    }
    let mut times = Vec::with_capacity(30);
    let t_all = Instant::now();
    while times.len() < 30 {
        let t0 = Instant::now();
        let Ok(Some(f)) = dec.read_next_video_frame() else {
            break;
        };
        dec.recycle_frame_buffer(f.bgra);
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let gpu = gpu_probe.query_memory_usage();
    print_timing_row(
        res,
        tag,
        &times,
        (times.len() as f64) / t_all.elapsed().as_secs_f64().max(0.001),
        frame_bytes * 30.0 / (1024.0 * 1024.0),
        gpu.dedicated_bytes,
        gpu.shared_bytes,
    );
}

#[cfg(all(feature = "servo-engine", windows))]
fn print_timing_row(
    res: &str,
    pipeline: &str,
    samples: &[f64],
    fps: f64,
    bw_mib_s: f64,
    gpu_ded: u64,
    gpu_shr: u64,
) {
    if samples.is_empty() {
        println!("| {res} | {pipeline} | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |");
        return;
    }
    let mut s = samples.to_vec();
    s.sort_by(f64::total_cmp);
    let min = s[0];
    let max = s[s.len() - 1];
    let med = s[s.len() / 2];
    let p95 = s[((s.len() - 1) as f64 * 0.95).round() as usize];
    println!(
        "| {res} | {pipeline} | {} | {med:.2} | {p95:.2} | {min:.2} | {max:.2} | {fps:.1} | {bw_mib_s:.1} | {:.2} | {:.2} |",
        s.len(),
        (gpu_ded as f64) / (1024.0 * 1024.0),
        (gpu_shr as f64) / (1024.0 * 1024.0),
    );
}
