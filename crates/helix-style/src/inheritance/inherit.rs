//! Style computation: custom properties, `var()` substitution, IACVT, and `Rc` inheritance sharing.

use std::collections::BTreeMap;
use std::rc::Rc;

use helix_core::Color;
use helix_css::{
    BorderStyleValue, CssColor, CssWideKeyword, FontSizeValue, FontWeightValue, LengthPercentage,
    LineHeightValue, ParsedPropertyValue, PropertyId, PropertyRegistry, SpecifiedValue,
};

use crate::cascade::CascadedDeclarations;
use crate::computed::{
    resolve_length, ComputedLengthPercentage, ComputedLengthPercentageAuto, ComputedLineHeight,
    ComputedSize, ComputedStyle, InheritedStyle, ResetStyle, Viewport,
};
use crate::variables::{resolve_custom_properties, substitute_var_references, CustomPropertyMap};

/// Computes an element's [`ComputedStyle`] from its parent style, root font size, viewport,
/// and cascaded candidate declarations.
///
/// Returns `(computed_style, inherited_was_shared)`.
pub fn compute_style(
    parent: &ComputedStyle,
    root_font_px: f32,
    viewport: Viewport,
    cascaded: &CascadedDeclarations,
) -> (ComputedStyle, bool) {
    compute_style_with_root_flag(parent, root_font_px, viewport, cascaded, false)
}

/// Computes an element's [`ComputedStyle`], using its own computed `font-size` as the `rem`
/// base for non-`font-size` properties when `is_root_elem` is `true` (CSS Values 4 §6.1.1).
#[allow(clippy::too_many_lines)]
pub fn compute_style_with_root_flag(
    parent: &ComputedStyle,
    root_font_px: f32,
    viewport: Viewport,
    cascaded: &CascadedDeclarations,
    is_root_elem: bool,
) -> (ComputedStyle, bool) {
    let (custom_props, custom_changed) =
        resolve_custom_properties(&parent.inherited.custom_properties, cascaded);

    let mut resolved_specs: BTreeMap<PropertyId, ResolvedSlot> = BTreeMap::new();
    for &id in cascaded.properties.keys() {
        let Some(winner) = cascaded.resolve_property(id) else {
            continue;
        };
        let slot = match winner {
            ParsedPropertyValue::Wide(kw) => ResolvedSlot::Wide(*kw),
            ParsedPropertyValue::Specified(spec) => ResolvedSlot::Specified(spec.clone()),
            ParsedPropertyValue::PendingSubstitution {
                original_property,
                tokens,
            } => resolve_pending_var(id, original_property, tokens, &custom_props),
        };
        resolved_specs.insert(id, slot);
    }

    let has_inherited_change = custom_changed || resolved_specs.keys().any(|id| id.is_inherited());

    let (inherited_rc, shared) = if has_inherited_change {
        let mut inh = (*parent.inherited).clone();
        inh.custom_properties = custom_props;

        // 1. Resolve `font-size` first (relative to parent font-size; on root, `rem` uses initial 16px).
        if let Some(slot) = resolved_specs.get(&PropertyId::FontSize) {
            inh.font_size =
                apply_font_size(slot, parent.inherited.font_size, root_font_px, viewport);
        }
        let elem_font = inh.font_size;
        let effective_root_font = if is_root_elem {
            elem_font
        } else {
            root_font_px
        };

        // 2. Resolve `color` next (so `currentColor` references this element's color).
        if let Some(slot) = resolved_specs.get(&PropertyId::Color) {
            inh.color = apply_color(
                slot,
                parent.inherited.color,
                Color::BLACK,
                parent.inherited.color,
            );
        }

        // 3. Remaining inherited properties.
        if let Some(slot) = resolved_specs.get(&PropertyId::FontFamily) {
            match effective_spec(slot, PropertyId::FontFamily) {
                Effective::Initial => inh.font_family = InheritedStyle::default().font_family,
                Effective::Inherit => inh.font_family.clone_from(&parent.inherited.font_family),
                Effective::Value(SpecifiedValue::FontFamily(f)) => inh.font_family.clone_from(f),
                Effective::Value(_) => {}
            }
        }
        if let Some(slot) = resolved_specs.get(&PropertyId::FontWeight) {
            inh.font_weight = apply_font_weight(slot, parent.inherited.font_weight);
        }
        if let Some(slot) = resolved_specs.get(&PropertyId::LineHeight) {
            inh.line_height = apply_line_height(
                slot,
                parent.inherited.line_height,
                elem_font,
                effective_root_font,
                viewport,
            );
        }
        if let Some(slot) = resolved_specs.get(&PropertyId::TextAlign) {
            match effective_spec(slot, PropertyId::TextAlign) {
                Effective::Initial => inh.text_align = InheritedStyle::default().text_align,
                Effective::Inherit => inh.text_align = parent.inherited.text_align,
                Effective::Value(SpecifiedValue::TextAlign(v)) => inh.text_align = *v,
                Effective::Value(_) => {}
            }
        }
        if let Some(slot) = resolved_specs.get(&PropertyId::Visibility) {
            match effective_spec(slot, PropertyId::Visibility) {
                Effective::Initial => inh.visibility = InheritedStyle::default().visibility,
                Effective::Inherit => inh.visibility = parent.inherited.visibility,
                Effective::Value(SpecifiedValue::Visibility(v)) => inh.visibility = *v,
                Effective::Value(_) => {}
            }
        }
        if let Some(slot) = resolved_specs.get(&PropertyId::WhiteSpace) {
            match effective_spec(slot, PropertyId::WhiteSpace) {
                Effective::Initial => inh.white_space = InheritedStyle::default().white_space,
                Effective::Inherit => inh.white_space = parent.inherited.white_space,
                Effective::Value(SpecifiedValue::WhiteSpace(v)) => inh.white_space = *v,
                Effective::Value(_) => {}
            }
        }
        (Rc::new(inh), false)
    } else {
        (Rc::clone(&parent.inherited), true)
    };

    let elem_font = inherited_rc.font_size;
    let elem_color = inherited_rc.color;
    let effective_root_font = if is_root_elem {
        elem_font
    } else {
        root_font_px
    };
    let reset = build_reset_style(
        parent,
        &resolved_specs,
        elem_font,
        elem_color,
        effective_root_font,
        viewport,
    );

    (
        ComputedStyle {
            inherited: inherited_rc,
            reset,
        },
        shared,
    )
}

#[allow(clippy::too_many_lines)]
fn build_reset_style(
    parent: &ComputedStyle,
    resolved_specs: &BTreeMap<PropertyId, ResolvedSlot>,
    elem_font: f32,
    elem_color: Color,
    root_font_px: f32,
    viewport: Viewport,
) -> ResetStyle {
    let mut reset = ResetStyle::default();

    if let Some(slot) = resolved_specs.get(&PropertyId::Display) {
        match effective_spec(slot, PropertyId::Display) {
            Effective::Value(SpecifiedValue::Display(v)) => reset.display = *v,
            Effective::Inherit => reset.display = parent.reset.display,
            _ => {}
        }
    }
    if let Some(slot) = resolved_specs.get(&PropertyId::Position) {
        match effective_spec(slot, PropertyId::Position) {
            Effective::Value(SpecifiedValue::Position(v)) => reset.position = *v,
            Effective::Inherit => reset.position = parent.reset.position,
            _ => {}
        }
    }
    if let Some(slot) = resolved_specs.get(&PropertyId::BackgroundColor) {
        reset.background_color = apply_color(
            slot,
            parent.reset.background_color,
            Color::TRANSPARENT,
            elem_color,
        );
    }
    if let Some(slot) = resolved_specs.get(&PropertyId::Opacity) {
        match effective_spec(slot, PropertyId::Opacity) {
            Effective::Value(SpecifiedValue::Opacity(v)) => reset.opacity = *v,
            Effective::Inherit => reset.opacity = parent.reset.opacity,
            _ => {}
        }
    }
    if let Some(slot) = resolved_specs.get(&PropertyId::BoxSizing) {
        match effective_spec(slot, PropertyId::BoxSizing) {
            Effective::Value(SpecifiedValue::BoxSizing(v)) => reset.box_sizing = *v,
            Effective::Inherit => reset.box_sizing = parent.reset.box_sizing,
            _ => {}
        }
    }
    if let Some(slot) = resolved_specs.get(&PropertyId::OverflowX) {
        match effective_spec(slot, PropertyId::OverflowX) {
            Effective::Value(SpecifiedValue::Overflow(v)) => reset.overflow_x = *v,
            Effective::Inherit => reset.overflow_x = parent.reset.overflow_x,
            _ => {}
        }
    }
    if let Some(slot) = resolved_specs.get(&PropertyId::OverflowY) {
        match effective_spec(slot, PropertyId::OverflowY) {
            Effective::Value(SpecifiedValue::Overflow(v)) => reset.overflow_y = *v,
            Effective::Inherit => reset.overflow_y = parent.reset.overflow_y,
            _ => {}
        }
    }

    apply_size(
        resolved_specs,
        PropertyId::Width,
        parent.reset.width,
        elem_font,
        root_font_px,
        viewport,
        &mut reset.width,
    );
    apply_size(
        resolved_specs,
        PropertyId::Height,
        parent.reset.height,
        elem_font,
        root_font_px,
        viewport,
        &mut reset.height,
    );
    apply_size(
        resolved_specs,
        PropertyId::MinWidth,
        parent.reset.min_width,
        elem_font,
        root_font_px,
        viewport,
        &mut reset.min_width,
    );
    apply_size(
        resolved_specs,
        PropertyId::MaxWidth,
        parent.reset.max_width,
        elem_font,
        root_font_px,
        viewport,
        &mut reset.max_width,
    );
    apply_size(
        resolved_specs,
        PropertyId::MinHeight,
        parent.reset.min_height,
        elem_font,
        root_font_px,
        viewport,
        &mut reset.min_height,
    );
    apply_size(
        resolved_specs,
        PropertyId::MaxHeight,
        parent.reset.max_height,
        elem_font,
        root_font_px,
        viewport,
        &mut reset.max_height,
    );

    crate::inheritance::layout_apply::apply_layout_reset_props(
        parent,
        resolved_specs,
        elem_font,
        root_font_px,
        viewport,
        &mut reset,
    );

    let margin_ids = [
        PropertyId::MarginTop,
        PropertyId::MarginRight,
        PropertyId::MarginBottom,
        PropertyId::MarginLeft,
    ];
    for (idx, id) in margin_ids.into_iter().enumerate() {
        if let Some(slot) = resolved_specs.get(&id) {
            match effective_spec(slot, id) {
                Effective::Value(SpecifiedValue::LengthPercentageAuto(v)) => {
                    reset.margin[idx] = ComputedLengthPercentageAuto::from_specified(
                        *v,
                        elem_font,
                        root_font_px,
                        viewport,
                    );
                }
                Effective::Inherit => reset.margin[idx] = parent.reset.margin[idx],
                _ => {}
            }
        }
    }

    let padding_ids = [
        PropertyId::PaddingTop,
        PropertyId::PaddingRight,
        PropertyId::PaddingBottom,
        PropertyId::PaddingLeft,
    ];
    for (idx, id) in padding_ids.into_iter().enumerate() {
        if let Some(slot) = resolved_specs.get(&id) {
            match effective_spec(slot, id) {
                Effective::Value(SpecifiedValue::LengthPercentage(v)) => {
                    reset.padding[idx] = ComputedLengthPercentage::from_specified(
                        *v,
                        elem_font,
                        root_font_px,
                        viewport,
                    );
                }
                Effective::Inherit => reset.padding[idx] = parent.reset.padding[idx],
                _ => {}
            }
        }
    }

    let border_styles = [
        PropertyId::BorderTopStyle,
        PropertyId::BorderRightStyle,
        PropertyId::BorderBottomStyle,
        PropertyId::BorderLeftStyle,
    ];
    let border_widths = [
        PropertyId::BorderTopWidth,
        PropertyId::BorderRightWidth,
        PropertyId::BorderBottomWidth,
        PropertyId::BorderLeftWidth,
    ];
    let border_colors = [
        PropertyId::BorderTopColor,
        PropertyId::BorderRightColor,
        PropertyId::BorderBottomColor,
        PropertyId::BorderLeftColor,
    ];
    for idx in 0..4 {
        if let Some(slot) = resolved_specs.get(&border_styles[idx]) {
            match effective_spec(slot, border_styles[idx]) {
                Effective::Value(SpecifiedValue::BorderStyle(s)) => reset.border_style[idx] = *s,
                Effective::Inherit => reset.border_style[idx] = parent.reset.border_style[idx],
                _ => {}
            }
        }
        if let Some(slot) = resolved_specs.get(&border_colors[idx]) {
            reset.border_color[idx] =
                apply_color(slot, parent.reset.border_color[idx], elem_color, elem_color);
        } else {
            reset.border_color[idx] = elem_color;
        }
        if matches!(
            reset.border_style[idx],
            BorderStyleValue::None | BorderStyleValue::Hidden
        ) {
            reset.border_width[idx] = 0.0;
        } else if let Some(slot) = resolved_specs.get(&border_widths[idx]) {
            match effective_spec(slot, border_widths[idx]) {
                Effective::Value(SpecifiedValue::BorderWidth(w)) => {
                    reset.border_width[idx] =
                        resolve_length(w.as_length(), elem_font, root_font_px, viewport);
                }
                Effective::Inherit => reset.border_width[idx] = parent.reset.border_width[idx],
                Effective::Initial | Effective::Value(_) => reset.border_width[idx] = 3.0,
            }
        } else {
            reset.border_width[idx] = 3.0;
        }
    }

    reset
}

pub(crate) enum ResolvedSlot {
    Wide(CssWideKeyword),
    Specified(SpecifiedValue),
}

pub(crate) enum Effective<'a> {
    Initial,
    Inherit,
    Value(&'a SpecifiedValue),
}

pub(crate) fn effective_spec(slot: &ResolvedSlot, id: PropertyId) -> Effective<'_> {
    match slot {
        ResolvedSlot::Specified(v) => Effective::Value(v),
        ResolvedSlot::Wide(CssWideKeyword::Initial) => Effective::Initial,
        ResolvedSlot::Wide(CssWideKeyword::Inherit) => Effective::Inherit,
        ResolvedSlot::Wide(
            CssWideKeyword::Unset | CssWideKeyword::Revert | CssWideKeyword::RevertLayer,
        ) => {
            if id.is_inherited() {
                Effective::Inherit
            } else {
                Effective::Initial
            }
        }
    }
}

fn resolve_pending_var(
    target_id: PropertyId,
    original_property: &str,
    tokens: &[helix_css::ComponentValue],
    vars: &CustomPropertyMap,
) -> ResolvedSlot {
    let Some(substituted) = substitute_var_references(tokens, vars) else {
        return ResolvedSlot::Wide(CssWideKeyword::Unset);
    };
    if let Some(expanded) = PropertyRegistry::parse_and_expand(original_property, &substituted) {
        if let Some(found) = expanded.into_iter().find(|e| e.id == target_id) {
            return match found.value {
                ParsedPropertyValue::Wide(kw) => ResolvedSlot::Wide(kw),
                ParsedPropertyValue::Specified(spec) => ResolvedSlot::Specified(spec),
                ParsedPropertyValue::PendingSubstitution { .. } => {
                    ResolvedSlot::Wide(CssWideKeyword::Unset)
                }
            };
        }
    }
    ResolvedSlot::Wide(CssWideKeyword::Unset)
}

fn apply_color(
    slot: &ResolvedSlot,
    parent_val: Color,
    initial: Color,
    current_color: Color,
) -> Color {
    let prop_id = if initial == Color::TRANSPARENT {
        PropertyId::BackgroundColor
    } else {
        PropertyId::Color
    };
    match effective_spec(slot, prop_id) {
        Effective::Inherit => parent_val,
        Effective::Value(SpecifiedValue::Color(CssColor::Rgba(c))) => *c,
        Effective::Value(SpecifiedValue::Color(CssColor::CurrentColor)) => current_color,
        Effective::Initial | Effective::Value(_) => initial,
    }
}

fn apply_font_size(slot: &ResolvedSlot, parent_px: f32, root_px: f32, viewport: Viewport) -> f32 {
    match effective_spec(slot, PropertyId::FontSize) {
        Effective::Initial => 16.0,
        Effective::Value(SpecifiedValue::FontSize(fs)) => match fs {
            FontSizeValue::LengthPercentage(LengthPercentage::Length(l)) => {
                resolve_length(*l, parent_px, root_px, viewport)
            }
            FontSizeValue::LengthPercentage(LengthPercentage::Percentage(p)) => {
                parent_px * (*p / 100.0)
            }
            FontSizeValue::XxSmall => 9.0,
            FontSizeValue::XSmall => 10.0,
            FontSizeValue::Small => 13.0,
            FontSizeValue::Medium => 16.0,
            FontSizeValue::Large => 18.0,
            FontSizeValue::XLarge => 24.0,
            FontSizeValue::XxLarge => 32.0,
            FontSizeValue::Smaller => parent_px / 1.2,
            FontSizeValue::Larger => parent_px * 1.2,
        },
        Effective::Inherit | Effective::Value(_) => parent_px,
    }
}

#[allow(clippy::cast_sign_loss)]
fn apply_font_weight(slot: &ResolvedSlot, parent_w: u16) -> u16 {
    match effective_spec(slot, PropertyId::FontWeight) {
        Effective::Initial => 400,
        Effective::Value(SpecifiedValue::FontWeight(fw)) => match fw {
            FontWeightValue::Number(n) => n.clamp(1.0, 1000.0).round() as u16,
            FontWeightValue::Normal => 400,
            FontWeightValue::Bold => 700,
            FontWeightValue::Bolder => match parent_w {
                0..=349 => 400,
                350..=549 => 700,
                _ => 900,
            },
            FontWeightValue::Lighter => match parent_w {
                0..=549 => 100,
                550..=749 => 400,
                _ => 700,
            },
        },
        Effective::Inherit | Effective::Value(_) => parent_w,
    }
}

fn apply_line_height(
    slot: &ResolvedSlot,
    parent_lh: ComputedLineHeight,
    elem_font: f32,
    root_font: f32,
    viewport: Viewport,
) -> ComputedLineHeight {
    match effective_spec(slot, PropertyId::LineHeight) {
        Effective::Initial => ComputedLineHeight::Normal,
        Effective::Value(SpecifiedValue::LineHeight(lh)) => match lh {
            LineHeightValue::Normal => ComputedLineHeight::Normal,
            LineHeightValue::Number(n) => ComputedLineHeight::Number(*n),
            LineHeightValue::LengthPercentage(LengthPercentage::Length(l)) => {
                ComputedLineHeight::Px(resolve_length(*l, elem_font, root_font, viewport))
            }
            LineHeightValue::LengthPercentage(LengthPercentage::Percentage(p)) => {
                ComputedLineHeight::Px(elem_font * (*p / 100.0))
            }
        },
        Effective::Inherit | Effective::Value(_) => parent_lh,
    }
}

fn apply_size(
    specs: &BTreeMap<PropertyId, ResolvedSlot>,
    id: PropertyId,
    parent_val: ComputedSize,
    elem_font: f32,
    root_font: f32,
    viewport: Viewport,
    dest: &mut ComputedSize,
) {
    let Some(slot) = specs.get(&id) else {
        return;
    };
    match effective_spec(slot, id) {
        Effective::Value(SpecifiedValue::Size(sv)) => {
            *dest = ComputedSize::from_specified(*sv, elem_font, root_font, viewport);
        }
        Effective::Inherit => *dest = parent_val,
        Effective::Initial | Effective::Value(_) => {}
    }
}
