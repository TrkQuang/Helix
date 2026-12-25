//! Single-window Helix Browser Chrome UI + Servo `WebView` presenter & headless runner.

use crate::types::{ServoShellConfig, ServoShellError, ShellRunReport};

/// Returns `true` when this binary was compiled with the real Servo `0.9.0` engine.
pub const fn is_servo_engine_compiled() -> bool {
    cfg!(feature = "servo-engine")
}

#[cfg(not(feature = "servo-engine"))]
fn not_compiled() -> ServoShellError {
    ServoShellError::EngineNotCompiled(String::from(
        "rebuild with MSVC toolchain and `--features servo-engine --target x86_64-pc-windows-msvc`",
    ))
}

/// Launches the interactive Helix browser window powered by Servo `0.9.0`.
///
/// # Errors
/// Returns [`ServoShellError`] if Servo was not compiled in or initialization fails.
#[cfg(not(feature = "servo-engine"))]
pub fn run_servo_browser_window(
    _config: ServoShellConfig,
) -> Result<ShellRunReport, ServoShellError> {
    Err(not_compiled())
}

/// Runs the Servo shell headlessly (multi-tab lifecycle, screenshots, metrics).
///
/// # Errors
/// Returns [`ServoShellError`] if Servo was not compiled in or initialization fails.
#[cfg(not(feature = "servo-engine"))]
pub fn run_servo_headless(_config: ServoShellConfig) -> Result<ShellRunReport, ServoShellError> {
    Err(not_compiled())
}

#[cfg(feature = "servo-engine")]
mod imp {
    use std::num::NonZeroU32;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use winit::application::ApplicationHandler;
    use winit::dpi::LogicalSize;
    use winit::event::{ElementState, Ime, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
    use winit::keyboard::{Key, ModifiersState, NamedKey};
    use winit::window::{CursorIcon, Icon, ResizeDirection, Window, WindowId};

    use crate::chrome::{
        helix_icon_rgba_64, rasterize_chrome_rgba, resolve_omnibox_or_search, write_png_rgba,
        ActiveOverlay, BrowserChromeState, ChromeAction, CursorHint, KeyCode, Modifiers,
        ResizeEdge, WindowCommand, DEFAULT_CHROME_HEIGHT, NEW_TAB_URL,
    };

    fn load_window_icon() -> Option<Icon> {
        let (w, h, rgba) = helix_icon_rgba_64()?;
        Icon::from_rgba(rgba.clone(), *w, *h).ok()
    }
    use crate::engine::ServoShell;
    use crate::input::{
        route_key_down, route_pointer, BrowserShortcut, FocusTarget, KeyRoute, PointerRoute,
    };
    use crate::types::{
        ServoShellConfig, ServoShellError, ServoTabEvent, ShellRunReport, TabLoadStatus,
    };

    const RESIZE_BORDER_PX: f64 = 6.0;

    #[derive(Debug)]
    enum ShellWakeEvent {
        EngineReady,
        AutoClose,
    }

    struct HelixServoWindowApp {
        config: ServoShellConfig,
        shell: ServoShell,
        chrome: BrowserChromeState,
        window: Option<Arc<Window>>,
        sb_ctx: Option<softbuffer::Context<Arc<Window>>>,
        sb_surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
        proxy: EventLoopProxy<ShellWakeEvent>,
        launch_start: Instant,
        init_ms: f64,
        last_title: String,
        last_cursor_hint: CursorHint,
        cursor_phys: (f64, f64),
        modifiers: ModifiersState,
        focus: FocusTarget,
        last_rgba: Option<(u32, u32, Vec<u8>)>,
        last_composite: Option<(u32, u32, Vec<u8>)>,
        console_lines: Vec<String>,
        denied_navigations: Vec<String>,
        screenshot_saved: Option<PathBuf>,
        init_error: Option<String>,
        timer_spawned: bool,
    }

    impl HelixServoWindowApp {
        fn scale(&self) -> f64 {
            self.window
                .as_ref()
                .map_or(self.config.scale_factor, |w| w.scale_factor())
        }

        fn chrome_height_phys(&self) -> u32 {
            (f64::from(self.chrome.height) * self.scale()).round() as u32
        }

        fn content_phys_size(&self, win_w: u32, win_h: u32) -> (u32, u32) {
            (
                win_w.max(1),
                win_h.saturating_sub(self.chrome_height_phys()).max(1),
            )
        }

        fn edge_at_cursor(&self) -> Option<ResizeEdge> {
            let win = self.window.as_ref()?;
            if win.is_maximized() {
                return None;
            }
            let sz = win.inner_size();
            let (x, y) = self.cursor_phys;
            let w = f64::from(sz.width);
            let h = f64::from(sz.height);
            let b = RESIZE_BORDER_PX;
            let left = x < b;
            let right = x >= w - b;
            let top = y < b;
            let bottom = y >= h - b;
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
                WindowCommand::Minimize => {
                    self.last_rgba = None;
                    self.last_composite = None;
                    win.set_minimized(true);
                }
                WindowCommand::ToggleMaximize => {
                    let next = !win.is_maximized();
                    win.set_maximized(next);
                    self.chrome.is_maximized = next;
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
                None if self.focus == FocusTarget::WebContent => self.shell.cursor_hint(),
                None => self.chrome.cursor_hint(),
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

        fn process_shell_events(&mut self) {
            let events = self.shell.poll();
            for ev in events {
                match ev {
                    ServoTabEvent::ConsoleMessage {
                        tab_id,
                        level,
                        message,
                    } => {
                        if self.console_lines.len() < 200 {
                            self.console_lines
                                .push(format!("[{tab_id} console.{level}] {message}"));
                        }
                    }
                    ServoTabEvent::NavigationDenied {
                        tab_id,
                        url,
                        reason,
                    } => {
                        self.denied_navigations
                            .push(format!("{tab_id} denied '{url}': {reason}"));
                    }
                    ServoTabEvent::Closed { tab_id } => {
                        self.shell.close_tab(tab_id);
                        if self.shell.tabs.is_empty() {
                            let _ = self.shell.open_tab(NEW_TAB_URL, true);
                        }
                    }
                    _ => {}
                }
            }
            self.shell.tabs.sync_chrome(&mut self.chrome);
            if self.chrome.window_title != self.last_title {
                self.last_title.clone_from(&self.chrome.window_title);
                if let Some(ref w) = self.window {
                    w.set_title(&self.last_title);
                }
            }
        }

        fn apply_chrome_action(&mut self, event_loop: &ActiveEventLoop, action: ChromeAction) {
            match action {
                ChromeAction::NavigateInput(raw) => {
                    let target = resolve_omnibox_or_search(&raw);
                    self.chrome.address_focused = false;
                    self.focus = FocusTarget::WebContent;
                    if let Some(id) = self.shell.tabs.active_tab_id() {
                        let _ = self.shell.navigate(id, &target);
                        self.shell.set_content_focused(true);
                    }
                }
                ChromeAction::NavigateUrl(url) => {
                    self.chrome.address_focused = false;
                    self.focus = FocusTarget::WebContent;
                    if let Some(id) = self.shell.tabs.active_tab_id() {
                        let _ = self.shell.navigate(id, &url);
                        self.shell.set_content_focused(true);
                    }
                }
                ChromeAction::Back => {
                    if let Some(id) = self.shell.tabs.active_tab_id() {
                        self.shell.go_back(id);
                    }
                }
                ChromeAction::Forward => {
                    if let Some(id) = self.shell.tabs.active_tab_id() {
                        self.shell.go_forward(id);
                    }
                }
                ChromeAction::Reload => {
                    if let Some(id) = self.shell.tabs.active_tab_id() {
                        self.shell.reload(id);
                    }
                }
                ChromeAction::Stop => {
                    if let Some(id) = self.shell.tabs.active_tab_id() {
                        self.shell.stop(id);
                    }
                }
                ChromeAction::NewTab => {
                    let _ = self.shell.open_tab(NEW_TAB_URL, true);
                    self.focus = FocusTarget::BrowserChrome;
                    self.chrome.focus_address_bar();
                }
                ChromeAction::SelectTab(idx) => {
                    self.shell
                        .select_index(idx, self.focus == FocusTarget::WebContent);
                    self.last_rgba = None;
                    if self
                        .shell
                        .tabs
                        .active_tab()
                        .is_some_and(|t| t.nav.is_internal_page)
                    {
                        self.last_composite = None;
                    }
                }
                ChromeAction::CloseTab(idx) => {
                    if let Some(id) = self.shell.tabs.tabs().get(idx).map(|t| t.id) {
                        if self.shell.close_tab(id).is_none() {
                            let _ = self.shell.open_tab(NEW_TAB_URL, true);
                        }
                        self.last_rgba = None;
                    }
                }
                ChromeAction::WindowCmd(cmd) => self.apply_window_command(event_loop, cmd),
                ChromeAction::RedrawOnly => {}
            }
            self.shell.tabs.sync_chrome(&mut self.chrome);
            if let Some(ref w) = self.window {
                w.request_redraw();
            }
        }

        fn apply_shortcut(&mut self, event_loop: &ActiveEventLoop, sc: BrowserShortcut) {
            match sc {
                BrowserShortcut::NewTab => {
                    self.apply_chrome_action(event_loop, ChromeAction::NewTab);
                }
                BrowserShortcut::CloseTab => {
                    let idx = self.shell.tabs.active_index();
                    self.apply_chrome_action(event_loop, ChromeAction::CloseTab(idx));
                }
                BrowserShortcut::NextTab => {
                    self.shell
                        .cycle_tab(true, self.focus == FocusTarget::WebContent);
                    self.last_rgba = None;
                }
                BrowserShortcut::PrevTab => {
                    self.shell
                        .cycle_tab(false, self.focus == FocusTarget::WebContent);
                    self.last_rgba = None;
                }
                BrowserShortcut::SelectTabNumber(idx) => {
                    self.shell
                        .select_index(idx, self.focus == FocusTarget::WebContent);
                    self.last_rgba = None;
                }
                BrowserShortcut::FocusAddressBar => {
                    self.focus = FocusTarget::BrowserChrome;
                    self.shell.set_content_focused(false);
                    self.chrome.focus_address_bar();
                }
                BrowserShortcut::Back => self.apply_chrome_action(event_loop, ChromeAction::Back),
                BrowserShortcut::Forward => {
                    self.apply_chrome_action(event_loop, ChromeAction::Forward);
                }
                BrowserShortcut::Reload => {
                    self.apply_chrome_action(event_loop, ChromeAction::Reload);
                }
                BrowserShortcut::ToggleBookmarksBar => {}
                BrowserShortcut::Escape => {
                    if self.chrome.overlay != ActiveOverlay::None {
                        self.chrome.overlay = ActiveOverlay::None;
                    } else if self.chrome.address_focused {
                        self.chrome.address_focused = false;
                        self.focus = FocusTarget::WebContent;
                        self.shell.set_content_focused(true);
                    } else {
                        self.apply_chrome_action(event_loop, ChromeAction::Stop);
                    }
                }
            }
            self.shell.tabs.sync_chrome(&mut self.chrome);
            if let Some(ref w) = self.window {
                w.request_redraw();
            }
        }

        fn sync_resize(&mut self) {
            if let Some(ref w) = self.window {
                let sz = w.inner_size();
                if sz.width > 0 && sz.height > 0 {
                    let (cw, ch) = self.content_phys_size(sz.width, sz.height);
                    self.shell.resize_content(cw, ch);
                    if let Some(ref mut surf) = self.sb_surface {
                        if let (Some(nw), Some(nh)) =
                            (NonZeroU32::new(sz.width), NonZeroU32::new(sz.height))
                        {
                            let _ = surf.resize(nw, nh);
                        }
                    }
                }
            }
        }

        fn composite_and_present(&mut self) {
            let Some(ref win) = self.window else {
                return;
            };
            let sz = win.inner_size();
            let (Some(nw), Some(nh)) = (NonZeroU32::new(sz.width), NonZeroU32::new(sz.height))
            else {
                return;
            };
            let scale = win.scale_factor() as f32;
            let chrome_h_px = self.chrome_height_phys();

            if !self.chrome.is_new_tab {
                if let Some(rgba) = self.shell.paint_active_to_rgba() {
                    self.last_rgba = Some(rgba);
                }
            }

            let mut frame_rgba = rasterize_chrome_rgba(&self.chrome, sz.width, sz.height, scale);

            if !self.chrome.is_new_tab {
                if let Some((src_w, src_h, ref src_rgba)) = self.last_rgba {
                    let dst_w = src_w.min(sz.width);
                    let dst_h = src_h.min(sz.height.saturating_sub(chrome_h_px));
                    let dst_stride = (sz.width as usize) * 4;
                    let src_stride = (src_w as usize) * 4;
                    let copy_len = (dst_w as usize) * 4;
                    for row in 0..dst_h as usize {
                        let dst_start = (chrome_h_px as usize + row) * dst_stride;
                        let src_start = row * src_stride;
                        if dst_start + copy_len <= frame_rgba.len()
                            && src_start + copy_len <= src_rgba.len()
                        {
                            frame_rgba[dst_start..dst_start + copy_len]
                                .copy_from_slice(&src_rgba[src_start..src_start + copy_len]);
                        }
                    }
                }
            }

            if let Some(ref mut surf) = self.sb_surface {
                let _ = surf.resize(nw, nh);
                if let Ok(mut buffer) = surf.buffer_mut() {
                    rgba8_to_xrgb32(&frame_rgba, &mut buffer);
                    let _ = buffer.present();
                }
            }
            self.last_composite = Some((sz.width, sz.height, frame_rgba));
        }

        fn save_screenshot_if_requested(&mut self) {
            let Some(ref path) = self.config.screenshot_path else {
                return;
            };
            if self.screenshot_saved.is_some() {
                return;
            }
            let Some((w, h, ref rgba)) = self.last_composite else {
                return;
            };
            if write_png_rgba(path, w, h, rgba).is_ok() {
                self.screenshot_saved = Some(path.clone());
            }
        }

        fn spawn_auto_close_if_needed(&mut self) {
            if self.timer_spawned {
                return;
            }
            if let Some(ms) = self.config.auto_close_after_ms {
                self.timer_spawned = true;
                let proxy = self.proxy.clone();
                let _ = thread::Builder::new()
                    .name(String::from("helix-servo-autoclose"))
                    .spawn(move || {
                        thread::sleep(Duration::from_millis(ms));
                        let _ = proxy.send_event(ShellWakeEvent::AutoClose);
                    });
            }
        }
    }

    impl ApplicationHandler<ShellWakeEvent> for HelixServoWindowApp {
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
            let ctx = match softbuffer::Context::new(Arc::clone(&window)) {
                Ok(c) => c,
                Err(err) => {
                    self.init_error = Some(format!("softbuffer context failed: {err}"));
                    event_loop.exit();
                    return;
                }
            };
            let surf = match softbuffer::Surface::new(&ctx, Arc::clone(&window)) {
                Ok(s) => s,
                Err(err) => {
                    self.init_error = Some(format!("softbuffer surface failed: {err}"));
                    event_loop.exit();
                    return;
                }
            };
            self.sb_ctx = Some(ctx);
            self.sb_surface = Some(surf);

            let sz = window.inner_size();
            self.shell.set_hidpi_scale_factor(window.scale_factor());
            let (cw, ch) = self.content_phys_size(sz.width, sz.height);
            self.shell.resize_content(cw, ch);
            self.window = Some(window);

            let urls = if self.config.initial_urls.is_empty() {
                vec![String::from(NEW_TAB_URL)]
            } else {
                self.config.initial_urls.clone()
            };
            for (i, u) in urls.iter().enumerate() {
                let _ = self.shell.open_tab(u, i == urls.len() - 1);
            }
            self.shell.tabs.sync_chrome(&mut self.chrome);
            self.init_ms = self.launch_start.elapsed().as_secs_f64() * 1000.0;
            self.spawn_auto_close_if_needed();
            if let Some(ref w) = self.window {
                w.request_redraw();
            }
        }

        fn user_event(&mut self, event_loop: &ActiveEventLoop, event: ShellWakeEvent) {
            match event {
                ShellWakeEvent::EngineReady => {
                    self.process_shell_events();
                    if let Some(ref w) = self.window {
                        w.request_redraw();
                    }
                }
                ShellWakeEvent::AutoClose => {
                    self.process_shell_events();
                    self.composite_and_present();
                    self.save_screenshot_if_requested();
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
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Resized(_) => {
                    self.sync_resize();
                    if let Some(ref w) = self.window {
                        w.request_redraw();
                    }
                }
                WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                    self.shell.set_hidpi_scale_factor(scale_factor);
                    self.sync_resize();
                    if let Some(ref w) = self.window {
                        w.request_redraw();
                    }
                }
                WindowEvent::CursorMoved { position, .. } => {
                    self.cursor_phys = (position.x, position.y);
                    let win_sz = self.window.as_ref().map_or((1280, 760), |w| {
                        let s = w.inner_size();
                        (s.width, s.height)
                    });
                    let scale = self.scale();
                    match route_pointer(
                        position.x,
                        position.y,
                        win_sz.0,
                        self.chrome_height_phys(),
                        0,
                        self.chrome.overlay,
                        self.chrome.is_new_tab,
                    ) {
                        PointerRoute::Chrome => {
                            let hit = self.chrome.hit_test(
                                win_sz.0 as f32 / scale as f32,
                                win_sz.1 as f32 / scale as f32,
                                (position.x / scale) as f32,
                                (position.y / scale) as f32,
                            );
                            if hit != self.chrome.hovered {
                                self.chrome.hovered = hit;
                                if let Some(ref w) = self.window {
                                    w.request_redraw();
                                }
                            }
                            self.shell.forward_mouse_leave();
                        }
                        PointerRoute::WebContent { local_x, local_y } => {
                            self.chrome.hovered = None;
                            self.shell.forward_mouse_move(local_x, local_y);
                        }
                    }
                    self.sync_cursor_icon();
                }
                WindowEvent::CursorLeft { .. } => {
                    self.chrome.hovered = None;
                    self.shell.forward_mouse_leave();
                }
                WindowEvent::MouseInput { state, button, .. } => {
                    if state == ElementState::Pressed && button == winit::event::MouseButton::Left {
                        if let Some(edge) = self.edge_at_cursor() {
                            self.apply_window_command(event_loop, WindowCommand::StartResize(edge));
                            return;
                        }
                    }
                    let win_sz = self.window.as_ref().map_or((1280, 760), |w| {
                        let s = w.inner_size();
                        (s.width, s.height)
                    });
                    let scale = self.scale();
                    match route_pointer(
                        self.cursor_phys.0,
                        self.cursor_phys.1,
                        win_sz.0,
                        self.chrome_height_phys(),
                        0,
                        self.chrome.overlay,
                        self.chrome.is_new_tab,
                    ) {
                        PointerRoute::Chrome => {
                            if state == ElementState::Pressed
                                && button == winit::event::MouseButton::Left
                            {
                                self.focus = FocusTarget::BrowserChrome;
                                self.shell.set_content_focused(false);
                                if let Some(act) = self.chrome.handle_click(
                                    win_sz.0 as f32 / scale as f32,
                                    win_sz.1 as f32 / scale as f32,
                                    (self.cursor_phys.0 / scale) as f32,
                                    (self.cursor_phys.1 / scale) as f32,
                                ) {
                                    self.apply_chrome_action(event_loop, act);
                                }
                            }
                        }
                        PointerRoute::WebContent { local_x, local_y } => {
                            if state == ElementState::Pressed {
                                self.focus = FocusTarget::WebContent;
                                self.chrome.address_focused = false;
                                self.shell.set_content_focused(true);
                            }
                            self.shell
                                .forward_mouse_button(button, state, local_x, local_y);
                        }
                    }
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    let win_sz = self.window.as_ref().map_or((1280, 760), |w| {
                        let s = w.inner_size();
                        (s.width, s.height)
                    });
                    if let PointerRoute::WebContent { local_x, local_y } = route_pointer(
                        self.cursor_phys.0,
                        self.cursor_phys.1,
                        win_sz.0,
                        self.chrome_height_phys(),
                        0,
                        self.chrome.overlay,
                        self.chrome.is_new_tab,
                    ) {
                        self.shell
                            .forward_wheel(delta, self.modifiers, local_x, local_y);
                    }
                }
                WindowEvent::ModifiersChanged(mods) => {
                    self.modifiers = mods.state();
                }
                WindowEvent::Ime(Ime::Commit(text)) => {
                    if self.focus == FocusTarget::WebContent && !self.chrome.address_focused {
                        self.shell.forward_ime_commit(text);
                    }
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    let mods = map_runtime_modifiers(self.modifiers);
                    let key = map_runtime_key(&event.logical_key);
                    if event.state == ElementState::Pressed {
                        match route_key_down(
                            &key,
                            mods,
                            self.focus,
                            self.chrome.address_focused,
                            false,
                            self.chrome.is_new_tab,
                        ) {
                            KeyRoute::Shortcut(sc) => self.apply_shortcut(event_loop, sc),
                            KeyRoute::Chrome => {
                                if let Some(act) = self.chrome.handle_address_key(
                                    &key,
                                    event.text.as_deref(),
                                    mods,
                                ) {
                                    self.apply_chrome_action(event_loop, act);
                                }
                            }
                            KeyRoute::WebContent => self.shell.forward_key(
                                &event.logical_key,
                                event.state,
                                self.modifiers,
                                event.repeat,
                            ),
                        }
                    } else if self.focus == FocusTarget::WebContent
                        && !self.chrome.address_focused
                        && !self.chrome.is_new_tab
                    {
                        self.shell.forward_key(
                            &event.logical_key,
                            event.state,
                            self.modifiers,
                            event.repeat,
                        );
                    }
                }
                WindowEvent::RedrawRequested => {
                    self.process_shell_events();
                    self.composite_and_present();
                }
                _ => {}
            }
        }

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            self.process_shell_events();
            if self.shell.has_dirty_frame() {
                if let Some(ref w) = self.window {
                    w.request_redraw();
                }
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(16),
            ));
        }
    }

    #[allow(clippy::needless_pass_by_value)]
    pub fn run_window(config: ServoShellConfig) -> Result<ShellRunReport, ServoShellError> {
        let launch_start = Instant::now();
        let event_loop = EventLoop::<ShellWakeEvent>::with_user_event()
            .build()
            .map_err(|e| ServoShellError::WindowInit(format!("event loop: {e}")))?;
        let proxy = event_loop.create_proxy();
        let wake_proxy = proxy.clone();
        let wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = wake_proxy.send_event(ShellWakeEvent::EngineReady);
        });

        let shell = ServoShell::new(
            &config,
            config.width,
            config
                .height
                .saturating_sub(DEFAULT_CHROME_HEIGHT as u32)
                .max(1),
            Some(wake_cb),
        )?;

        let mut app = HelixServoWindowApp {
            config: config.clone(),
            shell,
            chrome: BrowserChromeState::new(DEFAULT_CHROME_HEIGHT),
            window: None,
            sb_ctx: None,
            sb_surface: None,
            proxy,
            launch_start,
            init_ms: 0.0,
            last_title: String::new(),
            last_cursor_hint: CursorHint::Default,
            cursor_phys: (0.0, 0.0),
            modifiers: ModifiersState::empty(),
            focus: FocusTarget::WebContent,
            last_rgba: None,
            last_composite: None,
            console_lines: Vec::new(),
            denied_navigations: Vec::new(),
            screenshot_saved: None,
            init_error: None,
            timer_spawned: false,
        };

        event_loop
            .run_app(&mut app)
            .map_err(|e| ServoShellError::WindowInit(format!("event loop exit: {e}")))?;

        if let Some(err) = app.init_error {
            return Err(ServoShellError::WindowInit(err));
        }

        let elapsed_ms = launch_start.elapsed().as_secs_f64() * 1000.0;
        let metrics = app.shell.snapshot_metrics();
        let tabs = app.shell.tabs.summaries();
        let metrics_json_saved = if let Some(ref path) = config.metrics_json_path {
            metrics
                .write_json(path, &tabs, app.init_ms, elapsed_ms)
                .map_err(ServoShellError::Io)?;
            Some(path.clone())
        } else {
            None
        };
        app.shell.shutdown();

        Ok(ShellRunReport {
            tabs,
            init_ms: app.init_ms,
            elapsed_ms,
            frames_presented: metrics.frames_presented,
            metrics,
            screenshot_saved: app.screenshot_saved,
            metrics_json_saved,
            console_lines: app.console_lines,
            denied_navigations: app.denied_navigations,
        })
    }

    fn run_lifecycle_checkpoints(
        shell: &mut ServoShell,
        launch_start: Instant,
        multiprocess: bool,
    ) {
        let self_pid = helix_sandbox::current_pid();
        let s0 = crate::memory_profiler::MemoryProfiler::sample_tree(
            self_pid,
            None,
            "lifecycle_open_all",
            launch_start.elapsed().as_millis() as u64,
            multiprocess,
        );
        println!("LIFECYCLE_JSON={}", s0.to_json());

        let all_ids: Vec<_> = shell.tabs.tabs().iter().map(|t| t.id).collect();
        let half = all_ids.len() / 2;
        for &id in &all_ids[..half] {
            shell.close_tab(id);
        }
        let w1 = Instant::now();
        while w1.elapsed() < Duration::from_secs(15) {
            let _ = shell.poll();
            thread::sleep(Duration::from_millis(100));
        }
        let s1 = crate::memory_profiler::MemoryProfiler::sample_tree(
            self_pid,
            None,
            "lifecycle_closed_half_15s",
            launch_start.elapsed().as_millis() as u64,
            multiprocess,
        );
        println!("LIFECYCLE_JSON={}", s1.to_json());

        for &id in &all_ids[half..] {
            shell.close_tab(id);
        }
        let w2 = Instant::now();
        while w2.elapsed() < Duration::from_secs(15) {
            let _ = shell.poll();
            thread::sleep(Duration::from_millis(100));
        }
        let s2 = crate::memory_profiler::MemoryProfiler::sample_tree(
            self_pid,
            None,
            "lifecycle_closed_all_15s",
            launch_start.elapsed().as_millis() as u64,
            multiprocess,
        );
        println!("LIFECYCLE_JSON={}", s2.to_json());
    }

    fn settle_and_probe(shell: &mut ServoShell, start: Instant, config: &ServoShellConfig) {
        if let Some(ms) = config.auto_close_after_ms {
            let target = Duration::from_millis(ms);
            if config.probe_js.is_some() || config.screenshot_path.is_some() {
                while start.elapsed() < target {
                    let _ = shell.poll();
                    if shell.has_dirty_frame() {
                        let _ = shell.paint_active_only();
                    }
                    thread::sleep(Duration::from_millis(16));
                }
            } else {
                let remaining = target.saturating_sub(start.elapsed());
                if !remaining.is_zero() {
                    thread::sleep(remaining);
                }
            }
        }
        if let Some(ref expr) = config.probe_js {
            match shell.evaluate_active_js(expr, Duration::from_secs(10)) {
                Ok(val) => println!("PROBE_JSON={val}"),
                Err(err) => println!("PROBE_ERR={err}"),
            }
        }
    }

    fn save_headless_screenshot(
        shell: &mut ServoShell,
        config: &ServoShellConfig,
    ) -> Result<Option<PathBuf>, ServoShellError> {
        let Some(ref path) = config.screenshot_path else {
            return Ok(None);
        };
        let active_is_internal = shell
            .tabs
            .active_tab()
            .is_none_or(|t| t.nav.is_internal_page);
        if active_is_internal {
            return Ok(None);
        }
        let cap_timeout = Duration::from_millis(config.load_timeout_ms.clamp(5_000, 20_000));
        match shell.capture_active_screenshot(cap_timeout) {
            Ok(cap) => {
                write_png_rgba(path, cap.width, cap.height, &cap.rgba)
                    .map_err(ServoShellError::Io)?;
                let fstate = shell
                    .tabs
                    .active_tab()
                    .map_or("unknown", |t| t.frame_state.label());
                println!(
                    "SCREENSHOT_META={{\"source\":\"{}\",\"capture_ms\":{},\"width\":{},\"height\":{},\"navigation_generation\":{},\"frame_state\":\"{}\"}}",
                    cap.source,
                    cap.capture_ms,
                    cap.width,
                    cap.height,
                    cap.navigation_generation,
                    fstate
                );
                Ok(Some(path.clone()))
            }
            Err(err) => {
                println!("SCREENSHOT_ERR={err}");
                Err(err)
            }
        }
    }

    #[allow(clippy::needless_pass_by_value, clippy::too_many_lines)]
    pub fn run_headless(config: ServoShellConfig) -> Result<ShellRunReport, ServoShellError> {
        let launch_start = Instant::now();
        let content_h = config
            .height
            .saturating_sub(DEFAULT_CHROME_HEIGHT as u32)
            .max(1);
        let mut shell = ServoShell::new(&config, config.width, content_h, None)?;
        let urls = if config.initial_urls.is_empty() {
            vec![String::from(NEW_TAB_URL)]
        } else {
            config.initial_urls.clone()
        };
        for (i, u) in urls.iter().enumerate() {
            shell.open_tab(u, i == urls.len() - 1)?;
        }
        let init_ms = launch_start.elapsed().as_secs_f64() * 1000.0;

        let mut console_lines = Vec::new();
        let mut denied_navigations = Vec::new();
        let timeout = Duration::from_millis(config.load_timeout_ms.max(500));
        let start = Instant::now();

        loop {
            for ev in shell.poll() {
                match ev {
                    ServoTabEvent::ConsoleMessage {
                        tab_id,
                        level,
                        message,
                    } if console_lines.len() < 200 => {
                        console_lines.push(format!("[{tab_id} console.{level}] {message}"));
                    }
                    ServoTabEvent::NavigationDenied {
                        tab_id,
                        url,
                        reason,
                    } => {
                        denied_navigations.push(format!("{tab_id} denied '{url}': {reason}"));
                    }
                    ServoTabEvent::LoadStatusChanged { tab_id, status }
                        if config.trace_resources =>
                    {
                        eprintln!(
                            "[TRACE +{}ms] {tab_id} status={}",
                            launch_start.elapsed().as_millis(),
                            status.label()
                        );
                    }
                    ServoTabEvent::UrlChanged { tab_id, url } if config.trace_resources => {
                        eprintln!(
                            "[TRACE +{}ms] {tab_id} url={url}",
                            launch_start.elapsed().as_millis()
                        );
                    }
                    _ => {}
                }
            }
            if shell.has_dirty_frame() {
                let _ = shell.paint_active_only();
            }
            let all_settled = shell.tabs.tabs().iter().all(|t| {
                t.nav.is_internal_page
                    || matches!(
                        t.nav.load_status,
                        TabLoadStatus::Complete | TabLoadStatus::Failed(_)
                    )
            });
            if all_settled || start.elapsed() >= timeout {
                break;
            }
            thread::sleep(Duration::from_millis(16));
        }

        // Allow optional SPA hydration / probe settle window before synchronized capture.
        settle_and_probe(&mut shell, start, &config);

        let screenshot_saved = match save_headless_screenshot(&mut shell, &config) {
            Ok(saved) => saved,
            Err(err) => {
                shell.shutdown();
                return Err(err);
            }
        };

        if config.lifecycle_test {
            run_lifecycle_checkpoints(&mut shell, launch_start, config.enable_multiprocess);
        }

        let elapsed_ms = launch_start.elapsed().as_secs_f64() * 1000.0;
        let metrics = shell.snapshot_metrics();
        let tabs = shell.tabs.summaries();
        let metrics_json_saved = if let Some(ref path) = config.metrics_json_path {
            metrics
                .write_json(path, &tabs, init_ms, elapsed_ms)
                .map_err(ServoShellError::Io)?;
            Some(path.clone())
        } else {
            None
        };
        shell.shutdown();

        Ok(ShellRunReport {
            tabs,
            init_ms,
            elapsed_ms,
            frames_presented: metrics.frames_presented,
            metrics,
            screenshot_saved,
            metrics_json_saved,
            console_lines,
            denied_navigations,
        })
    }

    fn rgba8_to_xrgb32(rgba: &[u8], dst: &mut [u32]) {
        let (pixels, _) = rgba.as_chunks::<4>();
        for (pixel_out, &[r, g, b, _a]) in dst.iter_mut().zip(pixels) {
            *pixel_out = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
        }
    }

    fn map_runtime_modifiers(state: ModifiersState) -> Modifiers {
        Modifiers {
            shift: state.shift_key(),
            ctrl: state.control_key(),
            alt: state.alt_key(),
            logo: state.super_key(),
        }
    }

    fn map_runtime_key(key: &Key) -> KeyCode {
        match key {
            Key::Character(s) => KeyCode::Character(s.to_string()),
            Key::Named(NamedKey::Enter) => KeyCode::Enter,
            Key::Named(NamedKey::Backspace) => KeyCode::Backspace,
            Key::Named(NamedKey::Delete) => KeyCode::Delete,
            Key::Named(NamedKey::Escape) => KeyCode::Escape,
            Key::Named(NamedKey::Tab) => KeyCode::Tab,
            Key::Named(NamedKey::Space) => KeyCode::Space,
            Key::Named(NamedKey::ArrowUp) => KeyCode::ArrowUp,
            Key::Named(NamedKey::ArrowDown) => KeyCode::ArrowDown,
            Key::Named(NamedKey::ArrowLeft) => KeyCode::ArrowLeft,
            Key::Named(NamedKey::ArrowRight) => KeyCode::ArrowRight,
            Key::Named(NamedKey::Home) => KeyCode::Home,
            Key::Named(NamedKey::End) => KeyCode::End,
            Key::Named(NamedKey::PageUp) => KeyCode::PageUp,
            Key::Named(NamedKey::PageDown) => KeyCode::PageDown,
            Key::Named(NamedKey::F5) => KeyCode::F5,
            _ => KeyCode::Other,
        }
    }
}

/// Launches the interactive Helix browser window powered by Servo `0.9.0`.
///
/// # Errors
/// Returns [`ServoShellError`] if initialization or presentation fails.
#[cfg(feature = "servo-engine")]
pub fn run_servo_browser_window(
    config: ServoShellConfig,
) -> Result<ShellRunReport, ServoShellError> {
    imp::run_window(config)
}

/// Runs the Servo shell headlessly (multi-tab lifecycle, screenshots, metrics).
///
/// # Errors
/// Returns [`ServoShellError`] if initialization, loading, or export fails.
#[cfg(feature = "servo-engine")]
pub fn run_servo_headless(config: ServoShellConfig) -> Result<ShellRunReport, ServoShellError> {
    imp::run_headless(config)
}
