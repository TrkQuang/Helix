//! Selectors Level 4 AST, parsing, `An+B`, and specificity.

pub mod parser;
pub mod pseudo_class;
pub mod selector;
pub mod specificity;

pub use parser::{parse_forgiving_selector_list, parse_selector_list};
pub use pseudo_class::{AnPlusB, PseudoClass};
pub use selector::{
    AttrCaseSensitivity, AttrOp, AttributeSelector, Combinator, ComplexSelector, CompoundSelector,
    RelativeSelector, SelectorList, SimpleSelector,
};
pub use specificity::Specificity;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::CssLimits;
    use crate::parser::{Rule, Stylesheet};

    fn parse(s: &str) -> SelectorList {
        let sheet = Stylesheet::parse(&format!("{s} {{}}"));
        let Rule::Qualified(rule) = &sheet.rules[0] else {
            panic!("expected qualified rule");
        };
        rule.selector_list
            .clone()
            .expect("expected valid selector list")
    }

    #[test]
    fn calculates_selectors_level_4_specificity() {
        assert_eq!(parse("*").max_specificity(), Specificity::new(0, 0, 0));
        assert_eq!(parse("div p").max_specificity(), Specificity::new(0, 0, 2));
        assert_eq!(
            parse("div#main .card[data-x='1']:hover").max_specificity(),
            Specificity::new(1, 3, 1)
        );
        // :where() always contributes 0
        assert_eq!(
            parse("p:where(#hero, .lead, div)").max_specificity(),
            Specificity::new(0, 0, 1)
        );
        // :is(), :not(), :has() contribute max specificity of argument list
        assert_eq!(
            parse("li:is(.a, #b, span)").max_specificity(),
            Specificity::new(1, 0, 1)
        );
        assert_eq!(
            parse("a:not(.disabled, div > span)").max_specificity(),
            Specificity::new(0, 1, 1)
        );
        assert_eq!(
            parse("section:has(> h2, #intro.featured)").max_specificity(),
            Specificity::new(1, 1, 1)
        );
        // Nested :where inside :is
        assert_eq!(
            parse(":is(:where(#a), .b)").max_specificity(),
            Specificity::new(0, 1, 0)
        );
        // :nth-child(An+B of S)
        assert_eq!(
            parse("li:nth-child(2n+1 of .active, #special)").max_specificity(),
            Specificity::new(1, 1, 1)
        );
    }

    #[test]
    fn parses_forgiving_is_where_and_an_plus_b() {
        let is_sel = parse(":is(.ok, ::invalid-pseudo, #good)");
        assert_eq!(is_sel.max_specificity(), Specificity::new(1, 0, 0));
        assert!(AnPlusB::parse(
            &Stylesheet::parse(":nth-child(odd){}")
                .rules
                .first()
                .map(|r| {
                    let Rule::Qualified(q) = r else { panic!() };
                    match &q.prelude[1] {
                        crate::parser::ComponentValue::Function { arguments, .. } => {
                            arguments.clone()
                        }
                        _ => panic!(),
                    }
                })
                .unwrap()
        )
        .unwrap()
        .matches(3));
        assert!(AnPlusB::new(2, 1).matches(1));
        assert!(!AnPlusB::new(2, 1).matches(2));
        assert!(AnPlusB::new(-1, 3).matches(3));
        assert!(AnPlusB::new(-1, 3).matches(1));
        assert!(!AnPlusB::new(-1, 3).matches(4));
    }

    #[test]
    fn parses_attribute_operators_and_case_flags() {
        let list = parse("a[href^=\"https\" i][data-k~=\"v\" s][lang|=\"en\"]");
        let simple = &list.0[0].parts[0].simple;
        assert_eq!(simple.len(), 4);
        assert!(matches!(
            &simple[1],
            SimpleSelector::Attribute(AttributeSelector {
                op: Some(AttrOp::Prefix),
                case_sensitivity: AttrCaseSensitivity::AsciiCaseInsensitive,
                ..
            })
        ));
    }

    #[test]
    fn enforces_max_selector_depth() {
        let deep = ":is(:is(:is(.a)))";
        let sheet = Stylesheet::parse_with_limits(
            &format!("{deep} {{ color: red; }}"),
            CssLimits {
                max_selector_depth: 2,
                ..CssLimits::default()
            },
        );
        let Rule::Qualified(q) = &sheet.rules[0] else {
            panic!("expected qualified rule");
        };
        assert!(q.selector_list.is_none());
    }
}
