//! CSS property registry: metadata, strict longhand parsers, and shorthand expansion.

use helix_core::Color;

use crate::parser::{trim_whitespace, ComponentValue};
use crate::properties::declaration_value::{
    contains_var_reference, BorderStyleValue, BorderWidthValue, BoxSizingValue, DisplayValue,
    ExpandedDeclaration, FontSizeValue, FontWeightValue, LineHeightValue, OverflowValue,
    ParsedPropertyValue, PositionValue, SizeValue, SpecifiedValue, TextAlignValue, VisibilityValue,
    WhiteSpaceValue,
};
use crate::properties::property_id::{PropertyId, ShorthandId};
use crate::tokenizer::{Token, TokenKind};
use crate::values::{
    parse_number, CssColor, CssWideKeyword, Length, LengthPercentage, LengthPercentageAuto,
};

/// Static metadata entry for a longhand CSS property.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PropertyMeta {
    /// Property identifier.
    pub id: PropertyId,
    /// Canonical lowercase name.
    pub name: &'static str,
    /// Whether the property inherits by default.
    pub inherited: bool,
}

/// Stateless registry for looking up property metadata, parsing longhands, and expanding shorthands.
#[derive(Copy, Clone, Debug, Default)]
pub struct PropertyRegistry;

impl PropertyRegistry {
    /// Returns metadata for a longhand property.
    pub const fn meta(id: PropertyId) -> PropertyMeta {
        PropertyMeta {
            id,
            name: id.name(),
            inherited: id.is_inherited(),
        }
    }

    /// Parses a declaration (`name`, `values`) into one or more longhand [`ExpandedDeclaration`]s.
    ///
    /// Returns `None` if `name` is unknown or `values` is invalid for the property grammar.
    pub fn parse_and_expand(
        name: &str,
        values: &[ComponentValue],
    ) -> Option<Vec<ExpandedDeclaration>> {
        let trimmed = trim_whitespace(values);
        if trimmed.is_empty() {
            return None;
        }
        if let Some(id) = PropertyId::from_name(name) {
            if contains_var_reference(trimmed) {
                return Some(vec![ExpandedDeclaration {
                    id,
                    value: ParsedPropertyValue::PendingSubstitution {
                        original_property: id.name().to_owned(),
                        tokens: trimmed.to_vec(),
                    },
                }]);
            }
            let val = parse_longhand(id, trimmed)?;
            return Some(vec![ExpandedDeclaration { id, value: val }]);
        }
        if let Some(sh) = ShorthandId::from_name(name) {
            if contains_var_reference(trimmed) {
                let expanded = sh
                    .longhands()
                    .iter()
                    .map(|&id| ExpandedDeclaration {
                        id,
                        value: ParsedPropertyValue::PendingSubstitution {
                            original_property: name.to_ascii_lowercase(),
                            tokens: trimmed.to_vec(),
                        },
                    })
                    .collect();
                return Some(expanded);
            }
            if let Some(wide) = CssWideKeyword::parse(trimmed) {
                return Some(
                    sh.longhands()
                        .iter()
                        .map(|&id| ExpandedDeclaration {
                            id,
                            value: ParsedPropertyValue::Wide(wide),
                        })
                        .collect(),
                );
            }
            return expand_shorthand(sh, trimmed);
        }
        None
    }

    /// Parses a single already-substituted longhand value (does NOT treat `var()` as pending).
    pub fn parse_longhand_value(
        id: PropertyId,
        values: &[ComponentValue],
    ) -> Option<ParsedPropertyValue> {
        let trimmed = trim_whitespace(values);
        if trimmed.is_empty() {
            return None;
        }
        parse_longhand(id, trimmed)
    }
}

fn non_ws(values: &[ComponentValue]) -> Vec<&ComponentValue> {
    values.iter().filter(|v| !v.is_whitespace()).collect()
}

fn as_ident_lower(cv: &ComponentValue) -> Option<String> {
    match cv {
        ComponentValue::Token(Token {
            kind: TokenKind::Ident(s),
            ..
        }) => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

#[allow(clippy::too_many_lines)]
fn parse_longhand(id: PropertyId, values: &[ComponentValue]) -> Option<ParsedPropertyValue> {
    if let Some(wide) = CssWideKeyword::parse(values) {
        return Some(ParsedPropertyValue::Wide(wide));
    }
    let parts = non_ws(values);
    let specified = match id {
        PropertyId::Color
        | PropertyId::BackgroundColor
        | PropertyId::BorderTopColor
        | PropertyId::BorderRightColor
        | PropertyId::BorderBottomColor
        | PropertyId::BorderLeftColor => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::Color(CssColor::parse(parts[0])?)
        }
        PropertyId::Display => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::Display(match as_ident_lower(parts[0])?.as_str() {
                "none" => DisplayValue::None,
                "block" => DisplayValue::Block,
                "inline" => DisplayValue::Inline,
                "inline-block" => DisplayValue::InlineBlock,
                "flex" => DisplayValue::Flex,
                "inline-flex" => DisplayValue::InlineFlex,
                "grid" => DisplayValue::Grid,
                "table" => DisplayValue::Table,
                "table-row" => DisplayValue::TableRow,
                "table-cell" => DisplayValue::TableCell,
                "list-item" => DisplayValue::ListItem,
                _ => return None,
            })
        }
        PropertyId::Position => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::Position(match as_ident_lower(parts[0])?.as_str() {
                "static" => PositionValue::Static,
                "relative" => PositionValue::Relative,
                "absolute" => PositionValue::Absolute,
                "fixed" => PositionValue::Fixed,
                "sticky" => PositionValue::Sticky,
                _ => return None,
            })
        }
        PropertyId::Width | PropertyId::Height | PropertyId::MinWidth | PropertyId::MinHeight => {
            if parts.len() != 1 {
                return None;
            }
            if as_ident_lower(parts[0]).as_deref() == Some("auto") {
                SpecifiedValue::Size(SizeValue::Auto)
            } else {
                SpecifiedValue::Size(SizeValue::LengthPercentage(LengthPercentage::parse(
                    parts[0],
                )?))
            }
        }
        PropertyId::MaxWidth | PropertyId::MaxHeight => {
            if parts.len() != 1 {
                return None;
            }
            if as_ident_lower(parts[0]).as_deref() == Some("none") {
                SpecifiedValue::Size(SizeValue::None)
            } else {
                SpecifiedValue::Size(SizeValue::LengthPercentage(LengthPercentage::parse(
                    parts[0],
                )?))
            }
        }
        PropertyId::MarginTop
        | PropertyId::MarginRight
        | PropertyId::MarginBottom
        | PropertyId::MarginLeft
        | PropertyId::Top
        | PropertyId::Right
        | PropertyId::Bottom
        | PropertyId::Left => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::LengthPercentageAuto(LengthPercentageAuto::parse(parts[0])?)
        }
        PropertyId::PaddingTop
        | PropertyId::PaddingRight
        | PropertyId::PaddingBottom
        | PropertyId::PaddingLeft => {
            if parts.len() != 1 {
                return None;
            }
            let lp = LengthPercentage::parse(parts[0])?;
            if is_negative_lp(lp) {
                return None;
            }
            SpecifiedValue::LengthPercentage(lp)
        }
        PropertyId::BorderTopWidth
        | PropertyId::BorderRightWidth
        | PropertyId::BorderBottomWidth
        | PropertyId::BorderLeftWidth => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::BorderWidth(parse_border_width(parts[0])?)
        }
        PropertyId::BorderTopStyle
        | PropertyId::BorderRightStyle
        | PropertyId::BorderBottomStyle
        | PropertyId::BorderLeftStyle => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::BorderStyle(parse_border_style(parts[0])?)
        }
        PropertyId::FontFamily => SpecifiedValue::FontFamily(parse_font_family(values)?),
        PropertyId::FontSize => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::FontSize(parse_font_size(parts[0])?)
        }
        PropertyId::FontWeight => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::FontWeight(parse_font_weight(parts[0])?)
        }
        PropertyId::LineHeight => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::LineHeight(parse_line_height(parts[0])?)
        }
        PropertyId::TextAlign => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::TextAlign(match as_ident_lower(parts[0])?.as_str() {
                "start" => TextAlignValue::Start,
                "end" => TextAlignValue::End,
                "left" => TextAlignValue::Left,
                "right" => TextAlignValue::Right,
                "center" => TextAlignValue::Center,
                "justify" => TextAlignValue::Justify,
                _ => return None,
            })
        }
        PropertyId::Visibility => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::Visibility(match as_ident_lower(parts[0])?.as_str() {
                "visible" => VisibilityValue::Visible,
                "hidden" => VisibilityValue::Hidden,
                "collapse" => VisibilityValue::Collapse,
                _ => return None,
            })
        }
        PropertyId::Opacity => {
            if parts.len() != 1 {
                return None;
            }
            let val = match parts[0] {
                ComponentValue::Token(Token {
                    kind: TokenKind::Percentage { value, .. },
                    ..
                }) if value.is_finite() => (*value / 100.0) as f32,
                other => parse_number(other)?,
            };
            SpecifiedValue::Opacity(val.clamp(0.0, 1.0))
        }
        PropertyId::OverflowX | PropertyId::OverflowY => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::Overflow(parse_overflow(parts[0])?)
        }
        PropertyId::BoxSizing => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::BoxSizing(match as_ident_lower(parts[0])?.as_str() {
                "content-box" => BoxSizingValue::ContentBox,
                "border-box" => BoxSizingValue::BorderBox,
                _ => return None,
            })
        }
        PropertyId::WhiteSpace => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::WhiteSpace(match as_ident_lower(parts[0])?.as_str() {
                "normal" => WhiteSpaceValue::Normal,
                "pre" => WhiteSpaceValue::Pre,
                "nowrap" => WhiteSpaceValue::Nowrap,
                "pre-wrap" => WhiteSpaceValue::PreWrap,
                "pre-line" => WhiteSpaceValue::PreLine,
                "break-spaces" => WhiteSpaceValue::BreakSpaces,
                _ => return None,
            })
        }
        PropertyId::FlexDirection => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::FlexDirection(crate::properties::layout_parse::parse_flex_direction(
                parts[0],
            )?)
        }
        PropertyId::FlexWrap => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::FlexWrap(crate::properties::layout_parse::parse_flex_wrap(parts[0])?)
        }
        PropertyId::FlexGrow | PropertyId::FlexShrink => {
            if parts.len() != 1 {
                return None;
            }
            let num = parse_number(parts[0])?;
            if num < 0.0 {
                return None;
            }
            SpecifiedValue::Number(num)
        }
        PropertyId::FlexBasis => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::FlexBasis(crate::properties::layout_parse::parse_flex_basis(parts[0])?)
        }
        PropertyId::Order => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::Integer(crate::properties::layout_parse::parse_integer(parts[0])?)
        }
        PropertyId::JustifyContent => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::JustifyContent(crate::properties::layout_parse::parse_justify_content(
                parts[0],
            )?)
        }
        PropertyId::AlignItems => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::AlignItems(crate::properties::layout_parse::parse_align_items(
                parts[0],
            )?)
        }
        PropertyId::AlignSelf => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::AlignSelf(crate::properties::layout_parse::parse_align_self(parts[0])?)
        }
        PropertyId::AlignContent => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::AlignContent(crate::properties::layout_parse::parse_align_content(
                parts[0],
            )?)
        }
        PropertyId::RowGap | PropertyId::ColumnGap => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::LengthPercentage(
                crate::properties::layout_parse::parse_non_negative_lp(parts[0])?,
            )
        }
        PropertyId::ZIndex => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::ZIndex(crate::properties::layout_parse::parse_z_index(parts[0])?)
        }
        PropertyId::VerticalAlign => {
            if parts.len() != 1 {
                return None;
            }
            SpecifiedValue::VerticalAlign(crate::properties::layout_parse::parse_vertical_align(
                parts[0],
            )?)
        }
        PropertyId::BorderTopLeftRadius
        | PropertyId::BorderTopRightRadius
        | PropertyId::BorderBottomRightRadius
        | PropertyId::BorderBottomLeftRadius => SpecifiedValue::BorderRadiusCorner(
            crate::properties::layout_parse::parse_border_radius_corner(&parts)?,
        ),
    };
    Some(ParsedPropertyValue::Specified(specified))
}

fn is_negative_lp(lp: LengthPercentage) -> bool {
    match lp {
        LengthPercentage::Length(l) => l.value < 0.0,
        LengthPercentage::Percentage(p) => p < 0.0,
    }
}

fn parse_border_width(cv: &ComponentValue) -> Option<BorderWidthValue> {
    if let Some(ident) = as_ident_lower(cv) {
        return match ident.as_str() {
            "thin" => Some(BorderWidthValue::Thin),
            "medium" => Some(BorderWidthValue::Medium),
            "thick" => Some(BorderWidthValue::Thick),
            _ => None,
        };
    }
    let len = Length::parse(cv)?;
    (len.value >= 0.0).then_some(BorderWidthValue::Length(len))
}

fn parse_border_style(cv: &ComponentValue) -> Option<BorderStyleValue> {
    match as_ident_lower(cv)?.as_str() {
        "none" => Some(BorderStyleValue::None),
        "hidden" => Some(BorderStyleValue::Hidden),
        "dotted" => Some(BorderStyleValue::Dotted),
        "dashed" => Some(BorderStyleValue::Dashed),
        "solid" => Some(BorderStyleValue::Solid),
        "double" => Some(BorderStyleValue::Double),
        "groove" => Some(BorderStyleValue::Groove),
        "ridge" => Some(BorderStyleValue::Ridge),
        "inset" => Some(BorderStyleValue::Inset),
        "outset" => Some(BorderStyleValue::Outset),
        _ => None,
    }
}

fn parse_font_family(values: &[ComponentValue]) -> Option<Vec<String>> {
    let mut families = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut saw_quoted = false;
    let flush = |current: &mut Vec<String>, saw_quoted: &mut bool, out: &mut Vec<String>| -> bool {
        if current.is_empty() {
            return false;
        }
        if *saw_quoted && current.len() > 1 {
            return false;
        }
        out.push(current.join(" "));
        current.clear();
        *saw_quoted = false;
        true
    };
    for cv in values {
        if cv.is_whitespace() {
            continue;
        }
        match cv {
            ComponentValue::Token(Token {
                kind: TokenKind::Comma,
                ..
            }) => {
                if !flush(&mut current, &mut saw_quoted, &mut families) {
                    return None;
                }
            }
            ComponentValue::Token(Token {
                kind: TokenKind::String(s),
                ..
            }) => {
                if !current.is_empty() {
                    return None;
                }
                saw_quoted = true;
                current.push(s.clone());
            }
            ComponentValue::Token(Token {
                kind: TokenKind::Ident(s),
                ..
            }) => {
                if saw_quoted {
                    return None;
                }
                current.push(s.clone());
            }
            _ => return None,
        }
    }
    if !flush(&mut current, &mut saw_quoted, &mut families) {
        return None;
    }
    (!families.is_empty()).then_some(families)
}

fn parse_font_size(cv: &ComponentValue) -> Option<FontSizeValue> {
    if let Some(ident) = as_ident_lower(cv) {
        return match ident.as_str() {
            "xx-small" => Some(FontSizeValue::XxSmall),
            "x-small" => Some(FontSizeValue::XSmall),
            "small" => Some(FontSizeValue::Small),
            "medium" => Some(FontSizeValue::Medium),
            "large" => Some(FontSizeValue::Large),
            "x-large" => Some(FontSizeValue::XLarge),
            "xx-large" => Some(FontSizeValue::XxLarge),
            "smaller" => Some(FontSizeValue::Smaller),
            "larger" => Some(FontSizeValue::Larger),
            _ => None,
        };
    }
    let lp = LengthPercentage::parse(cv)?;
    (!is_negative_lp(lp)).then_some(FontSizeValue::LengthPercentage(lp))
}

fn parse_font_weight(cv: &ComponentValue) -> Option<FontWeightValue> {
    if let Some(ident) = as_ident_lower(cv) {
        return match ident.as_str() {
            "normal" => Some(FontWeightValue::Normal),
            "bold" => Some(FontWeightValue::Bold),
            "bolder" => Some(FontWeightValue::Bolder),
            "lighter" => Some(FontWeightValue::Lighter),
            _ => None,
        };
    }
    let num = parse_number(cv)?;
    ((1.0..=1000.0).contains(&num)).then_some(FontWeightValue::Number(num))
}

fn parse_line_height(cv: &ComponentValue) -> Option<LineHeightValue> {
    if as_ident_lower(cv).as_deref() == Some("normal") {
        return Some(LineHeightValue::Normal);
    }
    if let Some(num) = parse_number(cv) {
        return (num >= 0.0).then_some(LineHeightValue::Number(num));
    }
    let lp = LengthPercentage::parse(cv)?;
    (!is_negative_lp(lp)).then_some(LineHeightValue::LengthPercentage(lp))
}

fn parse_overflow(cv: &ComponentValue) -> Option<OverflowValue> {
    match as_ident_lower(cv)?.as_str() {
        "visible" => Some(OverflowValue::Visible),
        "hidden" => Some(OverflowValue::Hidden),
        "clip" => Some(OverflowValue::Clip),
        "scroll" => Some(OverflowValue::Scroll),
        "auto" => Some(OverflowValue::Auto),
        _ => None,
    }
}

fn expand_four_sides<T: Clone>(
    parts: &[&ComponentValue],
    parse_one: impl Fn(&ComponentValue) -> Option<T>,
) -> Option<[T; 4]> {
    match parts {
        [all] => {
            let val = parse_one(all)?;
            Some([val.clone(), val.clone(), val.clone(), val])
        }
        [vert, horiz] => {
            let v_val = parse_one(vert)?;
            let h_val = parse_one(horiz)?;
            Some([v_val.clone(), h_val.clone(), v_val, h_val])
        }
        [top_cv, horiz_cv, bot_cv] => {
            let top = parse_one(top_cv)?;
            let horiz = parse_one(horiz_cv)?;
            let bottom = parse_one(bot_cv)?;
            Some([top, horiz.clone(), bottom, horiz])
        }
        [top_cv, right_cv, bot_cv, left_cv] => Some([
            parse_one(top_cv)?,
            parse_one(right_cv)?,
            parse_one(bot_cv)?,
            parse_one(left_cv)?,
        ]),
        _ => None,
    }
}

fn parse_border_triple(
    parts: &[&ComponentValue],
) -> Option<(BorderWidthValue, BorderStyleValue, CssColor)> {
    let mut width = None;
    let mut style = None;
    let mut color = None;
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    for &cv in parts {
        if width.is_none() {
            if let Some(w) = parse_border_width(cv) {
                width = Some(w);
                continue;
            }
        }
        if style.is_none() {
            if let Some(s) = parse_border_style(cv) {
                style = Some(s);
                continue;
            }
        }
        if color.is_none() {
            if let Some(c) = CssColor::parse(cv) {
                color = Some(c);
                continue;
            }
        }
        return None;
    }
    // Unspecified sub-properties in `border` shorthand reset to their initial values per CSS spec.
    Some((
        width.unwrap_or(BorderWidthValue::Medium),
        style.unwrap_or(BorderStyleValue::None),
        color.unwrap_or(CssColor::CurrentColor),
    ))
}

#[allow(clippy::too_many_lines)]
fn expand_shorthand(
    sh: ShorthandId,
    values: &[ComponentValue],
) -> Option<Vec<ExpandedDeclaration>> {
    use PropertyId as P;
    let parts = non_ws(values);
    let spec = |id: PropertyId, v: SpecifiedValue| ExpandedDeclaration {
        id,
        value: ParsedPropertyValue::Specified(v),
    };
    match sh {
        ShorthandId::Margin => {
            let [t, r, b, l] = expand_four_sides(&parts, LengthPercentageAuto::parse)?;
            Some(vec![
                spec(P::MarginTop, SpecifiedValue::LengthPercentageAuto(t)),
                spec(P::MarginRight, SpecifiedValue::LengthPercentageAuto(r)),
                spec(P::MarginBottom, SpecifiedValue::LengthPercentageAuto(b)),
                spec(P::MarginLeft, SpecifiedValue::LengthPercentageAuto(l)),
            ])
        }
        ShorthandId::Padding => {
            let [t, r, b, l] = expand_four_sides(&parts, |cv| {
                let lp = LengthPercentage::parse(cv)?;
                (!is_negative_lp(lp)).then_some(lp)
            })?;
            Some(vec![
                spec(P::PaddingTop, SpecifiedValue::LengthPercentage(t)),
                spec(P::PaddingRight, SpecifiedValue::LengthPercentage(r)),
                spec(P::PaddingBottom, SpecifiedValue::LengthPercentage(b)),
                spec(P::PaddingLeft, SpecifiedValue::LengthPercentage(l)),
            ])
        }
        ShorthandId::Border => {
            let (w, s, c) = parse_border_triple(&parts)?;
            Some(vec![
                spec(P::BorderTopWidth, SpecifiedValue::BorderWidth(w)),
                spec(P::BorderRightWidth, SpecifiedValue::BorderWidth(w)),
                spec(P::BorderBottomWidth, SpecifiedValue::BorderWidth(w)),
                spec(P::BorderLeftWidth, SpecifiedValue::BorderWidth(w)),
                spec(P::BorderTopStyle, SpecifiedValue::BorderStyle(s)),
                spec(P::BorderRightStyle, SpecifiedValue::BorderStyle(s)),
                spec(P::BorderBottomStyle, SpecifiedValue::BorderStyle(s)),
                spec(P::BorderLeftStyle, SpecifiedValue::BorderStyle(s)),
                spec(P::BorderTopColor, SpecifiedValue::Color(c)),
                spec(P::BorderRightColor, SpecifiedValue::Color(c)),
                spec(P::BorderBottomColor, SpecifiedValue::Color(c)),
                spec(P::BorderLeftColor, SpecifiedValue::Color(c)),
            ])
        }
        ShorthandId::BorderTop => {
            let (w, s, c) = parse_border_triple(&parts)?;
            Some(vec![
                spec(P::BorderTopWidth, SpecifiedValue::BorderWidth(w)),
                spec(P::BorderTopStyle, SpecifiedValue::BorderStyle(s)),
                spec(P::BorderTopColor, SpecifiedValue::Color(c)),
            ])
        }
        ShorthandId::BorderRight => {
            let (w, s, c) = parse_border_triple(&parts)?;
            Some(vec![
                spec(P::BorderRightWidth, SpecifiedValue::BorderWidth(w)),
                spec(P::BorderRightStyle, SpecifiedValue::BorderStyle(s)),
                spec(P::BorderRightColor, SpecifiedValue::Color(c)),
            ])
        }
        ShorthandId::BorderBottom => {
            let (w, s, c) = parse_border_triple(&parts)?;
            Some(vec![
                spec(P::BorderBottomWidth, SpecifiedValue::BorderWidth(w)),
                spec(P::BorderBottomStyle, SpecifiedValue::BorderStyle(s)),
                spec(P::BorderBottomColor, SpecifiedValue::Color(c)),
            ])
        }
        ShorthandId::BorderLeft => {
            let (w, s, c) = parse_border_triple(&parts)?;
            Some(vec![
                spec(P::BorderLeftWidth, SpecifiedValue::BorderWidth(w)),
                spec(P::BorderLeftStyle, SpecifiedValue::BorderStyle(s)),
                spec(P::BorderLeftColor, SpecifiedValue::Color(c)),
            ])
        }
        ShorthandId::BorderWidth => {
            let [t, r, b, l] = expand_four_sides(&parts, parse_border_width)?;
            Some(vec![
                spec(P::BorderTopWidth, SpecifiedValue::BorderWidth(t)),
                spec(P::BorderRightWidth, SpecifiedValue::BorderWidth(r)),
                spec(P::BorderBottomWidth, SpecifiedValue::BorderWidth(b)),
                spec(P::BorderLeftWidth, SpecifiedValue::BorderWidth(l)),
            ])
        }
        ShorthandId::BorderStyle => {
            let [t, r, b, l] = expand_four_sides(&parts, parse_border_style)?;
            Some(vec![
                spec(P::BorderTopStyle, SpecifiedValue::BorderStyle(t)),
                spec(P::BorderRightStyle, SpecifiedValue::BorderStyle(r)),
                spec(P::BorderBottomStyle, SpecifiedValue::BorderStyle(b)),
                spec(P::BorderLeftStyle, SpecifiedValue::BorderStyle(l)),
            ])
        }
        ShorthandId::BorderColor => {
            let [t, r, b, l] = expand_four_sides(&parts, CssColor::parse)?;
            Some(vec![
                spec(P::BorderTopColor, SpecifiedValue::Color(t)),
                spec(P::BorderRightColor, SpecifiedValue::Color(r)),
                spec(P::BorderBottomColor, SpecifiedValue::Color(b)),
                spec(P::BorderLeftColor, SpecifiedValue::Color(l)),
            ])
        }
        ShorthandId::Overflow => match parts.as_slice() {
            [a] => {
                let ov = parse_overflow(a)?;
                Some(vec![
                    spec(P::OverflowX, SpecifiedValue::Overflow(ov)),
                    spec(P::OverflowY, SpecifiedValue::Overflow(ov)),
                ])
            }
            [a, b] => Some(vec![
                spec(P::OverflowX, SpecifiedValue::Overflow(parse_overflow(a)?)),
                spec(P::OverflowY, SpecifiedValue::Overflow(parse_overflow(b)?)),
            ]),
            _ => None,
        },
        ShorthandId::Background => {
            // Supports `background: <color>` (and resets to transparent when invalid? No, reject invalid!).
            if parts.len() != 1 {
                return None;
            }
            let c = CssColor::parse(parts[0]).or_else(|| {
                if as_ident_lower(parts[0]).as_deref() == Some("none") {
                    Some(CssColor::Rgba(Color::TRANSPARENT))
                } else {
                    None
                }
            })?;
            Some(vec![spec(P::BackgroundColor, SpecifiedValue::Color(c))])
        }
        ShorthandId::Flex => crate::properties::layout_parse::expand_flex_shorthand(&parts),
        ShorthandId::FlexFlow => crate::properties::layout_parse::expand_flex_flow(&parts),
        ShorthandId::Gap => crate::properties::layout_parse::expand_gap(&parts),
        ShorthandId::Inset => crate::properties::layout_parse::expand_inset(&parts),
        ShorthandId::BorderRadius => crate::properties::layout_parse::expand_border_radius(&parts),
    }
}
