//! Helix Servo Shell standalone browser executable (`helix-servo`).

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use helix_network::{FileAccessPolicy, SchemePolicy};
use helix_servo_shell::{
    is_servo_engine_compiled, run_servo_browser_window, run_servo_headless, ServoShellConfig,
    NEW_TAB_URL,
};

#[allow(clippy::too_many_lines)]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // Handle isolated Media Utility Process entry FIRST before any browser UI setup.
    if let Some(pos) = args.iter().position(|a| a == "--media-process") {
        let (Some(pipe_name), Some(token_hex)) = (args.get(pos + 1), args.get(pos + 2)) else {
            eprintln!("Usage: helix-servo --media-process <pipe> <token_hex>");
            return ExitCode::from(2);
        };
        #[cfg(feature = "servo-engine")]
        {
            return match helix_media::run_media_utility_process(pipe_name, token_hex) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("MEDIA UTILITY ERROR: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        #[cfg(not(feature = "servo-engine"))]
        {
            let _ = (pipe_name, token_hex);
            eprintln!("helix-servo built without servo-engine feature");
            return ExitCode::FAILURE;
        }
    }

    // Print honest live WMF codec capability probe results.
    if args.iter().any(|a| a == "--probe-media") {
        #[cfg(feature = "servo-engine")]
        {
            let exe = match std::env::current_exe() {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("current_exe failed: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let broker = helix_media::MediaBroker::new(exe);
            let res = broker.query_capabilities();
            broker.shutdown();
            return match res {
                Ok(caps) => {
                    println!("sandboxed_probe={}", caps.sandboxed_probe);
                    for c in &caps.codecs {
                        println!(
                            "  {:8} support={:<11} hw={:<5} detail={}",
                            c.name,
                            format!("{:?}", c.support),
                            c.hardware_accelerated,
                            c.detail
                        );
                    }
                    println!(
                        "canPlayType(video/mp4;avc1+mp4a)={:?}",
                        caps.can_play_type("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\"")
                            .as_html_str()
                    );
                    println!(
                        "canPlayType(video/mp4;av01)={:?}",
                        caps.can_play_type("video/mp4; codecs=\"av01.0.04M.08\"")
                            .as_html_str()
                    );
                    println!(
                        "canPlayType(audio/mpeg)={:?}",
                        caps.can_play_type("audio/mpeg").as_html_str()
                    );
                    println!(
                        "canPlayType(audio/wav)={:?}",
                        caps.can_play_type("audio/wav").as_html_str()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("MEDIA PROBE ERROR: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        #[cfg(not(feature = "servo-engine"))]
        {
            eprintln!("helix-servo built without servo-engine feature");
            return ExitCode::FAILURE;
        }
    }

    // Handle Servo multiprocess content-process entry FIRST before any browser UI setup.
    if let Some(pos) = args.iter().position(|a| a == "--content-process") {
        let Some(token) = args.get(pos + 1).cloned() else {
            eprintln!("Missing IPC token for --content-process");
            return ExitCode::from(2);
        };
        #[cfg(feature = "servo-engine")]
        {
            helix_servo_shell::run_content_process_entry(token);
            return ExitCode::SUCCESS;
        }
        #[cfg(not(feature = "servo-engine"))]
        {
            let _ = token;
            eprintln!("helix-servo built without servo-engine feature");
            return ExitCode::FAILURE;
        }
    }

    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "helix-servo 0.1.0 (servo-engine={})\n\
             Usage: helix-servo [url] [--tab <url>]... [--headless] [--multiprocess|-M]\n\
             \x20      [--private] [--no-sandbox-dev-only] [--width W] [--height H]\n\
             \x20      [--auto-close-ms MS] [--timeout-ms MS] [--screenshot <file.png>]\n\
             \x20      [--metrics-json <file.json>] [--allow-file-root <dir>]\n\
             \x20      [--lifecycle-test] [--trace-resources] [--probe-js <expr>]\n\
             \x20      [--probe-media] [--cpu-render]",
            is_servo_engine_compiled()
        );
        return ExitCode::SUCCESS;
    }

    let mut cfg = ServoShellConfig::default();
    let mut tabs: Vec<String> = Vec::new();
    let mut i = 0_usize;
    while i < args.len() {
        match args[i].as_str() {
            "--tab" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("Missing value for --tab");
                    return ExitCode::from(2);
                };
                tabs.push(v.clone());
            }
            "--headless" => {
                cfg.headless = true;
                cfg.rendering_mode = helix_servo_shell::RenderingMode::CpuSoftware;
            }
            "--cpu-render" => {
                cfg.rendering_mode = helix_servo_shell::RenderingMode::CpuSoftware;
            }
            "--private" => cfg.private_browsing = true,
            "--lifecycle-test" => cfg.lifecycle_test = true,
            "--trace-resources" => cfg.trace_resources = true,
            "--probe-js" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("Missing value for --probe-js");
                    return ExitCode::from(2);
                };
                cfg.probe_js = Some(v.clone());
            }
            "--multiprocess" | "-M" => cfg.enable_multiprocess = true,
            "--no-sandbox-dev-only" => {
                eprintln!(
                    "WARNING: --no-sandbox-dev-only disables AppContainer isolation. FOR CONTROLLED BENCHMARKS/DEBUG ONLY."
                );
                cfg.enable_sandbox = false;
                cfg.allow_unsandboxed_dev_only = true;
            }
            "--width" | "-w" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("Missing value for --width");
                    return ExitCode::from(2);
                };
                if let Ok(n) = v.parse::<u32>() {
                    cfg.width = n;
                } else {
                    eprintln!("Invalid --width: {v}");
                    return ExitCode::from(2);
                }
            }
            "--height" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("Missing value for --height");
                    return ExitCode::from(2);
                };
                if let Ok(n) = v.parse::<u32>() {
                    cfg.height = n;
                } else {
                    eprintln!("Invalid --height: {v}");
                    return ExitCode::from(2);
                }
            }
            "--auto-close-ms" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("Missing value for --auto-close-ms");
                    return ExitCode::from(2);
                };
                if let Ok(n) = v.parse::<u64>() {
                    cfg.auto_close_after_ms = Some(n);
                } else {
                    eprintln!("Invalid --auto-close-ms: {v}");
                    return ExitCode::from(2);
                }
            }
            "--timeout-ms" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("Missing value for --timeout-ms");
                    return ExitCode::from(2);
                };
                if let Ok(n) = v.parse::<u64>() {
                    cfg.load_timeout_ms = n;
                } else {
                    eprintln!("Invalid --timeout-ms: {v}");
                    return ExitCode::from(2);
                }
            }
            "--screenshot" | "--output" | "-o" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("Missing value for --screenshot");
                    return ExitCode::from(2);
                };
                cfg.screenshot_path = Some(PathBuf::from(v));
            }
            "--metrics-json" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("Missing value for --metrics-json");
                    return ExitCode::from(2);
                };
                cfg.metrics_json_path = Some(PathBuf::from(v));
            }
            "--allow-file-root" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("Missing value for --allow-file-root");
                    return ExitCode::from(2);
                };
                let mut policy = SchemePolicy::browser_default();
                policy.file_access = FileAccessPolicy::allow_directory(v);
                cfg.security_policy = policy;
            }
            other if !other.starts_with('-') => tabs.push(other.to_owned()),
            other => {
                eprintln!("Unknown argument: {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    cfg.initial_urls = if tabs.is_empty() {
        vec![String::from(NEW_TAB_URL)]
    } else {
        tabs
    };

    let res = if cfg.headless {
        run_servo_headless(cfg)
    } else {
        run_servo_browser_window(cfg)
    };

    match res {
        Ok(rep) => {
            println!(
                "Closed Helix Servo shell: tabs={} webviews={} contexts={} frames={} init_ms={:.2} elapsed_ms={:.2} private_B={} ws_B={}",
                rep.metrics.tab_count,
                rep.metrics.webview_count,
                rep.metrics.rendering_context_count,
                rep.frames_presented,
                rep.init_ms,
                rep.elapsed_ms,
                rep.metrics.private_bytes,
                rep.metrics.working_set_bytes
            );
            for tab in &rep.tabs {
                println!(
                    "  {} status={} url={} title={:?} hist={} back={} fwd={}",
                    tab.id,
                    tab.status,
                    tab.url,
                    tab.title,
                    tab.history_len,
                    tab.can_go_back,
                    tab.can_go_forward
                );
            }
            if let Some(p) = rep.screenshot_saved {
                println!("screenshot={}", p.display());
            }
            if let Some(p) = rep.metrics_json_saved {
                println!("metrics_json={}", p.display());
            }
            for d in rep.denied_navigations {
                println!("denied: {d}");
            }
            for c in rep.console_lines {
                println!("{c}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("SERVO SHELL ERROR: {err}");
            ExitCode::FAILURE
        }
    }
}
