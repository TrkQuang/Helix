//! Inheritance and computed value resolution.

pub mod inherit;

pub use inherit::{compute_style, compute_style_with_root_flag};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cascade::{
        CascadeOrigin, CascadePriority, CascadedDeclarations, CustomCascadeValue, Importance,
        LayerId,
    };
    use crate::computed::{ComputedLengthPercentage, ComputedStyle, Viewport};
    use crate::variables::CustomPropertyValue;
    use helix_core::Color;
    use helix_css::{parse_declaration_list, CssLimits, PropertyRegistry, Specificity};

    fn add_css(decls: &mut CascadedDeclarations, css: &str, source_order: &mut u32) {
        let parsed = parse_declaration_list(css, CssLimits::default());
        for d in parsed.declarations {
            *source_order += 1;
            let prio = CascadePriority {
                origin: CascadeOrigin::Author,
                importance: if d.important {
                    Importance::Important
                } else {
                    Importance::Normal
                },
                is_inline: false,
                layer: LayerId::UNLAYERED,
                specificity: Specificity::CLASS,
                source_order: *source_order,
            };
            if d.is_custom_property {
                decls.insert_custom_property(d.name, prio, CustomCascadeValue::Tokens(d.value));
            } else if let Some(expanded) = PropertyRegistry::parse_and_expand(&d.name, &d.value) {
                for e in expanded {
                    decls.insert_property(e.id, prio, e.value);
                }
            }
        }
    }

    #[test]
    fn shares_inherited_style_rc_when_no_inherited_props_change() {
        let parent = ComputedStyle::initial();
        let mut decls = CascadedDeclarations::new();
        let mut order = 0;
        add_css(&mut decls, "display: block; opacity: 0.5;", &mut order);
        let (child, shared) = compute_style(&parent, 16.0, Viewport::default(), &decls);
        assert!(shared);
        assert!(std::rc::Rc::ptr_eq(&parent.inherited, &child.inherited));
        assert_eq!(child.opacity(), 0.5);
    }

    #[test]
    fn resolves_custom_property_fallbacks_cycles_and_iacvt() {
        let parent = ComputedStyle::initial();
        let mut decls = CascadedDeclarations::new();
        let mut order = 0;
        add_css(
            &mut decls,
            "color: green; --a: var(--b); --b: var(--a); --bad-color: 20px; --fg: #112233; background-color: var(--a, red); color: var(--bad-color);",
            &mut order,
        );
        let (child, shared) = compute_style(&parent, 16.0, Viewport::default(), &decls);
        assert!(!shared);
        assert_eq!(child.background_color(), Color::rgb(255, 0, 0));
        // IACVT behaves as `unset` (inherits parent black, does NOT fall back to earlier `color: green`).
        assert_eq!(child.color(), Color::BLACK);
        assert_eq!(
            child.custom_property("--a"),
            Some(&CustomPropertyValue::GuaranteedInvalid)
        );
        assert_eq!(
            child.custom_property("--b"),
            Some(&CustomPropertyValue::GuaranteedInvalid)
        );
    }

    #[test]
    fn guards_against_billion_laughs_custom_property_expansion() {
        let parent = ComputedStyle::initial();
        let mut decls = CascadedDeclarations::new();
        let mut order = 0;
        add_css(
            &mut decls,
            "--v0: a; --v1: var(--v0) var(--v0); --v2: var(--v1) var(--v1); --v3: var(--v2) var(--v2); \
             --v4: var(--v3) var(--v3); --v5: var(--v4) var(--v4); --v6: var(--v5) var(--v5); \
             --v7: var(--v6) var(--v6); --v8: var(--v7) var(--v7); --v9: var(--v8) var(--v8); \
             --v10: var(--v9) var(--v9); --v11: var(--v10) var(--v10); --v12: var(--v11) var(--v11); \
             --v13: var(--v12) var(--v12); --v14: var(--v13) var(--v13);",
            &mut order,
        );
        let (child, _) = compute_style(&parent, 16.0, Viewport::default(), &decls);
        assert_eq!(
            child.custom_property("--v14"),
            Some(&CustomPropertyValue::GuaranteedInvalid)
        );
    }

    #[test]
    fn resolves_em_rem_and_current_color_order() {
        let parent = ComputedStyle::initial();
        let mut decls = CascadedDeclarations::new();
        let mut order = 0;
        add_css(
            &mut decls,
            "font-size: 2em; padding: 1em; color: #38bdf8; border: 2px solid currentColor;",
            &mut order,
        );
        let (child, _) = compute_style(&parent, 16.0, Viewport::default(), &decls);
        assert_eq!(child.font_size(), 32.0);
        assert_eq!(child.reset.padding[0], ComputedLengthPercentage::Px(32.0));
        assert_eq!(child.reset.border_color[0], Color::rgb(0x38, 0xbd, 0xf8));
        assert_eq!(child.reset.border_width[0], 2.0);
    }
}
