//! Independent CSS selector matching, cascade resolution, custom properties,
//! and computed style storage integrated with `helix-dom`.

#![forbid(unsafe_code)]

pub mod cascade;
pub mod matching;

pub use cascade::{
    CascadeOrigin, CascadePriority, CascadedDeclarations, CascadedEntry, CustomCascadeValue,
    Importance, LayerId, LayerRegistry,
};
pub use matching::{
    build_invalidation_index, matches_complex_selector, matches_selector_list, AncestorBloomFilter,
    ElementState, ElementStateProvider, InvalidationReason, InvalidationSet, NoopStateProvider,
    RuleIndex,
};
