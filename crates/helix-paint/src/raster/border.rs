//! Mitered 4-side CSS border rasterizer supporting rounded corners and border styles.

use helix_core::{Color, HelixError, Rect};
use helix_css::BorderStyleValue;

use crate::display_list::{BorderSide, BorderSpec};
use crate::limits::{PaintLimits, PaintStats};
use crate::raster::geometry::{rounded_rect_coverage, ClipStack};
use crate::raster::pixel_buffer::PixelBuffer;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

/// Rasterizes a CSS 4-side border ring between `border_rect` and `padding_rect`.
///
/// Uses outer-minus-inner rounded SDF coverage and diagonal miter half-planes so
/// differing side colors/alphas meet cleanly without rectangular overlap seams.
#[allow(clippy::too_many_lines)]
pub(crate) fn rasterize_border(
    buf: &mut PixelBuffer,
    clip: &ClipStack,
    border_rect: Rect,
    padding_rect: Rect,
    spec: BorderSpec,
    limits: PaintLimits,
    stats: &mut PaintStats,
) -> Result<(), HelixError> {
    let Some((x0, y0, x1, y1)) = clip.clip_pixel_bounds(border_rect) else {
        return Ok(());
    };
    let outer_r = spec
        .radii
        .normalized(border_rect.size.width, border_rect.size.height);
    let inner_r = outer_r
        .deflate(
            spec.top.width,
            spec.right.width,
            spec.bottom.width,
            spec.left.width,
        )
        .normalized(padding_rect.size.width, padding_rect.size.height);
    let has_round_clip = clip.has_rounded_clips();

    let bx0 = border_rect.origin.x;
    let by0 = border_rect.origin.y;
    let bx1 = border_rect.right();
    let by1 = border_rect.bottom();
    let px0 = padding_rect.origin.x;
    let py0 = padding_rect.origin.y;
    let px1 = padding_rect.right();
    let py1 = padding_rect.bottom();

    let is_uniform_solid = outer_r.is_zero()
        && spec.top.is_visible()
        && spec.right.is_visible()
        && spec.bottom.is_visible()
        && spec.left.is_visible()
        && spec.top.style == BorderStyleValue::Solid
        && spec.right.style == BorderStyleValue::Solid
        && spec.bottom.style == BorderStyleValue::Solid
        && spec.left.style == BorderStyleValue::Solid
        && spec.top.color == spec.right.color
        && spec.top.color == spec.bottom.color
        && spec.top.color == spec.left.color;

    for y in y0..y1 {
        let fy = y as f32;
        let cy = fy + 0.5;
        for x in x0..x1 {
            stats.raster_ops += 1;
            if stats.raster_ops.is_multiple_of(4096) {
                limits.check_raster_ops(stats.raster_ops)?;
            }
            let fx = x as f32;
            let cx = fx + 0.5;

            let outer_cov = rounded_rect_coverage(fx, fy, border_rect, outer_r);
            if outer_cov <= 0.0 {
                continue;
            }
            let inner_cov = if padding_rect.size.width > 0.0 && padding_rect.size.height > 0.0 {
                rounded_rect_coverage(fx, fy, padding_rect, inner_r)
            } else {
                0.0
            };
            let ring_cov = (outer_cov - inner_cov).clamp(0.0, 1.0);
            if ring_cov <= 0.0 {
                continue;
            }

            let clip_cov = if has_round_clip {
                clip.rounded_coverage(fx, fy)
            } else {
                1.0
            };
            if clip_cov <= 0.0 {
                continue;
            }

            if is_uniform_solid {
                buf.blend_pixel(x, y, spec.top.color, ring_cov * clip_cov);
                continue;
            }

            let side = classify_side(cx, cy, bx0, by0, bx1, by1, px0, py0, px1, py1);
            let (side_spec, dist_along, dist_from_outer, total_width) = match side {
                Side::Top => (spec.top, cx - bx0, cy - by0, spec.top.width),
                Side::Right => (spec.right, cy - by0, bx1 - cx, spec.right.width),
                Side::Bottom => (spec.bottom, cx - bx0, by1 - cy, spec.bottom.width),
                Side::Left => (spec.left, cy - by0, cx - bx0, spec.left.width),
            };
            if !side_spec.is_visible() {
                continue;
            }
            if let Some(color) =
                style_pixel_color(side, side_spec, dist_along, dist_from_outer, total_width)
            {
                buf.blend_pixel(x, y, color, ring_cov * clip_cov);
            }
        }
    }
    limits.check_raster_ops(stats.raster_ops)
}

#[allow(clippy::too_many_arguments)]
fn classify_side(
    x: f32,
    y: f32,
    bx0: f32,
    by0: f32,
    bx1: f32,
    by1: f32,
    px0: f32,
    py0: f32,
    px1: f32,
    py1: f32,
) -> Side {
    let w_top = (py0 - by0).max(0.0);
    let w_bot = (by1 - py1).max(0.0);
    let w_left = (px0 - bx0).max(0.0);
    let w_right = (bx1 - px1).max(0.0);

    // Distance normalized into each side's band picks the exact diagonal miter half-plane.
    let top_d = if w_top > 0.0 {
        (y - by0) / w_top
    } else {
        f32::INFINITY
    };
    let bot_d = if w_bot > 0.0 {
        (by1 - y) / w_bot
    } else {
        f32::INFINITY
    };
    let left_d = if w_left > 0.0 {
        (x - bx0) / w_left
    } else {
        f32::INFINITY
    };
    let right_d = if w_right > 0.0 {
        (bx1 - x) / w_right
    } else {
        f32::INFINITY
    };

    let mut best = (Side::Top, top_d);
    if right_d < best.1 {
        best = (Side::Right, right_d);
    }
    if bot_d < best.1 {
        best = (Side::Bottom, bot_d);
    }
    if left_d < best.1 {
        best = (Side::Left, left_d);
    }
    best.0
}

fn style_pixel_color(
    side: Side,
    spec: BorderSide,
    dist_along: f32,
    dist_from_outer: f32,
    width: f32,
) -> Option<Color> {
    match spec.style {
        BorderStyleValue::None | BorderStyleValue::Hidden => None,
        BorderStyleValue::Solid => Some(spec.color),
        BorderStyleValue::Dashed => {
            let dash = (width * 3.0).max(2.0);
            let gap = (width * 2.0).max(2.0);
            let phase = dist_along.rem_euclid(dash + gap);
            (phase < dash).then_some(spec.color)
        }
        BorderStyleValue::Dotted => {
            let dot = width.max(1.0);
            let phase = dist_along.rem_euclid(dot * 2.0);
            (phase < dot).then_some(spec.color)
        }
        BorderStyleValue::Double => {
            if width < 3.0 {
                return Some(spec.color);
            }
            let third = width / 3.0;
            (dist_from_outer <= third || dist_from_outer >= width - third).then_some(spec.color)
        }
        BorderStyleValue::Groove | BorderStyleValue::Ridge => {
            let outer_dark = matches!(spec.style, BorderStyleValue::Groove);
            let is_outer = dist_from_outer < width * 0.5;
            let is_tl = matches!(side, Side::Top | Side::Left);
            let darken = if is_outer {
                outer_dark == is_tl
            } else {
                outer_dark != is_tl
            };
            Some(shade_color(spec.color, darken))
        }
        BorderStyleValue::Inset | BorderStyleValue::Outset => {
            let is_tl = matches!(side, Side::Top | Side::Left);
            let darken = if matches!(spec.style, BorderStyleValue::Inset) {
                is_tl
            } else {
                !is_tl
            };
            Some(shade_color(spec.color, darken))
        }
    }
}

#[allow(clippy::cast_sign_loss)]
fn shade_color(c: Color, darken: bool) -> Color {
    let f = if darken { 0.65_f32 } else { 1.35_f32 };
    let adj = |v: u8| (f32::from(v) * f).round().clamp(0.0, 255.0) as u8;
    Color::rgba(adj(c.r), adj(c.g), adj(c.b), c.a)
}
