//! Viewport metrics and computed length/size/edge structures.

use helix_css::{Length, LengthPercentage, LengthPercentageAuto, SizeValue};

/// Viewport dimensions used to resolve `vw`, `vh`, `vmin`, and `vmax` units.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Viewport {
    /// Viewport width in CSS pixels.
    pub width: f32,
    /// Viewport height in CSS pixels.
    pub height: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 720.0,
        }
    }
}

/// Computed `<length-percentage> | auto | none` box size value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ComputedSize {
    /// `auto`
    Auto,
    /// `none`
    None,
    /// Absolute length resolved to CSS pixels.
    Px(f32),
    /// Percentage (`50%` stores `50.0`).
    Percentage(f32),
}

impl ComputedSize {
    /// Resolves a specified [`SizeValue`] into a [`ComputedSize`].
    pub fn from_specified(
        val: SizeValue,
        elem_font_px: f32,
        root_font_px: f32,
        viewport: Viewport,
    ) -> Self {
        match val {
            SizeValue::Auto => Self::Auto,
            SizeValue::None => Self::None,
            SizeValue::LengthPercentage(LengthPercentage::Length(l)) => {
                Self::Px(l.to_px(elem_font_px, root_font_px, viewport.width, viewport.height))
            }
            SizeValue::LengthPercentage(LengthPercentage::Percentage(p)) => Self::Percentage(p),
        }
    }
}

/// Computed length/percentage/auto value used by margins.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ComputedLengthPercentageAuto {
    /// `auto`
    Auto,
    /// CSS pixels.
    Px(f32),
    /// Percentage (`50%` stores `50.0`).
    Percentage(f32),
}

impl ComputedLengthPercentageAuto {
    /// Resolves a specified [`LengthPercentageAuto`].
    pub fn from_specified(
        val: LengthPercentageAuto,
        elem_font_px: f32,
        root_font_px: f32,
        viewport: Viewport,
    ) -> Self {
        match val {
            LengthPercentageAuto::Auto => Self::Auto,
            LengthPercentageAuto::Length(l) => {
                Self::Px(l.to_px(elem_font_px, root_font_px, viewport.width, viewport.height))
            }
            LengthPercentageAuto::Percentage(p) => Self::Percentage(p),
        }
    }
}

/// Computed length/percentage value used by padding.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ComputedLengthPercentage {
    /// CSS pixels.
    Px(f32),
    /// Percentage (`50%` stores `50.0`).
    Percentage(f32),
}

impl ComputedLengthPercentage {
    /// Zero pixels.
    pub const ZERO: Self = Self::Px(0.0);

    /// Resolves a specified [`LengthPercentage`].
    pub fn from_specified(
        val: LengthPercentage,
        elem_font_px: f32,
        root_font_px: f32,
        viewport: Viewport,
    ) -> Self {
        match val {
            LengthPercentage::Length(l) => {
                Self::Px(l.to_px(elem_font_px, root_font_px, viewport.width, viewport.height))
            }
            LengthPercentage::Percentage(p) => Self::Percentage(p),
        }
    }
}

/// Computed `line-height` value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ComputedLineHeight {
    /// `normal`
    Normal,
    /// Unitless multiplier applied to computed `font-size`.
    Number(f32),
    /// Resolved CSS pixel height.
    Px(f32),
}

/// Helper converting a [`Length`] to CSS pixels.
pub fn resolve_length(
    len: Length,
    elem_font_px: f32,
    root_font_px: f32,
    viewport: Viewport,
) -> f32 {
    len.to_px(elem_font_px, root_font_px, viewport.width, viewport.height)
}
