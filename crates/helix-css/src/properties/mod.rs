//! CSS property registry, typed values, and shorthand expansion.

pub mod declaration_value;
pub mod layout_parse;
pub mod layout_values;
pub mod property_id;
pub mod registry;

pub use declaration_value::{
    contains_var_reference, BorderStyleValue, BorderWidthValue, BoxSizingValue, DisplayValue,
    ExpandedDeclaration, FontSizeValue, FontWeightValue, LineHeightValue, OverflowValue,
    ParsedPropertyValue, PositionValue, SizeValue, SpecifiedValue, TextAlignValue, VisibilityValue,
    WhiteSpaceValue,
};
pub use layout_values::{
    AlignContent, AlignItems, AlignSelf, BorderRadiusCorner, FlexBasisValue, FlexDirection,
    FlexWrap, JustifyContent, VerticalAlignValue, ZIndexValue,
};
pub use property_id::{PropertyId, ShorthandId};
pub use registry::{PropertyMeta, PropertyRegistry};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_declaration_list;
    use crate::values::{CssColor, Length};
    use crate::CssLimits;
    use helix_core::Color;

    fn expand(css: &str) -> Vec<ExpandedDeclaration> {
        let res = parse_declaration_list(css, CssLimits::default());
        let d = &res.declarations[0];
        PropertyRegistry::parse_and_expand(&d.name, &d.value).expect("valid property")
    }

    #[test]
    fn expands_margin_border_and_overflow_shorthands() {
        let m = expand("margin: 10px 20px");
        assert_eq!(m.len(), 4);
        assert_eq!(m[0].id, PropertyId::MarginTop);
        assert_eq!(m[1].id, PropertyId::MarginRight);

        let b = expand("border: 2px solid red");
        assert_eq!(b.len(), 12);
        assert_eq!(
            b[8].value,
            ParsedPropertyValue::Specified(SpecifiedValue::Color(CssColor::Rgba(Color::rgb(
                255, 0, 0
            ))))
        );

        let b_reset = expand("border: 1px");
        assert_eq!(
            b_reset[4].value,
            ParsedPropertyValue::Specified(SpecifiedValue::BorderStyle(BorderStyleValue::None))
        );

        let ov = expand("overflow: hidden auto");
        assert_eq!(ov.len(), 2);
        assert_eq!(
            ov[0].value,
            ParsedPropertyValue::Specified(SpecifiedValue::Overflow(OverflowValue::Hidden))
        );
        assert_eq!(
            ov[1].value,
            ParsedPropertyValue::Specified(SpecifiedValue::Overflow(OverflowValue::Auto))
        );
    }

    #[test]
    fn marks_var_declarations_as_pending_substitution() {
        let expanded = expand("padding: var(--space, 8px)");
        assert_eq!(expanded.len(), 4);
        assert!(matches!(
            expanded[0].value,
            ParsedPropertyValue::PendingSubstitution { .. }
        ));
    }

    #[test]
    fn rejects_invalid_values_and_negative_padding() {
        let bad_pad = parse_declaration_list("padding: -4px", CssLimits::default());
        assert!(PropertyRegistry::parse_and_expand(
            &bad_pad.declarations[0].name,
            &bad_pad.declarations[0].value
        )
        .is_none());

        let bad_disp = parse_declaration_list("display: bananas", CssLimits::default());
        assert!(PropertyRegistry::parse_and_expand(
            &bad_disp.declarations[0].name,
            &bad_disp.declarations[0].value
        )
        .is_none());

        let good_w = expand("width: 120px");
        assert_eq!(
            good_w[0].value,
            ParsedPropertyValue::Specified(SpecifiedValue::Size(SizeValue::LengthPercentage(
                crate::values::LengthPercentage::Length(Length::px(120.0))
            )))
        );
    }

    #[test]
    fn expands_flex_gap_and_inset_shorthands() {
        let f1 = expand("flex: 1");
        assert_eq!(f1.len(), 3);
        assert_eq!(
            f1[0].value,
            ParsedPropertyValue::Specified(SpecifiedValue::Number(1.0))
        );
        assert_eq!(
            f1[1].value,
            ParsedPropertyValue::Specified(SpecifiedValue::Number(1.0))
        );
        assert_eq!(
            f1[2].value,
            ParsedPropertyValue::Specified(SpecifiedValue::FlexBasis(FlexBasisValue::Size(
                SizeValue::LengthPercentage(crate::values::LengthPercentage::Length(Length::ZERO))
            )))
        );

        let f2 = expand("flex: none");
        assert_eq!(
            f2[0].value,
            ParsedPropertyValue::Specified(SpecifiedValue::Number(0.0))
        );
        assert_eq!(
            f2[2].value,
            ParsedPropertyValue::Specified(SpecifiedValue::FlexBasis(FlexBasisValue::Size(
                SizeValue::Auto
            )))
        );

        let ff = expand("flex-flow: column wrap");
        assert_eq!(ff.len(), 2);
        assert_eq!(
            ff[0].value,
            ParsedPropertyValue::Specified(SpecifiedValue::FlexDirection(FlexDirection::Column))
        );
        assert_eq!(
            ff[1].value,
            ParsedPropertyValue::Specified(SpecifiedValue::FlexWrap(FlexWrap::Wrap))
        );

        let g = expand("gap: 8px 16px");
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].id, PropertyId::RowGap);
        assert_eq!(g[1].id, PropertyId::ColumnGap);

        let ins = expand("inset: 10px 20px");
        assert_eq!(ins.len(), 4);
        assert_eq!(ins[0].id, PropertyId::Top);
        assert_eq!(ins[1].id, PropertyId::Right);
    }

    #[test]
    fn expands_border_radius_circular_elliptical_and_rejects_negative() {
        let r1 = expand("border-radius: 12px");
        assert_eq!(r1.len(), 4);
        assert_eq!(r1[0].id, PropertyId::BorderTopLeftRadius);
        assert_eq!(
            r1[0].value,
            ParsedPropertyValue::Specified(SpecifiedValue::BorderRadiusCorner(
                BorderRadiusCorner {
                    horizontal: crate::values::LengthPercentage::Length(Length::px(12.0)),
                    vertical: crate::values::LengthPercentage::Length(Length::px(12.0)),
                }
            ))
        );

        let r2 = expand("border-radius: 10px 20px / 5px 15px 25px");
        assert_eq!(r2.len(), 4);
        assert_eq!(
            r2[1].value,
            ParsedPropertyValue::Specified(SpecifiedValue::BorderRadiusCorner(
                BorderRadiusCorner {
                    horizontal: crate::values::LengthPercentage::Length(Length::px(20.0)),
                    vertical: crate::values::LengthPercentage::Length(Length::px(15.0)),
                }
            ))
        );
        assert_eq!(
            r2[2].value,
            ParsedPropertyValue::Specified(SpecifiedValue::BorderRadiusCorner(
                BorderRadiusCorner {
                    horizontal: crate::values::LengthPercentage::Length(Length::px(10.0)),
                    vertical: crate::values::LengthPercentage::Length(Length::px(25.0)),
                }
            ))
        );

        let bad = parse_declaration_list("border-radius: -4px", CssLimits::default());
        assert!(PropertyRegistry::parse_and_expand(
            &bad.declarations[0].name,
            &bad.declarations[0].value
        )
        .is_none());
        let bad_slash =
            parse_declaration_list("border-radius: 4px / 2px / 1px", CssLimits::default());
        assert!(PropertyRegistry::parse_and_expand(
            &bad_slash.declarations[0].name,
            &bad_slash.declarations[0].value
        )
        .is_none());
    }
}
