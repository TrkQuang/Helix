//! Pure-Rust CPU software rasterizer, pixel buffer, clipping, transforms, and blending.

pub mod blend;
pub mod border;
pub mod geometry;
pub mod pixel_buffer;
pub mod rasterizer;

pub use blend::{src_over, src_over_coverage};
pub use geometry::{rounded_rect_coverage, rounded_rect_sdf, ClipStack, TransformStack};
pub use pixel_buffer::PixelBuffer;
pub use rasterizer::SoftwareRasterizer;
