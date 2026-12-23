//! Pure-Rust PNG encoder & decoder encapsulating `png 0.18` (ADR-0019).

use std::io::Cursor;

use helix_core::HelixError;

use crate::limits::PaintLimits;
use crate::raster::PixelBuffer;

/// Encodes an RGBA8 [`PixelBuffer`] into lossless PNG bytes.
///
/// # Errors
/// Returns [`HelixError::LimitExceeded`] if the encoder encounters an I/O or format error.
pub fn encode_png(buffer: &PixelBuffer) -> Result<Vec<u8>, HelixError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, buffer.width(), buffer.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|_| HelixError::LimitExceeded {
                resource: "png_encode_header",
                actual: 1,
                limit: 0,
            })?;
        writer
            .write_image_data(buffer.data())
            .map_err(|_| HelixError::LimitExceeded {
                resource: "png_encode_data",
                actual: buffer.memory_bytes(),
                limit: 0,
            })?;
    }
    Ok(out)
}

/// Decodes PNG bytes into an RGBA8 [`PixelBuffer`], enforcing `limits` before full allocation.
///
/// # Errors
/// Returns [`HelixError::LimitExceeded`] on invalid PNG streams or dimensions exceeding `limits`.
pub fn decode_png(bytes: &[u8], limits: PaintLimits) -> Result<PixelBuffer, HelixError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| HelixError::LimitExceeded {
        resource: "png_decode_header",
        actual: bytes.len(),
        limit: 0,
    })?;
    let info = reader.info();
    let expected_rgba = limits.check_image_dimensions(info.width, info.height)?;
    let width = info.width;
    let height = info.height;
    let color_type = info.color_type;

    let buf_size = reader.output_buffer_size().unwrap_or(expected_rgba);
    if buf_size > limits.max_pixel_buffer_bytes {
        return Err(HelixError::LimitExceeded {
            resource: "paint_pixel_buffer_bytes",
            actual: buf_size,
            limit: limits.max_pixel_buffer_bytes,
        });
    }
    let mut raw = vec![0_u8; buf_size];
    let frame = reader
        .next_frame(&mut raw)
        .map_err(|_| HelixError::LimitExceeded {
            resource: "png_decode_frame",
            actual: buf_size,
            limit: 0,
        })?;
    let src = &raw[..frame.buffer_size()];
    let rgba = match color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(expected_rgba);
            for ch in src.as_chunks::<3>().0 {
                out.extend_from_slice(&[ch[0], ch[1], ch[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(expected_rgba);
            for ch in src.as_chunks::<2>().0 {
                out.extend_from_slice(&[ch[0], ch[0], ch[0], ch[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(expected_rgba);
            for &g in src {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => {
            return Err(HelixError::LimitExceeded {
                resource: "png_decode_indexed",
                actual: 1,
                limit: 0,
            });
        }
    };
    PixelBuffer::from_rgba(width, height, rgba, limits)
}
