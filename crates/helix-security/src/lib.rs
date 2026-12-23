//! Independent web platform security policy crate for Helix Engine (Phase 11).
//!
//! Enforces Origin/Site isolation, Secure Contexts, `blob:` origin ownership, Private Network
//! Access (PNA), Mixed Content, capability profiles, CORS (Milestone 2), and CSP Level 3 (Milestone 3).

#![forbid(unsafe_code)]

pub mod address_space;
pub mod capability;
pub mod error;
pub mod mixed_content;
pub mod origin;

pub use address_space::{
    classify_ip, classify_origin_address_space, validate_ip_access, IpAddressSpace,
    PrivateNetworkPolicy,
};
pub use capability::RendererCapabilities;
pub use error::SecurityError;
pub use mixed_content::{evaluate_mixed_content, MixedContentDecision, SubresourceCategory};
pub use origin::{
    is_potentially_trustworthy_origin, is_same_site, registrable_domain, BlobEntry,
    BlobUrlRegistry, DocumentOriginContext, Site,
};
