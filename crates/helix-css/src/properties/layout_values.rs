//! Flexbox, positioning, and inline vertical-alignment CSS value enums.

use crate::properties::declaration_value::SizeValue;
use crate::values::LengthPercentage;

/// CSS `flex-direction` value.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FlexDirection {
    /// `row` (initial)
    #[default]
    Row,
    /// `row-reverse`
    RowReverse,
    /// `column`
    Column,
    /// `column-reverse`
    ColumnReverse,
}

impl FlexDirection {
    /// Returns `true` when the main axis is horizontal.
    pub const fn is_row(self) -> bool {
        matches!(self, Self::Row | Self::RowReverse)
    }

    /// Returns `true` when the main axis runs in reverse order.
    pub const fn is_reverse(self) -> bool {
        matches!(self, Self::RowReverse | Self::ColumnReverse)
    }
}

/// CSS `flex-wrap` value.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FlexWrap {
    /// `nowrap` (initial)
    #[default]
    Nowrap,
    /// `wrap`
    Wrap,
    /// `wrap-reverse`
    WrapReverse,
}

/// CSS `justify-content` value.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum JustifyContent {
    /// `flex-start` (initial)
    #[default]
    FlexStart,
    /// `flex-end`
    FlexEnd,
    /// `center`
    Center,
    /// `space-between`
    SpaceBetween,
    /// `space-around`
    SpaceAround,
    /// `space-evenly`
    SpaceEvenly,
    /// `start`
    Start,
    /// `end`
    End,
}

/// CSS `align-items` value.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlignItems {
    /// `stretch` (initial)
    #[default]
    Stretch,
    /// `flex-start`
    FlexStart,
    /// `flex-end`
    FlexEnd,
    /// `center`
    Center,
    /// `baseline`
    Baseline,
    /// `start`
    Start,
    /// `end`
    End,
}

/// CSS `align-self` value.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlignSelf {
    /// `auto` (initial — inherits parent container's `align-items`)
    #[default]
    Auto,
    /// `stretch`
    Stretch,
    /// `flex-start`
    FlexStart,
    /// `flex-end`
    FlexEnd,
    /// `center`
    Center,
    /// `baseline`
    Baseline,
    /// `start`
    Start,
    /// `end`
    End,
}

/// CSS `align-content` value.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlignContent {
    /// `normal` / `stretch` (initial)
    #[default]
    Stretch,
    /// `flex-start`
    FlexStart,
    /// `flex-end`
    FlexEnd,
    /// `center`
    Center,
    /// `space-between`
    SpaceBetween,
    /// `space-around`
    SpaceAround,
    /// `space-evenly`
    SpaceEvenly,
}

/// CSS `z-index` specified value.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ZIndexValue {
    /// `auto` (initial)
    #[default]
    Auto,
    /// Integer stack level.
    Integer(i32),
}

/// CSS `vertical-align` specified value.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum VerticalAlignValue {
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
    /// Explicit length or percentage offset relative to line-height.
    LengthPercentage(LengthPercentage),
}

/// CSS `flex-basis` specified value (includes `content` keyword).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FlexBasisValue {
    /// `content`
    Content,
    /// `auto`, `none` (treated as invalid), or definite `<length-percentage>`.
    Size(SizeValue),
}

impl Default for FlexBasisValue {
    fn default() -> Self {
        Self::Size(SizeValue::Auto)
    }
}

/// CSS `border-*-radius` corner specification (`horizontal`, `vertical`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BorderRadiusCorner {
    /// Horizontal corner radius (`>= 0`).
    pub horizontal: LengthPercentage,
    /// Vertical corner radius (`>= 0`).
    pub vertical: LengthPercentage,
}
