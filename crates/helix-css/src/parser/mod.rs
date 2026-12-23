//! CSS Syntax Level 3 parser (component values, rules, declarations, at-rules, stylesheets).

pub mod at_rule;
pub mod component_value;
pub mod declaration;
pub mod rule;
pub mod stylesheet;

pub use at_rule::{AtRule, AtRuleBlock, AtRuleKind};
pub use component_value::{serialize_component_values, trim_whitespace, BlockKind, ComponentValue};
pub use declaration::{parse_declaration_list, Declaration, DeclarationListResult};
pub use rule::{QualifiedRule, Rule};
pub use stylesheet::Stylesheet;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::CssLimits;

    #[test]
    fn parses_qualified_rules_declarations_important_and_custom_props() {
        let css = r"
            <!--
            div.card {
                color: red ! IMPORTANT;
                --Brand-Color:  #38bdf8  ;
                margin: 10px 20px;
                color: blue;
            }
            -->
        ";
        let sheet = Stylesheet::parse(css);
        assert!(sheet.aborted.is_none());
        assert_eq!(sheet.rules.len(), 1);
        let Rule::Qualified(rule) = &sheet.rules[0] else {
            panic!("expected qualified rule");
        };
        assert_eq!(serialize_component_values(&rule.prelude), "div.card");
        assert_eq!(rule.declarations.len(), 4);
        assert_eq!(rule.declarations[0].name, "color");
        assert!(rule.declarations[0].important);
        assert_eq!(rule.declarations[1].name, "--Brand-Color");
        assert!(rule.declarations[1].is_custom_property);
        assert_eq!(
            serialize_component_values(&rule.declarations[1].value),
            "#38bdf8 "
        );
        assert_eq!(rule.declarations[2].name, "margin");
        assert_eq!(rule.declarations[3].name, "color");
        assert!(!rule.declarations[3].important);
    }

    #[test]
    fn preserves_all_known_and_unknown_at_rules() {
        let css = r#"
            @charset "utf-8";
            @namespace svg "http://www.w3.org/2000/svg";
            @import url("a.css");
            @layer reset, base.sub;
            @layer base { p { color: black; } }
            @media (min-width: 800px) { body { margin: 0; } }
            @supports (display: grid) { main { display: grid; } }
            @container (min-width: 400px) { .card { padding: 8px; } }
            @font-face { font-family: "Helix"; }
            @keyframes spin { from { opacity: 0; } to { opacity: 1; } }
            @future-rule foo { bar: 1; }
        "#;
        let sheet = Stylesheet::parse(css);
        assert!(sheet.aborted.is_none());
        assert_eq!(sheet.rules.len(), 11);
        let kinds: Vec<AtRuleKind> = sheet
            .rules
            .iter()
            .filter_map(|r| match r {
                Rule::At(a) => Some(a.kind),
                Rule::Qualified(_) => None,
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                AtRuleKind::Charset,
                AtRuleKind::Namespace,
                AtRuleKind::Import,
                AtRuleKind::Layer,
                AtRuleKind::Layer,
                AtRuleKind::Media,
                AtRuleKind::Supports,
                AtRuleKind::Container,
                AtRuleKind::FontFace,
                AtRuleKind::Keyframes,
                AtRuleKind::Unknown,
            ]
        );
        if let Rule::At(layer_stmt) = &sheet.rules[3] {
            assert_eq!(layer_stmt.layer_names(), vec!["reset", "base.sub"]);
        } else {
            panic!("expected @layer statement");
        }
        if let Rule::At(ff) = &sheet.rules[8] {
            assert!(matches!(ff.block, Some(AtRuleBlock::Declarations(ref d)) if d.len() == 1));
        }
        if let Rule::At(kf) = &sheet.rules[9] {
            assert!(matches!(kf.block, Some(AtRuleBlock::Raw(_))));
        }
        if let Rule::At(unk) = &sheet.rules[10] {
            assert_eq!(unk.name, "future-rule");
            assert!(matches!(unk.block, Some(AtRuleBlock::Raw(_))));
        }
    }

    #[test]
    fn recovers_from_invalid_declarations_and_parses_inline_style() {
        let res = parse_declaration_list(
            "broken; : 123; color: green; padding: 4px",
            CssLimits::default(),
        );
        assert!(res.aborted.is_none());
        assert_eq!(res.declarations.len(), 2);
        assert_eq!(res.declarations[0].name, "color");
        assert_eq!(res.declarations[1].name, "padding");
        assert!(res.diagnostics.total_count() >= 2);
    }

    #[test]
    fn enforces_rule_declaration_function_and_nesting_limits() {
        let s1 = Stylesheet::parse_with_limits(
            "a { color: red; } b { color: blue; }",
            CssLimits {
                max_rules: 1,
                ..CssLimits::default()
            },
        );
        assert!(s1.aborted.is_some());

        let s2 = Stylesheet::parse_with_limits(
            "a { color: red; margin: 0; }",
            CssLimits {
                max_declarations: 1,
                ..CssLimits::default()
            },
        );
        assert!(s2.aborted.is_some());

        let s3 = Stylesheet::parse_with_limits(
            "a { width: f(g(h(1))); }",
            CssLimits {
                max_function_depth: 2,
                ..CssLimits::default()
            },
        );
        assert!(s3.aborted.is_some());

        let s4 = Stylesheet::parse_with_limits(
            "@media all { @supports (a: b) { a { color: red; } } }",
            CssLimits {
                max_nesting_depth: 2,
                ..CssLimits::default()
            },
        );
        assert!(s4.aborted.is_some());
    }
}
