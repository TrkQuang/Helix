//! Split computed style storage (`Rc<InheritedStyle>` + `ResetStyle`).

use std::rc::Rc;

use helix_core::Color;
use helix_css::{
    BorderStyleValue, BoxSizingValue, DisplayValue, OverflowValue, PositionValue, TextAlignValue,
    VisibilityValue, WhiteSpaceValue,
};

use crate::computed::layout_props::{
    ComputedVerticalAlign, FlexStyle, AUTO_INSETS, ZERO_BORDER_RADIUS,
};
use crate::computed::length::{
    ComputedLengthPercentage, ComputedLengthPercentageAuto, ComputedLineHeight, ComputedSize,
};
use crate::variables::CustomPropertyMap;

/// Inherited CSS properties shared via `Rc` when an element leaves them unchanged.
#[derive(Clone, Debug, PartialEq)]
pub struct InheritedStyle {
    /// `color` (default: opaque black).
    pub color: Color,
    /// `font-family` (default: `["serif"]`).
    pub font_family: Vec<String>,
    /// Computed `font-size` in CSS pixels (default: `16.0`).
    pub font_size: f32,
    /// Computed `font-weight` (`100..=1000`, default: `400`).
    pub font_weight: u16,
    /// `line-height` (default: `Normal`).
    pub line_height: ComputedLineHeight,
    /// `text-align` (default: `Start`).
    pub text_align: TextAlignValue,
    /// `visibility` (default: `Visible`).
    pub visibility: VisibilityValue,
    /// `white-space` (default: `Normal`).
    pub white_space: WhiteSpaceValue,
    /// Inherited CSS custom property scope (`--*`).
    pub custom_properties: CustomPropertyMap,
}

impl Default for InheritedStyle {
    fn default() -> Self {
        Self {
            color: Color::BLACK,
            font_family: vec![String::from("serif")],
            font_size: 16.0,
            font_weight: 400,
            line_height: ComputedLineHeight::Normal,
            text_align: TextAlignValue::Start,
            visibility: VisibilityValue::Visible,
            white_space: WhiteSpaceValue::Normal,
            custom_properties: CustomPropertyMap::empty(),
        }
    }
}

/// Non-inherited (reset) CSS properties stored inline per element.
#[derive(Clone, Debug, PartialEq)]
pub struct ResetStyle {
    /// `display` (initial: `Inline`).
    pub display: DisplayValue,
    /// `position` (initial: `Static`).
    pub position: PositionValue,
    /// `width` (initial: `Auto`).
    pub width: ComputedSize,
    /// `height` (initial: `Auto`).
    pub height: ComputedSize,
    /// `min-width` (initial: `Auto`).
    pub min_width: ComputedSize,
    /// `max-width` (initial: `None`).
    pub max_width: ComputedSize,
    /// `min-height` (initial: `Auto`).
    pub min_height: ComputedSize,
    /// `max-height` (initial: `None`).
    pub max_height: ComputedSize,
    /// `margin-top`, `margin-right`, `margin-bottom`, `margin-left`.
    pub margin: [ComputedLengthPercentageAuto; 4],
    /// `padding-top`, `padding-right`, `padding-bottom`, `padding-left`.
    pub padding: [ComputedLengthPercentage; 4],
    /// `border-*-width` in CSS pixels (zeroed when style is `none`/`hidden`).
    pub border_width: [f32; 4],
    /// `border-*-style` (`top`, `right`, `bottom`, `left`).
    pub border_style: [BorderStyleValue; 4],
    /// `border-*-color` (`top`, `right`, `bottom`, `left`).
    pub border_color: [Color; 4],
    /// `background-color` (initial: `TRANSPARENT`).
    pub background_color: Color,
    /// `opacity` (`0.0..=1.0`, initial: `1.0`).
    pub opacity: f32,
    /// `overflow-x` (initial: `Visible`).
    pub overflow_x: OverflowValue,
    /// `overflow-y` (initial: `Visible`).
    pub overflow_y: OverflowValue,
    /// `box-sizing` (initial: `ContentBox`).
    pub box_sizing: BoxSizingValue,
    /// Rare-data Flexbox style properties (`None` when all defaults apply).
    pub flex: Option<Box<FlexStyle>>,
    /// Rare-data inset offsets `[top, right, bottom, left]` (`None` when all `auto`).
    pub insets: Option<Box<[ComputedLengthPercentageAuto; 4]>>,
    /// `z-index` (`None` represents `auto`).
    pub z_index: Option<i32>,
    /// `vertical-align` (initial: `Baseline`).
    pub vertical_align: ComputedVerticalAlign,
    /// Rare-data `border-radius` `[tl, tr, br, bl]` each `[horizontal, vertical]`.
    pub border_radius: Option<Box<[[ComputedLengthPercentage; 2]; 4]>>,
}

impl Default for ResetStyle {
    fn default() -> Self {
        Self {
            display: DisplayValue::Inline,
            position: PositionValue::Static,
            width: ComputedSize::Auto,
            height: ComputedSize::Auto,
            min_width: ComputedSize::Auto,
            max_width: ComputedSize::None,
            min_height: ComputedSize::Auto,
            max_height: ComputedSize::None,
            margin: [ComputedLengthPercentageAuto::Px(0.0); 4],
            padding: [ComputedLengthPercentage::ZERO; 4],
            border_width: [0.0; 4],
            border_style: [BorderStyleValue::None; 4],
            border_color: [Color::BLACK; 4],
            background_color: Color::TRANSPARENT,
            opacity: 1.0,
            overflow_x: OverflowValue::Visible,
            overflow_y: OverflowValue::Visible,
            box_sizing: BoxSizingValue::ContentBox,
            flex: None,
            insets: None,
            z_index: None,
            vertical_align: ComputedVerticalAlign::Baseline,
            border_radius: None,
        }
    }
}

/// Complete computed style for a DOM element.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    /// Shareable inherited properties (`Rc::clone` from parent when unchanged).
    pub inherited: Rc<InheritedStyle>,
    /// Element-local non-inherited properties.
    pub reset: ResetStyle,
}

impl ComputedStyle {
    /// Returns the root initial computed style.
    pub fn initial() -> Self {
        Self {
            inherited: Rc::new(InheritedStyle::default()),
            reset: ResetStyle::default(),
        }
    }

    /// Returns computed foreground `color`.
    pub fn color(&self) -> Color {
        self.inherited.color
    }

    /// Returns computed `background-color`.
    pub fn background_color(&self) -> Color {
        self.reset.background_color
    }

    /// Returns computed `display`.
    pub fn display(&self) -> DisplayValue {
        self.reset.display
    }

    /// Returns computed `position`.
    pub fn position(&self) -> PositionValue {
        self.reset.position
    }

    /// Returns computed `font-size` in CSS pixels.
    pub fn font_size(&self) -> f32 {
        self.inherited.font_size
    }

    /// Returns computed `font-weight` (`100..=1000`).
    pub fn font_weight(&self) -> u16 {
        self.inherited.font_weight
    }

    /// Returns computed `opacity`.
    pub fn opacity(&self) -> f32 {
        self.reset.opacity
    }

    /// Looks up a resolved custom property (`--*`) on this element.
    pub fn custom_property(&self, name: &str) -> Option<&crate::variables::CustomPropertyValue> {
        self.inherited.custom_properties.get(name)
    }

    /// Returns computed `flex-direction` (default `Row`).
    pub fn flex_direction(&self) -> helix_css::FlexDirection {
        self.reset
            .flex
            .as_ref()
            .map_or_else(Default::default, |f| f.direction)
    }

    /// Returns computed `flex-wrap` (default `Nowrap`).
    pub fn flex_wrap(&self) -> helix_css::FlexWrap {
        self.reset
            .flex
            .as_ref()
            .map_or_else(Default::default, |f| f.wrap)
    }

    /// Returns computed `flex-grow` (default `0.0`).
    pub fn flex_grow(&self) -> f32 {
        self.reset.flex.as_ref().map_or(0.0, |f| f.grow)
    }

    /// Returns computed `flex-shrink` (default `1.0`).
    pub fn flex_shrink(&self) -> f32 {
        self.reset.flex.as_ref().map_or(1.0, |f| f.shrink)
    }

    /// Returns computed `flex-basis` (default `Auto`).
    pub fn flex_basis(&self) -> crate::computed::ComputedFlexBasis {
        self.reset
            .flex
            .as_ref()
            .map_or_else(Default::default, |f| f.basis)
    }

    /// Returns computed `order` (default `0`).
    pub fn order(&self) -> i32 {
        self.reset.flex.as_ref().map_or(0, |f| f.order)
    }

    /// Returns computed `justify-content` (default `FlexStart`).
    pub fn justify_content(&self) -> helix_css::JustifyContent {
        self.reset
            .flex
            .as_ref()
            .map_or_else(Default::default, |f| f.justify_content)
    }

    /// Returns computed `align-items` (default `Stretch`).
    pub fn align_items(&self) -> helix_css::AlignItems {
        self.reset
            .flex
            .as_ref()
            .map_or_else(Default::default, |f| f.align_items)
    }

    /// Returns computed `align-self` (default `Auto`).
    pub fn align_self(&self) -> helix_css::AlignSelf {
        self.reset
            .flex
            .as_ref()
            .map_or_else(Default::default, |f| f.align_self)
    }

    /// Returns computed `align-content` (default `Stretch`).
    pub fn align_content(&self) -> helix_css::AlignContent {
        self.reset
            .flex
            .as_ref()
            .map_or_else(Default::default, |f| f.align_content)
    }

    /// Returns computed `row-gap` (default `0px`).
    pub fn row_gap(&self) -> crate::computed::ComputedLengthPercentage {
        self.reset
            .flex
            .as_ref()
            .map_or(crate::computed::ComputedLengthPercentage::ZERO, |f| {
                f.row_gap
            })
    }

    /// Returns computed `column-gap` (default `0px`).
    pub fn column_gap(&self) -> crate::computed::ComputedLengthPercentage {
        self.reset
            .flex
            .as_ref()
            .map_or(crate::computed::ComputedLengthPercentage::ZERO, |f| {
                f.column_gap
            })
    }

    /// Returns computed insets `[top, right, bottom, left]` (default all `Auto`).
    pub fn insets(&self) -> &[ComputedLengthPercentageAuto; 4] {
        self.reset.insets.as_deref().unwrap_or(&AUTO_INSETS)
    }

    /// Returns computed `z-index` (`None` means `auto`).
    pub fn z_index(&self) -> Option<i32> {
        self.reset.z_index
    }

    /// Returns computed `vertical-align`.
    pub fn vertical_align(&self) -> ComputedVerticalAlign {
        self.reset.vertical_align
    }

    /// Returns computed `border-radius` `[tl, tr, br, bl]` (`[horizontal, vertical]`).
    pub fn border_radius(&self) -> &[[ComputedLengthPercentage; 2]; 4] {
        self.reset
            .border_radius
            .as_deref()
            .unwrap_or(&ZERO_BORDER_RADIUS)
    }
}
