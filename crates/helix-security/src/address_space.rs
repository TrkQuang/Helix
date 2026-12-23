//! IP address-space classification and Private Network Access (PNA) enforcement.
//!
//! Canonicalizes IPv4-mapped IPv6 addresses (`::ffff:x.x.x.x`) before classification so
//! DNS-rebinding bypasses such as `::ffff:127.0.0.1` cannot evade loopback/private checks.

use std::net::IpAddr;

use helix_core::SecurityOrigin;

use crate::error::SecurityError;

/// Address space hierarchy ordered from least privileged (`Public`) to most (`Local`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IpAddressSpace {
    /// Globally routable public internet address.
    Public,
    /// RFC 1918 / RFC 4193 / link-local private network address.
    Private,
    /// Loopback or unspecified local host address (`127.0.0.0/8`, `::1`, `0.0.0.0`, `::`).
    Local,
}

impl IpAddressSpace {
    /// Returns the lowercase wire label (`"public"`, `"private"`, `"local"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Local => "local",
        }
    }
}

/// Controls whether Private Network Access restrictions are enforced.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum PrivateNetworkPolicy {
    /// Enforce PNA: more-public origins cannot connect to more-private IP spaces.
    #[default]
    Enforce,
    /// Permit `localhost`/`127.0.0.1` loopback connections solely for explicit local test harnesses.
    AllowLoopbackForTesting,
}

/// Classifies an [`IpAddr`] into `Local`, `Private`, or `Public`.
///
/// IPv4-mapped IPv6 addresses (`::ffff:a.b.c.d`) are unwrapped to IPv4 first.
pub fn classify_ip(ip: IpAddr) -> IpAddressSpace {
    let canonical = match ip {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
    };
    match canonical {
        IpAddr::V4(v4) => {
            if v4.is_loopback() || v4.is_unspecified() {
                IpAddressSpace::Local
            } else if v4.is_private() || v4.is_link_local() {
                IpAddressSpace::Private
            } else {
                let oct = v4.octets();
                // RFC 6598 CGNAT (100.64.0.0/10) treated as private.
                if oct[0] == 100 && (64..=127).contains(&oct[1]) {
                    IpAddressSpace::Private
                } else {
                    IpAddressSpace::Public
                }
            }
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() || v6.is_unspecified() {
                IpAddressSpace::Local
            } else if v6.is_unique_local() || v6.is_unicast_link_local() {
                IpAddressSpace::Private
            } else {
                IpAddressSpace::Public
            }
        }
    }
}

/// Infers the address space of a document's [`SecurityOrigin`].
pub fn classify_origin_address_space(origin: &SecurityOrigin) -> IpAddressSpace {
    let SecurityOrigin::Tuple { host, .. } = origin else {
        return IpAddressSpace::Public;
    };
    let h = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if h == "localhost" || h.ends_with(".localhost") {
        return IpAddressSpace::Local;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return classify_ip(ip);
    }
    if h.len() > 6 && h.as_bytes()[h.len() - 6..].eq_ignore_ascii_case(b".local") {
        return IpAddressSpace::Private;
    }
    IpAddressSpace::Public
}

/// Validates whether a document in `doc_space` may open a TCP connection to `target_ip`.
///
/// # Errors
/// Returns [`SecurityError::PrivateNetworkBlocked`] when a less-privileged origin tries to reach
/// a more-privileged IP address space (e.g. `Public -> Private`, `Public -> Local`, `Private -> Local`).
pub fn validate_ip_access(
    doc_space: IpAddressSpace,
    target_ip: IpAddr,
    policy: PrivateNetworkPolicy,
) -> Result<(), SecurityError> {
    let target_space = classify_ip(target_ip);
    if target_space <= doc_space {
        return Ok(());
    }
    if policy == PrivateNetworkPolicy::AllowLoopbackForTesting
        && target_space == IpAddressSpace::Local
    {
        return Ok(());
    }
    Err(SecurityError::PrivateNetworkBlocked(format!(
        "document address space '{}' cannot connect to '{}' target IP {target_ip}",
        doc_space.as_str(),
        target_space.as_str()
    )))
}
