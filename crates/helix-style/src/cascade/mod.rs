//! CSS Cascading and Inheritance Level 5 sorting and rollback engine.

#[allow(clippy::module_inception)]
pub mod cascade;
pub mod entry;
pub mod layer;
pub mod origin;

pub use cascade::{CascadedDeclarations, CascadedEntry, CustomCascadeValue};
pub use entry::CascadePriority;
pub use layer::{LayerId, LayerRegistry};
pub use origin::{CascadeOrigin, Importance};

#[cfg(test)]
mod tests {
    use super::*;
    use helix_core::Color;
    use helix_css::{
        CssColor, CssWideKeyword, ParsedPropertyValue, PropertyId, Specificity, SpecifiedValue,
    };

    fn color_val(r: u8, g: u8, b: u8) -> ParsedPropertyValue {
        ParsedPropertyValue::Specified(SpecifiedValue::Color(CssColor::Rgba(Color::rgb(r, g, b))))
    }

    #[test]
    fn layer_order_inverts_for_important_and_layered_important_beats_unlayered() {
        let mut layers = LayerRegistry::new();
        let reset = layers.register("reset");
        let theme = layers.register("theme");

        let normal_reset = CascadePriority {
            origin: CascadeOrigin::Author,
            importance: Importance::Normal,
            is_inline: false,
            layer: reset,
            specificity: Specificity::ID,
            source_order: 100,
        };
        let normal_theme = CascadePriority {
            origin: CascadeOrigin::Author,
            importance: Importance::Normal,
            is_inline: false,
            layer: theme,
            specificity: Specificity::TYPE,
            source_order: 1,
        };
        let normal_unlayered = CascadePriority {
            origin: CascadeOrigin::Author,
            importance: Importance::Normal,
            is_inline: false,
            layer: LayerId::UNLAYERED,
            specificity: Specificity::ZERO,
            source_order: 0,
        };
        assert!(normal_theme > normal_reset);
        assert!(normal_unlayered > normal_theme);

        // !important inversion: earlier layer > later layer > unlayered !important
        let imp_reset = CascadePriority {
            importance: Importance::Important,
            ..normal_reset
        };
        let imp_theme = CascadePriority {
            importance: Importance::Important,
            ..normal_theme
        };
        let imp_unlayered = CascadePriority {
            importance: Importance::Important,
            ..normal_unlayered
        };
        assert!(imp_reset > imp_theme);
        assert!(imp_theme > imp_unlayered);
        assert!(imp_unlayered > normal_unlayered);
    }

    #[test]
    fn origin_importance_and_inline_precedence() {
        let ua_norm = CascadePriority {
            origin: CascadeOrigin::UserAgent,
            importance: Importance::Normal,
            is_inline: false,
            layer: LayerId::UNLAYERED,
            specificity: Specificity::TYPE,
            source_order: 0,
        };
        let user_norm = CascadePriority {
            origin: CascadeOrigin::User,
            ..ua_norm
        };
        let author_norm = CascadePriority {
            origin: CascadeOrigin::Author,
            ..ua_norm
        };
        let inline_norm = CascadePriority {
            is_inline: true,
            ..author_norm
        };
        let author_imp = CascadePriority {
            importance: Importance::Important,
            ..author_norm
        };
        let inline_imp = CascadePriority {
            is_inline: true,
            ..author_imp
        };
        let user_imp = CascadePriority {
            origin: CascadeOrigin::User,
            ..author_imp
        };
        let ua_imp = CascadePriority {
            origin: CascadeOrigin::UserAgent,
            ..author_imp
        };

        assert!(ua_norm < user_norm);
        assert!(user_norm < author_norm);
        assert!(author_norm < inline_norm);
        assert!(inline_norm < author_imp);
        assert!(author_imp < inline_imp);
        assert!(inline_imp < user_imp);
        assert!(user_imp < ua_imp);
    }

    #[test]
    fn revert_and_revert_layer_roll_back_to_previous_origin_or_layer() {
        let mut layers = LayerRegistry::new();
        let base = layers.register("base");
        let comp = layers.register("comp");

        let mut decls = CascadedDeclarations::new();
        decls.insert_property(
            PropertyId::Color,
            CascadePriority {
                origin: CascadeOrigin::UserAgent,
                importance: Importance::Normal,
                is_inline: false,
                layer: LayerId::UNLAYERED,
                specificity: Specificity::TYPE,
                source_order: 1,
            },
            color_val(0, 0, 0),
        );
        decls.insert_property(
            PropertyId::Color,
            CascadePriority {
                origin: CascadeOrigin::Author,
                importance: Importance::Normal,
                is_inline: false,
                layer: base,
                specificity: Specificity::TYPE,
                source_order: 2,
            },
            color_val(10, 20, 30),
        );
        decls.insert_property(
            PropertyId::Color,
            CascadePriority {
                origin: CascadeOrigin::Author,
                importance: Importance::Normal,
                is_inline: false,
                layer: comp,
                specificity: Specificity::TYPE,
                source_order: 3,
            },
            ParsedPropertyValue::Wide(CssWideKeyword::RevertLayer),
        );
        assert_eq!(
            decls.resolve_property(PropertyId::Color),
            Some(&color_val(10, 20, 30))
        );

        decls.insert_property(
            PropertyId::Color,
            CascadePriority {
                origin: CascadeOrigin::Author,
                importance: Importance::Normal,
                is_inline: false,
                layer: LayerId::UNLAYERED,
                specificity: Specificity::CLASS,
                source_order: 4,
            },
            ParsedPropertyValue::Wide(CssWideKeyword::Revert),
        );
        assert_eq!(
            decls.resolve_property(PropertyId::Color),
            Some(&color_val(0, 0, 0))
        );
    }
}
