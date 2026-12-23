//! 256-byte row-aligned GPU texture-to-CPU readback with un-premultiplication.

use std::sync::mpsc;
use std::time::Instant;

use helix_paint::{PaintLimits, PixelBuffer};

use crate::device::GpuContext;
use crate::error::GpuError;
use crate::limits::GpuLimits;
use crate::resource::{BufferPool, GpuMemoryBudget};

/// Timing and layout metadata captured during a single GPU readback.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadbackMetrics {
    /// Padded row stride in bytes (multiple of 256).
    pub aligned_bytes_per_row: u32,
    /// Total staging buffer size mapped from GPU memory (bytes).
    pub staging_bytes: usize,
    /// Elapsed wall-clock time for submit + poll + map + depad + un-premultiply (ns).
    pub readback_time_ns: u64,
}

/// Copies `texture` (`Rgba8Unorm`, premultiplied alpha) into a straight-alpha [`PixelBuffer`].
///
/// # Errors
/// Returns [`GpuError::LimitExceeded`], [`GpuError::DeviceLost`], or [`GpuError::ReadbackFailed`]
/// if alignment limits, mapping, or device health checks fail.
#[allow(clippy::too_many_arguments)]
pub fn readback_texture_to_pixel_buffer(
    ctx: &GpuContext,
    buffer_pool: &mut BufferPool,
    budget: &mut GpuMemoryBudget,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    gpu_limits: GpuLimits,
    paint_limits: PaintLimits,
    frame_id: u64,
) -> Result<(PixelBuffer, ReadbackMetrics), GpuError> {
    if ctx.is_device_lost() {
        return Err(GpuError::DeviceLost(
            ctx.lost_reason()
                .unwrap_or_else(|| String::from("device lost prior to readback")),
        ));
    }
    let _ = paint_limits.check_image_dimensions(width, height)?;
    let (bytes_per_row, total_staging_bytes) = gpu_limits.check_readback_size(width, height)?;

    let t0 = Instant::now();
    let staging_idx = buffer_pool.acquire(
        ctx.device(),
        budget,
        wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        total_staging_bytes,
        frame_id,
        "helix-gpu-readback-staging",
    )?;
    let staging_buf = &buffer_pool.get_in_use(staging_idx).buffer;

    let mut encoder = ctx
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("helix-gpu-readback-encoder"),
        });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: staging_buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    ctx.queue().submit([encoder.finish()]);

    let slice = staging_buf.slice(..total_staging_bytes as u64);
    let (tx, rx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = ctx
        .device()
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| GpuError::ReadbackFailed(format!("device poll failed: {e}")))?;

    let map_res = rx
        .recv()
        .map_err(|_| GpuError::ReadbackFailed(String::from("map_async callback dropped")))?;
    map_res.map_err(|e| GpuError::ReadbackFailed(format!("buffer map failed: {e}")))?;

    let rgba = {
        let view = slice
            .get_mapped_range()
            .map_err(|e| GpuError::ReadbackFailed(format!("get_mapped_range failed: {e}")))?;
        depad_and_unpremultiply(&view, width, height, bytes_per_row)
    };
    staging_buf.unmap();

    let elapsed_ns = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);
    let pixel_buffer =
        PixelBuffer::from_rgba(width, height, rgba, paint_limits).map_err(GpuError::PaintError)?;
    Ok((
        pixel_buffer,
        ReadbackMetrics {
            aligned_bytes_per_row: bytes_per_row,
            staging_bytes: total_staging_bytes,
            readback_time_ns: elapsed_ns,
        },
    ))
}

/// Removes 256-byte row padding and converts premultiplied RGBA8 back to straight-alpha RGBA8.
pub fn depad_and_unpremultiply(src: &[u8], width: u32, height: u32, bytes_per_row: u32) -> Vec<u8> {
    let row_len = (width as usize) * 4;
    let stride = bytes_per_row as usize;
    let mut out = Vec::with_capacity(row_len * (height as usize));
    for y in 0..height as usize {
        let start = y * stride;
        let row = &src[start..start + row_len];
        for px in row.as_chunks::<4>().0 {
            let a = px[3];
            if a == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else if a == 255 {
                out.extend_from_slice(px);
            } else {
                let af = u32::from(a);
                let unp = |c: u8| -> u8 { ((u32::from(c) * 255 + af / 2) / af).min(255) as u8 };
                out.extend_from_slice(&[unp(px[0]), unp(px[1]), unp(px[2]), a]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depad_and_unpremultiply_restores_straight_alpha() {
        let mut src = vec![0_u8; 256 * 2];
        // Row 0, px 0: opaque red
        src[0..4].copy_from_slice(&[255, 0, 0, 255]);
        // Row 0, px 1: premultiplied 50% blue (alpha=128, b=64 -> ~128)
        src[4..8].copy_from_slice(&[0, 0, 64, 128]);
        // Row 1, px 0: transparent
        src[256..260].copy_from_slice(&[0, 0, 0, 0]);
        // Row 1, px 1: opaque green
        src[260..264].copy_from_slice(&[0, 255, 0, 255]);

        let out = depad_and_unpremultiply(&src, 2, 2, 256);
        assert_eq!(&out[0..4], &[255, 0, 0, 255]);
        assert_eq!(out[4], 0);
        assert_eq!(out[5], 0);
        assert!(out[6].abs_diff(128) <= 1);
        assert_eq!(out[7], 128);
        assert_eq!(&out[8..12], &[0, 0, 0, 0]);
        assert_eq!(&out[12..16], &[0, 255, 0, 255]);
    }
}
