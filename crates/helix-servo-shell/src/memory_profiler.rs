//! Safe, Windows-native multi-process memory profiler for Helix Browser (`#![forbid(unsafe_code)]`).
//!
//! Uses `helix_sandbox::query_process_memory_detailed` (`PROCESS_MEMORY_COUNTERS_EX2`) to separate
//! unshared memory (`private_bytes`, `working_set_private_bytes`) from shared image/DLL pages
//! (`working_set_shared_bytes`) and attributes usage across process roles:
//! - Browser Process (`browser`)
//! - Renderer / Content Processes (`renderer`)
//! - Media Utility Process (`media`, detected via `--media-process` or explicit role hint)
//! - GPU Process (`gpu`, detected via `--type=gpu` or explicit role hint)
//! - Other Child Helper Processes (`other`)
//!
//! Also tracks optional GPU memory counters (`gpu_dedicated_bytes`, `gpu_shared_bytes`, gated by
//! `gpu_counters_queried` so unqueried values are never misrepresented as zero VRAM) and
//! idle-recovery deltas (`after_close_delta_bytes`).

use std::fmt::Write as _;
use std::path::Path;

use helix_sandbox::{
    enumerate_child_pids, inspect_process_sandbox, query_process_memory_detailed,
    DetailedProcessMemory,
};

/// Maximum characters preserved for sample labels in formatted JSON/Markdown outputs.
pub const MAX_LABEL_CHARS: usize = 96;

/// Process role classification for memory attribution.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProcessRole {
    /// Main browser/UI/broker process.
    Browser,
    /// Sandboxed Servo content/renderer process (`--content-process` / `--type=renderer`).
    #[default]
    Renderer,
    /// Isolated media decode/audio utility process (`--media-process`).
    MediaUtility,
    /// Dedicated GPU process (`--type=gpu` / `--gpu-process`).
    Gpu,
    /// Auxiliary helper process (e.g., `conhost.exe`, network/utility helper, unflagged child).
    OtherChild,
}

impl ProcessRole {
    /// Canonical lowercase role label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Browser => "browser",
            Self::Renderer => "renderer",
            Self::MediaUtility => "media",
            Self::Gpu => "gpu",
            Self::OtherChild => "other",
        }
    }

    /// Bilingual human-readable display label for attribution tables.
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Browser => "Browser Process (Tiến trình chính)",
            Self::Renderer => "Renderer Processes (Nội dung / Tab)",
            Self::MediaUtility => "Media Utility Process (`--media-process`)",
            Self::Gpu => "GPU Process (Đồ họa tách riêng)",
            Self::OtherChild => "Other Child (Tiến trình phụ)",
        }
    }

    /// Parses a canonical role string into [`ProcessRole`].
    pub fn from_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "browser" => Self::Browser,
            "renderer" | "content" => Self::Renderer,
            "media" | "media_utility" | "media-utility" => Self::MediaUtility,
            "gpu" => Self::Gpu,
            _ => Self::OtherChild,
        }
    }

    /// Detects a child process role from its OS command line.
    ///
    /// Never classifies an unflagged child process as [`Self::Browser`]; callers explicitly
    /// assign [`Self::Browser`] to the root browser PID.
    pub fn from_cmdline(cmdline: &str) -> Self {
        let lower = cmdline.to_ascii_lowercase();
        if lower.contains("--media-process") {
            Self::MediaUtility
        } else if lower.contains("--content-process") || lower.contains("--type=renderer") {
            Self::Renderer
        } else if lower.contains("--type=gpu") || lower.contains("--gpu-process") {
            Self::Gpu
        } else {
            Self::OtherChild
        }
    }
}

/// Optional GPU memory counters attached to a process or sample.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuMemoryCounters {
    /// Dedicated VRAM bytes attributed to this process (0 when unqueried or software render).
    pub gpu_dedicated_bytes: u64,
    /// Shared system-memory GPU bytes attributed to this process.
    pub gpu_shared_bytes: u64,
    /// True only when an OS GPU counter backend (e.g., PDH/DXGI/WDDM) actually populated values.
    pub queried: bool,
}

impl GpuMemoryCounters {
    /// Represents GPU memory that has not been queried in this sample.
    pub const fn unqueried() -> Self {
        Self {
            gpu_dedicated_bytes: 0,
            gpu_shared_bytes: 0,
            queried: false,
        }
    }

    /// Constructs a queried GPU memory reading.
    pub const fn queried(gpu_dedicated_bytes: u64, gpu_shared_bytes: u64) -> Self {
        Self {
            gpu_dedicated_bytes,
            gpu_shared_bytes,
            queried: true,
        }
    }
}

/// Hint providing explicit role and optional GPU counters for a child PID.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ChildProcessHint {
    /// OS process identifier of the child process.
    pub pid: u32,
    /// Known or command-line-detected process role.
    pub role: ProcessRole,
    /// Optional GPU memory counters for this child process.
    pub gpu: GpuMemoryCounters,
}

impl ChildProcessHint {
    /// Creates a child hint with unqueried GPU counters.
    pub const fn new(pid: u32, role: ProcessRole) -> Self {
        Self {
            pid,
            role,
            gpu: GpuMemoryCounters::unqueried(),
        }
    }

    /// Creates a child hint with explicit GPU counters.
    pub const fn with_gpu(pid: u32, role: ProcessRole, gpu: GpuMemoryCounters) -> Self {
        Self { pid, role, gpu }
    }
}

/// Single-process memory, GPU, and sandbox sample.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessMemoryRow {
    /// Canonical role label (`"browser"`, `"renderer"`, `"media"`, `"gpu"`, `"other"`).
    pub role: &'static str,
    /// Strongly typed role enum matching [`Self::role`].
    pub role_kind: ProcessRole,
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
    /// Dedicated GPU VRAM attributed to this process (valid only when `gpu_counters_queried`).
    pub gpu_dedicated_bytes: u64,
    /// Shared GPU system memory attributed to this process (valid only when `gpu_counters_queried`).
    pub gpu_shared_bytes: u64,
    /// True when GPU counters were actually queried for this process.
    pub gpu_counters_queried: bool,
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
        let role_kind = ProcessRole::from_label(role);
        Self::from_detailed_with_role(role_kind, m, check_ac, GpuMemoryCounters::unqueried())
    }

    /// Builds a row with an explicit [`ProcessRole`] and optional [`GpuMemoryCounters`].
    pub fn from_detailed_with_role(
        role_kind: ProcessRole,
        m: DetailedProcessMemory,
        check_ac: bool,
        gpu: GpuMemoryCounters,
    ) -> Self {
        let is_ac = if check_ac {
            inspect_process_sandbox(m.pid).is_ok_and(|i| i.is_app_container)
        } else {
            false
        };
        Self {
            role: role_kind.as_str(),
            role_kind,
            pid: m.pid,
            private_bytes: m.private_bytes,
            working_set_bytes: m.working_set_bytes,
            working_set_private_bytes: m.working_set_private_bytes,
            working_set_shared_bytes: m.working_set_shared_bytes,
            peak_working_set_bytes: m.peak_working_set_bytes,
            shared_commit_bytes: m.shared_commit_bytes,
            gpu_dedicated_bytes: gpu.gpu_dedicated_bytes,
            gpu_shared_bytes: gpu.gpu_shared_bytes,
            gpu_counters_queried: gpu.queried,
            handle_count: m.handle_count,
            thread_count: m.thread_count,
            cpu_total_ms: m.cpu_user_ms.saturating_add(m.cpu_kernel_ms),
            exact_private_ws: m.exact_private_ws,
            is_app_container: is_ac,
        }
    }

    /// Formats this row as compact JSON.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"role\":\"{}\",\"pid\":{},\"private_bytes\":{},\"working_set_bytes\":{},\"ws_private_bytes\":{},\"ws_shared_bytes\":{},\"peak_ws_bytes\":{},\"gpu_dedicated_bytes\":{},\"gpu_shared_bytes\":{},\"gpu_counters_queried\":{},\"handles\":{},\"threads\":{},\"cpu_ms\":{},\"exact_private_ws\":{},\"is_app_container\":{}}}",
            json_escape(self.role),
            self.pid,
            self.private_bytes,
            self.working_set_bytes,
            self.working_set_private_bytes,
            self.working_set_shared_bytes,
            self.peak_working_set_bytes,
            self.gpu_dedicated_bytes,
            self.gpu_shared_bytes,
            self.gpu_counters_queried,
            self.handle_count,
            self.thread_count,
            self.cpu_total_ms,
            self.exact_private_ws,
            self.is_app_container,
        )
    }
}

/// Aggregated memory totals for a single [`ProcessRole`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct RoleMemoryTotals {
    /// Number of processes in this role.
    pub process_count: usize,
    /// Sum of unshared committed `Private Bytes`.
    pub private_bytes: u64,
    /// Naive sum of `WorkingSetSize` (includes shared DLL/EXE pages).
    pub working_set_bytes: u64,
    /// Sum of unshared resident `PrivateWorkingSetSize`.
    pub working_set_private_bytes: u64,
    /// Sum of shared resident working set (`WorkingSetSize - PrivateWorkingSetSize`).
    pub working_set_shared_bytes: u64,
    /// Dedicated GPU memory bytes attributed to this role.
    pub gpu_dedicated_bytes: u64,
    /// Shared GPU memory bytes attributed to this role.
    pub gpu_shared_bytes: u64,
    /// True if at least one process in this role reported queried GPU counters.
    pub gpu_counters_queried: bool,
    /// Total open kernel handles across this role.
    pub handle_count: u64,
    /// Total active OS threads across this role.
    pub thread_count: u64,
    /// Cumulative CPU time (user + kernel) in milliseconds.
    pub cpu_total_ms: u64,
}

impl RoleMemoryTotals {
    /// Accumulates a single [`ProcessMemoryRow`] into this role bucket using saturating arithmetic.
    pub fn add_row(&mut self, row: &ProcessMemoryRow) {
        self.process_count = self.process_count.saturating_add(1);
        self.private_bytes = self.private_bytes.saturating_add(row.private_bytes);
        self.working_set_bytes = self.working_set_bytes.saturating_add(row.working_set_bytes);
        self.working_set_private_bytes = self
            .working_set_private_bytes
            .saturating_add(row.working_set_private_bytes);
        self.working_set_shared_bytes = self
            .working_set_shared_bytes
            .saturating_add(row.working_set_shared_bytes);
        if row.gpu_counters_queried {
            self.gpu_counters_queried = true;
            self.gpu_dedicated_bytes = self
                .gpu_dedicated_bytes
                .saturating_add(row.gpu_dedicated_bytes);
            self.gpu_shared_bytes = self.gpu_shared_bytes.saturating_add(row.gpu_shared_bytes);
        }
        self.handle_count = self
            .handle_count
            .saturating_add(u64::from(row.handle_count));
        self.thread_count = self
            .thread_count
            .saturating_add(u64::from(row.thread_count));
        self.cpu_total_ms = self.cpu_total_ms.saturating_add(row.cpu_total_ms);
    }

    /// Formats this role summary as compact JSON.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"process_count\":{},\"private_bytes\":{},\"working_set_bytes\":{},\"ws_private_bytes\":{},\"ws_shared_bytes\":{},\"gpu_dedicated_bytes\":{},\"gpu_shared_bytes\":{},\"gpu_counters_queried\":{},\"handles\":{},\"threads\":{},\"cpu_ms\":{}}}",
            self.process_count,
            self.private_bytes,
            self.working_set_bytes,
            self.working_set_private_bytes,
            self.working_set_shared_bytes,
            self.gpu_dedicated_bytes,
            self.gpu_shared_bytes,
            self.gpu_counters_queried,
            self.handle_count,
            self.thread_count,
            self.cpu_total_ms,
        )
    }
}

/// Complete role-attributed memory breakdown for a browser sample.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryAttributionBreakdown {
    /// Browser main process totals.
    pub browser: RoleMemoryTotals,
    /// Renderer / content processes totals.
    pub renderer: RoleMemoryTotals,
    /// Isolated media utility process totals.
    pub media_utility: RoleMemoryTotals,
    /// Dedicated GPU process totals.
    pub gpu: RoleMemoryTotals,
    /// Auxiliary helper / unflagged child totals.
    pub other_child: RoleMemoryTotals,
    /// Aggregate dedicated GPU bytes across all queried processes.
    pub gpu_dedicated_bytes: u64,
    /// Aggregate shared GPU bytes across all queried processes.
    pub gpu_shared_bytes: u64,
    /// True if GPU counters were queried for at least one process.
    pub gpu_counters_queried: bool,
    /// Signed private-bytes delta relative to a pre-close / idle baseline (`after - before`).
    /// Negative values indicate memory successfully reclaimed.
    pub after_close_delta_bytes: Option<i64>,
}

impl MemoryAttributionBreakdown {
    /// Accumulates a row into the matching role bucket.
    pub fn add_row(&mut self, row: &ProcessMemoryRow) {
        match row.role_kind {
            ProcessRole::Browser => self.browser.add_row(row),
            ProcessRole::Renderer => self.renderer.add_row(row),
            ProcessRole::MediaUtility => self.media_utility.add_row(row),
            ProcessRole::Gpu => self.gpu.add_row(row),
            ProcessRole::OtherChild => self.other_child.add_row(row),
        }
        if row.gpu_counters_queried {
            self.gpu_counters_queried = true;
            self.gpu_dedicated_bytes = self
                .gpu_dedicated_bytes
                .saturating_add(row.gpu_dedicated_bytes);
            self.gpu_shared_bytes = self.gpu_shared_bytes.saturating_add(row.gpu_shared_bytes);
        }
    }

    /// Total number of processes across all roles.
    pub fn total_processes(&self) -> usize {
        self.browser
            .process_count
            .saturating_add(self.renderer.process_count)
            .saturating_add(self.media_utility.process_count)
            .saturating_add(self.gpu.process_count)
            .saturating_add(self.other_child.process_count)
    }

    /// Total unshared committed `Private Bytes` across all roles.
    pub fn total_private_bytes(&self) -> u64 {
        self.browser
            .private_bytes
            .saturating_add(self.renderer.private_bytes)
            .saturating_add(self.media_utility.private_bytes)
            .saturating_add(self.gpu.private_bytes)
            .saturating_add(self.other_child.private_bytes)
    }

    /// Total unshared resident `PrivateWorkingSetSize` across all roles.
    pub fn total_ws_private_bytes(&self) -> u64 {
        self.browser
            .working_set_private_bytes
            .saturating_add(self.renderer.working_set_private_bytes)
            .saturating_add(self.media_utility.working_set_private_bytes)
            .saturating_add(self.gpu.working_set_private_bytes)
            .saturating_add(self.other_child.working_set_private_bytes)
    }

    /// Naive sum of `WorkingSetSize` across all roles.
    pub fn total_ws_sum_bytes(&self) -> u64 {
        self.browser
            .working_set_bytes
            .saturating_add(self.renderer.working_set_bytes)
            .saturating_add(self.media_utility.working_set_bytes)
            .saturating_add(self.gpu.working_set_bytes)
            .saturating_add(self.other_child.working_set_bytes)
    }

    /// Formats the attribution breakdown as compact JSON.
    pub fn to_json(&self) -> String {
        let delta_json = self
            .after_close_delta_bytes
            .map_or_else(|| String::from("null"), |d| d.to_string());
        format!(
            "{{\"browser\":{},\"renderer\":{},\"media_utility\":{},\"gpu\":{},\"other_child\":{},\"gpu_dedicated_bytes\":{},\"gpu_shared_bytes\":{},\"gpu_counters_queried\":{},\"after_close_delta_bytes\":{}}}",
            self.browser.to_json(),
            self.renderer.to_json(),
            self.media_utility.to_json(),
            self.gpu.to_json(),
            self.other_child.to_json(),
            self.gpu_dedicated_bytes,
            self.gpu_shared_bytes,
            self.gpu_counters_queried,
            delta_json,
        )
    }
}

/// Aggregated memory snapshot across a Browser process and all descendant child processes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrowserMemorySample {
    /// Optional checkpoint label (e.g., `"after_load"`, `"idle_30s"`, `"closed_all"`).
    pub label: String,
    /// Elapsed milliseconds since scenario start.
    pub elapsed_ms: u64,
    /// Browser main process row.
    pub browser: Option<ProcessMemoryRow>,
    /// Child renderer / content process rows.
    pub renderers: Vec<ProcessMemoryRow>,
    /// Isolated media utility process rows (`--media-process`).
    pub media_utilities: Vec<ProcessMemoryRow>,
    /// Dedicated GPU process rows (`--type=gpu`).
    pub gpu_processes: Vec<ProcessMemoryRow>,
    /// Auxiliary child process rows (e.g., unflagged helpers or `conhost.exe`).
    pub other_children: Vec<ProcessMemoryRow>,
    /// Total live processes across all roles.
    pub process_count: usize,
    /// Number of child processes confirmed running inside `AppContainer`.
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
    /// Aggregate dedicated GPU VRAM bytes (valid only when `gpu_counters_queried` is true).
    pub gpu_dedicated_bytes: u64,
    /// Aggregate shared GPU system memory bytes (valid only when `gpu_counters_queried` is true).
    pub gpu_shared_bytes: u64,
    /// True when at least one process in this sample reported queried GPU counters.
    pub gpu_counters_queried: bool,
    /// Idle-recovery delta (`current_private_bytes - baseline_private_bytes`).
    /// Negative values indicate reclaimed private memory after closing tabs/video.
    pub after_close_delta_bytes: Option<i64>,
    /// Total open kernel handles across all processes.
    pub total_handles: u64,
    /// Total OS threads across all processes.
    pub total_threads: u64,
    /// Cumulative CPU time (user + kernel) in milliseconds across all processes.
    pub total_cpu_ms: u64,
    /// Precomputed role-by-role attribution breakdown.
    pub attribution: MemoryAttributionBreakdown,
}

impl BrowserMemorySample {
    /// Applies a sampled [`ProcessMemoryRow`] into the appropriate role collection and totals.
    pub fn apply_row(&mut self, row: ProcessMemoryRow) {
        if row.is_app_container {
            self.sandbox_verified_count = self.sandbox_verified_count.saturating_add(1);
        }
        self.total_private_bytes = self.total_private_bytes.saturating_add(row.private_bytes);
        self.total_ws_private_bytes = self
            .total_ws_private_bytes
            .saturating_add(row.working_set_private_bytes);
        self.total_ws_sum_bytes = self
            .total_ws_sum_bytes
            .saturating_add(row.working_set_bytes);
        self.max_ws_shared_bytes = self.max_ws_shared_bytes.max(row.working_set_shared_bytes);
        self.sum_peak_ws_bytes = self
            .sum_peak_ws_bytes
            .saturating_add(row.peak_working_set_bytes);
        if row.gpu_counters_queried {
            self.gpu_counters_queried = true;
            self.gpu_dedicated_bytes = self
                .gpu_dedicated_bytes
                .saturating_add(row.gpu_dedicated_bytes);
            self.gpu_shared_bytes = self.gpu_shared_bytes.saturating_add(row.gpu_shared_bytes);
        }
        self.total_handles = self
            .total_handles
            .saturating_add(u64::from(row.handle_count));
        self.total_threads = self
            .total_threads
            .saturating_add(u64::from(row.thread_count));
        self.total_cpu_ms = self.total_cpu_ms.saturating_add(row.cpu_total_ms);
        self.process_count = self.process_count.saturating_add(1);
        self.attribution.add_row(&row);

        match row.role_kind {
            ProcessRole::Browser => self.browser = Some(row),
            ProcessRole::Renderer => self.renderers.push(row),
            ProcessRole::MediaUtility => self.media_utilities.push(row),
            ProcessRole::Gpu => self.gpu_processes.push(row),
            ProcessRole::OtherChild => self.other_children.push(row),
        }
    }

    /// Recomputes all aggregate counters and [`Self::attribution`] from the stored process rows.
    pub fn recompute_attribution(&mut self) {
        let mut attr = MemoryAttributionBreakdown {
            after_close_delta_bytes: self.after_close_delta_bytes,
            ..MemoryAttributionBreakdown::default()
        };
        let mut total_priv = 0_u64;
        let mut total_ws_priv = 0_u64;
        let mut total_ws_sum = 0_u64;
        let mut max_ws_shared = 0_u64;
        let mut sum_peak_ws = 0_u64;
        let mut gpu_ded = 0_u64;
        let mut gpu_shr = 0_u64;
        let mut gpu_queried = false;
        let mut handles = 0_u64;
        let mut threads = 0_u64;
        let mut cpu_ms = 0_u64;
        let mut count = 0_usize;
        let mut verified = 0_usize;

        for row in self.all_rows() {
            attr.add_row(row);
            total_priv = total_priv.saturating_add(row.private_bytes);
            total_ws_priv = total_ws_priv.saturating_add(row.working_set_private_bytes);
            total_ws_sum = total_ws_sum.saturating_add(row.working_set_bytes);
            max_ws_shared = max_ws_shared.max(row.working_set_shared_bytes);
            sum_peak_ws = sum_peak_ws.saturating_add(row.peak_working_set_bytes);
            if row.gpu_counters_queried {
                gpu_queried = true;
                gpu_ded = gpu_ded.saturating_add(row.gpu_dedicated_bytes);
                gpu_shr = gpu_shr.saturating_add(row.gpu_shared_bytes);
            }
            handles = handles.saturating_add(u64::from(row.handle_count));
            threads = threads.saturating_add(u64::from(row.thread_count));
            cpu_ms = cpu_ms.saturating_add(row.cpu_total_ms);
            count = count.saturating_add(1);
            if row.is_app_container {
                verified = verified.saturating_add(1);
            }
        }

        self.process_count = count;
        self.sandbox_verified_count = verified;
        self.total_private_bytes = total_priv;
        self.total_ws_private_bytes = total_ws_priv;
        self.total_ws_sum_bytes = total_ws_sum;
        self.max_ws_shared_bytes = max_ws_shared;
        self.sum_peak_ws_bytes = sum_peak_ws;
        self.gpu_dedicated_bytes = gpu_ded;
        self.gpu_shared_bytes = gpu_shr;
        self.gpu_counters_queried = gpu_queried;
        self.total_handles = handles;
        self.total_threads = threads;
        self.total_cpu_ms = cpu_ms;
        self.attribution = attr;
    }

    /// Returns an iterator over every process row in deterministic role order.
    pub fn all_rows(&self) -> impl Iterator<Item = &ProcessMemoryRow> {
        self.browser
            .iter()
            .chain(self.renderers.iter())
            .chain(self.media_utilities.iter())
            .chain(self.gpu_processes.iter())
            .chain(self.other_children.iter())
    }

    /// Records the signed idle-recovery delta relative to `baseline_private_bytes`.
    pub fn set_idle_recovery_baseline(&mut self, baseline_private_bytes: u64) {
        let delta = compute_signed_delta(self.total_private_bytes, baseline_private_bytes);
        self.after_close_delta_bytes = Some(delta);
        self.attribution.after_close_delta_bytes = Some(delta);
    }

    /// Computes signed private-memory delta (`after_close - baseline`) without overflow.
    pub fn compute_idle_recovery_delta(baseline: &Self, after_close: &Self) -> i64 {
        compute_signed_delta(
            after_close.total_private_bytes,
            baseline.total_private_bytes,
        )
    }

    /// Serializes this sample as compact JSON with backward-compatible top-level keys plus
    /// role-by-role `attribution` and per-process `processes` arrays.
    pub fn to_json(&self) -> String {
        let bounded_label = truncate_bounded(&self.label, MAX_LABEL_CHARS);
        let delta_json = self
            .after_close_delta_bytes
            .map_or_else(|| String::from("null"), |d| d.to_string());
        let mut procs_json = String::from("[");
        for (idx, row) in self.all_rows().enumerate() {
            if idx > 0 {
                procs_json.push(',');
            }
            procs_json.push_str(&row.to_json());
        }
        procs_json.push(']');

        format!(
            "{{\"label\":\"{}\",\"elapsed_ms\":{},\"process_count\":{},\"renderer_count\":{},\"media_process_count\":{},\"gpu_process_count\":{},\"other_child_count\":{},\"sandbox_verified_count\":{},\"total_private_bytes\":{},\"total_ws_private_bytes\":{},\"total_ws_sum_bytes\":{},\"max_ws_shared_bytes\":{},\"gpu_dedicated_bytes\":{},\"gpu_shared_bytes\":{},\"gpu_counters_queried\":{},\"after_close_delta_bytes\":{},\"total_handles\":{},\"total_threads\":{},\"total_cpu_ms\":{},\"browser_private_bytes\":{},\"browser_ws_private_bytes\":{},\"attribution\":{},\"processes\":{}}}",
            json_escape(&bounded_label),
            self.elapsed_ms,
            self.process_count,
            self.renderers.len(),
            self.media_utilities.len(),
            self.gpu_processes.len(),
            self.other_children.len(),
            self.sandbox_verified_count,
            self.total_private_bytes,
            self.total_ws_private_bytes,
            self.total_ws_sum_bytes,
            self.max_ws_shared_bytes,
            self.gpu_dedicated_bytes,
            self.gpu_shared_bytes,
            self.gpu_counters_queried,
            delta_json,
            self.total_handles,
            self.total_threads,
            self.total_cpu_ms,
            self.browser.as_ref().map_or(0, |b| b.private_bytes),
            self.browser.as_ref().map_or(0, |b| b.working_set_private_bytes),
            self.attribution.to_json(),
            procs_json,
        )
    }

    /// CSV header matching [`Self::to_csv_row`].
    ///
    /// First 13 columns preserve Phase 13.3/14.x column order; new attribution columns are appended.
    pub const fn csv_header() -> &'static str {
        "scenario,label,elapsed_ms,process_count,renderer_count,sandbox_verified_count,total_private_mb,total_ws_private_mb,total_ws_sum_mb,max_ws_shared_mb,total_handles,total_threads,total_cpu_ms,media_count,gpu_count,other_count,browser_private_mb,renderer_private_mb,media_private_mb,gpu_dedicated_mb,gpu_shared_mb,gpu_counters_queried,after_close_delta_mb"
    }

    /// Formats this sample as a single CSV row.
    pub fn to_csv_row(&self, scenario: &str) -> String {
        let bounded_scenario = truncate_bounded(scenario, MAX_LABEL_CHARS);
        let bounded_label = truncate_bounded(&self.label, MAX_LABEL_CHARS);
        let delta_mb = self
            .after_close_delta_bytes
            .map_or_else(String::new, |d| format!("{:.2}", bytes_i64_to_mb(d)));
        format!(
            "{},{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{},{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{:.2},{},{}",
            csv_escape(&bounded_scenario),
            csv_escape(&bounded_label),
            self.elapsed_ms,
            self.process_count,
            self.renderers.len(),
            self.sandbox_verified_count,
            bytes_to_mb(self.total_private_bytes),
            bytes_to_mb(self.total_ws_private_bytes),
            bytes_to_mb(self.total_ws_sum_bytes),
            bytes_to_mb(self.max_ws_shared_bytes),
            self.total_handles,
            self.total_threads,
            self.total_cpu_ms,
            self.media_utilities.len(),
            self.gpu_processes.len(),
            self.other_children.len(),
            bytes_to_mb(self.attribution.browser.private_bytes),
            bytes_to_mb(self.attribution.renderer.private_bytes),
            bytes_to_mb(self.attribution.media_utility.private_bytes),
            bytes_to_mb(self.gpu_dedicated_bytes),
            bytes_to_mb(self.gpu_shared_bytes),
            self.gpu_counters_queried,
            delta_mb,
        )
    }

    /// Renders a human-readable bilingual Vietnamese/English Markdown attribution table.
    pub fn to_markdown_table(&self) -> String {
        let mut out = String::with_capacity(1024);
        let _ = writeln!(
            out,
            "### Phân bổ bộ nhớ / Memory Attribution — `{}` (t={} ms)",
            truncate_bounded(&self.label, MAX_LABEL_CHARS),
            self.elapsed_ms
        );
        out.push_str(
            "| Vai trò (Role) | Số tiến trình | Private Bytes (MB) | WS Total (MB) | WS Private (MB) | WS Shared (MB) | GPU Ded (MB) | GPU Shared (MB) | Threads | Handles |\n",
        );
        out.push_str("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");

        let roles = [
            (ProcessRole::Browser, &self.attribution.browser),
            (ProcessRole::Renderer, &self.attribution.renderer),
            (ProcessRole::MediaUtility, &self.attribution.media_utility),
            (ProcessRole::Gpu, &self.attribution.gpu),
            (ProcessRole::OtherChild, &self.attribution.other_child),
        ];
        for (role, totals) in roles {
            if totals.process_count == 0
                && !matches!(
                    role,
                    ProcessRole::Browser | ProcessRole::Renderer | ProcessRole::MediaUtility
                )
            {
                continue;
            }
            let gpu_ded =
                format_gpu_mb_or_na(totals.gpu_dedicated_bytes, totals.gpu_counters_queried);
            let gpu_shr = format_gpu_mb_or_na(totals.gpu_shared_bytes, totals.gpu_counters_queried);
            let _ = writeln!(
                out,
                "| {} | {} | {:.2} | {:.2} | {:.2} | {:.2} | {} | {} | {} | {} |",
                role.display_label(),
                totals.process_count,
                bytes_to_mb(totals.private_bytes),
                bytes_to_mb(totals.working_set_bytes),
                bytes_to_mb(totals.working_set_private_bytes),
                bytes_to_mb(totals.working_set_shared_bytes),
                gpu_ded,
                gpu_shr,
                totals.thread_count,
                totals.handle_count,
            );
        }

        let total_gpu_ded =
            format_gpu_mb_or_na(self.gpu_dedicated_bytes, self.gpu_counters_queried);
        let total_gpu_shr = format_gpu_mb_or_na(self.gpu_shared_bytes, self.gpu_counters_queried);
        let _ = writeln!(
            out,
            "| **Tổng (Total)** | **{}** | **{:.2}** | **{:.2}** | **{:.2}** | **{:.2}** (max/proc) | **{}** | **{}** | **{}** | **{}** |",
            self.process_count,
            bytes_to_mb(self.total_private_bytes),
            bytes_to_mb(self.total_ws_sum_bytes),
            bytes_to_mb(self.total_ws_private_bytes),
            bytes_to_mb(self.max_ws_shared_bytes),
            total_gpu_ded,
            total_gpu_shr,
            self.total_threads,
            self.total_handles,
        );
        if let Some(delta) = self.after_close_delta_bytes {
            let _ = writeln!(
                out,
                "\n- **Idle-recovery delta (`after_close_delta_bytes`):** {} (`{delta} B`)",
                format_delta_mb(Some(delta))
            );
        }
        out
    }

    /// Renders a per-process Markdown table covering PID, role, private/shared WS, GPU, and `AppContainer`.
    pub fn to_per_process_markdown_table(&self) -> String {
        let mut out = String::with_capacity(512);
        out.push_str(
            "| PID | Role | Private (MB) | WS Total (MB) | WS Private (MB) | WS Shared (MB) | GPU Ded (MB) | Threads | Handles | AppContainer |\n",
        );
        out.push_str("|---:|---|---:|---:|---:|---:|---:|---:|---:|---|\n");
        for row in self.all_rows() {
            let gpu_ded = if row.gpu_counters_queried {
                format!("{:.2}", bytes_to_mb(row.gpu_dedicated_bytes))
            } else {
                String::from("N/A")
            };
            let _ = writeln!(
                out,
                "| {} | `{}` | {:.2} | {:.2} | {:.2} | {:.2} | {} | {} | {} | {} |",
                row.pid,
                row.role,
                bytes_to_mb(row.private_bytes),
                bytes_to_mb(row.working_set_bytes),
                bytes_to_mb(row.working_set_private_bytes),
                bytes_to_mb(row.working_set_shared_bytes),
                gpu_ded,
                row.thread_count,
                row.handle_count,
                row.is_app_container,
            );
        }
        out
    }
}

/// Bounded ring-like buffer retaining at most `max_samples` snapshots for soak/benchmark logging.
#[derive(Clone, Debug)]
pub struct BoundedSampleLog {
    max_samples: usize,
    samples: Vec<BrowserMemorySample>,
    dropped_count: usize,
}

impl BoundedSampleLog {
    /// Creates a new bounded log retaining up to `max_samples` most recent snapshots.
    ///
    /// A `max_samples` of `0` safely clamps to `1` so no panic can occur.
    pub fn new(max_samples: usize) -> Self {
        let cap = max_samples.max(1);
        Self {
            max_samples: cap,
            samples: Vec::with_capacity(cap.min(64)),
            dropped_count: 0,
        }
    }

    /// Appends a snapshot, evicting the oldest entry if the capacity limit is reached.
    pub fn push(&mut self, sample: BrowserMemorySample) {
        if self.samples.len() >= self.max_samples {
            self.samples.remove(0);
            self.dropped_count = self.dropped_count.saturating_add(1);
        }
        self.samples.push(sample);
    }

    /// Number of currently retained samples.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// True when no samples have been recorded.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Number of oldest samples evicted due to the bound.
    pub const fn dropped_count(&self) -> usize {
        self.dropped_count
    }

    /// Returns the retained samples in chronological order.
    pub fn samples(&self) -> &[BrowserMemorySample] {
        &self.samples
    }

    /// Computes peak, growth delta, linear growth slope (MiB/min), and CPU% across retained samples.
    pub fn compute_stats(&self) -> Option<SoakSeriesStats> {
        if self.samples.is_empty() {
            return None;
        }
        Some(SoakSeriesStats::from_samples(&self.samples))
    }

    /// Formats a bounded Markdown summary table without panicking on empty logs.
    pub fn to_markdown_summary(&self, title: &str) -> String {
        let mut out = String::with_capacity(512);
        let _ = writeln!(
            out,
            "### {} (retained={}, dropped={})",
            truncate_bounded(title, MAX_LABEL_CHARS),
            self.samples.len(),
            self.dropped_count
        );
        if self.samples.is_empty() {
            out.push_str("_No samples recorded._\n");
            return out;
        }
        out.push_str(
            "| Label | Elapsed ms | Procs | Browser MB | Renderer MB | Media MB | Total Priv MB | WS Total MB | WS Priv MB | Delta MB | Threads | Handles |\n",
        );
        out.push_str("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for s in &self.samples {
            let _ = writeln!(
                out,
                "| `{}` | {} | {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {} | {} | {} |",
                truncate_bounded(&s.label, MAX_LABEL_CHARS),
                s.elapsed_ms,
                s.process_count,
                bytes_to_mb(s.attribution.browser.private_bytes),
                bytes_to_mb(s.attribution.renderer.private_bytes),
                bytes_to_mb(s.attribution.media_utility.private_bytes),
                bytes_to_mb(s.total_private_bytes),
                bytes_to_mb(s.total_ws_sum_bytes),
                bytes_to_mb(s.total_ws_private_bytes),
                format_delta_mb(s.after_close_delta_bytes),
                s.total_threads,
                s.total_handles,
            );
        }
        if let Some(stats) = self.compute_stats() {
            let _ = writeln!(out, "\n{}", stats.to_markdown_line());
        }
        out
    }
}

/// Time-series peak, growth delta, slope, and resource statistics across a soak or benchmark window.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SoakSeriesStats {
    /// Number of samples aggregated.
    pub sample_count: usize,
    /// Elapsed timestamp of the first sample in milliseconds.
    pub elapsed_start_ms: u64,
    /// Elapsed timestamp of the last sample in milliseconds.
    pub elapsed_end_ms: u64,
    /// First sample total `Private Bytes`.
    pub start_private_bytes: u64,
    /// Last sample total `Private Bytes`.
    pub end_private_bytes: u64,
    /// Peak total `Private Bytes` observed across all samples.
    pub peak_private_bytes: u64,
    /// Signed change in `Private Bytes` (`end - start`).
    pub private_growth_delta_bytes: i64,
    /// Ordinary least-squares growth slope for `Private Bytes` in MiB/minute.
    pub private_growth_rate_mb_per_min: f64,
    /// First sample total `PrivateWorkingSetSize`.
    pub start_ws_private_bytes: u64,
    /// Last sample total `PrivateWorkingSetSize`.
    pub end_ws_private_bytes: u64,
    /// Peak total `PrivateWorkingSetSize` observed across all samples.
    pub peak_ws_private_bytes: u64,
    /// Signed change in `PrivateWorkingSetSize` (`end - start`).
    pub ws_private_growth_delta_bytes: i64,
    /// First sample naive `WorkingSetSize` sum.
    pub start_ws_sum_bytes: u64,
    /// Last sample naive `WorkingSetSize` sum.
    pub end_ws_sum_bytes: u64,
    /// Peak naive `WorkingSetSize` sum observed across all samples.
    pub peak_ws_sum_bytes: u64,
    /// Signed change in naive `WorkingSetSize` sum (`end - start`).
    pub ws_sum_growth_delta_bytes: i64,
    /// First sample process count.
    pub start_process_count: usize,
    /// Last sample process count.
    pub end_process_count: usize,
    /// Peak process count observed.
    pub peak_process_count: usize,
    /// First sample total thread count.
    pub start_threads: u64,
    /// Last sample total thread count.
    pub end_threads: u64,
    /// Peak total thread count observed.
    pub peak_threads: u64,
    /// First sample total handle count.
    pub start_handles: u64,
    /// Last sample total handle count.
    pub end_handles: u64,
    /// Peak total handle count observed.
    pub peak_handles: u64,
    /// Cumulative CPU time delta (user + kernel) in milliseconds between first and last sample.
    pub cpu_delta_ms: u64,
    /// Average CPU utilization percentage (`cpu_delta_ms / elapsed_delta_ms * 100.0`).
    /// May exceed 100% on multi-core hosts.
    pub avg_cpu_pct: f64,
    /// Peak dedicated GPU VRAM bytes observed (meaningful only when `gpu_counters_queried`).
    pub peak_gpu_dedicated_bytes: u64,
    /// Peak shared GPU bytes observed (meaningful only when `gpu_counters_queried`).
    pub peak_gpu_shared_bytes: u64,
    /// True if at least one sample reported queried GPU counters.
    pub gpu_counters_queried: bool,
}

impl SoakSeriesStats {
    /// Computes aggregate peak, delta, linear slope, and CPU utilization from a slice of samples.
    pub fn from_samples(samples: &[BrowserMemorySample]) -> Self {
        let Some(first) = samples.first() else {
            return Self::default();
        };
        let Some(last) = samples.last() else {
            return Self::default();
        };

        let mut peak_priv = 0_u64;
        let mut peak_ws_priv = 0_u64;
        let mut peak_ws_sum = 0_u64;
        let mut peak_procs = 0_usize;
        let mut peak_threads = 0_u64;
        let mut peak_handles = 0_u64;
        let mut peak_gpu_ded = 0_u64;
        let mut peak_gpu_shr = 0_u64;
        let mut gpu_queried = false;

        for s in samples {
            peak_priv = peak_priv.max(s.total_private_bytes);
            peak_ws_priv = peak_ws_priv.max(s.total_ws_private_bytes);
            peak_ws_sum = peak_ws_sum.max(s.total_ws_sum_bytes);
            peak_procs = peak_procs.max(s.process_count);
            peak_threads = peak_threads.max(s.total_threads);
            peak_handles = peak_handles.max(s.total_handles);
            if s.gpu_counters_queried {
                gpu_queried = true;
                peak_gpu_ded = peak_gpu_ded.max(s.gpu_dedicated_bytes);
                peak_gpu_shr = peak_gpu_shr.max(s.gpu_shared_bytes);
            }
        }

        let elapsed_delta_ms = last.elapsed_ms.saturating_sub(first.elapsed_ms);
        let cpu_delta_ms = last.total_cpu_ms.saturating_sub(first.total_cpu_ms);
        let avg_cpu_pct = if elapsed_delta_ms > 0 {
            (cpu_delta_ms as f64 / elapsed_delta_ms as f64) * 100.0
        } else {
            0.0
        };

        let slope_mb_per_min = compute_linear_slope_mb_per_min(samples);

        Self {
            sample_count: samples.len(),
            elapsed_start_ms: first.elapsed_ms,
            elapsed_end_ms: last.elapsed_ms,
            start_private_bytes: first.total_private_bytes,
            end_private_bytes: last.total_private_bytes,
            peak_private_bytes: peak_priv,
            private_growth_delta_bytes: compute_signed_delta(
                last.total_private_bytes,
                first.total_private_bytes,
            ),
            private_growth_rate_mb_per_min: slope_mb_per_min,
            start_ws_private_bytes: first.total_ws_private_bytes,
            end_ws_private_bytes: last.total_ws_private_bytes,
            peak_ws_private_bytes: peak_ws_priv,
            ws_private_growth_delta_bytes: compute_signed_delta(
                last.total_ws_private_bytes,
                first.total_ws_private_bytes,
            ),
            start_ws_sum_bytes: first.total_ws_sum_bytes,
            end_ws_sum_bytes: last.total_ws_sum_bytes,
            peak_ws_sum_bytes: peak_ws_sum,
            ws_sum_growth_delta_bytes: compute_signed_delta(
                last.total_ws_sum_bytes,
                first.total_ws_sum_bytes,
            ),
            start_process_count: first.process_count,
            end_process_count: last.process_count,
            peak_process_count: peak_procs,
            start_threads: first.total_threads,
            end_threads: last.total_threads,
            peak_threads,
            start_handles: first.total_handles,
            end_handles: last.total_handles,
            peak_handles,
            cpu_delta_ms,
            avg_cpu_pct,
            peak_gpu_dedicated_bytes: peak_gpu_ded,
            peak_gpu_shared_bytes: peak_gpu_shr,
            gpu_counters_queried: gpu_queried,
        }
    }

    /// Formats a compact Markdown summary bullet covering Private, WS, GPU, CPU, peak, and growth.
    pub fn to_markdown_line(&self) -> String {
        let gpu_ded = format_gpu_mb_or_na(self.peak_gpu_dedicated_bytes, self.gpu_counters_queried);
        let gpu_shr = format_gpu_mb_or_na(self.peak_gpu_shared_bytes, self.gpu_counters_queried);
        format!(
            "- **Summary (n={}, {}..{} ms):** Private {:.2}→{:.2} MB (peak {:.2} MB, Δ={}, slope {:+.2} MB/min) · WS Total {:.2}→{:.2} MB (peak {:.2} MB, Δ={}) · WS Priv {:.2}→{:.2} MB (peak {:.2} MB, Δ={}) · GPU peak ded={gpu_ded}/shr={gpu_shr} · CPU avg={:.1}% ({} ms) · procs {}→{} (peak {}) · threads {}→{} (peak {}) · handles {}→{} (peak {})",
            self.sample_count,
            self.elapsed_start_ms,
            self.elapsed_end_ms,
            bytes_to_mb(self.start_private_bytes),
            bytes_to_mb(self.end_private_bytes),
            bytes_to_mb(self.peak_private_bytes),
            format_delta_mb(Some(self.private_growth_delta_bytes)),
            self.private_growth_rate_mb_per_min,
            bytes_to_mb(self.start_ws_sum_bytes),
            bytes_to_mb(self.end_ws_sum_bytes),
            bytes_to_mb(self.peak_ws_sum_bytes),
            format_delta_mb(Some(self.ws_sum_growth_delta_bytes)),
            bytes_to_mb(self.start_ws_private_bytes),
            bytes_to_mb(self.end_ws_private_bytes),
            bytes_to_mb(self.peak_ws_private_bytes),
            format_delta_mb(Some(self.ws_private_growth_delta_bytes)),
            self.avg_cpu_pct,
            self.cpu_delta_ms,
            self.start_process_count,
            self.end_process_count,
            self.peak_process_count,
            self.start_threads,
            self.end_threads,
            self.peak_threads,
            self.start_handles,
            self.end_handles,
            self.peak_handles,
        )
    }

    /// Serializes these series statistics as compact JSON.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"sample_count\":{},\"elapsed_start_ms\":{},\"elapsed_end_ms\":{},\"start_private_bytes\":{},\"end_private_bytes\":{},\"peak_private_bytes\":{},\"private_growth_delta_bytes\":{},\"private_growth_rate_mb_per_min\":{:.4},\"start_ws_private_bytes\":{},\"end_ws_private_bytes\":{},\"peak_ws_private_bytes\":{},\"ws_private_growth_delta_bytes\":{},\"start_ws_sum_bytes\":{},\"end_ws_sum_bytes\":{},\"peak_ws_sum_bytes\":{},\"ws_sum_growth_delta_bytes\":{},\"start_process_count\":{},\"end_process_count\":{},\"peak_process_count\":{},\"start_threads\":{},\"end_threads\":{},\"peak_threads\":{},\"start_handles\":{},\"end_handles\":{},\"peak_handles\":{},\"cpu_delta_ms\":{},\"avg_cpu_pct\":{:.2},\"peak_gpu_dedicated_bytes\":{},\"peak_gpu_shared_bytes\":{},\"gpu_counters_queried\":{}}}",
            self.sample_count,
            self.elapsed_start_ms,
            self.elapsed_end_ms,
            self.start_private_bytes,
            self.end_private_bytes,
            self.peak_private_bytes,
            self.private_growth_delta_bytes,
            self.private_growth_rate_mb_per_min,
            self.start_ws_private_bytes,
            self.end_ws_private_bytes,
            self.peak_ws_private_bytes,
            self.ws_private_growth_delta_bytes,
            self.start_ws_sum_bytes,
            self.end_ws_sum_bytes,
            self.peak_ws_sum_bytes,
            self.ws_sum_growth_delta_bytes,
            self.start_process_count,
            self.end_process_count,
            self.peak_process_count,
            self.start_threads,
            self.end_threads,
            self.peak_threads,
            self.start_handles,
            self.end_handles,
            self.peak_handles,
            self.cpu_delta_ms,
            self.avg_cpu_pct,
            self.peak_gpu_dedicated_bytes,
            self.peak_gpu_shared_bytes,
            self.gpu_counters_queried,
        )
    }
}

fn compute_linear_slope_mb_per_min(samples: &[BrowserMemorySample]) -> f64 {
    if samples.len() < 2 {
        return 0.0;
    }
    let n = samples.len() as f64;
    let t0 = samples[0].elapsed_ms as f64;
    let mut sum_x = 0.0_f64;
    let mut sum_y = 0.0_f64;
    for s in samples {
        let x = (s.elapsed_ms as f64 - t0) / 60_000.0;
        let y = bytes_to_mb(s.total_private_bytes);
        sum_x += x;
        sum_y += y;
    }
    let mean_x = sum_x / n;
    let mean_y = sum_y / n;
    let mut num = 0.0_f64;
    let mut den = 0.0_f64;
    for s in samples {
        let x = (s.elapsed_ms as f64 - t0) / 60_000.0;
        let y = bytes_to_mb(s.total_private_bytes);
        let dx = x - mean_x;
        num += dx * (y - mean_y);
        den += dx * dx;
    }
    if den <= f64::EPSILON {
        0.0
    } else {
        num / den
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
    ///
    /// Backward-compatible wrapper preserving Phase 13.3/14.x signature: unflagged children are
    /// attributed as [`ProcessRole::Renderer`]. Prefer [`Self::sample_tree_with_hints`] when
    /// exact command-line role hints (`--media-process`, `--content-process`, `--type=gpu`) or
    /// GPU memory counters are available.
    pub fn sample_tree(
        browser_pid: u32,
        explicit_children: Option<&[u32]>,
        label: impl Into<String>,
        elapsed_ms: u64,
        verify_sandbox: bool,
    ) -> BrowserMemorySample {
        let owned_children: Vec<u32> =
            explicit_children.map_or_else(|| enumerate_child_pids(browser_pid), ToOwned::to_owned);
        let hints: Vec<ChildProcessHint> = owned_children
            .into_iter()
            .filter(|&cpid| cpid != browser_pid)
            .map(|cpid| ChildProcessHint::new(cpid, ProcessRole::Renderer))
            .collect();
        Self::sample_tree_with_hints(
            browser_pid,
            GpuMemoryCounters::unqueried(),
            &hints,
            label,
            elapsed_ms,
            verify_sandbox,
        )
    }

    /// Captures a role-attributed snapshot using explicit [`ChildProcessHint`] entries and
    /// optional GPU counters for the browser process.
    pub fn sample_tree_with_hints(
        browser_pid: u32,
        browser_gpu: GpuMemoryCounters,
        children: &[ChildProcessHint],
        label: impl Into<String>,
        elapsed_ms: u64,
        verify_sandbox: bool,
    ) -> BrowserMemorySample {
        let mut sample = BrowserMemorySample {
            label: truncate_bounded(&label.into(), MAX_LABEL_CHARS),
            elapsed_ms,
            ..BrowserMemorySample::default()
        };

        if let Some(bm) = query_process_memory_detailed(browser_pid) {
            let row = ProcessMemoryRow::from_detailed_with_role(
                ProcessRole::Browser,
                bm,
                false,
                browser_gpu,
            );
            sample.apply_row(row);
        }

        for hint in children {
            if hint.pid == browser_pid {
                continue;
            }
            if let Some(cm) = query_process_memory_detailed(hint.pid) {
                let check_ac = verify_sandbox
                    && matches!(hint.role, ProcessRole::Renderer | ProcessRole::MediaUtility);
                let row =
                    ProcessMemoryRow::from_detailed_with_role(hint.role, cm, check_ac, hint.gpu);
                sample.apply_row(row);
            }
        }
        sample
    }

    /// Writes a slice of `(scenario, sample)` rows to a CSV file.
    ///
    /// # Errors
    /// Returns an error string on filesystem failure.
    pub fn write_csv(path: &Path, rows: &[(&str, BrowserMemorySample)]) -> Result<(), String> {
        ensure_parent_dir(path)?;
        let mut out = String::with_capacity(rows.len() * 192 + 256);
        out.push_str(BrowserMemorySample::csv_header());
        out.push('\n');
        for (scenario, sample) in rows {
            out.push_str(&sample.to_csv_row(scenario));
            out.push('\n');
        }
        std::fs::write(path, out).map_err(|e| e.to_string())
    }

    /// Writes a JSON payload to `path`, creating parent directories when needed.
    ///
    /// # Errors
    /// Returns an error string on filesystem failure.
    pub fn write_json(path: &Path, json_body: &str) -> Result<(), String> {
        ensure_parent_dir(path)?;
        std::fs::write(path, json_body).map_err(|e| e.to_string())
    }

    /// Writes a Markdown attribution report covering `samples`.
    ///
    /// # Errors
    /// Returns an error string on filesystem failure.
    pub fn write_markdown_report(
        path: &Path,
        title: &str,
        samples: &[BrowserMemorySample],
    ) -> Result<(), String> {
        ensure_parent_dir(path)?;
        let mut out = String::with_capacity(samples.len() * 768 + 256);
        let _ = writeln!(out, "# {}\n", truncate_bounded(title, MAX_LABEL_CHARS));
        for sample in samples {
            out.push_str(&sample.to_markdown_table());
            out.push('\n');
            if sample.process_count > 0 {
                out.push_str(&sample.to_per_process_markdown_table());
                out.push('\n');
            }
        }
        std::fs::write(path, out).map_err(|e| e.to_string())
    }
}

fn ensure_parent_dir(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Converts unsigned bytes into mebibytes (`MiB`).
pub fn bytes_to_mb(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// Converts signed bytes into mebibytes (`MiB`).
pub fn bytes_i64_to_mb(bytes: i64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// Formats an optional signed byte delta as `+X.XX MB` / `-X.XX MB` / `N/A`.
pub fn format_delta_mb(delta: Option<i64>) -> String {
    match delta {
        Some(d) => format!("{:+.2} MB", bytes_i64_to_mb(d)),
        None => String::from("N/A"),
    }
}

/// Formats GPU memory bytes in MiB when counters were queried, or `"N/A"` otherwise.
pub fn format_gpu_mb_or_na(bytes: u64, queried: bool) -> String {
    if queried {
        format!("{:.2}", bytes_to_mb(bytes))
    } else {
        String::from("N/A")
    }
}

/// Formats the canonical Scenario L tab-churn name matching the actual executed tab count.
pub fn format_churn_scenario_name(total_tabs: usize) -> String {
    format!("L_open_close_{total_tabs}_tabs")
}

/// Computes `current - baseline` safely using `i128` clamped to `i64`.
pub fn compute_signed_delta(current: u64, baseline: u64) -> i64 {
    let diff = i128::from(current) - i128::from(baseline);
    i64::try_from(diff).unwrap_or(if diff.is_negative() {
        i64::MIN
    } else {
        i64::MAX
    })
}

/// Truncates `raw` safely on UTF-8 character boundaries, appending `...` when truncated.
pub fn truncate_bounded(raw: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = raw.chars().count();
    if count <= max_chars {
        return raw.to_owned();
    }
    if max_chars <= 3 {
        return raw.chars().take(max_chars).collect();
    }
    let mut out: String = raw.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

/// Escapes special JSON string characters (`"`, `\`, `\n`, `\r`, `\t`, control chars).
pub fn json_escape(raw: &str) -> String {
    let mut s = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(s, "\\u{:04x}", c as u32);
            }
            c => s.push(c),
        }
    }
    s
}

fn csv_escape(raw: &str) -> String {
    if raw.contains([',', '"', '\n', '\r']) {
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
        assert!(sample.to_json().contains("\"attribution\":{"));
    }
}
