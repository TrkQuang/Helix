//! Top-level [`BrowserRuntime`] orchestrating navigation, document lifecycle,
//! CSS loading, input dispatch, hit testing, scrolling, frame scheduling, and Chrome UI.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use helix_core::{Color, OriginGenerator, Point, Rect, Size};
use helix_css::Stylesheet;
use helix_dom::{Document, NodeId};
use helix_events::{Event, EventInit};
use helix_layout::{LayoutEngine, LayoutOutput};
use helix_network::{
    FetchEvent, FetchRequest, HelixUrl, HttpMethod, NetworkError, ResourceKind, ResourceLoader,
    SchemePolicy, WakeCallback,
};
use helix_paint::{
    BorderRadii, ClipRegion, DisplayItem, DisplayList, DisplayListBuilder, PaintCommand,
    ParleyTextShaper, Transform2D,
};
use helix_style::{ComputedStyleMap, StyleResolver, Viewport};

use crate::chrome_ui::{
    build_chrome_display_list, build_error_page_html, BrowserChromeState, ChromeAction,
    DEFAULT_CHROME_HEIGHT,
};
use crate::css_links::{discover_stylesheet_links, extract_document_title};
use crate::error::RuntimeError;
use crate::history::SessionHistory;
use crate::hit_test::{hit_test_document, HitTestResult};
use crate::input::{InputEvent, InputState, KeyCode, MouseButton};
use crate::lifecycle::{DocumentLifecycleState, DocumentSession, NavigationId};
use crate::limits::RuntimeLimits;
use crate::scheduler::{FrameDiagnostics, FrameScheduler, FrameUpdateKind};
use crate::viewport::BrowserViewport;

/// Outcome of processing a navigation request or synchronous page load.
#[derive(Clone, Debug)]
pub struct NavigationOutcome {
    /// Navigation session identifier.
    pub nav_id: NavigationId,
    /// Final canonical URL.
    pub url: HelixUrl,
    /// HTTP status code if loaded over HTTP(S).
    pub status_code: Option<u16>,
    /// Extracted `<title>` text.
    pub title: String,
    /// Number of external `<link rel="stylesheet">` sheets applied.
    pub stylesheets_loaded: usize,
    /// Number of external stylesheets that failed to load (non-fatal).
    pub stylesheet_errors: usize,
    /// True if rendering an internal Helix error page.
    pub is_error_page: bool,
    /// Non-fatal warnings recorded during load/style/layout.
    pub warnings: Vec<String>,
}

/// Prepared composite frame ready for GPU `present_display_list` or CPU `SoftwareRasterizer`.
#[derive(Clone, Debug)]
pub struct CompositeFrame {
    /// Combined Chrome UI + clipped Web Content display list (in physical pixel space).
    pub display_list: DisplayList,
    /// Which pipeline update tier executed for this frame.
    pub update_kind: FrameUpdateKind,
    /// Physical surface width.
    pub physical_width: u32,
    /// Physical surface height.
    pub physical_height: u32,
    /// Clear color beneath Chrome and content.
    pub clear_color: Color,
    /// Updated browser window title.
    pub window_title: String,
}

struct PendingStylesheet {
    order: usize,
    url: HelixUrl,
    css_text: Option<String>,
}

struct ActiveDocumentData {
    doc: Document,
    html_url: HelixUrl,
    stylesheet_sources: Vec<String>,
    styles: Option<ComputedStyleMap>,
    layout: Option<LayoutOutput>,
    content_display_list: Option<DisplayList>,
    pending_css: HashMap<u64, PendingStylesheet>,
    css_total: usize,
    css_received: usize,
    css_errors: usize,
    warnings: Vec<String>,
}

/// Complete headless-testable browser runtime (zero `wgpu`, zero `winit`).
pub struct BrowserRuntime {
    limits: RuntimeLimits,
    loader: ResourceLoader,
    origin_gen: OriginGenerator,
    shaper: ParleyTextShaper,
    next_nav_id: u64,
    next_req_id: u64,
    session: Option<DocumentSession>,
    doc_data: Option<ActiveDocumentData>,
    /// Session history stack (`Back` / `Forward` / `Reload`).
    pub history: SessionHistory,
    /// Physical/logical viewport and scroll offsets.
    pub viewport: BrowserViewport,
    /// Live DOM interaction states (`:hover`, `:active`, `:focus`, `:visited`).
    pub input: InputState,
    /// Isolated Browser Chrome UI state.
    pub chrome: BrowserChromeState,
    /// Invalidation-coalescing frame scheduler.
    pub scheduler: FrameScheduler,
    /// Last composite display list cached for `CompositeOnly` updates.
    last_warnings: Vec<String>,
    /// Stale background events discarded (telemetry).
    pub stale_events_dropped: u64,
    /// Total DOM events dispatched through `helix-events`.
    pub dom_events_dispatched: u64,
    /// Total layout passes executed.
    pub layout_passes: u64,
    /// Total style passes executed.
    pub style_passes: u64,
}

impl BrowserRuntime {
    /// Creates a new browser runtime backed by default TLS roots and bounded worker pool.
    ///
    /// # Errors
    /// Returns [`RuntimeError::Network`] if TLS setup fails.
    pub fn new(
        limits: RuntimeLimits,
        policy: SchemePolicy,
        wake: Option<WakeCallback>,
        width: u32,
        height: u32,
        scale_factor: f64,
    ) -> Result<Self, RuntimeError> {
        let loader = ResourceLoader::new(limits.network, policy, wake)?;
        Ok(Self::with_loader(
            limits,
            loader,
            width,
            height,
            scale_factor,
        ))
    }

    /// Creates a runtime around a preconfigured [`ResourceLoader`] (e.g. custom CA test roots).
    pub fn with_loader(
        limits: RuntimeLimits,
        loader: ResourceLoader,
        width: u32,
        height: u32,
        scale_factor: f64,
    ) -> Self {
        let mut rt = Self {
            limits,
            loader,
            origin_gen: OriginGenerator::new(),
            shaper: ParleyTextShaper::new(),
            next_nav_id: 1,
            next_req_id: 1,
            session: None,
            doc_data: None,
            history: SessionHistory::new(limits.max_navigation_history),
            viewport: BrowserViewport::new(width, height, scale_factor, DEFAULT_CHROME_HEIGHT),
            input: InputState::new(),
            chrome: BrowserChromeState::new(DEFAULT_CHROME_HEIGHT),
            scheduler: FrameScheduler::new(),
            last_warnings: Vec::new(),
            stale_events_dropped: 0,
            dom_events_dispatched: 0,
            layout_passes: 0,
            style_passes: 0,
        };
        rt.install_html_document(
            NavigationId(0),
            HelixUrl::about_blank(),
            None,
            "<!doctype html><html><head><title>New Tab</title></head><body style=\"background:#0f172a;color:#e2e8f0;font-family:sans-serif;padding:32px\"></body></html>",
            Vec::new(),
            false,
            false,
        );
        rt
    }

    /// Borrows the active [`DocumentSession`], if any.
    pub fn session(&self) -> Option<&DocumentSession> {
        self.session.as_ref()
    }

    /// Borrows the active [`Document`], if parsed.
    pub fn document(&self) -> Option<&Document> {
        self.doc_data.as_ref().map(|d| &d.doc)
    }

    /// Borrows the active [`LayoutOutput`], if laid out.
    pub fn layout_output(&self) -> Option<&LayoutOutput> {
        self.doc_data.as_ref().and_then(|d| d.layout.as_ref())
    }

    /// Borrows the shared [`ParleyTextShaper`] (reused by both Layout and GPU/CPU Paint).
    pub fn text_shaper(&self) -> &ParleyTextShaper {
        &self.shaper
    }

    /// Returns accumulated non-fatal warnings from the active document load.
    pub fn warnings(&self) -> &[String] {
        &self.last_warnings
    }

    /// Returns frame scheduling and timing diagnostics.
    pub const fn frame_diagnostics(&self) -> &FrameDiagnostics {
        self.scheduler.diagnostics()
    }

    /// Returns the active [`RuntimeLimits`].
    pub const fn limits(&self) -> RuntimeLimits {
        self.limits
    }

    /// Updates physical surface size (e.g. window resize). Zero dimensions skip relayout.
    pub fn resize(&mut self, physical_width: u32, physical_height: u32) {
        if physical_width == 0 || physical_height == 0 {
            return;
        }
        if self.viewport.physical_width == physical_width
            && self.viewport.physical_height == physical_height
        {
            return;
        }
        self.viewport
            .set_physical_size(physical_width, physical_height);
        self.scheduler.invalidate(FrameUpdateKind::LayoutAndPaint);
    }

    /// Updates DPI device scale factor and triggers relayout.
    pub fn set_scale_factor(&mut self, scale_factor: f64) {
        let prev = self.viewport.scale_factor;
        self.viewport.set_scale_factor(scale_factor);
        if (self.viewport.scale_factor - prev).abs() > 1e-4 {
            self.scheduler.invalidate(FrameUpdateKind::LayoutAndPaint);
        }
    }

    /// Starts a **non-blocking** navigation to `raw_url` (safe to call on the UI thread).
    ///
    /// Cancels any previous in-flight navigation so stale responses cannot overwrite the new one.
    ///
    /// # Errors
    /// Returns [`RuntimeError`] if scheduling fails fatally (invalid/blocked URLs render error pages).
    pub fn navigate(&mut self, raw_url: &str) -> Result<NavigationId, RuntimeError> {
        let url = match HelixUrl::parse_address_bar_input(raw_url) {
            Ok(u) => u,
            Err(err) => {
                let id = self.alloc_nav_id();
                self.show_error_page(id, raw_url, "Invalid URL", &err.to_string(), true);
                return Ok(id);
            }
        };
        if let Err(err) = self.loader.policy().validate_url(&url) {
            let id = self.alloc_nav_id();
            self.show_error_page(
                id,
                url.as_str(),
                "Blocked or Unsupported URL",
                &err.to_string(),
                true,
            );
            return Ok(id);
        }
        Ok(self.start_navigation_url(&url, true))
    }

    /// Executes a **blocking** navigation and waits until HTML + external CSS finish loading
    /// and initial layout succeeds (used by headless CLI `navigate` and integration tests).
    ///
    /// # Errors
    /// Returns [`RuntimeError`] if navigation cannot be initiated or no active session exists.
    pub fn navigate_blocking(&mut self, raw_url: &str) -> Result<NavigationOutcome, RuntimeError> {
        let nav_id = self.navigate(raw_url)?;
        let deadline = Instant::now() + self.limits.network.total_timeout;
        while Instant::now() <= deadline {
            self.poll_events();
            let done = self.session.as_ref().is_some_and(|s| {
                s.nav_id == nav_id
                    && (s.state.is_terminal()
                        || matches!(
                            s.state,
                            DocumentLifecycleState::Styling
                                | DocumentLifecycleState::Layout
                                | DocumentLifecycleState::Painting
                                | DocumentLifecycleState::Presented
                        ))
            });
            if done {
                break;
            }
            if let Some(ev) = self.loader.recv_event_timeout(Duration::from_millis(50)) {
                self.process_fetch_event(ev);
            }
        }
        let _ = self.prepare_composite_frame();
        let sess = self
            .session
            .as_ref()
            .ok_or(RuntimeError::NoActiveDocument)?;
        let (loaded, errs, warns) = self.doc_data.as_ref().map_or((0, 0, Vec::new()), |d| {
            (d.stylesheet_sources.len(), d.css_errors, d.warnings.clone())
        });
        Ok(NavigationOutcome {
            nav_id: sess.nav_id,
            url: sess.url.clone(),
            status_code: sess.status_code,
            title: sess.title.clone(),
            stylesheets_loaded: loaded,
            stylesheet_errors: errs,
            is_error_page: sess.is_error_page,
            warnings: warns,
        })
    }

    /// Reloads the active URL without pushing a new history entry.
    pub fn reload(&mut self) -> Option<NavigationId> {
        let url = self
            .history
            .current()
            .map(|e| e.url.clone())
            .or_else(|| self.session.as_ref().map(|s| s.url.clone()))?;
        Some(self.start_navigation_url(&url, false))
    }

    /// Steps back in [`SessionHistory`] and loads the previous URL.
    pub fn go_back(&mut self) -> Option<NavigationId> {
        self.save_scroll_to_history();
        let url = self.history.back()?.url.clone();
        Some(self.start_navigation_url(&url, false))
    }

    /// Steps forward in [`SessionHistory`] and loads the next URL.
    pub fn go_forward(&mut self) -> Option<NavigationId> {
        self.save_scroll_to_history();
        let url = self.history.forward()?.url.clone();
        Some(self.start_navigation_url(&url, false))
    }

    /// Cancels any active navigation in flight.
    pub fn stop(&mut self) {
        if let Some(ref mut sess) = self.session {
            if sess.state.is_loading() {
                sess.cancel();
                self.chrome.is_loading = false;
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
        }
    }

    /// Drains completed background network events, strictly discarding stale `NavigationId`s.
    pub fn poll_events(&mut self) {
        for ev in self.loader.drain_events() {
            self.process_fetch_event(ev);
        }
    }

    /// Handles a platform-agnostic window input event, routing Chrome controls before Web Content.
    #[allow(clippy::too_many_lines)]
    pub fn handle_input(&mut self, event: &InputEvent) {
        match event {
            InputEvent::ModifiersChanged(m) => {
                self.input.modifiers = *m;
            }
            InputEvent::FocusChanged(false) => {
                if self.chrome.address_focused {
                    self.chrome.address_focused = false;
                    self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                }
                if self.input.set_focused(None) || self.input.set_active(None) {
                    self.scheduler
                        .invalidate(FrameUpdateKind::FullStyleAndLayout);
                }
            }
            InputEvent::PointerLeave => {
                if self.chrome.hovered.take().is_some() {
                    self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                }
                if self.input.set_hovered(None) {
                    self.scheduler
                        .invalidate(FrameUpdateKind::FullStyleAndLayout);
                }
            }
            InputEvent::PointerMove { x, y } => {
                self.input.pointer_phys = (*x, *y);
                let logical = self.viewport.physical_to_logical(*x, *y);
                let win_w = self.viewport.logical_window_size().width;
                let next_chrome = self.chrome.hit_test(win_w, logical);
                if next_chrome != self.chrome.hovered {
                    self.chrome.hovered = next_chrome;
                    self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                }
                if next_chrome.is_some() {
                    if self.input.set_hovered(None) {
                        self.scheduler
                            .invalidate(FrameUpdateKind::FullStyleAndLayout);
                    }
                    return;
                }
                if let Some(doc_pt) = self.viewport.logical_to_document(logical) {
                    let hit = self.hit_test_doc_point(doc_pt);
                    let target_node = hit.as_ref().and_then(|h| h.node_id);
                    if self.input.set_hovered(target_node) {
                        self.scheduler
                            .invalidate(FrameUpdateKind::FullStyleAndLayout);
                    }
                    self.dispatch_dom_event(target_node, "mousemove", true, true);
                }
            }
            InputEvent::PointerDown { button, x, y } => {
                self.input.pointer_phys = (*x, *y);
                if *button == MouseButton::Left {
                    self.input.left_down = true;
                }
                let logical = self.viewport.physical_to_logical(*x, *y);
                let win_w = self.viewport.logical_window_size().width;
                if let Some(action) = self.chrome.handle_click(win_w, logical) {
                    self.execute_chrome_action(action);
                    return;
                }
                if self.chrome.address_focused {
                    self.chrome.address_focused = false;
                    self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                }
                if let Some(doc_pt) = self.viewport.logical_to_document(logical) {
                    let hit = self.hit_test_doc_point(doc_pt);
                    let target_node = hit.as_ref().and_then(|h| h.node_id);
                    let mut restyle = false;
                    restyle |= self.input.set_active(target_node);
                    restyle |= self.input.set_focused(target_node);
                    if restyle {
                        self.scheduler
                            .invalidate(FrameUpdateKind::FullStyleAndLayout);
                    }
                    self.dispatch_dom_event(target_node, "mousedown", true, true);
                }
            }
            InputEvent::PointerUp { button, x, y } => {
                self.input.pointer_phys = (*x, *y);
                if *button != MouseButton::Left {
                    return;
                }
                self.input.left_down = false;
                let logical = self.viewport.physical_to_logical(*x, *y);
                let prev_active = self.input.active();
                if self.input.set_active(None) {
                    self.scheduler
                        .invalidate(FrameUpdateKind::FullStyleAndLayout);
                }
                if self
                    .chrome
                    .hit_test(self.viewport.logical_window_size().width, logical)
                    .is_some()
                {
                    return;
                }
                if let Some(doc_pt) = self.viewport.logical_to_document(logical) {
                    let hit = self.hit_test_doc_point(doc_pt);
                    let target_node = hit.as_ref().and_then(|h| h.node_id);
                    self.dispatch_dom_event(target_node, "mouseup", true, true);
                    if prev_active.is_some() && prev_active == target_node {
                        let allow_default =
                            self.dispatch_dom_event(target_node, "click", true, true);
                        if allow_default {
                            if let Some((_, raw_href)) = hit.and_then(|h| h.link_href) {
                                self.navigate_relative_href(&raw_href);
                            }
                        }
                    }
                }
            }
            InputEvent::Wheel(delta) => {
                let logical = self
                    .viewport
                    .physical_to_logical(self.input.pointer_phys.0, self.input.pointer_phys.1);
                let mut scrolled = false;
                if let Some(doc_pt) = self.viewport.logical_to_document(logical) {
                    if let Some((scroll_node, scroll_frag)) = self
                        .hit_test_doc_point(doc_pt)
                        .and_then(|h| h.scrollable_ancestor)
                    {
                        if let Some(lo) = self.doc_data.as_ref().and_then(|d| d.layout.as_ref()) {
                            scrolled = self.viewport.scroll_container_by(
                                scroll_node,
                                &lo.fragment_tree,
                                scroll_frag,
                                delta.dx,
                                delta.dy,
                            );
                        }
                    }
                }
                if scrolled {
                    self.save_scroll_to_history();
                    // Nested container scroll: zero relayout, rebuild DisplayList with container offset.
                    self.scheduler.invalidate(FrameUpdateKind::PaintOnly);
                } else {
                    scrolled = self.viewport.scroll_document_by(delta.dx, delta.dy);
                    if scrolled {
                        self.save_scroll_to_history();
                        // Zero-relayout & zero-DisplayList-rebuild root scroll: translate cached content!
                        self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                    }
                }
            }
            InputEvent::KeyDown {
                key,
                text,
                modifiers,
            } => {
                self.input.modifiers = *modifiers;
                if self.handle_global_shortcut(key, *modifiers) {
                    return;
                }
                if self.chrome.address_focused {
                    if let Some(action) =
                        self.chrome
                            .handle_address_key(key, text.as_deref(), *modifiers)
                    {
                        self.execute_chrome_action(action);
                    }
                    return;
                }
                if self.handle_scroll_key(key) {
                    return;
                }
                self.dispatch_dom_event(self.input.focused(), "keydown", true, true);
            }
            InputEvent::KeyUp { key: _, modifiers } => {
                self.input.modifiers = *modifiers;
                if !self.chrome.address_focused {
                    self.dispatch_dom_event(self.input.focused(), "keyup", true, true);
                }
            }
            InputEvent::FocusChanged(true) => {}
        }
    }

    /// Executes the minimal required pipeline stages and returns a ready-to-present
    /// [`CompositeFrame`], or `None` when nothing is dirty (zero idle work).
    #[allow(clippy::too_many_lines)]
    pub fn prepare_composite_frame(&mut self) -> Option<CompositeFrame> {
        let update = self.scheduler.take_pending();
        if update == FrameUpdateKind::None {
            return None;
        }
        let start = Instant::now();
        let vp_css = self.viewport.content_size_css();
        let style_vp = Viewport {
            width: vp_css.width,
            height: vp_css.height,
        };

        if let Some(ref mut data) = self.doc_data {
            let need_style = update == FrameUpdateKind::FullStyleAndLayout || data.styles.is_none();
            if need_style {
                if let Some(ref mut sess) = self.session {
                    if sess
                        .state
                        .can_transition_to(&DocumentLifecycleState::Styling)
                    {
                        let _ = sess.transition(DocumentLifecycleState::Styling);
                    }
                }
                let mut resolver = StyleResolver::new()
                    .with_viewport(style_vp)
                    .with_limits(self.limits.css);
                for css_src in &data.stylesheet_sources {
                    let parsed = Stylesheet::parse_with_limits(css_src, self.limits.css);
                    resolver = resolver.with_author_stylesheet(parsed);
                }
                match resolver.compute_document_with_state(&data.doc, &self.input) {
                    Ok(map) => {
                        data.styles = Some(map);
                        self.style_passes += 1;
                    }
                    Err(err) => {
                        data.warnings.push(format!("style error: {err}"));
                    }
                }
            }

            let need_layout =
                need_style || update == FrameUpdateKind::LayoutAndPaint || data.layout.is_none();
            if need_layout {
                if let Some(ref styles) = data.styles {
                    if let Some(ref mut sess) = self.session {
                        if sess
                            .state
                            .can_transition_to(&DocumentLifecycleState::Layout)
                        {
                            let _ = sess.transition(DocumentLifecycleState::Layout);
                        }
                    }
                    match LayoutEngine::new(style_vp)
                        .with_limits(self.limits.layout)
                        .layout_document_with_measurer(&data.doc, styles, &self.shaper)
                    {
                        Ok(lo) => {
                            self.viewport.update_content_bounds(&lo.fragment_tree);
                            data.layout = Some(lo);
                            self.layout_passes += 1;
                        }
                        Err(err) => {
                            data.warnings.push(format!("layout error: {err}"));
                        }
                    }
                }
            }

            let need_paint = need_layout
                || update == FrameUpdateKind::PaintOnly
                || data.content_display_list.is_none();
            if need_paint {
                if let Some(ref lo) = data.layout {
                    if let Some(ref mut sess) = self.session {
                        if sess
                            .state
                            .can_transition_to(&DocumentLifecycleState::Painting)
                        {
                            let _ = sess.transition(DocumentLifecycleState::Painting);
                        }
                    }
                    let scroll_map = self.viewport.build_fragment_scroll_map(&lo.fragment_tree);
                    let dl_size = Size::new(
                        vp_css.width.max(self.viewport.content_size.width),
                        vp_css.height.max(self.viewport.content_size.height),
                    );
                    match DisplayListBuilder::new(dl_size)
                        .with_limits(self.limits.paint)
                        .with_scroll_offsets(scroll_map)
                        .build_from_layout(lo)
                    {
                        Ok(dl_out) => {
                            data.content_display_list = Some(dl_out.display_list);
                        }
                        Err(err) => {
                            data.warnings.push(format!("paint error: {err}"));
                        }
                    }
                }
            }
            self.last_warnings = data.warnings.clone();
        }

        self.sync_chrome_state();
        let composite = self.build_composite_display_list();
        let dur_ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.scheduler.record_frame(update, dur_ns);

        if let Some(ref mut sess) = self.session {
            if sess
                .state
                .can_transition_to(&DocumentLifecycleState::Presented)
            {
                let _ = sess.transition(DocumentLifecycleState::Presented);
            }
        }

        Some(CompositeFrame {
            display_list: composite,
            update_kind: update,
            physical_width: self.viewport.physical_width.max(1),
            physical_height: self.viewport.physical_height.max(1),
            // CSS canvas default is white so real pages without explicit `background` remain readable.
            clear_color: Color::WHITE,
            window_title: self.chrome.window_title.clone(),
        })
    }

    fn build_composite_display_list(&self) -> DisplayList {
        let win_logical = self.viewport.logical_window_size();
        let scale = self.viewport.scale_factor;
        let phys_size = Size::new(
            self.viewport.physical_width.max(1) as f32,
            self.viewport.physical_height.max(1) as f32,
        );
        let mut items = Vec::with_capacity(64);

        // Root DPI transform maps all logical CSS pixels cleanly to physical pixels.
        items.push(DisplayItem {
            command: PaintCommand::PushTransform(Transform2D::scale(scale, scale)),
            bounds: Rect::ZERO,
        });

        // 1. Web Content strictly fenced beneath Browser Chrome toolbar.
        let vp_rect = self.viewport.content_viewport_rect();
        items.push(DisplayItem {
            command: PaintCommand::PushClip(ClipRegion {
                rect: vp_rect,
                radii: BorderRadii::ZERO,
            }),
            bounds: vp_rect,
        });
        items.push(DisplayItem {
            command: PaintCommand::PushTransform(Transform2D::translate(
                -self.viewport.document_scroll.x,
                vp_rect.origin.y - self.viewport.document_scroll.y,
            )),
            bounds: Rect::ZERO,
        });
        if let Some(dl) = self
            .doc_data
            .as_ref()
            .and_then(|d| d.content_display_list.as_ref())
        {
            items.extend(dl.items().iter().cloned());
        }
        items.push(DisplayItem {
            command: PaintCommand::PopTransform,
            bounds: Rect::ZERO,
        });
        items.push(DisplayItem {
            command: PaintCommand::PopClip,
            bounds: Rect::ZERO,
        });

        // 2. Isolated Browser Chrome rendered on top.
        items.extend(build_chrome_display_list(&self.chrome, win_logical.width));

        items.push(DisplayItem {
            command: PaintCommand::PopTransform,
            bounds: Rect::ZERO,
        });

        let sc_count = self
            .doc_data
            .as_ref()
            .and_then(|d| d.content_display_list.as_ref())
            .map_or(1, DisplayList::stacking_context_count);
        DisplayList::from_items(items, phys_size, sc_count)
    }

    fn alloc_nav_id(&mut self) -> NavigationId {
        let id = NavigationId(self.next_nav_id);
        self.next_nav_id += 1;
        id
    }

    fn alloc_req_id(&mut self) -> u64 {
        let id = self.next_req_id;
        self.next_req_id += 1;
        id
    }

    fn start_navigation_url(&mut self, url: &HelixUrl, push_history: bool) -> NavigationId {
        if let Some(ref mut prev) = self.session {
            prev.cancel();
        }
        self.input.clear_document_nodes();
        self.viewport.reset_scrolls();
        let nav_id = self.alloc_nav_id();
        let origin = url.origin(&mut self.origin_gen);
        let mut sess = DocumentSession::new(nav_id, url.clone(), origin);
        let _ = sess.transition(DocumentLifecycleState::Loading);
        let token = sess.cancel_token();
        self.session = Some(sess);
        self.chrome.is_loading = true;
        self.chrome.set_url(url.as_str(), false);

        if push_history {
            self.save_scroll_to_history();
            self.history.push(url.clone(), String::new());
        }
        self.sync_chrome_state();

        let req = FetchRequest {
            nav_id: nav_id.0,
            request_id: self.alloc_req_id(),
            url: url.clone(),
            method: HttpMethod::Get,
            kind: ResourceKind::Document,
            cancel: token,
        };
        if let Err(err) = self.loader.spawn_fetch(req) {
            self.show_error_page(
                nav_id,
                url.as_str(),
                "Failed to Start Navigation",
                &err.to_string(),
                false,
            );
        }
        self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
        nav_id
    }

    fn process_fetch_event(&mut self, ev: FetchEvent) {
        let active_nav = self.session.as_ref().map(|s| s.nav_id.0);
        if active_nav != Some(ev.nav_id) {
            self.stale_events_dropped += 1;
            return;
        }
        match ev.kind {
            ResourceKind::Document => self.handle_document_response(ev),
            ResourceKind::Stylesheet => self.handle_stylesheet_response(ev),
            _ => {}
        }
    }

    fn handle_document_response(&mut self, ev: FetchEvent) {
        let nav_id = NavigationId(ev.nav_id);
        match ev.result {
            Err(NetworkError::Cancelled) => {}
            Err(err) => {
                self.show_error_page(
                    nav_id,
                    ev.requested_url.as_str(),
                    "Unable to Load Page",
                    &err.to_string(),
                    false,
                );
            }
            Ok(resp) => {
                self.input.mark_visited(resp.final_url.as_str());
                self.history.update_current_url(resp.final_url.clone());
                let is_html = resp
                    .content_type
                    .as_ref()
                    .is_none_or(helix_network::MimeType::is_html);
                let is_text = resp
                    .content_type
                    .as_ref()
                    .is_some_and(helix_network::MimeType::is_plain_text);

                if resp.status >= 400 && (!is_html || resp.body.is_empty()) {
                    self.show_error_page(
                        nav_id,
                        resp.final_url.as_str(),
                        &format!("HTTP Error {}", resp.status),
                        "The server returned an error response without an HTML body.",
                        false,
                    );
                    return;
                }

                let html = if is_text {
                    format!(
                        "<!doctype html><html><body style=\"font-family:monospace;white-space:pre;padding:16px\">{}</body></html>",
                        crate::chrome_ui::escape_html(&resp.text_lossy())
                    )
                } else {
                    resp.text_lossy()
                };
                self.install_html_document(
                    nav_id,
                    resp.final_url,
                    Some(resp.status),
                    &html,
                    Vec::new(),
                    false,
                    true,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn install_html_document(
        &mut self,
        nav_id: NavigationId,
        url: HelixUrl,
        status_code: Option<u16>,
        html: &str,
        initial_sheets: Vec<String>,
        is_error_page: bool,
        fetch_linked_css: bool,
    ) {
        if let Some(ref mut sess) = self.session {
            if sess.nav_id == nav_id
                && sess
                    .state
                    .can_transition_to(&DocumentLifecycleState::Parsing)
            {
                let _ = sess.transition(DocumentLifecycleState::Parsing);
            }
        }
        let doc_sink = Document::with_limits(self.limits.dom);
        let parsed = helix_html::parse_into_sink(
            html,
            doc_sink,
            helix_html::ParseOptions {
                limits: self.limits.dom,
                ..helix_html::ParseOptions::default()
            },
        );
        let doc = parsed.document;
        let title = extract_document_title(&doc);
        let (links, mut warnings) = if fetch_linked_css {
            discover_stylesheet_links(&doc, &url, self.limits.max_stylesheets_per_document)
        } else {
            (Vec::new(), Vec::new())
        };
        if let Some(err) = parsed.aborted {
            warnings.push(format!("HTML parse aborted: {err}"));
        }

        let origin = url.origin(&mut self.origin_gen);
        let doc_id = doc.id();
        if let Some(ref mut sess) = self.session {
            if sess.nav_id == nav_id {
                sess.document_id = Some(doc_id);
                sess.url = url.clone();
                sess.origin = origin;
                sess.status_code = status_code;
                sess.title.clone_from(&title);
                sess.is_error_page = is_error_page;
            }
        } else {
            let mut s = DocumentSession::new(nav_id, url.clone(), origin);
            s.document_id = Some(doc_id);
            s.title.clone_from(&title);
            s.is_error_page = is_error_page;
            let _ = s.transition(DocumentLifecycleState::Loading);
            let _ = s.transition(DocumentLifecycleState::Parsing);
            self.session = Some(s);
        }
        self.history.update_current_title(title.clone());
        self.chrome.set_url(url.as_str(), false);
        self.chrome.set_page_title(&title, url.as_str());

        let mut pending_css = HashMap::new();
        let token = self.session.as_ref().map(DocumentSession::cancel_token);
        if fetch_linked_css && !links.is_empty() {
            if let Some(tok) = token {
                for (order, css_url) in links.into_iter().enumerate() {
                    if let Err(err) = helix_network::validate_subresource_url(
                        &url,
                        &css_url,
                        self.loader.policy(),
                    ) {
                        warnings.push(format!("blocked stylesheet '{css_url}': {err}"));
                        continue;
                    }
                    let req_id = self.alloc_req_id();
                    pending_css.insert(
                        req_id,
                        PendingStylesheet {
                            order,
                            url: css_url.clone(),
                            css_text: None,
                        },
                    );
                    let req = FetchRequest {
                        nav_id: nav_id.0,
                        request_id: req_id,
                        url: css_url,
                        method: HttpMethod::Get,
                        kind: ResourceKind::Stylesheet,
                        cancel: tok.clone(),
                    };
                    if let Err(err) = self.loader.spawn_fetch(req) {
                        warnings.push(format!("failed scheduling stylesheet: {err}"));
                        pending_css.remove(&req_id);
                    }
                }
            }
        }

        let css_total = pending_css.len();
        self.doc_data = Some(ActiveDocumentData {
            doc,
            html_url: url,
            stylesheet_sources: initial_sheets,
            styles: None,
            layout: None,
            content_display_list: None,
            pending_css,
            css_total,
            css_received: 0,
            css_errors: 0,
            warnings,
        });

        if css_total == 0 {
            self.chrome.is_loading = false;
            if let Some(ref mut sess) = self.session {
                if sess
                    .state
                    .can_transition_to(&DocumentLifecycleState::Styling)
                {
                    let _ = sess.transition(DocumentLifecycleState::Styling);
                }
            }
            self.scheduler
                .invalidate(FrameUpdateKind::FullStyleAndLayout);
        } else {
            self.chrome.is_loading = true;
            if let Some(ref mut sess) = self.session {
                if sess
                    .state
                    .can_transition_to(&DocumentLifecycleState::Loading)
                {
                    let _ = sess.transition(DocumentLifecycleState::Loading);
                }
            }
            self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
        }
    }

    fn handle_stylesheet_response(&mut self, ev: FetchEvent) {
        let Some(ref mut data) = self.doc_data else {
            return;
        };
        let Some(slot) = data.pending_css.get_mut(&ev.request_id) else {
            return;
        };
        match ev.result {
            Ok(resp) if resp.status < 400 => {
                slot.css_text = Some(resp.text_lossy());
            }
            Ok(resp) => {
                data.css_errors += 1;
                data.warnings.push(format!(
                    "stylesheet '{}' returned HTTP {}",
                    slot.url, resp.status
                ));
            }
            Err(NetworkError::Cancelled) => {}
            Err(err) => {
                data.css_errors += 1;
                data.warnings
                    .push(format!("stylesheet '{}' failed: {err}", slot.url));
            }
        }
        data.css_received += 1;
        if data.css_received >= data.css_total {
            let mut ordered: Vec<PendingStylesheet> =
                data.pending_css.drain().map(|(_, v)| v).collect();
            ordered.sort_by_key(|p| p.order);
            for item in ordered {
                if let Some(css_text) = item.css_text {
                    data.stylesheet_sources.push(css_text);
                }
            }
            self.chrome.is_loading = false;
            if let Some(ref mut sess) = self.session {
                if sess
                    .state
                    .can_transition_to(&DocumentLifecycleState::Parsing)
                {
                    let _ = sess.transition(DocumentLifecycleState::Parsing);
                }
                if sess
                    .state
                    .can_transition_to(&DocumentLifecycleState::Styling)
                {
                    let _ = sess.transition(DocumentLifecycleState::Styling);
                }
            }
            self.scheduler
                .invalidate(FrameUpdateKind::FullStyleAndLayout);
        }
    }

    fn show_error_page(
        &mut self,
        nav_id: NavigationId,
        raw_url: &str,
        heading: &str,
        detail: &str,
        push_history: bool,
    ) {
        let html = build_error_page_html(raw_url, heading, detail);
        let safe_url = HelixUrl::parse(raw_url).unwrap_or_else(|_| HelixUrl::about_blank());
        if push_history {
            self.history.push(safe_url.clone(), String::from(heading));
        }
        let origin = safe_url.origin(&mut self.origin_gen);
        let mut sess = DocumentSession::new(nav_id, safe_url.clone(), origin);
        let _ = sess.transition(DocumentLifecycleState::Loading);
        sess.is_error_page = true;
        self.session = Some(sess);
        self.install_html_document(nav_id, safe_url, None, &html, Vec::new(), true, false);
        self.chrome.set_url(raw_url, true);
        self.chrome.is_loading = false;
        self.scheduler
            .invalidate(FrameUpdateKind::FullStyleAndLayout);
    }

    fn execute_chrome_action(&mut self, action: ChromeAction) {
        match action {
            ChromeAction::Navigate(text) => {
                let _ = self.navigate(&text);
            }
            ChromeAction::Back => {
                let _ = self.go_back();
            }
            ChromeAction::Forward => {
                let _ = self.go_forward();
            }
            ChromeAction::Reload => {
                let _ = self.reload();
            }
            ChromeAction::Stop => self.stop(),
            ChromeAction::RedrawOnly => {
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
        }
    }

    fn handle_global_shortcut(&mut self, key: &KeyCode, m: crate::input::Modifiers) -> bool {
        match key {
            KeyCode::Character(c) if m.ctrl && c.eq_ignore_ascii_case("l") => {
                self.chrome.address_focused = true;
                self.chrome.caret_chars = self.chrome.address_text.chars().count();
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                true
            }
            KeyCode::Character(c) if m.ctrl && c.eq_ignore_ascii_case("r") => {
                let _ = self.reload();
                true
            }
            KeyCode::F5 => {
                let _ = self.reload();
                true
            }
            KeyCode::ArrowLeft if m.alt => {
                let _ = self.go_back();
                true
            }
            KeyCode::ArrowRight if m.alt => {
                let _ = self.go_forward();
                true
            }
            KeyCode::Escape if self.chrome.is_loading => {
                self.stop();
                true
            }
            _ => false,
        }
    }

    fn handle_scroll_key(&mut self, key: &KeyCode) -> bool {
        let page_h = (self.viewport.content_size_css().height - 48.0).max(80.0);
        let dy = match key {
            KeyCode::ArrowDown => Some(48.0),
            KeyCode::ArrowUp => Some(-48.0),
            KeyCode::PageDown | KeyCode::Space => Some(page_h),
            KeyCode::PageUp => Some(-page_h),
            KeyCode::Home => Some(-1e9),
            KeyCode::End => Some(1e9),
            _ => None,
        };
        if let Some(delta_y) = dy {
            if self.viewport.scroll_document_by(0.0, delta_y) {
                self.save_scroll_to_history();
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            return true;
        }
        false
    }

    fn hit_test_doc_point(&self, doc_pt: Point) -> Option<HitTestResult> {
        let data = self.doc_data.as_ref()?;
        let lo = data.layout.as_ref()?;
        let scrolls = self.viewport.build_fragment_scroll_map(&lo.fragment_tree);
        hit_test_document(
            &data.doc,
            &lo.box_tree,
            &lo.fragment_tree,
            &scrolls,
            doc_pt,
            self.limits.paint,
        )
    }

    fn dispatch_dom_event(
        &mut self,
        target: Option<NodeId>,
        event_type: &str,
        bubbles: bool,
        cancelable: bool,
    ) -> bool {
        let Some(node) = target else {
            return true;
        };
        let Some(ref mut data) = self.doc_data else {
            return true;
        };
        let mut ev = Event::new(
            event_type,
            EventInit {
                bubbles,
                cancelable,
                composed: false,
            },
        );
        self.dom_events_dispatched += 1;
        data.doc
            .dispatch_event(node, &mut ev, |_d, _e, _id| {})
            .unwrap_or(true)
    }

    fn navigate_relative_href(&mut self, raw_href: &str) {
        let Some(base) = self.doc_data.as_ref().map(|d| d.html_url.clone()) else {
            return;
        };
        match base.resolve_relative(raw_href) {
            Ok(next) => {
                if next.is_same_document_as(&base) && next.fragment().is_some() {
                    // Same-document fragment scrolling is documented as partial/deferred in Phase 8.
                    return;
                }
                if let Err(err) = self.loader.policy().validate_url(&next) {
                    let id = self.alloc_nav_id();
                    self.show_error_page(id, next.as_str(), "Blocked Link", &err.to_string(), true);
                } else {
                    let _ = self.start_navigation_url(&next, true);
                }
            }
            Err(err) => {
                let id = self.alloc_nav_id();
                self.show_error_page(id, raw_href, "Invalid Link URL", &err.to_string(), true);
            }
        }
    }

    fn save_scroll_to_history(&mut self) {
        self.history.update_current_scroll(
            self.viewport.document_scroll.x,
            self.viewport.document_scroll.y,
        );
    }

    fn sync_chrome_state(&mut self) {
        self.chrome.can_go_back = self.history.can_go_back();
        self.chrome.can_go_forward = self.history.can_go_forward();
    }
}
