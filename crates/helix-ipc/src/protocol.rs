//! Zero-`serde`, `#![forbid(unsafe_code)]` little-endian binary wire format (`HLXI` v1).
//!
//! Frame layout:
//! - `[0..4]`: magic `b"HLXI"`
//! - `[4..6]`: protocol version `u16` LE (`1`)
//! - `[6..10]`: payload byte length `u32` LE (checked against `limits.max_message_bytes` BEFORE allocation)
//! - `[10..10+len]`: tag `u8` + exact typed fields (trailing bytes rejected)

use crate::error::IpcError;
use crate::limits::IpcLimits;

/// Wire magic bytes identifying a Helix IPC frame.
pub const IPC_MAGIC: [u8; 4] = *b"HLXI";
/// Current supported wire protocol version.
pub const IPC_VERSION: u16 = 1;
/// Fixed header size in bytes (`4 + 2 + 4`).
pub const IPC_HEADER_BYTES: usize = 10;

/// Messages sent from the privileged Browser Broker to a sandboxed Renderer Worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserToRenderer {
    /// Liveness probe.
    Ping {
        /// Correlation identifier echoed in `Pong`.
        corr_id: u64,
    },
    /// Initialize a document session inside the worker's isolated realm.
    InitDocument {
        /// Correlation ID.
        corr_id: u64,
        /// Navigation ID.
        nav_id: u64,
        /// Canonical document URL string.
        url: String,
        /// Serialized `SecurityOrigin` (`"null"` for opaque).
        origin_serialized: String,
        /// HTML markup payload.
        html: String,
        /// Enforcing CSP header values.
        csp_headers: Vec<String>,
        /// Report-Only CSP header values.
        csp_report_only_headers: Vec<String>,
    },
    /// Evaluate JavaScript source in the worker's isolated realm.
    EvalJs {
        /// Correlation ID.
        corr_id: u64,
        /// Navigation ID.
        nav_id: u64,
        /// JavaScript source string.
        source: String,
        /// Script source label.
        label: String,
    },
    /// Brokered network fetch response delivered back to the worker.
    NetworkFetchResponse {
        /// Correlation ID.
        corr_id: u64,
        /// Fetch ID echoed from request.
        fetch_id: u64,
        /// `true` when HTTP response succeeded and passed CORS/CSP.
        ok: bool,
        /// HTTP status code (0 on error).
        status: u16,
        /// HTTP status reason phrase.
        status_text: String,
        /// Filtered response headers safe for JS.
        headers: Vec<(String, String)>,
        /// Response body bytes.
        body: Vec<u8>,
        /// Error message when `ok == false`.
        error: String,
    },
    /// Graceful worker shutdown request.
    Shutdown {
        /// Correlation ID.
        corr_id: u64,
    },
}

/// Messages sent from a sandboxed Renderer Worker to the privileged Browser Broker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RendererToBrowser {
    /// Startup handshake reporting worker OS PID and sandbox posture.
    Ready {
        /// Worker operating system process ID.
        pid: u32,
        /// Honest description of active OS mitigations.
        sandbox_level: String,
    },
    /// Liveness reply to `Ping`.
    Pong {
        /// Echoed correlation ID.
        corr_id: u64,
    },
    /// Document parsing summary after `InitDocument`.
    DocumentParsed {
        /// Echoed correlation ID.
        corr_id: u64,
        /// Navigation ID.
        nav_id: u64,
        /// Extracted `<title>`.
        title: String,
        /// Total DOM nodes constructed.
        node_count: u64,
        /// Number of CSP violations triggered during initial parse.
        csp_violations: u32,
    },
    /// JavaScript evaluation reply after `EvalJs`.
    EvalResult {
        /// Echoed correlation ID.
        corr_id: u64,
        /// Navigation ID.
        nav_id: u64,
        /// `true` on normal completion.
        ok: bool,
        /// Diagnostic string of return value.
        value_text: String,
        /// Error text when `ok == false`.
        error_text: String,
    },
    /// Brokered network request (validated by `BrokerCapabilityGate`).
    RequestNetworkFetch {
        /// Correlation ID.
        corr_id: u64,
        /// Navigation ID.
        nav_id: u64,
        /// Worker-local fetch ID.
        fetch_id: u64,
        /// HTTP method string (`GET`, `POST`, etc.).
        method: String,
        /// Target URL string.
        url: String,
        /// Requested headers.
        headers: Vec<(String, String)>,
        /// Optional request body bytes.
        body: Vec<u8>,
    },
    /// Structured CSP violation report emitted by the renderer.
    CspViolationReport {
        /// Navigation ID.
        nav_id: u64,
        /// Violated effective directive.
        directive: String,
        /// Blocked URI or keyword.
        blocked_uri: String,
        /// `true` for Report-Only violations.
        report_only: bool,
    },
    /// Generic protocol/runtime error reply.
    Error {
        /// Echoed correlation ID.
        corr_id: u64,
        /// Human-readable error message.
        message: String,
    },
}

struct Encoder(Vec<u8>);

impl Encoder {
    fn new() -> Self {
        Self(Vec::with_capacity(64))
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn bool(&mut self, v: bool) {
        self.0.push(u8::from(v));
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8], limit: usize, resource: &'static str) -> Result<(), IpcError> {
        if b.len() > limit {
            return Err(IpcError::LimitExceeded {
                resource,
                actual: b.len(),
                limit,
            });
        }
        let len = u32::try_from(b.len()).map_err(|_| IpcError::LimitExceeded {
            resource,
            actual: b.len(),
            limit,
        })?;
        self.u32(len);
        self.0.extend_from_slice(b);
        Ok(())
    }
    fn str(&mut self, s: &str, limits: IpcLimits) -> Result<(), IpcError> {
        self.bytes(s.as_bytes(), limits.max_string_bytes, "ipc_string_bytes")
    }
    fn str_vec(&mut self, items: &[String], limits: IpcLimits) -> Result<(), IpcError> {
        if items.len() > limits.max_headers {
            return Err(IpcError::LimitExceeded {
                resource: "ipc_list_len",
                actual: items.len(),
                limit: limits.max_headers,
            });
        }
        let len = u32::try_from(items.len()).map_err(|_| IpcError::LimitExceeded {
            resource: "ipc_list_len",
            actual: items.len(),
            limit: limits.max_headers,
        })?;
        self.u32(len);
        for item in items {
            self.str(item, limits)?;
        }
        Ok(())
    }
    fn headers(&mut self, headers: &[(String, String)], limits: IpcLimits) -> Result<(), IpcError> {
        if headers.len() > limits.max_headers {
            return Err(IpcError::LimitExceeded {
                resource: "ipc_headers",
                actual: headers.len(),
                limit: limits.max_headers,
            });
        }
        let len = u32::try_from(headers.len()).map_err(|_| IpcError::LimitExceeded {
            resource: "ipc_headers",
            actual: headers.len(),
            limit: limits.max_headers,
        })?;
        self.u32(len);
        for (k, v) in headers {
            self.str(k, limits)?;
            self.str(v, limits)?;
        }
        Ok(())
    }
    fn wrap_frame(self, limits: IpcLimits) -> Result<Vec<u8>, IpcError> {
        if self.0.len() > limits.max_message_bytes {
            return Err(IpcError::LimitExceeded {
                resource: "ipc_message_bytes",
                actual: self.0.len(),
                limit: limits.max_message_bytes,
            });
        }
        let len = u32::try_from(self.0.len()).map_err(|_| IpcError::LimitExceeded {
            resource: "ipc_message_bytes",
            actual: self.0.len(),
            limit: limits.max_message_bytes,
        })?;
        let mut frame = Vec::with_capacity(IPC_HEADER_BYTES + self.0.len());
        frame.extend_from_slice(&IPC_MAGIC);
        frame.extend_from_slice(&IPC_VERSION.to_le_bytes());
        frame.extend_from_slice(&len.to_le_bytes());
        frame.extend_from_slice(&self.0);
        Ok(frame)
    }
}

struct Decoder<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], IpcError> {
        let end = self.pos.checked_add(n).ok_or(IpcError::Truncated)?;
        if end > self.buf.len() {
            return Err(IpcError::Truncated);
        }
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
    fn u8(&mut self) -> Result<u8, IpcError> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> Result<bool, IpcError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(IpcError::UnknownTag(other)),
        }
    }
    fn u16(&mut self) -> Result<u16, IpcError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, IpcError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, IpcError> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
    fn bytes(&mut self, limit: usize, resource: &'static str) -> Result<Vec<u8>, IpcError> {
        let len = usize::try_from(self.u32()?).map_err(|_| IpcError::Truncated)?;
        if len > limit {
            return Err(IpcError::LimitExceeded {
                resource,
                actual: len,
                limit,
            });
        }
        Ok(self.take(len)?.to_vec())
    }
    fn str(&mut self, limits: IpcLimits) -> Result<String, IpcError> {
        let b = self.bytes(limits.max_string_bytes, "ipc_string_bytes")?;
        String::from_utf8(b).map_err(|_| IpcError::InvalidUtf8)
    }
    fn str_vec(&mut self, limits: IpcLimits) -> Result<Vec<String>, IpcError> {
        let count = usize::try_from(self.u32()?).map_err(|_| IpcError::Truncated)?;
        if count > limits.max_headers {
            return Err(IpcError::LimitExceeded {
                resource: "ipc_list_len",
                actual: count,
                limit: limits.max_headers,
            });
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push(self.str(limits)?);
        }
        Ok(out)
    }
    fn headers(&mut self, limits: IpcLimits) -> Result<Vec<(String, String)>, IpcError> {
        let count = usize::try_from(self.u32()?).map_err(|_| IpcError::Truncated)?;
        if count > limits.max_headers {
            return Err(IpcError::LimitExceeded {
                resource: "ipc_headers",
                actual: count,
                limit: limits.max_headers,
            });
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let k = self.str(limits)?;
            let v = self.str(limits)?;
            out.push((k, v));
        }
        Ok(out)
    }
    fn finish(self) -> Result<(), IpcError> {
        let rem = self.buf.len().saturating_sub(self.pos);
        if rem > 0 {
            return Err(IpcError::TrailingBytes(rem));
        }
        Ok(())
    }
}

/// Parses and validates a 10-byte `HLXI` v1 frame header, returning payload length.
///
/// # Errors
/// Returns [`IpcError`] on bad magic, unsupported version, or length exceeding `limits.max_message_bytes`.
pub fn parse_frame_header(
    header: [u8; IPC_HEADER_BYTES],
    limits: IpcLimits,
) -> Result<usize, IpcError> {
    let magic = [header[0], header[1], header[2], header[3]];
    if magic != IPC_MAGIC {
        return Err(IpcError::InvalidMagic(magic));
    }
    let version = u16::from_le_bytes([header[4], header[5]]);
    if version != IPC_VERSION {
        return Err(IpcError::UnsupportedVersion(version));
    }
    let len = usize::try_from(u32::from_le_bytes([
        header[6], header[7], header[8], header[9],
    ]))
    .map_err(|_| IpcError::LimitExceeded {
        resource: "ipc_message_bytes",
        actual: usize::MAX,
        limit: limits.max_message_bytes,
    })?;
    if len > limits.max_message_bytes {
        return Err(IpcError::LimitExceeded {
            resource: "ipc_message_bytes",
            actual: len,
            limit: limits.max_message_bytes,
        });
    }
    Ok(len)
}

impl BrowserToRenderer {
    /// Encodes `self` into a complete length-prefixed `HLXI` v1 frame.
    ///
    /// # Errors
    /// Returns [`IpcError::LimitExceeded`] when any field exceeds `limits`.
    pub fn encode_frame(&self, limits: IpcLimits) -> Result<Vec<u8>, IpcError> {
        let mut e = Encoder::new();
        match self {
            Self::Ping { corr_id } => {
                e.u8(1);
                e.u64(*corr_id);
            }
            Self::InitDocument {
                corr_id,
                nav_id,
                url,
                origin_serialized,
                html,
                csp_headers,
                csp_report_only_headers,
            } => {
                e.u8(2);
                e.u64(*corr_id);
                e.u64(*nav_id);
                e.str(url, limits)?;
                e.str(origin_serialized, limits)?;
                e.str(html, limits)?;
                e.str_vec(csp_headers, limits)?;
                e.str_vec(csp_report_only_headers, limits)?;
            }
            Self::EvalJs {
                corr_id,
                nav_id,
                source,
                label,
            } => {
                e.u8(3);
                e.u64(*corr_id);
                e.u64(*nav_id);
                e.str(source, limits)?;
                e.str(label, limits)?;
            }
            Self::NetworkFetchResponse {
                corr_id,
                fetch_id,
                ok,
                status,
                status_text,
                headers,
                body,
                error,
            } => {
                e.u8(4);
                e.u64(*corr_id);
                e.u64(*fetch_id);
                e.bool(*ok);
                e.u16(*status);
                e.str(status_text, limits)?;
                e.headers(headers, limits)?;
                e.bytes(body, limits.max_body_bytes, "ipc_body_bytes")?;
                e.str(error, limits)?;
            }
            Self::Shutdown { corr_id } => {
                e.u8(5);
                e.u64(*corr_id);
            }
        }
        e.wrap_frame(limits)
    }

    /// Decodes a complete `HLXI` v1 frame into [`BrowserToRenderer`].
    ///
    /// # Errors
    /// Returns [`IpcError`] on malformed, truncated, oversized, or trailing-byte input.
    pub fn decode_frame(frame: &[u8], limits: IpcLimits) -> Result<Self, IpcError> {
        if frame.len() < IPC_HEADER_BYTES {
            return Err(IpcError::Truncated);
        }
        let header: [u8; IPC_HEADER_BYTES] = frame[..IPC_HEADER_BYTES]
            .try_into()
            .map_err(|_| IpcError::Truncated)?;
        let len = parse_frame_header(header, limits)?;
        let end = IPC_HEADER_BYTES
            .checked_add(len)
            .ok_or(IpcError::Truncated)?;
        if frame.len() < end {
            return Err(IpcError::Truncated);
        }
        if frame.len() > end {
            return Err(IpcError::TrailingBytes(frame.len() - end));
        }
        Self::decode_payload(&frame[IPC_HEADER_BYTES..end], limits)
    }

    /// Decodes an already-framed payload slice.
    ///
    /// # Errors
    /// Returns [`IpcError`] on invalid tag, bounds overflow, UTF-8 error, or trailing bytes.
    pub fn decode_payload(payload: &[u8], limits: IpcLimits) -> Result<Self, IpcError> {
        if payload.len() > limits.max_message_bytes {
            return Err(IpcError::LimitExceeded {
                resource: "ipc_message_bytes",
                actual: payload.len(),
                limit: limits.max_message_bytes,
            });
        }
        let mut d = Decoder::new(payload);
        let msg = match d.u8()? {
            1 => Self::Ping { corr_id: d.u64()? },
            2 => Self::InitDocument {
                corr_id: d.u64()?,
                nav_id: d.u64()?,
                url: d.str(limits)?,
                origin_serialized: d.str(limits)?,
                html: d.str(limits)?,
                csp_headers: d.str_vec(limits)?,
                csp_report_only_headers: d.str_vec(limits)?,
            },
            3 => Self::EvalJs {
                corr_id: d.u64()?,
                nav_id: d.u64()?,
                source: d.str(limits)?,
                label: d.str(limits)?,
            },
            4 => Self::NetworkFetchResponse {
                corr_id: d.u64()?,
                fetch_id: d.u64()?,
                ok: d.bool()?,
                status: d.u16()?,
                status_text: d.str(limits)?,
                headers: d.headers(limits)?,
                body: d.bytes(limits.max_body_bytes, "ipc_body_bytes")?,
                error: d.str(limits)?,
            },
            5 => Self::Shutdown { corr_id: d.u64()? },
            other => return Err(IpcError::UnknownTag(other)),
        };
        d.finish()?;
        Ok(msg)
    }
}

impl RendererToBrowser {
    /// Encodes `self` into a complete length-prefixed `HLXI` v1 frame.
    ///
    /// # Errors
    /// Returns [`IpcError::LimitExceeded`] when any field exceeds `limits`.
    pub fn encode_frame(&self, limits: IpcLimits) -> Result<Vec<u8>, IpcError> {
        let mut e = Encoder::new();
        match self {
            Self::Ready { pid, sandbox_level } => {
                e.u8(1);
                e.u32(*pid);
                e.str(sandbox_level, limits)?;
            }
            Self::Pong { corr_id } => {
                e.u8(2);
                e.u64(*corr_id);
            }
            Self::DocumentParsed {
                corr_id,
                nav_id,
                title,
                node_count,
                csp_violations,
            } => {
                e.u8(3);
                e.u64(*corr_id);
                e.u64(*nav_id);
                e.str(title, limits)?;
                e.u64(*node_count);
                e.u32(*csp_violations);
            }
            Self::EvalResult {
                corr_id,
                nav_id,
                ok,
                value_text,
                error_text,
            } => {
                e.u8(4);
                e.u64(*corr_id);
                e.u64(*nav_id);
                e.bool(*ok);
                e.str(value_text, limits)?;
                e.str(error_text, limits)?;
            }
            Self::RequestNetworkFetch {
                corr_id,
                nav_id,
                fetch_id,
                method,
                url,
                headers,
                body,
            } => {
                e.u8(5);
                e.u64(*corr_id);
                e.u64(*nav_id);
                e.u64(*fetch_id);
                e.str(method, limits)?;
                e.str(url, limits)?;
                e.headers(headers, limits)?;
                e.bytes(body, limits.max_body_bytes, "ipc_body_bytes")?;
            }
            Self::CspViolationReport {
                nav_id,
                directive,
                blocked_uri,
                report_only,
            } => {
                e.u8(6);
                e.u64(*nav_id);
                e.str(directive, limits)?;
                e.str(blocked_uri, limits)?;
                e.bool(*report_only);
            }
            Self::Error { corr_id, message } => {
                e.u8(7);
                e.u64(*corr_id);
                e.str(message, limits)?;
            }
        }
        e.wrap_frame(limits)
    }

    /// Decodes a complete `HLXI` v1 frame into [`RendererToBrowser`].
    ///
    /// # Errors
    /// Returns [`IpcError`] on malformed, truncated, oversized, or trailing-byte input.
    pub fn decode_frame(frame: &[u8], limits: IpcLimits) -> Result<Self, IpcError> {
        if frame.len() < IPC_HEADER_BYTES {
            return Err(IpcError::Truncated);
        }
        let header: [u8; IPC_HEADER_BYTES] = frame[..IPC_HEADER_BYTES]
            .try_into()
            .map_err(|_| IpcError::Truncated)?;
        let len = parse_frame_header(header, limits)?;
        let end = IPC_HEADER_BYTES
            .checked_add(len)
            .ok_or(IpcError::Truncated)?;
        if frame.len() < end {
            return Err(IpcError::Truncated);
        }
        if frame.len() > end {
            return Err(IpcError::TrailingBytes(frame.len() - end));
        }
        Self::decode_payload(&frame[IPC_HEADER_BYTES..end], limits)
    }

    /// Decodes an already-framed payload slice.
    ///
    /// # Errors
    /// Returns [`IpcError`] on invalid tag, bounds overflow, UTF-8 error, or trailing bytes.
    pub fn decode_payload(payload: &[u8], limits: IpcLimits) -> Result<Self, IpcError> {
        if payload.len() > limits.max_message_bytes {
            return Err(IpcError::LimitExceeded {
                resource: "ipc_message_bytes",
                actual: payload.len(),
                limit: limits.max_message_bytes,
            });
        }
        let mut d = Decoder::new(payload);
        let msg = match d.u8()? {
            1 => Self::Ready {
                pid: d.u32()?,
                sandbox_level: d.str(limits)?,
            },
            2 => Self::Pong { corr_id: d.u64()? },
            3 => Self::DocumentParsed {
                corr_id: d.u64()?,
                nav_id: d.u64()?,
                title: d.str(limits)?,
                node_count: d.u64()?,
                csp_violations: d.u32()?,
            },
            4 => Self::EvalResult {
                corr_id: d.u64()?,
                nav_id: d.u64()?,
                ok: d.bool()?,
                value_text: d.str(limits)?,
                error_text: d.str(limits)?,
            },
            5 => Self::RequestNetworkFetch {
                corr_id: d.u64()?,
                nav_id: d.u64()?,
                fetch_id: d.u64()?,
                method: d.str(limits)?,
                url: d.str(limits)?,
                headers: d.headers(limits)?,
                body: d.bytes(limits.max_body_bytes, "ipc_body_bytes")?,
            },
            6 => Self::CspViolationReport {
                nav_id: d.u64()?,
                directive: d.str(limits)?,
                blocked_uri: d.str(limits)?,
                report_only: d.bool()?,
            },
            7 => Self::Error {
                corr_id: d.u64()?,
                message: d.str(limits)?,
            },
            other => return Err(IpcError::UnknownTag(other)),
        };
        d.finish()?;
        Ok(msg)
    }
}
