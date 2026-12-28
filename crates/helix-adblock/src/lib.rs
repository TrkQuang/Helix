//! Native Shields powered by Brave `adblock-rust` (`0.14.0`) for Helix Browser.
//!
//! Provides a single shared, thread-safe [`HelixShieldsService`] across all tabs with:
//! - Independent ad-blocking, tracking-protection, and cosmetic-filtering toggles.
//! - Per-site allowlisting with atomic persistence and zero disk writes in private mode.
//! - Safe, validated filter-list loading and atomic validate-before-swap updates.
//! - Sanitized CSS-only cosmetic filtering (no remote scriptlet execution).
//! - Bounded latency ring buffer and per-type / per-site telemetry snapshots.
//!
//! Licensing note: This wrapper crate is dual-licensed `MIT OR Apache-2.0`. It links
//! `adblock` (`MPL-2.0`) and bundles compact representative filter rules inspired by
//! `EasyList`, `EasyPrivacy`, and hosts-format blocklists. See `THIRD-PARTY-LICENSES.md`.

#![forbid(unsafe_code)]

pub mod cosmetic;
pub mod engine;
pub mod lists;
pub mod privacy;
pub mod stats;

pub use cosmetic::CosmeticPlan;
pub use engine::{BlockDecision, HelixResourceType, HelixShieldsService, ShieldsConfig};
pub use lists::{FilterListMeta, ListFetcher};
pub use privacy::{
    load_custom_rules_file, save_custom_rules_file, strip_tracking_parameters,
    upgrade_to_https_if_eligible, ShieldsLevel, ABPVN_CORE_RULES,
};
pub use stats::ShieldsStatsSnapshot;
