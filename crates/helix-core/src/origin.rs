//! Security origin representation aligned with the WHATWG HTML Living Standard.

use crate::error::HelixError;

/// A web security origin: either a unique opaque nonce or a normalized `(scheme, host, port)` tuple.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SecurityOrigin {
    /// An opaque origin serialized as `"null"`, identified by a unique nonce.
    Opaque(u64),
    /// A normalized tuple origin. Default ports for `http`/`https`/`ws`/`wss` are stored as `None`.
    Tuple {
        /// ASCII-lowercase URL scheme.
        scheme: String,
        /// ASCII-lowercase host.
        host: String,
        /// Non-default port, if specified.
        port: Option<u16>,
    },
}

/// Issues monotonically unique opaque [`SecurityOrigin`] values.
#[derive(Debug, Default)]
pub struct OriginGenerator {
    next_id: u64,
}

impl OriginGenerator {
    /// Creates a new generator starting at nonce `0`.
    pub const fn new() -> Self {
        Self { next_id: 0 }
    }

    /// Returns a fresh opaque origin distinct from all previously generated ones.
    ///
    /// # Panics
    ///
    /// Panics if the `u64` nonce space is exhausted.
    pub fn new_opaque(&mut self) -> SecurityOrigin {
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("OriginGenerator nonce space exhausted");
        SecurityOrigin::Opaque(id)
    }
}

impl SecurityOrigin {
    /// Constructs a normalized tuple origin.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::InvalidOrigin`] if `scheme` is empty or non-ASCII, or if `host` is empty.
    pub fn tuple(scheme: &str, host: &str, port: Option<u16>) -> Result<Self, HelixError> {
        if scheme.is_empty() || !scheme.is_ascii() {
            return Err(HelixError::InvalidOrigin {
                reason: "scheme must be non-empty ASCII",
            });
        }
        if host.is_empty() {
            return Err(HelixError::InvalidOrigin {
                reason: "host must be non-empty",
            });
        }

        let norm_scheme = scheme.to_ascii_lowercase();
        let norm_host = host.to_ascii_lowercase();
        let default_port = match norm_scheme.as_str() {
            "http" | "ws" => Some(80),
            "https" | "wss" => Some(443),
            _ => None,
        };
        let norm_port = if port == default_port { None } else { port };

        Ok(Self::Tuple {
            scheme: norm_scheme,
            host: norm_host,
            port: norm_port,
        })
    }

    /// Returns `true` if this is an opaque origin.
    pub fn is_opaque(&self) -> bool {
        matches!(self, Self::Opaque(_))
    }

    /// Returns `true` if `self` and `other` represent the same security origin.
    pub fn is_same_origin(&self, other: &Self) -> bool {
        self == other
    }

    /// Serializes the origin per WHATWG rules (`"null"` for opaque origins).
    pub fn serialize(&self) -> String {
        match self {
            Self::Opaque(_) => String::from("null"),
            Self::Tuple {
                scheme,
                host,
                port: Some(port),
            } => format!("{scheme}://{host}:{port}"),
            Self::Tuple {
                scheme,
                host,
                port: None,
            } => format!("{scheme}://{host}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_origins_are_unique_and_serialize_as_null() {
        let mut gen = OriginGenerator::new();
        let o1 = gen.new_opaque();
        let o2 = gen.new_opaque();
        assert!(o1.is_opaque());
        assert!(o1.is_same_origin(&o1.clone()));
        assert!(!o1.is_same_origin(&o2));
        assert_eq!(o1.serialize(), "null");
    }

    #[test]
    fn tuple_normalizes_case_and_default_ports() {
        let a = SecurityOrigin::tuple("HTTP", "EXAMPLE.COM", Some(80)).unwrap();
        let b = SecurityOrigin::tuple("http", "example.com", None).unwrap();
        let c = SecurityOrigin::tuple("https", "example.com", Some(443)).unwrap();
        let d = SecurityOrigin::tuple("http", "example.com", Some(8080)).unwrap();

        assert!(a.is_same_origin(&b));
        assert!(!a.is_same_origin(&c));
        assert!(!a.is_same_origin(&d));
        assert_eq!(a.serialize(), "http://example.com");
        assert_eq!(c.serialize(), "https://example.com");
        assert_eq!(d.serialize(), "http://example.com:8080");
    }

    #[test]
    fn tuple_rejects_invalid_scheme_or_host() {
        assert!(SecurityOrigin::tuple("", "example.com", None).is_err());
        assert!(SecurityOrigin::tuple("ht😀p", "example.com", None).is_err());
        assert!(SecurityOrigin::tuple("https", "", None).is_err());
    }
}
