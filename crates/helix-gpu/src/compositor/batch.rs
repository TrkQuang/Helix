//! Compiles backend-agnostic `DisplayList` commands into batched GPU draw operations.
//!
//! Strictly distinguishes CSS `StackingContext`s (already flattened by `helix-paint`)
//! from GPU `CompositingLayer`s (allocated ONLY for `BeginLayer`/`EndLayer`).
//! Rectangular clips map directly to hardware `set_scissor_rect` with zero offscreen textures.

use helix_core::{Color, Rect};
use helix_paint::{
    BorderRadii, BorderSide, BorderSpec, ClipRegion, DisplayList, PaintCommand, TextPaintRun,
    TextShaper, Transform2D,
};

use crate::error::GpuError;
use crate::limits::GpuLimits;
use crate::upload::{border_style_code, ByteWriter, GpuRoundedClip, MAX_ROUNDED_CLIPS};

/// Hardware integer scissor rectangle `[x, y, width, height]` in target pixel space.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ScissorRect {
    /// Left X pixel coordinate.
    pub x: u32,
    /// Top Y pixel coordinate.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl ScissorRect {
    /// Computes the clamped integer scissor rectangle for `clip` within `target_w × target_h`.
    #[allow(clippy::cast_sign_loss)]
    pub fn from_rect(clip: Rect, target_w: u32, target_h: u32) -> Option<Self> {
        if !is_finite_non_empty(clip) {
            return None;
        }
        let max_w = target_w as f32;
        let max_h = target_h as f32;
        let x0 = clip.origin.x.floor().clamp(0.0, max_w) as u32;
        let y0 = clip.origin.y.floor().clamp(0.0, max_h) as u32;
        let x1 = clip.right().ceil().clamp(0.0, max_w) as u32;
        let y1 = clip.bottom().ceil().clamp(0.0, max_h) as u32;
        (x0 < x1 && y0 < y1).then_some(Self {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    }
}

/// Range of contiguous glyph instances within the frame's glyph vertex buffer.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum DrawOp {
    /// Instanced draw over `rect_bytes` slice `[start_instance .. start_instance + count]`.
    Rects {
        /// Hardware scissor rect.
        scissor: ScissorRect,
        /// Starting instance index.
        start: u32,
        /// Instance count (`>= 1`).
        count: u32,
    },
    /// Storage-buffer instanced draw over `border_bytes`.
    Borders {
        /// Hardware scissor rect.
        scissor: ScissorRect,
        /// Starting instance index.
        start: u32,
        /// Instance count (`>= 1`).
        count: u32,
    },
    /// Instanced draw over `glyph_bytes`.
    Glyphs {
        /// Hardware scissor rect.
        scissor: ScissorRect,
        /// Starting instance index.
        start: u32,
        /// Instance count (`>= 1`).
        count: u32,
    },
    /// Composites a finished child [`LayerPass`] texture into this pass.
    CompositeLayer {
        /// Hardware scissor rect on the parent target.
        scissor: ScissorRect,
        /// Child layer index in [`CompiledFrame::layers`].
        layer_idx: usize,
        /// Destination `[x, y, width, height]` in parent pixel space.
        dst_rect: [f32; 4],
        /// Group opacity in `0.0..=1.0`.
        opacity: f32,
        /// Rounded clip table start index.
        clip_start: u32,
        /// Rounded clip table entry count.
        clip_count: u32,
    },
}

/// Single GPU render pass targeting either the root surface or an offscreen compositing layer.
#[derive(Clone, Debug)]
pub struct LayerPass {
    /// Target width in pixels.
    pub width: u32,
    /// Target height in pixels.
    pub height: u32,
    /// Clear color used when opening this pass.
    pub clear_color: Color,
    /// Ordered batched draw operations recorded into this pass.
    pub ops: Vec<DrawOp>,
}

/// Complete compiled frame ready for GPU buffer upload and render-pass encoding.
#[derive(Clone, Debug)]
pub struct CompiledFrame {
    /// Root viewport pass index (`0`).
    pub root_pass: usize,
    /// All render passes (root pass at index `0`, followed by child compositing layers).
    pub passes: Vec<LayerPass>,
    /// Execution order (children before parents so textures are ready when composited).
    pub execution_order: Vec<usize>,
    /// Packed `RectInstance` buffer payload (80 B/instance).
    pub rect_bytes: ByteWriter,
    /// Packed `BorderInstance` storage payload (192 B/instance).
    pub border_bytes: ByteWriter,
    /// Packed `GlyphInstance` buffer payload (64 B/instance).
    pub glyph_bytes: ByteWriter,
    /// Rounded clip entries referenced by shader instances (max 32).
    pub rounded_clips: Vec<GpuRoundedClip>,
    /// Total rect instances emitted.
    pub rect_instances: u32,
    /// Total border instances emitted.
    pub border_instances: u32,
    /// Total glyph instances emitted.
    pub glyph_instances: u32,
    /// Total compositing layers opened.
    pub layer_count: usize,
    /// Total text runs painted.
    pub text_runs: usize,
    /// Total glyphs positioned.
    pub glyphs_emitted: usize,
    /// Whether the frame exceeded `MAX_ROUNDED_CLIPS` (excess nested rounded clips clamped).
    pub rounded_clips_truncated: bool,
}

impl CompiledFrame {
    /// Returns total logical upload bytes for vertex/storage/uniform buffers (excluding glyphs).
    pub fn buffer_upload_bytes(&self) -> usize {
        self.rect_bytes.len() + self.border_bytes.len() + self.glyph_bytes.len()
    }
}

#[derive(Clone, Debug)]
struct ClipEntry {
    rect: Rect,
    rounded_idx: Option<u32>,
}

#[derive(Clone, Debug)]
struct GpuClipStack {
    entries: Vec<ClipEntry>,
    bounds: Rect,
    rounded_stack: Vec<u32>,
}

impl GpuClipStack {
    fn new(width: u32, height: u32) -> Self {
        let bounds = Rect::new(0.0, 0.0, width as f32, height as f32);
        Self {
            entries: vec![ClipEntry {
                rect: bounds,
                rounded_idx: None,
            }],
            bounds,
            rounded_stack: Vec::new(),
        }
    }

    fn current_rect(&self) -> Rect {
        self.entries.last().map_or(self.bounds, |e| e.rect)
    }

    fn push(
        &mut self,
        region: ClipRegion,
        limits: GpuLimits,
        rounded_table: &mut Vec<GpuRoundedClip>,
        truncated: &mut bool,
    ) -> Result<(), GpuError> {
        limits.check_clip_depth(self.entries.len())?;
        let prev = self.current_rect();
        let next_rect = if is_finite_rect(region.rect) {
            prev.intersection(region.rect).unwrap_or(Rect::ZERO)
        } else {
            Rect::ZERO
        };
        let rounded_idx = if !region.radii.is_zero() && is_finite_non_empty(region.rect) {
            if rounded_table.len() < MAX_ROUNDED_CLIPS {
                let idx = rounded_table.len() as u32;
                rounded_table.push(GpuRoundedClip::new(
                    region.rect.origin.x,
                    region.rect.origin.y,
                    region.rect.size.width,
                    region.rect.size.height,
                    region.radii,
                ));
                self.rounded_stack.push(idx);
                Some(idx)
            } else {
                *truncated = true;
                None
            }
        } else {
            None
        };
        self.entries.push(ClipEntry {
            rect: next_rect,
            rounded_idx,
        });
        Ok(())
    }

    fn pop(&mut self) {
        if self.entries.len() > 1 {
            if let Some(removed) = self.entries.pop() {
                if removed.rounded_idx.is_some() {
                    let _ = self.rounded_stack.pop();
                }
            }
        }
    }

    /// Returns `(clip_start, clip_count)` when contiguous in table, else `(0, 0)` fallback.
    fn rounded_range(&self) -> (u32, u32) {
        let Some(&first) = self.rounded_stack.first() else {
            return (0, 0);
        };
        // Check if active rounded clips form a contiguous slice; otherwise use the innermost clip.
        let mut contiguous = true;
        for (i, &idx) in self.rounded_stack.iter().enumerate() {
            if idx != first + i as u32 {
                contiguous = false;
                break;
            }
        }
        if contiguous {
            (first, self.rounded_stack.len() as u32)
        } else {
            let last = *self.rounded_stack.last().expect("non-empty");
            (last, 1)
        }
    }
}

#[derive(Clone, Debug)]
struct GpuTransformStack {
    entries: Vec<Transform2D>,
}

impl GpuTransformStack {
    fn new() -> Self {
        Self {
            entries: vec![Transform2D::IDENTITY],
        }
    }

    fn current(&self) -> Transform2D {
        self.entries
            .last()
            .copied()
            .unwrap_or(Transform2D::IDENTITY)
    }

    fn push(&mut self, tx: Transform2D, limits: GpuLimits) -> Result<(), GpuError> {
        limits.check_transform_depth(self.entries.len())?;
        let composed = self.current().then(tx);
        self.entries.push(composed);
        Ok(())
    }

    fn pop(&mut self) {
        if self.entries.len() > 1 {
            let _ = self.entries.pop();
        }
    }
}

struct ActiveLayer {
    pass_idx: usize,
    origin_x: f32,
    origin_y: f32,
    width: u32,
    height: u32,
    opacity: f32,
    saved_clip: GpuClipStack,
    saved_tx: GpuTransformStack,
}

/// Compiles `display_list` into batched GPU draw operations and uploads glyph bitmaps via `glyph_cb`.
///
/// # Errors
/// Returns [`GpuError::LimitExceeded`] or [`GpuError::PaintError`] if resource ceilings are breached.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
pub fn compile_display_list<F>(
    display_list: &DisplayList,
    width: u32,
    height: u32,
    clear_color: Color,
    shaper: &dyn TextShaper,
    paint_limits: helix_paint::PaintLimits,
    gpu_limits: GpuLimits,
    mut resolve_glyph: F,
) -> Result<CompiledFrame, GpuError>
where
    F: FnMut(&helix_paint::ShapedGlyphBitmap) -> Result<Option<[f32; 4]>, GpuError>,
{
    let _ = gpu_limits.check_texture_dimensions(width, height, 4)?;
    gpu_limits.check_render_passes(1)?;

    let mut frame = CompiledFrame {
        root_pass: 0,
        passes: vec![LayerPass {
            width,
            height,
            clear_color,
            ops: Vec::new(),
        }],
        execution_order: Vec::new(),
        rect_bytes: ByteWriter::new(),
        border_bytes: ByteWriter::new(),
        glyph_bytes: ByteWriter::new(),
        rounded_clips: Vec::new(),
        rect_instances: 0,
        border_instances: 0,
        glyph_instances: 0,
        layer_count: 0,
        text_runs: 0,
        glyphs_emitted: 0,
        rounded_clips_truncated: false,
    };

    let mut active_pass = 0_usize;
    let mut clip_stack = GpuClipStack::new(width, height);
    let mut tx_stack = GpuTransformStack::new();
    let mut layers: Vec<ActiveLayer> = Vec::new();
    let mut temp_bytes = 0_usize;

    for item in display_list.items() {
        match &item.command {
            PaintCommand::SolidColor { color } => {
                if color.a == 0 {
                    continue;
                }
                let pass = &frame.passes[active_pass];
                let full = Rect::new(0.0, 0.0, pass.width as f32, pass.height as f32);
                emit_rect(
                    &mut frame,
                    active_pass,
                    &clip_stack,
                    full,
                    BorderRadii::ZERO,
                    *color,
                    gpu_limits,
                )?;
            }
            PaintCommand::FillRect { rect, color } => {
                let tx_r = tx_stack.current().apply_rect(*rect);
                emit_rect(
                    &mut frame,
                    active_pass,
                    &clip_stack,
                    tx_r,
                    BorderRadii::ZERO,
                    *color,
                    gpu_limits,
                )?;
            }
            PaintCommand::FillRoundedRect { rect, radii, color } => {
                let tx = tx_stack.current();
                let tx_r = tx.apply_rect(*rect);
                let sr = scale_radii(*radii, tx.scale_x.abs(), tx.scale_y.abs());
                emit_rect(
                    &mut frame,
                    active_pass,
                    &clip_stack,
                    tx_r,
                    sr,
                    *color,
                    gpu_limits,
                )?;
            }
            PaintCommand::StrokeRect {
                rect,
                width: sw,
                color,
            } => {
                let tx = tx_stack.current();
                let tx_r = tx.apply_rect(*rect);
                let w = (*sw * tx.scale_x.abs().max(tx.scale_y.abs())).max(0.0);
                if w.is_finite() && w > 0.0 {
                    let inner = Rect::new(
                        tx_r.origin.x + w,
                        tx_r.origin.y + w,
                        (tx_r.size.width - 2.0 * w).max(0.0),
                        (tx_r.size.height - 2.0 * w).max(0.0),
                    );
                    let side = BorderSide {
                        width: w,
                        style: helix_css::BorderStyleValue::Solid,
                        color: *color,
                    };
                    emit_border(
                        &mut frame,
                        active_pass,
                        &clip_stack,
                        tx_r,
                        inner,
                        BorderSpec {
                            top: side,
                            right: side,
                            bottom: side,
                            left: side,
                            radii: BorderRadii::ZERO,
                        },
                        gpu_limits,
                    )?;
                }
            }
            PaintCommand::FillBorder {
                border_rect,
                padding_rect,
                spec,
            } => {
                let tx = tx_stack.current();
                let br = tx.apply_rect(*border_rect);
                let pr = tx.apply_rect(*padding_rect);
                let scaled_spec = BorderSpec {
                    top: scale_side(spec.top, tx.scale_y.abs()),
                    right: scale_side(spec.right, tx.scale_x.abs()),
                    bottom: scale_side(spec.bottom, tx.scale_y.abs()),
                    left: scale_side(spec.left, tx.scale_x.abs()),
                    radii: scale_radii(spec.radii, tx.scale_x.abs(), tx.scale_y.abs()),
                };
                emit_border(
                    &mut frame,
                    active_pass,
                    &clip_stack,
                    br,
                    pr,
                    scaled_spec,
                    gpu_limits,
                )?;
            }
            PaintCommand::DrawText(run) => {
                let tx = tx_stack.current();
                let tx_run = transform_text_run(run, tx);
                if tx_run.text.is_empty() || tx_run.color.a == 0 {
                    continue;
                }
                let glyphs = shaper
                    .shape_and_rasterize(&tx_run, paint_limits, &mut temp_bytes)
                    .map_err(GpuError::PaintError)?;
                frame.text_runs += 1;
                let (pw, ph) = (
                    frame.passes[active_pass].width,
                    frame.passes[active_pass].height,
                );
                let Some(scissor) = ScissorRect::from_rect(clip_stack.current_rect(), pw, ph)
                else {
                    continue;
                };
                let (clip_start, clip_count) = clip_stack.rounded_range();

                for glyph in glyphs {
                    if glyph.width == 0
                        || glyph.height == 0
                        || !glyph.x.is_finite()
                        || !glyph.y.is_finite()
                    {
                        continue;
                    }
                    let Some(uv_rect) = resolve_glyph(&glyph)? else {
                        continue;
                    };
                    let gx = glyph.x.round();
                    let gy = glyph.y.round();
                    let dst = [gx, gy, glyph.width as f32, glyph.height as f32];
                    let start = frame.glyph_instances;
                    frame.glyph_bytes.push_vec4(dst);
                    frame.glyph_bytes.push_vec4(uv_rect);
                    frame.glyph_bytes.push_color(tx_run.color);
                    frame.glyph_bytes.push_uvec4([clip_start, clip_count, 0, 0]);
                    frame.glyph_instances += 1;
                    frame.glyphs_emitted += 1;

                    let next_draw_calls = count_ops(&frame.passes) + 1;
                    let ops = &mut frame.passes[active_pass].ops;
                    if let Some(DrawOp::Glyphs {
                        scissor: prev_s,
                        count,
                        ..
                    }) = ops.last_mut()
                    {
                        if *prev_s == scissor {
                            *count += 1;
                            continue;
                        }
                    }
                    gpu_limits.check_draw_calls(next_draw_calls)?;
                    ops.push(DrawOp::Glyphs {
                        scissor,
                        start,
                        count: 1,
                    });
                }
            }
            PaintCommand::PushClip(region) => {
                let tx = tx_stack.current();
                let scaled = ClipRegion {
                    rect: tx.apply_rect(region.rect),
                    radii: scale_radii(region.radii, tx.scale_x.abs(), tx.scale_y.abs()),
                };
                clip_stack.push(
                    scaled,
                    gpu_limits,
                    &mut frame.rounded_clips,
                    &mut frame.rounded_clips_truncated,
                )?;
            }
            PaintCommand::PopClip => {
                clip_stack.pop();
            }
            PaintCommand::PushTransform(tx) => {
                tx_stack.push(*tx, gpu_limits)?;
            }
            PaintCommand::PopTransform => {
                tx_stack.pop();
            }
            PaintCommand::BeginLayer { bounds, opacity } => {
                frame.layer_count += 1;
                gpu_limits.check_layers(frame.layer_count)?;
                gpu_limits.check_render_passes(frame.passes.len() + 1)?;

                let tx_bounds = tx_stack.current().apply_rect(*bounds);
                let (pw, ph) = (
                    frame.passes[active_pass].width,
                    frame.passes[active_pass].height,
                );
                let clamped = ScissorRect::from_rect(
                    clip_stack
                        .current_rect()
                        .intersection(tx_bounds)
                        .unwrap_or(Rect::new(0.0, 0.0, 1.0, 1.0)),
                    pw,
                    ph,
                )
                .unwrap_or(ScissorRect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                });
                let lw = clamped.width.max(1);
                let lh = clamped.height.max(1);
                let _ = gpu_limits.check_texture_dimensions(lw, lh, 4)?;
                let child_pass = frame.passes.len();
                frame.passes.push(LayerPass {
                    width: lw,
                    height: lh,
                    clear_color: Color::TRANSPARENT,
                    ops: Vec::new(),
                });
                let prev_clip = std::mem::replace(&mut clip_stack, GpuClipStack::new(lw, lh));
                let prev_parent_tx = tx_stack.current();
                let prev_tx = std::mem::replace(&mut tx_stack, GpuTransformStack::new());
                tx_stack.push(
                    Transform2D::translate(-(clamped.x as f32), -(clamped.y as f32))
                        .then(prev_parent_tx),
                    gpu_limits,
                )?;
                layers.push(ActiveLayer {
                    pass_idx: active_pass,
                    origin_x: clamped.x as f32,
                    origin_y: clamped.y as f32,
                    width: lw,
                    height: lh,
                    opacity: opacity.clamp(0.0, 1.0),
                    saved_clip: prev_clip,
                    saved_tx: prev_tx,
                });
                active_pass = child_pass;
            }
            PaintCommand::EndLayer => {
                if let Some(layer) = layers.pop() {
                    let finished_pass = active_pass;
                    active_pass = layer.pass_idx;
                    clip_stack = layer.saved_clip;
                    tx_stack = layer.saved_tx;
                    frame.execution_order.push(finished_pass);
                    if layer.opacity > 0.0 {
                        let (pw, ph) = (
                            frame.passes[active_pass].width,
                            frame.passes[active_pass].height,
                        );
                        if let Some(scissor) =
                            ScissorRect::from_rect(clip_stack.current_rect(), pw, ph)
                        {
                            let (clip_start, clip_count) = clip_stack.rounded_range();
                            gpu_limits.check_draw_calls(count_ops(&frame.passes) + 1)?;
                            frame.passes[active_pass].ops.push(DrawOp::CompositeLayer {
                                scissor,
                                layer_idx: finished_pass,
                                dst_rect: [
                                    layer.origin_x,
                                    layer.origin_y,
                                    layer.width as f32,
                                    layer.height as f32,
                                ],
                                opacity: layer.opacity,
                                clip_start,
                                clip_count,
                            });
                        }
                    }
                }
            }
        }
    }

    // Flush any unbalanced layers gracefully without panicking.
    while let Some(layer) = layers.pop() {
        let finished_pass = active_pass;
        active_pass = layer.pass_idx;
        clip_stack = layer.saved_clip;
        frame.execution_order.push(finished_pass);
        if layer.opacity > 0.0 {
            let (pw, ph) = (
                frame.passes[active_pass].width,
                frame.passes[active_pass].height,
            );
            if let Some(scissor) = ScissorRect::from_rect(clip_stack.current_rect(), pw, ph) {
                let (clip_start, clip_count) = clip_stack.rounded_range();
                gpu_limits.check_draw_calls(count_ops(&frame.passes) + 1)?;
                frame.passes[active_pass].ops.push(DrawOp::CompositeLayer {
                    scissor,
                    layer_idx: finished_pass,
                    dst_rect: [
                        layer.origin_x,
                        layer.origin_y,
                        layer.width as f32,
                        layer.height as f32,
                    ],
                    opacity: layer.opacity,
                    clip_start,
                    clip_count,
                });
            }
        }
    }

    // Root pass always runs last (after all child layers finish).
    frame.execution_order.push(frame.root_pass);
    gpu_limits.check_upload_bytes(frame.buffer_upload_bytes())?;
    Ok(frame)
}

#[allow(clippy::too_many_arguments)]
fn emit_rect(
    frame: &mut CompiledFrame,
    pass_idx: usize,
    clip_stack: &GpuClipStack,
    rect: Rect,
    radii: BorderRadii,
    color: Color,
    limits: GpuLimits,
) -> Result<(), GpuError> {
    if color.a == 0 || !is_finite_non_empty(rect) {
        return Ok(());
    }
    let (pw, ph) = (frame.passes[pass_idx].width, frame.passes[pass_idx].height);
    let Some(inter) = clip_stack.current_rect().intersection(rect) else {
        return Ok(());
    };
    let Some(scissor) = ScissorRect::from_rect(inter, pw, ph) else {
        return Ok(());
    };
    let is_rounded = !radii.is_zero();
    let nr = if is_rounded {
        radii.normalized(rect.size.width, rect.size.height)
    } else {
        BorderRadii::ZERO
    };
    let (clip_start, clip_count) = clip_stack.rounded_range();
    let start = frame.rect_instances;
    frame.rect_bytes.push_vec4([
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    ]);
    frame.rect_bytes.push_color(color);
    frame.rect_bytes.push_vec4([
        nr.top_left[0],
        nr.top_left[1],
        nr.top_right[0],
        nr.top_right[1],
    ]);
    frame.rect_bytes.push_vec4([
        nr.bottom_right[0],
        nr.bottom_right[1],
        nr.bottom_left[0],
        nr.bottom_left[1],
    ]);
    frame
        .rect_bytes
        .push_uvec4([u32::from(is_rounded), clip_start, clip_count, 0]);
    frame.rect_instances += 1;

    // Coalesce consecutive rect draws sharing the exact same scissor rect.
    // Note: if two rects share the scissor rect `inter` only when clipped identically,
    // use the full active clip scissor for batching so multiple sibling rects batch together!
    let batch_scissor =
        ScissorRect::from_rect(clip_stack.current_rect(), pw, ph).unwrap_or(scissor);
    let next_draw_calls = count_ops(&frame.passes) + 1;
    let ops = &mut frame.passes[pass_idx].ops;
    if let Some(DrawOp::Rects {
        scissor: prev_s,
        count,
        ..
    }) = ops.last_mut()
    {
        if *prev_s == batch_scissor {
            *count += 1;
            return Ok(());
        }
    }
    limits.check_draw_calls(next_draw_calls)?;
    ops.push(DrawOp::Rects {
        scissor: batch_scissor,
        start,
        count: 1,
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_border(
    frame: &mut CompiledFrame,
    pass_idx: usize,
    clip_stack: &GpuClipStack,
    border_rect: Rect,
    padding_rect: Rect,
    spec: BorderSpec,
    limits: GpuLimits,
) -> Result<(), GpuError> {
    if !is_finite_non_empty(border_rect) || !spec.has_visible_side() {
        return Ok(());
    }
    let (pw, ph) = (frame.passes[pass_idx].width, frame.passes[pass_idx].height);
    if clip_stack
        .current_rect()
        .intersection(border_rect)
        .is_none()
    {
        return Ok(());
    }
    let Some(batch_scissor) = ScissorRect::from_rect(clip_stack.current_rect(), pw, ph) else {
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
    let (clip_start, clip_count) = clip_stack.rounded_range();

    let start = frame.border_instances;
    frame.border_bytes.push_vec4([
        border_rect.origin.x,
        border_rect.origin.y,
        border_rect.size.width,
        border_rect.size.height,
    ]);
    frame.border_bytes.push_vec4([
        padding_rect.origin.x,
        padding_rect.origin.y,
        padding_rect.size.width.max(0.0),
        padding_rect.size.height.max(0.0),
    ]);
    frame.border_bytes.push_vec4([
        outer_r.top_left[0],
        outer_r.top_left[1],
        outer_r.top_right[0],
        outer_r.top_right[1],
    ]);
    frame.border_bytes.push_vec4([
        outer_r.bottom_right[0],
        outer_r.bottom_right[1],
        outer_r.bottom_left[0],
        outer_r.bottom_left[1],
    ]);
    frame.border_bytes.push_vec4([
        inner_r.top_left[0],
        inner_r.top_left[1],
        inner_r.top_right[0],
        inner_r.top_right[1],
    ]);
    frame.border_bytes.push_vec4([
        inner_r.bottom_right[0],
        inner_r.bottom_right[1],
        inner_r.bottom_left[0],
        inner_r.bottom_left[1],
    ]);
    frame.border_bytes.push_color(spec.top.color);
    frame.border_bytes.push_color(spec.right.color);
    frame.border_bytes.push_color(spec.bottom.color);
    frame.border_bytes.push_color(spec.left.color);
    frame.border_bytes.push_uvec4([
        border_style_code(spec.top.style),
        border_style_code(spec.right.style),
        border_style_code(spec.bottom.style),
        border_style_code(spec.left.style),
    ]);
    frame
        .border_bytes
        .push_uvec4([clip_start, clip_count, 0, 0]);
    frame.border_instances += 1;

    let next_draw_calls = count_ops(&frame.passes) + 1;
    let ops = &mut frame.passes[pass_idx].ops;
    if let Some(DrawOp::Borders {
        scissor: prev_s,
        count,
        ..
    }) = ops.last_mut()
    {
        if *prev_s == batch_scissor {
            *count += 1;
            return Ok(());
        }
    }
    limits.check_draw_calls(next_draw_calls)?;
    ops.push(DrawOp::Borders {
        scissor: batch_scissor,
        start,
        count: 1,
    });
    Ok(())
}

fn count_ops(passes: &[LayerPass]) -> usize {
    passes.iter().map(|p| p.ops.len()).sum()
}

fn is_finite_rect(r: Rect) -> bool {
    r.origin.x.is_finite()
        && r.origin.y.is_finite()
        && r.size.width.is_finite()
        && r.size.height.is_finite()
}

fn is_finite_non_empty(r: Rect) -> bool {
    is_finite_rect(r) && r.size.width > 0.0 && r.size.height > 0.0
}

fn scale_radii(radii: BorderRadii, sx: f32, sy: f32) -> BorderRadii {
    BorderRadii {
        top_left: [radii.top_left[0] * sx, radii.top_left[1] * sy],
        top_right: [radii.top_right[0] * sx, radii.top_right[1] * sy],
        bottom_right: [radii.bottom_right[0] * sx, radii.bottom_right[1] * sy],
        bottom_left: [radii.bottom_left[0] * sx, radii.bottom_left[1] * sy],
    }
}

fn scale_side(mut side: BorderSide, scale: f32) -> BorderSide {
    side.width *= scale;
    side
}

fn transform_text_run(run: &TextPaintRun, tx: Transform2D) -> TextPaintRun {
    let scale = tx.scale_x.abs().max(tx.scale_y.abs());
    let mut out = run.clone();
    out.origin = tx.apply_point(run.origin);
    out.bounds = tx.apply_rect(run.bounds);
    out.baseline *= tx.scale_y.abs();
    out.font_size *= scale;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use helix_core::Size;
    use helix_paint::{DisplayItem, FixedMetricsBitmapShaper, PaintLimits};

    #[test]
    fn consecutive_rects_batch_into_single_draw_call() {
        let items = (0..10)
            .map(|i| DisplayItem {
                command: PaintCommand::FillRect {
                    rect: Rect::new(i as f32 * 10.0, 0.0, 8.0, 8.0),
                    color: Color::rgb(255, 0, 0),
                },
                bounds: Rect::new(i as f32 * 10.0, 0.0, 8.0, 8.0),
            })
            .collect();
        let dl = DisplayList::from_items(items, Size::new(200.0, 100.0), 1);
        let compiled = compile_display_list(
            &dl,
            200,
            100,
            Color::WHITE,
            &FixedMetricsBitmapShaper::default(),
            PaintLimits::default(),
            GpuLimits::default(),
            |_| Ok(None),
        )
        .unwrap();
        assert_eq!(compiled.rect_instances, 10);
        assert_eq!(compiled.passes[0].ops.len(), 1);
        assert!(matches!(
            compiled.passes[0].ops[0],
            DrawOp::Rects {
                start: 0,
                count: 10,
                ..
            }
        ));
    }

    #[test]
    fn rect_clip_uses_scissor_with_zero_extra_layers() {
        let items = vec![
            DisplayItem {
                command: PaintCommand::PushClip(ClipRegion {
                    rect: Rect::new(10.0, 10.0, 50.0, 50.0),
                    radii: BorderRadii::ZERO,
                }),
                bounds: Rect::new(10.0, 10.0, 50.0, 50.0),
            },
            DisplayItem {
                command: PaintCommand::FillRect {
                    rect: Rect::new(0.0, 0.0, 100.0, 100.0),
                    color: Color::rgb(0, 255, 0),
                },
                bounds: Rect::new(0.0, 0.0, 100.0, 100.0),
            },
            DisplayItem {
                command: PaintCommand::PopClip,
                bounds: Rect::ZERO,
            },
        ];
        let dl = DisplayList::from_items(items, Size::new(100.0, 100.0), 1);
        let compiled = compile_display_list(
            &dl,
            100,
            100,
            Color::WHITE,
            &FixedMetricsBitmapShaper::default(),
            PaintLimits::default(),
            GpuLimits::default(),
            |_| Ok(None),
        )
        .unwrap();
        assert_eq!(compiled.layer_count, 0);
        assert_eq!(compiled.passes.len(), 1);
        assert!(matches!(
            compiled.passes[0].ops[0],
            DrawOp::Rects {
                scissor: ScissorRect {
                    x: 10,
                    y: 10,
                    width: 50,
                    height: 50
                },
                ..
            }
        ));
    }

    #[test]
    fn begin_layer_composes_parent_scroll_and_scale_transform() {
        let items = vec![
            DisplayItem {
                command: PaintCommand::PushTransform(Transform2D {
                    scale_x: 2.0,
                    scale_y: 2.0,
                    translate_x: 10.0,
                    translate_y: 20.0,
                }),
                bounds: Rect::ZERO,
            },
            DisplayItem {
                command: PaintCommand::BeginLayer {
                    bounds: Rect::new(5.0, 5.0, 20.0, 10.0),
                    opacity: 0.5,
                },
                bounds: Rect::new(5.0, 5.0, 20.0, 10.0),
            },
            DisplayItem {
                command: PaintCommand::FillRect {
                    rect: Rect::new(7.0, 6.0, 10.0, 5.0),
                    color: Color::rgb(255, 0, 0),
                },
                bounds: Rect::new(7.0, 6.0, 10.0, 5.0),
            },
            DisplayItem {
                command: PaintCommand::EndLayer,
                bounds: Rect::ZERO,
            },
            DisplayItem {
                command: PaintCommand::PopTransform,
                bounds: Rect::ZERO,
            },
        ];
        let dl = DisplayList::from_items(items, Size::new(200.0, 200.0), 1);
        let compiled = compile_display_list(
            &dl,
            200,
            200,
            Color::WHITE,
            &FixedMetricsBitmapShaper::default(),
            PaintLimits::default(),
            GpuLimits::default(),
            |_| Ok(None),
        )
        .unwrap();
        assert_eq!(compiled.layer_count, 1);
        assert_eq!(compiled.passes.len(), 2);
        // Layer canvas bounds: x=10+2*5=20, y=20+2*5=30, w=40, h=20
        assert_eq!(compiled.passes[1].width, 40);
        assert_eq!(compiled.passes[1].height, 20);
        // Rect inside layer: canvas (24, 32, 20, 10) minus layer origin (20, 30) = (4, 2, 20, 10)
        let bytes = compiled.rect_bytes.as_bytes();
        let rx = f32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let ry = f32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let rw = f32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let rh = f32::from_le_bytes(bytes[12..16].try_into().unwrap());
        assert!((rx - 4.0).abs() < 1e-4, "rx={rx}");
        assert!((ry - 2.0).abs() < 1e-4, "ry={ry}");
        assert!((rw - 20.0).abs() < 1e-4, "rw={rw}");
        assert!((rh - 10.0).abs() < 1e-4, "rh={rh}");
    }
}
