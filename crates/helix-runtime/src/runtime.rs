//! Top-level [`BrowserRuntime`] orchestrating navigation, document lifecycle,
//! CSS loading, input dispatch, hit testing, scrolling, frame scheduling, and Chrome UI.

use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use helix_core::{Color, OriginGenerator, Point, Rect, Size};
use helix_css::Stylesheet;
use helix_dom::{Document, NodeId};
use helix_events::{Event, EventInit};
use helix_html::{IncrementalHtmlParser, ParseStep};
use helix_js::JsValue;
use helix_js_bindings::ConsoleEntry;
use helix_js_runtime::{
    classify_script_element, DiscoveredScript, DocumentJsRuntime, JsDiagnostic, JsDiagnosticKind,
    NativeEventInit, PendingNavigationCommand, ScriptExecutionMode,
};
use helix_layout::{LayoutEngine, LayoutOutput};
use helix_network::{
    validate_js_fetch_request, CorsFetchParams, FetchEvent, FetchOptions, FetchRequest, HelixUrl,
    HttpMethod, NetworkError, ResourceKind, ResourceLoader, SchemePolicy, WakeCallback,
};
use helix_paint::{
    BorderRadii, ClipRegion, DisplayItem, DisplayList, DisplayListBuilder, PaintCommand,
    ParleyTextShaper, Transform2D,
};
use helix_security::{
    classify_origin_address_space, evaluate_mixed_content, validate_cors_response, CorsMode,
    CredentialsMode, CspPolicySet, CspViolation, MixedContentDecision, PrivateNetworkPolicy,
    SubresourceCategory,
};
use helix_style::{ComputedStyleMap, StyleResolver, Viewport};

use crate::chrome_render::{build_chrome_display_list, build_new_tab_display_list};
use crate::chrome_ui::{
    build_error_page_html, resolve_omnibox_or_search, ActiveOverlay, BookmarkItem,
    BrowserChromeState, ChromeAction, ChromeHitTarget, CursorHint, SidebarTab, TabUiInfo,
    WindowCommand, DEFAULT_CHROME_HEIGHT, NEW_TAB_TITLE, NEW_TAB_URL,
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
    /// Number of classic JavaScript scripts executed on the main thread.
    pub scripts_executed: usize,
    /// Number of JS diagnostics (syntax/runtime/network/limit/unsupported) recorded.
    pub js_errors: usize,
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

struct PendingScript {
    order: usize,
    mode: ScriptExecutionMode,
    url: HelixUrl,
    source: Option<String>,
    error: Option<String>,
}

struct ActiveDocumentData {
    doc: Rc<RefCell<Document>>,
    html_url: HelixUrl,
    stylesheet_sources: Vec<String>,
    parsed_stylesheets: Vec<Stylesheet>,
    styles: Option<ComputedStyleMap>,
    layout: Option<LayoutOutput>,
    content_display_list: Option<DisplayList>,
    pending_css: HashMap<u64, PendingStylesheet>,
    css_total: usize,
    css_received: usize,
    css_errors: usize,
    js_runtime: Option<DocumentJsRuntime>,
    ordered_scripts: Vec<DiscoveredScript>,
    pending_scripts: HashMap<u64, PendingScript>,
    fetched_scripts: HashMap<usize, Result<String, String>>,
    active_js_fetches: HashMap<u64, (u64, CredentialsMode)>, // request_id -> (js fetch_id, creds)
    scripts_total: usize,
    scripts_received: usize,
    scripts_executed: usize,
    scripts_ran: bool,
    paused_parser: Option<IncrementalHtmlParser<Document>>,
    waiting_blocking_script_req: Option<u64>,
    next_script_order: usize,
    fetch_linked_css: bool,
    csp: CspPolicySet,
    csp_violations: Vec<CspViolation>,
    doc_origin: helix_core::SecurityOrigin,
    meta_csp_synced: bool,
    warnings: Vec<String>,
}

impl Drop for ActiveDocumentData {
    fn drop(&mut self) {
        if let Some(ref mut parser) = self.paused_parser {
            parser.cancel();
        }
        self.paused_parser = None;
        self.waiting_blocking_script_req = None;
        if let Some(ref mut js) = self.js_runtime {
            js.dispose();
        }
    }
}

struct TabState {
    id: u64,
    session: Option<DocumentSession>,
    doc_data: Option<ActiveDocumentData>,
    history: SessionHistory,
    document_scroll: Point,
    container_scrolls: HashMap<NodeId, Point>,
    is_new_tab: bool,
    title: String,
    url: String,
    accent: Color,
    badge: String,
}

impl TabState {
    fn new_tab(id: u64, max_history: usize) -> Self {
        Self {
            id,
            session: None,
            doc_data: None,
            history: SessionHistory::new(max_history),
            document_scroll: Point::ZERO,
            container_scrolls: HashMap::new(),
            is_new_tab: true,
            title: String::from(NEW_TAB_TITLE),
            url: String::from(NEW_TAB_URL),
            accent: Color::rgb(0xe8, 0x5d, 0x3f),
            badge: String::from("H"),
        }
    }
}

/// Complete headless-testable browser runtime (zero `wgpu`, zero `winit`).
pub struct BrowserRuntime {
    limits: RuntimeLimits,
    loader: ResourceLoader,
    origin_gen: OriginGenerator,
    shaper: ParleyTextShaper,
    next_nav_id: u64,
    next_req_id: u64,
    next_tab_id: u64,
    tabs: Vec<TabState>,
    active_tab: usize,
    session: Option<DocumentSession>,
    doc_data: Option<ActiveDocumentData>,
    /// Session history stack (`Back` / `Forward` / `Reload`) for the active tab.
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
    pending_window_cmd: Option<WindowCommand>,
    last_tabstrip_click: Option<Instant>,
    last_content_click: Option<(Instant, Option<NodeId>)>,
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
            next_tab_id: 2,
            tabs: vec![TabState::new_tab(1, limits.max_navigation_history)],
            active_tab: 0,
            session: None,
            doc_data: None,
            history: SessionHistory::new(limits.max_navigation_history),
            viewport: BrowserViewport::new(width, height, scale_factor, DEFAULT_CHROME_HEIGHT),
            input: InputState::new(),
            chrome: BrowserChromeState::new(DEFAULT_CHROME_HEIGHT),
            scheduler: FrameScheduler::new(),
            last_warnings: Vec::new(),
            pending_window_cmd: None,
            last_tabstrip_click: None,
            last_content_click: None,
            stale_events_dropped: 0,
            dom_events_dispatched: 0,
            layout_passes: 0,
            style_passes: 0,
        };
        rt.sync_chrome_state();
        rt.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
        rt
    }

    /// Borrows the active [`DocumentSession`], if any.
    pub fn session(&self) -> Option<&DocumentSession> {
        self.session.as_ref()
    }

    /// Borrows the active [`Document`], if parsed.
    pub fn document(&self) -> Option<Ref<'_, Document>> {
        self.doc_data.as_ref().map(|d| d.doc.borrow())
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

    /// Returns console log entries captured from the active document's JS runtime.
    pub fn js_console_logs(&self) -> Vec<ConsoleEntry> {
        self.doc_data
            .as_ref()
            .and_then(|d| d.js_runtime.as_ref())
            .map_or_else(Vec::new, DocumentJsRuntime::console_entries)
    }

    /// Returns categorized JS diagnostics captured from the active document's JS runtime.
    pub fn js_diagnostics(&self) -> &[JsDiagnostic] {
        self.doc_data
            .as_ref()
            .and_then(|d| d.js_runtime.as_ref())
            .map_or(&[], DocumentJsRuntime::diagnostics)
    }

    /// Evaluates classic JavaScript in the active document's isolated realm on the main thread.
    ///
    /// # Errors
    /// Returns [`JsDiagnostic`] if no active JS runtime exists or execution fails.
    pub fn eval_js(&mut self, source: &str) -> Result<JsValue, JsDiagnostic> {
        let Some(js) = self.doc_data.as_mut().and_then(|d| d.js_runtime.as_mut()) else {
            return Err(JsDiagnostic::new(
                JsDiagnosticKind::Cancelled,
                "no active document JavaScript runtime",
            ));
        };
        let res = js.eval_script(source, "eval");
        self.apply_js_invalidation();
        res
    }

    /// Returns frame scheduling and timing diagnostics.
    pub const fn frame_diagnostics(&self) -> &FrameDiagnostics {
        self.scheduler.diagnostics()
    }

    /// Returns the active [`RuntimeLimits`].
    pub const fn limits(&self) -> RuntimeLimits {
        self.limits
    }

    /// Takes a pending OS window command emitted by frameless Browser Chrome controls.
    pub fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.pending_window_cmd.take()
    }

    /// Returns the suggested OS cursor icon for the current hover region.
    pub fn cursor_hint(&self) -> CursorHint {
        self.chrome.cursor_hint()
    }

    /// Number of currently open tabs.
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Index of the active tab.
    pub const fn active_tab_index(&self) -> usize {
        self.active_tab
    }

    /// Opens a new tab displaying the New Tab Page (`helix://newtab`) and activates it.
    pub fn open_new_tab(&mut self) {
        self.save_active_tab();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let new_tab = TabState::new_tab(id, self.limits.max_navigation_history);
        self.tabs.push(new_tab);
        self.active_tab = self.tabs.len() - 1;
        self.load_active_tab();
        self.sync_chrome_state();
        self.chrome.address_focused = false;
        self.chrome.ntp_search_focused = false;
        self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
    }

    /// Switches to the tab at `index`, preserving scroll, history, and document state.
    pub fn select_tab(&mut self, index: usize) {
        if index >= self.tabs.len() || index == self.active_tab {
            return;
        }
        self.save_active_tab();
        self.active_tab = index;
        self.load_active_tab();
        self.sync_chrome_state();
        self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
    }

    /// Closes the tab at `index`. If it is the last tab, resets it to a fresh New Tab Page.
    pub fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            if let Some(ref mut sess) = self.session {
                sess.cancel();
            }
            self.session = None;
            self.doc_data = None;
            self.history = SessionHistory::new(self.limits.max_navigation_history);
            self.viewport.reset_scrolls();
            self.input.clear_document_nodes();
            self.tabs[0] = TabState::new_tab(self.tabs[0].id, self.limits.max_navigation_history);
            self.chrome.is_new_tab = true;
            self.chrome.is_loading = false;
            self.chrome.set_url(NEW_TAB_URL, true);
            self.chrome.set_page_title(NEW_TAB_TITLE, NEW_TAB_URL);
            self.sync_chrome_state();
            self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            return;
        }

        if index == self.active_tab {
            if let Some(ref mut sess) = self.session {
                sess.cancel();
            }
            self.tabs.remove(index);
            self.active_tab = index.min(self.tabs.len() - 1);
            self.load_active_tab();
        } else {
            if let Some(ref mut sess) = self.tabs[index].session {
                sess.cancel();
            }
            self.tabs.remove(index);
            if index < self.active_tab {
                self.active_tab -= 1;
            }
        }
        self.sync_chrome_state();
        self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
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
        self.sync_js_viewport_metrics();
        self.scheduler.invalidate(FrameUpdateKind::LayoutAndPaint);
    }

    /// Updates DPI device scale factor and triggers relayout.
    pub fn set_scale_factor(&mut self, scale_factor: f64) {
        let prev = self.viewport.scale_factor;
        self.viewport.set_scale_factor(scale_factor);
        self.sync_js_viewport_metrics();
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
        if raw_url.trim().eq_ignore_ascii_case(NEW_TAB_URL) {
            if let Some(ref mut prev) = self.session {
                prev.cancel();
            }
            let id = self.alloc_nav_id();
            self.session = None;
            self.doc_data = None;
            self.input.clear_document_nodes();
            self.viewport.reset_scrolls();
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.is_new_tab = true;
                tab.title = String::from(NEW_TAB_TITLE);
                tab.url = String::from(NEW_TAB_URL);
                tab.accent = Color::rgb(0xe8, 0x5d, 0x3f);
                tab.badge = String::from("H");
            }
            self.chrome.is_new_tab = true;
            self.chrome.is_loading = false;
            self.chrome.set_url(NEW_TAB_URL, true);
            self.chrome.set_page_title(NEW_TAB_TITLE, NEW_TAB_URL);
            self.sync_chrome_state();
            self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            return Ok(id);
        }
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.is_new_tab = false;
        }
        self.chrome.is_new_tab = false;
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
        let (loaded, errs, scripts_exec, js_errs, warns) =
            self.doc_data
                .as_ref()
                .map_or((0, 0, 0, 0, Vec::new()), |d| {
                    let je = d.js_runtime.as_ref().map_or(0, |j| j.diagnostics().len());
                    (
                        d.stylesheet_sources.len(),
                        d.css_errors,
                        d.scripts_executed,
                        je,
                        d.warnings.clone(),
                    )
                });
        Ok(NavigationOutcome {
            nav_id: sess.nav_id,
            url: sess.url.clone(),
            status_code: sess.status_code,
            title: sess.title.clone(),
            stylesheets_loaded: loaded,
            stylesheet_errors: errs,
            scripts_executed: scripts_exec,
            js_errors: js_errs,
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

    /// Cancels any active navigation in flight and signals its JS realm to stop immediately.
    pub fn stop(&mut self) {
        if let Some(ref mut sess) = self.session {
            if sess.state.is_loading() {
                sess.cancel();
                self.chrome.is_loading = false;
                if let Some(ref mut data) = self.doc_data {
                    if let Some(ref mut parser) = data.paused_parser {
                        parser.cancel();
                    }
                    data.paused_parser = None;
                    data.waiting_blocking_script_req = None;
                    if let Some(ref js) = data.js_runtime {
                        js.cancel_handle().cancel();
                    }
                }
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
        }
    }

    /// Returns all CSP violations recorded for the active document (enforcing & report-only).
    pub fn csp_violations(&self) -> &[CspViolation] {
        self.doc_data
            .as_ref()
            .map_or(&[], |d| d.csp_violations.as_slice())
    }

    /// Returns the earliest pending JS timer deadline so `helix-window` can use `ControlFlow::WaitUntil`.
    pub fn next_timer_deadline(&self) -> Option<Instant> {
        self.doc_data
            .as_ref()
            .and_then(|d| d.js_runtime.as_ref())
            .and_then(DocumentJsRuntime::next_timer_deadline)
    }

    /// Fires due JS timers (`setTimeout`/`setInterval`) on the main thread and applies invalidation.
    pub fn poll_timers(&mut self) -> usize {
        let ran = self
            .doc_data
            .as_mut()
            .and_then(|d| d.js_runtime.as_mut())
            .map_or(0, |js| js.poll_due_timers(Instant::now()));
        if ran > 0 {
            self.apply_js_invalidation();
        }
        ran
    }

    /// Drains completed background network events, strictly discarding stale `NavigationId`s.
    pub fn poll_events(&mut self) {
        for ev in self.loader.drain_events() {
            self.process_fetch_event(ev);
        }
        let _ = self.poll_timers();
    }

    /// Handles a platform-agnostic window input event, routing Chrome controls before Web Content.
    #[allow(clippy::too_many_lines)]
    pub fn handle_input(&mut self, event: &InputEvent) {
        match event {
            InputEvent::ModifiersChanged(m) => {
                self.input.modifiers = *m;
            }
            InputEvent::FocusChanged(false) => {
                let mut redraw = false;
                if self.chrome.address_focused || self.chrome.ntp_search_focused {
                    self.chrome.address_focused = false;
                    self.chrome.address_selected_all = false;
                    self.chrome.ntp_search_focused = false;
                    self.chrome.ntp_search_selected_all = false;
                    redraw = true;
                }
                if redraw {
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
                let win = self.viewport.logical_window_size();
                let sb_count = self.sidebar_entry_count();
                let next_chrome = self
                    .chrome
                    .hit_test_full(win.width, win.height, sb_count, logical)
                    .or_else(|| {
                        if self.chrome.is_new_tab {
                            self.chrome
                                .hit_test_ntp(self.viewport.content_viewport_rect(), logical)
                        } else {
                            None
                        }
                    });
                if next_chrome != self.chrome.hovered {
                    self.chrome.hovered = next_chrome;
                    self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                }
                if next_chrome.is_some() || self.chrome.is_new_tab {
                    if self.input.set_hovered(None) {
                        self.scheduler
                            .invalidate(FrameUpdateKind::FullStyleAndLayout);
                    }
                    return;
                }
                if let Some(doc_pt) = self.logical_to_zoomed_document(logical) {
                    let hit = self.hit_test_doc_point(doc_pt);
                    let target_node = hit.as_ref().and_then(|h| h.node_id);
                    if self.input.set_hovered(target_node) {
                        self.scheduler
                            .invalidate(FrameUpdateKind::FullStyleAndLayout);
                    }
                    let mut ev = NativeEventInit::simple("mousemove", true, true);
                    ev.kind = "mouse";
                    ev.client_x = f64::from(logical.x);
                    ev.client_y = f64::from(logical.y);
                    self.dispatch_native_dom_event(target_node, &ev);
                }
            }
            InputEvent::PointerDown { button, x, y } => {
                self.input.pointer_phys = (*x, *y);
                if *button == MouseButton::Left {
                    self.input.left_down = true;
                }
                let logical = self.viewport.physical_to_logical(*x, *y);
                let win = self.viewport.logical_window_size();
                let sb_count = self.sidebar_entry_count();
                if let Some(hit) = self
                    .chrome
                    .hit_test_full(win.width, win.height, sb_count, logical)
                {
                    if let ChromeHitTarget::SidebarEntry(idx) = hit {
                        self.activate_sidebar_entry(idx);
                        return;
                    }
                    if hit == ChromeHitTarget::TabStripEmpty && *button == MouseButton::Left {
                        let now = Instant::now();
                        let is_double = self.last_tabstrip_click.is_some_and(|prev| {
                            now.duration_since(prev) <= Duration::from_millis(350)
                        });
                        self.last_tabstrip_click = if is_double { None } else { Some(now) };
                        self.chrome.address_focused = false;
                        self.chrome.ntp_search_focused = false;
                        self.chrome.overlay = ActiveOverlay::None;
                        self.pending_window_cmd = Some(if is_double {
                            WindowCommand::ToggleMaximize
                        } else {
                            WindowCommand::StartDrag
                        });
                        self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                        return;
                    }
                    self.last_tabstrip_click = None;
                    if let Some(action) = self
                        .chrome
                        .handle_click_full(win.width, win.height, sb_count, logical)
                    {
                        self.execute_chrome_action(action);
                        return;
                    }
                }
                self.last_tabstrip_click = None;
                let mut chrome_changed = false;
                if self.chrome.overlay != ActiveOverlay::None {
                    self.chrome.overlay = ActiveOverlay::None;
                    chrome_changed = true;
                }
                if self.chrome.address_focused {
                    self.chrome.address_focused = false;
                    self.chrome.address_selected_all = false;
                    chrome_changed = true;
                }
                if self.chrome.is_new_tab {
                    let vp_rect = self.viewport.content_viewport_rect();
                    if let Some(action) = self.chrome.handle_ntp_click(vp_rect, logical) {
                        self.execute_chrome_action(action);
                        return;
                    }
                    if self.chrome.ntp_search_focused {
                        self.chrome.ntp_search_focused = false;
                        self.chrome.ntp_search_selected_all = false;
                        chrome_changed = true;
                    }
                    if chrome_changed {
                        self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                    }
                    return;
                }
                if chrome_changed {
                    self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                }
                if let Some(doc_pt) = self.logical_to_zoomed_document(logical) {
                    let hit = self.hit_test_doc_point(doc_pt);
                    let target_node = hit.as_ref().and_then(|h| h.node_id);
                    let prev_focused = self.input.focused();
                    let mut restyle = false;
                    restyle |= self.input.set_active(target_node);
                    restyle |= self.input.set_focused(target_node);
                    if restyle {
                        self.scheduler
                            .invalidate(FrameUpdateKind::FullStyleAndLayout);
                    }
                    if prev_focused != target_node {
                        if let Some(old_f) = prev_focused {
                            self.dispatch_dom_event(Some(old_f), "blur", false, false);
                        }
                        if let Some(new_f) = target_node {
                            self.dispatch_dom_event(Some(new_f), "focus", false, false);
                        }
                    }
                    let mut ev = NativeEventInit::simple("mousedown", true, true);
                    ev.kind = "mouse";
                    ev.client_x = f64::from(logical.x);
                    ev.client_y = f64::from(logical.y);
                    self.dispatch_native_dom_event(target_node, &ev);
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
                let win = self.viewport.logical_window_size();
                if self
                    .chrome
                    .hit_test_full(win.width, win.height, self.sidebar_entry_count(), logical)
                    .is_some()
                    || self.chrome.is_new_tab
                {
                    return;
                }
                if let Some(doc_pt) = self.logical_to_zoomed_document(logical) {
                    let hit = self.hit_test_doc_point(doc_pt);
                    let target_node = hit.as_ref().and_then(|h| h.node_id);
                    let mut up_ev = NativeEventInit::simple("mouseup", true, true);
                    up_ev.kind = "mouse";
                    up_ev.client_x = f64::from(logical.x);
                    up_ev.client_y = f64::from(logical.y);
                    self.dispatch_native_dom_event(target_node, &up_ev);
                    if prev_active.is_some() && prev_active == target_node {
                        let mut click_ev = NativeEventInit::simple("click", true, true);
                        click_ev.kind = "mouse";
                        click_ev.client_x = f64::from(logical.x);
                        click_ev.client_y = f64::from(logical.y);
                        let allow_default = self.dispatch_native_dom_event(target_node, &click_ev);
                        let now = Instant::now();
                        let is_dbl = self.last_content_click.is_some_and(|(t, n)| {
                            n == target_node && now.duration_since(t) <= Duration::from_millis(400)
                        });
                        if is_dbl {
                            self.last_content_click = None;
                            let mut dbl_ev = NativeEventInit::simple("dblclick", true, true);
                            dbl_ev.kind = "mouse";
                            dbl_ev.client_x = f64::from(logical.x);
                            dbl_ev.client_y = f64::from(logical.y);
                            self.dispatch_native_dom_event(target_node, &dbl_ev);
                        } else {
                            self.last_content_click = Some((now, target_node));
                        }
                        if allow_default {
                            if let Some((_, raw_href)) = hit.and_then(|h| h.link_href) {
                                self.navigate_relative_href(&raw_href);
                            }
                        }
                    }
                }
            }
            InputEvent::Wheel(delta) => {
                if self.chrome.is_new_tab {
                    return;
                }
                let logical = self
                    .viewport
                    .physical_to_logical(self.input.pointer_phys.0, self.input.pointer_phys.1);
                let mut scrolled = false;
                if let Some(doc_pt) = self.logical_to_zoomed_document(logical) {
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
                if self.chrome.ntp_search_focused {
                    if let Some(action) =
                        self.chrome
                            .handle_ntp_search_key(key, text.as_deref(), *modifiers)
                    {
                        self.execute_chrome_action(action);
                    }
                    return;
                }
                if !self.chrome.is_new_tab && self.handle_scroll_key(key) {
                    return;
                }
                let mut kev = NativeEventInit::simple("keydown", true, true);
                kev.kind = "keyboard";
                kev.key = format!("{key:?}");
                kev.ctrl_key = modifiers.ctrl;
                kev.shift_key = modifiers.shift;
                kev.alt_key = modifiers.alt;
                kev.meta_key = modifiers.logo;
                self.dispatch_native_dom_event(self.input.focused(), &kev);
                if let Some(txt) = text.as_deref().filter(|s| !s.is_empty()) {
                    let mut iev = NativeEventInit::simple("input", true, false);
                    iev.kind = "input";
                    txt.clone_into(&mut iev.data);
                    self.dispatch_native_dom_event(self.input.focused(), &iev);
                }
            }
            InputEvent::KeyUp { key, modifiers } => {
                self.input.modifiers = *modifiers;
                if !self.chrome.address_focused {
                    let mut kev = NativeEventInit::simple("keyup", true, true);
                    kev.kind = "keyboard";
                    kev.key = format!("{key:?}");
                    kev.ctrl_key = modifiers.ctrl;
                    kev.shift_key = modifiers.shift;
                    kev.alt_key = modifiers.alt;
                    kev.meta_key = modifiers.logo;
                    self.dispatch_native_dom_event(self.input.focused(), &kev);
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
            let need_style = matches!(
                update,
                FrameUpdateKind::FullStyleAndLayout | FrameUpdateKind::StyleAndPaint
            ) || data.styles.is_none();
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
                for parsed in &data.parsed_stylesheets {
                    resolver = resolver.with_author_stylesheet(parsed.clone());
                }
                match resolver.compute_document_with_state(&data.doc.borrow(), &self.input) {
                    Ok(map) => {
                        if update == FrameUpdateKind::StyleAndPaint {
                            if let Some(ref mut lo) = data.layout {
                                lo.box_tree.refresh_styles(&data.doc.borrow(), &map);
                            }
                        }
                        data.styles = Some(map);
                        self.style_passes += 1;
                    }
                    Err(err) => {
                        data.warnings.push(format!("style error: {err}"));
                    }
                }
            }

            let need_layout = matches!(
                update,
                FrameUpdateKind::FullStyleAndLayout | FrameUpdateKind::LayoutAndPaint
            ) || data.layout.is_none();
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
                        .layout_document_with_measurer(&data.doc.borrow(), styles, &self.shaper)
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
                || matches!(
                    update,
                    FrameUpdateKind::PaintOnly | FrameUpdateKind::StyleAndPaint
                )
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

        // 1. Web Content or New Tab Page strictly fenced beneath Browser Chrome toolbar.
        let vp_rect = self.viewport.content_viewport_rect();
        if self.chrome.is_new_tab {
            items.extend(build_new_tab_display_list(&self.chrome, vp_rect));
        } else {
            let z = self.chrome.zoom_factor.clamp(0.5, 2.0);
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
            if (z - 1.0).abs() > 0.001 {
                items.push(DisplayItem {
                    command: PaintCommand::PushTransform(Transform2D::scale(z, z)),
                    bounds: Rect::ZERO,
                });
            }
            if let Some(dl) = self
                .doc_data
                .as_ref()
                .and_then(|d| d.content_display_list.as_ref())
            {
                items.extend(dl.items().iter().cloned());
            }
            if (z - 1.0).abs() > 0.001 {
                items.push(DisplayItem {
                    command: PaintCommand::PopTransform,
                    bounds: Rect::ZERO,
                });
            }
            items.push(DisplayItem {
                command: PaintCommand::PopTransform,
                bounds: Rect::ZERO,
            });
            items.push(DisplayItem {
                command: PaintCommand::PopClip,
                bounds: Rect::ZERO,
            });
        }

        // 2. Isolated Browser Chrome (tab strip, toolbar, bookmarks bar, sidebar, overlays) on top.
        items.extend(build_chrome_display_list(
            &self.chrome,
            win_logical.width,
            win_logical.height,
            self.history.entries(),
        ));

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
        if let Some(ref mut old_data) = self.doc_data {
            if let Some(ref mut js) = old_data.js_runtime {
                js.dispose();
            }
        }
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.is_new_tab = false;
            url.as_str().clone_into(&mut tab.url);
            if let Some(host) = url.host_str() {
                let first = host
                    .trim_start_matches("www.")
                    .chars()
                    .next()
                    .map_or('W', |c| c.to_ascii_uppercase());
                tab.badge = first.to_string();
                tab.accent = Color::rgb(0x42, 0x85, 0xf4);
            }
        }
        self.chrome.is_new_tab = false;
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
            ResourceKind::Script => self.handle_script_response(ev),
            ResourceKind::Fetch => self.handle_js_fetch_response(ev),
            _ => {}
        }
    }

    fn handle_js_fetch_response(&mut self, ev: FetchEvent) {
        let Some(ref mut data) = self.doc_data else {
            return;
        };
        let Some((fetch_id, creds)) = data.active_js_fetches.remove(&ev.request_id) else {
            return;
        };
        let Some(ref mut js) = data.js_runtime else {
            return;
        };
        let outcome = match ev.result {
            Err(NetworkError::Cancelled) => return,
            Err(err) => Err(err.to_string()),
            Ok(resp) => {
                let doc_origin = js.origin.clone();
                let resp_origin = resp.final_url.origin(&mut self.origin_gen);
                let pairs: Vec<(String, String)> = resp
                    .headers
                    .iter()
                    .map(|h| (h.name.clone(), h.value.clone()))
                    .collect();
                let decision = validate_cors_response(
                    &doc_origin,
                    &resp_origin,
                    CorsMode::Cors,
                    creds,
                    &pairs,
                );
                if decision.exposed_to_js {
                    Ok(helix_js_runtime::fetch_bindings::JsFetchOutcome {
                        url: resp.final_url.as_str().to_owned(),
                        status: resp.status,
                        status_text: resp.status_text,
                        headers: decision.exposed_headers,
                        body: resp.body,
                    })
                } else {
                    Err(decision
                        .denial_reason
                        .unwrap_or_else(|| String::from("CORS blocked response")))
                }
            }
        };
        js.complete_fetch(fetch_id, outcome);
        self.apply_js_invalidation();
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
                let mut csp = CspPolicySet::new();
                for h in &resp.headers {
                    if h.name.eq_ignore_ascii_case("content-security-policy") {
                        csp.add_header(&h.value, false);
                    } else if h
                        .name
                        .eq_ignore_ascii_case("content-security-policy-report-only")
                    {
                        csp.add_header(&h.value, true);
                    }
                }
                self.install_html_document(
                    nav_id,
                    resp.final_url,
                    Some(resp.status),
                    &html,
                    Vec::new(),
                    csp,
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
        csp: CspPolicySet,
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
        if is_error_page {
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
            let mut warnings = Vec::new();
            if let Some(err) = parsed.aborted {
                warnings.push(format!("HTML parse aborted: {err}"));
            }
            let origin = url.origin(&mut self.origin_gen);
            let doc_id = doc.id();
            let shared_doc = Rc::new(RefCell::new(doc));
            self.sync_session_and_chrome(nav_id, &url, status_code, &origin, doc_id, &title, true);
            let initial_parsed: Vec<Stylesheet> = initial_sheets
                .iter()
                .map(|s| Stylesheet::parse_with_limits(s, self.limits.css))
                .collect();
            self.doc_data = Some(ActiveDocumentData {
                doc: shared_doc,
                html_url: url,
                stylesheet_sources: initial_sheets,
                parsed_stylesheets: initial_parsed,
                styles: None,
                layout: None,
                content_display_list: None,
                pending_css: HashMap::new(),
                css_total: 0,
                css_received: 0,
                css_errors: 0,
                js_runtime: None,
                ordered_scripts: Vec::new(),
                pending_scripts: HashMap::new(),
                fetched_scripts: HashMap::new(),
                active_js_fetches: HashMap::new(),
                scripts_total: 0,
                scripts_received: 0,
                scripts_executed: 0,
                scripts_ran: false,
                paused_parser: None,
                waiting_blocking_script_req: None,
                next_script_order: 0,
                fetch_linked_css: false,
                csp: CspPolicySet::new(),
                csp_violations: Vec::new(),
                doc_origin: origin,
                meta_csp_synced: true,
                warnings,
            });
            self.finalize_document_resources();
            return;
        }

        let origin = url.origin(&mut self.origin_gen);
        let shared_doc = Rc::new(RefCell::new(Document::with_limits(self.limits.dom)));
        let doc_id = shared_doc.borrow().id();
        self.sync_session_and_chrome(nav_id, &url, status_code, &origin, doc_id, "", false);

        let mut warnings = Vec::new();
        let initial_parsed: Vec<Stylesheet> = initial_sheets
            .iter()
            .map(|s| Stylesheet::parse_with_limits(s, self.limits.css))
            .collect();

        let mut js_runtime = None;
        if let Some(tok) = self.session.as_ref().map(DocumentSession::cancel_token) {
            match DocumentJsRuntime::with_document(
                nav_id.0,
                Rc::clone(&shared_doc),
                url.clone(),
                origin.clone(),
                tok,
                self.limits.js,
            ) {
                Ok(mut rt_js) => {
                    let sz = self.viewport.content_size_css();
                    rt_js.set_viewport_metrics(sz.width, sz.height, self.viewport.scale_factor);
                    rt_js.set_author_stylesheets(initial_parsed.clone());
                    rt_js.set_csp_eval_allowed(csp.allows_eval());
                    js_runtime = Some(rt_js);
                }
                Err(err) => {
                    warnings.push(format!("JS runtime init failed: {err}"));
                }
            }
        }

        let parser = IncrementalHtmlParser::new(
            html.to_owned(),
            Document::with_limits(self.limits.dom),
            helix_html::ParseOptions {
                limits: self.limits.dom,
                ..helix_html::ParseOptions::default()
            },
        );
        self.doc_data = Some(ActiveDocumentData {
            doc: shared_doc,
            html_url: url,
            stylesheet_sources: initial_sheets,
            parsed_stylesheets: initial_parsed,
            styles: None,
            layout: None,
            content_display_list: None,
            pending_css: HashMap::new(),
            css_total: 0,
            css_received: 0,
            css_errors: 0,
            js_runtime,
            ordered_scripts: Vec::new(),
            pending_scripts: HashMap::new(),
            fetched_scripts: HashMap::new(),
            active_js_fetches: HashMap::new(),
            scripts_total: 0,
            scripts_received: 0,
            scripts_executed: 0,
            scripts_ran: false,
            paused_parser: Some(parser),
            waiting_blocking_script_req: None,
            next_script_order: 0,
            fetch_linked_css,
            csp,
            csp_violations: Vec::new(),
            doc_origin: origin,
            meta_csp_synced: false,
            warnings,
        });

        self.drive_html_parser();
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_session_and_chrome(
        &mut self,
        nav_id: NavigationId,
        url: &HelixUrl,
        status_code: Option<u16>,
        origin: &helix_core::SecurityOrigin,
        doc_id: helix_dom::DocumentId,
        title: &str,
        is_error_page: bool,
    ) {
        if let Some(ref mut sess) = self.session {
            if sess.nav_id == nav_id {
                sess.document_id = Some(doc_id);
                sess.url = url.clone();
                sess.origin = origin.clone();
                sess.status_code = status_code;
                title.clone_into(&mut sess.title);
                sess.is_error_page = is_error_page;
            }
        } else {
            let mut s = DocumentSession::new(nav_id, url.clone(), origin.clone());
            s.document_id = Some(doc_id);
            title.clone_into(&mut s.title);
            s.is_error_page = is_error_page;
            let _ = s.transition(DocumentLifecycleState::Loading);
            let _ = s.transition(DocumentLifecycleState::Parsing);
            self.session = Some(s);
        }
        self.history.update_current_title(title.to_owned());
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if !is_error_page {
                tab.is_new_tab = false;
            }
            url.as_str().clone_into(&mut tab.url);
            tab.title = if title.trim().is_empty() {
                url.host_str()
                    .map_or_else(|| url.as_str().to_owned(), ToOwned::to_owned)
            } else {
                title.trim().to_owned()
            };
        }
        self.chrome.is_new_tab = false;
        self.chrome.set_url(url.as_str(), false);
        self.chrome.set_page_title(title, url.as_str());
    }

    #[allow(clippy::too_many_lines)]
    fn drive_html_parser(&mut self) {
        let Some(nav_id) = self.session.as_ref().map(|s| s.nav_id) else {
            return;
        };
        let Some(token) = self.session.as_ref().map(DocumentSession::cancel_token) else {
            return;
        };

        loop {
            let step = {
                let Some(ref mut data) = self.doc_data else {
                    return;
                };
                if data.waiting_blocking_script_req.is_some() {
                    return;
                }
                let Some(mut parser) = data.paused_parser.take() else {
                    return;
                };
                let live = std::mem::replace(&mut *data.doc.borrow_mut(), Document::new());
                parser.swap_sink(live);
                let step = parser.step_until_script();
                let updated = parser.swap_sink(Document::new());
                *data.doc.borrow_mut() = updated;
                data.paused_parser = Some(parser);
                step
            };

            match step {
                ParseStep::ScriptReady(script_node) => {
                    let next_order = self.doc_data.as_ref().map_or(0, |d| d.next_script_order);
                    if next_order >= self.limits.js.max_scripts_per_document {
                        if let Some(ref mut data) = self.doc_data {
                            if let Some(ref mut js) = data.js_runtime {
                                js.push_diagnostic(JsDiagnostic::new(
                                    JsDiagnosticKind::ResourceLimitExceeded,
                                    format!(
                                        "script limit ({}) reached; skipping remaining scripts",
                                        self.limits.js.max_scripts_per_document
                                    ),
                                ));
                            }
                        }
                        continue;
                    }
                    let (classified, script_nonce, url_for_fetch) = {
                        let Some(ref mut data) = self.doc_data else {
                            return;
                        };
                        if !data.meta_csp_synced {
                            sync_meta_csp(data);
                        }
                        let doc = data.doc.borrow();
                        let nonce = doc
                            .get_attribute(script_node, "nonce")
                            .map(ToOwned::to_owned);
                        let res =
                            classify_script_element(&doc, script_node, &data.html_url, next_order);
                        (res, nonce, data.html_url.clone())
                    };
                    let sc = match classified {
                        Ok(Some(s)) => s,
                        Ok(None) => continue,
                        Err(diag) => {
                            if let Some(ref mut data) = self.doc_data {
                                if let Some(ref mut js) = data.js_runtime {
                                    js.push_diagnostic(diag);
                                }
                            }
                            continue;
                        }
                    };
                    if let Some(ref mut data) = self.doc_data {
                        data.next_script_order = next_order + 1;
                    }
                    match sc.mode {
                        ScriptExecutionMode::ClassicInline => {
                            if let Some(ref mut data) = self.doc_data {
                                let dec = data.csp.check_inline_script(
                                    &sc.inline_source,
                                    script_nonce.as_deref(),
                                );
                                data.csp_violations.extend(dec.violations);
                                if dec.allowed {
                                    execute_script_with_doc_write(data, &sc, None);
                                } else {
                                    let msg = String::from("CSP blocked inline <script> execution");
                                    data.warnings.push(msg.clone());
                                    if let Some(ref mut js) = data.js_runtime {
                                        js.push_diagnostic(JsDiagnostic::new(
                                            JsDiagnosticKind::ResourceLimitExceeded,
                                            msg,
                                        ));
                                    }
                                }
                            }
                        }
                        ScriptExecutionMode::ClassicExternal => {
                            let Some(raw_script_url) = sc.src_url.clone() else {
                                continue;
                            };
                            let Some(script_url) = check_subresource_security(
                                self.doc_data.as_mut(),
                                &raw_script_url,
                                SubresourceCategory::Script,
                            ) else {
                                continue;
                            };
                            if let Err(err) = helix_network::validate_subresource_url(
                                &url_for_fetch,
                                &script_url,
                                self.loader.policy(),
                            ) {
                                let msg = format!("blocked script '{script_url}': {err}");
                                if let Some(ref mut data) = self.doc_data {
                                    data.warnings.push(msg.clone());
                                    if let Some(ref mut js) = data.js_runtime {
                                        js.record_network_error(script_url.as_str(), msg);
                                    }
                                }
                                continue;
                            }
                            let req_id = self.alloc_req_id();
                            let req = FetchRequest {
                                nav_id: nav_id.0,
                                request_id: req_id,
                                url: script_url.clone(),
                                method: HttpMethod::Get,
                                kind: ResourceKind::Script,
                                cancel: token.clone(),
                            };
                            if let Some(ref mut data) = self.doc_data {
                                data.scripts_total += 1;
                                data.pending_scripts.insert(
                                    req_id,
                                    PendingScript {
                                        order: sc.order,
                                        mode: sc.mode,
                                        url: script_url.clone(),
                                        source: None,
                                        error: None,
                                    },
                                );
                                data.waiting_blocking_script_req = Some(req_id);
                            }
                            if let Err(err) = self.loader.spawn_fetch(req) {
                                let msg = format!("failed scheduling script '{script_url}': {err}");
                                if let Some(ref mut data) = self.doc_data {
                                    data.warnings.push(msg.clone());
                                    if let Some(ref mut js) = data.js_runtime {
                                        js.record_network_error(script_url.as_str(), msg);
                                    }
                                    data.pending_scripts.remove(&req_id);
                                    data.waiting_blocking_script_req = None;
                                    data.scripts_total = data.scripts_total.saturating_sub(1);
                                }
                                continue;
                            }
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
                            return;
                        }
                        ScriptExecutionMode::ClassicDefer | ScriptExecutionMode::ClassicAsync => {
                            let Some(raw_script_url) = sc.src_url.clone() else {
                                continue;
                            };
                            let Some(script_url) = check_subresource_security(
                                self.doc_data.as_mut(),
                                &raw_script_url,
                                SubresourceCategory::Script,
                            ) else {
                                continue;
                            };
                            if let Err(err) = helix_network::validate_subresource_url(
                                &url_for_fetch,
                                &script_url,
                                self.loader.policy(),
                            ) {
                                let msg = format!("blocked script '{script_url}': {err}");
                                if let Some(ref mut data) = self.doc_data {
                                    data.warnings.push(msg.clone());
                                    if let Some(ref mut js) = data.js_runtime {
                                        js.record_network_error(script_url.as_str(), msg);
                                    }
                                    data.fetched_scripts
                                        .insert(sc.order, Err(String::from("blocked by policy")));
                                }
                                continue;
                            }
                            let req_id = self.alloc_req_id();
                            let req = FetchRequest {
                                nav_id: nav_id.0,
                                request_id: req_id,
                                url: script_url.clone(),
                                method: HttpMethod::Get,
                                kind: ResourceKind::Script,
                                cancel: token.clone(),
                            };
                            if let Some(ref mut data) = self.doc_data {
                                data.ordered_scripts.push(sc.clone());
                                data.scripts_total += 1;
                                data.pending_scripts.insert(
                                    req_id,
                                    PendingScript {
                                        order: sc.order,
                                        mode: sc.mode,
                                        url: script_url.clone(),
                                        source: None,
                                        error: None,
                                    },
                                );
                            }
                            if let Err(err) = self.loader.spawn_fetch(req) {
                                let msg = format!("failed scheduling script '{script_url}': {err}");
                                if let Some(ref mut data) = self.doc_data {
                                    data.warnings.push(msg.clone());
                                    if let Some(ref mut js) = data.js_runtime {
                                        js.record_network_error(script_url.as_str(), msg);
                                    }
                                    data.pending_scripts.remove(&req_id);
                                    data.scripts_total = data.scripts_total.saturating_sub(1);
                                    data.fetched_scripts.insert(sc.order, Err(err.to_string()));
                                }
                            }
                        }
                        ScriptExecutionMode::Module => {
                            if let Some(ref mut data) = self.doc_data {
                                data.ordered_scripts.push(sc);
                            }
                        }
                    }
                }
                ParseStep::Finished | ParseStep::Aborted(_) => {
                    if let Some(ref mut data) = self.doc_data {
                        if let Some(parser) = data.paused_parser.take() {
                            let res = parser.finish();
                            if let Some(err) = res.aborted {
                                data.warnings.push(format!("HTML parse aborted: {err}"));
                            }
                        }
                        if let Some(ref js) = data.js_runtime {
                            js.reset_doc_write_depth();
                        }
                    }
                    break;
                }
            }
        }

        let (title, doc_url, fetch_css, links, mut warnings) = {
            let Some(ref data) = self.doc_data else {
                return;
            };
            let doc = data.doc.borrow();
            let title = extract_document_title(&doc);
            let (links, warns) = if data.fetch_linked_css {
                discover_stylesheet_links(
                    &doc,
                    &data.html_url,
                    self.limits.max_stylesheets_per_document,
                )
            } else {
                (Vec::new(), Vec::new())
            };
            (
                title,
                data.html_url.clone(),
                data.fetch_linked_css,
                links,
                warns,
            )
        };
        if let Some(ref mut sess) = self.session {
            if sess.nav_id == nav_id {
                sess.title.clone_from(&title);
            }
        }
        self.history.update_current_title(title.clone());
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.title = if title.trim().is_empty() {
                doc_url
                    .host_str()
                    .map_or_else(|| doc_url.as_str().to_owned(), ToOwned::to_owned)
            } else {
                title.trim().to_owned()
            };
        }
        self.chrome.set_page_title(&title, doc_url.as_str());

        let mut pending_css = HashMap::new();
        if fetch_css && !links.is_empty() {
            for (order, raw_css_url) in links.into_iter().enumerate() {
                let Some(css_url) = check_subresource_security(
                    self.doc_data.as_mut(),
                    &raw_css_url,
                    SubresourceCategory::Stylesheet,
                ) else {
                    continue;
                };
                if let Err(err) = helix_network::validate_subresource_url(
                    &doc_url,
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
                    cancel: token.clone(),
                };
                if let Err(err) = self.loader.spawn_fetch(req) {
                    warnings.push(format!("failed scheduling stylesheet: {err}"));
                    pending_css.remove(&req_id);
                }
            }
        }

        let ready = {
            let Some(ref mut data) = self.doc_data else {
                return;
            };
            data.warnings.extend(warnings);
            data.css_total = pending_css.len();
            data.pending_css = pending_css;
            data.css_received >= data.css_total && data.scripts_received >= data.scripts_total
        };
        if ready {
            self.finalize_document_resources();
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
        let ready = {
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
            data.paused_parser.is_none()
                && data.css_received >= data.css_total
                && data.scripts_received >= data.scripts_total
        };
        if ready {
            self.finalize_document_resources();
        }
    }

    fn handle_script_response(&mut self, ev: FetchEvent) {
        let mut resume_parser = false;
        let ready = {
            let Some(ref mut data) = self.doc_data else {
                return;
            };
            let Some(mut slot) = data.pending_scripts.remove(&ev.request_id) else {
                return;
            };
            let is_blocking = data.waiting_blocking_script_req == Some(ev.request_id);
            let mut cancelled = false;
            match ev.result {
                Ok(resp) if resp.status < 400 => {
                    let is_js_mime = resp
                        .content_type
                        .as_ref()
                        .is_none_or(|m| m.is_javascript() || m.essence == "text/plain");
                    if is_js_mime {
                        slot.source = Some(resp.text_lossy());
                        data.fetched_scripts
                            .insert(slot.order, Ok(slot.source.clone().unwrap_or_default()));
                    } else {
                        let msg = format!(
                            "script '{}' rejected unexpected MIME type '{}'",
                            slot.url,
                            resp.content_type
                                .as_ref()
                                .map_or("unknown", |m| m.essence.as_str())
                        );
                        slot.error = Some(msg.clone());
                        if let Some(ref mut js) = data.js_runtime {
                            js.record_network_error(slot.url.as_str(), msg);
                        }
                        data.fetched_scripts
                            .insert(slot.order, Err(String::from("bad mime")));
                    }
                }
                Ok(resp) => {
                    let msg = format!("script '{}' returned HTTP {}", slot.url, resp.status);
                    slot.error = Some(msg.clone());
                    if let Some(ref mut js) = data.js_runtime {
                        js.record_network_error(slot.url.as_str(), msg);
                    }
                    data.fetched_scripts
                        .insert(slot.order, Err(format!("HTTP {}", resp.status)));
                }
                Err(NetworkError::Cancelled) => {
                    cancelled = true;
                }
                Err(err) => {
                    let msg = format!("script '{}' failed: {err}", slot.url);
                    slot.error = Some(msg.clone());
                    if let Some(ref mut js) = data.js_runtime {
                        js.record_network_error(slot.url.as_str(), msg);
                    }
                    data.fetched_scripts
                        .insert(slot.order, Err(err.to_string()));
                }
            }
            if is_blocking {
                data.waiting_blocking_script_req = None;
                data.scripts_received += 1;
                if !cancelled {
                    if let Some(ref src) = slot.source {
                        let dummy = DiscoveredScript {
                            order: slot.order,
                            mode: slot.mode,
                            src_url: Some(slot.url.clone()),
                            inline_source: String::new(),
                            label: slot.url.as_str().to_owned(),
                        };
                        execute_script_with_doc_write(data, &dummy, Some(src));
                    }
                    resume_parser = data.paused_parser.is_some();
                }
                false
            } else {
                if data.scripts_ran && slot.mode == ScriptExecutionMode::ClassicAsync {
                    if let (Some(ref src), Some(ref mut js)) = (&slot.source, &mut data.js_runtime)
                    {
                        if js.execute_external_classic(src, slot.url.as_str()).is_ok() {
                            data.scripts_executed += 1;
                        }
                    }
                }
                data.scripts_received += 1;
                data.paused_parser.is_none()
                    && data.css_received >= data.css_total
                    && data.scripts_received >= data.scripts_total
            }
        };
        if resume_parser {
            self.drive_html_parser();
        } else if ready {
            self.finalize_document_resources();
        }
    }

    fn finalize_document_resources(&mut self) {
        if let Some(ref mut data) = self.doc_data {
            let mut ordered_css: Vec<PendingStylesheet> =
                data.pending_css.drain().map(|(_, v)| v).collect();
            ordered_css.sort_by_key(|p| p.order);
            for item in ordered_css {
                if let Some(css_text) = item.css_text {
                    let parsed = Stylesheet::parse_with_limits(&css_text, self.limits.css);
                    data.parsed_stylesheets.push(parsed);
                    data.stylesheet_sources.push(css_text);
                }
            }
            if let Some(ref js) = data.js_runtime {
                js.set_author_stylesheets(data.parsed_stylesheets.clone());
            }
            if !data.scripts_ran {
                data.scripts_ran = true;
                if let Some(ref mut js) = data.js_runtime {
                    // 1. Classic inline & external scripts (plus async arrived) in document order.
                    for sc in &data.ordered_scripts {
                        match sc.mode {
                            ScriptExecutionMode::ClassicInline => {
                                if js.execute_inline_classic(sc).is_ok() {
                                    data.scripts_executed += 1;
                                }
                            }
                            ScriptExecutionMode::ClassicExternal
                            | ScriptExecutionMode::ClassicAsync => {
                                if let Some(Ok(src)) = data.fetched_scripts.get(&sc.order) {
                                    if js.execute_external_classic(src, &sc.label).is_ok() {
                                        data.scripts_executed += 1;
                                    }
                                }
                            }
                            ScriptExecutionMode::Module => {
                                js.handle_module_script(sc);
                            }
                            ScriptExecutionMode::ClassicDefer => {}
                        }
                    }
                    // 2. Deferred classic scripts execute strictly after classic blocking scripts.
                    for sc in &data.ordered_scripts {
                        if sc.mode == ScriptExecutionMode::ClassicDefer {
                            if let Some(Ok(src)) = data.fetched_scripts.get(&sc.order) {
                                if js.execute_external_classic(src, &sc.label).is_ok() {
                                    data.scripts_executed += 1;
                                }
                            }
                        }
                    }
                    let _ = js.perform_microtask_checkpoint();
                    let load_ev = NativeEventInit::simple("load", false, false);
                    let _ = js.dispatch_native_event(None, &load_ev);
                }
            }
        }
        self.apply_js_invalidation();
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
        self.install_html_document(
            nav_id,
            safe_url,
            None,
            &html,
            Vec::new(),
            CspPolicySet::new(),
            true,
            false,
        );
        self.chrome.set_url(raw_url, true);
        self.chrome.is_loading = false;
        self.chrome.is_new_tab = false;
        self.sync_chrome_state();
        self.scheduler
            .invalidate(FrameUpdateKind::FullStyleAndLayout);
    }

    #[allow(clippy::too_many_lines)]
    fn execute_chrome_action(&mut self, action: ChromeAction) {
        match action {
            ChromeAction::NavigateInput(text) => {
                let target = resolve_omnibox_or_search(&text, self.chrome.search_engine);
                let _ = self.navigate(&target);
            }
            ChromeAction::NavigateUrl(url) => {
                let _ = self.navigate(&url);
            }
            ChromeAction::Back => {
                let _ = self.go_back();
            }
            ChromeAction::Forward => {
                let _ = self.go_forward();
            }
            ChromeAction::Reload => {
                if !self.chrome.is_new_tab {
                    let _ = self.reload();
                }
            }
            ChromeAction::Stop => self.stop(),
            ChromeAction::NewTab => self.open_new_tab(),
            ChromeAction::SelectTab(idx) => {
                self.chrome.overlay = ActiveOverlay::None;
                self.select_tab(idx);
            }
            ChromeAction::CloseTab(idx) => self.close_tab(idx),
            ChromeAction::ToggleBookmark => {
                let url = self.chrome.active_url.clone();
                if url == NEW_TAB_URL || url.is_empty() {
                    return;
                }
                if let Some(pos) = self.chrome.bookmarks.iter().position(|b| b.url == url) {
                    self.chrome.bookmarks.remove(pos);
                    self.chrome.is_bookmarked = false;
                } else {
                    let title = if self.chrome.active_title.is_empty() {
                        url.clone()
                    } else {
                        self.chrome.active_title.clone()
                    };
                    self.chrome.bookmarks.push(BookmarkItem {
                        title,
                        url,
                        accent: Color::rgb(0x7b, 0x7c, 0xf7),
                    });
                    self.chrome.is_bookmarked = true;
                }
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            ChromeAction::ToggleBookmarksBar => {
                self.chrome.show_bookmarks_bar = !self.chrome.show_bookmarks_bar;
                self.update_chrome_dimensions();
            }
            ChromeAction::ToggleSidebar => {
                self.chrome.sidebar_open = !self.chrome.sidebar_open;
                self.update_chrome_dimensions();
            }
            ChromeAction::SetSidebarTab(tab) => {
                self.chrome.sidebar_tab = tab;
                self.chrome.sidebar_open = true;
                self.chrome.overlay = ActiveOverlay::None;
                self.update_chrome_dimensions();
            }
            ChromeAction::ToggleOverlay(ov) => {
                self.chrome.overlay = if self.chrome.overlay == ov {
                    ActiveOverlay::None
                } else {
                    ov
                };
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            ChromeAction::CloseOverlay => {
                self.chrome.overlay = ActiveOverlay::None;
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            ChromeAction::ZoomIn => {
                self.chrome.zoom_factor = (self.chrome.zoom_factor + 0.1).min(2.0);
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            ChromeAction::ZoomOut => {
                self.chrome.zoom_factor = (self.chrome.zoom_factor - 0.1).max(0.5);
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            ChromeAction::ZoomReset => {
                self.chrome.zoom_factor = 1.0;
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            ChromeAction::SetSearchEngine(engine) => {
                self.chrome.search_engine = engine;
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            ChromeAction::SetNtpTheme(theme) => {
                self.chrome.ntp_theme = theme;
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            ChromeAction::ToggleNtpShortcuts => {
                self.chrome.show_ntp_shortcuts = !self.chrome.show_ntp_shortcuts;
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            ChromeAction::SetNtpPage(page) => {
                self.chrome.ntp_page = page.min(self.chrome.ntp_page_count().saturating_sub(1));
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
            ChromeAction::WindowCmd(cmd) => {
                self.pending_window_cmd = Some(cmd);
            }
            ChromeAction::RedrawOnly => {
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
            }
        }
    }

    fn handle_global_shortcut(&mut self, key: &KeyCode, m: crate::input::Modifiers) -> bool {
        match key {
            KeyCode::Character(c) if m.ctrl && c.eq_ignore_ascii_case("l") => {
                self.chrome.focus_address_bar();
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
                true
            }
            KeyCode::Character(c) if m.ctrl && c.eq_ignore_ascii_case("t") => {
                self.open_new_tab();
                true
            }
            KeyCode::Character(c) if m.ctrl && c.eq_ignore_ascii_case("w") => {
                let idx = self.active_tab;
                self.close_tab(idx);
                true
            }
            KeyCode::Character(c) if m.ctrl && c.eq_ignore_ascii_case("r") => {
                if !self.chrome.is_new_tab {
                    let _ = self.reload();
                }
                true
            }
            KeyCode::Character(c) if m.ctrl && c.eq_ignore_ascii_case("d") => {
                self.execute_chrome_action(ChromeAction::ToggleBookmark);
                true
            }
            KeyCode::Character(c) if m.ctrl && m.shift && c.eq_ignore_ascii_case("b") => {
                self.execute_chrome_action(ChromeAction::ToggleBookmarksBar);
                true
            }
            KeyCode::Character(c) if m.ctrl && c.eq_ignore_ascii_case("h") => {
                self.execute_chrome_action(ChromeAction::SetSidebarTab(SidebarTab::History));
                true
            }
            KeyCode::Character(c) if m.ctrl && (c == "=" || c == "+") => {
                self.execute_chrome_action(ChromeAction::ZoomIn);
                true
            }
            KeyCode::Character(c) if m.ctrl && c == "-" => {
                self.execute_chrome_action(ChromeAction::ZoomOut);
                true
            }
            KeyCode::Character(c) if m.ctrl && c == "0" => {
                self.execute_chrome_action(ChromeAction::ZoomReset);
                true
            }
            KeyCode::Tab if m.ctrl => {
                let n = self.tabs.len();
                if n > 1 {
                    let next = if m.shift {
                        (self.active_tab + n - 1) % n
                    } else {
                        (self.active_tab + 1) % n
                    };
                    self.select_tab(next);
                }
                true
            }
            KeyCode::F5 => {
                if !self.chrome.is_new_tab {
                    let _ = self.reload();
                }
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
            KeyCode::Escape if self.chrome.overlay != ActiveOverlay::None => {
                self.chrome.overlay = ActiveOverlay::None;
                self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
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
            &data.doc.borrow(),
            &lo.box_tree,
            &lo.fragment_tree,
            &scrolls,
            doc_pt,
            self.limits.paint,
        )
    }

    fn sync_js_viewport_metrics(&self) {
        if let Some(js) = self.doc_data.as_ref().and_then(|d| d.js_runtime.as_ref()) {
            let sz = self.viewport.content_size_css();
            js.set_viewport_metrics(sz.width, sz.height, self.viewport.scale_factor);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn apply_js_invalidation(&mut self) {
        let (flags, pending_nav, pending_fetches) = self
            .doc_data
            .as_mut()
            .and_then(|d| d.js_runtime.as_mut())
            .map_or_else(Default::default, |js| {
                (
                    js.take_invalidation(),
                    js.take_pending_navigation(),
                    js.take_pending_fetches(),
                )
            });
        if flags.title {
            if let Some(ref data) = self.doc_data {
                let new_title = data.doc.borrow().title();
                let url_str = data.html_url.as_str().to_owned();
                if let Some(ref mut sess) = self.session {
                    sess.title.clone_from(&new_title);
                }
                self.history.update_current_title(new_title.clone());
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    if !new_title.trim().is_empty() {
                        new_title.trim().clone_into(&mut tab.title);
                    }
                }
                self.chrome.set_page_title(&new_title, &url_str);
            }
        }
        if flags.layout || flags.stylesheets {
            self.scheduler
                .invalidate(FrameUpdateKind::FullStyleAndLayout);
        } else if flags.style {
            self.scheduler.invalidate(FrameUpdateKind::StyleAndPaint);
        } else if flags.paint {
            self.scheduler.invalidate(FrameUpdateKind::PaintOnly);
        }
        if flags.paint && !flags.style && !flags.layout && !flags.stylesheets {
            self.scheduler.invalidate(FrameUpdateKind::PaintOnly);
        }
        if !pending_fetches.is_empty() {
            let nav_id = self.session.as_ref().map_or(0, |s| s.nav_id.0);
            let doc_url = self
                .doc_data
                .as_ref()
                .map_or_else(HelixUrl::about_blank, |d| d.html_url.clone());
            for pf in pending_fetches {
                let Some(checked_url) = check_subresource_security(
                    self.doc_data.as_mut(),
                    &pf.url,
                    SubresourceCategory::Fetch,
                ) else {
                    if let Some(ref mut js) =
                        self.doc_data.as_mut().and_then(|d| d.js_runtime.as_mut())
                    {
                        js.complete_fetch(
                            pf.fetch_id,
                            Err(String::from("blocked by CSP or Mixed Content policy")),
                        );
                    }
                    continue;
                };
                if let Err(err) =
                    validate_js_fetch_request(&doc_url, &checked_url, self.loader.policy())
                {
                    if let Some(ref mut js) =
                        self.doc_data.as_mut().and_then(|d| d.js_runtime.as_mut())
                    {
                        js.complete_fetch(pf.fetch_id, Err(err.to_string()));
                    }
                    continue;
                }
                let req_id = self.alloc_req_id();
                let doc_origin = self
                    .doc_data
                    .as_ref()
                    .and_then(|d| d.js_runtime.as_ref())
                    .map_or_else(|| self.origin_gen.new_opaque(), |js| js.origin.clone());
                let doc_space = classify_origin_address_space(&doc_origin);
                if let Some(ref mut data) = self.doc_data {
                    data.active_js_fetches
                        .insert(req_id, (pf.fetch_id, pf.credentials));
                }
                let req = FetchRequest {
                    nav_id,
                    request_id: req_id,
                    url: checked_url,
                    method: pf.method,
                    kind: ResourceKind::Fetch,
                    cancel: pf.cancel.token(),
                };
                let opts = FetchOptions {
                    headers: pf.headers,
                    body: pf.body,
                    origin_header: pf.origin_header,
                    cors: Some(CorsFetchParams {
                        doc_origin,
                        cors_mode: CorsMode::Cors,
                        credentials: pf.credentials,
                        doc_address_space: doc_space,
                        pna_policy: PrivateNetworkPolicy::Enforce,
                    }),
                };
                if let Err(err) = self.loader.spawn_fetch_with_options(req, opts) {
                    if let Some(ref mut data) = self.doc_data {
                        data.active_js_fetches.remove(&req_id);
                        if let Some(ref mut js) = data.js_runtime {
                            js.complete_fetch(pf.fetch_id, Err(err.to_string()));
                        }
                    }
                }
            }
        }
        if let Some(nav_cmd) = pending_nav {
            match nav_cmd {
                PendingNavigationCommand::Assign(url) => {
                    let _ = self.navigate(&url);
                }
                PendingNavigationCommand::Replace(raw) => {
                    if let Ok(u) = HelixUrl::parse(&raw) {
                        if self.loader.policy().validate_url(&u).is_ok() {
                            let _ = self.start_navigation_url(&u, false);
                        }
                    }
                }
                PendingNavigationCommand::Reload => {
                    let _ = self.reload();
                }
            }
        }
    }

    fn dispatch_native_dom_event(
        &mut self,
        target: Option<NodeId>,
        init: &NativeEventInit,
    ) -> bool {
        let Some(ref mut data) = self.doc_data else {
            return true;
        };
        self.dom_events_dispatched += 1;
        let allow_default = if let Some(ref mut js) = data.js_runtime {
            js.dispatch_native_event(target, init)
        } else if let Some(node) = target {
            let mut ev = Event::new(
                &init.event_type,
                EventInit {
                    bubbles: init.bubbles,
                    cancelable: init.cancelable,
                    composed: false,
                },
            );
            data.doc
                .borrow_mut()
                .dispatch_event(node, &mut ev, |_d, _e, _id| {})
                .unwrap_or(true)
        } else {
            true
        };
        self.apply_js_invalidation();
        allow_default
    }

    fn dispatch_dom_event(
        &mut self,
        target: Option<NodeId>,
        event_type: &str,
        bubbles: bool,
        cancelable: bool,
    ) -> bool {
        let init = NativeEventInit::simple(event_type, bubbles, cancelable);
        self.dispatch_native_dom_event(target, &init)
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

    fn save_active_tab(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.session = self.session.take();
            tab.doc_data = self.doc_data.take();
            tab.history = std::mem::replace(
                &mut self.history,
                SessionHistory::new(self.limits.max_navigation_history),
            );
            tab.document_scroll = self.viewport.document_scroll;
            tab.container_scrolls = std::mem::take(&mut self.viewport.container_scrolls);
        }
    }

    fn load_active_tab(&mut self) {
        self.input.clear_document_nodes();
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            self.session = tab.session.take();
            self.doc_data = tab.doc_data.take();
            self.history = std::mem::replace(
                &mut tab.history,
                SessionHistory::new(self.limits.max_navigation_history),
            );
            self.viewport.document_scroll = tab.document_scroll;
            self.viewport.container_scrolls = std::mem::take(&mut tab.container_scrolls);
            let url = tab.url.clone();
            let title = tab.title.clone();
            self.chrome.is_new_tab = tab.is_new_tab;
            self.chrome.is_loading = self.session.as_ref().is_some_and(|s| s.state.is_loading());
            self.chrome.set_url(&url, true);
            self.chrome.set_page_title(&title, &url);
            if let Some(ref data) = self.doc_data {
                if let Some(ref lo) = data.layout {
                    self.viewport.update_content_bounds(&lo.fragment_tree);
                }
            }
        }
    }

    fn update_chrome_dimensions(&mut self) {
        let next_h = self.chrome.expected_height();
        let next_r = self.chrome.right_inset();
        let changed = (self.chrome.height - next_h).abs() > 0.01
            || (self.viewport.content_right_inset - next_r).abs() > 0.01;
        self.chrome.height = next_h;
        self.viewport.chrome_height = next_h;
        self.viewport.content_right_inset = next_r;
        if changed && !self.chrome.is_new_tab {
            self.scheduler.invalidate(FrameUpdateKind::LayoutAndPaint);
        } else {
            self.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
        }
    }

    fn logical_to_zoomed_document(&self, logical: Point) -> Option<Point> {
        let doc = self.viewport.logical_to_document(logical)?;
        let z = self.chrome.zoom_factor.clamp(0.5, 2.0);
        Some(Point::new(doc.x / z, doc.y / z))
    }

    fn sidebar_entry_count(&self) -> usize {
        if !self.chrome.sidebar_open {
            return 0;
        }
        match self.chrome.sidebar_tab {
            SidebarTab::Bookmarks => self.chrome.bookmarks.len(),
            SidebarTab::History => self.history.len(),
            SidebarTab::Info => 4,
        }
    }

    fn activate_sidebar_entry(&mut self, idx: usize) {
        let target = match self.chrome.sidebar_tab {
            SidebarTab::Bookmarks => self.chrome.bookmarks.get(idx).map(|b| b.url.clone()),
            SidebarTab::History => {
                let entries = self.history.entries();
                entries
                    .get(entries.len().saturating_sub(1 + idx))
                    .map(|e| e.url.as_str().to_owned())
            }
            SidebarTab::Info => None,
        };
        if let Some(url) = target {
            let _ = self.navigate(&url);
        }
    }

    fn sync_chrome_state(&mut self) {
        self.chrome.can_go_back = self.history.can_go_back();
        self.chrome.can_go_forward = self.history.can_go_forward();
        self.chrome.active_tab = self.active_tab.min(self.tabs.len().saturating_sub(1));
        self.chrome.tabs.clear();
        for (idx, tab) in self.tabs.iter().enumerate() {
            let loading = if idx == self.active_tab {
                self.session.as_ref().is_some_and(|s| s.state.is_loading())
            } else {
                tab.session.as_ref().is_some_and(|s| s.state.is_loading())
            };
            self.chrome.tabs.push(TabUiInfo {
                id: tab.id,
                title: tab.title.clone(),
                url: tab.url.clone(),
                is_loading: loading,
                is_new_tab: tab.is_new_tab,
                accent: tab.accent,
                badge: tab.badge.clone(),
            });
        }
        let cur_url = self.chrome.active_url.clone();
        self.chrome.is_bookmarked = self.chrome.bookmarks.iter().any(|b| b.url == cur_url);
    }
}

fn sync_meta_csp(data: &mut ActiveDocumentData) {
    let mut found = Vec::new();
    {
        let doc = data.doc.borrow();
        for node in doc.descendants_preorder(doc.root()) {
            if matches!(
                doc.element_name(node),
                Some((helix_html::Namespace::Html, "meta"))
            ) {
                let is_csp = doc
                    .get_attribute(node, "http-equiv")
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case("content-security-policy"));
                if is_csp {
                    if let Some(content) = doc.get_attribute(node, "content") {
                        found.push(content.to_owned());
                    }
                }
            }
        }
    }
    if !found.is_empty() {
        for raw in found {
            data.csp.add_meta_policy(&raw);
        }
        let allow_eval = data.csp.allows_eval();
        if let Some(ref mut js) = data.js_runtime {
            js.set_csp_eval_allowed(allow_eval);
        }
    }
    data.meta_csp_synced = true;
}

fn check_subresource_security(
    data_opt: Option<&mut ActiveDocumentData>,
    raw_url: &HelixUrl,
    category: SubresourceCategory,
) -> Option<HelixUrl> {
    let data = data_opt?;
    let parsed_raw = url::Url::parse(raw_url.as_str()).ok()?;
    let effective_url = match evaluate_mixed_content(
        &data.doc_origin,
        &parsed_raw,
        category,
        data.csp.should_upgrade_insecure_requests(),
    ) {
        MixedContentDecision::Allow => raw_url.clone(),
        MixedContentDecision::UpgradeToHttps(u) => HelixUrl::parse(u.as_str()).ok()?,
        MixedContentDecision::Block(reason) => {
            data.warnings.push(reason.clone());
            if let Some(ref mut js) = data.js_runtime {
                js.record_network_error(raw_url.as_str(), reason);
            }
            return None;
        }
    };
    let parsed_eff = url::Url::parse(effective_url.as_str()).ok()?;
    let dec = match category {
        SubresourceCategory::Script => data.csp.check_script_url(&data.doc_origin, &parsed_eff),
        SubresourceCategory::Stylesheet => data.csp.check_style_url(&data.doc_origin, &parsed_eff),
        SubresourceCategory::Fetch => data.csp.check_connect(&data.doc_origin, &parsed_eff),
        SubresourceCategory::Font => data.csp.check_font(&data.doc_origin, &parsed_eff),
        SubresourceCategory::Image | SubresourceCategory::Media => {
            data.csp.check_img(&data.doc_origin, &parsed_eff)
        }
        SubresourceCategory::Object => data.csp.check_object(&data.doc_origin, &parsed_eff),
        SubresourceCategory::Navigation => return Some(effective_url),
    };
    data.csp_violations.extend(dec.violations);
    if !dec.allowed {
        let msg = format!("CSP blocked {category:?} resource '{effective_url}'");
        data.warnings.push(msg.clone());
        if let Some(ref mut js) = data.js_runtime {
            js.record_network_error(effective_url.as_str(), msg);
        }
        return None;
    }
    Some(effective_url)
}

fn execute_script_with_doc_write(
    data: &mut ActiveDocumentData,
    script: &DiscoveredScript,
    external_source: Option<&str>,
) {
    let Some(ref mut js) = data.js_runtime else {
        return;
    };
    js.set_parser_insertion_open(true);
    let ok = if let Some(src) = external_source {
        js.execute_external_classic(src, &script.label).is_ok()
    } else {
        js.execute_inline_classic(script).is_ok()
    };
    if ok {
        data.scripts_executed += 1;
    }
    js.set_parser_insertion_open(false);
    let writes = js.take_pending_document_writes();
    if !writes.is_empty() {
        let combined = writes.concat();
        if let Some(ref mut parser) = data.paused_parser {
            if let Err(err) = parser.insert_at_insertion_point(&combined) {
                js.push_diagnostic(JsDiagnostic::new(
                    JsDiagnosticKind::ResourceLimitExceeded,
                    format!("document.write rejected: {err}"),
                ));
            }
        }
    }
}
