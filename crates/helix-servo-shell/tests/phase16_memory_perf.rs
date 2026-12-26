//! Phase 16 Work Package D/E tests: full 5-role memory attribution sums, separate Private vs
//! Working Set reporting, bounded sample log eviction, peak/growth-slope math, honest GPU `N/A`,
//! and accurate tab-churn scenario naming.
//!
//! Pure unit/integration tests that do NOT start Servo or spawn external browsers.

#![forbid(unsafe_code)]

use helix_sandbox::DetailedProcessMemory;
use helix_servo_shell::memory_profiler::{
    compute_signed_delta, format_churn_scenario_name, format_gpu_mb_or_na, BoundedSampleLog,
    BrowserMemorySample, GpuMemoryCounters, ProcessMemoryRow, ProcessRole, SeriesSummary,
    SoakSeriesStats,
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
        peak_working_set_bytes: (ws_private_mb + ws_shared_mb + 12) * MIB,
        commit_size_bytes: private_mb * MIB,
        shared_commit_bytes: ws_shared_mb * MIB,
        handle_count: handles,
        thread_count: threads,
        cpu_user_ms: cpu_ms / 2,
        cpu_kernel_ms: cpu_ms - (cpu_ms / 2),
        exact_private_ws: true,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_timed_sample(
    label: &str,
    elapsed_ms: u64,
    browser_priv_mb: u64,
    renderer_priv_mb: u64,
    ws_priv_mb: u64,
    ws_shared_mb: u64,
    threads: u32,
    handles: u32,
    cpu_ms: u64,
    gpu: GpuMemoryCounters,
) -> BrowserMemorySample {
    let mut sample = BrowserMemorySample {
        label: String::from(label),
        elapsed_ms,
        ..BrowserMemorySample::default()
    };
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Browser,
        make_detailed(
            100,
            browser_priv_mb,
            ws_priv_mb,
            ws_shared_mb,
            handles,
            threads,
            cpu_ms,
        ),
        false,
        gpu,
    ));
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Renderer,
        make_detailed(200, renderer_priv_mb, 20, 10, 200, 12, 10),
        false,
        GpuMemoryCounters::unqueried(),
    ));
    sample
}

#[test]
fn memory_attribution_sums_across_all_five_roles_and_recompute_matches() {
    let mut sample = BrowserMemorySample {
        label: String::from("five_roles"),
        elapsed_ms: 60_000,
        ..BrowserMemorySample::default()
    };
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Browser,
        make_detailed(1, 210, 110, 24, 800, 48, 900),
        false,
        GpuMemoryCounters::unqueried(),
    ));
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Renderer,
        make_detailed(2, 18, 22, 16, 260, 16, 120),
        false,
        GpuMemoryCounters::unqueried(),
    ));
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::MediaUtility,
        make_detailed(3, 95, 72, 20, 450, 34, 650),
        false,
        GpuMemoryCounters::queried(32 * MIB, 14 * MIB),
    ));
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Gpu,
        make_detailed(4, 120, 80, 18, 390, 28, 310),
        false,
        GpuMemoryCounters::queried(48 * MIB, 10 * MIB),
    ));
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::OtherChild,
        make_detailed(5, 3, 12, 8, 70, 4, 20),
        false,
        GpuMemoryCounters::unqueried(),
    ));

    let expected_priv = (210 + 18 + 95 + 120 + 3) * MIB;
    let expected_ws_priv = (110 + 22 + 72 + 80 + 12) * MIB;
    let expected_ws_sum = ((110 + 24) + (22 + 16) + (72 + 20) + (80 + 18) + (12 + 8)) * MIB;

    assert_eq!(sample.process_count, 5);
    assert_eq!(sample.attribution.total_processes(), 5);
    assert_eq!(sample.total_private_bytes, expected_priv);
    assert_eq!(sample.attribution.total_private_bytes(), expected_priv);
    assert_eq!(sample.total_ws_private_bytes, expected_ws_priv);
    assert_eq!(
        sample.attribution.total_ws_private_bytes(),
        expected_ws_priv
    );
    assert_eq!(sample.total_ws_sum_bytes, expected_ws_sum);
    assert_eq!(sample.attribution.total_ws_sum_bytes(), expected_ws_sum);
    assert_eq!(sample.max_ws_shared_bytes, 24 * MIB);
    assert!(sample.gpu_counters_queried);
    assert_eq!(sample.gpu_dedicated_bytes, 80 * MIB);
    assert_eq!(sample.gpu_shared_bytes, 24 * MIB);
    assert_eq!(sample.total_threads, 48 + 16 + 34 + 28 + 4);
    assert_eq!(sample.total_handles, 800 + 260 + 450 + 390 + 70);
    assert_eq!(sample.total_cpu_ms, 900 + 120 + 650 + 310 + 20);

    let snapshot = sample.clone();
    sample.recompute_attribution();
    assert_eq!(sample, snapshot);
}

#[test]
fn private_bytes_and_working_set_reported_separately_in_markdown_json_csv() {
    let mut sample = BrowserMemorySample {
        label: String::from("separate_metrics"),
        elapsed_ms: 120_000,
        ..BrowserMemorySample::default()
    };
    sample.apply_row(ProcessMemoryRow::from_detailed_with_role(
        ProcessRole::Browser,
        make_detailed(10, 250, 140, 35, 900, 50, 1000),
        false,
        GpuMemoryCounters::unqueried(),
    ));

    let md = sample.to_markdown_table();
    assert!(md.contains("Private Bytes (MB)"));
    assert!(md.contains("WS Total (MB)"));
    assert!(md.contains("WS Private (MB)"));
    assert!(md.contains("WS Shared (MB)"));
    assert!(md.contains("250.00"));
    assert!(md.contains("175.00"));
    assert!(md.contains("140.00"));
    assert!(md.contains("35.00"));
    assert!(md.contains("| N/A | N/A |"));

    let json = sample.to_json();
    assert!(json.contains("\"total_private_bytes\":262144000"));
    assert!(json.contains("\"total_ws_private_bytes\":146800640"));
    assert!(json.contains("\"total_ws_sum_bytes\":183500800"));
    assert!(json.contains("\"gpu_counters_queried\":false"));

    // Preserve exact 23-column CSV schema compatibility.
    assert_eq!(BrowserMemorySample::csv_header().split(',').count(), 23);
    let csv = sample.to_csv_row("D_5_local_sites");
    assert!(csv.contains(",250.00,140.00,175.00,35.00,"));
}

#[test]
fn bounded_sample_log_evicts_oldest_and_computes_peak_and_growth_slope() {
    let mut log = BoundedSampleLog::new(4);
    // Push 5 samples spaced by 60s; sample 0 (t=0s) gets evicted, retaining t=60..240s.
    // Linear growth on retained samples: total Private increases +2 MiB/min.
    let points = [
        ("t_0s", 0_u64, 200_u64, 100_u64, 1000_u64),
        ("t_60s", 60_000, 202, 104, 7_000),
        ("t_120s", 120_000, 204, 108, 13_000),
        ("t_180s", 180_000, 206, 112, 19_000),
        ("t_240s", 240_000, 208, 110, 25_000),
    ];
    for (lbl, t_ms, b_priv, ws_priv, cpu_ms) in points {
        log.push(make_timed_sample(
            lbl,
            t_ms,
            b_priv,
            20,
            ws_priv,
            15,
            40,
            700,
            cpu_ms,
            GpuMemoryCounters::queried(24 * MIB, 12 * MIB),
        ));
    }

    assert_eq!(log.len(), 4);
    assert_eq!(log.dropped_count(), 1);
    assert_eq!(log.samples()[0].label, "t_60s");
    assert_eq!(log.samples()[3].label, "t_240s");

    let stats = log.compute_stats().expect("non-empty stats");
    assert_eq!(stats.sample_count, 4);
    assert_eq!(stats.elapsed_start_ms, 60_000);
    assert_eq!(stats.elapsed_end_ms, 240_000);
    assert_eq!(stats.start_private_bytes, 222 * MIB);
    assert_eq!(stats.end_private_bytes, 228 * MIB);
    assert_eq!(stats.peak_private_bytes, 228 * MIB);
    assert_eq!(stats.private_growth_delta_bytes, 6 * (MIB as i64));
    assert!((stats.private_growth_rate_mb_per_min - 2.0).abs() < 1e-6);

    // Peak Private WS occurs at t=180s (112 + 20 = 132 MiB), not at t=240s (110 + 20 = 130 MiB).
    assert_eq!(stats.peak_ws_private_bytes, 132 * MIB);
    assert_eq!(stats.peak_ws_sum_bytes, (112 + 15 + 20 + 10) * MIB);
    assert_eq!(stats.cpu_delta_ms, 18_000);
    assert!((stats.avg_cpu_pct - 10.0).abs() < 1e-6);
    assert!(stats.gpu_counters_queried);
    assert_eq!(stats.peak_gpu_dedicated_bytes, 24 * MIB);

    let md = log.to_markdown_summary("Soak 180s");
    assert!(md.contains("WS Total MB"));
    assert!(md.contains("WS Priv MB"));
    assert!(md.contains("slope +2.00 MB/min"));
    assert!(md.contains("peak 228.00 MB"));

    let json = stats.to_json();
    assert!(json.contains("\"private_growth_rate_mb_per_min\":2.0000"));
    assert!(json.contains("\"gpu_counters_queried\":true"));
}

#[test]
fn soak_series_stats_handles_empty_single_flat_reclaim_and_unqueried_gpu() {
    assert_eq!(SoakSeriesStats::from_samples(&[]).sample_count, 0);

    let single = vec![make_timed_sample(
        "t_0s",
        0,
        150,
        20,
        90,
        10,
        30,
        500,
        100,
        GpuMemoryCounters::unqueried(),
    )];
    let s1 = SoakSeriesStats::from_samples(&single);
    assert_eq!(s1.sample_count, 1);
    assert_eq!(s1.private_growth_delta_bytes, 0);
    assert!((s1.private_growth_rate_mb_per_min - 0.0).abs() < f64::EPSILON);
    assert!(!s1.gpu_counters_queried);
    assert!(s1.to_markdown_line().contains("ded=N/A/shr=N/A"));

    // Memory reclaim yields negative delta and negative slope.
    let reclaim = vec![
        make_timed_sample(
            "t_0s",
            0,
            300,
            20,
            150,
            15,
            50,
            900,
            100,
            GpuMemoryCounters::unqueried(),
        ),
        make_timed_sample(
            "t_60s",
            60_000,
            290,
            20,
            140,
            15,
            48,
            850,
            400,
            GpuMemoryCounters::unqueried(),
        ),
    ];
    let sr = SoakSeriesStats::from_samples(&reclaim);
    assert_eq!(sr.private_growth_delta_bytes, -10 * (MIB as i64));
    assert!((sr.private_growth_rate_mb_per_min - (-10.0)).abs() < 1e-6);
    assert_eq!(compute_signed_delta(u64::MAX, 0), i64::MAX);
    assert_eq!(compute_signed_delta(0, u64::MAX), i64::MIN);
}

#[test]
fn churn_scenario_label_and_gpu_formatter_are_accurate() {
    assert_eq!(format_churn_scenario_name(10), "L_open_close_10_tabs");
    assert_eq!(format_churn_scenario_name(50), "L_open_close_50_tabs");
    assert_eq!(format_churn_scenario_name(100), "L_open_close_100_tabs");

    assert_eq!(format_gpu_mb_or_na(0, false), "N/A");
    assert_eq!(format_gpu_mb_or_na(64 * MIB, false), "N/A");
    assert_eq!(format_gpu_mb_or_na(0, true), "0.00");
    assert_eq!(format_gpu_mb_or_na(64 * MIB, true), "64.00");

    let summary = SeriesSummary::from_slice(&[10.0, 20.0, 30.0, 40.0]);
    assert!((summary.median - 25.0).abs() < f64::EPSILON);
    assert!((summary.p95 - 40.0).abs() < f64::EPSILON);
}
