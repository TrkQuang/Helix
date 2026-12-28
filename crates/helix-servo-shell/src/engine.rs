//! Servo `0.9.0` engine adapter isolated behind `#![forbid(unsafe_code)]`.
//!
//! Owns exactly one `Servo` instance and one shared `Rc<SoftwareRenderingContext>`
//! reused across all browser tabs (`WebView`s).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dpi::PhysicalSize;
use helix_adblock::{HelixResourceType, HelixShieldsService, ShieldsStatsSnapshot};
use helix_core::OriginGenerator;
use helix_sandbox::{
    apply_renderer_self_hardening, AppContainerProcessSpawner, AppContainerProfile,
    AppContainerProfileConfig, ContentProcessSpawnRequest, SandboxConfig, SpawnedSandboxedProcess,
};
use helix_security::RendererCapabilities;
use servo::{
    AllowOrDenyRequest, ClipboardDelegate, Code, ColorPicker, CompositionEvent, CompositionState,
    ConsoleLogLevel, ContextMenu, ContextMenuAction, ContextMenuElementInformationFlags, Cursor,
    DeviceIntPoint, DeviceIntRect, DeviceIntSize, DevicePoint, EmbedderControl, EmbedderControlId,
    EventLoopWaker, FilePicker, InputEvent, Key, KeyState, LoadStatus, Location, Modifiers,
    MouseButton, MouseButtonAction, MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent,
    NamedKey, NavigationRequest, RenderingContext, RgbColor, SelectElement,
    SelectElementOptionOrOptgroup, Servo, ServoBuilder, ServoDelegate, SimpleDialog,
    SoftwareRenderingContext, StringRequest, WebResourceLoad, WebResourceResponse, WebView,
    WebViewBuilder, WebViewDelegate, WebViewId, WebViewPoint, WheelDelta, WheelEvent, WheelMode,
};
use url::Url;
use winit::event::{ElementState, MouseButton as WinitButton, MouseScrollDelta};
use winit::keyboard::{
    Key as WinitKey, KeyCode as WinitKeyCode, ModifiersState, NamedKey as WinitNamedKey,
    PhysicalKey,
};

use crate::metrics::ShellMetricsSnapshot;
use crate::security::HelixNavigationGate;
use crate::tabs::TabRegistry;
use crate::types::{
    CapturedScreenshot, FrameLifecycleState, NavigationDecision, ServoShellConfig, ServoShellError,
    ServoTabEvent, ServoTabId, TabLoadStatus,
};

/// Shared wake signal triggered by Servo's background threads.
#[derive(Clone)]
pub(crate) struct SignalWaker {
    flag: Arc<AtomicBool>,
    callback: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl SignalWaker {
    pub(crate) fn new(
        flag: Arc<AtomicBool>,
        callback: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        Self { flag, callback }
    }
}

impl EventLoopWaker for SignalWaker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Self {
            flag: Arc::clone(&self.flag),
            callback: self.callback.clone(),
        })
    }

    fn wake(&self) {
        // Coalesce repeated background wake signals until `poll()` resets `self.flag`,
        // avoiding flooding the Win32/winit message queue with duplicate `EngineReady` events.
        if !self.flag.swap(true, Ordering::AcqRel) {
            if let Some(ref cb) = self.callback {
                cb();
            }
        }
    }
}

const MAX_PENDING_EVENTS: usize = 4096;
const MAX_DESTROYED_TRACKED: usize = 512;

/// Reads plain Unicode text from the OS clipboard (`clipboard-win` on Windows).
pub fn read_clipboard_text() -> Option<String> {
    #[cfg(windows)]
    {
        clipboard_win::get_clipboard_string().ok()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Writes plain Unicode text to the OS clipboard (`clipboard-win` on Windows).
pub fn write_clipboard_text(text: &str) -> bool {
    #[cfg(windows)]
    {
        clipboard_win::set_clipboard_string(text).is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        false
    }
}

/// Clears the OS clipboard (`clipboard-win` on Windows).
pub fn clear_clipboard_text() {
    #[cfg(windows)]
    {
        let _ = clipboard_win::set_clipboard_string("");
    }
}

struct HelixClipboardDelegate;

impl ClipboardDelegate for HelixClipboardDelegate {
    fn clear(&self, _webview: WebView) {
        clear_clipboard_text();
    }

    fn get_text(&self, _webview: WebView, request: StringRequest) {
        request.success(read_clipboard_text().unwrap_or_default());
    }

    fn set_text(&self, _webview: WebView, new_contents: String) {
        let _ = write_clipboard_text(&new_contents);
    }
}

/// Shared interior state accessible from [`HelixWebViewDelegate`] callbacks.
struct DelegateState {
    webview_to_tab: HashMap<WebViewId, ServoTabId>,
    destroyed_tabs: HashSet<ServoTabId>,
    destroyed_order: VecDeque<ServoTabId>,
    stop_requested: HashSet<ServoTabId>,
    pending_events: VecDeque<ServoTabEvent>,
    // Collapse rapid favicon updates to one snapshot per live tab per poll.
    favicon_changes: HashSet<ServoTabId>,
    pending_popups: Vec<(ServoTabId, WebView, Option<String>)>,
    gate: HelixNavigationGate,
    dirty_frame: bool,
    frame_ready_dirty: bool,
    last_cursor: Cursor,
    frame_ready_tabs: HashSet<ServoTabId>,
    first_render_at: HashMap<ServoTabId, Instant>,
    /// Shared rendering context reused when handling `window.open` auxiliary tabs.
    shared_rc: Rc<dyn RenderingContext>,
    /// Shared Windows clipboard delegate attached to every WebView (tabs + popups).
    clipboard_delegate: Rc<HelixClipboardDelegate>,
    /// Reference to this delegate populated immediately after creation.
    self_delegate: Option<Rc<HelixWebViewDelegate>>,
    /// Next synthetic ID counter for auxiliary tabs pending registration.
    pending_tab_counter: u64,
    /// Engine launch timestamp for relative resource tracing.
    launch_start: Instant,
    /// Optional bounded resource-request trace logging to stderr.
    trace_resources: bool,
    /// Only emit `ServoTabEvent::NetworkEvent` when DevTools Network capture is active
    /// (prevents unnecessary event churn and chrome syncs when DevTools is closed).
    devtools_network_capture: bool,
    /// Live tabs currently reporting active CSS/JS/RAF animations.
    animating_tabs: HashSet<ServoTabId>,
    /// Number of resource requests logged so far (capped at 300).
    resource_trace_count: usize,
    /// Shared native Helix Shields service powering network blocking and cosmetic CSS.
    shields: Arc<HelixShieldsService>,
    /// Current document URL per live tab for first-party and cosmetic evaluation.
    tab_urls: HashMap<ServoTabId, String>,
    /// Blocked subresource count per live tab since its latest top-level navigation.
    tab_blocked_counts: HashMap<ServoTabId, u64>,
    /// Last document URL that received cosmetic CSS injection per live tab.
    tab_cosmetic_applied: HashMap<ServoTabId, String>,
    /// Currently active IME control ID so hiding a non-IME control never clobbers IME state.
    active_ime_control_id: Option<EmbedderControlId>,
    /// Monotonic correlation counter for active non-IME embedder controls.
    next_control_key: u64,
    /// Maps `(EmbedderControlId, control_key)` for `hide_embedder_control` lookups.
    active_control_keys: Vec<(EmbedderControlId, u64)>,
    /// Pending web context menu handles keyed by `control_key`.
    context_menus: HashMap<u64, ContextMenu>,
    /// Pending `<select>` dropdown handles keyed by `control_key`.
    select_controls: HashMap<u64, SelectElement>,
    /// Pending JS `alert`/`confirm`/`prompt` handles keyed by `control_key`.
    simple_dialogs: HashMap<u64, SimpleDialog>,
    /// Pending `<input type="file">` handles keyed by `control_key`.
    file_pickers: HashMap<u64, FilePicker>,
    /// Pending `<input type="color">` handles keyed by `control_key`.
    color_pickers: HashMap<u64, ColorPicker>,
}

impl DelegateState {
    fn register_control_key(&mut self, id: EmbedderControlId) -> u64 {
        self.next_control_key = self.next_control_key.wrapping_add(1).max(1);
        let key = self.next_control_key;
        if self.active_control_keys.len() >= 128 {
            self.active_control_keys.remove(0);
        }
        self.active_control_keys.push((id, key));
        key
    }

    fn take_control_key(&mut self, id: EmbedderControlId) -> Option<u64> {
        let pos = self
            .active_control_keys
            .iter()
            .position(|(cid, _)| *cid == id)?;
        Some(self.active_control_keys.swap_remove(pos).1)
    }
}

impl DelegateState {
    fn resolve_live_tab(&self, webview_id: WebViewId) -> Option<ServoTabId> {
        let tab_id = *self.webview_to_tab.get(&webview_id)?;
        if self.destroyed_tabs.contains(&tab_id) {
            return None;
        }
        Some(tab_id)
    }

    fn push_event(&mut self, ev: ServoTabEvent) {
        if self.pending_events.len() >= MAX_PENDING_EVENTS {
            let _ = self.pending_events.pop_front();
        }
        self.pending_events.push_back(ev);
    }

    fn mark_destroyed(&mut self, tab_id: ServoTabId) {
        if self.destroyed_tabs.insert(tab_id) {
            self.destroyed_order.push_back(tab_id);
            while self.destroyed_order.len() > MAX_DESTROYED_TRACKED {
                if let Some(old) = self.destroyed_order.pop_front() {
                    self.destroyed_tabs.remove(&old);
                }
            }
        }
    }
}

/// Shared delegate receiving process-level Servo notifications (e.g., loopback DevTools start).
struct HelixServoDelegate {
    events: Rc<RefCell<VecDeque<ServoTabEvent>>>,
    devtools_enabled: bool,
}

impl ServoDelegate for HelixServoDelegate {
    fn notify_devtools_server_started(&self, port: u16, _token: String) {
        if self.devtools_enabled {
            let mut evs = self.events.borrow_mut();
            if evs.len() >= MAX_PENDING_EVENTS {
                let _ = evs.pop_front();
            }
            evs.push_back(ServoTabEvent::DevToolsServerStarted { port });
        }
    }

    fn request_devtools_connection(&self, request: AllowOrDenyRequest) {
        // Security invariant: loopback remote DevTools stays disabled by default
        // (`devtools_server_enabled = false`, `devtools_enabled = false`). Because
        // Servo's `request_devtools_connection` does not supply a session token for
        // verification here, always deny inbound connections until an explicit
        // authenticated remote-DevTools flow is implemented.
        let _ = self.devtools_enabled;
        request.deny();
    }
}

struct HelixWebViewDelegate {
    state: Rc<RefCell<DelegateState>>,
}

impl WebViewDelegate for HelixWebViewDelegate {
    fn notify_favicon_changed(&self, webview: WebView) {
        let mut state = self.state.borrow_mut();
        if let Some(id) = state.resolve_live_tab(webview.id()) {
            state.favicon_changes.insert(id);
            state.dirty_frame = true;
        }
    }

    fn notify_url_changed(&self, webview: WebView, url: Url) {
        let mut st = self.state.borrow_mut();
        if let Some(tab_id) = st.resolve_live_tab(webview.id()) {
            let url_str = url.to_string();
            st.tab_urls.insert(tab_id, url_str.clone());
            st.push_event(ServoTabEvent::UrlChanged {
                tab_id,
                url: url_str,
            });
        }
    }

    fn notify_page_title_changed(&self, webview: WebView, title: Option<String>) {
        let mut st = self.state.borrow_mut();
        if let Some(tab_id) = st.resolve_live_tab(webview.id()) {
            st.push_event(ServoTabEvent::TitleChanged { tab_id, title });
        }
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        let cosmetic_check = {
            let mut st = self.state.borrow_mut();
            let Some(tab_id) = st.resolve_live_tab(webview.id()) else {
                return;
            };
            let mapped = match status {
                LoadStatus::Started => {
                    st.tab_cosmetic_applied.remove(&tab_id);
                    TabLoadStatus::Started
                }
                LoadStatus::HeadParsed => TabLoadStatus::HeadParsed,
                LoadStatus::Complete | LoadStatus::Stopped => {
                    st.stop_requested.remove(&tab_id);
                    if matches!(status, LoadStatus::Complete) {
                        TabLoadStatus::Complete
                    } else {
                        TabLoadStatus::Idle
                    }
                }
            };
            st.push_event(ServoTabEvent::LoadStatusChanged {
                tab_id,
                status: mapped,
            });
            if matches!(status, LoadStatus::HeadParsed | LoadStatus::Complete) {
                let doc_url = st.tab_urls.get(&tab_id).cloned();
                Some((tab_id, doc_url, Arc::clone(&st.shields)))
            } else {
                None
            }
        };

        if let Some((tab_id, cached_url, shields)) = cosmetic_check {
            let Some(doc_url) = cached_url.or_else(|| webview.url().map(|u| u.to_string())) else {
                return;
            };
            if !is_http_or_https_url(&doc_url) {
                return;
            }
            let already_applied = self
                .state
                .borrow()
                .tab_cosmetic_applied
                .get(&tab_id)
                .is_some_and(|u| u == &doc_url);
            if already_applied {
                return;
            }
            if !shields.is_shields_active_for_url(&doc_url)
                || !shields.config().cosmetic_filtering_enabled
            {
                return;
            }
            let plan = shields.cosmetic_plan_for_url(&doc_url);
            self.state
                .borrow_mut()
                .tab_cosmetic_applied
                .insert(tab_id, doc_url);
            if !plan.css_text.is_empty() {
                let js = build_cosmetic_injection_js(&plan.css_text);
                webview.evaluate_javascript(js, |_| {});
                shields.record_cosmetic_injection();
            }
        }
    }

    fn notify_history_changed(&self, webview: WebView, entries: Vec<Url>, current: usize) {
        let mut st = self.state.borrow_mut();
        if let Some(tab_id) = st.resolve_live_tab(webview.id()) {
            st.push_event(ServoTabEvent::HistoryChanged {
                tab_id,
                entries: entries.into_iter().map(|u| u.to_string()).collect(),
                current,
            });
        }
    }

    fn notify_cursor_changed(&self, webview: WebView, cursor: Cursor) {
        let mut st = self.state.borrow_mut();
        if st.resolve_live_tab(webview.id()).is_some() {
            st.last_cursor = cursor;
        }
    }

    fn notify_new_frame_ready(&self, webview: WebView) {
        let mut st = self.state.borrow_mut();
        if let Some(tab_id) = st.resolve_live_tab(webview.id()) {
            st.dirty_frame = true;
            st.frame_ready_dirty = true;
            st.frame_ready_tabs.insert(tab_id);
            st.first_render_at
                .entry(tab_id)
                .or_insert_with(Instant::now);
            st.push_event(ServoTabEvent::FrameReady { tab_id });
        }
    }

    fn notify_closed(&self, webview: WebView) {
        let mut st = self.state.borrow_mut();
        if let Some(tab_id) = st.resolve_live_tab(webview.id()) {
            st.push_event(ServoTabEvent::Closed { tab_id });
        }
    }

    fn notify_crashed(&self, webview: WebView, reason: String, _backtrace: Option<String>) {
        let mut st = self.state.borrow_mut();
        if let Some(tab_id) = st.resolve_live_tab(webview.id()) {
            st.push_event(ServoTabEvent::Crashed { tab_id, reason });
        }
    }

    fn request_navigation(&self, webview: WebView, request: NavigationRequest) {
        let (tab_id_opt, decision, raw_url) = {
            let st = self.state.borrow();
            let raw = request.url.to_string();
            let dec = st.gate.evaluate_url_str(&raw);
            (st.resolve_live_tab(webview.id()), dec, raw)
        };
        let Some(tab_id) = tab_id_opt else {
            request.deny();
            return;
        };
        match decision {
            NavigationDecision::Allow => request.allow(),
            NavigationDecision::InternalPage => {
                request.deny();
                let mut st = self.state.borrow_mut();
                st.push_event(ServoTabEvent::UrlChanged {
                    tab_id,
                    url: raw_url,
                });
            }
            NavigationDecision::Deny(reason) => {
                request.deny();
                let mut st = self.state.borrow_mut();
                st.push_event(ServoTabEvent::NavigationDenied {
                    tab_id,
                    url: raw_url,
                    reason,
                });
            }
        }
    }

    fn request_create_new(&self, parent_webview: WebView, request: servo::CreateNewWebViewRequest) {
        let (parent_id, rc, delegate_opt, clip_del) = {
            let st = self.state.borrow();
            let Some(pid) = st.resolve_live_tab(parent_webview.id()) else {
                return;
            };
            (
                pid,
                Rc::clone(&st.shared_rc),
                st.self_delegate.clone(),
                Rc::clone(&st.clipboard_delegate),
            )
        };
        let Some(delegate) = delegate_opt else {
            return;
        };
        // Attach the new auxiliary WebView to the SAME shared RenderingContext + clipboard delegate.
        let rc_dyn: Rc<dyn RenderingContext> = rc;
        let del_dyn: Rc<dyn WebViewDelegate> = delegate;
        let clip_dyn: Rc<dyn ClipboardDelegate> = clip_del;
        let new_wv = request
            .builder(rc_dyn)
            .delegate(del_dyn)
            .clipboard_delegate(clip_dyn)
            .build();
        let initial_url = new_wv.url().map(|u| u.to_string());
        let mut st = self.state.borrow_mut();
        st.pending_tab_counter += 1;
        st.pending_popups.push((parent_id, new_wv, initial_url));
    }

    fn load_web_resource(&self, webview: WebView, load: WebResourceLoad) {
        let (tab_opt, should_cancel, trace_info, tracked_tab_url, shields, launch_start) = {
            let st = self.state.borrow();
            let tab_opt = st.resolve_live_tab(webview.id());
            let cancel = tab_opt.is_some_and(|tab_id| st.stop_requested.contains(&tab_id));
            let trace = if st.trace_resources && st.resource_trace_count < 300 {
                tab_opt.map(|tab_id| (tab_id, st.launch_start.elapsed().as_millis()))
            } else {
                None
            };
            let tab_url = tab_opt.and_then(|tab_id| st.tab_urls.get(&tab_id).cloned());
            (
                tab_opt,
                cancel,
                trace,
                tab_url,
                Arc::clone(&st.shields),
                st.launch_start,
            )
        };
        if let Some((tab_id, ms)) = trace_info {
            let req = load.request();
            eprintln!("[TRACE +{ms}ms] {tab_id} req {} {}", req.method, req.url);
            self.state.borrow_mut().resource_trace_count += 1;
        }
        if should_cancel {
            let url = load.request().url.clone().into_url();
            load.intercept(WebResourceResponse::new(url)).cancel();
            return;
        }
        let Some(tab_id) = tab_opt else {
            return;
        };

        let (
            req_url_str,
            req_method_str,
            resource_type,
            first_party_url,
            is_main_frame,
            is_redirect,
        ) = {
            let req = load.request();
            let url_str = req.url.as_str();
            if !is_filterable_network_url(url_str) {
                return;
            }
            let rtype = map_destination_to_resource_type(req);
            let is_main = req.is_for_main_frame;
            let is_redir = req.is_redirect;
            let method = req.method.to_string();
            let fp = if is_main {
                req.referrer_url
                    .as_ref()
                    .map(|r| r.as_str().to_owned())
                    .filter(|u| is_http_or_https_url(u))
                    .unwrap_or_else(|| url_str.to_owned())
            } else {
                tracked_tab_url
                    .as_deref()
                    .filter(|u| is_http_or_https_url(u))
                    .map(str::to_owned)
                    .or_else(|| {
                        req.referrer_url
                            .as_ref()
                            .map(|r| r.as_str().to_owned())
                            .filter(|u| is_http_or_https_url(u))
                    })
                    .unwrap_or_else(|| url_str.to_owned())
            };
            (url_str.to_owned(), method, rtype, fp, is_main, is_redir)
        };

        let timestamp_ms = launch_start.elapsed().as_millis() as u64;

        // Never block top-level document navigations indiscriminately.
        if is_main_frame && !is_redirect {
            let mut st = self.state.borrow_mut();
            if st.devtools_network_capture {
                st.push_event(ServoTabEvent::NetworkEvent {
                    tab_id,
                    method: req_method_str,
                    url: req_url_str,
                    resource_type: resource_type.as_label().to_owned(),
                    blocked: false,
                    rule: None,
                    timestamp_ms,
                });
            }
            return;
        }

        let decision = shields.evaluate_network_request(
            &req_url_str,
            &first_party_url,
            resource_type,
            is_main_frame,
        );
        if decision.blocked {
            let trace_blocked = {
                let mut st = self.state.borrow_mut();
                *st.tab_blocked_counts.entry(tab_id).or_insert(0) += 1;
                if st.devtools_network_capture {
                    st.push_event(ServoTabEvent::NetworkEvent {
                        tab_id,
                        method: req_method_str,
                        url: req_url_str.clone(),
                        resource_type: resource_type.as_label().to_owned(),
                        blocked: true,
                        rule: decision.matched_rule.clone(),
                        timestamp_ms,
                    });
                }
                st.push_event(ServoTabEvent::ShieldsBlocked {
                    tab_id,
                    url: req_url_str.clone(),
                    resource_type: resource_type.as_label().to_owned(),
                    rule: decision.matched_rule.clone(),
                });
                if st.trace_resources && st.resource_trace_count < 300 {
                    st.resource_trace_count += 1;
                    Some(st.launch_start.elapsed().as_millis())
                } else {
                    None
                }
            };
            if let Some(ms) = trace_blocked {
                eprintln!(
                    "[TRACE +{ms}ms] {tab_id} SHIELDS_BLOCK ({}) {}",
                    resource_type.as_label(),
                    req_url_str
                );
            }
            let url = load.request().url.clone().into_url();
            load.intercept(WebResourceResponse::new(url)).cancel();
        } else {
            let mut st = self.state.borrow_mut();
            if st.devtools_network_capture {
                st.push_event(ServoTabEvent::NetworkEvent {
                    tab_id,
                    method: req_method_str,
                    url: req_url_str,
                    resource_type: resource_type.as_label().to_owned(),
                    blocked: false,
                    rule: None,
                    timestamp_ms,
                });
            }
        }
    }

    fn notify_status_text_changed(&self, webview: WebView, status: Option<String>) {
        let mut st = self.state.borrow_mut();
        if let Some(tab_id) = st.resolve_live_tab(webview.id()) {
            st.push_event(ServoTabEvent::HoverUrlChanged {
                tab_id,
                url: status,
            });
        }
    }

    fn notify_animating_changed(&self, webview: WebView, animating: bool) {
        let mut st = self.state.borrow_mut();
        if let Some(tab_id) = st.resolve_live_tab(webview.id()) {
            if animating {
                st.animating_tabs.insert(tab_id);
            } else {
                st.animating_tabs.remove(&tab_id);
            }
            st.push_event(ServoTabEvent::AnimatingChanged { tab_id, animating });
        }
    }

    fn notify_fullscreen_state_changed(&self, webview: WebView, is_fullscreen: bool) {
        let mut st = self.state.borrow_mut();
        if let Some(tab_id) = st.resolve_live_tab(webview.id()) {
            st.push_event(ServoTabEvent::FullscreenChanged {
                tab_id,
                is_fullscreen,
            });
        }
    }

    fn show_embedder_control(&self, webview: WebView, embedder_control: EmbedderControl) {
        let mut st = self.state.borrow_mut();
        let Some(tab_id) = st.resolve_live_tab(webview.id()) else {
            return;
        };
        match embedder_control {
            EmbedderControl::InputMethod(im) => {
                let pos = im.position();
                let rect = (pos.min.x, pos.min.y, pos.width(), pos.height());
                st.active_ime_control_id = Some(im.id());
                st.push_event(ServoTabEvent::ImeControlChanged {
                    tab_id,
                    rect: Some(rect),
                });
            }
            EmbedderControl::ContextMenu(menu) => {
                let id = menu.id();
                let pos = menu.position();
                let info = menu.element_info();
                let flags = info.flags;
                let is_link = flags.contains(ContextMenuElementInformationFlags::Link);
                let is_image = flags.contains(ContextMenuElementInformationFlags::Image);
                let is_editable = flags.contains(ContextMenuElementInformationFlags::EditableText);
                let has_selection = flags.contains(ContextMenuElementInformationFlags::Selection);
                let link_url = info.link_url.as_ref().map(Url::to_string);
                let image_url = info.image_url.as_ref().map(Url::to_string);
                let control_key = st.register_control_key(id);
                st.context_menus.insert(control_key, menu);
                st.push_event(ServoTabEvent::ContextMenuRequested {
                    tab_id,
                    control_key,
                    pos_phys: (pos.min.x, pos.min.y),
                    is_link,
                    link_url,
                    is_image,
                    image_url,
                    is_editable,
                    has_selection,
                });
            }
            EmbedderControl::SelectElement(sel) => {
                let id = sel.id();
                let pos = sel.position();
                let selected = sel.selected_options();
                let mut rows = Vec::new();
                for entry in sel.options() {
                    match entry {
                        SelectElementOptionOrOptgroup::Option(opt) => {
                            rows.push((
                                Some(opt.id),
                                opt.label.clone(),
                                opt.is_disabled,
                                false,
                                selected.contains(&opt.id),
                            ));
                        }
                        SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                            rows.push((None, label.clone(), true, false, false));
                            for opt in options {
                                rows.push((
                                    Some(opt.id),
                                    opt.label.clone(),
                                    opt.is_disabled,
                                    true,
                                    selected.contains(&opt.id),
                                ));
                            }
                        }
                    }
                }
                let control_key = st.register_control_key(id);
                st.select_controls.insert(control_key, sel);
                st.push_event(ServoTabEvent::SelectRequested {
                    tab_id,
                    control_key,
                    rect_phys: (pos.min.x, pos.min.y, pos.width(), pos.height()),
                    rows,
                });
            }
            EmbedderControl::SimpleDialog(dialog) => {
                let (kind, message, default_value) = match &dialog {
                    SimpleDialog::Alert(a) => (0_u8, a.message().to_owned(), String::new()),
                    SimpleDialog::Confirm(c) => (1_u8, c.message().to_owned(), String::new()),
                    SimpleDialog::Prompt(p) => {
                        (2_u8, p.message().to_owned(), p.current_value().to_owned())
                    }
                };
                let origin = st
                    .tab_urls
                    .get(&tab_id)
                    .and_then(|u| Url::parse(u).ok())
                    .map(|u| u.origin().ascii_serialization())
                    .unwrap_or_else(|| String::from("this page"));
                st.next_control_key = st.next_control_key.wrapping_add(1).max(1);
                let control_key = st.next_control_key;
                st.simple_dialogs.insert(control_key, dialog);
                st.push_event(ServoTabEvent::SimpleDialogRequested {
                    tab_id,
                    control_key,
                    kind,
                    origin,
                    message,
                    default_value,
                });
            }
            EmbedderControl::FilePicker(fp) => {
                let id = fp.id();
                let multiple = fp.allow_select_multiple();
                let select_directory = fp.select_directory();
                let extensions = fp.filter_patterns().iter().map(|p| p.0.clone()).collect();
                let control_key = st.register_control_key(id);
                st.file_pickers.insert(control_key, fp);
                st.push_event(ServoTabEvent::FilePickerRequested {
                    tab_id,
                    control_key,
                    multiple,
                    select_directory,
                    extensions,
                });
            }
            EmbedderControl::ColorPicker(cp) => {
                let id = cp.id();
                let pos = cp.position();
                let rgb = cp
                    .current_color()
                    .map_or((0x7C, 0x3A, 0xED), |c| (c.red, c.green, c.blue));
                let control_key = st.register_control_key(id);
                st.color_pickers.insert(control_key, cp);
                st.push_event(ServoTabEvent::ColorPickerRequested {
                    tab_id,
                    control_key,
                    rect_phys: (pos.min.x, pos.min.y, pos.width(), pos.height()),
                    rgb,
                });
            }
            EmbedderControl::Tooltip(tip) => {
                let text = (!tip.text.trim().is_empty()).then_some(tip.text);
                st.push_event(ServoTabEvent::TooltipChanged { tab_id, text });
            }
        }
    }

    fn hide_embedder_control(&self, webview: WebView, control_id: EmbedderControlId) {
        let mut st = self.state.borrow_mut();
        let Some(tab_id) = st.resolve_live_tab(webview.id()) else {
            return;
        };
        // CRITICAL: Only clear IME state when Servo hides the active IME control itself!
        // Hiding a tooltip, context menu, or <select> must NEVER clobber IME cursor state.
        if st.active_ime_control_id == Some(control_id) {
            st.active_ime_control_id = None;
            st.push_event(ServoTabEvent::ImeControlChanged { tab_id, rect: None });
            return;
        }
        if let Some(key) = st.take_control_key(control_id) {
            st.context_menus.remove(&key);
            st.select_controls.remove(&key);
            st.simple_dialogs.remove(&key);
            st.file_pickers.remove(&key);
            st.color_pickers.remove(&key);
            st.push_event(ServoTabEvent::EmbedderControlHidden {
                tab_id,
                control_key: key,
            });
        }
    }

    fn show_console_message(&self, webview: WebView, level: ConsoleLogLevel, message: String) {
        let mut st = self.state.borrow_mut();
        if let Some(tab_id) = st.resolve_live_tab(webview.id()) {
            let label = match level {
                ConsoleLogLevel::Log => "log",
                ConsoleLogLevel::Debug => "debug",
                ConsoleLogLevel::Info => "info",
                ConsoleLogLevel::Warn => "warn",
                ConsoleLogLevel::Error => "error",
                _ => "other",
            };
            st.push_event(ServoTabEvent::ConsoleMessage {
                tab_id,
                level: label.to_owned(),
                message,
            });
        }
    }
}

/// Ensures `rustls` has `aws-lc-rs` installed as the process-wide crypto provider once.
fn ensure_crypto_provider() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

/// Entry point invoked inside a Servo multiprocess `--content-process <token>` child.
///
/// Applies Windows process-level self-hardening (`ProcessStrictHandleCheckPolicy`,
/// `ProcessChildProcessPolicy`) before initializing `SpiderMonkey` or handling untrusted web content.
pub fn run_content_process_entry(token: String) {
    ensure_crypto_provider();
    let _mitigations = apply_renderer_self_hardening();
    // Inside a zero-capability AppContainer, global `\\.\pipe\` creation is denied;
    // route newly created pipes to the kernel-isolated `\\.\pipe\LOCAL\` namespace
    // while keeping `IpcSender::connect(token)` pointed at the Browser's bootstrap pipe.
    #[cfg(windows)]
    ipc_channel::set_windows_use_local_pipe_namespace(true);
    // Install Helix out-of-process WMF media backend BEFORE Servo initializes DummyBackend.
    crate::media_backend::install_helix_media_backend();
    servo::run_content_process(token);
}

#[derive(Default)]
struct SpawnedChildrenTracker {
    appcontainer_sid: Option<String>,
    live_pids: Vec<u32>,
    verified_count: usize,
    spawned_count: usize,
}

fn global_tracker() -> &'static Arc<Mutex<SpawnedChildrenTracker>> {
    static TRACKER: OnceLock<Arc<Mutex<SpawnedChildrenTracker>>> = OnceLock::new();
    TRACKER.get_or_init(|| Arc::new(Mutex::new(SpawnedChildrenTracker::default())))
}

struct HelixSandboxedHandle {
    inner: SpawnedSandboxedProcess,
    tracker: Arc<Mutex<SpawnedChildrenTracker>>,
}

impl servo_constellation::SandboxedProcessHandle for HelixSandboxedHandle {
    fn pid(&self) -> u32 {
        self.inner.pid()
    }

    fn wait(&mut self) {
        let pid = self.inner.pid();
        let _ = self.inner.wait();
        if let Ok(mut tr) = self.tracker.lock() {
            tr.live_pids.retain(|&p| p != pid);
        }
    }

    fn terminate(&mut self) {
        let pid = self.inner.pid();
        self.inner.terminate(1);
        if let Ok(mut tr) = self.tracker.lock() {
            tr.live_pids.retain(|&p| p != pid);
        }
    }
}

struct HelixAppContainerSpawner {
    profile: AppContainerProfile,
    scoped_local_app_data: PathBuf,
    scoped_temp_dir: PathBuf,
    tracker: Arc<Mutex<SpawnedChildrenTracker>>,
}

impl servo_constellation::ContentProcessSpawner for HelixAppContainerSpawner {
    fn spawn(
        &self,
        spec: &servo_constellation::ContentProcessLaunchSpec,
    ) -> Result<Box<dyn servo_constellation::SandboxedProcessHandle>, String> {
        let mut env: Vec<(OsString, OsString)> = vec![
            (
                OsString::from("SystemRoot"),
                std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows")),
            ),
            (
                OsString::from("WINDIR"),
                std::env::var_os("WINDIR").unwrap_or_else(|| OsString::from(r"C:\Windows")),
            ),
            (
                OsString::from("LOCALAPPDATA"),
                self.scoped_local_app_data.clone().into_os_string(),
            ),
            (
                OsString::from("TEMP"),
                self.scoped_temp_dir.clone().into_os_string(),
            ),
            (
                OsString::from("TMP"),
                self.scoped_temp_dir.clone().into_os_string(),
            ),
        ];
        for (k, v) in &spec.env {
            env.push((k.clone(), v.clone()));
        }
        // Attach an authenticated exact-SID AppContainer media bridge so untrusted content
        // processes request decode strictly through the Browser Broker without weakening Caps=0.
        if let Some(broker) = crate::media_backend::get_global_broker() {
            if let Ok((pipe_name, token_hex)) =
                broker.open_renderer_bridge(&self.profile.identity().sid_string)
            {
                env.push((
                    OsString::from(crate::media_backend::ENV_MEDIA_PIPE),
                    OsString::from(pipe_name),
                ));
                env.push((
                    OsString::from(crate::media_backend::ENV_MEDIA_TOKEN),
                    OsString::from(token_hex),
                ));
                env.push((
                    OsString::from(crate::media_backend::ENV_MEDIA_BROKER_PID),
                    OsString::from(std::process::id().to_string()),
                ));
                if crate::media_backend::is_gpu_media_enabled() {
                    env.push((
                        OsString::from(crate::media_backend::ENV_GPU_MEDIA),
                        OsString::from("1"),
                    ));
                }
            }
        }

        let mut gen = OriginGenerator::new();
        let origin = gen.new_opaque();
        let mut sb_cfg = SandboxConfig::web_renderer(RendererCapabilities::web_renderer(origin));
        // Phase 13.4 Milestone 13.4.2: shared same-site renderers peaked at 249.75 MB on
        // google.com + workspace.google.com, hitting the 256 MiB cap (OOM 16.17 MB alloc).
        // 512 MiB (6.7% of 7.63 GB RAM) keeps hard containment while eliminating spurious respawns.
        // Single-worker default in `helix-security` stays 256 MiB.
        sb_cfg.max_memory_bytes = 512 * 1024 * 1024;
        let req = ContentProcessSpawnRequest {
            executable: spec.executable.clone(),
            args: spec.args.clone(),
            env,
            working_dir: None,
            inherited_handles: Vec::new(),
            sandbox_config: sb_cfg,
        };

        let mut child = AppContainerProcessSpawner::spawn(&self.profile, &req)
            .map_err(|e| format!("AppContainer spawn failed: {e}"))?;

        // Fail-closed kernel token verification immediately after launch.
        let insp = match child.inspect_sandbox() {
            Ok(i) => i,
            Err(e) => {
                child.terminate(1);
                return Err(format!("AppContainer token inspection failed: {e}"));
            }
        };
        let expected_sid = self.profile.identity().sid_string.as_str();
        if !insp.is_app_container
            || insp.app_container_sid.as_deref() != Some(expected_sid)
            || insp.integrity_level_rid != 0x1000
            || !insp.capability_sids.is_empty()
            || !insp.in_job_object
        {
            child.terminate(1);
            return Err(format!(
                "AppContainer verification failed (is_ac={}, sid={:?}, il=0x{:x}, caps={}, in_job={})",
                insp.is_app_container,
                insp.app_container_sid,
                insp.integrity_level_rid,
                insp.capability_sids.len(),
                insp.in_job_object
            ));
        }

        if let Ok(mut tr) = self.tracker.lock() {
            tr.appcontainer_sid = Some(expected_sid.to_owned());
            tr.live_pids.push(child.pid());
            tr.verified_count += 1;
            tr.spawned_count += 1;
        }

        Ok(Box::new(HelixSandboxedHandle {
            inner: child,
            tracker: Arc::clone(&self.tracker),
        }))
    }
}

fn configure_windows_appcontainer_spawner() -> Result<(), ServoShellError> {
    let profile_cfg = AppContainerProfileConfig::helix_renderer();
    let scoped_local_app_data = profile_cfg
        .scoped_temp_dir
        .as_ref()
        .and_then(|p| p.parent())
        .map_or_else(std::env::temp_dir, PathBuf::from);
    let profile = AppContainerProfile::ensure(profile_cfg)
        .map_err(|e| ServoShellError::WindowInit(format!("AppContainerProfile::ensure: {e}")))?;
    let (temp_opt, _cache_opt) = profile
        .prepare_scoped_directories()
        .map_err(|e| ServoShellError::WindowInit(format!("prepare_scoped_directories: {e}")))?;
    let scoped_temp_dir = temp_opt.unwrap_or_else(|| scoped_local_app_data.join("temp"));

    let exe_path = std::env::current_exe()
        .map_err(|e| ServoShellError::WindowInit(format!("current_exe: {e}")))?;
    profile
        .grant_executable_read_access(&exe_path)
        .map_err(|e| ServoShellError::WindowInit(format!("grant_executable_read_access: {e}")))?;

    #[cfg(windows)]
    ipc_channel::set_windows_pipe_appcontainer_sid(Some(profile.identity().sid_string.clone()))
        .map_err(|e| ServoShellError::WindowInit(format!("ipc pipe SID config: {e}")))?;

    let tracker = Arc::clone(global_tracker());
    if let Ok(mut tr) = tracker.lock() {
        tr.appcontainer_sid = Some(profile.identity().sid_string.clone());
    }

    if !servo_constellation::has_content_process_spawner() {
        let spawner = Arc::new(HelixAppContainerSpawner {
            profile,
            scoped_local_app_data,
            scoped_temp_dir,
            tracker,
        });
        if let Err(err) = servo_constellation::set_content_process_spawner(spawner) {
            eprintln!("HELIX_SANDBOX_WARN: failed to register content process spawner: {err}");
        }
    }
    Ok(())
}

static PRIVATE_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

fn resolve_default_servo_profile_dir() -> PathBuf {
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let trimmed = local.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed)
                .join("HelixBrowser")
                .join("Default")
                .join("servo-profile");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed)
                .join("helix-browser")
                .join("Default")
                .join("servo-profile");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed)
                .join(".local")
                .join("share")
                .join("helix-browser")
                .join("Default")
                .join("servo-profile");
        }
    }
    std::env::temp_dir()
        .join("HelixBrowser")
        .join("Default")
        .join("servo-profile")
}

fn create_ephemeral_private_dir() -> Result<PathBuf, ServoShellError> {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};

    let tmp_base = std::env::temp_dir();
    for _attempt in 0..32_u32 {
        let seq = PRIVATE_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let epoch_ns = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| {
            u128::from(d.as_secs()) << 32 | u128::from(d.subsec_nanos())
        });
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u32(std::process::id());
        hasher.write_u64(seq);
        hasher.write_u128(epoch_ns);
        let rand_hi = hasher.finish();
        let mut hasher2 = RandomState::new().build_hasher();
        hasher2.write_u64(rand_hi);
        hasher2.write_u64(seq.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let rand_lo = hasher2.finish();
        let dir = tmp_base.join(format!("helix-private-{rand_hi:016x}{rand_lo:016x}"));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(ServoShellError::WindowInit(format!(
                    "failed to create ephemeral private config_dir {}: {e}",
                    dir.display()
                )));
            }
        }
    }
    Err(ServoShellError::WindowInit(String::from(
        "failed to allocate unique ephemeral private config_dir after 32 attempts",
    )))
}

fn cleanup_ephemeral_dir(dir: &PathBuf) {
    // Allow Servo storage/SQLite background threads on Windows to close handles.
    for attempt in 0..20 {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) if attempt == 19 => {
                eprintln!("HELIX_PRIVATE_DIR_CLEANUP_WARN {}: {e}", dir.display());
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(25)),
        }
    }
}

fn build_servo_preferences(gpu_media_enabled: bool) -> servo::Preferences {
    // Phase 13.3 Opt-B + Phase 13.4 Milestones 13.4.4-13.4.5 + Phase 14.3 GPU video
    // + Phase 16 web-compat audit:
    // 8GB-host tuned prefs with genuinely implemented upstream Servo 0.9.0 Web APIs & CSS enabled.
    // Keeps `js_mem_gc_compacting_enabled = false` per Servo upstream #47577.
    //
    // Audited upstream Servo 0.9.0 APIs intentionally NOT shimmed here:
    // - CSS `:has()`: gated by `stylo` static pref `layout.css.has-selector.enabled`
    //   (`stylo-0.25.0/servo/selector_parser.rs:601-602`), not exposed in `servo-config-0.9.0/prefs.rs`.
    // - CSS `@container`: `layout_css_container_queries_enabled` is enabled below and mapped in
    //   `prefs.rs:60-61`, but `servo-layout-0.9.0` lacks container-size query evaluation.
    // - `crypto.subtle`: `dom_crypto_subtle_enabled` defaults `true`, but Cargo feature
    //   `servo/subtlecrypto` (~40 extra crypto deps) is disabled in `helix-servo-shell/Cargo.toml`.
    // - `requestIdleCallback`: absent in `servo-script-0.9.0`.
    // - WebGL/WebGL2: Cargo feature `servo/webgl` is disabled in `helix-servo-shell/Cargo.toml`.
    // - MSE (`MediaSource`/`SourceBuffer`): absent in `servo-script-0.9.0` (only a TODO comment
    //   in `htmlmediaelement.rs:1869`).
    servo::Preferences {
        media_glvideo_enabled: gpu_media_enabled,
        layout_threads: 2,
        thread_pool_workers_max: 2,
        thread_pool_async_runtime_workers_max: 3,
        thread_pool_webrender_workers_max: 2,
        thread_pool_canvas_workers: 1,
        js_mem_gc_empty_chunk_count_min: 0,
        js_mem_gc_malloc_threshold_base_mb: 8,
        js_mem_gc_high_frequency_low_limit_mb: 16,
        js_mem_gc_high_frequency_high_limit_mb: 64,
        js_mem_gc_high_frequency_heap_growth_max: 150,
        js_mem_gc_high_frequency_heap_growth_min: 120,
        js_mem_gc_high_frequency_time_limit_ms: 400,
        js_mem_gc_low_frequency_heap_growth: 120,
        js_mem_gc_urgent_threshold_mb: 4,
        js_mem_gc_incremental_enabled: true,
        js_mem_gc_incremental_slice_ms: 8,
        js_mem_gc_per_zone_enabled: true,
        network_http_cache_size: 96,
        network_http_disk_cache_size: 64 * 1024 * 1024,
        session_history_max_length: 5,
        thread_pool_fallback_workers: 2,
        dom_intersection_observer_enabled: true,
        dom_adoptedstylesheet_enabled: true,
        dom_composition_event_enabled: true,
        dom_fontface_enabled: true,
        dom_visual_viewport_enabled: true,
        dom_indexeddb_enabled: true,
        devtools_server_enabled: false,
        devtools_server_listen_address: String::from("127.0.0.1:7000"),
        layout_css_font_variations_enabled: true,
        // Phase 16.3: disabled incomplete skeleton APIs that break modern web feature-detection
        // and waste AppContainer processes/RAM in Servo 0.9.0:
        // - `dom_serviceworker_enabled`: `Cache` only implements `keys()`, `try_activate_registration`
        //   is empty, and spawning a ServiceWorker AppContainer process adds significant RAM.
        // - `dom_web_animations_enabled`: `Animation` lacks `play()`/`cancel()`/`pause()`/`finish()`/
        //   `finished`, causing uncaught TypeErrors on GitHub/modern landing pages.
        dom_serviceworker_enabled: false,
        dom_web_animations_enabled: false,
        layout_css_aspect_ratio_enabled: true,
        // Phase 16.4 safety fix: `ServoDangerousStyleElement::query_container_size()` in
        // `servo-script-0.9.0/layout_dom/servo_dangerous_style_element.rs:466-468` is `todo!()`,
        // causing a renderer panic on pages using `@container` size queries when enabled.
        layout_css_container_queries_enabled: false,
        layout_css_backdrop_filter_enabled: true,
        // Implemented in `servo-layout-0.9.0` and mapped in `servo-config-0.9.0/prefs.rs:72-73`.
        layout_css_webkit_text_fill_color_enabled: true,
        // Single BCP 47 tag so `navigator.language === "vi-VN"` cleanly; weighted
        // `Accept-Language: vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7` is set in `servo-net`.
        intl_locale_override: String::from("vi-VN"),
        dom_webxr_enabled: false,
        dom_webxr_glwindow_enabled: false,
        dom_webxr_hands_enabled: false,
        dom_webxr_openxr_enabled: false,
        ..servo::Preferences::default()
    }
}

/// Outcome of applying a tab's mute state to the isolated WASAPI `MediaBroker`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabMuteOutcome {
    /// Mute state applied directly to isolated content-process PID(s) or sole open web tab.
    Applied {
        /// New mute state.
        muted: bool,
        /// Number of active players immediately updated.
        players_updated: usize,
        /// True when distinct content-process PID(s) owned this tab; false for sole-tab fallback.
        isolated_pid: bool,
    },
    /// Tab mute flag toggled in UI, but at least one content-process PID is shared with other tab(s).
    SharedProcess {
        /// New mute state stored on the tab.
        muted: bool,
        /// Number of other live tabs sharing at least one content-process PID.
        shared_tab_count: usize,
    },
    /// Tab mute flag stored, waiting for a live `WebView` or available `MediaBroker`.
    Deferred {
        /// New mute state stored on the tab.
        muted: bool,
        /// Human-readable reason mute could not be pushed immediately.
        reason: String,
    },
}

/// High-level Helix browser shell owning one `Servo` instance, one shared
/// [`RenderingContext`], and all per-tab `WebView` handles.
pub struct ServoShell {
    launch_start: Instant,
    servo: Option<Servo>,
    rendering_context: Option<Rc<dyn RenderingContext>>,
    backend_label: &'static str,
    adapter_luid: Option<i64>,
    delegate_state: Rc<RefCell<DelegateState>>,
    servo_delegate_state: Rc<RefCell<VecDeque<ServoTabEvent>>>,
    delegate: Rc<HelixWebViewDelegate>,
    shields: Arc<HelixShieldsService>,
    webviews: HashMap<ServoTabId, WebView>,
    tab_created_at: HashMap<ServoTabId, Instant>,
    tab_last_active: HashMap<ServoTabId, Instant>,
    last_pressure_reclaim: Option<Instant>,
    /// Ordered Helix tab registry.
    pub tabs: TabRegistry,
    gate: HelixNavigationGate,
    content_size: PhysicalSize<u32>,
    hidpi_scale: f32,
    woke: Arc<AtomicBool>,
    wake_callback: Option<Arc<dyn Fn() + Send + Sync>>,
    frames_presented: u64,
    first_render_ms: Cell<Option<u64>>,
    multiprocess_enabled: bool,
    sandbox_enabled: bool,
    ephemeral_config_dir: Option<PathBuf>,
    shut_down: bool,
}

/// Keep at most 4 KiB of pixels per tab. Only sample Servo's decoded first frame;
/// never load or decode site-provided assets again in the browser process.
fn tab_icon(webview: &WebView) -> Option<crate::chrome::TabIcon> {
    use servo::PixelFormat::{BGRA8, K8, KA8, RGB8, RGBA8};
    let image = webview.favicon()?;
    let (w, h) = (image.width, image.height);
    if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) {
        return None;
    }
    let channels = match image.format {
        K8 => 1,
        KA8 => 2,
        RGB8 => 3,
        RGBA8 | BGRA8 => 4,
    };
    let bytes = image.data();
    if bytes.len() != (w * h * channels) as usize {
        return None;
    }
    let (width, height) = (w.min(32), h.min(32));
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let start = ((y * h / height * w + x * w / width) * channels) as usize;
            let pixel = &bytes[start..start + channels as usize];
            rgba.extend_from_slice(&match image.format {
                K8 => [pixel[0], pixel[0], pixel[0], 255],
                KA8 => [pixel[0], pixel[0], pixel[0], pixel[1]],
                RGB8 => [pixel[0], pixel[1], pixel[2], 255],
                RGBA8 => [pixel[0], pixel[1], pixel[2], pixel[3]],
                BGRA8 => [pixel[2], pixel[1], pixel[0], pixel[3]],
            });
        }
    }
    Some(crate::chrome::TabIcon {
        width,
        height,
        rgba: rgba.into(),
    })
}

impl ServoShell {
    /// Initializes one `Servo` instance and one shared `SoftwareRenderingContext`.
    ///
    /// # Errors
    /// Returns [`ServoShellError::WindowInit`] if the shared software rendering context
    /// or mandatory Windows `AppContainer` sandbox initialization fails.
    pub fn new(
        config: &ServoShellConfig,
        content_width: u32,
        content_height: u32,
        wake_callback: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, ServoShellError> {
        let safe_size = PhysicalSize::new(content_width.max(1), content_height.max(1));
        let rc: Rc<dyn RenderingContext> =
            Rc::new(SoftwareRenderingContext::new(safe_size).map_err(|e| {
                ServoShellError::WindowInit(format!("SoftwareRenderingContext: {e:?}"))
            })?);
        Self::new_with_rendering_context(
            config,
            content_width,
            content_height,
            rc,
            "cpu-software",
            None,
            wake_callback,
        )
    }

    /// Initializes one `Servo` instance attached to a caller-provided [`RenderingContext`]
    /// (for example a GPU `OffscreenRenderingContext` backed by `WindowRenderingContext`).
    ///
    /// # Errors
    /// Returns [`ServoShellError::WindowInit`] if mandatory Windows `AppContainer` sandbox
    /// initialization fails.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub fn new_with_rendering_context(
        config: &ServoShellConfig,
        content_width: u32,
        content_height: u32,
        rendering_context: Rc<dyn RenderingContext>,
        backend_label: &'static str,
        adapter_luid: Option<i64>,
        wake_callback: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, ServoShellError> {
        ensure_crypto_provider();
        // Register lazy MediaBroker (0 MB child overhead until media is actually requested).
        if crate::media_backend::get_global_broker().is_none() {
            if let Ok(exe) = std::env::current_exe() {
                crate::media_backend::set_global_broker(helix_media::MediaBroker::new(exe));
            }
        }
        let gpu_media_enabled = backend_label == "gpu-wgl-d3d11"
            && adapter_luid.is_some()
            && crate::media_backend::is_gpu_media_enabled();
        if let (Some(luid), Some(broker)) =
            (adapter_luid, crate::media_backend::get_global_broker())
        {
            broker.configure_gpu_target(luid, gpu_media_enabled);
        }
        // Install Helix out-of-process WMF media backend BEFORE ServoBuilder::build().
        crate::media_backend::install_helix_media_backend();

        let sandbox_enabled = config.enable_multiprocess && !config.allow_unsandboxed_dev_only;
        if config.enable_multiprocess
            && !config.enable_sandbox
            && !config.allow_unsandboxed_dev_only
        {
            return Err(ServoShellError::WindowInit(String::from(
                "refusing unsandboxed multiprocess launch without --no-sandbox-dev-only",
            )));
        }
        if sandbox_enabled {
            configure_windows_appcontainer_spawner()?;
        }
        servo_constellation::set_default_private_browsing(config.private_browsing);

        let safe_size = PhysicalSize::new(content_width.max(1), content_height.max(1));
        let _ = rendering_context.make_current();

        let woke = Arc::new(AtomicBool::new(false));
        let waker = SignalWaker::new(Arc::clone(&woke), wake_callback.clone());

        // Wire Servo `Opts::config_dir` explicitly so IndexedDB/SQLite never leak `bottles/`
        // into CWD. Upstream Servo 0.9.0 `servo-storage-0.9.0/client_storage.rs:707` executes
        // `let _ = temp_dir;` before `SqliteEngine::new(storage_dir)`, immediately dropping
        // the TempDir whenever `config_dir.is_none() || temporary_storage == true`, which falls
        // back to `SqliteEngine::memory()` with `base_dir: PathBuf::new()` (CWD).
        // Keeping `temporary_storage: false` with a real directory avoids that bug in both
        // modes; private mode uses a unique ephemeral temp dir deleted in `shutdown()` / `Drop`.
        let (servo_config_dir, ephemeral_config_dir) = if config.private_browsing {
            let dir = create_ephemeral_private_dir()?;
            (dir.clone(), Some(dir))
        } else {
            let dir = config
                .user_data_dir
                .as_ref()
                .map_or_else(resolve_default_servo_profile_dir, |p| {
                    p.join("servo-profile")
                });
            std::fs::create_dir_all(&dir).map_err(|e| {
                ServoShellError::WindowInit(format!(
                    "failed to create servo config_dir {}: {e}",
                    dir.display()
                ))
            })?;
            (dir, None)
        };

        // NOTE: Keep Servo's built-in `sandbox = false` because Servo 0.9.0's `gaol` path panics
        // on Windows. Helix enforces Windows AppContainer via `HelixAppContainerSpawner` and
        // child-side `apply_renderer_self_hardening()` before `servo::run_content_process()`.
        let opts = servo::Opts {
            multiprocess: config.enable_multiprocess,
            sandbox: false,
            config_dir: Some(servo_config_dir),
            temporary_storage: false,
            ..servo::Opts::default()
        };

        let prefs = build_servo_preferences(gpu_media_enabled);

        let servo = ServoBuilder::default()
            .opts(opts)
            .preferences(prefs)
            .event_loop_waker(Box::new(waker))
            .build();
        let servo_delegate_state = Rc::new(RefCell::new(VecDeque::<ServoTabEvent>::new()));
        let servo_delegate = Rc::new(HelixServoDelegate {
            events: Rc::clone(&servo_delegate_state),
            devtools_enabled: false,
        });
        servo.set_delegate(servo_delegate);

        let shields_service = if config.shields_enabled {
            let shields_storage_dir = if config.private_browsing {
                None
            } else {
                Some(crate::user_data::resolve_profile_dir(
                    config.user_data_dir.as_deref(),
                ))
            };
            HelixShieldsService::new(
                shields_storage_dir,
                config.private_browsing,
                &config.shields_extra_lists,
            )
        } else {
            HelixShieldsService::new_disabled(config.private_browsing)
        };
        for host in &config.shields_allow_hosts {
            let _ = shields_service.set_site_allowlisted(host, true);
        }
        // Phase 16.3: wire real HTTPS filter-list fetcher reusing helix-network TLS stack
        // (zero new dependencies, full certificate verification, bounded timeout & payload).
        let fetcher: helix_adblock::ListFetcher = Arc::new(|url, timeout, max_bytes| {
            let tls_cfg = helix_network::build_default_tls_config().map_err(|e| e.to_string())?;
            let parsed = helix_network::HelixUrl::parse(url).map_err(|e| e.to_string())?;
            let policy = helix_network::SchemePolicy::browser_default();
            let limits = helix_network::NetworkLimits {
                max_redirects: 4,
                max_response_bytes: max_bytes,
                connect_timeout: timeout,
                read_timeout: timeout,
                total_timeout: timeout,
                ..helix_network::NetworkLimits::default()
            };
            let cancel = helix_network::CancellationSource::new();
            let resp = helix_network::http_fetch_with_options(
                &parsed,
                helix_network::HttpMethod::Get,
                &[],
                None,
                None,
                max_bytes,
                limits,
                &policy,
                &tls_cfg,
                &cancel.token(),
            )
            .map_err(|e| e.to_string())?;
            if !(200..300).contains(&resp.status) {
                return Err(format!("HTTP {} {}", resp.status, resp.reason));
            }
            String::from_utf8(resp.body).map_err(|e| format!("invalid UTF-8: {e}"))
        });
        shields_service.set_fetcher(Some(fetcher));
        let shields = Arc::new(shields_service);
        {
            let cfg = shields.config();
            servo_net::http_loader::set_block_third_party_cookies(cfg.block_third_party_cookies);
            servo_net::http_loader::set_trim_cross_origin_referrer(cfg.trim_cross_origin_referrer);
        }

        let gate = HelixNavigationGate::new(config.security_policy.clone());
        let launch_start = Instant::now();
        let delegate_state = Rc::new(RefCell::new(DelegateState {
            webview_to_tab: HashMap::new(),
            destroyed_tabs: HashSet::new(),
            destroyed_order: VecDeque::new(),
            stop_requested: HashSet::new(),
            pending_events: VecDeque::new(),
            favicon_changes: HashSet::new(),
            pending_popups: Vec::new(),
            gate: gate.clone(),
            dirty_frame: false,
            frame_ready_dirty: false,
            last_cursor: Cursor::Default,
            frame_ready_tabs: HashSet::new(),
            first_render_at: HashMap::new(),
            shared_rc: Rc::clone(&rendering_context),
            clipboard_delegate: Rc::new(HelixClipboardDelegate),
            self_delegate: None,
            pending_tab_counter: 0,
            launch_start,
            trace_resources: config.trace_resources,
            devtools_network_capture: config.trace_resources,
            animating_tabs: HashSet::new(),
            resource_trace_count: 0,
            shields: Arc::clone(&shields),
            tab_urls: HashMap::new(),
            tab_blocked_counts: HashMap::new(),
            tab_cosmetic_applied: HashMap::new(),
            active_ime_control_id: None,
            next_control_key: 0,
            active_control_keys: Vec::new(),
            context_menus: HashMap::new(),
            select_controls: HashMap::new(),
            simple_dialogs: HashMap::new(),
            file_pickers: HashMap::new(),
            color_pickers: HashMap::new(),
        }));

        let delegate = Rc::new(HelixWebViewDelegate {
            state: Rc::clone(&delegate_state),
        });
        delegate_state.borrow_mut().self_delegate = Some(Rc::clone(&delegate));

        Ok(Self {
            launch_start,
            servo: Some(servo),
            rendering_context: Some(rendering_context),
            backend_label,
            adapter_luid,
            delegate_state,
            servo_delegate_state,
            delegate,
            shields,
            webviews: HashMap::new(),
            tab_created_at: HashMap::new(),
            tab_last_active: HashMap::new(),
            last_pressure_reclaim: None,
            tabs: TabRegistry::new(),
            gate,
            content_size: safe_size,
            hidpi_scale: (config.scale_factor as f32).max(1.0),
            woke,
            wake_callback,
            frames_presented: 0,
            first_render_ms: Cell::new(None),
            multiprocess_enabled: config.enable_multiprocess,
            sandbox_enabled,
            ephemeral_config_dir,
            shut_down: false,
        })
    }

    /// Active rendering backend label (`"gpu-wgl-d3d11"` or `"cpu-software"`).
    pub const fn backend_label(&self) -> &'static str {
        self.backend_label
    }

    /// DXGI adapter LUID associated with the active GPU rendering context, if any.
    pub const fn adapter_luid(&self) -> Option<i64> {
        self.adapter_luid
    }

    /// Returns a shared handle to the single [`HelixShieldsService`] instance for this shell.
    pub fn shields(&self) -> Arc<HelixShieldsService> {
        Arc::clone(&self.shields)
    }

    /// Synchronizes `servo-net` runtime privacy flags from the current [`HelixShieldsService`] config.
    pub fn sync_network_privacy_flags(&self) {
        let cfg = self.shields.config();
        servo_net::http_loader::set_block_third_party_cookies(cfg.block_third_party_cookies);
        servo_net::http_loader::set_trim_cross_origin_referrer(cfg.trim_cross_origin_referrer);
    }

    /// Clears Servo's in-memory/disk HTTP cache (used by Clear Browsing Data).
    pub fn clear_browsing_cache(&self) {
        if let Some(ref servo) = self.servo {
            servo.network_manager().clear_cache();
        }
    }

    fn sanitize_navigation_url(&self, raw_url: &str) -> String {
        let cfg = self.shields.config();
        let mut out = raw_url.to_owned();
        if cfg.strip_tracking_params {
            if let Some(stripped) = helix_adblock::strip_tracking_parameters(&out) {
                out = stripped;
            }
        }
        if cfg.https_only_enabled {
            if let Some(upgraded) = helix_adblock::upgrade_to_https_if_eligible(&out) {
                out = upgraded;
            }
        }
        out
    }

    /// Returns the number of subresource requests blocked by Helix Shields in `tab_id`
    /// since its latest top-level navigation.
    pub fn tab_blocked_count(&self, tab_id: ServoTabId) -> u64 {
        self.delegate_state
            .borrow()
            .tab_blocked_counts
            .get(&tab_id)
            .copied()
            .unwrap_or(0)
    }

    /// Formats the current Helix Shields telemetry snapshot as a single-line JSON object.
    pub fn shields_stats_json(&self) -> String {
        format_shields_stats_json(&self.shields.stats_snapshot())
    }

    /// Creates a new browser tab attached to the single shared `SoftwareRenderingContext`.
    ///
    /// Internal `helix://newtab` tabs stay lightweight without forcing an external network load.
    ///
    /// # Errors
    /// Returns [`ServoShellError`] if the URL fails parsing or `WebView` creation fails.
    pub fn open_tab(
        &mut self,
        raw_url: &str,
        activate: bool,
    ) -> Result<ServoTabId, ServoShellError> {
        let decision = self.gate.evaluate(raw_url);
        let tab_id = if self.ephemeral_config_dir.is_some() {
            self.tabs.create_private_tab(raw_url, activate)
        } else {
            self.tabs.create_tab(raw_url, activate)
        };
        self.tab_created_at.insert(tab_id, Instant::now());

        if let NavigationDecision::Deny(reason) = decision {
            let _ = self.tabs.apply_event(&ServoTabEvent::NavigationDenied {
                tab_id,
                url: raw_url.to_owned(),
                reason,
            });
            return Ok(tab_id);
        }

        if decision == NavigationDecision::Allow {
            self.tabs.begin_navigation(tab_id);
            if let Some(tab) = self.tabs.get_mut(tab_id) {
                tab.nav.load_status = TabLoadStatus::Started;
            }
            {
                let mut st = self.delegate_state.borrow_mut();
                st.tab_urls.insert(tab_id, raw_url.to_owned());
                st.tab_blocked_counts.insert(tab_id, 0);
                st.tab_cosmetic_applied.remove(&tab_id);
            }
            self.ensure_webview_for_tab(tab_id, raw_url)?;
        }

        // Phase 13.3 Optimization B: immediately hide & throttle background tabs opened with `activate = false`.
        if activate {
            self.sync_active_webview_visibility();
        } else if let Some(wv) = self.webviews.get(&tab_id) {
            wv.hide();
            wv.set_focused(false);
        }
        Ok(tab_id)
    }

    fn ensure_webview_for_tab(
        &mut self,
        tab_id: ServoTabId,
        initial_url: &str,
    ) -> Result<(), ServoShellError> {
        if self.webviews.contains_key(&tab_id) {
            return Ok(());
        }
        let parsed = Url::parse(initial_url)
            .map_err(|e| ServoShellError::InvalidUrl(format!("{initial_url}: {e}")))?;
        let (Some(servo), Some(rc)) = (self.servo.as_ref(), self.rendering_context.as_ref()) else {
            return Err(ServoShellError::WindowInit(String::from(
                "engine shut down",
            )));
        };
        let scale = euclid_scale(self.hidpi_scale);
        let rc_dyn: Rc<dyn RenderingContext> = rc.clone();
        let del_dyn: Rc<dyn WebViewDelegate> = self.delegate.clone();
        let clip_rc = Rc::clone(&self.delegate_state.borrow().clipboard_delegate);
        let clip_dyn: Rc<dyn ClipboardDelegate> = clip_rc;
        let wv = WebViewBuilder::new(servo, rc_dyn)
            .delegate(del_dyn)
            .clipboard_delegate(clip_dyn)
            .hidpi_scale_factor(scale)
            .url(parsed)
            .build();
        wv.resize(self.content_size);
        let wv_id = wv.id();
        self.delegate_state
            .borrow_mut()
            .webview_to_tab
            .insert(wv_id, tab_id);
        self.webviews.insert(tab_id, wv);
        Ok(())
    }

    /// Navigates an existing tab to `raw_url` after enforcing [`HelixNavigationGate`].
    ///
    /// # Errors
    /// Returns [`ServoShellError`] if `tab_id` is missing or `raw_url` fails URL parsing.
    pub fn navigate(
        &mut self,
        tab_id: ServoTabId,
        raw_url: &str,
    ) -> Result<NavigationDecision, ServoShellError> {
        if self.tabs.get(tab_id).is_none() {
            return Err(ServoShellError::TabNotFound(tab_id));
        }
        let decision = self.gate.evaluate(raw_url);
        self.delegate_state
            .borrow_mut()
            .stop_requested
            .remove(&tab_id);

        match &decision {
            NavigationDecision::InternalPage => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    raw_url.clone_into(&mut tab.nav.url);
                    tab.nav.title = String::from("Th\u{1ebb} m\u{1edb}i");
                    tab.nav.is_internal_page = true;
                    tab.nav.load_status = TabLoadStatus::Idle;
                    tab.nav.last_error = None;
                }
                {
                    let mut st = self.delegate_state.borrow_mut();
                    st.tab_urls.insert(tab_id, raw_url.to_owned());
                    st.tab_blocked_counts.insert(tab_id, 0);
                    st.tab_cosmetic_applied.remove(&tab_id);
                }
                if let Some(wv) = self.webviews.get(&tab_id) {
                    wv.hide();
                    wv.set_focused(false);
                }
            }
            NavigationDecision::Deny(reason) => {
                let _ = self.tabs.apply_event(&ServoTabEvent::NavigationDenied {
                    tab_id,
                    url: raw_url.to_owned(),
                    reason: reason.clone(),
                });
            }
            NavigationDecision::Allow => {
                let sanitized = self.sanitize_navigation_url(raw_url);
                let parsed = Url::parse(&sanitized)
                    .map_err(|e| ServoShellError::InvalidUrl(format!("{sanitized}: {e}")))?;
                let parsed_str = parsed.to_string();
                self.tabs.begin_navigation(tab_id);
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.nav.url.clone_from(&parsed_str);
                    tab.nav.is_internal_page = false;
                    tab.nav.load_status = TabLoadStatus::Started;
                    tab.nav.last_error = None;
                }
                {
                    let mut st = self.delegate_state.borrow_mut();
                    st.tab_urls.insert(tab_id, parsed_str.clone());
                    st.tab_blocked_counts.insert(tab_id, 0);
                    st.tab_cosmetic_applied.remove(&tab_id);
                }
                if let Some(wv) = self.webviews.get(&tab_id) {
                    wv.load(parsed);
                } else {
                    self.ensure_webview_for_tab(tab_id, &parsed_str)?;
                }
                self.sync_active_webview_visibility();
            }
        }
        Ok(decision)
    }

    /// Enables or disables `ServoTabEvent::NetworkEvent` capture (active while DevTools is open).
    pub fn set_devtools_network_capture(&self, enabled: bool) {
        let mut st = self.delegate_state.borrow_mut();
        st.devtools_network_capture = enabled || st.trace_resources;
    }

    /// Returns `true` if any live tab reports active CSS/JS/RAF animations.
    pub fn has_active_animations(&self) -> bool {
        !self.delegate_state.borrow().animating_tabs.is_empty()
    }

    /// Returns `true` if any background tab can later be reclaimed by Memory Saver.
    pub fn has_background_live_tabs(&self) -> bool {
        let active = self.tabs.active_tab_id();
        self.webviews.keys().any(|id| Some(*id) != active)
    }

    /// Marks `tab_id` discarded (dropping its `WebView` and renderer IPC handles while preserving
    /// URL, title, favicon, history, and scroll position on `ServoTab`).
    pub fn discard_tab(&mut self, tab_id: ServoTabId) -> bool {
        if self.tabs.active_tab_id() == Some(tab_id) {
            return false;
        }
        let Some(pos) = self.tabs.tabs().iter().position(|t| t.id == tab_id) else {
            return false;
        };
        if self.tabs.is_pinned_index(pos) {
            return false;
        }
        let eligible = self.tabs.get(tab_id).is_some_and(|t| {
            !t.nav.is_internal_page && !t.discarded && !t.playing_audio && !t.has_form_input
        });
        if !eligible {
            return false;
        }
        let removed_wv = {
            let mut st = self.delegate_state.borrow_mut();
            st.stop_requested.insert(tab_id);
            st.favicon_changes.remove(&tab_id);
            st.animating_tabs.remove(&tab_id);
            st.frame_ready_tabs.remove(&tab_id);
            st.first_render_at.remove(&tab_id);
            st.tab_urls.remove(&tab_id);
            st.tab_blocked_counts.remove(&tab_id);
            st.tab_cosmetic_applied.remove(&tab_id);
            let wv = self.webviews.remove(&tab_id);
            if let Some(ref w) = wv {
                st.webview_to_tab.remove(&w.id());
            }
            wv
        };
        let Some(wv) = removed_wv else {
            return false;
        };
        drop(wv);
        if let Some(tab) = self.tabs.get_mut(tab_id) {
            tab.discarded = true;
            tab.visible = false;
            tab.focused = false;
            tab.nav.load_status = TabLoadStatus::Idle;
        }
        if let Some(ref servo) = self.servo {
            servo.spin_event_loop();
        }
        true
    }

    /// Opens a tab in discarded/lazy mode (zero `WebView` / renderer process spawned until clicked).
    pub fn open_tab_lazy(&mut self, raw_url: &str) -> Result<ServoTabId, ServoShellError> {
        let decision = self.gate.evaluate(raw_url);
        let tab_id = if self.ephemeral_config_dir.is_some() {
            self.tabs.create_private_tab(raw_url, false)
        } else {
            self.tabs.create_tab(raw_url, false)
        };
        self.tab_created_at.insert(tab_id, Instant::now());
        self.tab_last_active.insert(tab_id, Instant::now());
        if decision == NavigationDecision::Allow {
            if let Some(tab) = self.tabs.get_mut(tab_id) {
                tab.discarded = true;
                tab.nav.load_status = TabLoadStatus::Idle;
            }
        }
        Ok(tab_id)
    }

    /// Discards eligible idle background tabs (or under RAM pressure >= `threshold_bytes`).
    /// Returns the number of tabs discarded.
    pub fn maybe_discard_idle_tabs(
        &mut self,
        enabled: bool,
        idle_secs: u64,
        threshold_bytes: u64,
        current_private_bytes: u64,
    ) -> usize {
        if !enabled {
            return 0;
        }
        let under_pressure = threshold_bytes > 0 && current_private_bytes >= threshold_bytes;
        let min_idle = if under_pressure {
            Duration::from_secs(10)
        } else {
            Duration::from_secs(idle_secs.max(30))
        };
        let active = self.tabs.active_tab_id();
        let now = Instant::now();
        let candidates: Vec<ServoTabId> = self
            .webviews
            .keys()
            .copied()
            .filter(|id| {
                Some(*id) != active
                    && self
                        .tab_last_active
                        .get(id)
                        .or_else(|| self.tab_created_at.get(id))
                        .is_some_and(|t| now.saturating_duration_since(*t) >= min_idle)
            })
            .collect();
        let mut discarded = 0usize;
        for id in candidates {
            if self.discard_tab(id) {
                discarded += 1;
            }
        }
        // Avoid clearing the HTTP cache on every 15s sweep when RAM pressure stays elevated
        // without any newly discarded tab (e.g. a single heavy active tab or pinned tabs).
        const PRESSURE_RECLAIM_COOLDOWN: Duration = Duration::from_secs(60);
        let should_reclaim = discarded > 0
            || (under_pressure
                && self
                    .last_pressure_reclaim
                    .is_none_or(|t| now.saturating_duration_since(t) >= PRESSURE_RECLAIM_COOLDOWN));
        if should_reclaim {
            self.last_pressure_reclaim = Some(now);
            self.reclaim_memory();
        }
        discarded
    }

    fn restore_discarded_if_needed(&mut self, tab_id: ServoTabId) {
        let restore_url = self.tabs.get(tab_id).and_then(|t| {
            if t.discarded && !t.nav.is_internal_page && !self.webviews.contains_key(&tab_id) {
                Some(t.nav.url.clone())
            } else {
                None
            }
        });
        let Some(url) = restore_url else {
            return;
        };
        if let Some(tab) = self.tabs.get_mut(tab_id) {
            tab.discarded = false;
            tab.nav.load_status = TabLoadStatus::Started;
        }
        {
            let mut st = self.delegate_state.borrow_mut();
            st.stop_requested.remove(&tab_id);
            st.tab_urls.insert(tab_id, url.clone());
            st.tab_blocked_counts.insert(tab_id, 0);
            st.tab_cosmetic_applied.remove(&tab_id);
        }
        let _ = self.ensure_webview_for_tab(tab_id, &url);
    }

    /// Selects and activates `tab_id` (hides previous `WebView`, shows and focuses new one).
    pub fn select_tab(&mut self, tab_id: ServoTabId, content_focused: bool) -> bool {
        if let Some(prev) = self.tabs.active_tab_id() {
            self.tab_last_active.insert(prev, Instant::now());
        }
        if !self.tabs.select_tab(tab_id) {
            return false;
        }
        self.tab_last_active.insert(tab_id, Instant::now());
        self.restore_discarded_if_needed(tab_id);
        self.sync_active_webview_visibility();
        self.set_content_focused(content_focused);
        true
    }

    /// Selects a tab by index.
    pub fn select_index(&mut self, index: usize, content_focused: bool) -> Option<ServoTabId> {
        if let Some(prev) = self.tabs.active_tab_id() {
            self.tab_last_active.insert(prev, Instant::now());
        }
        let id = self.tabs.select_index(index)?;
        self.tab_last_active.insert(id, Instant::now());
        self.restore_discarded_if_needed(id);
        self.sync_active_webview_visibility();
        self.set_content_focused(content_focused);
        Some(id)
    }

    /// Cycles active tab forward or backward.
    pub fn cycle_tab(&mut self, forward: bool, content_focused: bool) -> Option<ServoTabId> {
        if let Some(prev) = self.tabs.active_tab_id() {
            self.tab_last_active.insert(prev, Instant::now());
        }
        let id = self.tabs.cycle_tab(forward)?;
        self.tab_last_active.insert(id, Instant::now());
        self.restore_discarded_if_needed(id);
        self.sync_active_webview_visibility();
        self.set_content_focused(content_focused);
        Some(id)
    }

    /// Closes `tab_id`, marks it destroyed (suppressing stale events), and drops its `WebView`.
    pub fn close_tab(&mut self, tab_id: ServoTabId) -> Option<ServoTabId> {
        let (closed, next_active) = self.tabs.close_tab(tab_id);
        if !closed {
            return next_active;
        }
        let closed_pids = self
            .webviews
            .get(&tab_id)
            .map(|wv| servo_constellation::webview_content_process_pids(wv.id()))
            .unwrap_or_default();
        {
            let mut st = self.delegate_state.borrow_mut();
            st.mark_destroyed(tab_id);
            st.favicon_changes.remove(&tab_id);
            st.stop_requested.remove(&tab_id);
            st.animating_tabs.remove(&tab_id);
            st.frame_ready_tabs.remove(&tab_id);
            st.first_render_at.remove(&tab_id);
            st.tab_urls.remove(&tab_id);
            st.tab_blocked_counts.remove(&tab_id);
            st.tab_cosmetic_applied.remove(&tab_id);
            if let Some(wv) = self.webviews.remove(&tab_id) {
                st.webview_to_tab.remove(&wv.id());
                drop(wv);
            }
        }
        if !closed_pids.is_empty() {
            let mut remaining = HashSet::new();
            for other_wv in self.webviews.values() {
                for pid in servo_constellation::webview_content_process_pids(other_wv.id()) {
                    remaining.insert(pid);
                }
            }
            for pid in closed_pids {
                if !remaining.contains(&pid) {
                    crate::media_backend::clear_pid_mute(pid);
                }
            }
        }
        self.tab_created_at.remove(&tab_id);
        self.tab_last_active.remove(&tab_id);
        if let Some(ref servo) = self.servo {
            servo.spin_event_loop();
        }
        if self.webviews.is_empty() {
            self.reclaim_memory();
        }
        self.sync_active_webview_visibility();
        next_active
    }

    /// Reclaims idle browser-side caches and shrinks empty shell buffers without weakening security.
    pub fn reclaim_memory(&mut self) {
        if let Some(ref servo) = self.servo {
            servo.network_manager().clear_cache();
        }
        let mut st = self.delegate_state.borrow_mut();
        if self.webviews.is_empty() {
            st.webview_to_tab.shrink_to_fit();
            st.pending_events.shrink_to_fit();
            st.favicon_changes.shrink_to_fit();
            st.stop_requested.shrink_to_fit();
            st.animating_tabs.shrink_to_fit();
            st.frame_ready_tabs.shrink_to_fit();
            st.first_render_at.shrink_to_fit();
            st.tab_urls.shrink_to_fit();
            st.tab_blocked_counts.shrink_to_fit();
            st.tab_cosmetic_applied.shrink_to_fit();
        }
        drop(st);
        if self.webviews.is_empty() {
            self.webviews.shrink_to_fit();
            self.tab_created_at.shrink_to_fit();
            self.tab_last_active.shrink_to_fit();
        }
    }

    /// Navigates back in history for `tab_id`.
    pub fn go_back(&mut self, tab_id: ServoTabId) {
        let should_go = self.webviews.get(&tab_id).is_some_and(WebView::can_go_back);
        if should_go {
            {
                let mut st = self.delegate_state.borrow_mut();
                st.tab_blocked_counts.insert(tab_id, 0);
                st.tab_cosmetic_applied.remove(&tab_id);
            }
            self.tabs.begin_navigation(tab_id);
            if let Some(wv) = self.webviews.get(&tab_id) {
                wv.go_back(1);
            }
        }
    }

    /// Navigates forward in history for `tab_id`.
    pub fn go_forward(&mut self, tab_id: ServoTabId) {
        let should_go = self
            .webviews
            .get(&tab_id)
            .is_some_and(WebView::can_go_forward);
        if should_go {
            {
                let mut st = self.delegate_state.borrow_mut();
                st.tab_blocked_counts.insert(tab_id, 0);
                st.tab_cosmetic_applied.remove(&tab_id);
            }
            self.tabs.begin_navigation(tab_id);
            if let Some(wv) = self.webviews.get(&tab_id) {
                wv.go_forward(1);
            }
        }
    }

    /// Reloads `tab_id`.
    pub fn reload(&mut self, tab_id: ServoTabId) {
        {
            let mut st = self.delegate_state.borrow_mut();
            st.stop_requested.remove(&tab_id);
            st.tab_blocked_counts.insert(tab_id, 0);
            st.tab_cosmetic_applied.remove(&tab_id);
        }
        if let Some(wv) = self.webviews.get(&tab_id) {
            self.tabs.begin_navigation(tab_id);
            wv.reload();
        }
    }

    /// Best-effort stop for `tab_id` (cancels queued resource loads in `load_web_resource`).
    pub fn stop(&mut self, tab_id: ServoTabId) {
        self.delegate_state
            .borrow_mut()
            .stop_requested
            .insert(tab_id);
        let _ = self.tabs.apply_event(&ServoTabEvent::LoadStatusChanged {
            tab_id,
            status: TabLoadStatus::Idle,
        });
    }

    /// Sets zoom factor on active `WebView` (`0.5..=3.0`).
    pub fn set_active_zoom(&self, zoom: f32) {
        if let Some(wv) = self.active_webview() {
            wv.set_page_zoom(zoom.clamp(0.5, 3.0));
        }
    }

    /// Updates keyboard focus on the active `WebView`.
    pub fn set_content_focused(&self, focused: bool) {
        let active_id = self.tabs.active_tab_id();
        for (id, wv) in &self.webviews {
            wv.set_focused(focused && Some(*id) == active_id);
        }
    }

    /// Resizes the single shared `SoftwareRenderingContext` and all live `WebView`s.
    pub fn resize_content(&mut self, width: u32, height: u32) {
        let safe = PhysicalSize::new(width.max(1), height.max(1));
        if self.content_size == safe {
            return;
        }
        self.content_size = safe;
        // Servo's Painter::resize_rendering_context compares the shared surface
        // size before updating all attached viewports. Pre-sizing that surface
        // here or in the window presenter would suppress reflow entirely.
        if let Some(view) = self.webviews.values().next() {
            view.resize(safe);
        } else if let Some(rc) = &self.rendering_context {
            rc.resize(safe);
        }
        self.delegate_state.borrow_mut().dirty_frame = true;
    }

    /// Updates `HiDPI` scale factor across all live `WebView`s.
    pub fn set_hidpi_scale_factor(&mut self, scale_factor: f64) {
        let f = (scale_factor as f32).max(1.0);
        self.hidpi_scale = f;
        let scale = euclid_scale(f);
        for wv in self.webviews.values() {
            wv.set_hidpi_scale_factor(scale);
        }
    }

    /// Pumps Servo's event loop, adopts any auxiliary popups, and returns drained [`ServoTabEvent`]s.
    pub fn poll(&mut self) -> Vec<ServoTabEvent> {
        self.woke.store(false, Ordering::Release);
        if let Some(ref servo) = self.servo {
            servo.spin_event_loop();
        }

        // Adopt auxiliary WebViews requested via `window.open` onto the shared RenderingContext.
        let popups = std::mem::take(&mut self.delegate_state.borrow_mut().pending_popups);
        for (parent_id, wv, url_opt) in popups {
            let init_url = url_opt.unwrap_or_else(|| String::from("about:blank"));
            let new_id = if self.ephemeral_config_dir.is_some() {
                self.tabs.create_private_tab(&init_url, true)
            } else {
                self.tabs.create_tab(&init_url, true)
            };
            self.tab_created_at.insert(new_id, Instant::now());
            wv.resize(self.content_size);
            {
                let mut st = self.delegate_state.borrow_mut();
                st.webview_to_tab.insert(wv.id(), new_id);
                st.tab_urls.insert(new_id, init_url.clone());
                st.tab_blocked_counts.insert(new_id, 0);
            }
            self.webviews.insert(new_id, wv);
            self.delegate_state
                .borrow_mut()
                .push_event(ServoTabEvent::NewTabRequested {
                    parent_tab_id: parent_id,
                    url: Some(init_url),
                });
            self.sync_active_webview_visibility();
        }

        let (mut events, ready_times) = {
            let mut st = self.delegate_state.borrow_mut();
            let mut evs: Vec<ServoTabEvent> =
                self.servo_delegate_state.borrow_mut().drain(..).collect();
            evs.extend(st.pending_events.drain(..));
            for id in st.favicon_changes.drain() {
                self.tabs
                    .set_favicon(id, self.webviews.get(&id).and_then(tab_icon));
            }
            let times: Vec<(ServoTabId, Instant)> = st.first_render_at.drain().collect();
            (evs, times)
        };

        for (tab_id, instant) in ready_times {
            if let Some(created) = self.tab_created_at.get(&tab_id) {
                let ms = instant.duration_since(*created).as_millis() as u64;
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    if tab.first_render_ms.is_none() {
                        tab.first_render_ms = Some(ms);
                    }
                }
            }
        }

        events.retain(|ev| {
            // Apply live events; drop stale events targeting destroyed tabs.
            self.tabs.apply_event(ev)
        });

        events
    }

    /// True if Servo has painted a dirty frame waiting to be presented.
    pub fn has_dirty_frame(&self) -> bool {
        self.delegate_state.borrow().dirty_frame
    }

    /// Last cursor hint reported by Servo for the active `WebView`.
    pub fn cursor_hint(&self) -> crate::chrome::CursorHint {
        match self.delegate_state.borrow().last_cursor {
            Cursor::Pointer | Cursor::ContextMenu | Cursor::Grab | Cursor::Grabbing => {
                crate::chrome::CursorHint::Pointer
            }
            Cursor::Text | Cursor::VerticalText => crate::chrome::CursorHint::Text,
            Cursor::NsResize | Cursor::NResize | Cursor::SResize | Cursor::RowResize => {
                crate::chrome::CursorHint::ResizeNS
            }
            Cursor::EwResize | Cursor::EResize | Cursor::WResize | Cursor::ColResize => {
                crate::chrome::CursorHint::ResizeEW
            }
            Cursor::NeswResize | Cursor::NeResize | Cursor::SwResize => {
                crate::chrome::CursorHint::ResizeNESW
            }
            Cursor::NwseResize | Cursor::NwResize | Cursor::SeResize => {
                crate::chrome::CursorHint::ResizeNWSE
            }
            _ => crate::chrome::CursorHint::Default,
        }
    }

    /// Calls `paint()` on the active `WebView` without full RGBA readback.
    ///
    /// Needed to drive Servo's internal `ScreenshotTaker::maybe_take_screenshots()`
    /// inside `Painter::paint()` when awaiting `WebView::take_screenshot()`.
    pub fn paint_active_only(&mut self) -> bool {
        let Some(active_id) = self.tabs.active_tab_id() else {
            return false;
        };
        if self
            .tabs
            .get(active_id)
            .is_none_or(|t| t.nav.is_internal_page)
        {
            return false;
        }
        let (Some(wv), Some(rc)) = (
            self.webviews.get(&active_id),
            self.rendering_context.as_ref(),
        ) else {
            return false;
        };
        let _ = rc.make_current();
        wv.paint();
        let mut st = self.delegate_state.borrow_mut();
        st.dirty_frame = false;
        st.frame_ready_dirty = false;
        true
    }

    /// Captures a compositor-synchronized RGBA8 screenshot of the active tab.
    ///
    /// Uses Servo `0.9.0`'s 3-phase `WebView::take_screenshot()` readiness pipeline
    /// while pumping `poll()` and `paint_active_only()` so `Painter::paint()` resolves
    /// pending screenshots without fixed sleeps. Preserves strict navigation-generation
    /// matching per attempt while performing up to 3 bounded retries if a rapid
    /// ad/analytics redirect supersedes the generation during capture (e.g. `vnexpress`).
    /// Falls back to a `FrameReady`-verified readback only on timeout if a frame was
    /// already committed for the active navigation generation.
    ///
    /// Note on Servo `0.9.0` media UI: native `<video controls>` UA widget is disabled
    /// upstream (`htmlmediaelement.rs:354-399`: `should_mark_as_ua_widget() -> false`)
    /// even though `media-controls.js:458-469` and `fullscreen_is_supported() -> true`
    /// exist; custom JS controls and DOM `requestFullscreen()` are supported.
    ///
    /// # Errors
    /// Returns [`ServoShellError`] if no active web tab exists, the tab is closed or
    /// crashed, navigation is superseded on all retry attempts, or waiting times out
    /// without any committed frame.
    pub fn capture_active_screenshot(
        &mut self,
        timeout: std::time::Duration,
    ) -> Result<CapturedScreenshot, ServoShellError> {
        const MAX_ATTEMPTS: usize = 3;
        let start = Instant::now();
        let mut last_superseded_err: Option<ServoShellError> = None;

        for attempt in 0..MAX_ATTEMPTS {
            let (start_tab_id, start_gen) = {
                let tab = self
                    .tabs
                    .active_tab()
                    .ok_or_else(|| ServoShellError::Render(String::from("no active tab")))?;
                if tab.nav.is_internal_page {
                    return Err(ServoShellError::Render(String::from(
                        "cannot capture web screenshot of internal page",
                    )));
                }
                if tab.frame_state == FrameLifecycleState::Crashed {
                    return Err(ServoShellError::Render(format!(
                        "tab {} crashed before screenshot",
                        tab.id
                    )));
                }
                (tab.id, tab.navigation_generation)
            };

            if let Err(err) = self.wait_for_active_load(start_tab_id, start_gen, start, timeout) {
                let is_superseded = matches!(
                    &err,
                    ServoShellError::Render(msg) if msg.starts_with("navigation superseded ")
                );
                if is_superseded && attempt + 1 < MAX_ATTEMPTS && start.elapsed() < timeout {
                    last_superseded_err = Some(err);
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    continue;
                }
                return Err(err);
            }

            let result_slot: Rc<
                RefCell<Option<Result<servo::RgbaImage, servo::ScreenshotCaptureError>>>,
            > = Rc::new(RefCell::new(None));
            let slot_cb = Rc::clone(&result_slot);
            {
                let wv = self
                    .webviews
                    .get(&start_tab_id)
                    .ok_or(ServoShellError::TabNotFound(start_tab_id))?;
                wv.show();
                wv.resize(self.content_size);
                wv.take_screenshot(None, move |res| {
                    *slot_cb.borrow_mut() = Some(res);
                });
            }

            let mut last_paint = Instant::now();
            let mut superseded_err: Option<ServoShellError> = None;
            // Do NOT call `paint_active_only()` eagerly right after `take_screenshot()`:
            // calling `render()` before WebRender publishes the new pipeline's display list
            // can clear the framebuffer to white and let `maybe_take_screenshots()` read back
            // a blank (255,255,255) frame. Wait for `FrameReady` / `dirty_frame` instead.

            while start.elapsed() < timeout {
                let events = self.poll();
                let saw_frame_ready = events.iter().any(|ev| {
                    matches!(
                        ev,
                        ServoTabEvent::FrameReady { tab_id } if *tab_id == start_tab_id
                    )
                });

                let Some(tab) = self.tabs.get(start_tab_id) else {
                    return Err(ServoShellError::TabNotFound(start_tab_id));
                };
                if tab.destroyed || tab.frame_state == FrameLifecycleState::Crashed {
                    return Err(ServoShellError::Render(format!(
                        "tab {start_tab_id} closed or crashed during screenshot"
                    )));
                }
                if tab.navigation_generation != start_gen {
                    superseded_err = Some(ServoShellError::Render(format!(
                        "navigation superseded during screenshot (expected gen {start_gen}, now {})",
                        tab.navigation_generation
                    )));
                    break;
                }

                if let Some(res) = result_slot.borrow_mut().take() {
                    return self.finalize_take_screenshot(start_tab_id, start_gen, start, res);
                }

                let periodic_pump = start.elapsed() >= std::time::Duration::from_millis(250)
                    && last_paint.elapsed() >= std::time::Duration::from_millis(50);
                let frame_ready_dirty = self.delegate_state.borrow().frame_ready_dirty;
                if saw_frame_ready || frame_ready_dirty || periodic_pump {
                    let _ = self.paint_active_only();
                    last_paint = Instant::now();
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }

            if let Some(err) = superseded_err {
                if attempt + 1 < MAX_ATTEMPTS && start.elapsed() < timeout {
                    last_superseded_err = Some(err);
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    continue;
                }
                return Err(err);
            }

            // Timeout fallback: ONLY if Servo already committed a frame for this exact generation.
            let has_committed_frame = self.tabs.get(start_tab_id).is_some_and(|t| {
                t.navigation_generation == start_gen
                    && t.frame_ready_generation >= start_gen
                    && t.committed_frames > 0
            });
            if has_committed_frame {
                if let Some((w, h, rgba)) = self.paint_active_to_rgba() {
                    return Ok(CapturedScreenshot {
                        width: w,
                        height: h,
                        rgba,
                        navigation_generation: start_gen,
                        capture_ms: start.elapsed().as_millis() as u64,
                        source: "frame_ready_fallback",
                    });
                }
            }

            self.tabs.mark_frame_timed_out(start_tab_id);
            return Err(ServoShellError::Timeout(format!(
                "screenshot timed out after {}ms (tab={start_tab_id}, gen={start_gen}, committed={has_committed_frame})",
                timeout.as_millis()
            )));
        }

        Err(last_superseded_err.unwrap_or_else(|| {
            ServoShellError::Render(String::from("navigation superseded during screenshot"))
        }))
    }

    fn finalize_take_screenshot(
        &mut self,
        start_tab_id: ServoTabId,
        start_gen: u64,
        start: Instant,
        res: Result<servo::RgbaImage, servo::ScreenshotCaptureError>,
    ) -> Result<CapturedScreenshot, ServoShellError> {
        match res {
            Ok(img) => {
                let (w, h) = img.dimensions();
                self.tabs.mark_frame_presented(start_tab_id);
                self.frames_presented += 1;
                if self.first_render_ms.get().is_none() {
                    self.first_render_ms
                        .set(Some(self.launch_start.elapsed().as_millis() as u64));
                }
                Ok(CapturedScreenshot {
                    width: w,
                    height: h,
                    rgba: img.into_raw(),
                    navigation_generation: start_gen,
                    capture_ms: start.elapsed().as_millis() as u64,
                    source: "servo_take_screenshot",
                })
            }
            Err(err) => Err(ServoShellError::Render(format!(
                "take_screenshot failed: {err:?}"
            ))),
        }
    }

    fn wait_for_active_load(
        &mut self,
        start_tab_id: ServoTabId,
        start_gen: u64,
        start: Instant,
        timeout: std::time::Duration,
    ) -> Result<(), ServoShellError> {
        while start.elapsed() < timeout {
            let tab_loading = self
                .tabs
                .get(start_tab_id)
                .is_some_and(|t| t.nav.load_status.is_loading());
            let is_failed = self
                .tabs
                .get(start_tab_id)
                .is_some_and(|t| matches!(t.nav.load_status, TabLoadStatus::Failed(_)));
            let wv_loading = self
                .webviews
                .get(&start_tab_id)
                .is_some_and(|wv| !matches!(wv.load_status(), LoadStatus::Complete));
            if is_failed || (!tab_loading && !wv_loading) {
                break;
            }
            let _ = self.poll();
            let Some(tab) = self.tabs.get(start_tab_id) else {
                return Err(ServoShellError::TabNotFound(start_tab_id));
            };
            if tab.destroyed || tab.frame_state == FrameLifecycleState::Crashed {
                return Err(ServoShellError::Render(format!(
                    "tab {start_tab_id} closed or crashed while loading"
                )));
            }
            if tab.navigation_generation != start_gen {
                return Err(ServoShellError::Render(format!(
                    "navigation superseded while loading (expected gen {start_gen}, now {})",
                    tab.navigation_generation
                )));
            }
            if self.delegate_state.borrow().frame_ready_dirty {
                let _ = self.paint_active_only();
            } else {
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
        }
        Ok(())
    }

    /// Paints the active `WebView` and reads back top-down RGBA8 pixels from the shared context.
    pub fn paint_active_to_rgba(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        let active_id = self.tabs.active_tab_id()?;
        if self.tabs.get(active_id)?.nav.is_internal_page {
            return None;
        }
        let wv = self.webviews.get(&active_id)?;
        let rc = self.rendering_context.as_ref()?;
        let _ = rc.make_current();
        wv.paint();
        let sz = rc.size();
        let rect = DeviceIntRect::from_origin_and_size(
            DeviceIntPoint::new(0, 0),
            DeviceIntSize::new(sz.width as i32, sz.height as i32),
        );
        let img = rc.read_to_image(rect)?;
        {
            let mut st = self.delegate_state.borrow_mut();
            st.dirty_frame = false;
            st.frame_ready_dirty = false;
        }
        self.tabs.mark_frame_presented(active_id);
        self.frames_presented += 1;
        if self.first_render_ms.get().is_none() {
            self.first_render_ms
                .set(Some(self.launch_start.elapsed().as_millis() as u64));
        }
        let (w, h) = img.dimensions();
        Some((w, h, img.into_raw()))
    }

    /// Forwards a translated pointer-move event to the active `WebView`.
    pub fn forward_mouse_move(&self, local_x: f64, local_y: f64) {
        if let Some(wv) = self.active_webview() {
            wv.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(
                WebViewPoint::Device(DevicePoint::new(local_x as f32, local_y as f32)),
            )));
        }
    }

    /// Notifies the active `WebView` that the pointer left the content viewport.
    pub fn forward_mouse_leave(&self) {
        if let Some(wv) = self.active_webview() {
            wv.notify_input_event(InputEvent::MouseLeftViewport(
                MouseLeftViewportEvent::default(),
            ));
        }
    }

    /// Forwards a mouse button press/release at content-local physical coordinates.
    pub fn forward_mouse_button(
        &self,
        button: WinitButton,
        state: ElementState,
        local_x: f64,
        local_y: f64,
    ) {
        if let Some(wv) = self.active_webview() {
            let mapped_btn = match button {
                WinitButton::Left => MouseButton::Primary,
                WinitButton::Right => MouseButton::Secondary,
                WinitButton::Middle => MouseButton::Auxiliary,
                WinitButton::Back => MouseButton::Back,
                WinitButton::Forward => MouseButton::Forward,
                WinitButton::Other(n) => MouseButton::Other(n),
            };
            let action = match state {
                ElementState::Pressed => MouseButtonAction::Down,
                ElementState::Released => MouseButtonAction::Up,
            };
            wv.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(
                action,
                mapped_btn,
                WebViewPoint::Device(DevicePoint::new(local_x as f32, local_y as f32)),
            )));
        }
    }

    /// Forwards a wheel/touchpad scroll event at content-local physical coordinates.
    ///
    /// Converts `LineDelta` via Windows `SPI_GETWHEELSCROLLLINES` × `36.0 CSS px/line` × DPI
    /// into `WheelMode::DeltaPixel` because Servo `0.9.0` treats `WheelEvent::delta` directly
    /// as device pixels (`servo-paint-0.9.0/webview_renderer.rs:1202-1209`).
    pub fn forward_wheel(
        &self,
        delta: MouseScrollDelta,
        mods: ModifiersState,
        local_x: f64,
        local_y: f64,
    ) {
        if let Some(wv) = self.active_webview() {
            let scale = f64::from(self.hidpi_scale.max(0.5));
            let viewport_h_css = (f64::from(self.content_size.height.max(1)) / scale).max(1.0);
            let scroll_lines = helix_sandbox::query_wheel_scroll_lines();
            let (delta_x, delta_y) = match delta {
                MouseScrollDelta::LineDelta(x, y) => {
                    crate::chrome::scrollbar::compute_wheel_delta_px(
                        f64::from(x),
                        f64::from(y),
                        None,
                        None,
                        scale,
                        scroll_lines,
                        viewport_h_css,
                    )
                }
                MouseScrollDelta::PixelDelta(pos) => {
                    crate::chrome::scrollbar::compute_wheel_delta_px(
                        0.0,
                        0.0,
                        Some(pos.x),
                        Some(pos.y),
                        scale,
                        scroll_lines,
                        viewport_h_css,
                    )
                }
            };
            let pt = WebViewPoint::Device(DevicePoint::new(local_x as f32, local_y as f32));
            wv.notify_input_event(InputEvent::Wheel(WheelEvent::new(
                WheelDelta {
                    x: delta_x,
                    y: delta_y,
                    z: 0.0,
                    mode: WheelMode::DeltaPixel,
                },
                pt,
                map_winit_modifiers(mods),
            )));
        }
    }

    /// Resolves a pending web context menu with a Servo [`ContextMenuAction`].
    pub fn respond_context_menu_action(&self, control_key: u64, action: ContextMenuAction) {
        if let Some(menu) = self
            .delegate_state
            .borrow_mut()
            .context_menus
            .remove(&control_key)
        {
            menu.select(action);
        }
    }

    /// Dismisses a pending web context menu without selecting an action.
    pub fn dismiss_context_menu(&self, control_key: u64) {
        if let Some(menu) = self
            .delegate_state
            .borrow_mut()
            .context_menus
            .remove(&control_key)
        {
            menu.dismiss();
        }
    }

    /// Submits the chosen `<option>` ID for a pending `<select>` dropdown.
    pub fn respond_select(&self, control_key: u64, option_id: usize) {
        if let Some(mut sel) = self
            .delegate_state
            .borrow_mut()
            .select_controls
            .remove(&control_key)
        {
            sel.select(vec![option_id]);
            sel.submit();
        }
    }

    /// Dismisses a pending `<select>` dropdown keeping its prior selection.
    pub fn dismiss_select(&self, control_key: u64) {
        if let Some(sel) = self
            .delegate_state
            .borrow_mut()
            .select_controls
            .remove(&control_key)
        {
            sel.submit();
        }
    }

    /// Resolves a pending JS `alert`/`confirm`/`prompt` dialog.
    pub fn respond_simple_dialog(
        &self,
        control_key: u64,
        accepted: bool,
        prompt_value: Option<&str>,
    ) {
        if let Some(dialog) = self
            .delegate_state
            .borrow_mut()
            .simple_dialogs
            .remove(&control_key)
        {
            match dialog {
                SimpleDialog::Alert(a) => a.confirm(),
                SimpleDialog::Confirm(c) => {
                    if accepted {
                        c.confirm();
                    } else {
                        c.dismiss();
                    }
                }
                SimpleDialog::Prompt(mut p) => {
                    if accepted {
                        if let Some(v) = prompt_value {
                            p.set_current_value(v);
                        }
                        p.confirm();
                    } else {
                        p.dismiss();
                    }
                }
            }
        }
    }

    /// Takes ownership of a pending [`FilePicker`] handle so a worker thread can run the OS dialog
    /// without blocking the UI event loop.
    pub fn take_file_picker(&self, control_key: u64) -> Option<FilePicker> {
        self.delegate_state
            .borrow_mut()
            .file_pickers
            .remove(&control_key)
    }

    /// Resolves a pending `<input type="color">` swatch picker.
    pub fn respond_color_picker(&self, control_key: u64, rgb: Option<(u8, u8, u8)>) {
        if let Some(mut cp) = self
            .delegate_state
            .borrow_mut()
            .color_pickers
            .remove(&control_key)
        {
            if let Some((red, green, blue)) = rgb {
                cp.select(Some(RgbColor { red, green, blue }));
            }
            cp.submit();
        }
    }

    /// Forwards a keyboard event with physical key code mapping to the active `WebView`.
    pub fn forward_key_with_code(
        &self,
        logical_key: &WinitKey,
        physical_key: PhysicalKey,
        state: ElementState,
        mods: ModifiersState,
        repeat: bool,
    ) {
        if let Some(wv) = self.active_webview() {
            let key_state = match state {
                ElementState::Pressed => KeyState::Down,
                ElementState::Released => KeyState::Up,
            };
            let key = map_winit_key(logical_key);
            let code = map_winit_code(physical_key);
            let ev = servo::KeyboardEvent::new_without_event(
                key_state,
                key,
                code,
                Location::Standard,
                map_winit_modifiers(mods),
                repeat,
                false,
            );
            wv.notify_input_event(InputEvent::Keyboard(ev));
        }
    }

    /// Forwards a keyboard event to the active `WebView`.
    pub fn forward_key(
        &self,
        logical_key: &WinitKey,
        state: ElementState,
        mods: ModifiersState,
        repeat: bool,
    ) {
        self.forward_key_with_code(
            logical_key,
            PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
            state,
            mods,
            repeat,
        );
    }

    /// Forwards an IME composition lifecycle transition (`Start`, `Update`, `End`).
    pub fn forward_ime_composition(&self, state: crate::ime::ServoCompState, data: String) {
        if let Some(wv) = self.active_webview() {
            let comp_state = match state {
                crate::ime::ServoCompState::Start => CompositionState::Start,
                crate::ime::ServoCompState::Update => CompositionState::Update,
                crate::ime::ServoCompState::End => CompositionState::End,
            };
            wv.notify_input_event(InputEvent::Ime(servo::ImeEvent::Composition(
                CompositionEvent {
                    state: comp_state,
                    data,
                },
            )));
        }
    }

    /// Dismisses Servo's active input method (note: blurs focused element to viewport).
    pub fn forward_ime_dismiss(&self) {
        if let Some(wv) = self.active_webview() {
            wv.notify_input_event(InputEvent::Ime(servo::ImeEvent::Dismissed));
        }
    }

    /// Forwards committed IME text directly to the active `WebView`.
    pub fn forward_ime_commit(&self, text: String) {
        if let Some(wv) = self.active_webview() {
            wv.notify_input_event(InputEvent::Ime(servo::ImeEvent::Commit(text)));
        }
    }

    /// Evaluates JavaScript on the active tab asynchronously, returning the string result over `mpsc`.
    pub(crate) fn evaluate_js_async(
        &self,
        script: String,
    ) -> Option<std::sync::mpsc::Receiver<Result<String, String>>> {
        let wv = self.active_webview()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = self.wake_callback.clone();
        wv.evaluate_javascript(script, move |result| {
            let mapped = result
                .map(|val| js_value_to_string(&val))
                .map_err(|err| format!("{err:?}"));
            let _ = tx.send(mapped);
            if let Some(ref cb) = wake {
                cb();
            }
        });
        Some(rx)
    }

    /// Queries the active document's scroll geometry asynchronously for overlay scrollbars.
    pub(crate) fn query_scrollbar_metrics(&self) -> Option<std::sync::mpsc::Receiver<String>> {
        let wv = self.active_webview()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = self.wake_callback.clone();
        wv.evaluate_javascript(
            String::from(crate::chrome::scrollbar::SCROLLBAR_QUERY_JS),
            move |result| {
                if let Ok(servo::JSValue::String(s)) = result {
                    let _ = tx.send(s);
                    if let Some(ref cb) = wake {
                        cb();
                    }
                }
            },
        );
        Some(rx)
    }

    /// Scrolls the active document instantaneously to CSS coordinates `(x, y)`.
    pub(crate) fn scroll_active_to(&self, x: f64, y: f64) {
        if let Some(wv) = self.active_webview() {
            wv.evaluate_javascript(crate::chrome::scrollbar::scroll_target_js(x, y), |_| {});
        }
    }

    /// Search visible text without adding DOM nodes, style rules or page globals.
    /// Delivery is asynchronous. A superseded search drops its receiver.
    pub(crate) fn find_text(
        &self,
        query: &str,
        index: usize,
    ) -> Option<std::sync::mpsc::Receiver<String>> {
        let wv = self.active_webview()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let script = include_str!("find.js")
            .replace("__INDEX__", &index.to_string())
            .replace("__QUERY__", &json_quote_str(query));
        wv.evaluate_javascript(script, move |result| {
            let label = match result {
                Ok(servo::JSValue::String(s)) if s.len() < 32 => s,
                _ => String::from("Unavailable"),
            };
            let _ = tx.send(label);
        });
        Some(rx)
    }

    /// Evaluates JavaScript on the active tab and waits up to `timeout` for the result.
    ///
    /// # Errors
    /// Returns [`ServoShellError`] if no active `WebView` exists, evaluation fails, or times out.
    pub fn evaluate_active_js(
        &mut self,
        script: &str,
        timeout: std::time::Duration,
    ) -> Result<String, ServoShellError> {
        let result_slot: Rc<
            RefCell<Option<Result<servo::JSValue, servo::JavaScriptEvaluationError>>>,
        > = Rc::new(RefCell::new(None));
        let slot_cb = Rc::clone(&result_slot);
        {
            let Some(wv) = self.active_webview() else {
                return Err(ServoShellError::Render(String::from(
                    "no active webview for JS probe",
                )));
            };
            wv.evaluate_javascript(script, move |res| {
                *slot_cb.borrow_mut() = Some(res);
            });
        }
        let start = Instant::now();
        while start.elapsed() < timeout {
            let _ = self.poll();
            if let Some(res) = result_slot.borrow_mut().take() {
                return match res {
                    Ok(val) => Ok(js_value_to_string(&val)),
                    Err(err) => Err(ServoShellError::Render(format!("JS eval error: {err:?}"))),
                };
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        Err(ServoShellError::Timeout(String::from("JS probe timed out")))
    }

    /// Captures a point-in-time resource & memory observability snapshot.
    pub fn snapshot_metrics(&self) -> ShellMetricsSnapshot {
        let (pids, verified, sid) = if self.sandbox_enabled {
            global_tracker().lock().map_or_else(
                |_| (Vec::new(), 0, None),
                |tr| {
                    (
                        tr.live_pids.clone(),
                        tr.verified_count,
                        tr.appcontainer_sid.clone(),
                    )
                },
            )
        } else {
            (Vec::new(), 0, None)
        };
        let proc_count = if self.sandbox_enabled {
            pids.len()
        } else {
            usize::from(self.multiprocess_enabled) * self.webviews.len()
        };
        let mut snap = ShellMetricsSnapshot {
            gpu_memory_bytes: None,
            gpu_memory_note: if self.backend_label == "gpu-wgl-d3d11" {
                format!(
                    "gpu-wgl-d3d11 (adapter_luid={})",
                    self.adapter_luid
                        .map_or_else(|| String::from("none"), |l| format!("0x{l:x}"))
                )
            } else {
                String::from("software-gl-readback (no dedicated VRAM allocation)")
            },
            webview_count: self.webviews.len(),
            tab_count: self.tabs.len(),
            content_process_count: proc_count,
            rendering_context_count: usize::from(self.rendering_context.is_some()),
            image_cache_bytes: None,
            first_render_ms: self.first_render_ms.get(),
            frames_presented: self.frames_presented,
            tabs_created: self.tabs.total_created(),
            tabs_closed: self.tabs.total_closed(),
            multiprocess_enabled: self.multiprocess_enabled,
            sandbox_enabled: self.sandbox_enabled,
            content_process_pids: pids,
            sandbox_verified_count: verified,
            appcontainer_sid: sid,
            ..ShellMetricsSnapshot::default()
        };
        snap.sample_current_process();
        snap
    }

    /// Marks one frame presented when presented directly on GPU without CPU readback.
    pub fn record_gpu_frame_presented(&mut self) {
        if let Some(active_id) = self.tabs.active_tab_id() {
            self.tabs.mark_frame_presented(active_id);
        }
        self.frames_presented += 1;
        if self.first_render_ms.get().is_none() {
            self.first_render_ms
                .set(Some(self.launch_start.elapsed().as_millis() as u64));
        }
    }

    /// Runs a deterministic shutdown: drops all `WebView`s, spins once, drops `Servo` & context.
    pub fn shutdown(&mut self) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        let trace = std::env::var_os("HELIX_TRACE_SHUTDOWN").is_some();
        let t0 = Instant::now();
        if trace {
            eprintln!("[SHUTDOWN +0ms] begin");
        }
        {
            let mut st = self.delegate_state.borrow_mut();
            // Mark all tabs as stopped first so any in-flight subresources (e.g. YouTube under Shields)
            // cancel immediately instead of stalling teardown.
            let tab_ids: Vec<ServoTabId> = self.webviews.keys().copied().collect();
            for tab_id in tab_ids {
                st.stop_requested.insert(tab_id);
            }
            for (tab_id, wv) in self.webviews.drain() {
                st.mark_destroyed(tab_id);
                st.webview_to_tab.remove(&wv.id());
                drop(wv);
            }
            st.pending_popups.clear();
            st.tab_urls.clear();
            st.tab_blocked_counts.clear();
            st.tab_cosmetic_applied.clear();
            st.self_delegate = None;
        }
        if trace {
            eprintln!(
                "[SHUTDOWN +{}ms] webviews drained",
                t0.elapsed().as_millis()
            );
        }
        if let Some(ref servo) = self.servo {
            // Bound teardown event-loop spin so blocked network/IPC teardown never hangs past CLI ceilings.
            let spin_start = Instant::now();
            servo.spin_event_loop();
            if spin_start.elapsed() < Duration::from_millis(1500) {
                // One quick pass allows IPC drop notifications to flush cleanly.
                servo.spin_event_loop();
            }
        }
        if trace {
            eprintln!("[SHUTDOWN +{}ms] spin complete", t0.elapsed().as_millis());
        }
        drop(self.servo.take());
        if trace {
            eprintln!("[SHUTDOWN +{}ms] servo dropped", t0.elapsed().as_millis());
        }
        drop(self.rendering_context.take());
        if trace {
            eprintln!("[SHUTDOWN +{}ms] rc dropped", t0.elapsed().as_millis());
        }
        #[cfg(windows)]
        {
            let tracked = global_tracker()
                .lock()
                .map(|g| g.live_pids.clone())
                .unwrap_or_default();
            for pid in tracked {
                let _ = helix_sandbox::terminate_process_if_alive(pid, 1);
            }
        }
        if let Some(broker) = crate::media_backend::get_global_broker() {
            let snap = broker.gpu_registry().snapshot();
            if snap.gpu_frames_ready > 0
                || snap.gpu_frames_presented > 0
                || snap.cpu_readback_frames > 0
                || snap.cpu_fallback_frames > 0
            {
                println!(
                    "GPU_MEDIA_STATS={{\"active_pools\":{},\"in_use_slots\":{},\"gpu_frames_ready\":{},\"gpu_frames_presented\":{},\"cpu_fallback_frames\":{},\"cpu_readback_frames\":{}}}",
                    snap.active_pools,
                    snap.in_use_slots,
                    snap.gpu_frames_ready,
                    snap.gpu_frames_presented,
                    snap.cpu_fallback_frames,
                    snap.cpu_readback_frames
                );
            }
        }
        crate::media_backend::shutdown_global_broker();
        if let Some(dir) = self.ephemeral_config_dir.take() {
            cleanup_ephemeral_dir(&dir);
        }
    }

    /// Tells the active page's `WebView` to exit DOM fullscreen (`document.exitFullscreen()`).
    pub fn exit_active_fullscreen(&self) {
        if let Some(wv) = self.active_webview() {
            wv.exit_fullscreen();
        }
    }

    /// Applies `tab_id`'s current `muted` flag to the isolated WASAPI `MediaBroker`.
    ///
    /// In multiprocess mode, mutes per content-process OS PID when isolated to `tab_id`
    /// (preventing cross-tab bleed). When multiple tabs share the same PID (`ProcessSiteKey`
    /// reuse on same site, or multi-tab single-process mode), returns
    /// [`TabMuteOutcome::SharedProcess`] without silently muting unrelated tabs.
    pub fn apply_tab_mute(&self, tab_id: ServoTabId) -> TabMuteOutcome {
        let Some(tab) = self.tabs.get(tab_id) else {
            return TabMuteOutcome::Deferred {
                muted: false,
                reason: String::from("tab not found"),
            };
        };
        let muted = tab.muted;
        let Some(wv) = self.webviews.get(&tab_id) else {
            return TabMuteOutcome::Deferred {
                muted,
                reason: String::from("tab has no active WebView"),
            };
        };
        let target_pids = if self.multiprocess_enabled {
            servo_constellation::webview_content_process_pids(wv.id())
        } else {
            Vec::new()
        };
        if !target_pids.is_empty() {
            let shared_tab_count = self
                .webviews
                .iter()
                .filter(|(&other_id, other_wv)| {
                    other_id != tab_id
                        && servo_constellation::webview_content_process_pids(other_wv.id())
                            .iter()
                            .any(|pid| target_pids.contains(pid))
                })
                .count();
            if shared_tab_count > 0 {
                return TabMuteOutcome::SharedProcess {
                    muted,
                    shared_tab_count,
                };
            }
            let mut players_updated = 0usize;
            for pid in target_pids {
                match crate::media_backend::set_session_mute_by_pid(pid, muted) {
                    Ok(n) => players_updated += n,
                    Err(reason) => return TabMuteOutcome::Deferred { muted, reason },
                }
            }
            return TabMuteOutcome::Applied {
                muted,
                players_updated,
                isolated_pid: true,
            };
        }
        // Single-process or not-yet-spawned PID: only use global mute when this is the sole web tab.
        if self.webviews.len() <= 1 {
            return match crate::media_backend::set_all_mute(muted) {
                Ok(players_updated) => TabMuteOutcome::Applied {
                    muted,
                    players_updated,
                    isolated_pid: false,
                },
                Err(reason) => TabMuteOutcome::Deferred { muted, reason },
            };
        }
        TabMuteOutcome::SharedProcess {
            muted,
            shared_tab_count: self.webviews.len().saturating_sub(1),
        }
    }

    fn active_webview(&self) -> Option<&WebView> {
        let id = self.tabs.active_tab_id()?;
        if self.tabs.get(id)?.nav.is_internal_page {
            return None;
        }
        self.webviews.get(&id)
    }

    fn sync_active_webview_visibility(&self) {
        let active_id = self.tabs.active_tab_id();
        let active_is_internal = active_id
            .and_then(|id| self.tabs.get(id))
            .is_some_and(|t| t.nav.is_internal_page);
        for (id, wv) in &self.webviews {
            if Some(*id) == active_id && !active_is_internal {
                wv.resize(self.content_size);
                wv.show();
            } else {
                wv.hide();
                wv.set_focused(false);
            }
        }
        self.delegate_state.borrow_mut().dirty_frame = true;
    }
}

impl Drop for ServoShell {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn js_value_to_string(val: &servo::JSValue) -> String {
    match val {
        servo::JSValue::Undefined => String::from("undefined"),
        servo::JSValue::Null => String::from("null"),
        servo::JSValue::Boolean(b) => b.to_string(),
        servo::JSValue::Number(n) => n.to_string(),
        servo::JSValue::String(s) => s.clone(),
        other => format!("{other:?}"),
    }
}

fn euclid_scale(
    scale: f32,
) -> euclid::Scale<f32, servo::DeviceIndependentPixel, servo::DevicePixel> {
    euclid::Scale::new(scale)
}

fn map_winit_modifiers(mods: ModifiersState) -> Modifiers {
    let mut out = Modifiers::empty();
    if mods.shift_key() {
        out |= Modifiers::SHIFT;
    }
    if mods.control_key() {
        out |= Modifiers::CONTROL;
    }
    if mods.alt_key() {
        out |= Modifiers::ALT;
    }
    if mods.super_key() {
        out |= Modifiers::META;
    }
    out
}

fn map_winit_code(physical_key: PhysicalKey) -> Code {
    let PhysicalKey::Code(c) = physical_key else {
        return Code::Unidentified;
    };
    match c {
        WinitKeyCode::KeyA => Code::KeyA,
        WinitKeyCode::KeyB => Code::KeyB,
        WinitKeyCode::KeyC => Code::KeyC,
        WinitKeyCode::KeyD => Code::KeyD,
        WinitKeyCode::KeyE => Code::KeyE,
        WinitKeyCode::KeyF => Code::KeyF,
        WinitKeyCode::KeyG => Code::KeyG,
        WinitKeyCode::KeyH => Code::KeyH,
        WinitKeyCode::KeyI => Code::KeyI,
        WinitKeyCode::KeyJ => Code::KeyJ,
        WinitKeyCode::KeyK => Code::KeyK,
        WinitKeyCode::KeyL => Code::KeyL,
        WinitKeyCode::KeyM => Code::KeyM,
        WinitKeyCode::KeyN => Code::KeyN,
        WinitKeyCode::KeyO => Code::KeyO,
        WinitKeyCode::KeyP => Code::KeyP,
        WinitKeyCode::KeyQ => Code::KeyQ,
        WinitKeyCode::KeyR => Code::KeyR,
        WinitKeyCode::KeyS => Code::KeyS,
        WinitKeyCode::KeyT => Code::KeyT,
        WinitKeyCode::KeyU => Code::KeyU,
        WinitKeyCode::KeyV => Code::KeyV,
        WinitKeyCode::KeyW => Code::KeyW,
        WinitKeyCode::KeyX => Code::KeyX,
        WinitKeyCode::KeyY => Code::KeyY,
        WinitKeyCode::KeyZ => Code::KeyZ,
        WinitKeyCode::Digit0 => Code::Digit0,
        WinitKeyCode::Digit1 => Code::Digit1,
        WinitKeyCode::Digit2 => Code::Digit2,
        WinitKeyCode::Digit3 => Code::Digit3,
        WinitKeyCode::Digit4 => Code::Digit4,
        WinitKeyCode::Digit5 => Code::Digit5,
        WinitKeyCode::Digit6 => Code::Digit6,
        WinitKeyCode::Digit7 => Code::Digit7,
        WinitKeyCode::Digit8 => Code::Digit8,
        WinitKeyCode::Digit9 => Code::Digit9,
        WinitKeyCode::Enter => Code::Enter,
        WinitKeyCode::Escape => Code::Escape,
        WinitKeyCode::Backspace => Code::Backspace,
        WinitKeyCode::Tab => Code::Tab,
        WinitKeyCode::Space => Code::Space,
        WinitKeyCode::Minus => Code::Minus,
        WinitKeyCode::Equal => Code::Equal,
        WinitKeyCode::BracketLeft => Code::BracketLeft,
        WinitKeyCode::BracketRight => Code::BracketRight,
        WinitKeyCode::Backslash => Code::Backslash,
        WinitKeyCode::Semicolon => Code::Semicolon,
        WinitKeyCode::Quote => Code::Quote,
        WinitKeyCode::Backquote => Code::Backquote,
        WinitKeyCode::Comma => Code::Comma,
        WinitKeyCode::Period => Code::Period,
        WinitKeyCode::Slash => Code::Slash,
        WinitKeyCode::ArrowUp => Code::ArrowUp,
        WinitKeyCode::ArrowDown => Code::ArrowDown,
        WinitKeyCode::ArrowLeft => Code::ArrowLeft,
        WinitKeyCode::ArrowRight => Code::ArrowRight,
        WinitKeyCode::Home => Code::Home,
        WinitKeyCode::End => Code::End,
        WinitKeyCode::PageUp => Code::PageUp,
        WinitKeyCode::PageDown => Code::PageDown,
        WinitKeyCode::Delete => Code::Delete,
        WinitKeyCode::Insert => Code::Insert,
        WinitKeyCode::ShiftLeft => Code::ShiftLeft,
        WinitKeyCode::ShiftRight => Code::ShiftRight,
        WinitKeyCode::ControlLeft => Code::ControlLeft,
        WinitKeyCode::ControlRight => Code::ControlRight,
        WinitKeyCode::AltLeft => Code::AltLeft,
        WinitKeyCode::AltRight => Code::AltRight,
        WinitKeyCode::SuperLeft => Code::MetaLeft,
        WinitKeyCode::SuperRight => Code::MetaRight,
        WinitKeyCode::F1 => Code::F1,
        WinitKeyCode::F2 => Code::F2,
        WinitKeyCode::F3 => Code::F3,
        WinitKeyCode::F4 => Code::F4,
        WinitKeyCode::F5 => Code::F5,
        WinitKeyCode::F6 => Code::F6,
        WinitKeyCode::F7 => Code::F7,
        WinitKeyCode::F8 => Code::F8,
        WinitKeyCode::F9 => Code::F9,
        WinitKeyCode::F10 => Code::F10,
        WinitKeyCode::F11 => Code::F11,
        WinitKeyCode::F12 => Code::F12,
        _ => Code::Unidentified,
    }
}

fn map_winit_key(key: &WinitKey) -> Key {
    match key {
        WinitKey::Character(s) => Key::Character(s.to_string()),
        WinitKey::Named(WinitNamedKey::Enter) => Key::Named(NamedKey::Enter),
        WinitKey::Named(WinitNamedKey::Tab) => Key::Named(NamedKey::Tab),
        WinitKey::Named(WinitNamedKey::Space) => Key::Character(String::from(" ")),
        WinitKey::Named(WinitNamedKey::ArrowDown) => Key::Named(NamedKey::ArrowDown),
        WinitKey::Named(WinitNamedKey::ArrowLeft) => Key::Named(NamedKey::ArrowLeft),
        WinitKey::Named(WinitNamedKey::ArrowRight) => Key::Named(NamedKey::ArrowRight),
        WinitKey::Named(WinitNamedKey::ArrowUp) => Key::Named(NamedKey::ArrowUp),
        WinitKey::Named(WinitNamedKey::End) => Key::Named(NamedKey::End),
        WinitKey::Named(WinitNamedKey::Home) => Key::Named(NamedKey::Home),
        WinitKey::Named(WinitNamedKey::PageDown) => Key::Named(NamedKey::PageDown),
        WinitKey::Named(WinitNamedKey::PageUp) => Key::Named(NamedKey::PageUp),
        WinitKey::Named(WinitNamedKey::Backspace) => Key::Named(NamedKey::Backspace),
        WinitKey::Named(WinitNamedKey::Delete) => Key::Named(NamedKey::Delete),
        WinitKey::Named(WinitNamedKey::Escape) => Key::Named(NamedKey::Escape),
        WinitKey::Named(WinitNamedKey::Shift) => Key::Named(NamedKey::Shift),
        WinitKey::Named(WinitNamedKey::Control) => Key::Named(NamedKey::Control),
        WinitKey::Named(WinitNamedKey::Alt) => Key::Named(NamedKey::Alt),
        WinitKey::Named(WinitNamedKey::Super) => Key::Named(NamedKey::Meta),
        _ => Key::Named(NamedKey::Unidentified),
    }
}

fn is_http_or_https_url(raw: &str) -> bool {
    raw.starts_with("http://")
        || raw.starts_with("https://")
        || raw
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        || raw
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
}

fn is_filterable_network_url(raw: &str) -> bool {
    if is_http_or_https_url(raw) {
        return true;
    }
    raw.get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("ws://"))
        || raw
            .get(..6)
            .is_some_and(|p| p.eq_ignore_ascii_case("wss://"))
}

fn map_destination_to_resource_type(req: &servo::WebResourceRequest) -> HelixResourceType {
    match req.destination.as_str() {
        "document" => HelixResourceType::Document,
        "script" | "worker" | "sharedworker" | "serviceworker" | "audioworklet"
        | "paintworklet" | "xslt" => HelixResourceType::Script,
        "image" => HelixResourceType::Image,
        "style" => HelixResourceType::Stylesheet,
        "font" => HelixResourceType::Font,
        "audio" | "video" | "track" => HelixResourceType::Media,
        "iframe" | "frame" => HelixResourceType::Subdocument,
        "object" | "embed" => HelixResourceType::Object,
        "report" => HelixResourceType::Ping,
        "json" => HelixResourceType::Fetch,
        "" => {
            let scheme = req.url.scheme();
            if scheme.eq_ignore_ascii_case("ws")
                || scheme.eq_ignore_ascii_case("wss")
                || req
                    .headers
                    .get("upgrade")
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
            {
                HelixResourceType::WebSocket
            } else if req
                .headers
                .get("x-requested-with")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.eq_ignore_ascii_case("xmlhttprequest"))
            {
                HelixResourceType::Xhr
            } else {
                HelixResourceType::Fetch
            }
        }
        _ => HelixResourceType::Other,
    }
}

fn json_quote_str(input: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(input.len() + 2);
    out.push('"');
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn build_cosmetic_injection_js(css_text: &str) -> String {
    let quoted = json_quote_str(css_text);
    format!(
        "(function(){{var css={quoted};var id=\"helix-shields-cosmetic\";var s=document.getElementById(id);if(!s){{s=document.createElement(\"style\");s.id=id;s.setAttribute(\"data-helix-shields\",\"1\");var p=document.head||document.documentElement;if(p){{p.appendChild(s);}}}}if(s&&s.textContent!==css){{s.textContent=css;}}}})();"
    )
}

fn format_counts_json_array(items: &[(String, u64)]) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("{");
    for (idx, (k, v)) in items.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&json_quote_str(k));
        let _ = write!(out, ":{v}");
    }
    out.push('}');
    out
}

fn format_shields_stats_json(snap: &ShieldsStatsSnapshot) -> String {
    format!(
        "{{\"evaluated_requests\":{},\"blocked_requests\":{},\"cosmetic_injections\":{},\"active_rule_count\":{},\"engine_load_ms\":{},\"median_match_us\":{:.2},\"p95_match_us\":{:.2},\"blocked_by_type\":{},\"blocked_by_site\":{}}}",
        snap.evaluated_requests,
        snap.blocked_requests,
        snap.cosmetic_injections,
        snap.active_rule_count,
        snap.engine_load_ms,
        snap.median_match_us,
        snap.p95_match_us,
        format_counts_json_array(&snap.blocked_by_type),
        format_counts_json_array(&snap.blocked_by_site),
    )
}
