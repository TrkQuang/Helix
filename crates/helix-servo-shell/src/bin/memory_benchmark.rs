//! Reproducible multi-process memory benchmark runner for Helix Browser (`#![forbid(unsafe_code)]`).
//!
//! Includes a deterministic localhost HTTP server for controlled JS-heavy (Scenario E) and
//! multi-image (Scenario F) workloads, samples every live process using `PROCESS_MEMORY_COUNTERS_EX2`,
//! records median/p95 across repeats, and writes raw JSON + CSV evidence.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use helix_servo_shell::memory_profiler::{BrowserMemorySample, MemoryProfiler, SeriesSummary};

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

fn spawn_workload_server() -> (String, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost workload server");
    let _ = listener.set_nonblocking(true);
    let port = listener.local_addr().expect("local_addr").port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    // Pre-generate one deterministic 256x256 RGBA PNG per index (reused across requests).
    let pngs: Vec<Vec<u8>> = (0_u8..20).map(|i| build_png_bytes(256, 256, i)).collect();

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
                    if let Some(rest) = path.strip_prefix("/img/") {
                        let idx = rest.trim_end_matches(".png").parse::<usize>().unwrap_or(0)
                            % pngs.len();
                        let body = &pngs[idx];
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(body);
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
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                            html.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(html.as_bytes());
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
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                            html.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(html.as_bytes());
                    } else {
                        let html = "<!doctype html><html><head><title>Helix Light</title></head><body><h1>Helix Light Page</h1><p>Deterministic local test page.</p></body></html>";
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                            html.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(html.as_bytes());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(_) => break,
            }
        }
    });
    (format!("http://127.0.0.1:{port}"), stop, handle)
}

#[derive(Clone, Debug)]
struct RunSpec {
    name: String,
    urls: Vec<String>,
    extra_args: Vec<String>,
    repeats: usize,
    sample_at_secs: Vec<u64>,
    timeout_ms: u64,
}

fn run_once(
    exe: &Path,
    spec: &RunSpec,
    run_idx: usize,
) -> (Vec<BrowserMemorySample>, String, bool) {
    let metrics_file = std::env::temp_dir().join(format!(
        "helix-mbench-{}-{run_idx}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&metrics_file);
    let max_wait = spec.sample_at_secs.iter().copied().max().unwrap_or(5);
    let auto_close_ms = (max_wait + 4) * 1000;

    let mut cmd = Command::new(exe);
    cmd.args(["--headless", "--timeout-ms", &spec.timeout_ms.to_string()]);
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
        Err(e) => return (Vec::new(), format!("spawn_err:{e}"), false),
    };
    let pid = child.id();

    let mut samples = Vec::new();
    let mut peak = BrowserMemorySample::default();
    let mut next_idx = 0_usize;
    let deadline = Duration::from_secs(max_wait + 28);

    while start.elapsed() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        let secs_elapsed = start.elapsed().as_secs();
        let ms_elapsed = start.elapsed().as_millis() as u64;
        let live = MemoryProfiler::sample_tree(pid, None, "poll", ms_elapsed, true);
        if live.total_private_bytes > peak.total_private_bytes {
            peak = live.clone();
            peak.label = String::from("peak");
        }
        if let Some(&target_s) = spec.sample_at_secs.get(next_idx) {
            if secs_elapsed >= target_s {
                let mut cp = live;
                cp.label = format!("t_{target_s}s");
                samples.push(cp);
                next_idx += 1;
            }
        }
        thread::sleep(Duration::from_millis(500));
    }

    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let ok = child.wait().is_ok_and(|s| s.success());
    if peak.process_count > 0 {
        samples.push(peak);
    }
    let metrics_json = std::fs::read_to_string(&metrics_file).unwrap_or_default();
    let _ = std::fs::remove_file(&metrics_file);
    // Clean up brief exit window so next run starts clean.
    thread::sleep(Duration::from_millis(350));
    (samples, metrics_json, ok)
}

fn extract_json_num(json: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\":");
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    rest[..end].trim().parse::<f64>().ok()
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
            "Usage: memory_benchmark --exe <helix-servo.exe> --out-prefix <path> [--tag <name>] [--quick] [--multiprocess]"
        );
        return ExitCode::from(2);
    };
    let exe = PathBuf::from(exe_s);
    if !exe.exists() {
        eprintln!("Target executable not found: {}", exe.display());
        return ExitCode::FAILURE;
    }
    let out_prefix =
        get("--out-prefix").unwrap_or_else(|| String::from("docs/phase-13.3/data/run"));
    let tag = get("--tag").unwrap_or_else(|| String::from("run"));
    let quick = args.iter().any(|a| a == "--quick");
    let use_mp = !args.iter().any(|a| a == "--single-process");
    let mp_args: Vec<String> = if use_mp {
        vec![String::from("-M")]
    } else {
        Vec::new()
    };

    let (base_url, stop, srv) = spawn_workload_server();
    let rep_std = if quick { 2 } else { 5 };
    let rep_med = if quick { 1 } else { 3 };
    let specs = vec![
        RunSpec {
            name: String::from("A_cold_blank"),
            urls: vec![String::from("helix://newtab")],
            extra_args: mp_args.clone(),
            repeats: rep_std,
            sample_at_secs: if quick { vec![5] } else { vec![5, 30] },
            timeout_ms: 15_000,
        },
        RunSpec {
            name: String::from("B_single_example"),
            urls: vec![String::from("https://example.com/")],
            extra_args: mp_args.clone(),
            repeats: rep_std,
            sample_at_secs: if quick { vec![5] } else { vec![5, 30] },
            timeout_ms: 20_000,
        },
        RunSpec {
            name: String::from("C_1tab_same_site"),
            urls: vec![String::from("https://example.com/?t=1")],
            extra_args: mp_args.clone(),
            repeats: rep_med,
            sample_at_secs: vec![5],
            timeout_ms: 20_000,
        },
        RunSpec {
            name: String::from("C_2tab_same_site"),
            urls: (1..=2)
                .map(|i| format!("https://example.com/?t={i}"))
                .collect(),
            extra_args: mp_args.clone(),
            repeats: rep_med,
            sample_at_secs: vec![5],
            timeout_ms: 25_000,
        },
        RunSpec {
            name: String::from("C_5tab_same_site"),
            urls: (1..=5)
                .map(|i| format!("https://example.com/?t={i}"))
                .collect(),
            extra_args: mp_args.clone(),
            repeats: rep_med,
            sample_at_secs: vec![6],
            timeout_ms: 25_000,
        },
        RunSpec {
            name: String::from("C_10tab_same_site"),
            urls: (1..=10)
                .map(|i| format!("https://example.com/?t={i}"))
                .collect(),
            extra_args: mp_args.clone(),
            repeats: rep_std,
            sample_at_secs: vec![8],
            timeout_ms: 30_000,
        },
        RunSpec {
            name: String::from("C_10tab_3origins"),
            urls: vec![
                "https://example.com/",
                "https://example.org/",
                "https://example.net/",
                "https://example.com/?1",
                "https://example.org/?1",
                "https://example.net/?1",
                "https://example.com/?2",
                "https://example.org/?2",
                "https://example.net/?2",
                "https://example.com/?3",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            extra_args: mp_args.clone(),
            repeats: rep_std,
            sample_at_secs: vec![8],
            timeout_ms: 30_000,
        },
        RunSpec {
            name: String::from("E_js_heavy_local"),
            urls: vec![format!("{base_url}/js-heavy")],
            extra_args: mp_args.clone(),
            repeats: rep_med,
            sample_at_secs: vec![4, 12],
            timeout_ms: 20_000,
        },
        RunSpec {
            name: String::from("F_images_20png_local"),
            urls: vec![format!("{base_url}/images")],
            extra_args: mp_args,
            repeats: rep_med,
            sample_at_secs: vec![5, 12],
            timeout_ms: 20_000,
        },
    ];

    let mut csv_rows: Vec<(String, BrowserMemorySample)> = Vec::new();
    let mut json_entries: Vec<String> = Vec::new();

    for spec in &specs {
        let mut priv_peaks_mb = Vec::new();
        let mut pws_peaks_mb = Vec::new();
        let mut ws_sums_mb = Vec::new();
        let mut init_ms_vec = Vec::new();
        let mut ok_count = 0_usize;
        let mut last_proc_count = 0_usize;
        let mut last_verified = 0_usize;

        for r in 0..spec.repeats {
            let (samples, mjson, ok) = run_once(&exe, spec, r);
            if ok {
                ok_count += 1;
            }
            if let Some(im) = extract_json_num(&mjson, "init_ms") {
                init_ms_vec.push(im);
            }
            if let Some(pk) = samples.iter().find(|s| s.label == "peak") {
                priv_peaks_mb.push(pk.total_private_bytes as f64 / (1024.0 * 1024.0));
                pws_peaks_mb.push(pk.total_ws_private_bytes as f64 / (1024.0 * 1024.0));
                ws_sums_mb.push(pk.total_ws_sum_bytes as f64 / (1024.0 * 1024.0));
                last_proc_count = pk.process_count;
                last_verified = pk.sandbox_verified_count;
            }
            for s in samples {
                csv_rows.push((spec.name.clone(), s));
            }
        }

        let sp = SeriesSummary::from_slice(&priv_peaks_mb);
        let sw = SeriesSummary::from_slice(&pws_peaks_mb);
        let ss = SeriesSummary::from_slice(&ws_sums_mb);
        let si = SeriesSummary::from_slice(&init_ms_vec);
        println!(
            "[{tag}:{}] ok={ok_count}/{} procs={last_proc_count} ac={last_verified} priv_med={:.2}MB (p95={:.2}) privWS_med={:.2}MB (p95={:.2}) wsSum_med={:.2}MB init_med={:.1}ms",
            spec.name, spec.repeats, sp.median, sp.p95, sw.median, sw.p95, ss.median, si.median
        );
        json_entries.push(format!(
            "{{\"scenario\":\"{}\",\"tag\":\"{}\",\"repeats\":{},\"ok\":{},\"procs\":{},\"sandbox_verified\":{},\"private_mb\":{{\"median\":{:.2},\"p95\":{:.2},\"min\":{:.2},\"max\":{:.2}}},\"ws_private_mb\":{{\"median\":{:.2},\"p95\":{:.2}}},\"ws_sum_mb\":{{\"median\":{:.2},\"p95\":{:.2}}},\"init_ms\":{{\"median\":{:.2},\"p95\":{:.2}}}}}",
            spec.name, tag, spec.repeats, ok_count, last_proc_count, last_verified,
            sp.median, sp.p95, sp.min, sp.max, sw.median, sw.p95, ss.median, ss.p95, si.median, si.p95
        ));
    }

    stop.store(true, Ordering::Release);
    let _ = srv.join();

    let json_path = PathBuf::from(format!("{out_prefix}.json"));
    let csv_path = PathBuf::from(format!("{out_prefix}.csv"));
    if let Some(parent) = json_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let json_body = format!("[\n{}\n]\n", json_entries.join(",\n"));
    let _ = std::fs::write(&json_path, json_body);
    let csv_refs: Vec<(&str, BrowserMemorySample)> = csv_rows
        .iter()
        .map(|(n, s)| (n.as_str(), s.clone()))
        .collect();
    if let Err(e) = MemoryProfiler::write_csv(&csv_path, &csv_refs) {
        eprintln!("Failed to write CSV: {e}");
        return ExitCode::FAILURE;
    }
    println!("Wrote {} and {}", json_path.display(), csv_path.display());
    ExitCode::SUCCESS
}
