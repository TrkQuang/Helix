//! CPU-based software rasterizer executing backend-agnostic [`DisplayList`] commands.

use helix_core::{Color, HelixError, Rect};

use crate::display_list::{BorderRadii, DisplayList, PaintCommand, TextPaintRun};
use crate::limits::{PaintLimits, PaintStats};
use crate::raster::border::rasterize_border;
use crate::raster::geometry::{rounded_rect_coverage, ClipStack, TransformStack};
use crate::raster::pixel_buffer::PixelBuffer;
use crate::text::TextShaper;

struct LayerFrame {
    buf: PixelBuffer,
    origin_x: i32,
    origin_y: i32,
    opacity: f32,
    clip_snapshot: ClipStack,
    transform_snapshot: TransformStack,
    bytes: usize,
}

/// Pure-Rust, `#![forbid(unsafe_code)]`, deterministic CPU software rasterizer.
#[derive(Copy, Clone, Debug, Default)]
pub struct SoftwareRasterizer;

impl SoftwareRasterizer {
    /// Creates a new stateless software rasterizer.
    pub const fn new() -> Self {
        Self
    }

    /// Rasterizes `display_list` into a `width × height` RGBA8 [`PixelBuffer`].
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] if dimensions, clip/transform depth,
    /// temporary layer/glyph-cache bytes, or rasterization operation ceilings are exceeded.
    #[allow(
        clippy::too_many_lines,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss
    )]
    pub fn rasterize(
        &self,
        display_list: &DisplayList,
        width: u32,
        height: u32,
        clear_color: Color,
        shaper: &dyn TextShaper,
        limits: PaintLimits,
    ) -> Result<(PixelBuffer, PaintStats), HelixError> {
        let mut active_buf = PixelBuffer::new(width, height, clear_color, limits)?;
        let mut stats = PaintStats {
            display_items: display_list.len(),
            stacking_contexts: display_list.stacking_context_count(),
            display_list_bytes: display_list.memory_bytes(),
            pixel_buffer_bytes: active_buf.memory_bytes(),
            ..PaintStats::default()
        };

        let mut clip_stack = ClipStack::new(width, height);
        let mut transform_stack = TransformStack::new();
        let mut layers: Vec<LayerFrame> = Vec::new();
        let mut temp_bytes = 0_usize;

        for item in display_list.items() {
            match &item.command {
                PaintCommand::SolidColor { color } => {
                    let full = Rect::new(
                        0.0,
                        0.0,
                        active_buf.width() as f32,
                        active_buf.height() as f32,
                    );
                    fill_rect(
                        &mut active_buf,
                        &clip_stack,
                        full,
                        BorderRadii::ZERO,
                        *color,
                        limits,
                        &mut stats,
                    )?;
                }
                PaintCommand::FillRect { rect, color } => {
                    let tx_rect = transform_stack.current().apply_rect(*rect);
                    fill_rect(
                        &mut active_buf,
                        &clip_stack,
                        tx_rect,
                        BorderRadii::ZERO,
                        *color,
                        limits,
                        &mut stats,
                    )?;
                }
                PaintCommand::FillRoundedRect { rect, radii, color } => {
                    let tx = transform_stack.current();
                    let tx_rect = tx.apply_rect(*rect);
                    let scaled_r = scale_radii(*radii, tx.scale_x.abs(), tx.scale_y.abs());
                    fill_rect(
                        &mut active_buf,
                        &clip_stack,
                        tx_rect,
                        scaled_r,
                        *color,
                        limits,
                        &mut stats,
                    )?;
                }
                PaintCommand::StrokeRect {
                    rect,
                    width: stroke_w,
                    color,
                } => {
                    let tx = transform_stack.current();
                    let tx_rect = tx.apply_rect(*rect);
                    let sw = (*stroke_w * tx.scale_x.abs().max(tx.scale_y.abs())).max(0.0);
                    if sw.is_finite() && sw > 0.0 {
                        let inner = Rect::new(
                            tx_rect.origin.x + sw,
                            tx_rect.origin.y + sw,
                            (tx_rect.size.width - 2.0 * sw).max(0.0),
                            (tx_rect.size.height - 2.0 * sw).max(0.0),
                        );
                        let side = crate::display_list::BorderSide {
                            width: sw,
                            style: helix_css::BorderStyleValue::Solid,
                            color: *color,
                        };
                        rasterize_border(
                            &mut active_buf,
                            &clip_stack,
                            tx_rect,
                            inner,
                            crate::display_list::BorderSpec {
                                top: side,
                                right: side,
                                bottom: side,
                                left: side,
                                radii: BorderRadii::ZERO,
                            },
                            limits,
                            &mut stats,
                        )?;
                    }
                }
                PaintCommand::FillBorder {
                    border_rect,
                    padding_rect,
                    spec,
                } => {
                    let tx = transform_stack.current();
                    let b_rect = tx.apply_rect(*border_rect);
                    let p_rect = tx.apply_rect(*padding_rect);
                    let scaled_spec = crate::display_list::BorderSpec {
                        top: scale_side(spec.top, tx.scale_y.abs()),
                        right: scale_side(spec.right, tx.scale_x.abs()),
                        bottom: scale_side(spec.bottom, tx.scale_y.abs()),
                        left: scale_side(spec.left, tx.scale_x.abs()),
                        radii: scale_radii(spec.radii, tx.scale_x.abs(), tx.scale_y.abs()),
                    };
                    rasterize_border(
                        &mut active_buf,
                        &clip_stack,
                        b_rect,
                        p_rect,
                        scaled_spec,
                        limits,
                        &mut stats,
                    )?;
                }
                PaintCommand::DrawText(run) => {
                    let tx = transform_stack.current();
                    let tx_run = transform_text_run(run, tx);
                    rasterize_text_run(
                        &mut active_buf,
                        &clip_stack,
                        &tx_run,
                        shaper,
                        limits,
                        &mut temp_bytes,
                        &mut stats,
                    )?;
                }
                PaintCommand::PushClip(region) => {
                    let tx = transform_stack.current();
                    let scaled = crate::display_list::ClipRegion {
                        rect: tx.apply_rect(region.rect),
                        radii: scale_radii(region.radii, tx.scale_x.abs(), tx.scale_y.abs()),
                    };
                    clip_stack.push(scaled, limits)?;
                    stats.clips_pushed += 1;
                }
                PaintCommand::PopClip => {
                    clip_stack.pop();
                }
                PaintCommand::PushTransform(tx) => {
                    transform_stack.push(*tx, limits)?;
                }
                PaintCommand::PopTransform => {
                    transform_stack.pop();
                }
                PaintCommand::BeginLayer { bounds, opacity } => {
                    stats.layers_pushed += 1;
                    let tx_bounds = transform_stack.current().apply_rect(*bounds);
                    let clamped = clip_stack
                        .clip_pixel_bounds(tx_bounds)
                        .unwrap_or((0, 0, 1, 1));
                    let lw = clamped.2.saturating_sub(clamped.0).max(1);
                    let lh = clamped.3.saturating_sub(clamped.1).max(1);
                    let layer_bytes = limits.check_image_dimensions(lw, lh)?;
                    let next_temp = temp_bytes.saturating_add(layer_bytes);
                    limits.check_temporary_bytes(next_temp)?;
                    temp_bytes = next_temp;
                    stats.peak_temporary_bytes = stats.peak_temporary_bytes.max(temp_bytes);

                    let layer_buf = PixelBuffer::new(lw, lh, Color::TRANSPARENT, limits)?;
                    let ox = clamped.0 as i32;
                    let oy = clamped.1 as i32;
                    let prev_buf = std::mem::replace(&mut active_buf, layer_buf);
                    let prev_clip = std::mem::replace(&mut clip_stack, ClipStack::new(lw, lh));
                    let prev_parent_tx = transform_stack.current();
                    let prev_tx = std::mem::take(&mut transform_stack);
                    transform_stack.push(
                        crate::display_list::Transform2D::translate(-ox as f32, -oy as f32)
                            .then(prev_parent_tx),
                        limits,
                    )?;
                    layers.push(LayerFrame {
                        buf: prev_buf,
                        origin_x: ox,
                        origin_y: oy,
                        opacity: opacity.clamp(0.0, 1.0),
                        clip_snapshot: prev_clip,
                        transform_snapshot: prev_tx,
                        bytes: layer_bytes,
                    });
                }
                PaintCommand::EndLayer => {
                    if let Some(frame) = layers.pop() {
                        let finished_layer = std::mem::replace(&mut active_buf, frame.buf);
                        clip_stack = frame.clip_snapshot;
                        transform_stack = frame.transform_snapshot;
                        composite_layer(
                            &mut active_buf,
                            &finished_layer,
                            &clip_stack,
                            frame.origin_x,
                            frame.origin_y,
                            frame.opacity,
                            limits,
                            &mut stats,
                        )?;
                        temp_bytes = temp_bytes.saturating_sub(frame.bytes);
                    }
                }
            }
        }

        // Flush any unbalanced layers gracefully rather than dropping pixels or panicking.
        while let Some(frame) = layers.pop() {
            let finished_layer = std::mem::replace(&mut active_buf, frame.buf);
            clip_stack = frame.clip_snapshot;
            composite_layer(
                &mut active_buf,
                &finished_layer,
                &clip_stack,
                frame.origin_x,
                frame.origin_y,
                frame.opacity,
                limits,
                &mut stats,
            )?;
            temp_bytes = temp_bytes.saturating_sub(frame.bytes);
        }

        Ok((active_buf, stats))
    }
}

fn fill_rect(
    buf: &mut PixelBuffer,
    clip: &ClipStack,
    rect: Rect,
    radii: BorderRadii,
    color: Color,
    limits: PaintLimits,
    stats: &mut PaintStats,
) -> Result<(), HelixError> {
    if color.a == 0 {
        return Ok(());
    }
    let Some((x0, y0, x1, y1)) = clip.clip_pixel_bounds(rect) else {
        return Ok(());
    };
    let is_sharp = radii.is_zero() && !clip.has_rounded_clips();
    if is_sharp {
        // Fast path: axis-aligned unrounded rect inside rectangular clip.
        let is_opaque = color.a == 255;
        let row_ops = (x1 - x0) as usize;
        for y in y0..y1 {
            stats.raster_ops = stats.raster_ops.saturating_add(row_ops);
            limits.check_raster_ops(stats.raster_ops)?;
            if is_opaque {
                for x in x0..x1 {
                    buf.set_pixel(x, y, color);
                }
            } else {
                for x in x0..x1 {
                    buf.blend_pixel(x, y, color, 1.0);
                }
            }
        }
        return Ok(());
    }

    let norm_r = radii.normalized(rect.size.width, rect.size.height);
    let has_round_clip = clip.has_rounded_clips();
    for y in y0..y1 {
        let fy = y as f32;
        for x in x0..x1 {
            stats.raster_ops += 1;
            if stats.raster_ops.is_multiple_of(4096) {
                limits.check_raster_ops(stats.raster_ops)?;
            }
            let fx = x as f32;
            let cov = rounded_rect_coverage(fx, fy, rect, norm_r);
            if cov <= 0.0 {
                continue;
            }
            let clip_cov = if has_round_clip {
                clip.rounded_coverage(fx, fy)
            } else {
                1.0
            };
            let total = cov * clip_cov;
            if total > 0.0 {
                buf.blend_pixel(x, y, color, total);
            }
        }
    }
    limits.check_raster_ops(stats.raster_ops)
}

#[allow(
    clippy::too_many_arguments,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
fn rasterize_text_run(
    buf: &mut PixelBuffer,
    clip: &ClipStack,
    run: &TextPaintRun,
    shaper: &dyn TextShaper,
    limits: PaintLimits,
    temp_bytes: &mut usize,
    stats: &mut PaintStats,
) -> Result<(), HelixError> {
    if run.text.is_empty() || run.color.a == 0 {
        return Ok(());
    }
    let glyphs = shaper.shape_and_rasterize(run, limits, temp_bytes)?;
    stats.peak_temporary_bytes = stats.peak_temporary_bytes.max(*temp_bytes);
    stats.text_runs_painted += 1;
    let has_round_clip = clip.has_rounded_clips();
    let clip_r = clip.current_rect();

    for glyph in glyphs {
        if glyph.width == 0 || glyph.height == 0 || !glyph.x.is_finite() || !glyph.y.is_finite() {
            continue;
        }
        stats.glyphs_rasterized += 1;
        let gx = glyph.x.round() as i32;
        let gy = glyph.y.round() as i32;
        for row in 0..glyph.height {
            let dst_row_i = gy.saturating_add(row as i32);
            if dst_row_i < 0 || dst_row_i >= buf.height() as i32 {
                continue;
            }
            let py = dst_row_i as u32;
            let fy = py as f32 + 0.5;
            if fy < clip_r.origin.y || fy > clip_r.bottom() {
                continue;
            }
            for col in 0..glyph.width {
                let dst_col_i = gx.saturating_add(col as i32);
                if dst_col_i < 0 || dst_col_i >= buf.width() as i32 {
                    continue;
                }
                let px = dst_col_i as u32;
                let fx = px as f32 + 0.5;
                if fx < clip_r.origin.x || fx > clip_r.right() {
                    continue;
                }
                let a = glyph.alpha[(row as usize) * (glyph.width as usize) + (col as usize)];
                if a == 0 {
                    continue;
                }
                stats.raster_ops += 1;
                if stats.raster_ops.is_multiple_of(4096) {
                    limits.check_raster_ops(stats.raster_ops)?;
                }
                let cov = f32::from(a) / 255.0
                    * if has_round_clip {
                        clip.rounded_coverage(px as f32, py as f32)
                    } else {
                        1.0
                    };
                if cov > 0.0 {
                    buf.blend_pixel(px, py, run.color, cov);
                }
            }
        }
    }
    limits.check_raster_ops(stats.raster_ops)
}

#[allow(
    clippy::too_many_arguments,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
fn composite_layer(
    dst: &mut PixelBuffer,
    src: &PixelBuffer,
    clip: &ClipStack,
    origin_x: i32,
    origin_y: i32,
    opacity: f32,
    limits: PaintLimits,
    stats: &mut PaintStats,
) -> Result<(), HelixError> {
    if opacity <= 0.0 {
        return Ok(());
    }
    let has_round_clip = clip.has_rounded_clips();
    let clip_r = clip.current_rect();
    for ly in 0..src.height() {
        let out_row_i = origin_y.saturating_add(ly as i32);
        if out_row_i < 0 || out_row_i >= dst.height() as i32 {
            continue;
        }
        let dy = out_row_i as u32;
        let fy = dy as f32 + 0.5;
        if fy < clip_r.origin.y || fy > clip_r.bottom() {
            continue;
        }
        for lx in 0..src.width() {
            let out_col_i = origin_x.saturating_add(lx as i32);
            if out_col_i < 0 || out_col_i >= dst.width() as i32 {
                continue;
            }
            let Some(sc) = src.get_pixel(lx, ly) else {
                continue;
            };
            if sc.a == 0 {
                continue;
            }
            let dx = out_col_i as u32;
            let fx = dx as f32 + 0.5;
            if fx < clip_r.origin.x || fx > clip_r.right() {
                continue;
            }
            stats.raster_ops += 1;
            if stats.raster_ops.is_multiple_of(4096) {
                limits.check_raster_ops(stats.raster_ops)?;
            }
            let clip_cov = if has_round_clip {
                clip.rounded_coverage(dx as f32, dy as f32)
            } else {
                1.0
            };
            dst.blend_pixel(dx, dy, sc, opacity * clip_cov);
        }
    }
    limits.check_raster_ops(stats.raster_ops)
}

fn scale_radii(radii: BorderRadii, sx: f32, sy: f32) -> BorderRadii {
    BorderRadii {
        top_left: [radii.top_left[0] * sx, radii.top_left[1] * sy],
        top_right: [radii.top_right[0] * sx, radii.top_right[1] * sy],
        bottom_right: [radii.bottom_right[0] * sx, radii.bottom_right[1] * sy],
        bottom_left: [radii.bottom_left[0] * sx, radii.bottom_left[1] * sy],
    }
}

fn scale_side(
    mut side: crate::display_list::BorderSide,
    scale: f32,
) -> crate::display_list::BorderSide {
    side.width *= scale;
    side
}

fn transform_text_run(run: &TextPaintRun, tx: crate::display_list::Transform2D) -> TextPaintRun {
    let scale = tx.scale_x.abs().max(tx.scale_y.abs());
    let mut out = run.clone();
    out.origin = tx.apply_point(run.origin);
    out.bounds = tx.apply_rect(run.bounds);
    out.baseline *= tx.scale_y.abs();
    out.font_size *= scale;
    out
}
