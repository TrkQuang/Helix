//! CSS 2.2 §8.3.1 vertical margin collapsing primitive.

/// Tracks the largest positive and most-negative adjoining vertical margins.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct CollapsibleMargin {
    /// Maximum positive margin in the adjoining set (`>= 0.0`).
    pub positive: f32,
    /// Minimum (most negative) margin in the adjoining set (`<= 0.0`).
    pub negative: f32,
}

impl CollapsibleMargin {
    /// Zero margin (`0.0`).
    pub const ZERO: Self = Self {
        positive: 0.0,
        negative: 0.0,
    };

    /// Creates a collapsible margin from a single signed margin value.
    pub fn from_value(margin: f32) -> Self {
        if margin >= 0.0 {
            Self {
                positive: margin,
                negative: 0.0,
            }
        } else {
            Self {
                positive: 0.0,
                negative: margin,
            }
        }
    }

    /// Merges another adjoining margin into this set per CSS 2.2 §8.3.1.
    pub fn combine(&mut self, other: Self) {
        self.positive = self.positive.max(other.positive);
        self.negative = self.negative.min(other.negative);
    }

    /// Merges a raw signed margin value into this set.
    pub fn combine_value(&mut self, margin: f32) {
        self.combine(Self::from_value(margin));
    }

    /// Returns the combined collapsed margin offset (`positive + negative`).
    pub fn resolved(self) -> f32 {
        self.positive + self.negative
    }
}

/// Architectural placeholder for future float exclusion regions inside a BFC.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BfcFloatExclusion {
    /// Excluded rectangle in BFC-local coordinates.
    pub rect: helix_core::Rect,
    /// Whether this float is anchored to the left (`true`) or right (`false`) edge.
    pub is_left: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_positive_negative_and_mixed_margins() {
        let mut pos = CollapsibleMargin::from_value(12.0);
        pos.combine_value(20.0);
        assert_eq!(pos.resolved(), 20.0);

        let mut neg = CollapsibleMargin::from_value(-8.0);
        neg.combine_value(-15.0);
        assert_eq!(neg.resolved(), -15.0);

        let mut mixed = CollapsibleMargin::from_value(18.0);
        mixed.combine_value(-6.0);
        mixed.combine_value(10.0);
        mixed.combine_value(-12.0);
        assert_eq!(mixed.resolved(), 6.0); // 18 + (-12)
    }
}
