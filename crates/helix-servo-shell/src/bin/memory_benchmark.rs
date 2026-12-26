//! Reproducible multi-process memory benchmark runner for Helix Browser (`#![forbid(unsafe_code)]`).
//!
//! Covers scenarios A–L:
//! - `A_startup_0_tabs` (note: current `helix-servo` defaults to `helix://newtab` when no `--tab` is passed)
//! - `B_1_blank_tab` (`about:blank`)
//! - `C_5_blank_tabs` (5 × `about:blank`)
//! - `D_10_blank_tabs` (10 × `about:blank`)
//! - `E_5_ordinary_sites_local` (5 distinct local HTTP HTML/CSS pages)
//! - `F_10_ordinary_sites_local` (10 distinct local HTTP HTML/CSS pages)
//! - `G_js_heavy_local` (deterministic JS allocation + DOM creation workload)
//! - `H_images_20png_local` (20 deterministic RGBA PNG images)
//! - `I_video_playback_local` (local `<video>` endpoint when `--video-mp4 <file>` is supplied)
//! - `J_10_tabs_plus_video_local` (10 blank tabs + local `<video>` when `--video-mp4 <file>` is supplied)
//! - `K_close_all_recovery` (uses `--lifecycle-test` to measure `after_close_delta_bytes`)
//! - `L_open_close_<N>_tabs` (repeated open/close churn across waves totaling actual executed tabs, e.g., 10 with `--quick`, 100 full)
//!
//! Emits JSON, CSV, and bilingual Vietnamese/English Markdown attribution reports.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use helix_servo_shell::memory_profiler::{
    bytes_i64_to_mb, bytes_to_mb, format_churn_scenario_name, format_gpu_mb_or_na, json_escape,
    BrowserMemorySample, ChildProcessHint, GpuMemoryCounters, MemoryProfiler, ProcessRole,
    SeriesSummary, SoakSeriesStats,
};

fn build_png_bytes(width: u32, height: u32, seed: u8) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            raw.push((x as u8).wrapping_add(seed.wrapping_mul(17)));
            raw.push((y as u8).wrapping_add(seed.wrapping_mul(31)));
            raw.push(((x ^ y) as u8).wrapping_add(seed.wrapping_mul(53)));
            raw.push(255);
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        if let Ok(mut w) = enc.write_header() {
            let _ = w.write_image_data(&raw);
        }
    }
    out
}

fn spawn_workload_server(
    video_mp4: Option<&PathBuf>,
) -> Result<(String, Arc<AtomicBool>, thread::JoinHandle<()>), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("bind failed: {e}"))?;
    let _ = listener.set_nonblocking(true);
    let port = listener
        .local_addr()
        .map_err(|e| format!("local_addr failed: {e}"))?
        .port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    // Pre-generate deterministic 256x256 RGBA PNGs reused across requests.
    let pngs: Vec<Vec<u8>> = (0_u8..20).map(|i| build_png_bytes(256, 256, i)).collect();
    let video_bytes = video_mp4
        .as_ref()
        .and_then(|p| std::fs::read(p).ok())
        .map(Arc::new);

    let handle = thread::spawn(move || {
        while !stop_bg.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let mut req = [0_u8; 2048];
                    let n = stream.read(&mut req).unwrap_or(0);
                    let req_s = String::from_utf8_lossy(&req[..n]);
                    let path = req_s
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/");
                    serve_request(&mut stream, path, &pngs, video_bytes.as_ref());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(_) => break,
            }
        }
    });
    Ok((format!("http://127.0.0.1:{port}"), stop, handle))
}

fn write_http_response(stream: &mut std::net::TcpStream, status: &str, ctype: &str, body: &[u8]) {
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(hdr.as_bytes());
    let _ = stream.write_all(body);
}

fn serve_request(
    stream: &mut std::net::TcpStream,
    path: &str,
    pngs: &[Vec<u8>],
    video_bytes: Option<&Arc<Vec<u8>>>,
) {
    if let Some(rest) = path.strip_prefix("/img/") {
        if pngs.is_empty() {
            write_http_response(stream, "404 Not Found", "text/plain", b"no images");
            return;
        }
        let idx = rest.trim_end_matches(".png").parse::<usize>().unwrap_or(0) % pngs.len();
        write_http_response(stream, "200 OK", "image/png", &pngs[idx]);
    } else if path.starts_with("/video.mp4") {
        if let Some(bytes) = video_bytes {
            write_http_response(stream, "200 OK", "video/mp4", bytes.as_slice());
        } else {
            write_http_response(stream, "404 Not Found", "text/plain", b"missing mp4");
        }
    } else if path.starts_with("/video-page") {
        let html = "<!doctype html><html><head><meta charset='utf-8'><title>Helix Video Bench</title><style>body{margin:0;background:#111}video{width:100vw;height:100vh;object-fit:contain;display:block}</style></head><body><video src='/video.mp4' autoplay muted loop playsinline></video></body></html>";
        write_http_response(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            html.as_bytes(),
        );
    } else if path.starts_with("/js-heavy") {
        let html = r#"<!doctype html><html><head><title>Helix JS Workload</title></head><body><h1>JS Workload</h1><div id="out">running</div><script>
const chunks = [];
for (let i = 0; i < 32; i++) {
  const arr = new Uint8Array(512 * 1024);
  for (let j = 0; j < arr.length; j += 4096) arr[j] = (i + j) & 255;
  chunks.push(arr);
}
const frag = document.createDocumentFragment();
for (let i = 0; i < 600; i++) {
  const el = document.createElement('span');
  el.textContent = 'n' + i + ' ';
  frag.appendChild(el);
}
document.body.appendChild(frag);
let sum = 0;
for (let i = 0; i < chunks.length; i++) sum += chunks[i][0];
document.getElementById('out').textContent = 'done:' + sum + ':mb=' + (chunks.length * 0.5);
</script></body></html>"#;
        write_http_response(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            html.as_bytes(),
        );
    } else if path.starts_with("/images") {
        let mut html = String::from(
            "<!doctype html><html><head><title>Helix Image Workload</title></head><body><h1>20 PNG Images</h1>",
        );
        for i in 0..20 {
            let _ = write!(
                html,
                "<img src=\"/img/{i}.png\" width=\"128\" height=\"128\" alt=\"img{i}\">"
            );
        }
        html.push_str("</body></html>");
        write_http_response(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            html.as_bytes(),
        );
    } else if let Some(rest) = path.strip_prefix("/site/") {
        let id = rest.trim_matches('/').parse::<usize>().unwrap_or(0);
        let mut html = String::with_capacity(2048);
        let _ = write!(
            html,
            "<!doctype html><html><head><meta charset='utf-8'><title>Helix Local Site {id}</title>\
             <style>body{{font-family:system-ui,sans-serif;max-width:780px;margin:2rem auto;line-height:1.6;color:#222}}\
             header{{border-bottom:2px solid #0a5;padding-bottom:.5rem}}article{{margin:1rem 0;padding:1rem;background:#f4f6f8;border-radius:6px}}</style></head>\
             <body><header><h1>Local Article #{id}</h1><nav>Home · Docs · About</nav></header><main>"
        );
        for p in 0..8 {
            let _ = write!(
                html,
                "<article><h2>Section {id}.{p}</h2><p>Deterministic local workload simulating ordinary document layout, styling, and text shaping without external network variance.</p></article>"
            );
        }
        html.push_str("</main></body></html>");
        write_http_response(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            html.as_bytes(),
        );
    } else {
        let html = "<!doctype html><html><head><title>Helix Light</title></head><body><h1>Helix Light Page</h1><p>Deterministic local test page.</p></body></html>";
        write_http_response(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            html.as_bytes(),
        );
    }
}

/// Resolves exact child process roles via Windows command lines only at checkpoint boundaries.
#[cfg(windows)]
fn discover_child_hints(
    browser_pid: u32,
    cache: &mut HashMap<u32, ProcessRole>,
) -> Vec<ChildProcessHint> {
    let raw_pids = helix_sandbox::enumerate_child_pids(browser_pid);
    let needs_query = raw_pids.iter().any(|pid| !cache.contains_key(pid));
    if needs_query {
        let ps_cmd = format!(
            "Get-CimInstance Win32_Process -Filter \"ParentProcessId={browser_pid}\" | ForEach-Object {{ \"$($_.ProcessId)|$($_.CommandLine)\" }}"
        );
        if let Ok(out) = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps_cmd])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if let Some((pid_s, cmdline)) = line.split_once('|') {
                    if let Ok(pid) = pid_s.trim().parse::<u32>() {
                        cache.insert(pid, ProcessRole::from_cmdline(cmdline));
                    }
                }
            }
        }
    }
    raw_pids
        .into_iter()
        .filter(|&pid| pid != browser_pid)
        .map(|pid| {
            let role = cache.get(&pid).copied().unwrap_or(ProcessRole::OtherChild);
            ChildProcessHint::new(pid, role)
        })
        .collect()
}

#[cfg(not(windows))]
fn discover_child_hints(
    browser_pid: u32,
    _cache: &mut HashMap<u32, ProcessRole>,
) -> Vec<ChildProcessHint> {
    helix_sandbox::enumerate_child_pids(browser_pid)
        .into_iter()
        .filter(|&pid| pid != browser_pid)
        .map(|pid| ChildProcessHint::new(pid, ProcessRole::Renderer))
        .collect()
}

#[derive(Clone, Debug)]
struct RunSpec {
    name: String,
    urls: Vec<String>,
    extra_args: Vec<String>,
    repeats: usize,
    sample_at_secs: Vec<u64>,
    timeout_ms: u64,
    note: String,
    skip_reason: Option<String>,
}

fn run_once(
    exe: &Path,
    spec: &RunSpec,
    run_idx: usize,
    headless: bool,
) -> (Vec<BrowserMemorySample>, String, String, bool) {
    let metrics_file = std::env::temp_dir().join(format!(
        "helix-mbench-{}-{run_idx}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&metrics_file);
    let max_wait = spec.sample_at_secs.iter().copied().max().unwrap_or(5);
    let auto_close_ms = (max_wait + 4) * 1000;

    let mut cmd = Command::new(exe);
    if headless {
        cmd.arg("--headless");
    }
    cmd.args(["--timeout-ms", &spec.timeout_ms.to_string()]);
    cmd.args(["--auto-close-ms", &auto_close_ms.to_string()]);
    cmd.args(["--metrics-json", &metrics_file.to_string_lossy()]);
    for arg in &spec.extra_args {
        cmd.arg(arg);
    }
    for u in &spec.urls {
        cmd.args(["--tab", u]);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::null());

    let start = Instant::now();
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (Vec::new(), String::new(), format!("spawn_err:{e}"), false),
    };
    let pid = child.id();

    let mut samples = Vec::new();
    let mut role_cache: HashMap<u32, ProcessRole> = HashMap::new();
    let mut peak = BrowserMemorySample::default();
    let mut next_idx = 0_usize;
    let deadline = Duration::from_secs(max_wait + 45);

    while start.elapsed() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        let secs_elapsed = start.elapsed().as_secs();
        let ms_elapsed = start.elapsed().as_millis() as u64;
        if let Some(&target_s) = spec.sample_at_secs.get(next_idx) {
            if secs_elapsed >= target_s {
                let hints = discover_child_hints(pid, &mut role_cache);
                let cp = MemoryProfiler::sample_tree_with_hints(
                    pid,
                    GpuMemoryCounters::unqueried(),
                    &hints,
                    format!("t_{target_s}s"),
                    ms_elapsed,
                    true,
                );
                if cp.total_private_bytes > peak.total_private_bytes {
                    peak = cp.clone();
                    peak.label = String::from("peak");
                }
                samples.push(cp);
                next_idx += 1;
            }
        } else {
            let live = MemoryProfiler::sample_tree(pid, None, "poll", ms_elapsed, false);
            if live.total_private_bytes > peak.total_private_bytes {
                let hints = discover_child_hints(pid, &mut role_cache);
                peak = MemoryProfiler::sample_tree_with_hints(
                    pid,
                    GpuMemoryCounters::unqueried(),
                    &hints,
                    "peak",
                    ms_elapsed,
                    true,
                );
            }
        }
        thread::sleep(Duration::from_millis(500));
    }

    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let output = child.wait_with_output();
    let (ok, stdout_txt) = match output {
        Ok(o) => (
            o.status.success(),
            String::from_utf8_lossy(&o.stdout).into_owned(),
        ),
        Err(_) => (false, String::new()),
    };
    if peak.process_count > 0 {
        samples.push(peak);
    }
    let metrics_json = std::fs::read_to_string(&metrics_file).unwrap_or_default();
    let _ = std::fs::remove_file(&metrics_file);
    thread::sleep(Duration::from_millis(350));
    (samples, stdout_txt, metrics_json, ok)
}

fn extract_json_num(json: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\":");
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    rest[..end].trim().parse::<f64>().ok()
}

fn parse_lifecycle_delta(stdout_txt: &str) -> (Option<u64>, Option<u64>, Option<i64>) {
    let mut open_priv = None;
    let mut closed_priv = None;
    for line in stdout_txt.lines() {
        if let Some(json) = line.strip_prefix("LIFECYCLE_JSON=") {
            if json.contains("\"label\":\"lifecycle_open_all\"") {
                open_priv = extract_json_num(json, "total_private_bytes").map(|v| v as u64);
            } else if json.contains("\"label\":\"lifecycle_closed_all_15s\"") {
                closed_priv = extract_json_num(json, "total_private_bytes").map(|v| v as u64);
            }
        }
    }
    let delta = match (open_priv, closed_priv) {
        (Some(o), Some(c)) => Some(helix_servo_shell::memory_profiler::compute_signed_delta(
            c, o,
        )),
        _ => None,
    };
    (open_priv, closed_priv, delta)
}

#[allow(clippy::too_many_lines)]
fn build_scenarios(
    base_url: &str,
    mp_args: &[String],
    quick: bool,
    has_video: bool,
    cycles_tabs: usize,
) -> Vec<RunSpec> {
    let rep_std = if quick { 1 } else { 3 };
    let rep_med = if quick { 1 } else { 2 };
    let mp = mp_args.to_vec();
    let video_skip = if has_video {
        None
    } else {
        Some(String::from("BLOCKED: missing --video-mp4 <path>"))
    };

    let mut lifecycle_args = mp.clone();
    lifecycle_args.push(String::from("--lifecycle-test"));

    let mut specs = vec![
        RunSpec {
            name: String::from("A_startup_0_tabs"),
            urls: Vec::new(),
            extra_args: mp.clone(),
            repeats: rep_std,
            sample_at_secs: vec![5],
            timeout_ms: 15_000,
            note: String::from(
                "helix-servo defaults to helix://newtab when no --tab is provided (no 0-tab flag yet)",
            ),
            skip_reason: None,
        },
        RunSpec {
            name: String::from("B_1_blank_tab"),
            urls: vec![String::from("about:blank")],
            extra_args: mp.clone(),
            repeats: rep_std,
            sample_at_secs: vec![5],
            timeout_ms: 15_000,
            note: String::from("Single about:blank tab baseline"),
            skip_reason: None,
        },
        RunSpec {
            name: String::from("C_5_blank_tabs"),
            urls: vec![String::from("about:blank"); 5],
            extra_args: mp.clone(),
            repeats: rep_med,
            sample_at_secs: vec![6],
            timeout_ms: 25_000,
            note: String::from("5 idle about:blank tabs"),
            skip_reason: None,
        },
        RunSpec {
            name: String::from("D_10_blank_tabs"),
            urls: vec![String::from("about:blank"); 10],
            extra_args: mp.clone(),
            repeats: rep_med,
            sample_at_secs: vec![8],
            timeout_ms: 30_000,
            note: String::from("10 idle about:blank tabs"),
            skip_reason: None,
        },
        RunSpec {
            name: String::from("E_5_ordinary_sites_local"),
            urls: (1..=5).map(|i| format!("{base_url}/site/{i}")).collect(),
            extra_args: mp.clone(),
            repeats: rep_med,
            sample_at_secs: vec![6],
            timeout_ms: 25_000,
            note: String::from("5 distinct local HTTP HTML/CSS article pages"),
            skip_reason: None,
        },
        RunSpec {
            name: String::from("F_10_ordinary_sites_local"),
            urls: (1..=10).map(|i| format!("{base_url}/site/{i}")).collect(),
            extra_args: mp.clone(),
            repeats: rep_med,
            sample_at_secs: vec![8],
            timeout_ms: 30_000,
            note: String::from("10 distinct local HTTP HTML/CSS article pages"),
            skip_reason: None,
        },
        RunSpec {
            name: String::from("G_js_heavy_local"),
            urls: vec![format!("{base_url}/js-heavy")],
            extra_args: mp.clone(),
            repeats: rep_med,
            sample_at_secs: vec![4, 12],
            timeout_ms: 20_000,
            note: String::from("16 MiB Uint8Array + 600 DOM nodes"),
            skip_reason: None,
        },
        RunSpec {
            name: String::from("H_images_20png_local"),
            urls: vec![format!("{base_url}/images")],
            extra_args: mp.clone(),
            repeats: rep_med,
            sample_at_secs: vec![5, 12],
            timeout_ms: 20_000,
            note: String::from("20 deterministic 256x256 RGBA PNG images"),
            skip_reason: None,
        },
        RunSpec {
            name: String::from("I_video_playback_local"),
            urls: vec![format!("{base_url}/video-page")],
            extra_args: mp.clone(),
            repeats: rep_med,
            sample_at_secs: vec![6],
            timeout_ms: 25_000,
            note: String::from("Local H.264/AAC MP4 playback"),
            skip_reason: video_skip.clone(),
        },
        RunSpec {
            name: String::from("J_10_tabs_plus_video_local"),
            urls: {
                let mut u = vec![String::from("about:blank"); 10];
                u.push(format!("{base_url}/video-page"));
                u
            },
            extra_args: mp,
            repeats: rep_med,
            sample_at_secs: vec![8],
            timeout_ms: 30_000,
            note: String::from("10 about:blank tabs + 1 local MP4 video tab"),
            skip_reason: video_skip,
        },
        RunSpec {
            name: String::from("K_close_all_recovery"),
            urls: (1..=5).map(|i| format!("{base_url}/site/{i}")).collect(),
            extra_args: lifecycle_args.clone(),
            repeats: 1,
            sample_at_secs: vec![5],
            timeout_ms: 25_000,
            note: String::from("Open 5 sites, close half (15s), close all (15s), measure recovery delta"),
            skip_reason: None,
        },
    ];

    let batch_size = 10_usize;
    let waves = (cycles_tabs / batch_size).max(1);
    let actual_churn_tabs = waves * batch_size;
    specs.push(RunSpec {
        name: format_churn_scenario_name(actual_churn_tabs),
        urls: (1..=batch_size)
            .map(|i| format!("{base_url}/site/{i}"))
            .collect(),
        extra_args: lifecycle_args,
        repeats: waves,
        sample_at_secs: vec![6],
        timeout_ms: 30_000,
        note: format!(
            "Repeated open/close churn: {waves} wave(s) x {batch_size} tabs = {actual_churn_tabs} actual tabs"
        ),
        skip_reason: None,
    });

    specs
}

#[allow(clippy::too_many_lines)]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |flag: &str| -> Option<String> {
        let idx = args.iter().position(|a| a == flag)?;
        args.get(idx + 1).cloned()
    };
    let Some(exe_s) = get("--exe") else {
        eprintln!(
            "Usage: memory_benchmark --exe <helix-servo.exe> --out-prefix <path> [--tag <name>] [--quick] [--single-process] [--gui] [--scenario <substr>] [--video-mp4 <file>] [--cycles <N>]"
        );
        return ExitCode::from(2);
    };
    let exe = PathBuf::from(exe_s);
    if !exe.exists() {
        eprintln!("Target executable not found: {}", exe.display());
        return ExitCode::FAILURE;
    }
    let out_prefix =
        get("--out-prefix").unwrap_or_else(|| String::from("docs/phase-16/data/mem_run"));
    let tag = get("--tag").unwrap_or_else(|| String::from("run"));
    let quick = args.iter().any(|a| a == "--quick");
    let headless = !args.iter().any(|a| a == "--gui");
    let use_mp = !args.iter().any(|a| a == "--single-process");
    let scenario_filter = get("--scenario");
    let video_mp4 = get("--video-mp4").map(PathBuf::from).filter(|p| p.exists());
    let cycles_tabs = get("--cycles")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n >= 10)
        .unwrap_or(if quick { 10 } else { 100 });
    let actual_churn_tabs = (cycles_tabs / 10).max(1) * 10;

    let mp_args: Vec<String> = if use_mp {
        vec![String::from("-M")]
    } else {
        Vec::new()
    };

    let (base_url, stop, srv) = match spawn_workload_server(video_mp4.as_ref()) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Failed to start local workload server: {e}");
            return ExitCode::FAILURE;
        }
    };

    let specs = build_scenarios(&base_url, &mp_args, quick, video_mp4.is_some(), cycles_tabs);
    let mut csv_rows: Vec<(String, BrowserMemorySample)> = Vec::new();
    let mut json_entries: Vec<String> = Vec::new();
    let mut md_out = String::with_capacity(4096);
    let _ = writeln!(
        md_out,
        "# Báo cáo Benchmark Bộ nhớ Helix (`{tag}`)\n\n- Chế độ: `{}` · Multiprocess: `{use_mp}` · Actual churn tabs (L): `{actual_churn_tabs}` (requested `{cycles_tabs}`)\n",
        if headless { "headless" } else { "gui" }
    );
    md_out.push_str(
        "| Scenario | Status | OK | Procs | Browser MB | Renderer MB | Media MB | Total Priv MB (med/p95) | WS Total MB (med) | WS Priv MB (med) | GPU Ded MB | Threads | Handles | Growth MB/min | Recovery Delta | Note |\n",
    );
    md_out.push_str(
        "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|\n",
    );

    for spec in &specs {
        if let Some(ref f) = scenario_filter {
            if !spec
                .name
                .to_ascii_lowercase()
                .contains(&f.to_ascii_lowercase())
            {
                continue;
            }
        }
        if let Some(ref reason) = spec.skip_reason {
            println!("[{tag}:{}] SKIPPED ({reason})", spec.name);
            let _ = writeln!(
                md_out,
                "| `{}` | SKIPPED | 0/0 | 0 | N/A | N/A | N/A | N/A | N/A | N/A | N/A | 0 | 0 | N/A | N/A | {} |",
                spec.name, reason
            );
            json_entries.push(format!(
                "{{\"scenario\":\"{}\",\"tag\":\"{}\",\"status\":\"SKIPPED\",\"reason\":\"{}\"}}",
                json_escape(&spec.name),
                json_escape(&tag),
                json_escape(reason)
            ));
            continue;
        }

        let mut priv_peaks_mb = Vec::new();
        let mut pws_peaks_mb = Vec::new();
        let mut ws_sums_mb = Vec::new();
        let mut browser_priv_mb = Vec::new();
        let mut renderer_priv_mb = Vec::new();
        let mut media_priv_mb = Vec::new();
        let mut init_ms_vec = Vec::new();
        let mut recovery_deltas = Vec::new();
        let mut growth_slopes = Vec::new();
        let mut ok_count = 0_usize;
        let mut last_proc_count = 0_usize;
        let mut last_verified = 0_usize;
        let mut last_threads = 0_u64;
        let mut last_handles = 0_u64;
        let mut last_cpu_ms = 0_u64;
        let mut last_gpu_ded = 0_u64;
        let mut last_gpu_queried = false;
        let mut last_peak_sample = None;

        for r in 0..spec.repeats {
            let (mut samples, stdout_txt, mjson, ok) = run_once(&exe, spec, r, headless);
            if ok {
                ok_count += 1;
            }
            if let Some(im) = extract_json_num(&mjson, "init_ms") {
                init_ms_vec.push(im);
            }
            let (_open_p, _closed_p, delta_opt) = parse_lifecycle_delta(&stdout_txt);
            if let Some(d) = delta_opt {
                recovery_deltas.push(bytes_i64_to_mb(d));
            }
            let timed: Vec<BrowserMemorySample> = samples
                .iter()
                .filter(|s| s.label != "peak")
                .cloned()
                .collect();
            if timed.len() >= 2 {
                let st = SoakSeriesStats::from_samples(&timed);
                growth_slopes.push(st.private_growth_rate_mb_per_min);
            }
            if let Some(pk) = samples.iter_mut().find(|s| s.label == "peak") {
                if let Some(d) = delta_opt {
                    pk.after_close_delta_bytes = Some(d);
                    pk.attribution.after_close_delta_bytes = Some(d);
                }
                priv_peaks_mb.push(bytes_to_mb(pk.total_private_bytes));
                pws_peaks_mb.push(bytes_to_mb(pk.total_ws_private_bytes));
                ws_sums_mb.push(bytes_to_mb(pk.total_ws_sum_bytes));
                browser_priv_mb.push(bytes_to_mb(pk.attribution.browser.private_bytes));
                renderer_priv_mb.push(bytes_to_mb(pk.attribution.renderer.private_bytes));
                media_priv_mb.push(bytes_to_mb(pk.attribution.media_utility.private_bytes));
                last_proc_count = pk.process_count;
                last_verified = pk.sandbox_verified_count;
                last_threads = pk.total_threads;
                last_handles = pk.total_handles;
                last_cpu_ms = pk.total_cpu_ms;
                last_gpu_ded = pk.gpu_dedicated_bytes;
                last_gpu_queried = pk.gpu_counters_queried;
                last_peak_sample = Some(pk.clone());
            }
            for s in samples {
                csv_rows.push((spec.name.clone(), s));
            }
        }

        let sp = SeriesSummary::from_slice(&priv_peaks_mb);
        let sw = SeriesSummary::from_slice(&pws_peaks_mb);
        let ss = SeriesSummary::from_slice(&ws_sums_mb);
        let sb = SeriesSummary::from_slice(&browser_priv_mb);
        let sr = SeriesSummary::from_slice(&renderer_priv_mb);
        let sm = SeriesSummary::from_slice(&media_priv_mb);
        let si = SeriesSummary::from_slice(&init_ms_vec);
        let gpu_str = format_gpu_mb_or_na(last_gpu_ded, last_gpu_queried);
        let slope_str = if growth_slopes.is_empty() {
            String::from("N/A")
        } else {
            format!("{:+.2}", SeriesSummary::from_slice(&growth_slopes).median)
        };
        let delta_str = if recovery_deltas.is_empty() {
            String::from("N/A")
        } else {
            format!(
                "{:+.2} MB",
                SeriesSummary::from_slice(&recovery_deltas).median
            )
        };
        let churn_json = if spec.name.starts_with("L_open_close_") {
            actual_churn_tabs.to_string()
        } else {
            String::from("null")
        };

        println!(
            "[{tag}:{}] ok={ok_count}/{} procs={last_proc_count} ac={last_verified} thr={last_threads} hnd={last_handles} cpu_ms={last_cpu_ms} gpu={gpu_str} browser={:.2}MB renderer={:.2}MB media={:.2}MB priv_med={:.2}MB (p95={:.2}) wsSum_med={:.2}MB privWS_med={:.2}MB slope={slope_str} delta={delta_str} init_med={:.1}ms",
            spec.name, spec.repeats, sb.median, sr.median, sm.median, sp.median, sp.p95, ss.median, sw.median, si.median
        );
        let _ = writeln!(
            md_out,
            "| `{}` | DONE | {ok_count}/{} | {last_proc_count} | {:.2} | {:.2} | {:.2} | {:.2} / {:.2} | {:.2} | {:.2} | {gpu_str} | {last_threads} | {last_handles} | {slope_str} | {delta_str} | {} |",
            spec.name, spec.repeats, sb.median, sr.median, sm.median, sp.median, sp.p95, ss.median, sw.median, spec.note
        );
        let last_attr = last_peak_sample
            .as_ref()
            .map_or_else(|| String::from("null"), |s| s.attribution.to_json());
        let delta_json_val = if recovery_deltas.is_empty() {
            String::from("null")
        } else {
            format!("{:.2}", SeriesSummary::from_slice(&recovery_deltas).median)
        };
        let slope_json_val = if growth_slopes.is_empty() {
            String::from("null")
        } else {
            format!("{:.4}", SeriesSummary::from_slice(&growth_slopes).median)
        };
        json_entries.push(format!(
            "{{\"scenario\":\"{}\",\"tag\":\"{}\",\"status\":\"DONE\",\"repeats\":{},\"ok\":{},\"churn_tabs\":{churn_json},\"procs\":{},\"sandbox_verified\":{},\"threads\":{last_threads},\"handles\":{last_handles},\"cpu_ms\":{last_cpu_ms},\"gpu_counters_queried\":{last_gpu_queried},\"gpu_dedicated_bytes\":{last_gpu_ded},\"browser_private_mb\":{{\"median\":{:.2},\"p95\":{:.2}}},\"renderer_private_mb\":{{\"median\":{:.2},\"p95\":{:.2}}},\"media_private_mb\":{{\"median\":{:.2},\"p95\":{:.2}}},\"private_mb\":{{\"median\":{:.2},\"p95\":{:.2},\"min\":{:.2},\"max\":{:.2}}},\"ws_private_mb\":{{\"median\":{:.2},\"p95\":{:.2}}},\"ws_sum_mb\":{{\"median\":{:.2},\"p95\":{:.2}}},\"growth_slope_mb_per_min_median\":{slope_json_val},\"recovery_delta_mb_median\":{delta_json_val},\"init_ms\":{{\"median\":{:.2},\"p95\":{:.2}}},\"last_attribution\":{}}}",
            json_escape(&spec.name),
            json_escape(&tag),
            spec.repeats,
            ok_count,
            last_proc_count,
            last_verified,
            sb.median,
            sb.p95,
            sr.median,
            sr.p95,
            sm.median,
            sm.p95,
            sp.median,
            sp.p95,
            sp.min,
            sp.max,
            sw.median,
            sw.p95,
            ss.median,
            ss.p95,
            si.median,
            si.p95,
            last_attr
        ));
    }

    stop.store(true, Ordering::Release);
    let _ = srv.join();

    let json_path = PathBuf::from(format!("{out_prefix}.json"));
    let csv_path = PathBuf::from(format!("{out_prefix}.csv"));
    let md_path = PathBuf::from(format!("{out_prefix}.md"));
    let json_body = format!("[\n{}\n]\n", json_entries.join(",\n"));
    if let Err(e) = MemoryProfiler::write_json(&json_path, &json_body) {
        eprintln!("Failed to write JSON: {e}");
        return ExitCode::FAILURE;
    }
    let csv_refs: Vec<(&str, BrowserMemorySample)> = csv_rows
        .iter()
        .map(|(n, s)| (n.as_str(), s.clone()))
        .collect();
    if let Err(e) = MemoryProfiler::write_csv(&csv_path, &csv_refs) {
        eprintln!("Failed to write CSV: {e}");
        return ExitCode::FAILURE;
    }
    if let Err(e) = MemoryProfiler::write_json(&md_path, &md_out) {
        eprintln!("Failed to write Markdown: {e}");
        return ExitCode::FAILURE;
    }
    println!(
        "Wrote {}, {}, and {}",
        json_path.display(),
        csv_path.display(),
        md_path.display()
    );
    ExitCode::SUCCESS
}
