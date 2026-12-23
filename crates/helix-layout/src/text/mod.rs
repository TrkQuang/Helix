//! Text measurement and CSS Text Level 3 whitespace processing.

pub mod metrics;
pub mod whitespace;

pub use metrics::{FixedMetricsTextMeasurer, FontMetrics, TextMeasurer, TextStyleKey};
pub use whitespace::{
    allows_soft_wrap, collapses_spaces, preserves_newlines, segment_text, TextSegment,
};
