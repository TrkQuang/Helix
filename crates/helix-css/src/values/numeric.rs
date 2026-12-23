//! CSS Values and Units Level 4 numeric, length, and percentage types.

use crate::parser::ComponentValue;
use crate::tokenizer::{Token, TokenKind};

/// Supported CSS length units.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LengthUnit {
    /// CSS pixels (`px`).
    Px,
    /// Element font size (`em`).
    Em,
    /// Root element font size (`rem`).
    Rem,
    /// Points (`pt`, `1pt = 96/72 px`).
    Pt,
    /// Centimeters (`cm`, `1cm = 96/2.54 px`).
    Cm,
    /// Millimeters (`mm`).
    Mm,
    /// Inches (`in`, `1in = 96 px`).
    In,
    /// Viewport width percentage (`vw`).
    Vw,
    /// Viewport height percentage (`vh`).
    Vh,
    /// Smaller of viewport width/height (`vmin`).
    Vmin,
    /// Larger of viewport width/height (`vmax`).
    Vmax,
}

impl LengthUnit {
    /// Parses a unit identifier ASCII case-insensitively.
    pub fn from_name(unit: &str) -> Option<Self> {
        match unit.to_ascii_lowercase().as_str() {
            "px" => Some(Self::Px),
            "em" => Some(Self::Em),
            "rem" => Some(Self::Rem),
            "pt" => Some(Self::Pt),
            "cm" => Some(Self::Cm),
            "mm" => Some(Self::Mm),
            "in" => Some(Self::In),
            "vw" => Some(Self::Vw),
            "vh" => Some(Self::Vh),
            "vmin" => Some(Self::Vmin),
            "vmax" => Some(Self::Vmax),
            _ => None,
        }
    }
}

/// A CSS `<length>` value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Length {
    /// Numeric magnitude.
    pub value: f32,
    /// Length unit.
    pub unit: LengthUnit,
}

impl Length {
    /// Zero pixels (`0px`).
    pub const ZERO: Self = Self {
        value: 0.0,
        unit: LengthUnit::Px,
    };

    /// Creates a pixel length.
    pub const fn px(value: f32) -> Self {
        Self {
            value,
            unit: LengthUnit::Px,
        }
    }

    /// Parses a `<length>` from a single component value (accepting unitless `0`).
    pub fn parse(cv: &ComponentValue) -> Option<Self> {
        match cv {
            ComponentValue::Token(Token {
                kind: TokenKind::Dimension { value, unit, .. },
                ..
            }) if value.is_finite() => Some(Self {
                value: *value as f32,
                unit: LengthUnit::from_name(unit)?,
            }),
            ComponentValue::Token(Token {
                kind: TokenKind::Number { value, .. },
                ..
            }) if *value == 0.0 => Some(Self::ZERO),
            _ => None,
        }
    }

    /// Resolves this length into CSS pixels given font and viewport metrics.
    pub fn to_px(self, elem_font_px: f32, root_font_px: f32, vw: f32, vh: f32) -> f32 {
        match self.unit {
            LengthUnit::Px => self.value,
            LengthUnit::Em => self.value * elem_font_px,
            LengthUnit::Rem => self.value * root_font_px,
            LengthUnit::Pt => self.value * (96.0 / 72.0),
            LengthUnit::Cm => self.value * (96.0 / 2.54),
            LengthUnit::Mm => self.value * (96.0 / 25.4),
            LengthUnit::In => self.value * 96.0,
            LengthUnit::Vw => self.value * (vw / 100.0),
            LengthUnit::Vh => self.value * (vh / 100.0),
            LengthUnit::Vmin => self.value * (vw.min(vh) / 100.0),
            LengthUnit::Vmax => self.value * (vw.max(vh) / 100.0),
        }
    }
}

/// A CSS `<length-percentage>` value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LengthPercentage {
    /// Fixed or relative length.
    Length(Length),
    /// Percentage (`50%` stores `50.0`).
    Percentage(f32),
}

impl LengthPercentage {
    /// Parses a `<length-percentage>` from a single component value.
    pub fn parse(cv: &ComponentValue) -> Option<Self> {
        if let Some(len) = Length::parse(cv) {
            return Some(Self::Length(len));
        }
        match cv {
            ComponentValue::Token(Token {
                kind: TokenKind::Percentage { value, .. },
                ..
            }) if value.is_finite() => Some(Self::Percentage(*value as f32)),
            _ => None,
        }
    }
}

/// A CSS `<length-percentage> | auto` value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LengthPercentageAuto {
    /// `auto`
    Auto,
    /// Concrete length.
    Length(Length),
    /// Percentage (`50%` stores `50.0`).
    Percentage(f32),
}

impl LengthPercentageAuto {
    /// Parses `<length-percentage> | auto` from a single component value.
    pub fn parse(cv: &ComponentValue) -> Option<Self> {
        if let ComponentValue::Token(Token {
            kind: TokenKind::Ident(ident),
            ..
        }) = cv
        {
            if ident.eq_ignore_ascii_case("auto") {
                return Some(Self::Auto);
            }
            return None;
        }
        match LengthPercentage::parse(cv)? {
            LengthPercentage::Length(l) => Some(Self::Length(l)),
            LengthPercentage::Percentage(p) => Some(Self::Percentage(p)),
        }
    }
}

/// Parses a finite `<number>` token.
pub fn parse_number(cv: &ComponentValue) -> Option<f32> {
    match cv {
        ComponentValue::Token(Token {
            kind: TokenKind::Number { value, .. },
            ..
        }) if value.is_finite() => Some(*value as f32),
        _ => None,
    }
}
