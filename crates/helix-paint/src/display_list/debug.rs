//! Human-readable formatter for inspecting a [`crate::DisplayList`].

use std::fmt::Write as _;

use crate::display_list::{DisplayList, PaintCommand};

/// Formats every command in `list` with indentation reflecting clip/transform/layer nesting.
#[allow(clippy::too_many_lines)]
pub fn format_display_list(list: &DisplayList) -> String {
    let mut out = String::new();
    let mut depth = 0_usize;
    let _ = writeln!(
        out,
        "DisplayList viewport=({:.1}x{:.1}) items={} stacking_contexts={} mem={}B",
        list.viewport().width,
        list.viewport().height,
        list.len(),
        list.stacking_context_count(),
        list.memory_bytes()
    );
    for item in list.items() {
        if matches!(
            item.command,
            PaintCommand::PopClip | PaintCommand::PopTransform | PaintCommand::EndLayer
        ) {
            depth = depth.saturating_sub(1);
        }
        let indent = "  ".repeat(depth);
        match &item.command {
            PaintCommand::SolidColor { color } => {
                let _ = writeln!(
                    out,
                    "{indent}SolidColor rgba({},{},{},{})",
                    color.r, color.g, color.b, color.a
                );
            }
            PaintCommand::FillRect { rect, color } => {
                let _ = writeln!(
                    out,
                    "{indent}FillRect ({:.1},{:.1},{:.1}x{:.1}) rgba({},{},{},{})",
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.width,
                    rect.size.height,
                    color.r,
                    color.g,
                    color.b,
                    color.a
                );
            }
            PaintCommand::FillRoundedRect { rect, radii, color } => {
                let _ = writeln!(
                    out,
                    "{indent}FillRoundedRect ({:.1},{:.1},{:.1}x{:.1}) r=[{:.1},{:.1},{:.1},{:.1}] rgba({},{},{},{})",
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.width,
                    rect.size.height,
                    radii.top_left[0],
                    radii.top_right[0],
                    radii.bottom_right[0],
                    radii.bottom_left[0],
                    color.r,
                    color.g,
                    color.b,
                    color.a
                );
            }
            PaintCommand::StrokeRect { rect, width, color } => {
                let _ = writeln!(
                    out,
                    "{indent}StrokeRect ({:.1},{:.1},{:.1}x{:.1}) w={width:.1} rgba({},{},{},{})",
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.width,
                    rect.size.height,
                    color.r,
                    color.g,
                    color.b,
                    color.a
                );
            }
            PaintCommand::FillBorder {
                border_rect, spec, ..
            } => {
                let _ = writeln!(
                    out,
                    "{indent}FillBorder ({:.1},{:.1},{:.1}x{:.1}) w=[{:.1},{:.1},{:.1},{:.1}]",
                    border_rect.origin.x,
                    border_rect.origin.y,
                    border_rect.size.width,
                    border_rect.size.height,
                    spec.top.width,
                    spec.right.width,
                    spec.bottom.width,
                    spec.left.width
                );
            }
            PaintCommand::DrawText(run) => {
                let _ = writeln!(
                    out,
                    "{indent}DrawText ({:.1},{:.1}) {:?} fs={:.1} rgba({},{},{},{})",
                    run.origin.x,
                    run.origin.y,
                    run.text,
                    run.font_size,
                    run.color.r,
                    run.color.g,
                    run.color.b,
                    run.color.a
                );
            }
            PaintCommand::PushClip(clip) => {
                let _ = writeln!(
                    out,
                    "{indent}PushClip ({:.1},{:.1},{:.1}x{:.1}) rounded={}",
                    clip.rect.origin.x,
                    clip.rect.origin.y,
                    clip.rect.size.width,
                    clip.rect.size.height,
                    !clip.radii.is_zero()
                );
                depth += 1;
            }
            PaintCommand::PopClip => {
                let _ = writeln!(out, "{indent}PopClip");
            }
            PaintCommand::PushTransform(tx) => {
                let _ = writeln!(
                    out,
                    "{indent}PushTransform scale=({:.2},{:.2}) trans=({:.1},{:.1})",
                    tx.scale_x, tx.scale_y, tx.translate_x, tx.translate_y
                );
                depth += 1;
            }
            PaintCommand::PopTransform => {
                let _ = writeln!(out, "{indent}PopTransform");
            }
            PaintCommand::BeginLayer { bounds, opacity } => {
                let _ = writeln!(
                    out,
                    "{indent}BeginLayer ({:.1},{:.1},{:.1}x{:.1}) opacity={opacity:.2}",
                    bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height
                );
                depth += 1;
            }
            PaintCommand::EndLayer => {
                let _ = writeln!(out, "{indent}EndLayer");
            }
        }
    }
    out
}
