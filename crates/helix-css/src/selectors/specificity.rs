//! Selectors Level 4 specificity triad `(id, class, type)`.

/// CSS selector specificity per W3C Selectors Level 4 §16.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Specificity {
    /// Column A: ID selectors (and max inside `:is`/`:not`/`:has`).
    pub id: u32,
    /// Column B: class selectors, attribute selectors, and pseudo-classes.
    pub class: u32,
    /// Column C: type selectors and pseudo-elements.
    pub type_count: u32,
}

impl Specificity {
    /// Zero specificity `(0, 0, 0)`.
    pub const ZERO: Self = Self::new(0, 0, 0);
    /// Single ID selector `(1, 0, 0)`.
    pub const ID: Self = Self::new(1, 0, 0);
    /// Single class/attribute/pseudo-class selector `(0, 1, 0)`.
    pub const CLASS: Self = Self::new(0, 1, 0);
    /// Single type/pseudo-element selector `(0, 0, 1)`.
    pub const TYPE: Self = Self::new(0, 0, 1);

    /// Constructs a specificity triad.
    pub const fn new(id: u32, class: u32, type_count: u32) -> Self {
        Self {
            id,
            class,
            type_count,
        }
    }

    /// Adds two specificities component-wise using saturating arithmetic.
    #[must_use]
    pub const fn add(self, other: Self) -> Self {
        Self {
            id: self.id.saturating_add(other.id),
            class: self.class.saturating_add(other.class),
            type_count: self.type_count.saturating_add(other.type_count),
        }
    }
}
