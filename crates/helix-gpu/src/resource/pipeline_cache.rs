//! Cached WGSL shader modules, bind group layouts, samplers, and render pipelines.

use std::collections::HashMap;

use crate::pipeline::{
    build_border_pipeline, build_glyph_pipeline, build_layer_pipeline, build_rect_pipeline,
    PipelineBundle,
};

/// Logical render pipeline identifier.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PipelineKind {
    /// Solid and SDF-rounded rectangles.
    Rect,
    /// Mitered 4-side CSS borders (9 styles, circular/elliptical radii).
    Border,
    /// Alpha-masked glyph quads sampled from the `R8Unorm` atlas.
    Glyph,
    /// Textured compositing layer blit with group opacity.
    Layer,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct PipelineKey {
    kind: PipelineKind,
    format: wgpu::TextureFormat,
}

/// Caches compiled render pipelines per `(PipelineKind, TextureFormat)` and tracks hit rate.
pub struct PipelineCache {
    bundles: HashMap<PipelineKey, PipelineBundle>,
    nearest_sampler: Option<wgpu::Sampler>,
    hits: u64,
    misses: u64,
}

impl Default for PipelineCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PipelineCache {
    /// Creates an empty pipeline cache.
    pub fn new() -> Self {
        Self {
            bundles: HashMap::new(),
            nearest_sampler: None,
            hits: 0,
            misses: 0,
        }
    }

    /// Returns a shared nearest-neighbor clamped sampler (created lazily on first call).
    pub fn nearest_sampler(&mut self, device: &wgpu::Device) -> &wgpu::Sampler {
        self.nearest_sampler.get_or_insert_with(|| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("helix-gpu-nearest-sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Nearest,
                min_filter: wgpu::FilterMode::Nearest,
                mipmap_filter: wgpu::MipmapFilterMode::Nearest,
                ..Default::default()
            })
        })
    }

    /// Retrieves or compiles the [`PipelineBundle`] for `(kind, format)`.
    #[allow(clippy::missing_panics_doc)]
    pub fn get_or_create(
        &mut self,
        device: &wgpu::Device,
        kind: PipelineKind,
        format: wgpu::TextureFormat,
    ) -> &PipelineBundle {
        let key = PipelineKey { kind, format };
        if self.bundles.contains_key(&key) {
            self.hits += 1;
            return self.bundles.get(&key).expect("checked key present");
        }
        self.misses += 1;
        let bundle = match kind {
            PipelineKind::Rect => build_rect_pipeline(device, format),
            PipelineKind::Border => build_border_pipeline(device, format),
            PipelineKind::Glyph => build_glyph_pipeline(device, format),
            PipelineKind::Layer => build_layer_pipeline(device, format),
        };
        self.bundles.entry(key).or_insert(bundle)
    }

    /// Cache hits across all pipeline lookups.
    pub const fn hits(&self) -> u64 {
        self.hits
    }

    /// Cache misses (actual pipeline compilations) across all lookups.
    pub const fn misses(&self) -> u64 {
        self.misses
    }

    /// Cache hit rate in `0.0..=1.0`.
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 {
            0.0
        } else {
            self.hits as f64 / total as f64
        }
    }

    /// Clears all cached GPU pipelines and samplers (called on device loss).
    pub fn clear(&mut self) {
        self.bundles.clear();
        self.nearest_sampler = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_rate_handles_zero_lookups() {
        let cache = PipelineCache::new();
        assert_eq!(cache.hits(), 0);
        assert_eq!(cache.misses(), 0);
        assert!((cache.hit_rate() - 0.0).abs() < f64::EPSILON);
    }
}
