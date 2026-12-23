//! Framed IPC readers/writers, request/response correlation tracker, and broker capability gate.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::time::Instant;

use helix_security::{is_forbidden_request_header, CspPolicySet, RendererCapabilities};
use url::Url;

use crate::error::IpcError;
use crate::limits::IpcLimits;
use crate::protocol::{parse_frame_header, BrowserToRenderer, RendererToBrowser, IPC_HEADER_BYTES};

/// Buffered writer emitting complete length-prefixed `HLXI` v1 frames.
pub struct IpcFrameWriter<W: Write> {
    inner: W,
    limits: IpcLimits,
}

impl<W: Write> IpcFrameWriter<W> {
    /// Creates a new frame writer bounded by `limits`.
    pub const fn new(inner: W, limits: IpcLimits) -> Self {
        Self { inner, limits }
    }

    /// Writes and flushes a [`BrowserToRenderer`] message.
    ///
    /// # Errors
    /// Returns [`IpcError`] on limit overflow or pipe I/O failure.
    pub fn write_b2r(&mut self, msg: &BrowserToRenderer) -> Result<(), IpcError> {
        let frame = msg.encode_frame(self.limits)?;
        self.write_raw(&frame)
    }

    /// Writes and flushes a [`RendererToBrowser`] message.
    ///
    /// # Errors
    /// Returns [`IpcError`] on limit overflow or pipe I/O failure.
    pub fn write_r2b(&mut self, msg: &RendererToBrowser) -> Result<(), IpcError> {
        let frame = msg.encode_frame(self.limits)?;
        self.write_raw(&frame)
    }

    fn write_raw(&mut self, frame: &[u8]) -> Result<(), IpcError> {
        self.inner
            .write_all(frame)
            .map_err(|e| IpcError::Io(e.to_string()))?;
        self.inner.flush().map_err(|e| IpcError::Io(e.to_string()))
    }
}

/// Reader validating `HLXI` v1 headers before allocating payload buffers.
pub struct IpcFrameReader<R: Read> {
    inner: R,
    limits: IpcLimits,
}

impl<R: Read> IpcFrameReader<R> {
    /// Creates a new frame reader bounded by `limits`.
    pub const fn new(inner: R, limits: IpcLimits) -> Self {
        Self { inner, limits }
    }

    /// Reads and decodes the next [`BrowserToRenderer`] frame.
    ///
    /// # Errors
    /// Returns [`IpcError::PeerDisconnected`] on clean EOF, or validation/I/O errors.
    pub fn read_b2r(&mut self) -> Result<BrowserToRenderer, IpcError> {
        let payload = self.read_payload()?;
        BrowserToRenderer::decode_payload(&payload, self.limits)
    }

    /// Reads and decodes the next [`RendererToBrowser`] frame.
    ///
    /// # Errors
    /// Returns [`IpcError::PeerDisconnected`] on clean EOF, or validation/I/O errors.
    pub fn read_r2b(&mut self) -> Result<RendererToBrowser, IpcError> {
        let payload = self.read_payload()?;
        RendererToBrowser::decode_payload(&payload, self.limits)
    }

    fn read_payload(&mut self) -> Result<Vec<u8>, IpcError> {
        let mut header = [0_u8; IPC_HEADER_BYTES];
        match self.inner.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => {
                return Err(IpcError::PeerDisconnected);
            }
            Err(e) => return Err(IpcError::Io(e.to_string())),
        }
        let len = parse_frame_header(header, self.limits)?;
        let mut payload = vec![0_u8; len];
        if len > 0 {
            self.inner
                .read_exact(&mut payload)
                .map_err(|e| match e.kind() {
                    ErrorKind::UnexpectedEof => IpcError::Truncated,
                    _ => IpcError::Io(e.to_string()),
                })?;
        }
        Ok(payload)
    }
}

/// Tracks in-flight correlated IPC requests with bounded concurrency and deadlines.
#[derive(Debug)]
pub struct CorrelationTracker {
    next_id: u64,
    limits: IpcLimits,
    pending: HashMap<u64, Instant>,
}

impl CorrelationTracker {
    /// Creates an empty tracker enforcing `limits`.
    pub fn new(limits: IpcLimits) -> Self {
        Self {
            next_id: 1,
            limits,
            pending: HashMap::new(),
        }
    }

    /// Allocates a fresh correlation ID and registers its deadline.
    ///
    /// # Errors
    /// Returns [`IpcError::LimitExceeded`] when `max_in_flight` is reached.
    pub fn allocate(&mut self) -> Result<u64, IpcError> {
        self.evict_expired();
        if self.pending.len() >= self.limits.max_in_flight {
            return Err(IpcError::LimitExceeded {
                resource: "ipc_in_flight",
                actual: self.pending.len() + 1,
                limit: self.limits.max_in_flight,
            });
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1).max(1);
        self.pending
            .insert(id, Instant::now() + self.limits.request_timeout);
        Ok(id)
    }

    /// Marks `corr_id` completed, returning error if unknown or expired.
    ///
    /// # Errors
    /// Returns [`IpcError::CorrelationMismatch`] or [`IpcError::Timeout`].
    pub fn complete(&mut self, corr_id: u64) -> Result<(), IpcError> {
        let Some(deadline) = self.pending.remove(&corr_id) else {
            return Err(IpcError::CorrelationMismatch(corr_id));
        };
        if Instant::now() > deadline {
            return Err(IpcError::Timeout(corr_id));
        }
        Ok(())
    }

    /// Cancels all pending correlation IDs (used on renderer crash or navigation swap).
    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// Removes expired entries.
    pub fn evict_expired(&mut self) {
        let now = Instant::now();
        self.pending.retain(|_, dl| *dl >= now);
    }
}

/// Validates every privileged request arriving from an untrusted renderer worker.
#[derive(Clone, Debug)]
pub struct BrokerCapabilityGate {
    /// Active least-privilege renderer capability set.
    pub capabilities: RendererCapabilities,
    /// Active navigation ID bound to the renderer.
    pub active_nav_id: u64,
    /// Active document CSP policy set.
    pub csp: CspPolicySet,
    /// Active IPC limits.
    pub limits: IpcLimits,
}

impl BrokerCapabilityGate {
    /// Validates a `RequestNetworkFetch` emitted by the renderer before forwarding to network.
    ///
    /// # Errors
    /// Returns [`IpcError::CapabilityDenied`] or [`IpcError::LimitExceeded`].
    pub fn validate_fetch_request(
        &self,
        nav_id: u64,
        url_str: &str,
        headers: &[(String, String)],
        body_len: usize,
    ) -> Result<Url, IpcError> {
        if nav_id != self.active_nav_id {
            return Err(IpcError::CapabilityDenied(format!(
                "stale nav_id {nav_id} (active={})",
                self.active_nav_id
            )));
        }
        if body_len > self.limits.max_body_bytes {
            return Err(IpcError::LimitExceeded {
                resource: "ipc_body_bytes",
                actual: body_len,
                limit: self.limits.max_body_bytes,
            });
        }
        let parsed = Url::parse(url_str)
            .map_err(|e| IpcError::CapabilityDenied(format!("invalid fetch URL: {e}")))?;
        self.capabilities
            .validate_fetch_capability(&parsed)
            .map_err(|e| IpcError::CapabilityDenied(e.to_string()))?;
        for (k, v) in headers {
            if is_forbidden_request_header(k) {
                return Err(IpcError::CapabilityDenied(format!(
                    "forbidden request header '{k}'"
                )));
            }
            if k.contains('\r') || k.contains('\n') || v.contains('\r') || v.contains('\n') {
                return Err(IpcError::CapabilityDenied(String::from(
                    "CRLF injection rejected",
                )));
            }
        }
        let dec = self.csp.check_connect(&self.capabilities.origin, &parsed);
        if !dec.allowed {
            return Err(IpcError::CapabilityDenied(format!(
                "CSP connect-src blocked '{parsed}'"
            )));
        }
        Ok(parsed)
    }
}
