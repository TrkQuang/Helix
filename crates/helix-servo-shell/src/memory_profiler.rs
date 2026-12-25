//! Safe, Windows-native multi-process memory profiler for Helix Browser (`#![forbid(unsafe_code)]`).
//!
//! Uses `helix_sandbox::query_process_memory_detailed` (`PROCESS_MEMORY_COUNTERS_EX2`) to separate
//! unshared memory (`private_bytes`, `working_set_private_bytes`) from shared image/DLL pages
//! (`working_set_shared_bytes`) so multi-process measurements reflect true physical RAM pressure.

use std::fmt::Write as _;
use std::path::Path;

use helix_sandbox::{
    enumerate_child_pids, inspect_process_sandbox, query_process_memory_detailed,
    DetailedProcessMemory,
};

/// Single-process memory & sandbox sample.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessMemoryRow {
    /// Role label (`"browser"` or `"renderer"`).
    pub role: &'static str,
    /// OS process identifier.
    pub pid: u32,
    /// Unshared committed private charge in bytes.
    pub private_bytes: u64,
    /// Total resident working set including shared pages.
    pub working_set_bytes: u64,
    /// Unshared resident working set (`PrivateWorkingSetSize` on Win11 `EX2`).
    pub working_set_private_bytes: u64,
    /// Shared resident working set (`WorkingSetSize - PrivateWorkingSetSize`).
    pub working_set_shared_bytes: u64,
    /// Peak resident working set.
    pub peak_working_set_bytes: u64,
    /// Shared commit usage (`SharedCommitUsage` on Win11 `EX2`).
    pub shared_commit_bytes: u64,
    /// Open kernel handles.
    pub handle_count: u32,
    /// Active OS threads.
    pub thread_count: u32,
    /// Cumulative CPU time (user + kernel) in milliseconds.
    pub cpu_total_ms: u64,
    /// True when `PROCESS_MEMORY_COUNTERS_EX2` populated exact private WS.
    pub exact_private_ws: bool,
    /// True when kernel token confirmed `TokenIsAppContainer == true`.
    pub is_app_container: bool,
}

impl ProcessMemoryRow {
    /// Builds a row from OS-queried metrics and optional sandbox inspection.
    pub fn from_detailed(role: &'static str, m: DetailedProcessMemory, check_ac: bool) -> Self {
        let is_ac = if check_ac {
            inspect_process_sandbox(m.pid).is_ok_and(|i| i.is_app_container)
        } else {
            false
        };
        Self {
            role,
            pid: m.pid,
            private_bytes: m.private_bytes,
            working_set_bytes: m.working_set_bytes,
            working_set_private_bytes: m.working_set_private_bytes,
            working_set_shared_bytes: m.working_set_shared_bytes,
            peak_working_set_bytes: m.peak_working_set_bytes,
            shared_commit_bytes: m.shared_commit_bytes,
            handle_count: m.handle_count,
            thread_count: m.thread_count,
            cpu_total_ms: m.cpu_user_ms.saturating_add(m.cpu_kernel_ms),
            exact_private_ws: m.exact_private_ws,
            is_app_container: is_ac,
        }
    }
}

/// Aggregated memory snapshot across a Browser process and all descendant renderers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrowserMemorySample {
    /// Optional checkpoint label (e.g., `"after_load"`, `"idle_30s"`, `"closed_5"`).
    pub label: String,
    /// Elapsed milliseconds since scenario start.
    pub elapsed_ms: u64,
    /// Browser process row.
    pub browser: Option<ProcessMemoryRow>,
    /// Child renderer rows.
    pub renderers: Vec<ProcessMemoryRow>,
    /// Total live processes (`1 + renderers.len()` when browser is alive).
    pub process_count: usize,
    /// Number of renderers confirmed running inside `AppContainer`.
    pub sandbox_verified_count: usize,
    /// Sum of unshared committed `Private Bytes` across all processes.
    pub total_private_bytes: u64,
    /// Sum of unshared resident `PrivateWorkingSetSize` across all processes.
    pub total_ws_private_bytes: u64,
    /// Naive sum of `WorkingSetSize` (overstates shared DLL/EXE pages — recorded for transparency).
    pub total_ws_sum_bytes: u64,
    /// Largest single-process shared WS (upper-bound proxy for unique shared image/DLL RAM).
    pub max_ws_shared_bytes: u64,
    /// Sum of `PeakWorkingSetSize` across sampled processes (legacy reference only).
    pub sum_peak_ws_bytes: u64,
    /// Total open kernel handles across all processes.
    pub total_handles: u64,
    /// Total OS threads across all processes.
    pub total_threads: u64,
    /// Cumulative CPU time (user + kernel) in milliseconds across all processes.
    pub total_cpu_ms: u64,
}

impl BrowserMemorySample {
    /// Serializes this sample as compact JSON.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"label\":\"{}\",\"elapsed_ms\":{},\"process_count\":{},\"renderer_count\":{},\"sandbox_verified_count\":{},\"total_private_bytes\":{},\"total_ws_private_bytes\":{},\"total_ws_sum_bytes\":{},\"max_ws_shared_bytes\":{},\"total_handles\":{},\"total_threads\":{},\"total_cpu_ms\":{},\"browser_private_bytes\":{},\"browser_ws_private_bytes\":{}}}",
            json_escape(&self.label),
            self.elapsed_ms,
            self.process_count,
            self.renderers.len(),
            self.sandbox_verified_count,
            self.total_private_bytes,
            self.total_ws_private_bytes,
            self.total_ws_sum_bytes,
            self.max_ws_shared_bytes,
            self.total_handles,
            self.total_threads,
            self.total_cpu_ms,
            self.browser.as_ref().map_or(0, |b| b.private_bytes),
            self.browser.as_ref().map_or(0, |b| b.working_set_private_bytes),
        )
    }

    /// CSV header matching [`Self::to_csv_row`].
    pub const fn csv_header() -> &'static str {
        "scenario,label,elapsed_ms,process_count,renderer_count,sandbox_verified_count,total_private_mb,total_ws_private_mb,total_ws_sum_mb,max_ws_shared_mb,total_handles,total_threads,total_cpu_ms"
    }

    /// Formats this sample as a single CSV row.
    pub fn to_csv_row(&self, scenario: &str) -> String {
        let to_mb = |b: u64| b as f64 / (1024.0 * 1024.0);
        format!(
            "{},{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{},{},{}",
            csv_escape(scenario),
            csv_escape(&self.label),
            self.elapsed_ms,
            self.process_count,
            self.renderers.len(),
            self.sandbox_verified_count,
            to_mb(self.total_private_bytes),
            to_mb(self.total_ws_private_bytes),
            to_mb(self.total_ws_sum_bytes),
            to_mb(self.max_ws_shared_bytes),
            self.total_handles,
            self.total_threads,
            self.total_cpu_ms,
        )
    }
}

/// Summary statistics (min, median, p95, max) for a repeated numeric metric.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SeriesSummary {
    /// Minimum observed value.
    pub min: f64,
    /// Median (50th percentile).
    pub median: f64,
    /// 95th percentile (nearest-rank).
    pub p95: f64,
    /// Maximum observed value.
    pub max: f64,
    /// Sample count.
    pub count: usize,
}

impl SeriesSummary {
    /// Computes min / median / p95 / max over `values`.
    pub fn from_slice(values: &[f64]) -> Self {
        if values.is_empty() {
            return Self::default();
        }
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        let n = sorted.len();
        let median = if n % 2 == 1 {
            sorted[n / 2]
        } else {
            f64::midpoint(sorted[n / 2 - 1], sorted[n / 2])
        };
        let p95_idx = ((n as f64 * 0.95).ceil() as usize)
            .saturating_sub(1)
            .min(n - 1);
        Self {
            min: sorted[0],
            median,
            p95: sorted[p95_idx],
            max: sorted[n - 1],
            count: n,
        }
    }
}

/// Stateless multi-process Windows memory sampler.
pub struct MemoryProfiler;

impl MemoryProfiler {
    /// Captures a point-in-time snapshot of `browser_pid` and all descendant child processes.
    pub fn sample_tree(
        browser_pid: u32,
        explicit_children: Option<&[u32]>,
        label: impl Into<String>,
        elapsed_ms: u64,
        verify_sandbox: bool,
    ) -> BrowserMemorySample {
        let mut sample = BrowserMemorySample {
            label: label.into(),
            elapsed_ms,
            ..BrowserMemorySample::default()
        };

        if let Some(bm) = query_process_memory_detailed(browser_pid) {
            let row = ProcessMemoryRow::from_detailed("browser", bm, false);
            sample.total_private_bytes += row.private_bytes;
            sample.total_ws_private_bytes += row.working_set_private_bytes;
            sample.total_ws_sum_bytes += row.working_set_bytes;
            sample.max_ws_shared_bytes =
                sample.max_ws_shared_bytes.max(row.working_set_shared_bytes);
            sample.sum_peak_ws_bytes += row.peak_working_set_bytes;
            sample.total_handles += u64::from(row.handle_count);
            sample.total_threads += u64::from(row.thread_count);
            sample.total_cpu_ms += row.cpu_total_ms;
            sample.process_count += 1;
            sample.browser = Some(row);
        }

        let children: Vec<u32> =
            explicit_children.map_or_else(|| enumerate_child_pids(browser_pid), ToOwned::to_owned);
        for cpid in children {
            if cpid == browser_pid {
                continue;
            }
            if let Some(cm) = query_process_memory_detailed(cpid) {
                let row = ProcessMemoryRow::from_detailed("renderer", cm, verify_sandbox);
                if row.is_app_container {
                    sample.sandbox_verified_count += 1;
                }
                sample.total_private_bytes += row.private_bytes;
                sample.total_ws_private_bytes += row.working_set_private_bytes;
                sample.total_ws_sum_bytes += row.working_set_bytes;
                sample.max_ws_shared_bytes =
                    sample.max_ws_shared_bytes.max(row.working_set_shared_bytes);
                sample.sum_peak_ws_bytes += row.peak_working_set_bytes;
                sample.total_handles += u64::from(row.handle_count);
                sample.total_threads += u64::from(row.thread_count);
                sample.total_cpu_ms += row.cpu_total_ms;
                sample.process_count += 1;
                sample.renderers.push(row);
            }
        }
        sample
    }

    /// Writes a slice of `(scenario, sample)` rows to a CSV file.
    ///
    /// # Errors
    /// Returns an error string on filesystem failure.
    pub fn write_csv(path: &Path, rows: &[(&str, BrowserMemorySample)]) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let mut out = String::with_capacity(rows.len() * 128 + 160);
        out.push_str(BrowserMemorySample::csv_header());
        out.push('\n');
        for (scenario, sample) in rows {
            out.push_str(&sample.to_csv_row(scenario));
            out.push('\n');
        }
        std::fs::write(path, out).map_err(|e| e.to_string())
    }
}

fn json_escape(raw: &str) -> String {
    let mut s = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(s, "\\u{:04x}", c as u32);
            }
            c => s.push(c),
        }
    }
    s
}

fn csv_escape(raw: &str) -> String {
    if raw.contains([',', '"', '\n']) {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_summary_computes_median_and_p95() {
        let s = SeriesSummary::from_slice(&[30.0, 10.0, 20.0, 50.0, 40.0]);
        assert!((s.min - 10.0).abs() < f64::EPSILON);
        assert!((s.median - 30.0).abs() < f64::EPSILON);
        assert!((s.p95 - 50.0).abs() < f64::EPSILON);
        assert!((s.max - 50.0).abs() < f64::EPSILON);
        assert_eq!(s.count, 5);
    }

    #[cfg(windows)]
    #[test]
    fn sample_tree_reads_self_process_without_unsafe() {
        let sample =
            MemoryProfiler::sample_tree(helix_sandbox::current_pid(), Some(&[]), "self", 0, false);
        assert_eq!(sample.process_count, 1);
        assert!(sample.total_private_bytes > 0);
        assert!(sample.total_ws_private_bytes > 0);
        assert!(sample.total_ws_private_bytes <= sample.total_ws_sum_bytes);
        assert!(sample.to_json().contains("\"label\":\"self\""));
    }
}
