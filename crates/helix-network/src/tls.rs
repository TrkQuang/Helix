//! TLS 1.2 / 1.3 client configuration using `rustls` (`ring`) and `webpki-roots`.
//!
//! Certificate and hostname verification are ALWAYS enabled.

use std::sync::Arc;

use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig, RootCertStore};

use crate::error::NetworkError;

/// Builds the default TLS client configuration trusting Mozilla root CAs (`webpki-roots`).
///
/// # Errors
/// Returns [`NetworkError::Tls`] if protocol configuration fails.
pub fn build_default_tls_config() -> Result<Arc<ClientConfig>, NetworkError> {
    build_tls_config_with_extra_roots(&[])
}

/// Builds a TLS client configuration trusting `webpki-roots` plus additional explicit CA roots
/// (used primarily for isolated local HTTPS test servers).
///
/// # Errors
/// Returns [`NetworkError::Tls`] if any extra root certificate cannot be added or setup fails.
pub fn build_tls_config_with_extra_roots(
    extra_roots: &[CertificateDer<'static>],
) -> Result<Arc<ClientConfig>, NetworkError> {
    let mut root_store = RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for cert in extra_roots {
        root_store
            .add(cert.clone())
            .map_err(|e| NetworkError::Tls(format!("invalid root certificate: {e}")))?;
    }
    // `ring` is chosen explicitly for clean `x86_64-pc-windows-gnu` builds (ADR-0025).
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| NetworkError::Tls(format!("TLS protocol init failed: {e}")))?
        .with_root_certificates(root_store)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_tls_config_builds_with_webpki_roots() {
        let cfg = build_default_tls_config().expect("default rustls config");
        assert!(cfg.enable_sni);
    }
}
