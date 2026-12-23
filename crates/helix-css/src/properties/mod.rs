//! CSS property registry, typed values, and shorthand expansion.

pub mod declaration_value;
pub mod property_id;
pub mod registry;

pub use declaration_value::{
    contains_var_reference, BorderStyleValue, BorderWidthValue, BoxSizingValue, DisplayValue,
    ExpandedDeclaration, FontSizeValue, FontWeightValue, LineHeightValue, OverflowValue,
    ParsedPropertyValue, PositionValue, SizeValue, SpecifiedValue, TextAlignValue, VisibilityValue,
    WhiteSpaceValue,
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
}
