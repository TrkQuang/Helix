//! Rare-data computed layout properties (Flexbox, insets, and `vertical-align`).

use helix_css::{AlignContent, AlignItems, AlignSelf, FlexDirection, FlexWrap, JustifyContent};

use crate::computed::length::{ComputedLengthPercentage, ComputedLengthPercentageAuto};

/// Computed `flex-basis` value.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum ComputedFlexBasis {
    /// `auto` (initial)
    #[default]
    Auto,
    /// `content`
    Content,
    /// Resolved pixel length.
    Px(f32),
    /// Percentage relative to flex container inner main size (`50%` = `50.0`).
    Percentage(f32),
}

/// Rare-data Flexbox style bundle allocated only when an element specifies any flex property.
#[derive(Clone, Debug, PartialEq)]
pub struct FlexStyle {
    /// `flex-direction` (initial: `Row`).
    pub direction: FlexDirection,
    /// `flex-wrap` (initial: `Nowrap`).
    pub wrap: FlexWrap,
    /// `flex-grow` (initial: `0.0`).
    pub grow: f32,
    /// `flex-shrink` (initial: `1.0`).
    pub shrink: f32,
    /// `flex-basis` (initial: `Auto`).
    pub basis: ComputedFlexBasis,
    /// `order` (initial: `0`).
    pub order: i32,
    /// `justify-content` (initial: `FlexStart`).
    pub justify_content: JustifyContent,
    /// `align-items` (initial: `Stretch`).
    pub align_items: AlignItems,
    /// `align-self` (initial: `Auto`).
    pub align_self: AlignSelf,
    /// `align-content` (initial: `Stretch`).
    pub align_content: AlignContent,
    /// `row-gap` (initial: `0px`).
    pub row_gap: ComputedLengthPercentage,
    /// `column-gap` (initial: `0px`).
    pub column_gap: ComputedLengthPercentage,
}

impl Default for FlexStyle {
    fn default() -> Self {
        Self {
            direction: FlexDirection::Row,
            wrap: FlexWrap::Nowrap,
            grow: 0.0,
            shrink: 1.0,
            basis: ComputedFlexBasis::Auto,
            order: 0,
            justify_content: JustifyContent::FlexStart,
            align_items: AlignItems::Stretch,
            align_self: AlignSelf::Auto,
            align_content: AlignContent::Stretch,
            row_gap: ComputedLengthPercentage::ZERO,
            column_gap: ComputedLengthPercentage::ZERO,
        }
    }
}

/// Default `auto` insets `[top, right, bottom, left]`.
pub const AUTO_INSETS: [ComputedLengthPercentageAuto; 4] = [ComputedLengthPercentageAuto::Auto; 4];

/// Default zero `border-radius` `[tl, tr, br, bl]` where each corner is `[horizontal, vertical]`.
pub const ZERO_BORDER_RADIUS: [[ComputedLengthPercentage; 2]; 4] =
    [[ComputedLengthPercentage::ZERO; 2]; 4];

/// Computed `vertical-align` value.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum ComputedVerticalAlign {
    /// `baseline` (initial)
    #[default]
    Baseline,
    /// `top`
    Top,
    /// `middle`
    Middle,
    /// `bottom`
    Bottom,
    /// `text-top`
    TextTop,
    /// `text-bottom`
    TextBottom,
    /// `sub`
    Sub,
    /// `super`
    Super,
    /// Pixel offset from baseline.
    Px(f32),
    /// Percentage offset relative to line-height (`50%` = `50.0`).
    Percentage(f32),
}
