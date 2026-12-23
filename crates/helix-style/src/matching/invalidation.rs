//! Selector invalidation groundwork for future incremental restyling.

use std::collections::{HashMap, HashSet};

use helix_css::{ComplexSelector, SimpleSelector};

/// Reason why a DOM node's style may need recalculation.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum InvalidationReason {
    /// Element `id` attribute changed.
    IdChanged,
    /// Element `class` attribute changed.
    ClassChanged,
    /// Non-id/non-class attribute changed.
    AttrChanged,
    /// Tree structure mutated (child added/removed/reordered).
    TreeMutated,
    /// Interactive state changed (`:hover`, `:focus`, etc.).
    StateChanged,
}

/// Maps IDs, classes, and attributes to rule indices that depend on them.
#[derive(Clone, Debug, Default)]
pub struct InvalidationSet {
    /// Rules referencing a given ID selector.
    pub by_id: HashMap<String, HashSet<usize>>,
    /// Rules referencing a given class selector.
    pub by_class: HashMap<String, HashSet<usize>>,
    /// Rules referencing a given attribute name.
    pub by_attr: HashMap<String, HashSet<usize>>,
}

/// Builds an [`InvalidationSet`] from `(rule_index, selector)` pairs.
pub fn build_invalidation_index<'a, I>(selectors: I) -> InvalidationSet
where
    I: IntoIterator<Item = (usize, &'a ComplexSelector)>,
{
    let mut set = InvalidationSet::default();
    for (idx, sel) in selectors {
        for part in &sel.parts {
            for simple in &part.simple {
                match simple {
                    SimpleSelector::Id(id) => {
                        set.by_id.entry(id.clone()).or_default().insert(idx);
                    }
                    SimpleSelector::Class(cls) => {
                        set.by_class.entry(cls.clone()).or_default().insert(idx);
                    }
                    SimpleSelector::Attribute(attr) => {
                        set.by_attr
                            .entry(attr.name.to_ascii_lowercase())
                            .or_default()
                            .insert(idx);
                    }
                    _ => {}
                }
            }
        }
    }
    set
}
