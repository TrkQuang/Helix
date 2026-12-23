//! Incremental layout invalidation tracking (`DirtyFlags` and ancestor propagation).

use std::collections::HashMap;

use crate::box_tree::{BoxId, BoxTree};
use crate::sizing::IntrinsicCache;

/// Per-box dirty state flags driving incremental relayout.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DirtyFlags(u8);

impl DirtyFlags {
    /// Clean — subtree fragments may be reused if constraints match.
    pub const NONE: Self = Self(0);
    /// Box's own style/geometry changed.
    pub const SELF: Self = Self(1 << 0);
    /// One or more descendants require relayout.
    pub const SUBTREE: Self = Self(1 << 1);
    /// Box's intrinsic min/max-content size must be recomputed.
    pub const INTRINSIC: Self = Self(1 << 2);

    /// Combines two flag sets.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns `true` if no dirty bits are set.
    pub const fn is_clean(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if all bits in `other` are set.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }
}

/// Tracks dirty layout boxes and propagates ancestor invalidation hints.
#[derive(Clone, Debug, Default)]
pub struct LayoutInvalidator {
    flags: HashMap<BoxId, DirtyFlags>,
}

impl LayoutInvalidator {
    /// Creates a clean invalidator.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks `box_id` dirty with `SELF | INTRINSIC`, marks ancestors with `SUBTREE | INTRINSIC`,
    /// and evicts affected entries from `intrinsic_cache`.
    pub fn mark_dirty(
        &mut self,
        tree: &BoxTree,
        box_id: BoxId,
        intrinsic_cache: &mut IntrinsicCache,
    ) {
        self.or_flag(box_id, DirtyFlags::SELF.union(DirtyFlags::INTRINSIC));
        intrinsic_cache.remove(box_id);
        let mut cur = tree.get(box_id).and_then(|b| b.parent);
        while let Some(anc) = cur {
            self.or_flag(anc, DirtyFlags::SUBTREE.union(DirtyFlags::INTRINSIC));
            intrinsic_cache.remove(anc);
            cur = tree.get(anc).and_then(|b| b.parent);
        }
    }

    /// Returns `true` if `box_id` and its entire subtree are clean.
    pub fn is_clean(&self, box_id: BoxId) -> bool {
        self.flags.get(&box_id).is_none_or(|f| f.is_clean())
    }

    /// Returns dirty flags for `box_id`.
    pub fn flags(&self, box_id: BoxId) -> DirtyFlags {
        self.flags.get(&box_id).copied().unwrap_or(DirtyFlags::NONE)
    }

    /// Clears all dirty flags after a completed layout pass.
    pub fn clear(&mut self) {
        self.flags.clear();
    }

    fn or_flag(&mut self, id: BoxId, add: DirtyFlags) {
        let entry = self.flags.entry(id).or_insert(DirtyFlags::NONE);
        *entry = entry.union(add);
    }
}
