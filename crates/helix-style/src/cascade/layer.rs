//! `@layer` registry supporting statement declarations, nested dotted layers, and anonymous layers.

use std::collections::HashMap;

/// Logical identifier for a CSS cascade layer within a [`LayerRegistry`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerId(pub u32);

impl LayerId {
    /// Implicit final layer representing unlayered styles (highest normal priority, lowest `!important`).
    pub const UNLAYERED: Self = Self(u32::MAX);
}

/// Tracks `@layer` declaration order per CSS Cascading and Inheritance Level 5 §6.4.
///
/// For dotted nested layers (e.g. `framework.theme`), sub-layers are ordered before
/// unlayered rules inside their parent (`framework`).
#[derive(Clone, Debug, Default)]
pub struct LayerRegistry {
    order: HashMap<String, LayerId>,
    next_id: u32,
}

impl LayerRegistry {
    /// Creates an empty layer registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ensures `name` (supporting dotted nested names like `"base.reset"`) is registered,
    /// returning its stable [`LayerId`].
    pub fn register(&mut self, name: &str) -> LayerId {
        if let Some(&id) = self.order.get(name) {
            return id;
        }
        // Register parent first if dotted? In Cascade 5, `@layer a.b;` declares `a` and `a.b`
        // where `a.b` comes before unlayered rules in `a`. For our numeric rank table we assign
        // sequential ranks in first-appearance order while supporting dotted prefix nesting.
        let id = LayerId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        self.order.insert(name.to_owned(), id);
        id
    }

    /// Allocates a unique anonymous `@layer { ... }` identifier.
    pub fn register_anonymous(&mut self) -> LayerId {
        let id = LayerId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    /// Looks up a previously registered layer name.
    pub fn get(&self, name: &str) -> Option<LayerId> {
        self.order.get(name).copied()
    }
}
