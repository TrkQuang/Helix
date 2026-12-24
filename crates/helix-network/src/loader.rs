//! Bounded worker-pool [`ResourceLoader`] supporting `about:blank`, sandboxed `file://`,
//! and HTTP/1.1 + `rustls` HTTPS requests with non-blocking delivery and wakeup hooks.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use rustls::ClientConfig;

use crate::cancel::CancellationToken;
use crate::error::NetworkError;
use crate::http::{http_fetch_with_cors, CorsFetchParams, HttpHeader, HttpMethod};
use crate::limits::NetworkLimits;
use crate::mime::MimeType;
use crate::security::SchemePolicy;
use crate::tls::build_default_tls_config;
use crate::url_util::HelixUrl;
use helix_security::PreflightCache;

/// Optional callback invoked on a worker thread after enqueueing a [`FetchEvent`]
/// so a UI event loop (e.g. `winit::EventLoopProxy`) wakes immediately from `Wait`.
pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;

/// Logical classification of a requested web resource.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    /// Main HTML document navigation.
    Document,
    /// External CSS stylesheet (`<link rel="stylesheet">`).
    Stylesheet,
    /// External JavaScript resource (`<script src="...">`).
    Script,
    /// JavaScript `fetch()` API request.
    Fetch,
    /// Font resource (reserved for future `@font-face` support).
    Font,
    /// Image resource (reserved for future decoder integration).
    Image,
    /// Generic subresource.
    Other,
}

/// Request descriptor submitted to [`ResourceLoader`].
#[derive(Clone, Debug)]
pub struct FetchRequest {
    /// Caller-assigned opaque navigation identifier (used to drop stale results).
    pub nav_id: u64,
    /// Caller-assigned opaque request identifier.
    pub request_id: u64,
    /// Target URL.
    pub url: HelixUrl,
    /// HTTP method (`GET` / `HEAD`).
    pub method: HttpMethod,
    /// Logical resource category (selects byte limit ceiling).
    pub kind: ResourceKind,
    /// Cooperative cancellation handle.
    pub cancel: CancellationToken,
}

/// Optional headers, body, `Origin` header, and CORS/PNA configuration attached to a [`FetchRequest`].
#[derive(Clone, Debug, Default)]
pub struct FetchOptions {
    /// Custom validated request headers.
    pub headers: Vec<HttpHeader>,
    /// Optional request body bytes (`POST`/`PUT`/`PATCH`).
    pub body: Option<Vec<u8>>,
    /// Serialized document `Origin` header.
    pub origin_header: Option<String>,
    /// Optional CORS preflight, redirect tainting, and PNA enforcement parameters.
    pub cors: Option<CorsFetchParams>,
}

/// Completed resource response payload.
#[derive(Clone, Debug)]
pub struct FetchResponse {
    /// Final URL after any redirects.
    pub final_url: HelixUrl,
    /// HTTP status code (`200` for `about:blank` and successful `file://` reads).
    pub status: u16,
    /// HTTP status reason phrase (e.g. `"OK"`).
    pub status_text: String,
    /// Lowercased response headers.
    pub headers: Vec<HttpHeader>,
    /// Detected media type, if known.
    pub content_type: Option<MimeType>,
    /// Raw response body bytes.
    pub body: Vec<u8>,
    /// Number of redirects followed.
    pub redirect_count: usize,
}

impl FetchResponse {
    /// Decodes the body as UTF-8 with lossy replacement.
    pub fn text_lossy(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Asynchronous completion message delivered to the runtime event channel.
#[derive(Clone, Debug)]
pub struct FetchEvent {
    /// Navigation ID echoed from [`FetchRequest`].
    pub nav_id: u64,
    /// Request ID echoed from [`FetchRequest`].
    pub request_id: u64,
    /// Resource kind echoed from [`FetchRequest`].
    pub kind: ResourceKind,
    /// Requested URL prior to redirects.
    pub requested_url: HelixUrl,
    /// Completed response or structured error.
    pub result: Result<FetchResponse, NetworkError>,
}

struct QueuedTask {
    req: FetchRequest,
    opts: FetchOptions,
}

struct SharedQueue {
    tasks: Mutex<VecDeque<QueuedTask>>,
    shutdown: Mutex<bool>,
    cv: Condvar,
    pending_count: AtomicUsize,
}

/// Manages a fixed-size pool of worker threads executing bounded network and file loads.
pub struct ResourceLoader {
    limits: NetworkLimits,
    policy: Arc<SchemePolicy>,
    tls_config: Arc<ClientConfig>,
    preflight_cache: Arc<Mutex<PreflightCache>>,
    queue: Arc<SharedQueue>,
    in_flight_bytes: Arc<AtomicUsize>,
    event_tx: mpsc::Sender<FetchEvent>,
    event_rx: mpsc::Receiver<FetchEvent>,
    wake: Option<WakeCallback>,
    workers: Vec<JoinHandle<()>>,
}

impl ResourceLoader {
    /// Creates a loader with default Mozilla root CAs and bounded worker threads.
    ///
    /// # Errors
    /// Returns [`NetworkError::Tls`] if default TLS configuration fails.
    pub fn new(
        limits: NetworkLimits,
        policy: SchemePolicy,
        wake: Option<WakeCallback>,
    ) -> Result<Self, NetworkError> {
        let tls = build_default_tls_config()?;
        Ok(Self::with_tls_config(limits, policy, tls, wake))
    }

    /// Creates a loader using a custom `rustls::ClientConfig` (e.g. local CA test fixtures).
    pub fn with_tls_config(
        limits: NetworkLimits,
        policy: SchemePolicy,
        tls_config: Arc<ClientConfig>,
        wake: Option<WakeCallback>,
    ) -> Self {
        let policy = Arc::new(policy);
        let preflight_cache = Arc::new(Mutex::new(PreflightCache::default()));
        let in_flight_bytes = Arc::new(AtomicUsize::new(0));
        let queue = Arc::new(SharedQueue {
            tasks: Mutex::new(VecDeque::new()),
            shutdown: Mutex::new(false),
            cv: Condvar::new(),
            pending_count: AtomicUsize::new(0),
        });
        let (event_tx, event_rx) = mpsc::channel();
        let worker_count = limits.max_concurrent_requests.clamp(1, 16);
        let mut workers = Vec::with_capacity(worker_count);

        for i in 0..worker_count {
            let q = Arc::clone(&queue);
            let p = Arc::clone(&policy);
            let tls = Arc::clone(&tls_config);
            let pf = Arc::clone(&preflight_cache);
            let tx = event_tx.clone();
            let wk = wake.clone();
            let mem = Arc::clone(&in_flight_bytes);
            let lim = limits;
            if let Ok(handle) = thread::Builder::new()
                .name(format!("helix-net-{i}"))
                .spawn(move || worker_loop(&q, &p, &tls, &pf, lim, &mem, &tx, wk.as_ref()))
            {
                workers.push(handle);
            }
        }

        Self {
            limits,
            policy,
            tls_config,
            preflight_cache,
            queue,
            in_flight_bytes,
            event_tx,
            event_rx,
            wake,
            workers,
        }
    }

    /// Returns the configured [`NetworkLimits`].
    pub const fn limits(&self) -> NetworkLimits {
        self.limits
    }

    /// Returns the active [`SchemePolicy`].
    pub fn policy(&self) -> &SchemePolicy {
        &self.policy
    }

    /// Returns current queued pending task count.
    pub fn pending_tasks(&self) -> usize {
        self.queue.pending_count.load(Ordering::Acquire)
    }

    /// Returns tracked in-flight response bytes across active tasks.
    pub fn in_flight_bytes(&self) -> usize {
        self.in_flight_bytes.load(Ordering::Acquire)
    }

    /// Updates the event-loop wakeup callback invoked after each completed fetch.
    pub fn set_wake_callback(&mut self, wake: Option<WakeCallback>) {
        self.wake = wake;
    }

    /// Enqueues a non-blocking fetch onto the bounded worker pool.
    ///
    /// # Errors
    /// Returns [`NetworkError::LimitExceeded`] if `max_pending_tasks` is reached or
    /// [`NetworkError::QueueUnavailable`] if the queue is shut down.
    pub fn spawn_fetch(&self, req: FetchRequest) -> Result<(), NetworkError> {
        self.spawn_fetch_with_options(req, FetchOptions::default())
    }

    /// Enqueues a non-blocking fetch with custom validated headers, body, and `Origin` header.
    ///
    /// # Errors
    /// Returns [`NetworkError::LimitExceeded`] if `max_pending_tasks` is reached or
    /// [`NetworkError::QueueUnavailable`] if the queue is shut down.
    pub fn spawn_fetch_with_options(
        &self,
        req: FetchRequest,
        opts: FetchOptions,
    ) -> Result<(), NetworkError> {
        let mut guard = self
            .queue
            .tasks
            .lock()
            .map_err(|_| NetworkError::QueueUnavailable(String::from("mutex poisoned")))?;
        if self.queue.shutdown.lock().map_or(true, |s| *s) {
            return Err(NetworkError::QueueUnavailable(String::from(
                "worker pool shut down",
            )));
        }
        self.limits.check_pending_tasks(guard.len() + 1)?;
        guard.push_back(QueuedTask { req, opts });
        self.queue.pending_count.fetch_add(1, Ordering::AcqRel);
        self.queue.cv.notify_one();
        Ok(())
    }

    /// Executes a fetch synchronously on the calling thread (used by CLI `navigate` and tests).
    ///
    /// # Errors
    /// Returns [`NetworkError`] on scheme rejection, network/TLS failure, or limit breach.
    pub fn fetch_sync(&self, req: &FetchRequest) -> Result<FetchResponse, NetworkError> {
        execute_request(
            req,
            &FetchOptions::default(),
            &self.policy,
            &self.tls_config,
            &self.preflight_cache,
            self.limits,
            &self.in_flight_bytes,
        )
    }

    /// Drains all completed [`FetchEvent`]s without blocking.
    pub fn drain_events(&self) -> Vec<FetchEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    /// Blocks up to `timeout` waiting for the next [`FetchEvent`].
    pub fn recv_event_timeout(&self, timeout: std::time::Duration) -> Option<FetchEvent> {
        self.event_rx.recv_timeout(timeout).ok()
    }

    /// Sends a synthetic local event (not used for network faking; useful for waking UI tests).
    pub fn wake_now(&self) {
        if let Some(ref w) = self.wake {
            w();
        }
    }

    /// Returns a cloned sender handle if callers need direct wakeup integration.
    pub fn event_sender(&self) -> mpsc::Sender<FetchEvent> {
        self.event_tx.clone()
    }
}

impl Drop for ResourceLoader {
    fn drop(&mut self) {
        if let Ok(mut s) = self.queue.shutdown.lock() {
            *s = true;
        }
        self.queue.cv.notify_all();
        for h in self.workers.drain(..) {
            let _ = h.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn worker_loop(
    queue: &SharedQueue,
    policy: &SchemePolicy,
    tls: &Arc<ClientConfig>,
    preflight_cache: &Mutex<PreflightCache>,
    limits: NetworkLimits,
    in_flight_bytes: &AtomicUsize,
    tx: &mpsc::Sender<FetchEvent>,
    wake: Option<&WakeCallback>,
) {
    loop {
        let task = {
            let Ok(mut guard) = queue.tasks.lock() else {
                return;
            };
            while guard.is_empty() {
                if queue.shutdown.lock().map_or(true, |s| *s) {
                    return;
                }
                let Ok(next) = queue.cv.wait(guard) else {
                    return;
                };
                guard = next;
            }
            let Some(item) = guard.pop_front() else {
                continue;
            };
            queue.pending_count.fetch_sub(1, Ordering::AcqRel);
            item
        };

        let req = task.req;
        let result = if req.cancel.is_cancelled() {
            Err(NetworkError::Cancelled)
        } else {
            execute_request(
                &req,
                &task.opts,
                policy,
                tls,
                preflight_cache,
                limits,
                in_flight_bytes,
            )
        };
        let _ = tx.send(FetchEvent {
            nav_id: req.nav_id,
            request_id: req.request_id,
            kind: req.kind,
            requested_url: req.url,
            result,
        });
        if let Some(cb) = wake {
            cb();
        }
    }
}

fn max_bytes_for_kind(limits: NetworkLimits, kind: ResourceKind) -> usize {
    match kind {
        ResourceKind::Document => limits.max_document_bytes.min(limits.max_response_bytes),
        ResourceKind::Stylesheet => limits.max_css_bytes.min(limits.max_response_bytes),
        ResourceKind::Script => limits.max_script_bytes.min(limits.max_response_bytes),
        ResourceKind::Fetch | ResourceKind::Font | ResourceKind::Image | ResourceKind::Other => {
            limits.max_response_bytes
        }
    }
}

fn execute_request(
    req: &FetchRequest,
    opts: &FetchOptions,
    policy: &SchemePolicy,
    tls: &Arc<ClientConfig>,
    preflight_cache: &Mutex<PreflightCache>,
    limits: NetworkLimits,
    in_flight_bytes: &AtomicUsize,
) -> Result<FetchResponse, NetworkError> {
    if req.cancel.is_cancelled() {
        return Err(NetworkError::Cancelled);
    }
    policy.validate_url(&req.url)?;
    let max_body = max_bytes_for_kind(limits, req.kind);

    if req.url.is_about_blank() {
        return Ok(FetchResponse {
            final_url: req.url.clone(),
            status: 200,
            status_text: String::from("OK"),
            headers: Vec::new(),
            content_type: MimeType::parse("text/html; charset=utf-8"),
            body: Vec::new(),
            redirect_count: 0,
        });
    }

    if req.url.is_file() {
        let path = policy.file_access.validate_file_url(&req.url)?;
        let meta = std::fs::metadata(&path)
            .map_err(|e| NetworkError::FileIo(format!("{}: {e}", path.display())))?;
        let file_len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
        if file_len > max_body {
            return Err(NetworkError::LimitExceeded(
                helix_core::HelixError::LimitExceeded {
                    resource: "network_response_bytes",
                    actual: file_len,
                    limit: max_body,
                },
            ));
        }
        let prev = in_flight_bytes.fetch_add(file_len, Ordering::AcqRel);
        if prev.saturating_add(file_len) > limits.max_memory_budget_bytes {
            in_flight_bytes.fetch_sub(file_len, Ordering::AcqRel);
            return Err(NetworkError::LimitExceeded(
                helix_core::HelixError::LimitExceeded {
                    resource: "network_memory_budget_bytes",
                    actual: prev.saturating_add(file_len),
                    limit: limits.max_memory_budget_bytes,
                },
            ));
        }
        let bytes = std::fs::read(&path)
            .map_err(|e| NetworkError::FileIo(format!("{}: {e}", path.display())));
        in_flight_bytes.fetch_sub(file_len, Ordering::AcqRel);
        let body = bytes?;
        let ct = MimeType::from_extension(&path);
        return Ok(FetchResponse {
            final_url: req.url.clone(),
            status: 200,
            status_text: String::from("OK"),
            headers: Vec::new(),
            content_type: Some(ct),
            body,
            redirect_count: 0,
        });
    }

    let resp = http_fetch_with_cors(
        &req.url,
        req.method,
        &opts.headers,
        opts.body.as_deref(),
        opts.origin_header.as_deref(),
        opts.cors.as_ref(),
        Some(preflight_cache),
        max_body,
        limits,
        policy,
        tls,
        &req.cancel,
    )?;
    let tracked = in_flight_bytes.fetch_add(resp.body.len(), Ordering::AcqRel);
    let total = tracked.saturating_add(resp.body.len());
    in_flight_bytes.fetch_sub(resp.body.len(), Ordering::AcqRel);
    limits.check_memory_budget(total)?;
    Ok(FetchResponse {
        final_url: resp.final_url,
        status: resp.status,
        status_text: resp.reason,
        headers: resp.headers,
        content_type: resp.content_type,
        body: resp.body,
        redirect_count: resp.redirect_count,
    })
}
