//! Defensive resource and concurrency limits for `helix-network`.

use std::time::Duration;

use helix_core::HelixError;

/// Bounds applied to every URL fetch, HTTP response, redirect chain, and worker pool.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NetworkLimits {
    /// Maximum total response body size in bytes (any resource).
    pub max_response_bytes: usize,
    /// Maximum HTML document body size in bytes.
    pub max_document_bytes: usize,
    /// Maximum CSS stylesheet body size in bytes.
    pub max_css_bytes: usize,
    /// Maximum external JavaScript body size in bytes.
    pub max_script_bytes: usize,
    /// Maximum HTTP request body size (e.g. `fetch` POST) in bytes.
    pub max_request_body_bytes: usize,
    /// Maximum JS `fetch()` requests permitted per document.
    pub max_fetch_requests_per_document: usize,
    /// Maximum HTTP status line + headers block size in bytes.
    pub max_header_bytes: usize,
    /// Maximum number of HTTP response headers.
    pub max_headers: usize,
    /// Maximum redirect hops allowed per request.
    pub max_redirects: usize,
    /// Maximum concurrent active worker threads.
    pub max_concurrent_requests: usize,
    /// Maximum queued pending fetch tasks waiting for a worker.
    pub max_pending_tasks: usize,
    /// Maximum total resources requested per document load.
    pub max_resources_per_document: usize,
    /// Maximum total in-flight memory budget across active responses (bytes).
    pub max_memory_budget_bytes: usize,
    /// TCP connection establishment timeout.
    pub connect_timeout: Duration,
    /// Socket read/write timeout per I/O operation.
    pub read_timeout: Duration,
    /// End-to-end deadline across DNS, connect, TLS, redirects, and body download.
    pub total_timeout: Duration,
}

impl Default for NetworkLimits {
    fn default() -> Self {
        Self {
            max_response_bytes: 16 * 1024 * 1024,
            max_document_bytes: 8 * 1024 * 1024,
            max_css_bytes: 4 * 1024 * 1024,
            max_script_bytes: 4 * 1024 * 1024,
            max_request_body_bytes: 4 * 1024 * 1024,
            max_fetch_requests_per_document: 128,
            max_header_bytes: 64 * 1024,
            max_headers: 256,
            max_redirects: 10,
            max_concurrent_requests: 4,
            max_pending_tasks: 64,
            max_resources_per_document: 64,
            max_memory_budget_bytes: 32 * 1024 * 1024,
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(15),
            total_timeout: Duration::from_secs(30),
        }
    }
}

impl NetworkLimits {
    /// Verifies `actual` response bytes against `max_response_bytes`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_response_bytes`.
    pub const fn check_response_bytes(self, actual: usize) -> Result<(), HelixError> {
        check(actual, self.max_response_bytes, "network_response_bytes")
    }

    /// Verifies `actual` HTML document bytes against `max_document_bytes`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_document_bytes`.
    pub const fn check_document_bytes(self, actual: usize) -> Result<(), HelixError> {
        check(actual, self.max_document_bytes, "network_document_bytes")
    }

    /// Verifies `actual` stylesheet bytes against `max_css_bytes`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_css_bytes`.
    pub const fn check_css_bytes(self, actual: usize) -> Result<(), HelixError> {
        check(actual, self.max_css_bytes, "network_css_bytes")
    }

    /// Verifies `actual` script bytes against `max_script_bytes`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_script_bytes`.
    pub const fn check_script_bytes(self, actual: usize) -> Result<(), HelixError> {
        check(actual, self.max_script_bytes, "network_script_bytes")
    }

    /// Verifies `actual` HTTP request body bytes against `max_request_body_bytes`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_request_body_bytes`.
    pub const fn check_request_body_bytes(self, actual: usize) -> Result<(), HelixError> {
        check(
            actual,
            self.max_request_body_bytes,
            "network_request_body_bytes",
        )
    }

    /// Verifies `actual` header bytes against `max_header_bytes`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_header_bytes`.
    pub const fn check_header_bytes(self, actual: usize) -> Result<(), HelixError> {
        check(actual, self.max_header_bytes, "network_header_bytes")
    }

    /// Verifies `actual` header count against `max_headers`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_headers`.
    pub const fn check_headers(self, actual: usize) -> Result<(), HelixError> {
        check(actual, self.max_headers, "network_headers")
    }

    /// Verifies `actual` redirect count against `max_redirects`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_redirects`.
    pub const fn check_redirects(self, actual: usize) -> Result<(), HelixError> {
        check(actual, self.max_redirects, "network_redirects")
    }

    /// Verifies `actual` queued tasks against `max_pending_tasks`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_pending_tasks`.
    pub const fn check_pending_tasks(self, actual: usize) -> Result<(), HelixError> {
        check(actual, self.max_pending_tasks, "network_pending_tasks")
    }

    /// Verifies `actual` in-flight bytes against `max_memory_budget_bytes`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_memory_budget_bytes`.
    pub const fn check_memory_budget(self, actual: usize) -> Result<(), HelixError> {
        check(
            actual,
            self.max_memory_budget_bytes,
            "network_memory_budget_bytes",
        )
    }

    /// Verifies `actual` document resource count against `max_resources_per_document`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] when `actual > max_resources_per_document`.
    pub const fn check_resources(self, actual: usize) -> Result<(), HelixError> {
        check(
            actual,
            self.max_resources_per_document,
            "network_resources_per_document",
        )
    }
}

const fn check(actual: usize, limit: usize, resource: &'static str) -> Result<(), HelixError> {
    if actual > limit {
        Err(HelixError::LimitExceeded {
            resource,
            actual,
            limit,
        })
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_enforce_strict_upper_bounds() {
        let lim = NetworkLimits {
            max_response_bytes: 100,
            max_redirects: 2,
            max_headers: 5,
            ..NetworkLimits::default()
        };
        assert!(lim.check_response_bytes(100).is_ok());
        assert!(lim.check_response_bytes(101).is_err());
        assert!(lim.check_redirects(2).is_ok());
        assert!(lim.check_redirects(3).is_err());
        assert!(lim.check_headers(5).is_ok());
        assert!(lim.check_headers(6).is_err());
    }
}
