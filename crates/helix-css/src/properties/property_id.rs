//! Typed CSS property identifiers and shorthand identifiers covering all Phase 4 foundational properties.

/// Longhand CSS property identifier.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PropertyId {
    /// `color` (inherited)
    Color,
    /// `background-color`
    BackgroundColor,
    /// `display`
    Display,
    /// `position`
    Position,
    /// `width`
    Width,
    /// `height`
    Height,
    /// `min-width`
    MinWidth,
    /// `max-width`
    MaxWidth,
    /// `min-height`
    MinHeight,
    /// `max-height`
    MaxHeight,
    /// `margin-top`
    MarginTop,
    /// `margin-right`
    MarginRight,
    /// `margin-bottom`
    MarginBottom,
    /// `margin-left`
    MarginLeft,
    /// `padding-top`
    PaddingTop,
    /// `padding-right`
    PaddingRight,
    /// `padding-bottom`
    PaddingBottom,
    /// `padding-left`
    PaddingLeft,
    /// `border-top-width`
    BorderTopWidth,
    /// `border-right-width`
    BorderRightWidth,
    /// `border-bottom-width`
    BorderBottomWidth,
    /// `border-left-width`
    BorderLeftWidth,
    /// `border-top-style`
    BorderTopStyle,
    /// `border-right-style`
    BorderRightStyle,
    /// `border-bottom-style`
    BorderBottomStyle,
    /// `border-left-style`
    BorderLeftStyle,
    /// `border-top-color`
    BorderTopColor,
    /// `border-right-color`
    BorderRightColor,
    /// `border-bottom-color`
    BorderBottomColor,
    /// `border-left-color`
    BorderLeftColor,
    /// `font-family` (inherited)
    FontFamily,
    /// `font-size` (inherited)
    FontSize,
    /// `font-weight` (inherited)
    FontWeight,
    /// `line-height` (inherited)
    LineHeight,
    /// `text-align` (inherited)
    TextAlign,
    /// `visibility` (inherited)
    Visibility,
    /// `opacity`
    Opacity,
    /// `overflow-x`
    OverflowX,
    /// `overflow-y`
    OverflowY,
    /// `box-sizing`
    BoxSizing,
    /// `white-space` (inherited)
    WhiteSpace,
    /// `flex-direction`
    FlexDirection,
    /// `flex-wrap`
    FlexWrap,
    /// `flex-grow`
    FlexGrow,
    /// `flex-shrink`
    FlexShrink,
    /// `flex-basis`
    FlexBasis,
    /// `order`
    Order,
    /// `justify-content`
    JustifyContent,
    /// `align-items`
    AlignItems,
    /// `align-self`
    AlignSelf,
    /// `align-content`
    AlignContent,
    /// `row-gap`
    RowGap,
    /// `column-gap`
    ColumnGap,
    /// `top`
    Top,
    /// `right`
    Right,
    /// `bottom`
    Bottom,
    /// `left`
    Left,
    /// `z-index`
    ZIndex,
    /// `vertical-align`
    VerticalAlign,
    /// `border-top-left-radius`
    BorderTopLeftRadius,
    /// `border-top-right-radius`
    BorderTopRightRadius,
    /// `border-bottom-right-radius`
    BorderBottomRightRadius,
    /// `border-bottom-left-radius`
    BorderBottomLeftRadius,
}

impl PropertyId {
    /// Looks up a longhand property by ASCII name (case-insensitive).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "color" => Some(Self::Color),
            "background-color" => Some(Self::BackgroundColor),
            "display" => Some(Self::Display),
            "position" => Some(Self::Position),
            "width" => Some(Self::Width),
            "height" => Some(Self::Height),
            "min-width" => Some(Self::MinWidth),
            "max-width" => Some(Self::MaxWidth),
            "min-height" => Some(Self::MinHeight),
            "max-height" => Some(Self::MaxHeight),
            "margin-top" => Some(Self::MarginTop),
            "margin-right" => Some(Self::MarginRight),
            "margin-bottom" => Some(Self::MarginBottom),
            "margin-left" => Some(Self::MarginLeft),
            "padding-top" => Some(Self::PaddingTop),
            "padding-right" => Some(Self::PaddingRight),
            "padding-bottom" => Some(Self::PaddingBottom),
            "padding-left" => Some(Self::PaddingLeft),
            "border-top-width" => Some(Self::BorderTopWidth),
            "border-right-width" => Some(Self::BorderRightWidth),
            "border-bottom-width" => Some(Self::BorderBottomWidth),
            "border-left-width" => Some(Self::BorderLeftWidth),
            "border-top-style" => Some(Self::BorderTopStyle),
            "border-right-style" => Some(Self::BorderRightStyle),
            "border-bottom-style" => Some(Self::BorderBottomStyle),
            "border-left-style" => Some(Self::BorderLeftStyle),
            "border-top-color" => Some(Self::BorderTopColor),
            "border-right-color" => Some(Self::BorderRightColor),
            "border-bottom-color" => Some(Self::BorderBottomColor),
            "border-left-color" => Some(Self::BorderLeftColor),
            "font-family" => Some(Self::FontFamily),
            "font-size" => Some(Self::FontSize),
            "font-weight" => Some(Self::FontWeight),
            "line-height" => Some(Self::LineHeight),
            "text-align" => Some(Self::TextAlign),
            "visibility" => Some(Self::Visibility),
            "opacity" => Some(Self::Opacity),
            "overflow-x" => Some(Self::OverflowX),
            "overflow-y" => Some(Self::OverflowY),
            "box-sizing" => Some(Self::BoxSizing),
            "white-space" => Some(Self::WhiteSpace),
            "flex-direction" => Some(Self::FlexDirection),
            "flex-wrap" => Some(Self::FlexWrap),
            "flex-grow" => Some(Self::FlexGrow),
            "flex-shrink" => Some(Self::FlexShrink),
            "flex-basis" => Some(Self::FlexBasis),
            "order" => Some(Self::Order),
            "justify-content" => Some(Self::JustifyContent),
            "align-items" => Some(Self::AlignItems),
            "align-self" => Some(Self::AlignSelf),
            "align-content" => Some(Self::AlignContent),
            "row-gap" => Some(Self::RowGap),
            "column-gap" => Some(Self::ColumnGap),
            "top" => Some(Self::Top),
            "right" => Some(Self::Right),
            "bottom" => Some(Self::Bottom),
            "left" => Some(Self::Left),
            "z-index" => Some(Self::ZIndex),
            "vertical-align" => Some(Self::VerticalAlign),
            "border-top-left-radius" => Some(Self::BorderTopLeftRadius),
            "border-top-right-radius" => Some(Self::BorderTopRightRadius),
            "border-bottom-right-radius" => Some(Self::BorderBottomRightRadius),
            "border-bottom-left-radius" => Some(Self::BorderBottomLeftRadius),
            _ => None,
        }
    }

    /// Returns the canonical lowercase CSS property name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::BackgroundColor => "background-color",
            Self::Display => "display",
            Self::Position => "position",
            Self::Width => "width",
            Self::Height => "height",
            Self::MinWidth => "min-width",
            Self::MaxWidth => "max-width",
            Self::MinHeight => "min-height",
            Self::MaxHeight => "max-height",
            Self::MarginTop => "margin-top",
            Self::MarginRight => "margin-right",
            Self::MarginBottom => "margin-bottom",
            Self::MarginLeft => "margin-left",
            Self::PaddingTop => "padding-top",
            Self::PaddingRight => "padding-right",
            Self::PaddingBottom => "padding-bottom",
            Self::PaddingLeft => "padding-left",
            Self::BorderTopWidth => "border-top-width",
            Self::BorderRightWidth => "border-right-width",
            Self::BorderBottomWidth => "border-bottom-width",
            Self::BorderLeftWidth => "border-left-width",
            Self::BorderTopStyle => "border-top-style",
            Self::BorderRightStyle => "border-right-style",
            Self::BorderBottomStyle => "border-bottom-style",
            Self::BorderLeftStyle => "border-left-style",
            Self::BorderTopColor => "border-top-color",
            Self::BorderRightColor => "border-right-color",
            Self::BorderBottomColor => "border-bottom-color",
            Self::BorderLeftColor => "border-left-color",
            Self::FontFamily => "font-family",
            Self::FontSize => "font-size",
            Self::FontWeight => "font-weight",
            Self::LineHeight => "line-height",
            Self::TextAlign => "text-align",
            Self::Visibility => "visibility",
            Self::Opacity => "opacity",
            Self::OverflowX => "overflow-x",
            Self::OverflowY => "overflow-y",
            Self::BoxSizing => "box-sizing",
            Self::WhiteSpace => "white-space",
            Self::FlexDirection => "flex-direction",
            Self::FlexWrap => "flex-wrap",
            Self::FlexGrow => "flex-grow",
            Self::FlexShrink => "flex-shrink",
            Self::FlexBasis => "flex-basis",
            Self::Order => "order",
            Self::JustifyContent => "justify-content",
            Self::AlignItems => "align-items",
            Self::AlignSelf => "align-self",
            Self::AlignContent => "align-content",
            Self::RowGap => "row-gap",
            Self::ColumnGap => "column-gap",
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::ZIndex => "z-index",
            Self::VerticalAlign => "vertical-align",
            Self::BorderTopLeftRadius => "border-top-left-radius",
            Self::BorderTopRightRadius => "border-top-right-radius",
            Self::BorderBottomRightRadius => "border-bottom-right-radius",
            Self::BorderBottomLeftRadius => "border-bottom-left-radius",
        }
    }

    /// Returns `true` if this property inherits by default per CSS specifications.
    pub const fn is_inherited(self) -> bool {
        matches!(
            self,
            Self::Color
                | Self::FontFamily
                | Self::FontSize
                | Self::FontWeight
                | Self::LineHeight
                | Self::TextAlign
                | Self::Visibility
                | Self::WhiteSpace
        )
    }
}

/// Shorthand CSS property identifier expanding to one or more [`PropertyId`] longhands.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShorthandId {
    /// `margin`
    Margin,
    /// `padding`
    Padding,
    /// `border`
    Border,
    /// `border-top`
    BorderTop,
    /// `border-right`
    BorderRight,
    /// `border-bottom`
    BorderBottom,
    /// `border-left`
    BorderLeft,
    /// `border-width`
    BorderWidth,
    /// `border-style`
    BorderStyle,
    /// `border-color`
    BorderColor,
    /// `overflow`
    Overflow,
    /// `background`
    Background,
    /// `flex`
    Flex,
    /// `flex-flow`
    FlexFlow,
    /// `gap`
    Gap,
    /// `inset`
    Inset,
    /// `border-radius`
    BorderRadius,
}

impl ShorthandId {
    /// Looks up a shorthand property by ASCII name (case-insensitive).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "margin" => Some(Self::Margin),
            "padding" => Some(Self::Padding),
            "border" => Some(Self::Border),
            "border-top" => Some(Self::BorderTop),
            "border-right" => Some(Self::BorderRight),
            "border-bottom" => Some(Self::BorderBottom),
            "border-left" => Some(Self::BorderLeft),
            "border-width" => Some(Self::BorderWidth),
            "border-style" => Some(Self::BorderStyle),
            "border-color" => Some(Self::BorderColor),
            "overflow" => Some(Self::Overflow),
            "background" => Some(Self::Background),
            "flex" => Some(Self::Flex),
            "flex-flow" => Some(Self::FlexFlow),
            "gap" => Some(Self::Gap),
            "inset" => Some(Self::Inset),
            "border-radius" => Some(Self::BorderRadius),
            _ => None,
        }
    }

    /// Returns the longhand [`PropertyId`]s expanded by this shorthand.
    pub fn longhands(self) -> &'static [PropertyId] {
        use PropertyId as P;
        match self {
            Self::Margin => &[P::MarginTop, P::MarginRight, P::MarginBottom, P::MarginLeft],
            Self::Padding => &[
                P::PaddingTop,
                P::PaddingRight,
                P::PaddingBottom,
                P::PaddingLeft,
            ],
            Self::Border => &[
                P::BorderTopWidth,
                P::BorderRightWidth,
                P::BorderBottomWidth,
                P::BorderLeftWidth,
                P::BorderTopStyle,
                P::BorderRightStyle,
                P::BorderBottomStyle,
                P::BorderLeftStyle,
                P::BorderTopColor,
                P::BorderRightColor,
                P::BorderBottomColor,
                P::BorderLeftColor,
            ],
            Self::BorderTop => &[P::BorderTopWidth, P::BorderTopStyle, P::BorderTopColor],
            Self::BorderRight => &[
                P::BorderRightWidth,
                P::BorderRightStyle,
                P::BorderRightColor,
            ],
            Self::BorderBottom => &[
                P::BorderBottomWidth,
                P::BorderBottomStyle,
                P::BorderBottomColor,
            ],
            Self::BorderLeft => &[P::BorderLeftWidth, P::BorderLeftStyle, P::BorderLeftColor],
            Self::BorderWidth => &[
                P::BorderTopWidth,
                P::BorderRightWidth,
                P::BorderBottomWidth,
                P::BorderLeftWidth,
            ],
            Self::BorderStyle => &[
                P::BorderTopStyle,
                P::BorderRightStyle,
                P::BorderBottomStyle,
                P::BorderLeftStyle,
            ],
            Self::BorderColor => &[
                P::BorderTopColor,
                P::BorderRightColor,
                P::BorderBottomColor,
                P::BorderLeftColor,
            ],
            Self::Overflow => &[P::OverflowX, P::OverflowY],
            Self::Background => &[P::BackgroundColor],
            Self::Flex => &[P::FlexGrow, P::FlexShrink, P::FlexBasis],
            Self::FlexFlow => &[P::FlexDirection, P::FlexWrap],
            Self::Gap => &[P::RowGap, P::ColumnGap],
            Self::Inset => &[P::Top, P::Right, P::Bottom, P::Left],
            Self::BorderRadius => &[
                P::BorderTopLeftRadius,
                P::BorderTopRightRadius,
                P::BorderBottomRightRadius,
                P::BorderBottomLeftRadius,
            ],
        }
    }
}
