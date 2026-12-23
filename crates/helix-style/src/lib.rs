//! Independent CSS selector matching, cascade resolution, custom properties,
//! and computed style storage integrated with `helix-dom`.

#![forbid(unsafe_code)]

pub mod cascade;
pub mod computed;
pub mod diagnostics;
pub mod inheritance;
pub mod matching;
pub mod resolver;
pub mod ua;
pub mod variables;

pub use cascade::{
    CascadeOrigin, CascadePriority, CascadedDeclarations, CascadedEntry, CustomCascadeValue,
    Importance, LayerId, LayerRegistry,
};
pub use computed::{
    resolve_length, ComputedFlexBasis, ComputedLengthPercentage, ComputedLengthPercentageAuto,
    ComputedLineHeight, ComputedSize, ComputedStyle, ComputedVerticalAlign, FlexStyle,
    InheritedStyle, ResetStyle, Viewport, AUTO_INSETS, ZERO_BORDER_RADIUS,
};
pub use diagnostics::StyleStats;
pub use inheritance::compute_style;
pub use matching::{
    build_invalidation_index, matches_complex_selector, matches_selector_list, AncestorBloomFilter,
    ElementState, ElementStateProvider, InvalidationReason, InvalidationSet, NoopStateProvider,
    RuleIndex,
};
pub use resolver::{ComputedStyleMap, StyleResolver};
pub use ua::{html_ua_stylesheet, HTML_UA_CSS};
pub use variables::{
    resolve_custom_properties, substitute_var_references, CustomPropertyMap, CustomPropertyValue,
    MAX_EXPANDED_TOKENS, MAX_VAR_DEPTH,
};
