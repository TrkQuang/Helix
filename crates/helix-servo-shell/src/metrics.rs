//! Resource and memory observability snapshot for Helix Servo Shell.

use std::fmt::Write as _;
use std::path::Path;

use crate::types::TabRunSummary;

/// Point-in-time memory and resource counters for a Helix Servo Shell session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellMetricsSnapshot {
    /// OS committed private bytes (pagefile usage) for the main browser process.
    pub private_bytes: u64,
    /// OS resident working set for the main browser process.
    pub working_set_bytes: u64,
    /// Peak OS working set for the main browser process.
    pub peak_working_set_bytes: u64,
    /// GPU memory in bytes when exposed by the active backend (`None` for software GL).
    pub gpu_memory_bytes: Option<u64>,
    /// Reason why `gpu_memory_bytes` is `None` (honest reporting).
    pub gpu_memory_note: String,
    /// Active Servo `WebView` instances retained.
    pub webview_count: usize,
    /// Active browser tabs in [`crate::TabRegistry`].
    pub tab_count: usize,
    /// Number of spawned child content processes (0 in in-process mode).
    pub content_process_count: usize,
    /// Number of active `RenderingContext` instances (target: `1`).
    pub rendering_context_count: usize,
    /// Decoded image cache bytes if exposed by the engine (`None` in Servo `0.9.0` public API).
    pub image_cache_bytes: Option<u64>,
    /// Time from shell launch to first rendered content frame in milliseconds.
    pub first_render_ms: Option<u64>,
    /// Total frames presented (or painted in headless mode).
    pub frames_presented: u64,
    /// Total tabs created since shell startup.
    pub tabs_created: u64,
    /// Total tabs closed since shell startup.
    pub tabs_closed: u64,
    /// True when Servo was compiled with `multiprocess` enabled at runtime.
    pub multiprocess_enabled: bool,
    /// True when `AppContainer` sandboxing was enforced for content processes.
    pub sandbox_enabled: bool,
    /// Live content process IDs spawned by the custom `AppContainer` spawner.
    pub content_process_pids: Vec<u32>,
    /// Number of spawned content processes independently verified inside `AppContainer`.
    pub sandbox_verified_count: usize,
    /// Exact Windows `AppContainer` SID (`S-1-15-2-...`) when active.
    pub appcontainer_sid: Option<String>,
}

impl ShellMetricsSnapshot {
    /// Populates process memory fields using `helix_sandbox::query_current_process_memory()`.
    pub fn sample_current_process(&mut self) {
        if let Some(snap) = helix_sandbox::query_current_process_memory() {
            self.private_bytes = snap.pagefile_usage_bytes as u64;
            self.working_set_bytes = snap.working_set_bytes as u64;
            self.peak_working_set_bytes = snap.peak_working_set_bytes as u64;
        }
    }

    /// Serializes this snapshot and tab summaries to compact, dependency-free JSON.
    pub fn to_json(&self, tabs: &[TabRunSummary], init_ms: f64, elapsed_ms: f64) -> String {
        let mut out = String::with_capacity(512);
        let _ = write!(
            out,
            "{{\"private_bytes\":{},\"working_set_bytes\":{},\"peak_working_set_bytes\":{},",
            self.private_bytes, self.working_set_bytes, self.peak_working_set_bytes
        );
        match self.gpu_memory_bytes {
            Some(v) => {
                let _ = write!(out, "\"gpu_memory_bytes\":{v},");
            }
            None => out.push_str("\"gpu_memory_bytes\":null,"),
        }
        let _ = write!(
            out,
            "\"gpu_memory_note\":\"{}\",\"webview_count\":{},\"tab_count\":{},\"content_process_count\":{},\"rendering_context_count\":{},",
            json_escape(&self.gpu_memory_note),
            self.webview_count,
            self.tab_count,
            self.content_process_count,
            self.rendering_context_count
        );
        match self.image_cache_bytes {
            Some(v) => {
                let _ = write!(out, "\"image_cache_bytes\":{v},");
            }
            None => out.push_str("\"image_cache_bytes\":null,"),
        }
        match self.first_render_ms {
            Some(v) => {
                let _ = write!(out, "\"first_render_ms\":{v},");
            }
            None => out.push_str("\"first_render_ms\":null,"),
        }
        let _ = write!(
            out,
            "\"frames_presented\":{},\"tabs_created\":{},\"tabs_closed\":{},\"multiprocess_enabled\":{},\"sandbox_enabled\":{},\"sandbox_verified_count\":{},",
            self.frames_presented,
            self.tabs_created,
            self.tabs_closed,
            self.multiprocess_enabled,
            self.sandbox_enabled,
            self.sandbox_verified_count
        );
        match self.appcontainer_sid {
            Some(ref sid) => {
                let _ = write!(out, "\"appcontainer_sid\":\"{}\",", json_escape(sid));
            }
            None => out.push_str("\"appcontainer_sid\":null,"),
        }
        out.push_str("\"content_process_pids\":[");
        for (i, pid) in self.content_process_pids.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "{pid}");
        }
        let _ = write!(
            out,
            "],\"init_ms\":{init_ms:.2},\"elapsed_ms\":{elapsed_ms:.2},\"tabs\":["
        );
        for (i, tab) in tabs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"id\":{},\"url\":\"{}\",\"title\":\"{}\",\"status\":\"{}\",\"frame_state\":\"{}\",\"navigation_generation\":{},\"committed_frames\":{},\"history_len\":{},\"can_go_back\":{},\"can_go_forward\":{}}}",
                tab.id.0,
                json_escape(&tab.url),
                json_escape(&tab.title),
                json_escape(&tab.status),
                json_escape(&tab.frame_state),
                tab.navigation_generation,
                tab.committed_frames,
                tab.history_len,
                tab.can_go_back,
                tab.can_go_forward
            );
        }
        out.push_str("]}\n");
        out
    }

    /// Writes the JSON report to `path`, creating parent directories as needed.
    ///
    /// # Errors
    /// Returns an error string on filesystem failure.
    pub fn write_json(
        &self,
        path: &Path,
        tabs: &[TabRunSummary],
        init_ms: f64,
        elapsed_ms: f64,
    ) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        std::fs::write(path, self.to_json(tabs, init_ms, elapsed_ms)).map_err(|e| e.to_string())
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
            '\t' => s.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(s, "\\u{:04x}", c as u32);
            }
            c => s.push(c),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ServoTabId;

    #[test]
    fn json_serialization_escapes_titles_and_reports_nulls_honestly() {
        let snap = ShellMetricsSnapshot {
            gpu_memory_note: String::from("software-gl-no-vram"),
            rendering_context_count: 1,
            ..ShellMetricsSnapshot::default()
        };
        let tabs = vec![TabRunSummary {
            id: ServoTabId(1),
            url: String::from("https://example.com/"),
            title: String::from("Example \"Quoted\"\nDomain"),
            status: String::from("complete"),
            frame_state: String::from("presented"),
            navigation_generation: 1,
            committed_frames: 2,
            can_go_back: false,
            can_go_forward: false,
            history_len: 1,
            first_render_ms: Some(420),
            last_error: None,
        }];
        let json = snap.to_json(&tabs, 12.5, 500.0);
        assert!(json.contains("\"gpu_memory_bytes\":null"));
        assert!(json.contains("\"image_cache_bytes\":null"));
        assert!(json.contains("\"Example \\\"Quoted\\\"\\nDomain\""));
        assert!(json.contains("\"rendering_context_count\":1"));
    }
}
