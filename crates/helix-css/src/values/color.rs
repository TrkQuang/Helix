//! CSS Color Module Level 4 parser (`#hex`, named colors, `transparent`, `currentcolor`,
//! legacy comma and modern space+slash `rgb()`/`rgba()`/`hsl()`/`hsla()`).

use helix_core::Color;

use crate::parser::ComponentValue;
use crate::tokenizer::{Token, TokenKind};
use crate::values::named_colors::lookup_named_color;

/// A specified CSS `<color>` value.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CssColor {
    /// Concrete 8-bit sRGBA color.
    Rgba(Color),
    /// Dynamic `currentcolor` keyword resolved against the element's computed `color`.
    CurrentColor,
}

impl CssColor {
    /// Resolves this color given the element's computed `color`.
    pub const fn resolve(self, current_color: Color) -> Color {
        match self {
            Self::Rgba(c) => c,
            Self::CurrentColor => current_color,
        }
    }

    /// Parses a CSS `<color>` from a single [`ComponentValue`].
    pub fn parse(cv: &ComponentValue) -> Option<Self> {
        match cv {
            ComponentValue::Token(Token {
                kind: TokenKind::Hash { value, .. },
                ..
            }) => Color::from_hex(&format!("#{value}")).ok().map(Self::Rgba),
            ComponentValue::Token(Token {
                kind: TokenKind::Ident(ident),
                ..
            }) => {
                if ident.eq_ignore_ascii_case("transparent") {
                    Some(Self::Rgba(Color::TRANSPARENT))
                } else if ident.eq_ignore_ascii_case("currentcolor") {
                    Some(Self::CurrentColor)
                } else {
                    lookup_named_color(ident).map(Self::Rgba)
                }
            }
            ComponentValue::Function {
                name, arguments, ..
            } => match name.to_ascii_lowercase().as_str() {
                "rgb" | "rgba" => parse_rgb(arguments).map(Self::Rgba),
                "hsl" | "hsla" => parse_hsl(arguments).map(Self::Rgba),
                _ => None,
            },
            _ => None,
        }
    }
}

fn parse_rgb(args: &[ComponentValue]) -> Option<Color> {
    let parts: Vec<&ComponentValue> = args.iter().filter(|v| !v.is_whitespace()).collect();
    if parts.is_empty() {
        return None;
    }
    let has_comma = parts.iter().any(|cv| {
        matches!(
            cv,
            ComponentValue::Token(Token {
                kind: TokenKind::Comma,
                ..
            })
        )
    });
    if has_comma {
        // Legacy comma syntax: rgb(r, g, b [, a])
        let vals = split_commas(&parts)?;
        if vals.len() != 3 && vals.len() != 4 {
            return None;
        }
        let r = parse_rgb_channel(vals[0])?;
        let g = parse_rgb_channel(vals[1])?;
        let b = parse_rgb_channel(vals[2])?;
        let a = if vals.len() == 4 {
            parse_alpha(vals[3])?
        } else {
            255
        };
        Some(Color::rgba(r, g, b, a))
    } else {
        // Modern space syntax: rgb(r g b [/ a])
        if parts.len() != 3 && parts.len() != 5 {
            return None;
        }
        let r = parse_rgb_channel(parts[0])?;
        let g = parse_rgb_channel(parts[1])?;
        let b = parse_rgb_channel(parts[2])?;
        let a = if parts.len() == 5 {
            if !matches!(
                parts[3],
                ComponentValue::Token(Token {
                    kind: TokenKind::Delim('/'),
                    ..
                })
            ) {
                return None;
            }
            parse_alpha(parts[4])?
        } else {
            255
        };
        Some(Color::rgba(r, g, b, a))
    }
}

fn parse_hsl(args: &[ComponentValue]) -> Option<Color> {
    let parts: Vec<&ComponentValue> = args.iter().filter(|v| !v.is_whitespace()).collect();
    if parts.is_empty() {
        return None;
    }
    let has_comma = parts.iter().any(|cv| {
        matches!(
            cv,
            ComponentValue::Token(Token {
                kind: TokenKind::Comma,
                ..
            })
        )
    });
    let (h_cv, s_cv, l_cv, a_cv) = if has_comma {
        let vals = split_commas(&parts)?;
        if vals.len() != 3 && vals.len() != 4 {
            return None;
        }
        (vals[0], vals[1], vals[2], vals.get(3).copied())
    } else {
        if parts.len() != 3 && parts.len() != 5 {
            return None;
        }
        let a = if parts.len() == 5 {
            if !matches!(
                parts[3],
                ComponentValue::Token(Token {
                    kind: TokenKind::Delim('/'),
                    ..
                })
            ) {
                return None;
            }
            Some(parts[4])
        } else {
            None
        };
        (parts[0], parts[1], parts[2], a)
    };
    let h = parse_angle_deg(h_cv)?;
    let s = parse_percentage_unit(s_cv)?.clamp(0.0, 1.0);
    let l = parse_percentage_unit(l_cv)?.clamp(0.0, 1.0);
    let a = match a_cv {
        Some(cv) => parse_alpha(cv)?,
        None => 255,
    };
    Some(hsl_to_rgba(h, s, l, a))
}

fn split_commas<'a>(parts: &[&'a ComponentValue]) -> Option<Vec<&'a ComponentValue>> {
    let mut out = Vec::new();
    let mut i = 0_usize;
    while i < parts.len() {
        if matches!(
            parts[i],
            ComponentValue::Token(Token {
                kind: TokenKind::Comma,
                ..
            })
        ) {
            return None;
        }
        out.push(parts[i]);
        i += 1;
        if i < parts.len() {
            if !matches!(
                parts[i],
                ComponentValue::Token(Token {
                    kind: TokenKind::Comma,
                    ..
                })
            ) {
                return None;
            }
            i += 1;
            if i == parts.len() {
                return None;
            }
        }
    }
    Some(out)
}

#[allow(clippy::cast_sign_loss)]
fn parse_rgb_channel(cv: &ComponentValue) -> Option<u8> {
    match cv {
        ComponentValue::Token(Token {
            kind: TokenKind::Number { value, .. },
            ..
        }) if value.is_finite() => Some(value.clamp(0.0, 255.0).round() as u8),
        ComponentValue::Token(Token {
            kind: TokenKind::Percentage { value, .. },
            ..
        }) if value.is_finite() => Some(((value.clamp(0.0, 100.0) / 100.0) * 255.0).round() as u8),
        _ => None,
    }
}

#[allow(clippy::cast_sign_loss)]
fn parse_alpha(cv: &ComponentValue) -> Option<u8> {
    match cv {
        ComponentValue::Token(Token {
            kind: TokenKind::Number { value, .. },
            ..
        }) if value.is_finite() => Some((value.clamp(0.0, 1.0) * 255.0).round() as u8),
        ComponentValue::Token(Token {
            kind: TokenKind::Percentage { value, .. },
            ..
        }) if value.is_finite() => Some(((value.clamp(0.0, 100.0) / 100.0) * 255.0).round() as u8),
        _ => None,
    }
}

fn parse_percentage_unit(cv: &ComponentValue) -> Option<f64> {
    match cv {
        ComponentValue::Token(Token {
            kind: TokenKind::Percentage { value, .. },
            ..
        }) if value.is_finite() => Some(*value / 100.0),
        _ => None,
    }
}

fn parse_angle_deg(cv: &ComponentValue) -> Option<f64> {
    match cv {
        ComponentValue::Token(Token {
            kind: TokenKind::Number { value, .. },
            ..
        }) if value.is_finite() => Some(*value),
        ComponentValue::Token(Token {
            kind: TokenKind::Dimension { value, unit, .. },
            ..
        }) if value.is_finite() => match unit.to_ascii_lowercase().as_str() {
            "deg" => Some(*value),
            "rad" => Some(value.to_degrees()),
            "grad" => Some(*value * 0.9),
            "turn" => Some(*value * 360.0),
            _ => None,
        },
        _ => None,
    }
}

/// W3C CSS Color Module Level 4 §7.1 `hslToRgb`.
#[allow(clippy::cast_sign_loss)]
fn hsl_to_rgba(hue_deg: f64, sat: f64, light: f64, alpha: u8) -> Color {
    let hue = hue_deg.rem_euclid(360.0);
    let sample = |offset: f64| {
        let sector = (offset + hue / 30.0) % 12.0;
        let coeff = sat * light.min(1.0 - light);
        let channel = light - coeff * (sector - 3.0).min(9.0 - sector).clamp(-1.0, 1.0);
        (channel.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Color::rgba(sample(0.0), sample(8.0), sample(4.0), alpha)
}
