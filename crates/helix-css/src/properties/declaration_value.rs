//! Typed specified CSS property values for all Phase 4 foundational properties.

use crate::parser::ComponentValue;
use crate::properties::property_id::PropertyId;
use crate::values::{CssColor, CssWideKeyword, Length, LengthPercentage, LengthPercentageAuto};

/// CSS `display` value.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DisplayValue {
    /// `none`
    None,
    /// `block`
    Block,
    /// `inline`
    Inline,
    /// `inline-block`
    InlineBlock,
    /// `flex`
    Flex,
    /// `inline-flex`
    InlineFlex,
    /// `grid`
    Grid,
    /// `table`
    Table,
    /// `table-row`
    TableRow,
    /// `table-cell`
    TableCell,
    /// `list-item`
    ListItem,
}

/// CSS `position` value.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PositionValue {
    /// `static`
    Static,
    /// `relative`
    Relative,
    /// `absolute`
    Absolute,
    /// `fixed`
    Fixed,
    /// `sticky`
    Sticky,
}

/// CSS `width`/`height`/`min-*`/`max-*` specified value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum SizeValue {
    /// `auto`
    Auto,
    /// `none` (used by `max-width` / `max-height`)
    None,
    /// Concrete length or percentage.
    LengthPercentage(LengthPercentage),
}

/// CSS `border-*-width` specified value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum BorderWidthValue {
    /// `thin` (1px)
    Thin,
    /// `medium` (3px)
    Medium,
    /// `thick` (5px)
    Thick,
    /// Explicit length.
    Length(Length),
}

impl BorderWidthValue {
    /// Converts keyword widths to CSS pixel equivalents.
    pub fn as_length(self) -> Length {
        match self {
            Self::Thin => Length::px(1.0),
            Self::Medium => Length::px(3.0),
            Self::Thick => Length::px(5.0),
            Self::Length(l) => l,
        }
    }
}

/// CSS `border-*-style` value.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BorderStyleValue {
    /// `none`
    None,
    /// `hidden`
    Hidden,
    /// `dotted`
    Dotted,
    /// `dashed`
    Dashed,
    /// `solid`
    Solid,
    /// `double`
    Double,
    /// `groove`
    Groove,
    /// `ridge`
    Ridge,
    /// `inset`
    Inset,
    /// `outset`
    Outset,
}

/// CSS `font-size` specified value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FontSizeValue {
    /// Explicit length or percentage (relative to parent `font-size`).
    LengthPercentage(LengthPercentage),
    /// `xx-small`
    XxSmall,
    /// `x-small`
    XSmall,
    /// `small`
    Small,
    /// `medium`
    Medium,
    /// `large`
    Large,
    /// `x-large`
    XLarge,
    /// `xx-large`
    XxLarge,
    /// `smaller`
    Smaller,
    /// `larger`
    Larger,
}

/// CSS `font-weight` specified value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FontWeightValue {
    /// Numeric weight (`1.0..=1000.0`).
    Number(f32),
    /// `normal` (`400`)
    Normal,
    /// `bold` (`700`)
    Bold,
    /// `bolder`
    Bolder,
    /// `lighter`
    Lighter,
}

/// CSS `line-height` specified value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LineHeightValue {
    /// `normal`
    Normal,
    /// Unitless multiplier.
    Number(f32),
    /// Length or percentage.
    LengthPercentage(LengthPercentage),
}

/// CSS `text-align` value.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TextAlignValue {
    /// `start`
    Start,
    /// `end`
    End,
    /// `left`
    Left,
    /// `right`
    Right,
    /// `center`
    Center,
    /// `justify`
    Justify,
}

/// CSS `visibility` value.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VisibilityValue {
    /// `visible`
    Visible,
    /// `hidden`
    Hidden,
    /// `collapse`
    Collapse,
}

/// CSS `overflow-x` / `overflow-y` value.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverflowValue {
    /// `visible`
    Visible,
    /// `hidden`
    Hidden,
    /// `clip`
    Clip,
    /// `scroll`
    Scroll,
    /// `auto`
    Auto,
}

/// CSS `box-sizing` value.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BoxSizingValue {
    /// `content-box`
    ContentBox,
    /// `border-box`
    BorderBox,
}

/// CSS `white-space` value.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum WhiteSpaceValue {
    /// `normal`
    Normal,
    /// `pre`
    Pre,
    /// `nowrap`
    Nowrap,
    /// `pre-wrap`
    PreWrap,
    /// `pre-line`
    PreLine,
    /// `break-spaces`
    BreakSpaces,
}

/// Strongly-typed specified value for a longhand CSS property.
#[derive(Clone, Debug, PartialEq)]
pub enum SpecifiedValue {
    /// `<color>`
    Color(CssColor),
    /// `display`
    Display(DisplayValue),
    /// `position`
    Position(PositionValue),
    /// `width` / `height` / `min-*` / `max-*`
    Size(SizeValue),
    /// `margin-*`
    LengthPercentageAuto(LengthPercentageAuto),
    /// `padding-*`
    LengthPercentage(LengthPercentage),
    /// `border-*-width`
    BorderWidth(BorderWidthValue),
    /// `border-*-style`
    BorderStyle(BorderStyleValue),
    /// `font-family`
    FontFamily(Vec<String>),
    /// `font-size`
    FontSize(FontSizeValue),
    /// `font-weight`
    FontWeight(FontWeightValue),
    /// `line-height`
    LineHeight(LineHeightValue),
    /// `text-align`
    TextAlign(TextAlignValue),
    /// `visibility`
    Visibility(VisibilityValue),
    /// `opacity` (clamped `0.0..=1.0`)
    Opacity(f32),
    /// `overflow-x` / `overflow-y`
    Overflow(OverflowValue),
    /// `box-sizing`
    BoxSizing(BoxSizingValue),
    /// `white-space`
    WhiteSpace(WhiteSpaceValue),
    /// Generic non-negative/unitless number (`flex-grow`, `flex-shrink`).
    Number(f32),
    /// Generic integer (`order`).
    Integer(i32),
    /// `flex-direction`
    FlexDirection(crate::properties::layout_values::FlexDirection),
    /// `flex-wrap`
    FlexWrap(crate::properties::layout_values::FlexWrap),
    /// `flex-basis`
    FlexBasis(crate::properties::layout_values::FlexBasisValue),
    /// `justify-content`
    JustifyContent(crate::properties::layout_values::JustifyContent),
    /// `align-items`
    AlignItems(crate::properties::layout_values::AlignItems),
    /// `align-self`
    AlignSelf(crate::properties::layout_values::AlignSelf),
    /// `align-content`
    AlignContent(crate::properties::layout_values::AlignContent),
    /// `z-index`
    ZIndex(crate::properties::layout_values::ZIndexValue),
    /// `vertical-align`
    VerticalAlign(crate::properties::layout_values::VerticalAlignValue),
    /// `border-*-radius` corner (`horizontal`, `vertical`)
    BorderRadiusCorner(crate::properties::layout_values::BorderRadiusCorner),
}

/// Outcome of parsing a CSS declaration value before `var()` substitution.
#[derive(Clone, Debug, PartialEq)]
pub enum ParsedPropertyValue {
    /// A CSS-wide keyword (`initial`, `inherit`, `unset`, `revert`, `revert-layer`).
    Wide(CssWideKeyword),
    /// A parsed strongly-typed specified value.
    Specified(SpecifiedValue),
    /// Declaration contains `var()` and must be substituted at computed-value time.
    PendingSubstitution {
        /// Original longhand or shorthand name that held `var()`.
        original_property: String,
        /// Preserved raw component values.
        tokens: Vec<ComponentValue>,
    },
}

/// Returns `true` if `values` contains any `var(...)` function anywhere inside.
pub fn contains_var_reference(values: &[ComponentValue]) -> bool {
    values.iter().any(|cv| match cv {
        ComponentValue::Function {
            name, arguments, ..
        } => name.eq_ignore_ascii_case("var") || contains_var_reference(arguments),
        ComponentValue::SimpleBlock { values: inner, .. } => contains_var_reference(inner),
        ComponentValue::Token(_) => false,
    })
}

/// A parsed longhand entry emitted by expanding a CSS declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct ExpandedDeclaration {
    /// Target longhand property ID.
    pub id: PropertyId,
    /// Parsed or pending value.
    pub value: ParsedPropertyValue,
}
