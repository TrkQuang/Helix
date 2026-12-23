//! Backend-agnostic Display List, CSS 2.2 stacking contexts, CPU software rasterizer,
//! Parley/Swash text shaping, and PNG export for Helix Engine (Phase 6).

#![forbid(unsafe_code)]

pub mod builder;
pub mod display_list;
pub mod limits;
pub mod pixel_diff;
pub mod png_codec;
pub mod raster;
pub mod stacking;
pub mod text;

pub use builder::{DisplayListBuilder, DisplayListOutput};
pub use display_list::{
    format_display_list, BorderRadii, BorderSide, BorderSpec, ClipRegion, DisplayItem, DisplayList,
    PaintCommand, TextPaintRun, Transform2D,
};
pub use limits::{PaintLimits, PaintStats};
pub use pixel_diff::{compare_buffers, PixelBBox, PixelDiffReport};
pub use png_codec::{decode_png, encode_png};
pub use raster::{
    rounded_rect_coverage, rounded_rect_sdf, src_over, src_over_coverage, ClipStack, PixelBuffer,
    SoftwareRasterizer, TransformStack,
};
pub use stacking::{
    build_stacking_tree, build_stacking_tree_with_scrolls, PaintRef, StackingContext,
};
pub use text::{FixedMetricsBitmapShaper, ParleyTextShaper, ShapedGlyphBitmap, TextShaper};
