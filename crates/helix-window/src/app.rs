//! `winit 0.30` interactive browser application running under `ControlFlow::Wait`.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use helix_gpu::{ActiveBackend, AdapterPreference, PresentModePreference, RenderBackendChoice};
use helix_network::SchemePolicy;
use helix_paint::{decode_png, encode_png, PaintLimits};
use helix_runtime::{
    BrowserRuntime, CursorHint, InputEvent, ResizeEdge, RuntimeLimits, WindowCommand,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{CursorIcon, Icon, ResizeDirection, Window, WindowId};

const HELIX_WINDOW_ICON_PNG: &[u8] = include_bytes!("../../../assets/logo/helix-icon-64.png");

fn load_window_icon() -> Option<Icon> {
    let buf = decode_png(HELIX_WINDOW_ICON_PNG, PaintLimits::default()).ok()?;
    Icon::from_rgba(buf.data().to_vec(), buf.width(), buf.height()).ok()
}

use crate::input_map::{map_key, map_modifiers, map_mouse_button, map_scroll_delta};
use crate::presenter::{PresentOutcome, WindowPresenter};

/// Custom user events waking the `ControlFlow::Wait` event loop.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WakeEvent {
    /// Background network worker pushed one or more `FetchEvent`s.
    NetworkReady,
    /// Optional automated smoke-test timer fired.
    AutoClose,
}

/// Configuration for launching an interactive Helix browser window.
#[derive(Clone, Debug)]
pub struct BrowserWindowConfig {
    /// Initial URL loaded on startup (e.g. `"about:blank"` or `"http://127.0.0.1:8080/"`).
    pub initial_url: String,
    /// Requested rendering backend (`Auto`, `Gpu`, or `Cpu`).
    pub backend: RenderBackendChoice,
    /// Adapter preference when using GPU backend.
    pub adapter: AdapterPreference,
    /// Swapchain pacing mode when using GPU backend.
    pub present_mode: PresentModePreference,
    /// Initial logical window width.
    pub width: u32,
    /// Initial logical window height.
    pub height: u32,
    /// Security scheme and `file://` sandbox policy.
    pub policy: SchemePolicy,
    /// Aggregated runtime/network/paint resource limits.
    pub limits: RuntimeLimits,
    /// Optional PNG path where the first loaded frame is captured.
    pub screenshot_path: Option<PathBuf>,
    /// Optional timeout in milliseconds after which the window exits cleanly.
    pub auto_close_after_ms: Option<u64>,
    /// Print JavaScript console logs and diagnostics to stderr (`--js-debug`).
    pub js_debug: bool,
}

impl Default for BrowserWindowConfig {
    fn default() -> Self {
        Self {
            initial_url: String::from("helix://newtab"),
            backend: RenderBackendChoice::Auto,
            adapter: AdapterPreference::Auto,
            present_mode: PresentModePreference::Vsync,
            width: 1280,
            height: 760,
            policy: SchemePolicy::browser_default(),
            limits: RuntimeLimits::default(),
            screenshot_path: None,
            auto_close_after_ms: None,
            js_debug: false,
        }
    }
}

/// Telemetry returned when the interactive browser window exits cleanly.
#[derive(Clone, Debug)]
pub struct WindowRunReport {
    /// Backend that actually presented frames (`Gpu` or `Cpu`).
    pub active_backend: Option<ActiveBackend>,
    /// GPU adapter name if running on GPU backend.
    pub adapter_name: Option<String>,
    /// Surface format label if available.
    pub surface_format: Option<String>,
    /// Fallback reason if `Auto` fell back from GPU to CPU.
    pub fallback_reason: Option<String>,
    /// Total frames presented.
    pub frames_presented: u64,
    /// Total window initialization time in milliseconds.
    pub init_ms: f64,
    /// Time from launch to first presented frame in milliseconds.
    pub time_to_first_frame_ms: Option<f64>,
    /// Final active URL.
    pub final_url: String,
    /// Final window title.
    pub final_title: String,
    /// Screenshot path written, if any.
    pub screenshot_saved: Option<PathBuf>,
    /// JavaScript console lines captured during the session.
    pub js_console_lines: Vec<String>,
    /// JavaScript diagnostics captured during the session.
    pub js_diagnostic_lines: Vec<String>,
}

struct HelixWindowApp {
    config: BrowserWindowConfig,
    runtime: BrowserRuntime,
    /// Declared BEFORE `window` so GPU/softbuffer surfaces ALWAYS drop before `Arc<Window>`.
    presenter: Option<WindowPresenter>,
    window: Option<Arc<Window>>,
    proxy: EventLoopProxy<WakeEvent>,
    launch_start: Instant,
    init_ms: f64,
    first_frame_ms: Option<f64>,
    frames_presented: u64,
    last_title: String,
    fallback_reason: Option<String>,
    screenshot_saved: Option<PathBuf>,
    last_frame: Option<helix_runtime::CompositeFrame>,
    modifiers: winit::keyboard::ModifiersState,
    cursor_phys: (f64, f64),
    last_cursor_hint: CursorHint,
    init_error: Option<String>,
    timer_spawned: bool,
}

impl HelixWindowApp {
    fn edge_at_cursor(&self) -> Option<ResizeEdge> {
        let win = self.window.as_ref()?;
        if win.is_maximized() {
            return None;
        }
        let size = win.inner_size();
        let width = f64::from(size.width);
        let height = f64::from(size.height);
        let (px, py) = self.cursor_phys;
        let border = 6.0 * win.scale_factor();
        let left = px <= border;
        let right = px >= width - border;
        let top = py <= border;
        let bottom = py >= height - border;
        match (left, right, top, bottom) {
            (true, _, true, _) => Some(ResizeEdge::NorthWest),
            (_, true, true, _) => Some(ResizeEdge::NorthEast),
            (true, _, _, true) => Some(ResizeEdge::SouthWest),
            (_, true, _, true) => Some(ResizeEdge::SouthEast),
            (true, _, _, _) => Some(ResizeEdge::West),
            (_, true, _, _) => Some(ResizeEdge::East),
            (_, _, true, _) => Some(ResizeEdge::North),
            (_, _, _, true) => Some(ResizeEdge::South),
            _ => None,
        }
    }

    fn apply_window_command(&mut self, event_loop: &ActiveEventLoop, cmd: WindowCommand) {
        let Some(ref win) = self.window else {
            return;
        };
        match cmd {
            WindowCommand::Minimize => win.set_minimized(true),
            WindowCommand::ToggleMaximize => {
                let next = !win.is_maximized();
                win.set_maximized(next);
                self.runtime.chrome.is_maximized = next;
                self.runtime
                    .scheduler
                    .invalidate(helix_runtime::FrameUpdateKind::CompositeOnly);
            }
            WindowCommand::Close => event_loop.exit(),
            WindowCommand::StartDrag => {
                let _ = win.drag_window();
            }
            WindowCommand::StartResize(edge) => {
                let dir = match edge {
                    ResizeEdge::North => ResizeDirection::North,
                    ResizeEdge::South => ResizeDirection::South,
                    ResizeEdge::West => ResizeDirection::West,
                    ResizeEdge::East => ResizeDirection::East,
                    ResizeEdge::NorthWest => ResizeDirection::NorthWest,
                    ResizeEdge::NorthEast => ResizeDirection::NorthEast,
                    ResizeEdge::SouthWest => ResizeDirection::SouthWest,
                    ResizeEdge::SouthEast => ResizeDirection::SouthEast,
                };
                let _ = win.drag_resize_window(dir);
            }
        }
    }

    fn sync_cursor_icon(&mut self) {
        let hint = match self.edge_at_cursor() {
            Some(ResizeEdge::North | ResizeEdge::South) => CursorHint::ResizeNS,
            Some(ResizeEdge::West | ResizeEdge::East) => CursorHint::ResizeEW,
            Some(ResizeEdge::NorthEast | ResizeEdge::SouthWest) => CursorHint::ResizeNESW,
            Some(ResizeEdge::NorthWest | ResizeEdge::SouthEast) => CursorHint::ResizeNWSE,
            None => self.runtime.cursor_hint(),
        };
        if hint != self.last_cursor_hint {
            self.last_cursor_hint = hint;
            if let Some(ref win) = self.window {
                let icon = match hint {
                    CursorHint::Default => CursorIcon::Default,
                    CursorHint::Pointer => CursorIcon::Pointer,
                    CursorHint::Text => CursorIcon::Text,
                    CursorHint::ResizeNS => CursorIcon::NsResize,
                    CursorHint::ResizeEW => CursorIcon::EwResize,
                    CursorHint::ResizeNESW => CursorIcon::NeswResize,
                    CursorHint::ResizeNWSE => CursorIcon::NwseResize,
                };
                win.set_cursor(icon);
            }
        }
    }
    fn save_screenshot_if_ready(&mut self, force: bool) {
        let Some(path) = self.config.screenshot_path.clone() else {
            return;
        };
        if self.screenshot_saved.is_some() {
            return;
        }
        let is_loading = self.runtime.chrome.is_loading;
        if !force && is_loading {
            return;
        }
        let (Some(ref mut presenter), Some(ref frame)) = (&mut self.presenter, &self.last_frame)
        else {
            return;
        };
        if let Ok(buf) = presenter.render_screenshot(
            frame,
            self.runtime.text_shaper(),
            self.runtime.limits().paint,
        ) {
            if let Ok(png) = encode_png(&buf) {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::write(&path, png).is_ok() {
                    self.screenshot_saved = Some(path);
                }
            }
        }
    }

    fn spawn_auto_close_if_needed(&mut self) {
        if self.timer_spawned {
            return;
        }
        if let Some(ms) = self.config.auto_close_after_ms {
            self.timer_spawned = true;
            let p = self.proxy.clone();
            let _ = thread::Builder::new()
                .name(String::from("helix-autoclose"))
                .spawn(move || {
                    thread::sleep(Duration::from_millis(ms));
                    let _ = p.send_event(WakeEvent::AutoClose);
                });
        }
    }
}

impl ApplicationHandler<WakeEvent> for HelixWindowApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_decorations(false)
            .with_title("Helix Browser")
            .with_inner_size(LogicalSize::new(self.config.width, self.config.height));
        if let Some(icon) = load_window_icon() {
            #[cfg(target_os = "windows")]
            {
                use winit::platform::windows::WindowAttributesExtWindows;
                attrs = attrs.with_taskbar_icon(Some(icon.clone()));
            }
            attrs = attrs.with_window_icon(Some(icon));
        }
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                self.init_error = Some(format!("window creation failed: {err}"));
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        let scale = window.scale_factor();
        self.runtime.set_scale_factor(scale);
        self.runtime.resize(size.width, size.height);

        match WindowPresenter::create(
            self.config.backend,
            self.config.adapter,
            self.config.present_mode,
            &window,
            size.width,
            size.height,
        ) {
            Ok((presenter, fallback)) => {
                self.fallback_reason = fallback;
                self.presenter = Some(presenter);
            }
            Err(err) => {
                self.init_error = Some(err);
                event_loop.exit();
                return;
            }
        }

        self.init_ms = self.launch_start.elapsed().as_secs_f64() * 1000.0;
        let _ = self.runtime.navigate(&self.config.initial_url);
        window.request_redraw();
        self.window = Some(window);
        self.spawn_auto_close_if_needed();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: WakeEvent) {
        match event {
            WakeEvent::NetworkReady => {
                self.runtime.poll_events();
                if self.runtime.scheduler.needs_redraw() {
                    if let Some(ref w) = self.window {
                        w.request_redraw();
                    }
                }
            }
            WakeEvent::AutoClose => {
                self.runtime.poll_events();
                if let Some(frame) = self.runtime.prepare_composite_frame() {
                    self.last_frame = Some(frame);
                }
                self.save_screenshot_if_ready(true);
                event_loop.exit();
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Resized(new_size) => {
                self.runtime.resize(new_size.width, new_size.height);
                if let Some(ref mut p) = self.presenter {
                    let _ = p.resize(new_size.width, new_size.height);
                }
                if let Some(ref w) = self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.runtime.set_scale_factor(scale_factor);
                if let Some(ref w) = self.window {
                    let s = w.inner_size();
                    self.runtime.resize(s.width, s.height);
                    if let Some(ref mut p) = self.presenter {
                        let _ = p.resize(s.width, s.height);
                    }
                    w.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_phys = (position.x, position.y);
                self.runtime.handle_input(&InputEvent::PointerMove {
                    x: position.x,
                    y: position.y,
                });
                self.sync_cursor_icon();
            }
            WindowEvent::CursorLeft { .. } => {
                self.runtime.handle_input(&InputEvent::PointerLeave);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let mapped = map_mouse_button(button);
                if state == ElementState::Pressed && mapped == helix_runtime::MouseButton::Left {
                    if let Some(edge) = self.edge_at_cursor() {
                        self.apply_window_command(event_loop, WindowCommand::StartResize(edge));
                        return;
                    }
                }
                let ev = match state {
                    ElementState::Pressed => InputEvent::PointerDown {
                        button: mapped,
                        x: self.cursor_phys.0,
                        y: self.cursor_phys.1,
                    },
                    ElementState::Released => InputEvent::PointerUp {
                        button: mapped,
                        x: self.cursor_phys.0,
                        y: self.cursor_phys.1,
                    },
                };
                self.runtime.handle_input(&ev);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.runtime
                    .handle_input(&InputEvent::Wheel(map_scroll_delta(delta)));
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
                self.runtime
                    .handle_input(&InputEvent::ModifiersChanged(map_modifiers(self.modifiers)));
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let mods = map_modifiers(self.modifiers);
                let key = map_key(&event.logical_key);
                match event.state {
                    ElementState::Pressed => {
                        let text = event.text.as_ref().map(ToString::to_string);
                        self.runtime.handle_input(&InputEvent::KeyDown {
                            key,
                            text,
                            modifiers: mods,
                        });
                    }
                    ElementState::Released => {
                        self.runtime.handle_input(&InputEvent::KeyUp {
                            key,
                            modifiers: mods,
                        });
                    }
                }
            }
            WindowEvent::Focused(focused) => {
                self.runtime
                    .handle_input(&InputEvent::FocusChanged(focused));
            }
            WindowEvent::RedrawRequested => {
                self.runtime.poll_events();
                if let Some(frame) = self.runtime.prepare_composite_frame() {
                    if frame.window_title != self.last_title {
                        self.last_title.clone_from(&frame.window_title);
                        if let Some(ref w) = self.window {
                            w.set_title(&self.last_title);
                        }
                    }
                    if let Some(ref mut p) = self.presenter {
                        match p.present(
                            &frame,
                            self.runtime.text_shaper(),
                            self.runtime.limits().paint,
                        ) {
                            Ok(PresentOutcome::Presented) => {
                                self.frames_presented += 1;
                                if self.first_frame_ms.is_none() {
                                    self.first_frame_ms =
                                        Some(self.launch_start.elapsed().as_secs_f64() * 1000.0);
                                }
                            }
                            Ok(PresentOutcome::NeedsRedraw) => {
                                self.frames_presented += 1;
                                if let Some(ref w) = self.window {
                                    w.request_redraw();
                                }
                            }
                            Ok(PresentOutcome::Skipped) => {}
                            Err(err) => {
                                self.init_error = Some(format!("present error: {err}"));
                                event_loop.exit();
                                return;
                            }
                        }
                    }
                    self.last_frame = Some(frame);
                    self.save_screenshot_if_ready(false);
                }
            }
            _ => {}
        }

        if let Some(cmd) = self.runtime.take_window_command() {
            self.apply_window_command(event_loop, cmd);
        }

        if self.runtime.scheduler.needs_redraw() {
            if let Some(ref w) = self.window {
                w.request_redraw();
            }
        }
    }

    fn new_events(&mut self, _event_loop: &ActiveEventLoop, _cause: winit::event::StartCause) {
        let ran = self.runtime.poll_timers();
        if ran > 0 && self.runtime.scheduler.needs_redraw() {
            if let Some(ref w) = self.window {
                w.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(deadline) = self.runtime.next_timer_deadline() {
            event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

/// Launches the interactive Helix browser window and blocks until the user closes it
/// (or `config.auto_close_after_ms` triggers).
///
/// # Errors
/// Returns a descriptive error string if event-loop, window, GPU, or runtime setup fails.
pub fn run_browser_window(config: BrowserWindowConfig) -> Result<WindowRunReport, String> {
    let launch_start = Instant::now();
    let event_loop = EventLoop::<WakeEvent>::with_user_event()
        .build()
        .map_err(|e| format!("event loop creation failed: {e}"))?;
    let proxy = event_loop.create_proxy();
    let wake_proxy = proxy.clone();
    let wake = Arc::new(move || {
        let _ = wake_proxy.send_event(WakeEvent::NetworkReady);
    });

    let runtime = BrowserRuntime::new(
        config.limits,
        config.policy.clone(),
        Some(wake),
        config.width,
        config.height,
        1.0,
    )
    .map_err(|e| format!("runtime init failed: {e}"))?;

    let mut app = HelixWindowApp {
        config,
        runtime,
        presenter: None,
        window: None,
        proxy,
        launch_start,
        init_ms: 0.0,
        first_frame_ms: None,
        frames_presented: 0,
        last_title: String::new(),
        fallback_reason: None,
        screenshot_saved: None,
        last_frame: None,
        modifiers: winit::keyboard::ModifiersState::empty(),
        cursor_phys: (0.0, 0.0),
        last_cursor_hint: CursorHint::Default,
        init_error: None,
        timer_spawned: false,
    };

    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("event loop exited with error: {e}"))?;

    if let Some(err) = app.init_error {
        return Err(err);
    }

    let report = WindowRunReport {
        active_backend: app.presenter.as_ref().map(WindowPresenter::active_backend),
        adapter_name: app
            .presenter
            .as_ref()
            .and_then(WindowPresenter::adapter_name),
        surface_format: app
            .presenter
            .as_ref()
            .and_then(WindowPresenter::surface_format_label),
        fallback_reason: app.fallback_reason,
        frames_presented: app.frames_presented,
        init_ms: app.init_ms,
        time_to_first_frame_ms: app.first_frame_ms,
        final_url: app
            .runtime
            .session()
            .map_or_else(String::new, |s| s.url.to_string()),
        final_title: app.last_title,
        screenshot_saved: app.screenshot_saved,
        js_console_lines: app
            .runtime
            .js_console_logs()
            .into_iter()
            .map(|e| format!("[console.{}] {}", e.level.label(), e.message))
            .collect(),
        js_diagnostic_lines: app
            .runtime
            .js_diagnostics()
            .iter()
            .map(ToString::to_string)
            .collect(),
    };
    Ok(report)
}
