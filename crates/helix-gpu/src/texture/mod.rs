//! GPU texture utilities and shelf-packed glyph atlas.

pub mod glyph_atlas;

pub use glyph_atlas::{
    AtlasInsertStatus, AtlasRegion, GlyphAtlas, GlyphAtlasStats, ShelfPacker, DEFAULT_ATLAS_DIM,
};
