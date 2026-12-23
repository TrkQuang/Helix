//! URL handling, security policies, HTTP/1.1 + TLS (`rustls`/`ring`) networking,
//! and bounded worker-pool resource loading for Helix Engine (Phase 8).
//!
//! Strictly enforces `#![forbid(unsafe_code)]`, mandatory TLS certificate verification,
//! defensive [`NetworkLimits`], and zero DOM/layout/GPU/windowing dependencies.

#![forbid(unsafe_code)]

pub mod cancel;
pub mod error;
pub mod http;
pub mod limits;
pub mod loader;
pub mod mime;
pub mod security;
pub mod tls;
pub mod url_util;

pub use cancel::{CancellationSource, CancellationToken};
pub use error::NetworkError;
pub use http::{decode_chunked_body, HttpHeader, HttpMethod, HttpResponse};
pub use limits::NetworkLimits;
pub use loader::{
    FetchEvent, FetchRequest, FetchResponse, ResourceKind, ResourceLoader, WakeCallback,
};
pub use mime::MimeType;
pub use security::{validate_redirect, validate_subresource_url, FileAccessPolicy, SchemePolicy};
pub use tls::{build_default_tls_config, build_tls_config_with_extra_roots};
pub use url_util::HelixUrl;
