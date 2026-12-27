//! Helix Servo Shell standalone browser executable (`helix-servo`).

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::process::ExitCode;

#[cfg(feature = "servo-engine")]
use helix_servo_shell::run_content_process_entry;
use helix_servo_shell::{
    format_help_text, format_version_text, parse_cli_args, run_servo_browser_window,
    run_servo_headless, CliAction,
};

fn handle_probe_media() -> ExitCode {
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
        match res {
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
        }
    }
    #[cfg(not(feature = "servo-engine"))]
    {
        eprintln!("helix-servo built without servo-engine feature");
        ExitCode::FAILURE
    }
}

fn needs_console_output(action: &CliAction, env_log: bool) -> bool {
    match action {
        CliAction::Help | CliAction::Version | CliAction::ProbeMedia => true,
        CliAction::MediaProcess { .. } | CliAction::ContentProcess { .. } => false,
        CliAction::Run(cfg) => {
            env_log
                || cfg.verbose
                || cfg.headless
                || cfg.screenshot_path.is_some()
                || cfg.probe_js.is_some()
                || cfg.lifecycle_test
                || cfg.trace_resources
                || cfg.auto_close_after_ms.is_some()
                || cfg.metrics_json_path.is_some()
                || cfg.allow_unsandboxed_dev_only
        }
    }
}

#[allow(clippy::too_many_lines)]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env_log = std::env::var_os("HELIX_LOG").is_some_and(|v| !v.is_empty());
    let action = match parse_cli_args(&args) {
        Ok(a) => a,
        Err(err) => {
            let _ = helix_sandbox::attach_parent_console_if_needed();
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };

    let emit_console = needs_console_output(&action, env_log);
    if emit_console {
        let _ = helix_sandbox::attach_parent_console_if_needed();
    }

    let cfg = match action {
        CliAction::Help => {
            println!("{}", format_help_text());
            return ExitCode::SUCCESS;
        }
        CliAction::Version => {
            println!("{}", format_version_text());
            return ExitCode::SUCCESS;
        }
        CliAction::MediaProcess {
            pipe_name,
            token_hex,
        } => {
            #[cfg(feature = "servo-engine")]
            {
                return match helix_media::run_media_utility_process(&pipe_name, &token_hex) {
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
        CliAction::ProbeMedia => return handle_probe_media(),
        CliAction::ContentProcess { token } => {
            #[cfg(feature = "servo-engine")]
            {
                run_content_process_entry(token);
                return ExitCode::SUCCESS;
            }
            #[cfg(not(feature = "servo-engine"))]
            {
                let _ = token;
                eprintln!("helix-servo built without servo-engine feature");
                return ExitCode::FAILURE;
            }
        }
        CliAction::Run(cfg) => *cfg,
    };

    if cfg.allow_unsandboxed_dev_only {
        eprintln!(
            "WARNING: --no-sandbox-dev-only disables AppContainer isolation. FOR CONTROLLED BENCHMARKS/DEBUG ONLY."
        );
    }

    let res = if cfg.headless {
        run_servo_headless(cfg)
    } else {
        run_servo_browser_window(cfg)
    };

    match res {
        Ok(rep) => {
            if emit_console {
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
                #[cfg(feature = "servo-engine")]
                if let Some(stats_json) = rep.shields_stats_json {
                    println!("SHIELDS_STATS={stats_json}");
                }
                for d in rep.denied_navigations {
                    println!("denied: {d}");
                }
                for c in rep.console_lines {
                    println!("{c}");
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            if emit_console {
                eprintln!("SERVO SHELL ERROR: {err}");
            }
            ExitCode::FAILURE
        }
    }
}
