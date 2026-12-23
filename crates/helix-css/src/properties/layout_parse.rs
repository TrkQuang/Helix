//! Parsers for Phase 5 Flexbox, Positioning, and `vertical-align` longhands & shorthands.

use crate::parser::ComponentValue;
use crate::properties::declaration_value::{
    ExpandedDeclaration, ParsedPropertyValue, SizeValue, SpecifiedValue,
};
use crate::properties::layout_values::{
    AlignContent, AlignItems, AlignSelf, BorderRadiusCorner, FlexBasisValue, FlexDirection,
    FlexWrap, JustifyContent, VerticalAlignValue, ZIndexValue,
};
use crate::properties::property_id::PropertyId;
use crate::tokenizer::{Token, TokenKind};
use crate::values::{parse_number, Length, LengthPercentage, LengthPercentageAuto};

fn ident_lower(cv: &ComponentValue) -> Option<String> {
    match cv {
        ComponentValue::Token(Token {
            kind: TokenKind::Ident(s),
            ..
        }) => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

pub(crate) fn parse_flex_direction(cv: &ComponentValue) -> Option<FlexDirection> {
    match ident_lower(cv)?.as_str() {
        "row" => Some(FlexDirection::Row),
        "row-reverse" => Some(FlexDirection::RowReverse),
        "column" => Some(FlexDirection::Column),
        "column-reverse" => Some(FlexDirection::ColumnReverse),
        _ => None,
    }
}

pub(crate) fn parse_flex_wrap(cv: &ComponentValue) -> Option<FlexWrap> {
    match ident_lower(cv)?.as_str() {
        "nowrap" => Some(FlexWrap::Nowrap),
        "wrap" => Some(FlexWrap::Wrap),
        "wrap-reverse" => Some(FlexWrap::WrapReverse),
        _ => None,
    }
}

pub(crate) fn parse_flex_basis(cv: &ComponentValue) -> Option<FlexBasisValue> {
    if let Some(id) = ident_lower(cv) {
        return match id.as_str() {
            "auto" => Some(FlexBasisValue::Size(SizeValue::Auto)),
            "content" => Some(FlexBasisValue::Content),
            _ => None,
        };
    }
    let lp = LengthPercentage::parse(cv)?;
    let neg = match lp {
        LengthPercentage::Length(l) => l.value < 0.0,
        LengthPercentage::Percentage(p) => p < 0.0,
    };
    (!neg).then_some(FlexBasisValue::Size(SizeValue::LengthPercentage(lp)))
}

pub(crate) fn parse_justify_content(cv: &ComponentValue) -> Option<JustifyContent> {
    match ident_lower(cv)?.as_str() {
        "flex-start" => Some(JustifyContent::FlexStart),
        "flex-end" => Some(JustifyContent::FlexEnd),
        "center" => Some(JustifyContent::Center),
        "space-between" => Some(JustifyContent::SpaceBetween),
        "space-around" => Some(JustifyContent::SpaceAround),
        "space-evenly" => Some(JustifyContent::SpaceEvenly),
        "start" => Some(JustifyContent::Start),
        "end" => Some(JustifyContent::End),
        _ => None,
    }
}

pub(crate) fn parse_align_items(cv: &ComponentValue) -> Option<AlignItems> {
    match ident_lower(cv)?.as_str() {
        "stretch" => Some(AlignItems::Stretch),
        "flex-start" => Some(AlignItems::FlexStart),
        "flex-end" => Some(AlignItems::FlexEnd),
        "center" => Some(AlignItems::Center),
        "baseline" => Some(AlignItems::Baseline),
        "start" => Some(AlignItems::Start),
        "end" => Some(AlignItems::End),
        _ => None,
    }
}

pub(crate) fn parse_align_self(cv: &ComponentValue) -> Option<AlignSelf> {
    match ident_lower(cv)?.as_str() {
        "auto" => Some(AlignSelf::Auto),
        "stretch" => Some(AlignSelf::Stretch),
        "flex-start" => Some(AlignSelf::FlexStart),
        "flex-end" => Some(AlignSelf::FlexEnd),
        "center" => Some(AlignSelf::Center),
        "baseline" => Some(AlignSelf::Baseline),
        "start" => Some(AlignSelf::Start),
        "end" => Some(AlignSelf::End),
        _ => None,
    }
}

pub(crate) fn parse_align_content(cv: &ComponentValue) -> Option<AlignContent> {
    match ident_lower(cv)?.as_str() {
        "normal" | "stretch" => Some(AlignContent::Stretch),
        "flex-start" | "start" => Some(AlignContent::FlexStart),
        "flex-end" | "end" => Some(AlignContent::FlexEnd),
        "center" => Some(AlignContent::Center),
        "space-between" => Some(AlignContent::SpaceBetween),
        "space-around" => Some(AlignContent::SpaceAround),
        "space-evenly" => Some(AlignContent::SpaceEvenly),
        _ => None,
    }
}

pub(crate) fn parse_integer(cv: &ComponentValue) -> Option<i32> {
    match cv {
        ComponentValue::Token(Token {
            kind: TokenKind::Number {
                int_value: Some(v), ..
            },
            ..
        }) => i32::try_from(*v).ok(),
        _ => None,
    }
}

pub(crate) fn parse_z_index(cv: &ComponentValue) -> Option<ZIndexValue> {
    if ident_lower(cv).as_deref() == Some("auto") {
        return Some(ZIndexValue::Auto);
    }
    parse_integer(cv).map(ZIndexValue::Integer)
}

pub(crate) fn parse_vertical_align(cv: &ComponentValue) -> Option<VerticalAlignValue> {
    if let Some(id) = ident_lower(cv) {
        return match id.as_str() {
            "baseline" => Some(VerticalAlignValue::Baseline),
            "top" => Some(VerticalAlignValue::Top),
            "middle" => Some(VerticalAlignValue::Middle),
            "bottom" => Some(VerticalAlignValue::Bottom),
            "text-top" => Some(VerticalAlignValue::TextTop),
            "text-bottom" => Some(VerticalAlignValue::TextBottom),
            "sub" => Some(VerticalAlignValue::Sub),
            "super" => Some(VerticalAlignValue::Super),
            _ => None,
        };
    }
    LengthPercentage::parse(cv).map(VerticalAlignValue::LengthPercentage)
}

pub(crate) fn parse_non_negative_lp(cv: &ComponentValue) -> Option<LengthPercentage> {
    let lp = LengthPercentage::parse(cv)?;
    let neg = match lp {
        LengthPercentage::Length(l) => l.value < 0.0,
        LengthPercentage::Percentage(p) => p < 0.0,
    };
    (!neg).then_some(lp)
}

pub(crate) fn expand_flex_shorthand(parts: &[&ComponentValue]) -> Option<Vec<ExpandedDeclaration>> {
    let mk = |grow: f32, shrink: f32, basis: FlexBasisValue| {
        vec![
            ExpandedDeclaration {
                id: PropertyId::FlexGrow,
                value: ParsedPropertyValue::Specified(SpecifiedValue::Number(grow)),
            },
            ExpandedDeclaration {
                id: PropertyId::FlexShrink,
                value: ParsedPropertyValue::Specified(SpecifiedValue::Number(shrink)),
            },
            ExpandedDeclaration {
                id: PropertyId::FlexBasis,
                value: ParsedPropertyValue::Specified(SpecifiedValue::FlexBasis(basis)),
            },
        ]
    };

    if parts.len() == 1 {
        if let Some(kw) = ident_lower(parts[0]) {
            return match kw.as_str() {
                "none" => Some(mk(0.0, 0.0, FlexBasisValue::Size(SizeValue::Auto))),
                "auto" => Some(mk(1.0, 1.0, FlexBasisValue::Size(SizeValue::Auto))),
                _ => {
                    let basis = parse_flex_basis(parts[0])?;
                    Some(mk(1.0, 1.0, basis))
                }
            };
        }
        if let Some(grow) = parse_number(parts[0]) {
            return (grow >= 0.0).then(|| {
                mk(
                    grow,
                    1.0,
                    FlexBasisValue::Size(SizeValue::LengthPercentage(LengthPercentage::Length(
                        Length::ZERO,
                    ))),
                )
            });
        }
        let basis = parse_flex_basis(parts[0])?;
        return Some(mk(1.0, 1.0, basis));
    }

    let mut grow = None;
    let mut shrink = None;
    let mut basis = None;
    let mut i = 0_usize;
    while i < parts.len() {
        if grow.is_none() {
            if let Some(num) = parse_number(parts[i]) {
                if num < 0.0 {
                    return None;
                }
                grow = Some(num);
                i += 1;
                if i < parts.len() {
                    if let Some(sh) = parse_number(parts[i]) {
                        if sh < 0.0 {
                            return None;
                        }
                        shrink = Some(sh);
                        i += 1;
                    }
                }
                continue;
            }
        }
        if basis.is_none() {
            if let Some(b) = parse_flex_basis(parts[i]) {
                basis = Some(b);
                i += 1;
                continue;
            }
        }
        return None;
    }
    Some(mk(
        grow.unwrap_or(1.0),
        shrink.unwrap_or(1.0),
        basis.unwrap_or(FlexBasisValue::Size(SizeValue::LengthPercentage(
            LengthPercentage::Length(Length::ZERO),
        ))),
    ))
}

pub(crate) fn expand_flex_flow(parts: &[&ComponentValue]) -> Option<Vec<ExpandedDeclaration>> {
    if parts.is_empty() || parts.len() > 2 {
        return None;
    }
    let mut dir = None;
    let mut wrap = None;
    for &cv in parts {
        if dir.is_none() {
            if let Some(d) = parse_flex_direction(cv) {
                dir = Some(d);
                continue;
            }
        }
        if wrap.is_none() {
            if let Some(w) = parse_flex_wrap(cv) {
                wrap = Some(w);
                continue;
            }
        }
        return None;
    }
    Some(vec![
        ExpandedDeclaration {
            id: PropertyId::FlexDirection,
            value: ParsedPropertyValue::Specified(SpecifiedValue::FlexDirection(
                dir.unwrap_or_default(),
            )),
        },
        ExpandedDeclaration {
            id: PropertyId::FlexWrap,
            value: ParsedPropertyValue::Specified(SpecifiedValue::FlexWrap(
                wrap.unwrap_or_default(),
            )),
        },
    ])
}

pub(crate) fn expand_gap(parts: &[&ComponentValue]) -> Option<Vec<ExpandedDeclaration>> {
    let (row, col) = match parts {
        [single] => {
            let v = parse_non_negative_lp(single)?;
            (v, v)
        }
        [r, c] => (parse_non_negative_lp(r)?, parse_non_negative_lp(c)?),
        _ => return None,
    };
    Some(vec![
        ExpandedDeclaration {
            id: PropertyId::RowGap,
            value: ParsedPropertyValue::Specified(SpecifiedValue::LengthPercentage(row)),
        },
        ExpandedDeclaration {
            id: PropertyId::ColumnGap,
            value: ParsedPropertyValue::Specified(SpecifiedValue::LengthPercentage(col)),
        },
    ])
}

pub(crate) fn expand_inset(parts: &[&ComponentValue]) -> Option<Vec<ExpandedDeclaration>> {
    let [t, r, b, l] = match parts {
        [a] => {
            let v = LengthPercentageAuto::parse(a)?;
            [v, v, v, v]
        }
        [v_cv, h_cv] => {
            let v = LengthPercentageAuto::parse(v_cv)?;
            let h = LengthPercentageAuto::parse(h_cv)?;
            [v, h, v, h]
        }
        [t_cv, h_cv, b_cv] => {
            let t = LengthPercentageAuto::parse(t_cv)?;
            let h = LengthPercentageAuto::parse(h_cv)?;
            let b = LengthPercentageAuto::parse(b_cv)?;
            [t, h, b, h]
        }
        [t_cv, r_cv, b_cv, l_cv] => [
            LengthPercentageAuto::parse(t_cv)?,
            LengthPercentageAuto::parse(r_cv)?,
            LengthPercentageAuto::parse(b_cv)?,
            LengthPercentageAuto::parse(l_cv)?,
        ],
        _ => return None,
    };
    Some(vec![
        ExpandedDeclaration {
            id: PropertyId::Top,
            value: ParsedPropertyValue::Specified(SpecifiedValue::LengthPercentageAuto(t)),
        },
        ExpandedDeclaration {
            id: PropertyId::Right,
            value: ParsedPropertyValue::Specified(SpecifiedValue::LengthPercentageAuto(r)),
        },
        ExpandedDeclaration {
            id: PropertyId::Bottom,
            value: ParsedPropertyValue::Specified(SpecifiedValue::LengthPercentageAuto(b)),
        },
        ExpandedDeclaration {
            id: PropertyId::Left,
            value: ParsedPropertyValue::Specified(SpecifiedValue::LengthPercentageAuto(l)),
        },
    ])
}

pub(crate) fn parse_border_radius_corner(parts: &[&ComponentValue]) -> Option<BorderRadiusCorner> {
    match parts {
        [single] => {
            let v = parse_non_negative_lp(single)?;
            Some(BorderRadiusCorner {
                horizontal: v,
                vertical: v,
            })
        }
        [h, v] => Some(BorderRadiusCorner {
            horizontal: parse_non_negative_lp(h)?,
            vertical: parse_non_negative_lp(v)?,
        }),
        _ => None,
    }
}

fn expand_radius_quad(parts: &[&ComponentValue]) -> Option<[LengthPercentage; 4]> {
    match parts {
        [a] => {
            let v = parse_non_negative_lp(a)?;
            Some([v, v, v, v])
        }
        [tlbr, trbl] => {
            let a = parse_non_negative_lp(tlbr)?;
            let b = parse_non_negative_lp(trbl)?;
            Some([a, b, a, b])
        }
        [tl, trbl, br] => {
            let a = parse_non_negative_lp(tl)?;
            let b = parse_non_negative_lp(trbl)?;
            let c = parse_non_negative_lp(br)?;
            Some([a, b, c, b])
        }
        [tl, tr, br, bl] => Some([
            parse_non_negative_lp(tl)?,
            parse_non_negative_lp(tr)?,
            parse_non_negative_lp(br)?,
            parse_non_negative_lp(bl)?,
        ]),
        _ => None,
    }
}

/// Expands `border-radius` shorthand (1–4 values, optional `/ 1–4` vertical radii)
/// per CSS Backgrounds and Borders Level 3 §5.1.
pub(crate) fn expand_border_radius(parts: &[&ComponentValue]) -> Option<Vec<ExpandedDeclaration>> {
    let slash_pos = parts.iter().position(|cv| {
        matches!(
            cv,
            ComponentValue::Token(Token {
                kind: TokenKind::Delim('/'),
                ..
            })
        )
    });
    let (h_vals, v_vals) = if let Some(idx) = slash_pos {
        let h = expand_radius_quad(&parts[..idx])?;
        let v = expand_radius_quad(&parts[idx + 1..])?;
        (h, v)
    } else {
        let h = expand_radius_quad(parts)?;
        (h, h)
    };
    let ids = [
        PropertyId::BorderTopLeftRadius,
        PropertyId::BorderTopRightRadius,
        PropertyId::BorderBottomRightRadius,
        PropertyId::BorderBottomLeftRadius,
    ];
    Some(
        ids.into_iter()
            .enumerate()
            .map(|(i, id)| ExpandedDeclaration {
                id,
                value: ParsedPropertyValue::Specified(SpecifiedValue::BorderRadiusCorner(
                    BorderRadiusCorner {
                        horizontal: h_vals[i],
                        vertical: v_vals[i],
                    },
                )),
            })
            .collect(),
    )
}
