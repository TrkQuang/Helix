//! 8-bit sRGBA color type and hex parsing.

use crate::error::HelixError;

/// An 8-bit per channel sRGBA color.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red channel (`0..=255`).
    pub r: u8,
    /// Green channel (`0..=255`).
    pub g: u8,
    /// Blue channel (`0..=255`).
    pub b: u8,
    /// Alpha channel (`0 = transparent`, `255 = opaque`).
    pub a: u8,
}

impl Color {
    /// Fully transparent black.
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);
    /// Opaque black.
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    /// Opaque white.
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    /// Constructs an sRGBA color.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Constructs an opaque sRGB color.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Parses a CSS-style hex color (`#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA`).
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::InvalidColor`] for missing `#`, unsupported lengths, or
    /// non-hex characters (including multi-byte UTF-8 input).
    pub fn from_hex(input: &str) -> Result<Self, HelixError> {
        let invalid = || HelixError::InvalidColor {
            input: input.to_owned(),
        };
        let bytes = input.as_bytes();
        let Some((&b'#', hex)) = bytes.split_first() else {
            return Err(invalid());
        };
        match hex.len() {
            3 => Ok(Self::rgb(
                parse_hex_nibble_dup(hex[0]).ok_or_else(invalid)?,
                parse_hex_nibble_dup(hex[1]).ok_or_else(invalid)?,
                parse_hex_nibble_dup(hex[2]).ok_or_else(invalid)?,
            )),
            4 => Ok(Self::rgba(
                parse_hex_nibble_dup(hex[0]).ok_or_else(invalid)?,
                parse_hex_nibble_dup(hex[1]).ok_or_else(invalid)?,
                parse_hex_nibble_dup(hex[2]).ok_or_else(invalid)?,
                parse_hex_nibble_dup(hex[3]).ok_or_else(invalid)?,
            )),
            6 => Ok(Self::rgb(
                parse_hex_pair(hex[0], hex[1]).ok_or_else(invalid)?,
                parse_hex_pair(hex[2], hex[3]).ok_or_else(invalid)?,
                parse_hex_pair(hex[4], hex[5]).ok_or_else(invalid)?,
            )),
            8 => Ok(Self::rgba(
                parse_hex_pair(hex[0], hex[1]).ok_or_else(invalid)?,
                parse_hex_pair(hex[2], hex[3]).ok_or_else(invalid)?,
                parse_hex_pair(hex[4], hex[5]).ok_or_else(invalid)?,
                parse_hex_pair(hex[6], hex[7]).ok_or_else(invalid)?,
            )),
            _ => Err(invalid()),
        }
    }

    /// Converts channels to normalized floating-point values in `0.0..=1.0`.
    pub fn to_f32_rgba(self) -> [f32; 4] {
        [
            f32::from(self.r) / 255.0,
            f32::from(self.g) / 255.0,
            f32::from(self.b) / 255.0,
            f32::from(self.a) / 255.0,
        ]
    }

    /// Returns `true` if the alpha channel is `0`.
    pub const fn is_transparent(self) -> bool {
        self.a == 0
    }

    /// Returns `true` if the alpha channel is `255`.
    pub const fn is_opaque(self) -> bool {
        self.a == 255
    }
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_hex_nibble_dup(byte: u8) -> Option<u8> {
    let n = hex_nibble(byte)?;
    Some((n << 4) | n)
}

fn parse_hex_pair(hi: u8, lo: u8) -> Option<u8> {
    let h = hex_nibble(hi)?;
    let l = hex_nibble(lo)?;
    Some((h << 4) | l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_valid_hex_forms() {
        assert_eq!(
            Color::from_hex("#f0a").unwrap(),
            Color::rgb(0xff, 0x00, 0xaa)
        );
        assert_eq!(
            Color::from_hex("#f0a8").unwrap(),
            Color::rgba(0xff, 0x00, 0xaa, 0x88)
        );
        assert_eq!(
            Color::from_hex("#FF00AA").unwrap(),
            Color::rgb(0xff, 0x00, 0xaa)
        );
        assert_eq!(
            Color::from_hex("#FF00AA80").unwrap(),
            Color::rgba(0xff, 0x00, 0xaa, 0x80)
        );
    }

    #[test]
    fn rejects_invalid_and_multibyte_inputs_without_panicking() {
        for bad in [
            "",
            "FF00AA",
            "#12",
            "#12345",
            "#1234567",
            "#GGGGGG",
            "#😀😀😀",
        ] {
            assert_eq!(
                Color::from_hex(bad),
                Err(HelixError::InvalidColor {
                    input: bad.to_owned(),
                })
            );
        }
    }

    #[test]
    fn opacity_helpers_and_float_conversion() {
        assert!(Color::TRANSPARENT.is_transparent());
        assert!(!Color::TRANSPARENT.is_opaque());
        assert!(Color::WHITE.is_opaque());
        assert_eq!(Color::WHITE.to_f32_rgba(), [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(Color::TRANSPARENT.to_f32_rgba(), [0.0, 0.0, 0.0, 0.0]);
    }
}
