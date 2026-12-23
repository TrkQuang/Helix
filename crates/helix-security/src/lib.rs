//! Independent web platform security policy crate for Helix Engine (Phase 11).
//!
//! Enforces Origin/Site isolation, Secure Contexts, `blob:` origin ownership, Private Network
//! Access (PNA), Mixed Content, capability profiles, CORS (Milestone 2), and CSP Level 3 (Milestone 3).

#![forbid(unsafe_code)]

pub mod address_space;
pub mod capability;
pub mod cors;
pub mod csp;
pub mod error;
pub mod mixed_content;
pub mod origin;

pub use address_space::{
    classify_ip, classify_origin_address_space, validate_ip_access, IpAddressSpace,
    PrivateNetworkPolicy,
};
pub use capability::RendererCapabilities;
pub use cors::{
    evaluate_cors_redirect, is_cors_safelisted_method, is_cors_safelisted_request_header,
    is_cors_safelisted_response_header, is_forbidden_request_header,
    is_forbidden_response_header_name, non_safelisted_request_headers, requires_cors_preflight,
    response_vary_includes_origin, validate_cors_response, validate_preflight_response, CorsMode,
    CorsRedirectResult, CorsResponseDecision, CredentialsMode, PreflightCache,
};
pub use csp::{
    sha256_csp_hash, CspDecision, CspPolicy, CspPolicySet, CspViolation, SourceExpression,
};
pub use error::SecurityError;
pub use mixed_content::{evaluate_mixed_content, MixedContentDecision, SubresourceCategory};
pub use origin::{
    is_potentially_trustworthy_origin, is_same_site, registrable_domain, BlobEntry,
    BlobUrlRegistry, DocumentOriginContext, Site,
};
