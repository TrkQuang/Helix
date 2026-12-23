//! Broker-side [`RendererProcessHost`] managing an isolated, sandboxed `helix renderer-worker`
//! OS process over `helix-ipc` pipes with crash detection and clean recovery.

use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use helix_ipc::{
    BrowserToRenderer, CorrelationTracker, IpcError, IpcFrameReader, IpcFrameWriter,
    RendererToBrowser,
};

use crate::config::{ProcessMemorySnapshot, SandboxConfig, SandboxEnforcementReport};
use crate::{query_child_process_memory, WindowsJobObject};

/// Owns a live sandboxed renderer worker process and its typed IPC pipes.
pub struct RendererProcessHost {
    exe_path: PathBuf,
    config: SandboxConfig,
    child: Option<Child>,
    job: Option<WindowsJobObject>,
    writer: Option<IpcFrameWriter<ChildStdin>>,
    reader: Option<IpcFrameReader<ChildStdout>>,
    tracker: CorrelationTracker,
    /// Worker OS PID reported during handshake.
    pub worker_pid: u32,
    /// Sandbox posture reported by the worker after self-hardening.
    pub worker_sandbox_label: String,
    /// Honest broker-side OS enforcement report.
    pub enforcement: SandboxEnforcementReport,
    /// Number of successful crash recoveries performed on this host.
    pub recovery_count: u32,
}

impl RendererProcessHost {
    /// Spawns a new sandboxed `helix renderer-worker` and verifies its `Ready` handshake.
    ///
    /// # Errors
    /// Returns [`IpcError`] if spawning, Job assignment, or handshake fails.
    pub fn spawn(exe_path: &Path, config: SandboxConfig) -> Result<Self, IpcError> {
        let mut host = Self {
            exe_path: exe_path.to_path_buf(),
            tracker: CorrelationTracker::new(config.ipc_limits),
            config,
            child: None,
            job: None,
            writer: None,
            reader: None,
            worker_pid: 0,
            worker_sandbox_label: String::new(),
            enforcement: SandboxEnforcementReport::default(),
            recovery_count: 0,
        };
        host.launch_inner()?;
        Ok(host)
    }

    fn launch_inner(&mut self) -> Result<(), IpcError> {
        let job = WindowsJobObject::create(&self.config).map_err(IpcError::Io)?;
        let mut child = Command::new(&self.exe_path)
            .arg("renderer-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| IpcError::Io(format!("spawn renderer-worker: {e}")))?;

        let assign_res = job.assign_child(&child);
        let mut report = job.report.clone();
        if let Err(err) = assign_res {
            report.job_object_active = false;
            report.memory_limit_enforced = false;
            report.child_process_blocked = false;
            report.ui_restrictions_enforced = false;
            report.summary = format!("job assignment failed: {err}");
        }

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| IpcError::Io(String::from("missing worker stdin pipe")))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| IpcError::Io(String::from("missing worker stdout pipe")))?;
        let mut writer = IpcFrameWriter::new(stdin, self.config.ipc_limits);
        let mut reader = IpcFrameReader::new(stdout, self.config.ipc_limits);

        match reader.read_r2b()? {
            RendererToBrowser::Ready { pid, sandbox_level } => {
                report.process_mitigations_applied =
                    sandbox_level.contains("strict-handles") || sandbox_level.contains("no-child");
                self.worker_pid = pid;
                self.worker_sandbox_label = sandbox_level;
                self.enforcement = report;
                let _ = &mut writer;
                self.writer = Some(writer);
                self.reader = Some(reader);
                self.child = Some(child);
                self.job = Some(job);
                self.tracker.clear();
                Ok(())
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                Err(IpcError::Io(format!(
                    "expected Ready handshake from renderer-worker, got {other:?}"
                )))
            }
        }
    }

    /// Sends a `Ping` and verifies matching `Pong`.
    ///
    /// # Errors
    /// Returns [`IpcError`] on disconnect, mismatch, or I/O error.
    pub fn ping(&mut self) -> Result<(), IpcError> {
        let corr_id = self.tracker.allocate()?;
        let writer = self.writer.as_mut().ok_or(IpcError::PeerDisconnected)?;
        writer.write_b2r(&BrowserToRenderer::Ping { corr_id })?;
        let reader = self.reader.as_mut().ok_or(IpcError::PeerDisconnected)?;
        match reader.read_r2b()? {
            RendererToBrowser::Pong { corr_id: got } => {
                self.tracker.complete(got)?;
                Ok(())
            }
            other => Err(IpcError::Io(format!("expected Pong, got {other:?}"))),
        }
    }

    /// Initializes a document inside the sandboxed worker realm.
    ///
    /// # Errors
    /// Returns [`IpcError`] on disconnect, mismatch, or worker failure.
    pub fn init_document(
        &mut self,
        nav_id: u64,
        url: String,
        origin_serialized: String,
        html: String,
        csp_headers: Vec<String>,
        csp_report_only_headers: Vec<String>,
    ) -> Result<RendererToBrowser, IpcError> {
        let corr_id = self.tracker.allocate()?;
        let writer = self.writer.as_mut().ok_or(IpcError::PeerDisconnected)?;
        writer.write_b2r(&BrowserToRenderer::InitDocument {
            corr_id,
            nav_id,
            url,
            origin_serialized,
            html,
            csp_headers,
            csp_report_only_headers,
        })?;
        let reader = self.reader.as_mut().ok_or(IpcError::PeerDisconnected)?;
        let msg = reader.read_r2b()?;
        if let RendererToBrowser::DocumentParsed { corr_id: got, .. }
        | RendererToBrowser::Error { corr_id: got, .. } = msg
        {
            self.tracker.complete(got)?;
        }
        Ok(msg)
    }

    /// Evaluates JavaScript inside the sandboxed worker realm.
    ///
    /// # Errors
    /// Returns [`IpcError`] on disconnect, mismatch, or worker failure.
    pub fn eval_js(
        &mut self,
        nav_id: u64,
        source: String,
        label: String,
    ) -> Result<RendererToBrowser, IpcError> {
        let corr_id = self.tracker.allocate()?;
        let writer = self.writer.as_mut().ok_or(IpcError::PeerDisconnected)?;
        writer.write_b2r(&BrowserToRenderer::EvalJs {
            corr_id,
            nav_id,
            source,
            label,
        })?;
        let reader = self.reader.as_mut().ok_or(IpcError::PeerDisconnected)?;
        let msg = reader.read_r2b()?;
        if let RendererToBrowser::EvalResult { corr_id: got, .. }
        | RendererToBrowser::Error { corr_id: got, .. } = msg
        {
            self.tracker.complete(got)?;
        }
        Ok(msg)
    }

    /// Queries the worker OS process memory usage if currently alive.
    pub fn memory_snapshot(&self) -> Option<ProcessMemorySnapshot> {
        self.child.as_ref().and_then(query_child_process_memory)
    }

    /// Forcibly terminates the worker process to simulate an unexpected crash in tests.
    pub fn force_terminate(&mut self) {
        if let Some(ref mut c) = self.child {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.writer = None;
        self.reader = None;
        self.tracker.clear();
    }

    /// Cleans up a dead/crashed worker and spawns a fresh sandboxed replacement.
    ///
    /// # Errors
    /// Returns [`IpcError`] if spawning the replacement worker fails.
    pub fn recover(&mut self) -> Result<u32, IpcError> {
        self.cleanup_handles();
        self.launch_inner()?;
        self.recovery_count = self.recovery_count.saturating_add(1);
        Ok(self.worker_pid)
    }

    /// Gracefully shuts down the renderer worker and waits for exit.
    pub fn shutdown(&mut self) {
        if let Some(ref mut w) = self.writer {
            if let Ok(corr_id) = self.tracker.allocate() {
                let _ = w.write_b2r(&BrowserToRenderer::Shutdown { corr_id });
            }
        }
        self.cleanup_handles();
    }

    fn cleanup_handles(&mut self) {
        self.writer = None;
        self.reader = None;
        self.tracker.clear();
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.job = None;
    }
}

impl Drop for RendererProcessHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}
