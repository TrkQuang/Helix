//! Generational arena for cache-friendly, ABA-safe tree storage.

use crate::error::HelixError;

/// A generational handle referencing a slot inside an [`Arena`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Index {
    slot: u32,
    generation: u32,
}

impl Index {
    /// Returns the slot index within the arena's backing vector.
    pub fn slot(self) -> u32 {
        self.slot
    }

    /// Returns the generation counter captured when this handle was issued.
    pub fn generation(self) -> u32 {
        self.generation
    }
}

#[derive(Debug)]
enum Entry<T> {
    Occupied { value: T, generation: u32 },
    Vacant { generation: u32 },
    Retired,
}

/// A contiguous generational arena storing values addressed by [`Index`].
///
/// Removing a value increments its slot's generation counter so stale indices
/// return `None` even after the slot is reused. Slots whose generation reaches
/// `u32::MAX` are permanently retired to prevent generation wraparound.
#[derive(Debug)]
pub struct Arena<T> {
    entries: Vec<Entry<T>>,
    free_list: Vec<u32>,
    len: usize,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Arena<T> {
    /// Creates an empty arena without allocating.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            free_list: Vec::new(),
            len: 0,
        }
    }

    /// Creates an empty arena with preallocated backing capacity.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
            free_list: Vec::new(),
            len: 0,
        }
    }

    /// Inserts `value` and returns its generational [`Index`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::CapacityExceeded`] if the arena cannot allocate a new
    /// slot index within `u32`.
    pub fn insert(&mut self, value: T) -> Result<Index, HelixError> {
        if let Some(slot) = self.free_list.pop() {
            let entry = &mut self.entries[slot as usize];
            let generation = match entry {
                Entry::Vacant { generation } => *generation,
                Entry::Occupied { .. } | Entry::Retired => {
                    unreachable!("free list must only reference vacant slots")
                }
            };
            *entry = Entry::Occupied { value, generation };
            self.len += 1;
            return Ok(Index { slot, generation });
        }

        let slot = u32::try_from(self.entries.len()).map_err(|_| HelixError::CapacityExceeded {
            container: "Arena",
            limit: u32::MAX as usize,
        })?;
        self.entries.push(Entry::Occupied {
            value,
            generation: 0,
        });
        self.len += 1;
        Ok(Index {
            slot,
            generation: 0,
        })
    }

    /// Returns a shared reference to the value for `index`, if still live.
    pub fn get(&self, index: Index) -> Option<&T> {
        match self.entries.get(index.slot as usize)? {
            Entry::Occupied { value, generation } if *generation == index.generation => Some(value),
            _ => None,
        }
    }

    /// Returns a mutable reference to the value for `index`, if still live.
    pub fn get_mut(&mut self, index: Index) -> Option<&mut T> {
        match self.entries.get_mut(index.slot as usize)? {
            Entry::Occupied { value, generation } if *generation == index.generation => Some(value),
            _ => None,
        }
    }

    /// Returns mutable references to two distinct live entries simultaneously.
    ///
    /// Returns `None` if `a == b` or either handle is stale/invalid.
    pub fn get2_mut(&mut self, a: Index, b: Index) -> Option<(&mut T, &mut T)> {
        if a.slot == b.slot {
            return None;
        }
        let len = self.entries.len();
        let a_idx = a.slot as usize;
        let b_idx = b.slot as usize;
        if a_idx >= len || b_idx >= len {
            return None;
        }

        let (entry_a, entry_b) = if a_idx < b_idx {
            let (left, right) = self.entries.split_at_mut(b_idx);
            (&mut left[a_idx], &mut right[0])
        } else {
            let (left, right) = self.entries.split_at_mut(a_idx);
            (&mut right[0], &mut left[b_idx])
        };

        match (entry_a, entry_b) {
            (
                Entry::Occupied {
                    value: va,
                    generation: ga,
                },
                Entry::Occupied {
                    value: vb,
                    generation: gb,
                },
            ) if *ga == a.generation && *gb == b.generation => Some((va, vb)),
            _ => None,
        }
    }

    /// Removes and returns the value at `index`, invalidating stale handles.
    pub fn remove(&mut self, index: Index) -> Option<T> {
        let slot = self.entries.get_mut(index.slot as usize)?;
        match slot {
            Entry::Occupied { generation, .. } if *generation == index.generation => {
                let current_gen = *generation;
                let replacement = current_gen
                    .checked_add(1)
                    .map_or(Entry::Retired, |next_gen| Entry::Vacant {
                        generation: next_gen,
                    });
                let old = std::mem::replace(slot, replacement);
                if matches!(slot, Entry::Vacant { .. }) {
                    self.free_list.push(index.slot);
                }
                self.len -= 1;
                match old {
                    Entry::Occupied { value, .. } => Some(value),
                    Entry::Vacant { .. } | Entry::Retired => None,
                }
            }
            _ => None,
        }
    }

    /// Returns `true` if `index` currently points to a live entry.
    pub fn contains(&self, index: Index) -> bool {
        self.get(index).is_some()
    }

    /// Returns the number of live entries.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` if there are no live entries.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the allocated slot capacity of the backing buffer.
    pub fn capacity(&self) -> usize {
        self.entries.capacity()
    }

    /// Removes all entries while advancing generations so previously issued handles remain invalid.
    pub fn clear(&mut self) {
        self.free_list.clear();
        for (i, entry) in self.entries.iter_mut().enumerate() {
            if let Entry::Occupied { generation, .. } = entry {
                *entry = generation
                    .checked_add(1)
                    .map_or(Entry::Retired, |next_gen| Entry::Vacant {
                        generation: next_gen,
                    });
            }
            if matches!(entry, Entry::Vacant { .. }) {
                self.free_list.push(i as u32);
            }
        }
        self.len = 0;
    }

    /// Iterates over all live `(Index, &T)` pairs.
    pub fn iter(&self) -> impl Iterator<Item = (Index, &T)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| match entry {
                Entry::Occupied { value, generation } => Some((
                    Index {
                        slot: i as u32,
                        generation: *generation,
                    },
                    value,
                )),
                Entry::Vacant { .. } | Entry::Retired => None,
            })
    }

    /// Iterates over all live `(Index, &mut T)` pairs.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Index, &mut T)> {
        self.entries
            .iter_mut()
            .enumerate()
            .filter_map(|(i, entry)| match entry {
                Entry::Occupied { value, generation } => Some((
                    Index {
                        slot: i as u32,
                        generation: *generation,
                    },
                    value,
                )),
                Entry::Vacant { .. } | Entry::Retired => None,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_get_mutate_remove_lifecycle() {
        let mut arena = Arena::with_capacity(4);
        assert!(arena.is_empty());
        let idx = arena.insert(10_i32).unwrap();
        assert_eq!(arena.len(), 1);
        assert!(arena.contains(idx));
        assert_eq!(arena.get(idx), Some(&10));
        *arena.get_mut(idx).unwrap() = 42;
        assert_eq!(arena.get(idx), Some(&42));
        assert_eq!(arena.remove(idx), Some(42));
        assert!(!arena.contains(idx));
        assert_eq!(arena.len(), 0);
        assert_eq!(arena.remove(idx), None);
        assert_eq!(arena.get(idx), None);
    }

    #[test]
    fn stale_index_rejected_after_slot_reuse() {
        let mut arena = Arena::new();
        let old = arena.insert("first").unwrap();
        assert_eq!(arena.remove(old), Some("first"));
        let new = arena.insert("second").unwrap();
        assert_eq!(old.slot(), new.slot());
        assert_ne!(old.generation(), new.generation());
        assert_eq!(arena.get(old), None);
        assert_eq!(arena.get(new), Some(&"second"));
    }

    #[test]
    fn get2_mut_handles_distinct_aliased_and_stale() {
        let mut arena = Arena::new();
        let a = arena.insert(1_i32).unwrap();
        let b = arena.insert(2_i32).unwrap();

        assert!(arena.get2_mut(a, a).is_none());

        let (va, vb) = arena.get2_mut(a, b).unwrap();
        std::mem::swap(va, vb);
        assert_eq!(arena.get(a), Some(&2));
        assert_eq!(arena.get(b), Some(&1));

        let (vb2, va2) = arena.get2_mut(b, a).unwrap();
        *vb2 += 10;
        *va2 += 20;
        assert_eq!(arena.get(a), Some(&22));
        assert_eq!(arena.get(b), Some(&11));

        arena.remove(a);
        assert!(arena.get2_mut(a, b).is_none());
        assert!(arena.get2_mut(b, a).is_none());
    }

    #[test]
    fn slot_retires_at_max_generation() {
        let mut arena = Arena::new();
        arena.entries.push(Entry::Occupied {
            value: 99_u8,
            generation: u32::MAX,
        });
        arena.len = 1;
        let max_idx = Index {
            slot: 0,
            generation: u32::MAX,
        };
        assert_eq!(arena.remove(max_idx), Some(99));
        let next = arena.insert(123).unwrap();
        assert_eq!(next.slot(), 1);
        assert_eq!(arena.get(max_idx), None);
        assert_eq!(arena.get(next), Some(&123));
    }

    #[test]
    fn clear_invalidates_old_handles_and_allows_reuse() {
        let mut arena = Arena::new();
        let a = arena.insert(1).unwrap();
        let b = arena.insert(2).unwrap();
        arena.clear();
        assert!(arena.is_empty());
        assert_eq!(arena.get(a), None);
        assert_eq!(arena.get(b), None);
        let c = arena.insert(3).unwrap();
        assert_eq!(arena.get(c), Some(&3));
        assert_eq!(arena.get(a), None);
    }

    #[test]
    fn iter_and_iter_mut_skip_vacant_entries() {
        let mut arena = Arena::new();
        let a = arena.insert(1).unwrap();
        let b = arena.insert(2).unwrap();
        let c = arena.insert(3).unwrap();
        arena.remove(b);

        for (_, val) in arena.iter_mut() {
            *val *= 10;
        }
        let items: Vec<(Index, i32)> = arena.iter().map(|(i, v)| (i, *v)).collect();
        assert_eq!(items, vec![(a, 10), (c, 30)]);
    }
}
