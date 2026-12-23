//! CSS Custom Properties Level 1 (`--*` and `var()`).

pub mod custom_properties;

pub use custom_properties::{
    resolve_custom_properties, substitute_var_references, CustomPropertyMap, CustomPropertyValue,
    MAX_EXPANDED_TOKENS, MAX_VAR_DEPTH,
};
