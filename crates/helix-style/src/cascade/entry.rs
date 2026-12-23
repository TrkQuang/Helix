//! Cascade sorting key per W3C CSS Cascading and Inheritance Level 5 §6.1.

use std::cmp::Ordering;

use helix_css::Specificity;

use crate::cascade::layer::LayerId;
use crate::cascade::origin::{CascadeOrigin, Importance};

/// Total sort key for comparing two competing CSS declarations.
///
/// Higher [`CascadePriority`] always wins:
/// 1. Origin & importance bucket: `UaNormal < UserNormal < AuthorNormal < AuthorImportant < UserImportant < UaImportant`.
/// 2. Element-attached inline style flag (`style=""`).
/// 3. Cascade layer: ascending `layer_id` for normal (`0 < 1 < ... < UNLAYERED`),
///    **descending** for `!important` (`UNLAYERED < ... < 1 < 0`).
/// 4. Selector [`Specificity`].
/// 5. Source order (`source_order`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CascadePriority {
    /// Declaration origin.
    pub origin: CascadeOrigin,
    /// Normal vs `!important`.
    pub importance: Importance,
    /// Whether this came from an inline `style=""` attribute.
    pub is_inline: bool,
    /// Cascade layer rank (`LayerId::UNLAYERED` for unlayered styles).
    pub layer: LayerId,
    /// Selector specificity (`(0, 0, 0)` for inline styles).
    pub specificity: Specificity,
    /// Monotonic declaration order index.
    pub source_order: u32,
}

impl CascadePriority {
    const fn origin_importance_bucket(self) -> u8 {
        match (self.origin, self.importance) {
            (CascadeOrigin::UserAgent, Importance::Normal) => 0,
            (CascadeOrigin::User, Importance::Normal) => 1,
            (CascadeOrigin::Author, Importance::Normal) => 2,
            (CascadeOrigin::Author, Importance::Important) => 3,
            (CascadeOrigin::User, Importance::Important) => 4,
            (CascadeOrigin::UserAgent, Importance::Important) => 5,
        }
    }
}

impl Ord for CascadePriority {
    fn cmp(&self, other: &Self) -> Ordering {
        self.origin_importance_bucket()
            .cmp(&other.origin_importance_bucket())
            .then_with(|| self.is_inline.cmp(&other.is_inline))
            .then_with(|| match self.importance {
                Importance::Normal => self.layer.0.cmp(&other.layer.0),
                // Reversed layer order for !important: layered beats unlayered, earlier beats later.
                Importance::Important => other.layer.0.cmp(&self.layer.0),
            })
            .then_with(|| self.specificity.cmp(&other.specificity))
            .then_with(|| self.source_order.cmp(&other.source_order))
    }
}

impl PartialOrd for CascadePriority {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
