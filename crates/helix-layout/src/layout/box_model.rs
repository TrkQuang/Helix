//! CSS 2.2 §10 & Box Sizing 3 box-model solver (definite vs indefinite containing blocks).

use helix_core::EdgeSizes;
use helix_css::BoxSizingValue;
use helix_style::{
    ComputedLengthPercentage, ComputedLengthPercentageAuto, ComputedSize, ComputedStyle,
};

/// Resolves a computed `padding` array against an optional definite containing-block width.
pub fn resolve_padding(style: &ComputedStyle, cb_width: Option<f32>) -> EdgeSizes {
    let resolve = |lp: ComputedLengthPercentage| match lp {
        ComputedLengthPercentage::Px(px) => px.max(0.0),
        ComputedLengthPercentage::Percentage(p) => {
            cb_width.map_or(0.0, |w| (w * (p / 100.0)).max(0.0))
        }
    };
    EdgeSizes::new(
        resolve(style.reset.padding[0]),
        resolve(style.reset.padding[1]),
        resolve(style.reset.padding[2]),
        resolve(style.reset.padding[3]),
    )
}

/// Resolves border edge widths from computed style.
pub fn resolve_border(style: &ComputedStyle) -> EdgeSizes {
    EdgeSizes::new(
        style.reset.border_width[0].max(0.0),
        style.reset.border_width[1].max(0.0),
        style.reset.border_width[2].max(0.0),
        style.reset.border_width[3].max(0.0),
    )
}

/// Resolves a single margin component against an optional definite containing-block width.
/// Returns `None` for `margin: auto`.
pub fn resolve_margin_value(m: ComputedLengthPercentageAuto, cb_width: Option<f32>) -> Option<f32> {
    match m {
        ComputedLengthPercentageAuto::Auto => None,
        ComputedLengthPercentageAuto::Px(px) => Some(px),
        ComputedLengthPercentageAuto::Percentage(p) => cb_width.map(|w| w * (p / 100.0)),
    }
}

/// Converts a specified size to a content-box size under `content-box` or `border-box`.
pub fn resolve_size_to_content(
    size: ComputedSize,
    cb_size: Option<f32>,
    box_sizing: BoxSizingValue,
    edge_sum: f32,
) -> Option<f32> {
    let raw = match size {
        ComputedSize::Auto | ComputedSize::None => return None,
        ComputedSize::Px(px) => px,
        ComputedSize::Percentage(p) => cb_size? * (p / 100.0),
    };
    let content = match box_sizing {
        BoxSizingValue::ContentBox => raw,
        BoxSizingValue::BorderBox => raw - edge_sum,
    };
    Some(content.max(0.0))
}

/// Clamps a candidate content-box dimension by `min` and `max` constraints (`min` wins over `max`).
pub fn clamp_content_size(val: f32, min_size: Option<f32>, max_size: Option<f32>) -> f32 {
    let mut out = val;
    if let Some(max) = max_size {
        out = out.min(max);
    }
    if let Some(min) = min_size {
        out = out.max(min);
    }
    out.max(0.0)
}

/// Result of solving horizontal block-level box geometry per CSS 2.2 §10.3.3.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HorizontalBoxSolution {
    /// Final content-box width.
    pub content_width: f32,
    /// Resolved left margin (including `auto`).
    pub margin_left: f32,
    /// Resolved right margin (including `auto`).
    pub margin_right: f32,
}

/// Solves CSS 2.2 §10.3.3 block-level non-replaced horizontal width and auto margins.
pub fn solve_block_horizontal(
    style: &ComputedStyle,
    cb_width: f32,
    padding: EdgeSizes,
    border: EdgeSizes,
) -> HorizontalBoxSolution {
    let edge_h = padding.horizontal_sum() + border.horizontal_sum();
    let mut width = resolve_size_to_content(
        style.reset.width,
        Some(cb_width),
        style.reset.box_sizing,
        edge_h,
    );
    let min_w = resolve_size_to_content(
        style.reset.min_width,
        Some(cb_width),
        style.reset.box_sizing,
        edge_h,
    );
    let max_w = resolve_size_to_content(
        style.reset.max_width,
        Some(cb_width),
        style.reset.box_sizing,
        edge_h,
    );
    if let Some(w) = width {
        width = Some(clamp_content_size(w, min_w, max_w));
    }

    let mut ml = resolve_margin_value(style.reset.margin[3], Some(cb_width));
    let mut mr = resolve_margin_value(style.reset.margin[1], Some(cb_width));

    let underflow =
        cb_width - edge_h - width.unwrap_or(0.0) - ml.unwrap_or(0.0) - mr.unwrap_or(0.0);

    match (width, ml, mr) {
        (Some(_), Some(_), Some(_)) => {
            // Overconstrained in LTR: adjust margin-right.
            mr = Some(mr.unwrap_or(0.0) + underflow);
        }
        (Some(_), None, Some(_)) => {
            ml = Some(underflow);
        }
        (Some(_), Some(_), None) => {
            mr = Some(underflow);
        }
        (Some(_), None, None) => {
            if underflow >= 0.0 {
                ml = Some(underflow / 2.0);
                mr = Some(underflow / 2.0);
            } else {
                ml = Some(0.0);
                mr = Some(underflow);
            }
        }
        (None, _, _) => {
            let left_m = ml.unwrap_or(0.0);
            let right_m = mr.unwrap_or(0.0);
            let raw_w = (cb_width - edge_h - left_m - right_m).max(0.0);
            let clamped = clamp_content_size(raw_w, min_w, max_w);
            width = Some(clamped);
            ml = Some(left_m);
            mr = Some(right_m);
            // If min/max changed auto width, re-center if both margins were originally auto.
            let diff = cb_width - edge_h - clamped - left_m - right_m;
            if style.reset.margin[3] == ComputedLengthPercentageAuto::Auto
                && style.reset.margin[1] == ComputedLengthPercentageAuto::Auto
                && diff > 0.0
            {
                ml = Some(diff / 2.0);
                mr = Some(diff / 2.0);
            }
        }
    }

    HorizontalBoxSolution {
        content_width: width.unwrap_or(0.0).max(0.0),
        margin_left: ml.unwrap_or(0.0),
        margin_right: mr.unwrap_or(0.0),
    }
}

/// Resolves an optional definite vertical content height against `cb_height`.
/// Per CSS 2.2 §10.5, percentage heights resolve to `None` (`auto`) when `cb_height` is `None`.
pub fn resolve_definite_content_height(
    style: &ComputedStyle,
    cb_height: Option<f32>,
    padding: EdgeSizes,
    border: EdgeSizes,
) -> Option<f32> {
    let edge_v = padding.vertical_sum() + border.vertical_sum();
    let h = resolve_size_to_content(
        style.reset.height,
        cb_height,
        style.reset.box_sizing,
        edge_v,
    )?;
    let min_h = resolve_size_to_content(
        style.reset.min_height,
        cb_height,
        style.reset.box_sizing,
        edge_v,
    );
    let max_h = resolve_size_to_content(
        style.reset.max_height,
        cb_height,
        style.reset.box_sizing,
        edge_v,
    );
    Some(clamp_content_size(h, min_h, max_h))
}
