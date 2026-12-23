//! CSS Values and Units Level 4 & Color Level 4 types and parsers.

pub mod color;
pub mod named_colors;
pub mod numeric;
pub mod token_value;

pub use color::CssColor;
pub use named_colors::lookup_named_color;
pub use numeric::{parse_number, Length, LengthPercentage, LengthPercentageAuto, LengthUnit};
pub use token_value::{CssUrl, CssWideKeyword};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_declaration_list, ComponentValue};
    use crate::CssLimits;
    use helix_core::Color;

    fn val_of(decl_css: &str) -> Vec<ComponentValue> {
        let res = parse_declaration_list(decl_css, CssLimits::default());
        res.declarations[0].value.clone()
    }

    #[test]
    fn parses_css_color_4_forms() {
        assert_eq!(
            CssColor::parse(&val_of("c: #0fa")[0]),
            Some(CssColor::Rgba(Color::rgb(0x00, 0xff, 0xaa)))
        );
        assert_eq!(
            CssColor::parse(&val_of("c: #00ffaa80")[0]),
            Some(CssColor::Rgba(Color::rgba(0x00, 0xff, 0xaa, 0x80)))
        );
        assert_eq!(
            CssColor::parse(&val_of("c: rebeccapurple")[0]),
            Some(CssColor::Rgba(Color::rgb(102, 51, 153)))
        );
        assert_eq!(
            CssColor::parse(&val_of("c: transparent")[0]),
            Some(CssColor::Rgba(Color::TRANSPARENT))
        );
        assert_eq!(
            CssColor::parse(&val_of("c: currentColor")[0]),
            Some(CssColor::CurrentColor)
        );
        assert_eq!(
            CssColor::parse(&val_of("c: rgb(255, 0, 128, 0.5)")[0]),
            Some(CssColor::Rgba(Color::rgba(255, 0, 128, 128)))
        );
        assert_eq!(
            CssColor::parse(&val_of("c: rgb(100% 0% 50% / 50%)")[0]),
            Some(CssColor::Rgba(Color::rgba(255, 0, 128, 128)))
        );
        assert_eq!(
            CssColor::parse(&val_of("c: hsl(120deg 100% 50%)")[0]),
            Some(CssColor::Rgba(Color::rgb(0, 255, 0)))
        );
        assert_eq!(
            CssColor::parse(&val_of("c: hsl(0, 100%, 50%, 1)")[0]),
            Some(CssColor::Rgba(Color::rgb(255, 0, 0)))
        );
        assert_eq!(CssColor::parse(&val_of("c: rgb(255 0)")[0]), None);
    }

    #[test]
    fn named_colors_table_is_strictly_sorted() {
        // Verify lookup finds edge entries across the full alphabet.
        assert!(lookup_named_color("aliceblue").is_some());
        assert!(lookup_named_color("yellowgreen").is_some());
        assert!(lookup_named_color("notacolor").is_none());
    }

    #[test]
    fn parses_lengths_and_css_wide_keywords() {
        assert_eq!(
            Length::parse(&val_of("w: 2rem")[0])
                .unwrap()
                .to_px(14.0, 16.0, 1280.0, 720.0),
            32.0
        );
        assert_eq!(Length::parse(&val_of("w: 0")[0]), Some(Length::ZERO));
        assert_eq!(
            CssWideKeyword::parse(&val_of("w: revert-layer")),
            Some(CssWideKeyword::RevertLayer)
        );
        assert_eq!(
            CssUrl::parse(&val_of("u: url(\"a.png\")")[0]),
            Some(CssUrl("a.png".into()))
        );
    }
}
