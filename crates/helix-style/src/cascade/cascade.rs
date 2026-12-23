//! Per-element cascaded candidate lists with `revert` and `revert-layer` rollback support.

use std::collections::BTreeMap;

use helix_css::{CssWideKeyword, ParsedPropertyValue, PropertyId};

use crate::cascade::entry::CascadePriority;
use crate::cascade::origin::CascadeOrigin;

/// A single candidate declaration participating in the cascade for an element.
#[derive(Clone, Debug, PartialEq)]
pub struct CascadedEntry<T> {
    /// Priority key used to sort candidates.
    pub priority: CascadePriority,
    /// Value payload.
    pub value: T,
}

/// Collected and sorted candidate lists for an element's standard and custom properties.
#[derive(Clone, Debug, Default)]
pub struct CascadedDeclarations {
    /// Candidates per standard [`PropertyId`] (unsorted until [`Self::resolve_property`] or [`Self::finalize`]).
    pub properties: BTreeMap<PropertyId, Vec<CascadedEntry<ParsedPropertyValue>>>,
    /// Candidates per custom property name (`--*`), storing raw component-value tokens or wide keywords.
    pub custom_properties: BTreeMap<String, Vec<CascadedEntry<CustomCascadeValue>>>,
}

/// Candidate value for a CSS custom property (`--*`) participating in the cascade.
#[derive(Clone, Debug, PartialEq)]
pub enum CustomCascadeValue {
    /// CSS-wide keyword (`initial`, `inherit`, `unset`, `revert`, `revert-layer`).
    Wide(CssWideKeyword),
    /// Raw preserved tokens.
    Tokens(Vec<helix_css::ComponentValue>),
}

impl CascadedDeclarations {
    /// Creates an empty declaration collector.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a standard longhand property candidate.
    pub fn insert_property(
        &mut self,
        id: PropertyId,
        priority: CascadePriority,
        value: ParsedPropertyValue,
    ) {
        self.properties
            .entry(id)
            .or_default()
            .push(CascadedEntry { priority, value });
    }

    /// Inserts a custom property (`--*`) candidate.
    pub fn insert_custom_property(
        &mut self,
        name: String,
        priority: CascadePriority,
        value: CustomCascadeValue,
    ) {
        self.custom_properties
            .entry(name)
            .or_default()
            .push(CascadedEntry { priority, value });
    }

    /// Resolves the winning candidate for `id`, applying `revert` and `revert-layer` rollbacks.
    pub fn resolve_property(&self, id: PropertyId) -> Option<&ParsedPropertyValue> {
        let entries = self.properties.get(&id)?;
        let mut sorted: Vec<&CascadedEntry<ParsedPropertyValue>> = entries.iter().collect();
        sorted.sort_by_key(|entry| std::cmp::Reverse(entry.priority));

        let mut min_skip_origin: Option<CascadeOrigin> = None;
        let mut skip_origin_layer: Option<(CascadeOrigin, crate::cascade::layer::LayerId)> = None;

        for entry in sorted {
            if let Some(origin) = min_skip_origin {
                if entry.priority.origin == origin {
                    continue;
                }
                min_skip_origin = None;
            }
            if let Some((origin, layer)) = skip_origin_layer {
                if entry.priority.origin == origin && entry.priority.layer == layer {
                    continue;
                }
                skip_origin_layer = None;
            }
            match &entry.value {
                ParsedPropertyValue::Wide(CssWideKeyword::Revert) => {
                    min_skip_origin = Some(entry.priority.origin);
                }
                ParsedPropertyValue::Wide(CssWideKeyword::RevertLayer) => {
                    skip_origin_layer = Some((entry.priority.origin, entry.priority.layer));
                }
                other => return Some(other),
            }
        }
        None
    }

    /// Resolves the winning candidate for a custom property, applying `revert` / `revert-layer`.
    pub fn resolve_custom_property(&self, name: &str) -> Option<&CustomCascadeValue> {
        let entries = self.custom_properties.get(name)?;
        let mut sorted: Vec<&CascadedEntry<CustomCascadeValue>> = entries.iter().collect();
        sorted.sort_by_key(|entry| std::cmp::Reverse(entry.priority));

        let mut skip_origin: Option<CascadeOrigin> = None;
        let mut skip_origin_layer: Option<(CascadeOrigin, crate::cascade::layer::LayerId)> = None;

        for entry in sorted {
            if let Some(origin) = skip_origin {
                if entry.priority.origin == origin {
                    continue;
                }
                skip_origin = None;
            }
            if let Some((origin, layer)) = skip_origin_layer {
                if entry.priority.origin == origin && entry.priority.layer == layer {
                    continue;
                }
                skip_origin_layer = None;
            }
            match &entry.value {
                CustomCascadeValue::Wide(CssWideKeyword::Revert) => {
                    skip_origin = Some(entry.priority.origin);
                }
                CustomCascadeValue::Wide(CssWideKeyword::RevertLayer) => {
                    skip_origin_layer = Some((entry.priority.origin, entry.priority.layer));
                }
                other => return Some(other),
            }
        }
        None
    }
}
