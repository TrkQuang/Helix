//! Phase 15 Work Package A tests: multi-process memory attribution, role separation,
//! GPU counter honesty, idle-recovery deltas, JSON/CSV escaping, and bounded-sample formatting.
//!
//! Pure unit/integration tests that do NOT start Servo or spawn external browsers.

#![forbid(unsafe_code)]

use helix_sandbox::DetailedProcessMemory;
use helix_servo_shell::memory_profiler::{
    compute_signed_delta, format_delta_mb, json_escape, truncate_bounded, BoundedSampleLog,
    BrowserMemorySample, GpuMemoryCounters, ProcessMemoryRow, ProcessRole, SeriesSummary,
};

const MIB: u64 = 1024 * 1024;

fn make_detailed(
    pid: u32,
    private_mb: u64,
    ws_private_mb: u64,
    ws_shared_mb: u64,
    handles: u32,
    threads: u32,
    cpu_ms: u64,
) -> DetailedProcessMemory {
    DetailedProcessMemory {
        pid,
        private_bytes: private_mb * MIB,
        working_set_bytes: (ws_private_mb + ws_shared_mb) * MIB,
        working_set_private_bytes: ws_private_mb * MIB,
        working_set_shared_bytes: ws_shared_mb * MIB,
        peak_working_set_bytes: (ws_private_mb + ws_shared_mb + 10) * MIB,
        commit_size_bytes: private_mb * MIB,
        shared_commit_bytes: ws_shared_mb * MIB,
        handle_count: handles,
        thread_count: threads,
        cpu_user_ms: cpu_ms / 2,
        cpu_kernel_ms: cpu_ms - (cpu_ms / 2),
        exact_private_ws: true,
    }
}

#[test]
fn cmdline_role_detection_separates_media_renderer_gpu_and_other() {
    assert_eq!(
        ProcessRole::from_cmdline("helix-servo.exe --media-process \\\\.\\pipe\\helix 00ff"),
        ProcessRole::MediaUtility
    );
    assert_eq!(
        ProcessRole::from_cmdline("helix-servo.exe --content-process ipc-token-123"),
        ProcessRole::Renderer
    );
    assert_eq!(
        ProcessRole::from_cmdline("brave.exe --type=renderer --enable-sandbox"),
        ProcessRole::Renderer
    );
    assert_eq!(
        ProcessRole::from_cmdline("brave.exe --type=gpu-process --gpu-preferences=abc"),
        ProcessRole::Gpu
    );
    assert_eq!(
        ProcessRole::from_cmdline("helix-servo.exe --GPU-PROCESS"),
        ProcessRole::Gpu
    );
    assert_eq!(
        ProcessRole::from_cmdline("brave.exe --type=utility --utility-sub-type=network"),
        ProcessRole::OtherChild
    );
    // Unflagged child (e.g. conhost.exe) MUST NOT be falsely labeled Browser.
    assert_eq!(
        ProcessRole::from_cmdline("conhost.exe 0xffffffff -ForceV1"),
        ProcessRole::OtherChild
    );
    assert_eq!(ProcessRole::from_cmdline(""), ProcessRole::OtherChild);
}

#[test]
fn attribution_math_matches_phase14_3_10_plus_1_shape() {
    let mut sample = BrowserMemorySample {
        label: String::from("10_plus_1_video"),
        elapsed_ms: 7_000,
        ..BrowserMemorySample::default()
    };

    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Browser,
        make_detailed(16760, 261, 129, 25, 900, 60, 1200),
        false,
        GpuMemoryCounters::unqueried(),
    ));
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::OtherChild,
        make_detailed(496, 3, 15, 10, 80, 4, 20),
        false,
        GpuMemoryCounters::unqueried(),
    ));
    for i in 0..11_u32 {
        sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
            ProcessRole::Renderer,
            make_detailed(10_000 + i, 13, 20, 15, 300, 18, 100),
            false,
            GpuMemoryCounters::unqueried(),
        ));
    }
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::MediaUtility,
        make_detailed(5756, 90, 70, 23, 500, 40, 800),
        false,
        GpuMemoryCounters::queried(20 * MIB, 26 * MIB),
    ));

    assert_eq!(sample.process_count, 14);
    assert_eq!(sample.renderers.len(), 11);
    assert_eq!(sample.media_utilities.len(), 1);
    assert_eq!(sample.other_children.len(), 1);
    assert_eq!(sample.attribution.total_processes(), 14);

    let expected_priv = (261 + 3 + 11 * 13 + 90) * MIB;
    assert_eq!(sample.total_private_bytes, expected_priv);
    assert_eq!(sample.attribution.total_private_bytes(), expected_priv);
    assert_eq!(sample.attribution.browser.private_bytes, 261 * MIB);
    assert_eq!(sample.attribution.renderer.private_bytes, 11 * 13 * MIB);
    assert_eq!(sample.attribution.media_utility.private_bytes, 90 * MIB);
    assert_eq!(sample.attribution.other_child.private_bytes, 3 * MIB);

    assert_eq!(sample.max_ws_shared_bytes, 25 * MIB);
    assert!(sample.total_ws_private_bytes < sample.total_ws_sum_bytes);
    assert!(sample.gpu_counters_queried);
    assert_eq!(sample.gpu_dedicated_bytes, 20 * MIB);
    assert_eq!(sample.gpu_shared_bytes, 26 * MIB);
    assert_eq!(sample.total_threads, 60 + 4 + 11 * 18 + 40);
    assert_eq!(sample.total_handles, 900 + 80 + 11 * 300 + 500);

    // recompute_attribution must yield identical totals.
    let before = sample.clone();
    sample.recompute_attribution();
    assert_eq!(sample, before);
}

#[test]
fn unqueried_gpu_counters_report_na_in_markdown_and_false_in_json() {
    let mut sample = BrowserMemorySample {
        label: String::from("idle_no_gpu_query"),
        elapsed_ms: 4_000,
        ..BrowserMemorySample::default()
    };
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Browser,
        make_detailed(100, 223, 114, 20, 700, 45, 300),
        false,
        GpuMemoryCounters::unqueried(),
    ));

    let json = sample.to_json();
    assert!(json.contains("\"gpu_counters_queried\":false"));
    assert!(json.contains("\"after_close_delta_bytes\":null"));
    assert!(json.contains("\"media_process_count\":0"));

    let md = sample.to_markdown_table();
    assert!(md.contains("| N/A | N/A |"));
    assert!(md.contains("Browser Process"));
    assert!(md.contains("Media Utility Process"));
}

#[test]
fn idle_recovery_delta_handles_reclaim_leak_and_extreme_bounds() {
    let mut baseline = BrowserMemorySample {
        label: String::from("open_all"),
        ..BrowserMemorySample::default()
    };
    baseline.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Browser,
        make_detailed(1, 360, 200, 20, 1000, 50, 100),
        false,
        GpuMemoryCounters::unqueried(),
    ));

    let mut after_reclaim = BrowserMemorySample {
        label: String::from("closed_all_15s"),
        ..BrowserMemorySample::default()
    };
    after_reclaim.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Browser,
        make_detailed(1, 240, 130, 20, 600, 30, 120),
        false,
        GpuMemoryCounters::unqueried(),
    ));
    after_reclaim.set_idle_recovery_baseline(baseline.total_private_bytes);

    let reclaimed = BrowserMemorySample::compute_idle_recovery_delta(&baseline, &after_reclaim);
    assert_eq!(reclaimed, -120 * (MIB as i64));
    assert_eq!(after_reclaim.after_close_delta_bytes, Some(reclaimed));
    assert_eq!(
        after_reclaim.attribution.after_close_delta_bytes,
        Some(reclaimed)
    );
    assert_eq!(format_delta_mb(Some(reclaimed)), "-120.00 MB");
    assert_eq!(format_delta_mb(Some(15 * (MIB as i64))), "+15.00 MB");
    assert_eq!(format_delta_mb(None), "N/A");

    // Overflow safety: clamping huge unsigned differences never panics.
    assert_eq!(compute_signed_delta(u64::MAX, 0), i64::MAX);
    assert_eq!(compute_signed_delta(0, u64::MAX), i64::MIN);
    assert_eq!(compute_signed_delta(500, 500), 0);
}

#[test]
fn json_escaping_and_csv_columns_stay_well_formed() {
    let tricky = "tab \"quoted\" \\ path\nline2\r\t\x07 tiếng Việt";
    let escaped = json_escape(tricky);
    assert!(escaped.contains("\\\"quoted\\\""));
    assert!(escaped.contains("\\\\ path"));
    assert!(escaped.contains("\\nline2\\r\\t\\u0007"));
    assert!(escaped.contains("tiếng Việt"));

    let mut sample = BrowserMemorySample {
        label: String::from("a,b\"c"),
        elapsed_ms: 1234,
        ..BrowserMemorySample::default()
    };
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Browser,
        make_detailed(42, 100, 80, 12, 500, 20, 50),
        false,
        GpuMemoryCounters::queried(16 * MIB, 8 * MIB),
    ));
    sample.set_idle_recovery_baseline(120 * MIB);

    let header_cols = BrowserMemorySample::csv_header().split(',').count();
    assert_eq!(header_cols, 23);

    let json = sample.to_json();
    assert!(json.contains("\"label\":\"a,b\\\"c\""));
    assert!(json.contains("\"browser_private_bytes\":104857600"));
    assert!(json.contains("\"after_close_delta_bytes\":-20971520"));
    assert!(json.contains("\"processes\":["));

    let row = sample.to_csv_row("K_close,all");
    assert!(row.starts_with("\"K_close,all\",\"a,b\"\"c\",1234,1,0,0,100.00"));
    assert!(row.ends_with("true,-20.00"));
}

#[test]
fn bounded_sample_log_and_utf8_truncation_never_panic() {
    // Capacity 0 safely clamps to 1.
    let mut zero_log = BoundedSampleLog::new(0);
    assert!(zero_log.is_empty());
    assert!(zero_log
        .to_markdown_summary("Empty")
        .contains("No samples recorded"));

    for i in 0..3_u64 {
        zero_log.push(BrowserMemorySample {
            label: format!("s{i}"),
            elapsed_ms: i * 1000,
            ..BrowserMemorySample::default()
        });
    }
    assert_eq!(zero_log.len(), 1);
    assert_eq!(zero_log.dropped_count(), 2);
    assert_eq!(zero_log.samples()[0].label, "s2");

    // Normal bounded log retains newest 2.
    let mut log = BoundedSampleLog::new(2);
    for i in 0..5_u64 {
        let mut s = BrowserMemorySample {
            label: format!("Tiến trình kiểm tra bộ nhớ số {i} rất dài"),
            elapsed_ms: i * 500,
            ..BrowserMemorySample::default()
        };
        s.apply_row(ProcessMemoryRow::from_detailed_with_role(
            ProcessRole::Browser,
            make_detailed(10, 200 + i, 120, 10, 300, 20, 50),
            false,
            GpuMemoryCounters::unqueried(),
        ));
        log.push(s);
    }
    assert_eq!(log.len(), 2);
    assert_eq!(log.dropped_count(), 3);
    assert_eq!(log.samples()[0].elapsed_ms, 1500);
    assert_eq!(log.samples()[1].elapsed_ms, 2000);
    let md = log.to_markdown_summary("Soak 100 tabs");
    assert!(md.contains("retained=2, dropped=3"));

    // UTF-8 safe truncation on Vietnamese multibyte characters.
    let vn = "Bộ nhớ trình duyệt Helix đang rất ổn định";
    let trunc = truncate_bounded(vn, 12);
    assert_eq!(trunc.chars().count(), 12);
    assert!(trunc.ends_with("..."));
    assert_eq!(truncate_bounded("abc", 0), "");
    assert_eq!(truncate_bounded("abcd", 3), "abc");

    // SeriesSummary handles empty input without panic.
    let empty_stats = SeriesSummary::from_slice(&[]);
    assert_eq!(empty_stats.count, 0);
}
