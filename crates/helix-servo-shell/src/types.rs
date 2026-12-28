//! Public Helix-owned types isolating Servo behind a stable browser-shell API.

use std::fmt;
use std::path::PathBuf;

use helix_network::SchemePolicy;

use crate::metrics::ShellMetricsSnapshot;

/// Monotonic, never-reused identifier for a browser tab owned by [`crate::TabRegistry`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ServoTabId(pub u64);

impl fmt::Display for ServoTabId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tab-{}", self.0)
    }
}

/// Rendering backend mode selected for a Helix browser session.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum RenderingMode {
    /// Hardware GPU presentation (`surfman::wgl` + `D3D11` + `WGL_NV_DX_interop`) for native GUI windows.
    #[default]
    GpuNativeWindow,
    /// Explicit CPU `SoftwareRenderingContext` fallback (used by `--headless` and `--cpu-render`).
    CpuSoftware,
}

impl RenderingMode {
    /// Short stable label for logs and JSON diagnostics.
    pub const fn label(self) -> &'static str {
        match self {
            Self::GpuNativeWindow => "gpu-wgl-d3d11",
            Self::CpuSoftware => "cpu-software",
        }
    }
}

/// Configuration for launching a Helix window or headless session backed by Servo.
#[derive(Clone, Debug)]
pub struct ServoShellConfig {
    /// Initial window logical width in CSS pixels.
    pub width: u32,
    /// Initial window logical height in CSS pixels.
    pub height: u32,
    /// Logical-to-physical DPI scale factor.
    pub scale_factor: f64,
    /// Initial tab URLs opened in a single window (`helix://newtab` when empty).
    pub initial_urls: Vec<String>,
    /// Run without presenting an interactive OS window.
    pub headless: bool,
    /// Preferred rendering backend (`GpuNativeWindow` for GUI, `CpuSoftware` for headless/fallback).
    pub rendering_mode: RenderingMode,
    /// Optional automatic exit delay in milliseconds (used by automated verification).
    pub auto_close_after_ms: Option<u64>,
    /// Maximum wait timeout for headless load completion in milliseconds.
    pub load_timeout_ms: u64,
    /// Optional PNG screenshot output path.
    pub screenshot_path: Option<PathBuf>,
    /// Optional JSON metrics output path.
    pub metrics_json_path: Option<PathBuf>,
    /// Enable Servo multiprocess mode (`-M`) when supported. Defaults to `false` (in-process threads).
    pub enable_multiprocess: bool,
    /// Require Windows `AppContainer` sandboxing for multiprocess content processes (default `true`).
    pub enable_sandbox: bool,
    /// Explicit development/benchmark-only override disabling `AppContainer` under `-M`.
    pub allow_unsandboxed_dev_only: bool,
    /// Run headless tab-lifecycle reclamation test (settle, close half, wait, close all, wait).
    pub lifecycle_test: bool,
    /// Optional JavaScript probe expression evaluated on the active tab after load in headless mode.
    pub probe_js: Option<String>,
    /// Print verbose diagnostics to stdout/stderr even in GUI mode (`--verbose` or `HELIX_LOG`).
    pub verbose: bool,
    /// Print timestamped resource-request and load-status traces to stderr (bounded).
    pub trace_resources: bool,
    /// Enable private browsing storage/cookie isolation for this session.
    pub private_browsing: bool,
    /// Launch an ephemeral Guest profile session (`--guest`; implies `private_browsing`).
    pub guest_mode: bool,
    /// Optional explicit multi-profile identifier (`--profile <id>`).
    pub profile_id: Option<String>,
    /// Opt-in encrypted Password Vault enabled flag (default `false`).
    pub password_manager_enabled: bool,
    /// Optional explicit profile directory (`--user-data-dir <dir>`).
    ///
    /// When `None`, the shell resolves the OS default (`%LOCALAPPDATA%\HelixBrowser\Default`
    /// on Windows). Ignored for writes when `private_browsing` is `true`.
    pub user_data_dir: Option<PathBuf>,
    /// Start a clean new browser window session without restoring prior tabs (`--new-window`).
    pub new_window: bool,
    /// Enable native Helix Shields ad/tracker blocking and cosmetic filtering (default `true`).
    pub shields_enabled: bool,
    /// Extra local EasyList/hosts-format filter list files loaded into Helix Shields.
    pub shields_extra_lists: Vec<PathBuf>,
    /// Hosts initially allowlisted in Helix Shields (in-memory in `--private` mode).
    pub shields_allow_hosts: Vec<String>,
    /// Browser-level navigation security policy.
    pub security_policy: SchemePolicy,
}

impl Default for ServoShellConfig {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 760,
            scale_factor: 1.0,
            initial_urls: vec![String::from("helix://newtab")],
            headless: false,
            rendering_mode: RenderingMode::GpuNativeWindow,
            auto_close_after_ms: None,
            load_timeout_ms: 20_000,
            screenshot_path: None,
            metrics_json_path: None,
            enable_multiprocess: false,
            enable_sandbox: true,
            allow_unsandboxed_dev_only: false,
            lifecycle_test: false,
            probe_js: None,
            verbose: false,
            trace_resources: false,
            private_browsing: false,
            guest_mode: false,
            profile_id: None,
            password_manager_enabled: false,
            user_data_dir: None,
            new_window: false,
            shields_enabled: true,
            shields_extra_lists: Vec::new(),
            shields_allow_hosts: Vec::new(),
            security_policy: SchemePolicy::browser_default(),
        }
    }
}

/// Normalized page loading state reported by the engine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TabLoadStatus {
    /// Idle (initial, stopped, or internal page).
    #[default]
    Idle,
    /// Navigation started, headers not yet parsed.
    Started,
    /// `<head>` parsed; body/subresources still loading.
    HeadParsed,
    /// Document and subresources finished loading.
    Complete,
    /// Navigation blocked or failed with a human-readable reason.
    Failed(String),
}

impl TabLoadStatus {
    /// True while the tab is actively loading network content.
    pub const fn is_loading(&self) -> bool {
        matches!(self, Self::Started | Self::HeadParsed)
    }

    /// Short label for diagnostics and JSON reports.
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Started => "started",
            Self::HeadParsed => "head_parsed",
            Self::Complete => "complete",
            Self::Failed(_) => "failed",
        }
    }
}

/// A navigation request intercepted before Servo proceeds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServoNavigationRequest {
    /// Tab requesting the navigation.
    pub tab_id: ServoTabId,
    /// Raw URL string requested.
    pub url: String,
    /// True when initiated directly by user chrome input rather than page script.
    pub user_initiated: bool,
}

/// Decision produced by [`crate::HelixNavigationGate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavigationDecision {
    /// Allow the engine to proceed.
    Allow,
    /// Allow Helix to handle internally (`helix://newtab`).
    InternalPage,
    /// Reject the navigation with a descriptive security or validation reason.
    Deny(String),
}

/// Per-tab navigation and session-history snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServoNavigationState {
    /// Current URL string.
    pub url: String,
    /// Current document title (empty if not yet reported).
    pub title: String,
    /// Current load status.
    pub load_status: TabLoadStatus,
    /// True when navigating backward in history is possible.
    pub can_go_back: bool,
    /// True when navigating forward in history is possible.
    pub can_go_forward: bool,
    /// Session history URL entries reported for this tab.
    pub history_entries: Vec<String>,
    /// Active index within `history_entries`.
    pub history_index: usize,
    /// Most recent navigation or crash error, if any.
    pub last_error: Option<String>,
    /// True when displaying an internal Helix page (`helix://newtab`).
    pub is_internal_page: bool,
}

impl Default for ServoNavigationState {
    fn default() -> Self {
        Self {
            url: String::from("helix://newtab"),
            title: String::from("Th\u{1ebb} m\u{1edb}i"),
            load_status: TabLoadStatus::Idle,
            can_go_back: false,
            can_go_forward: false,
            history_entries: vec![String::from("helix://newtab")],
            history_index: 0,
            last_error: None,
            is_internal_page: true,
        }
    }
}

/// Explicit per-tab frame and compositor synchronization state.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum FrameLifecycleState {
    /// No active navigation or internal page.
    #[default]
    Idle,
    /// Navigation started; waiting for DOM load and display list updates.
    Navigating,
    /// Document `load` event completed.
    DomLoaded,
    /// Document settled; waiting for a committed engine frame for this generation.
    WaitingForPaint,
    /// At least one frame has been committed for the current navigation generation.
    FrameCommitted,
    /// A synchronized frame has been read back or presented for the current generation.
    Presented,
    /// Waiting for a synchronized frame timed out without a committed frame.
    TimedOut,
    /// Renderer pipeline crashed before presenting a valid frame.
    Crashed,
}

impl FrameLifecycleState {
    /// Short stable label for diagnostics, logs, and JSON summaries.
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Navigating => "navigating",
            Self::DomLoaded => "dom_loaded",
            Self::WaitingForPaint => "waiting_for_paint",
            Self::FrameCommitted => "frame_committed",
            Self::Presented => "presented",
            Self::TimedOut => "timed_out",
            Self::Crashed => "crashed",
        }
    }
}

/// Synchronized RGBA8 screenshot captured from the active tab for a specific navigation generation.
#[derive(Clone, Debug)]
pub struct CapturedScreenshot {
    /// Image width in physical pixels.
    pub width: u32,
    /// Image height in physical pixels.
    pub height: u32,
    /// Tightly packed top-down RGBA8 pixel buffer.
    pub rgba: Vec<u8>,
    /// Navigation generation matching this frame.
    pub navigation_generation: u64,
    /// Elapsed milliseconds spent waiting for compositor readiness and readback.
    pub capture_ms: u64,
    /// Capture mechanism (`"servo_take_screenshot"` or `"frame_ready_fallback"`).
    pub source: &'static str,
}

/// Helix-owned metadata for one browser tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServoTab {
    /// Unique tab identifier.
    pub id: ServoTabId,
    /// Independent navigation & history state.
    pub nav: ServoNavigationState,
    /// Explicit frame synchronization state for the current navigation.
    pub frame_state: FrameLifecycleState,
    /// Monotonic counter incremented on every navigation, reload, or history traversal.
    pub navigation_generation: u64,
    /// Navigation generation of the most recent `FrameReady` notification.
    pub frame_ready_generation: u64,
    /// Total committed `FrameReady` notifications observed on this tab.
    pub committed_frames: u64,
    /// True when the web content inside this tab has keyboard focus.
    pub focused: bool,
    /// True when this tab is the active visible tab.
    pub visible: bool,
    /// Elapsed milliseconds from tab creation to its first rendered frame, if any.
    pub first_render_ms: Option<u64>,
    /// Total number of crashes observed on this tab.
    pub crash_count: u32,
    /// True when this tab is an ephemeral private-browsing tab (excluded from history/session/closed stack).
    pub is_private: bool,
    /// True once the tab has been closed (prevents stale updates).
    pub destroyed: bool,
    /// True when Memory Saver discarded the tab's `WebView` to reclaim RAM (reloaded on click).
    pub discarded: bool,
    /// True when this tab is muted by the user (blocks audio output).
    pub muted: bool,
    /// True when this tab is currently playing audio/media.
    pub playing_audio: bool,
    /// True when this tab has dirty form input (prevents Memory Saver from discarding it).
    pub has_form_input: bool,
    /// Optional tab group identifier (`TabRegistry::groups`).
    pub group_id: Option<u64>,
    /// Saved vertical scroll position (CSS px) restored after a Memory Saver reload.
    pub saved_scroll_y_px: i32,
}

impl ServoTab {
    /// Creates a new tab starting at `initial_url`.
    pub fn new(id: ServoTabId, initial_url: &str) -> Self {
        Self::new_with_privacy(id, initial_url, false)
    }

    /// Creates a new private-browsing tab starting at `initial_url`.
    pub fn new_private(id: ServoTabId, initial_url: &str) -> Self {
        Self::new_with_privacy(id, initial_url, true)
    }

    fn new_with_privacy(id: ServoTabId, initial_url: &str, is_private: bool) -> Self {
        let internal_kind = crate::diagnostics_page::InternalPageKind::from_url(initial_url);
        let is_internal = internal_kind.is_some();
        let nav = ServoNavigationState {
            url: initial_url.to_owned(),
            title: match internal_kind {
                Some(crate::diagnostics_page::InternalPageKind::NewTab) => {
                    String::from("Th\u{1ebb} m\u{1edb}i")
                }
                Some(kind) => String::from(kind.title()),
                None => String::new(),
            },
            load_status: TabLoadStatus::Idle,
            can_go_back: false,
            can_go_forward: false,
            history_entries: vec![initial_url.to_owned()],
            history_index: 0,
            last_error: None,
            is_internal_page: is_internal,
        };
        Self {
            id,
            nav,
            frame_state: FrameLifecycleState::Idle,
            navigation_generation: 0,
            frame_ready_generation: 0,
            committed_frames: 0,
            focused: false,
            visible: false,
            first_render_ms: None,
            crash_count: 0,
            is_private,
            destroyed: false,
            discarded: false,
            muted: false,
            playing_audio: false,
            has_form_input: false,
            group_id: None,
            saved_scroll_y_px: 0,
        }
    }
}

/// Normalized events emitted from the Servo backend to the Helix shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServoTabEvent {
    /// URL updated for `tab_id`.
    UrlChanged {
        /// Affected tab.
        tab_id: ServoTabId,
        /// New URL string.
        url: String,
    },
    /// Page title updated for `tab_id`.
    TitleChanged {
        /// Affected tab.
        tab_id: ServoTabId,
        /// New title (`None` when page clears title).
        title: Option<String>,
    },
    /// Load lifecycle state changed.
    LoadStatusChanged {
        /// Affected tab.
        tab_id: ServoTabId,
        /// New load status.
        status: TabLoadStatus,
    },
    /// Session history list updated.
    HistoryChanged {
        /// Affected tab.
        tab_id: ServoTabId,
        /// Full URL history list.
        entries: Vec<String>,
        /// Active history index.
        current: usize,
    },
    /// Engine produced a new frame ready for readback/present.
    FrameReady {
        /// Affected tab.
        tab_id: ServoTabId,
    },
    /// Navigation was denied by [`crate::HelixNavigationGate`].
    NavigationDenied {
        /// Affected tab.
        tab_id: ServoTabId,
        /// Denied URL.
        url: String,
        /// Denial reason.
        reason: String,
    },
    /// Page requested opening a new tab (e.g., `window.open`).
    NewTabRequested {
        /// Originating tab.
        parent_tab_id: ServoTabId,
        /// Target URL if provided.
        url: Option<String>,
    },
    /// Page requested closing itself (`window.close`).
    Closed {
        /// Affected tab.
        tab_id: ServoTabId,
    },
    /// Renderer pipeline crashed in `tab_id`.
    Crashed {
        /// Affected tab.
        tab_id: ServoTabId,
        /// Crash reason string.
        reason: String,
    },
    /// Console API message logged by page script.
    ConsoleMessage {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Console level label (`log`, `warn`, `error`, etc.).
        level: String,
        /// Message body.
        message: String,
    },
    /// Subresource request blocked by Helix Shields.
    ShieldsBlocked {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Blocked resource URL.
        url: String,
        /// Normalized resource type label (`script`, `image`, `fetch`, etc.).
        resource_type: String,
        /// Matching filter rule text, when provided by the engine.
        rule: Option<String>,
    },
    /// File download requested (fallback when streaming download is unavailable).
    DownloadUnsupported {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Target URL.
        url: String,
    },
    /// Resource request telemetry emitted for the DevTools Network panel.
    NetworkEvent {
        /// Originating tab.
        tab_id: ServoTabId,
        /// HTTP method (`GET`, `POST`, etc.).
        method: String,
        /// Requested URL.
        url: String,
        /// Normalized resource type label.
        resource_type: String,
        /// True when cancelled by Helix Shields.
        blocked: bool,
        /// Matching filter rule text when blocked.
        rule: Option<String>,
        /// Relative launch timestamp in milliseconds.
        timestamp_ms: u64,
    },
    /// Page entered or exited HTML Fullscreen API state.
    FullscreenChanged {
        /// Originating tab.
        tab_id: ServoTabId,
        /// True when page entered fullscreen.
        is_fullscreen: bool,
    },
    /// Servo requested showing or hiding the platform IME for a focused editable element.
    ImeControlChanged {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Target caret rectangle `(x, y, width, height)` in device pixels, or `None` when hidden.
        rect: Option<(i32, i32, i32, i32)>,
    },
    /// Hover status text (typically link URL) changed on a tab.
    HoverUrlChanged {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Target URL or status string, or `None` when pointer left the link.
        url: Option<String>,
    },
    /// Tab animation state changed (used to drive event-loop wake cadence).
    AnimatingChanged {
        /// Originating tab.
        tab_id: ServoTabId,
        /// True while CSS/JS/RAF animations are active in this tab.
        animating: bool,
    },
    /// Authenticated loopback Servo DevTools server started.
    DevToolsServerStarted {
        /// Loopback listening port (`127.0.0.1:<port>`).
        port: u16,
    },
    /// Servo requested showing a web content context menu.
    ContextMenuRequested {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Correlation key for `hide_embedder_control` / response.
        control_key: u64,
        /// Anchor `(x, y)` in device pixels relative to web content.
        pos_phys: (i32, i32),
        /// True when target is inside an `<a>` link.
        is_link: bool,
        /// Link URL when `is_link` is true.
        link_url: Option<String>,
        /// True when target is an `<img>`.
        is_image: bool,
        /// Image URL when `is_image` is true.
        image_url: Option<String>,
        /// True when target is editable text.
        is_editable: bool,
        /// True when target has active text selection.
        has_selection: bool,
    },
    /// Servo requested showing a `<select>` dropdown popup.
    SelectRequested {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Correlation key for response.
        control_key: u64,
        /// Element rect `(x, y, w, h)` in device pixels relative to web content.
        rect_phys: (i32, i32, i32, i32),
        /// Flattened `<optgroup>` / `<option>` rows `(option_id, label, is_disabled, indented, selected)`.
        rows: Vec<(Option<usize>, String, bool, bool, bool)>,
    },
    /// Servo requested showing a JS `alert()`, `confirm()`, or `prompt()` dialog.
    SimpleDialogRequested {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Correlation key for response.
        control_key: u64,
        /// Dialog kind: `0=alert`, `1=confirm`, `2=prompt`.
        kind: u8,
        /// Requesting page origin (displayed prominently for anti-spoofing).
        origin: String,
        /// Message text from web script.
        message: String,
        /// Default value for `prompt()`.
        default_value: String,
    },
    /// Servo requested opening a native OS file picker (`<input type="file">`).
    FilePickerRequested {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Correlation key for response.
        control_key: u64,
        /// Whether multiple files may be picked.
        multiple: bool,
        /// Whether directory selection was requested.
        select_directory: bool,
        /// Allowed file extensions (without leading dot).
        extensions: Vec<String>,
    },
    /// Servo requested showing a `<input type="color">` picker.
    ColorPickerRequested {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Correlation key for response.
        control_key: u64,
        /// Element rect `(x, y, w, h)` in device pixels relative to web content.
        rect_phys: (i32, i32, i32, i32),
        /// Initial RGB color.
        rgb: (u8, u8, u8),
    },
    /// Servo requested showing an HTML `title` tooltip.
    TooltipChanged {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Tooltip text (`None` when dismissed).
        text: Option<String>,
    },
    /// Servo dismissed a previously opened non-IME embedder control.
    EmbedderControlHidden {
        /// Originating tab.
        tab_id: ServoTabId,
        /// Correlation key matching the control that was closed.
        control_key: u64,
    },
}

/// Error returned by `helix-servo-shell` APIs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServoShellError {
    /// Compiled without the `servo-engine` Cargo feature.
    EngineNotCompiled(String),
    /// URL failed parsing.
    InvalidUrl(String),
    /// Navigation rejected by Helix security policy.
    PolicyDenied(String),
    /// Referenced tab does not exist or has already been destroyed.
    TabNotFound(ServoTabId),
    /// Window or rendering-context initialization failure.
    WindowInit(String),
    /// Rendering or presentation failure.
    Render(String),
    /// Operation timed out waiting for page load.
    Timeout(String),
    /// Filesystem I/O failure (e.g., saving screenshot or metrics JSON).
    Io(String),
}

impl fmt::Display for ServoShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EngineNotCompiled(m) => write!(f, "servo-engine unavailable: {m}"),
            Self::InvalidUrl(m) => write!(f, "invalid URL: {m}"),
            Self::PolicyDenied(m) => write!(f, "navigation denied by policy: {m}"),
            Self::TabNotFound(id) => write!(f, "tab not found or destroyed: {id}"),
            Self::WindowInit(m) => write!(f, "window/context init failed: {m}"),
            Self::Render(m) => write!(f, "render error: {m}"),
            Self::Timeout(m) => write!(f, "timeout: {m}"),
            Self::Io(m) => write!(f, "I/O error: {m}"),
        }
    }
}

impl std::error::Error for ServoShellError {}

/// Per-tab summary emitted at the end of a shell run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabRunSummary {
    /// Tab identifier.
    pub id: ServoTabId,
    /// Final URL.
    pub url: String,
    /// Final page title.
    pub title: String,
    /// Final load status label.
    pub status: String,
    /// Final frame synchronization state label.
    pub frame_state: String,
    /// Final navigation generation counter.
    pub navigation_generation: u64,
    /// Total committed `FrameReady` notifications observed.
    pub committed_frames: u64,
    /// Can navigate back.
    pub can_go_back: bool,
    /// Can navigate forward.
    pub can_go_forward: bool,
    /// Total history entries.
    pub history_len: usize,
    /// Time to first render in milliseconds, if captured.
    pub first_render_ms: Option<u64>,
    /// Last error, if any.
    pub last_error: Option<String>,
}

/// Summary report returned when a Helix Servo window or headless run completes.
#[derive(Clone, Debug)]
pub struct ShellRunReport {
    /// Final snapshots for all open tabs.
    pub tabs: Vec<TabRunSummary>,
    /// Total initialization latency in milliseconds.
    pub init_ms: f64,
    /// Total wall-clock run duration in milliseconds.
    pub elapsed_ms: f64,
    /// Total frames presented (or painted in headless mode).
    pub frames_presented: u64,
    /// Resource & memory observability snapshot.
    pub metrics: ShellMetricsSnapshot,
    /// Saved screenshot path, if requested and succeeded.
    pub screenshot_saved: Option<PathBuf>,
    /// Saved metrics JSON path, if requested and succeeded.
    pub metrics_json_saved: Option<PathBuf>,
    /// Captured console messages across tabs.
    pub console_lines: Vec<String>,
    /// Denied navigation messages.
    pub denied_navigations: Vec<String>,
    /// JSON-serialized Helix Shields telemetry snapshot emitted on exit when `servo-engine` is enabled.
    pub shields_stats_json: Option<String>,
}

/// Parsed command-line action for the `helix-servo` executable.
#[derive(Clone, Debug)]
pub enum CliAction {
    /// Print CLI usage help and exit with status `0`.
    Help,
    /// Print version and `servo-engine` status and exit with status `0`.
    Version,
    /// Run the isolated media utility subprocess entry point.
    MediaProcess {
        /// Named pipe endpoint passed by the broker.
        pipe_name: String,
        /// Hex-encoded session authentication token.
        token_hex: String,
    },
    /// Probe live Windows Media Foundation codec capabilities.
    ProbeMedia,
    /// Run the Servo multiprocess content subprocess entry point.
    ContentProcess {
        /// IPC bootstrap token passed by the constellation.
        token: String,
    },
    /// Launch a browser window or headless shell session.
    Run(Box<ServoShellConfig>),
}

/// Formats the `--version` / `-V` output string for `helix-servo`.
pub fn format_version_text() -> String {
    format!(
        "helix-servo {} (servo-engine={})",
        env!("CARGO_PKG_VERSION"),
        crate::window::is_servo_engine_compiled()
    )
}

/// Formats the `--help` / `-h` usage text covering all Phase 16 CLI flags.
pub fn format_help_text() -> String {
    format!(
        "{}\n\
         Usage: helix-servo [url] [--tab <url>]... [--new-tab [url]]... [--new-window]\n\
         \x20      [--user-data-dir <dir>] [--profile <id>] [--guest] [--private] [--headless] [--cpu-render]\n\
         \x20      [--multiprocess|-M] [--no-sandbox-dev-only] [--width|-w W] [--height H]\n\
         \x20      [--auto-close-ms MS] [--timeout-ms MS] [--screenshot|-o <file.png>]\n\
         \x20      [--metrics-json <file.json>] [--allow-file-root <dir>]\n\
         \x20      [--lifecycle-test] [--trace-resources] [--verbose] [--probe-js <expr>]\n\
         \x20      [--disable-shields] [--shields-list <path>] [--shields-allow <host>]\n\
         \x20      [--probe-media] [--version|-V] [--help|-h]\n\
         Internal process entry points:\n\
         \x20      --media-process <pipe> <token_hex>\n\
         \x20      --content-process <token>",
        format_version_text()
    )
}

fn next_flag_value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("Missing value for {flag}"))
}

fn parse_positive_u32(val: &str, flag: &str) -> Result<u32, String> {
    let parsed = val
        .parse::<u32>()
        .map_err(|_| format!("Invalid {flag}: {val}"))?;
    if parsed == 0 {
        return Err(format!("Invalid {flag}: 0 (must be >= 1)"));
    }
    Ok(parsed)
}

/// Parses `helix-servo` CLI arguments (excluding `argv[0]`) into a [`CliAction`].
///
/// Leaves `ServoShellConfig::initial_urls` empty when no positional URL, `--tab`,
/// or `--new-tab` flag is provided so interactive launches can restore the previous
/// session unless `--new-window` or `--private` is set.
///
/// # Errors
/// Returns a human-readable message describing any missing value, invalid number,
/// or unrecognized flag.
#[allow(clippy::too_many_lines)]
pub fn parse_cli_args(args: &[String]) -> Result<CliAction, String> {
    if let Some(pos) = args.iter().position(|a| a == "--media-process") {
        let (Some(pipe_name), Some(token_hex)) = (args.get(pos + 1), args.get(pos + 2)) else {
            return Err(String::from(
                "Usage: helix-servo --media-process <pipe> <token_hex>",
            ));
        };
        return Ok(CliAction::MediaProcess {
            pipe_name: pipe_name.clone(),
            token_hex: token_hex.clone(),
        });
    }
    if args.iter().any(|a| a == "--probe-media") {
        return Ok(CliAction::ProbeMedia);
    }
    if let Some(pos) = args.iter().position(|a| a == "--content-process") {
        let Some(token) = args.get(pos + 1) else {
            return Err(String::from("Missing IPC token for --content-process"));
        };
        return Ok(CliAction::ContentProcess {
            token: token.clone(),
        });
    }

    let mut cfg = ServoShellConfig::default();
    let mut tabs: Vec<String> = Vec::new();
    let mut end_of_flags = false;
    let mut i = 0_usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if end_of_flags {
            tabs.push(arg.to_owned());
            i += 1;
            continue;
        }
        if arg == "--" {
            end_of_flags = true;
            i += 1;
            continue;
        }
        if let Some(dir) = arg.strip_prefix("--user-data-dir=") {
            if dir.trim().is_empty() {
                return Err(String::from("Empty value for --user-data-dir"));
            }
            cfg.user_data_dir = Some(PathBuf::from(dir));
            i += 1;
            continue;
        }
        if let Some(path) = arg.strip_prefix("--shields-list=") {
            if path.trim().is_empty() {
                return Err(String::from("Empty value for --shields-list"));
            }
            cfg.shields_extra_lists.push(PathBuf::from(path));
            i += 1;
            continue;
        }
        if let Some(host) = arg.strip_prefix("--shields-allow=") {
            if host.trim().is_empty() {
                return Err(String::from("Empty value for --shields-allow"));
            }
            cfg.shields_allow_hosts.push(host.to_owned());
            i += 1;
            continue;
        }
        if let Some(pid) = arg.strip_prefix("--profile=") {
            if pid.trim().is_empty() {
                return Err(String::from("Empty value for --profile"));
            }
            cfg.profile_id = Some(pid.trim().to_owned());
            i += 1;
            continue;
        }
        match arg {
            "--help" | "-h" => return Ok(CliAction::Help),
            "--version" | "-V" => return Ok(CliAction::Version),
            "--tab" => {
                let v = next_flag_value(args, &mut i, "--tab")?;
                tabs.push(v.to_owned());
            }
            "--new-tab" => match args.get(i + 1) {
                Some(next) if !next.starts_with('-') && !next.is_empty() => {
                    i += 1;
                    tabs.push(next.clone());
                }
                _ => tabs.push(String::from(crate::chrome::NEW_TAB_URL)),
            },
            "--new-window" => cfg.new_window = true,
            "--user-data-dir" => {
                let v = next_flag_value(args, &mut i, "--user-data-dir")?;
                if v.trim().is_empty() {
                    return Err(String::from("Empty value for --user-data-dir"));
                }
                cfg.user_data_dir = Some(PathBuf::from(v));
            }
            "--headless" => {
                cfg.headless = true;
                cfg.rendering_mode = RenderingMode::CpuSoftware;
            }
            "--cpu-render" => cfg.rendering_mode = RenderingMode::CpuSoftware,
            "--private" => cfg.private_browsing = true,
            "--guest" => {
                cfg.guest_mode = true;
                cfg.private_browsing = true;
            }
            "--profile" => {
                let v = next_flag_value(args, &mut i, "--profile")?;
                if v.trim().is_empty() {
                    return Err(String::from("Empty value for --profile"));
                }
                cfg.profile_id = Some(v.trim().to_owned());
            }
            "--disable-shields" => cfg.shields_enabled = false,
            "--shields-list" => {
                let v = next_flag_value(args, &mut i, "--shields-list")?;
                if v.trim().is_empty() {
                    return Err(String::from("Empty value for --shields-list"));
                }
                cfg.shields_extra_lists.push(PathBuf::from(v));
            }
            "--shields-allow" => {
                let v = next_flag_value(args, &mut i, "--shields-allow")?;
                if v.trim().is_empty() {
                    return Err(String::from("Empty value for --shields-allow"));
                }
                cfg.shields_allow_hosts.push(v.to_owned());
            }
            "--lifecycle-test" => cfg.lifecycle_test = true,
            "--verbose" => cfg.verbose = true,
            "--trace-resources" => cfg.trace_resources = true,
            "--probe-js" => {
                let v = next_flag_value(args, &mut i, "--probe-js")?;
                cfg.probe_js = Some(v.to_owned());
            }
            "--multiprocess" | "-M" => cfg.enable_multiprocess = true,
            "--no-sandbox-dev-only" => {
                cfg.enable_sandbox = false;
                cfg.allow_unsandboxed_dev_only = true;
            }
            "--width" | "-w" => {
                let v = next_flag_value(args, &mut i, "--width")?;
                cfg.width = parse_positive_u32(v, "--width")?;
            }
            "--height" => {
                let v = next_flag_value(args, &mut i, "--height")?;
                cfg.height = parse_positive_u32(v, "--height")?;
            }
            "--auto-close-ms" => {
                let v = next_flag_value(args, &mut i, "--auto-close-ms")?;
                let n = v
                    .parse::<u64>()
                    .map_err(|_| format!("Invalid --auto-close-ms: {v}"))?;
                cfg.auto_close_after_ms = Some(n);
            }
            "--timeout-ms" => {
                let v = next_flag_value(args, &mut i, "--timeout-ms")?;
                let n = v
                    .parse::<u64>()
                    .map_err(|_| format!("Invalid --timeout-ms: {v}"))?;
                cfg.load_timeout_ms = n;
            }
            "--screenshot" | "--output" | "-o" => {
                let v = next_flag_value(args, &mut i, "--screenshot")?;
                cfg.screenshot_path = Some(PathBuf::from(v));
            }
            "--metrics-json" => {
                let v = next_flag_value(args, &mut i, "--metrics-json")?;
                cfg.metrics_json_path = Some(PathBuf::from(v));
            }
            "--allow-file-root" => {
                let v = next_flag_value(args, &mut i, "--allow-file-root")?;
                let mut policy = SchemePolicy::browser_default();
                policy.file_access = helix_network::FileAccessPolicy::allow_directory(v);
                cfg.security_policy = policy;
            }
            other if !other.starts_with('-') => tabs.push(other.to_owned()),
            other => return Err(format!("Unknown argument: {other}")),
        }
        i += 1;
    }

    cfg.initial_urls = tabs;
    Ok(CliAction::Run(Box::new(cfg)))
}

/// Computes the canonical single-instance IPC key shared by `main.rs` forwarding
/// and `window.rs` server binding.
///
/// Keying off `(root_dir, profile_id)` (defaulting `None`/blank to `"default"`)
/// guarantees both launch stages derive the exact same Named Pipe name even before
/// `profiles.tsv` exists on disk, while keeping distinct `--profile <id>` sessions isolated.
pub fn single_instance_key(root_dir: &std::path::Path, profile_id: Option<&str>) -> String {
    let id = profile_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");
    helix_sandbox::single_instance::profile_instance_key(&root_dir.join("profiles").join(id))
}
