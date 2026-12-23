//! Rightmost-key rule hash index for avoiding O(elements × rules) scans.

use std::collections::HashMap;

use helix_css::{Combinator, ComplexSelector, CompoundSelector, SimpleSelector};
use helix_dom::{Document, NodeId};

use crate::matching::bloom::{hash_class, hash_id, hash_selector_type, AncestorBloomFilter};

/// Indexed selector entry pointing back to a caller-owned rule table.
#[derive(Clone, Debug)]
pub struct IndexedSelector {
    /// Logical rule entry index in the caller's slice.
    pub rule_index: usize,
    /// Ancestor Bloom hashes extracted from compound selectors left of the subject.
    pub ancestor_hashes: Vec<u32>,
}

/// Hash-bucketed rule index keyed by the rightmost compound selector's most selective key.
#[derive(Clone, Debug, Default)]
pub struct RuleIndex {
    id_buckets: HashMap<String, Vec<IndexedSelector>>,
    class_buckets: HashMap<String, Vec<IndexedSelector>>,
    tag_buckets: HashMap<String, Vec<IndexedSelector>>,
    universal: Vec<IndexedSelector>,
}

impl RuleIndex {
    /// Creates an empty rule index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a selector pointing to `rule_index`.
    pub fn insert(&mut self, rule_index: usize, selector: &ComplexSelector) {
        let Some(subject) = selector.parts.last() else {
            return;
        };
        let entry = IndexedSelector {
            rule_index,
            ancestor_hashes: collect_ancestor_hashes(selector),
        };
        if let Some(id) = rightmost_id(subject) {
            self.id_buckets
                .entry(id.to_owned())
                .or_default()
                .push(entry);
        } else if let Some(cls) = rightmost_class(subject) {
            self.class_buckets
                .entry(cls.to_owned())
                .or_default()
                .push(entry);
        } else if let Some(tag) = rightmost_tag(subject) {
            self.tag_buckets
                .entry(tag.to_ascii_lowercase())
                .or_default()
                .push(entry);
        } else {
            self.universal.push(entry);
        }
    }

    /// Collects candidate rule indices for `elem`, optionally filtering with `bloom`.
    ///
    /// Returns `(candidates_examined, bloom_rejections)`.
    pub fn collect_candidates(
        &self,
        doc: &Document,
        elem: NodeId,
        bloom: Option<&AncestorBloomFilter>,
        out: &mut Vec<usize>,
    ) -> (usize, usize) {
        let mut examined = 0_usize;
        let mut rejected = 0_usize;
        out.clear();

        let mut push_bucket = |bucket: &[IndexedSelector]| {
            for item in bucket {
                examined += 1;
                if let Some(filter) = bloom {
                    if !filter.might_contain_hashes(&item.ancestor_hashes) {
                        rejected += 1;
                        continue;
                    }
                }
                out.push(item.rule_index);
            }
        };

        if let Some(id) = doc.element_id(elem) {
            if let Some(bucket) = self.id_buckets.get(id) {
                push_bucket(bucket);
            }
        }
        if let Some(classes) = doc.get_attribute(elem, "class") {
            for cls in classes.split_ascii_whitespace() {
                if let Some(bucket) = self.class_buckets.get(cls) {
                    push_bucket(bucket);
                }
            }
        }
        if let Some((_, tag)) = doc.element_name(elem) {
            if let Some(bucket) = self.tag_buckets.get(&tag.to_ascii_lowercase()) {
                push_bucket(bucket);
            }
        }
        push_bucket(&self.universal);

        out.sort_unstable();
        out.dedup();
        (examined, rejected)
    }
}

fn rightmost_id(compound: &CompoundSelector) -> Option<&str> {
    compound.simple.iter().rev().find_map(|s| match s {
        SimpleSelector::Id(id) => Some(id.as_str()),
        _ => None,
    })
}

fn rightmost_class(compound: &CompoundSelector) -> Option<&str> {
    compound.simple.iter().rev().find_map(|s| match s {
        SimpleSelector::Class(cls) => Some(cls.as_str()),
        _ => None,
    })
}

fn rightmost_tag(compound: &CompoundSelector) -> Option<&str> {
    compound.simple.iter().rev().find_map(|s| match s {
        SimpleSelector::Type(tag) => Some(tag.as_str()),
        _ => None,
    })
}

fn collect_ancestor_hashes(selector: &ComplexSelector) -> Vec<u32> {
    let mut hashes = Vec::new();
    // A compound selector `parts[i]` is guaranteed to be an ancestor of the subject
    // when the combinator immediately to its right is `>` or ` ` (sibling combinators
    // skip the sibling compound while still allowing earlier ancestor compounds).
    for (i, comb) in selector.combinators.iter().enumerate() {
        if matches!(comb, Combinator::Descendant | Combinator::Child) {
            for simple in &selector.parts[i].simple {
                match simple {
                    SimpleSelector::Id(id) => hashes.push(hash_id(id)),
                    SimpleSelector::Class(cls) => hashes.push(hash_class(cls)),
                    SimpleSelector::Type(tag) => hashes.push(hash_selector_type(tag)),
                    _ => {}
                }
            }
        }
    }
    hashes
}
