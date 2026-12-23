//! Fixed-size counting ancestor Bloom filter for fast descendant-selector rejection.
//!
//! Uses zero heap allocations during DOM traversal. Guarantees zero false negatives.

use helix_dom::{Document, NodeId};
use helix_html::Namespace;

const SLOT_COUNT: usize = 64;

/// A 64-slot saturating counting Bloom filter over ancestor tag names, IDs, and classes.
#[derive(Clone, Debug)]
pub struct AncestorBloomFilter {
    counters: [u16; SLOT_COUNT],
}

impl Default for AncestorBloomFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl AncestorBloomFilter {
    /// Creates an empty ancestor Bloom filter.
    pub const fn new() -> Self {
        Self {
            counters: [0; SLOT_COUNT],
        }
    }

    /// Resets all counters to zero.
    pub fn clear(&mut self) {
        self.counters = [0; SLOT_COUNT];
    }

    /// Adds an element's tag, ID, and classes into the ancestor filter.
    pub fn push_element(&mut self, doc: &Document, elem: NodeId) {
        self.update_element(doc, elem, true);
    }

    /// Removes an element's tag, ID, and classes from the ancestor filter.
    pub fn pop_element(&mut self, doc: &Document, elem: NodeId) {
        self.update_element(doc, elem, false);
    }

    /// Returns `false` if the `(tag/id/class)` key is definitely NOT present in any ancestor.
    pub fn might_contain_hashes(&self, hashes: &[u32]) -> bool {
        for &h in hashes {
            if !self.might_contain_hash(h) {
                return false;
            }
        }
        true
    }

    /// Returns `false` if `hash` is definitely absent from the filter.
    pub fn might_contain_hash(&self, hash: u32) -> bool {
        let (s1, s2) = slots(hash);
        self.counters[s1] > 0 && self.counters[s2] > 0
    }

    fn update_element(&mut self, doc: &Document, elem: NodeId, add: bool) {
        if let Some((ns, name)) = doc.element_name(elem) {
            let h = hash_tag(ns, name);
            self.bump(h, add);
        }
        if let Some(id) = doc.element_id(elem) {
            if !id.is_empty() {
                self.bump(hash_id(id), add);
            }
        }
        if let Some(classes) = doc.get_attribute(elem, "class") {
            for cls in classes.split_ascii_whitespace() {
                self.bump(hash_class(cls), add);
            }
        }
    }

    fn bump(&mut self, hash: u32, add: bool) {
        let (s1, s2) = slots(hash);
        if add {
            self.counters[s1] = self.counters[s1].saturating_add(1);
            self.counters[s2] = self.counters[s2].saturating_add(1);
        } else {
            self.counters[s1] = self.counters[s1].saturating_sub(1);
            self.counters[s2] = self.counters[s2].saturating_sub(1);
        }
    }
}

fn slots(hash: u32) -> (usize, usize) {
    let s1 = (hash as usize) & (SLOT_COUNT - 1);
    let s2 = ((hash >> 16) as usize) & (SLOT_COUNT - 1);
    (s1, s2)
}

fn fnv1a_lower(prefix: u8, bytes: &[u8], ascii_lower: bool) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    h ^= u32::from(prefix);
    h = h.wrapping_mul(0x0100_0193);
    for &b in bytes {
        let v = if ascii_lower {
            b.to_ascii_lowercase()
        } else {
            b
        };
        h ^= u32::from(v);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Computes Bloom filter hash for a tag name (ASCII-lowercased so HTML and foreign tags never false-negative).
pub fn hash_tag(_ns: Namespace, name: &str) -> u32 {
    fnv1a_lower(b'T', name.as_bytes(), true)
}

/// Computes Bloom filter hash for a selector type name.
pub fn hash_selector_type(name: &str) -> u32 {
    fnv1a_lower(b'T', name.as_bytes(), true)
}

/// Computes Bloom filter hash for an ID.
pub fn hash_id(id: &str) -> u32 {
    fnv1a_lower(b'I', id.as_bytes(), false)
}

/// Computes Bloom filter hash for a class name.
pub fn hash_class(class_name: &str) -> u32 {
    fnv1a_lower(b'C', class_name.as_bytes(), false)
}
