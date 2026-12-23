//! Resolves Phase 5 rare-data Flexbox, inset, `z-index`, and `vertical-align` properties.

use std::collections::BTreeMap;

use helix_css::{
    FlexBasisValue, LengthPercentage, PropertyId, SpecifiedValue, VerticalAlignValue, ZIndexValue,
};

use crate::computed::{
    resolve_length, ComputedFlexBasis, ComputedLengthPercentage, ComputedLengthPercentageAuto,
    ComputedStyle, ComputedVerticalAlign, FlexStyle, ResetStyle, Viewport, AUTO_INSETS,
    ZERO_BORDER_RADIUS,
};
use crate::inheritance::inherit::{effective_spec, Effective, ResolvedSlot};

#[allow(clippy::too_many_lines)]
pub(crate) fn apply_layout_reset_props(
    parent: &ComputedStyle,
    specs: &BTreeMap<PropertyId, ResolvedSlot>,
    elem_font: f32,
    root_font: f32,
    viewport: Viewport,
    reset: &mut ResetStyle,
) {
    let has_flex = [
        PropertyId::FlexDirection,
        PropertyId::FlexWrap,
        PropertyId::FlexGrow,
        PropertyId::FlexShrink,
        PropertyId::FlexBasis,
        PropertyId::Order,
        PropertyId::JustifyContent,
        PropertyId::AlignItems,
        PropertyId::AlignSelf,
        PropertyId::AlignContent,
        PropertyId::RowGap,
        PropertyId::ColumnGap,
    ]
    .iter()
    .any(|id| specs.contains_key(id));

    if has_flex {
        let mut flex = Box::new(FlexStyle::default());
        if let Some(slot) = specs.get(&PropertyId::FlexDirection) {
            match effective_spec(slot, PropertyId::FlexDirection) {
                Effective::Value(SpecifiedValue::FlexDirection(v)) => flex.direction = *v,
                Effective::Inherit => flex.direction = parent.flex_direction(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::FlexWrap) {
            match effective_spec(slot, PropertyId::FlexWrap) {
                Effective::Value(SpecifiedValue::FlexWrap(v)) => flex.wrap = *v,
                Effective::Inherit => flex.wrap = parent.flex_wrap(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::FlexGrow) {
            match effective_spec(slot, PropertyId::FlexGrow) {
                Effective::Value(SpecifiedValue::Number(v)) => flex.grow = *v,
                Effective::Inherit => flex.grow = parent.flex_grow(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::FlexShrink) {
            match effective_spec(slot, PropertyId::FlexShrink) {
                Effective::Value(SpecifiedValue::Number(v)) => flex.shrink = *v,
                Effective::Inherit => flex.shrink = parent.flex_shrink(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::FlexBasis) {
            match effective_spec(slot, PropertyId::FlexBasis) {
                Effective::Value(SpecifiedValue::FlexBasis(fb)) => {
                    flex.basis = match fb {
                        FlexBasisValue::Content => ComputedFlexBasis::Content,
                        FlexBasisValue::Size(
                            helix_css::SizeValue::Auto | helix_css::SizeValue::None,
                        ) => ComputedFlexBasis::Auto,
                        FlexBasisValue::Size(helix_css::SizeValue::LengthPercentage(
                            LengthPercentage::Length(l),
                        )) => ComputedFlexBasis::Px(resolve_length(
                            *l, elem_font, root_font, viewport,
                        )),
                        FlexBasisValue::Size(helix_css::SizeValue::LengthPercentage(
                            LengthPercentage::Percentage(p),
                        )) => ComputedFlexBasis::Percentage(*p),
                    };
                }
                Effective::Inherit => flex.basis = parent.flex_basis(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::Order) {
            match effective_spec(slot, PropertyId::Order) {
                Effective::Value(SpecifiedValue::Integer(v)) => flex.order = *v,
                Effective::Inherit => flex.order = parent.order(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::JustifyContent) {
            match effective_spec(slot, PropertyId::JustifyContent) {
                Effective::Value(SpecifiedValue::JustifyContent(v)) => flex.justify_content = *v,
                Effective::Inherit => flex.justify_content = parent.justify_content(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::AlignItems) {
            match effective_spec(slot, PropertyId::AlignItems) {
                Effective::Value(SpecifiedValue::AlignItems(v)) => flex.align_items = *v,
                Effective::Inherit => flex.align_items = parent.align_items(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::AlignSelf) {
            match effective_spec(slot, PropertyId::AlignSelf) {
                Effective::Value(SpecifiedValue::AlignSelf(v)) => flex.align_self = *v,
                Effective::Inherit => flex.align_self = parent.align_self(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::AlignContent) {
            match effective_spec(slot, PropertyId::AlignContent) {
                Effective::Value(SpecifiedValue::AlignContent(v)) => flex.align_content = *v,
                Effective::Inherit => flex.align_content = parent.align_content(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::RowGap) {
            match effective_spec(slot, PropertyId::RowGap) {
                Effective::Value(SpecifiedValue::LengthPercentage(v)) => {
                    flex.row_gap = ComputedLengthPercentage::from_specified(
                        *v, elem_font, root_font, viewport,
                    );
                }
                Effective::Inherit => flex.row_gap = parent.row_gap(),
                _ => {}
            }
        }
        if let Some(slot) = specs.get(&PropertyId::ColumnGap) {
            match effective_spec(slot, PropertyId::ColumnGap) {
                Effective::Value(SpecifiedValue::LengthPercentage(v)) => {
                    flex.column_gap = ComputedLengthPercentage::from_specified(
                        *v, elem_font, root_font, viewport,
                    );
                }
                Effective::Inherit => flex.column_gap = parent.column_gap(),
                _ => {}
            }
        }
        reset.flex = Some(flex);
    }

    let inset_ids = [
        PropertyId::Top,
        PropertyId::Right,
        PropertyId::Bottom,
        PropertyId::Left,
    ];
    if inset_ids.iter().any(|id| specs.contains_key(id)) {
        let mut insets = AUTO_INSETS;
        for (idx, id) in inset_ids.into_iter().enumerate() {
            if let Some(slot) = specs.get(&id) {
                match effective_spec(slot, id) {
                    Effective::Value(SpecifiedValue::LengthPercentageAuto(v)) => {
                        insets[idx] = ComputedLengthPercentageAuto::from_specified(
                            *v, elem_font, root_font, viewport,
                        );
                    }
                    Effective::Inherit => insets[idx] = parent.insets()[idx],
                    _ => {}
                }
            }
        }
        reset.insets = Some(Box::new(insets));
    }

    if let Some(slot) = specs.get(&PropertyId::ZIndex) {
        match effective_spec(slot, PropertyId::ZIndex) {
            Effective::Value(SpecifiedValue::ZIndex(ZIndexValue::Integer(v))) => {
                reset.z_index = Some(*v);
            }
            Effective::Inherit => reset.z_index = parent.z_index(),
            _ => reset.z_index = None,
        }
    }

    if let Some(slot) = specs.get(&PropertyId::VerticalAlign) {
        match effective_spec(slot, PropertyId::VerticalAlign) {
            Effective::Value(SpecifiedValue::VerticalAlign(va)) => {
                reset.vertical_align = match va {
                    VerticalAlignValue::Baseline => ComputedVerticalAlign::Baseline,
                    VerticalAlignValue::Top => ComputedVerticalAlign::Top,
                    VerticalAlignValue::Middle => ComputedVerticalAlign::Middle,
                    VerticalAlignValue::Bottom => ComputedVerticalAlign::Bottom,
                    VerticalAlignValue::TextTop => ComputedVerticalAlign::TextTop,
                    VerticalAlignValue::TextBottom => ComputedVerticalAlign::TextBottom,
                    VerticalAlignValue::Sub => ComputedVerticalAlign::Sub,
                    VerticalAlignValue::Super => ComputedVerticalAlign::Super,
                    VerticalAlignValue::LengthPercentage(LengthPercentage::Length(l)) => {
                        ComputedVerticalAlign::Px(resolve_length(
                            *l, elem_font, root_font, viewport,
                        ))
                    }
                    VerticalAlignValue::LengthPercentage(LengthPercentage::Percentage(p)) => {
                        ComputedVerticalAlign::Percentage(*p)
                    }
                };
            }
            Effective::Inherit => reset.vertical_align = parent.vertical_align(),
            _ => reset.vertical_align = ComputedVerticalAlign::Baseline,
        }
    }

    let radius_ids = [
        PropertyId::BorderTopLeftRadius,
        PropertyId::BorderTopRightRadius,
        PropertyId::BorderBottomRightRadius,
        PropertyId::BorderBottomLeftRadius,
    ];
    if radius_ids.iter().any(|id| specs.contains_key(id)) {
        let mut radii = ZERO_BORDER_RADIUS;
        for (idx, id) in radius_ids.into_iter().enumerate() {
            if let Some(slot) = specs.get(&id) {
                match effective_spec(slot, id) {
                    Effective::Value(SpecifiedValue::BorderRadiusCorner(c)) => {
                        radii[idx][0] = ComputedLengthPercentage::from_specified(
                            c.horizontal,
                            elem_font,
                            root_font,
                            viewport,
                        );
                        radii[idx][1] = ComputedLengthPercentage::from_specified(
                            c.vertical, elem_font, root_font, viewport,
                        );
                    }
                    Effective::Inherit => radii[idx] = parent.border_radius()[idx],
                    _ => {}
                }
            }
        }
        reset.border_radius = Some(Box::new(radii));
    }
}
