//! Unified CPU / GPU / Auto paint backend selection with explicit non-silent fallback.

use helix_core::Color;
use helix_paint::{
    DisplayList, PaintLimits, PaintStats, PixelBuffer, SoftwareRasterizer, TextShaper,
};

use crate::adapter::AdapterInfoSummary;
use crate::device::GpuContextConfig;
use crate::error::GpuError;
use crate::renderer::{GpuFrameStats, GpuRenderer};

/// User-requested paint backend policy.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum RenderBackendChoice {
    /// Always use the pure-Rust CPU `SoftwareRasterizer` (never initializes `wgpu`).
    Cpu,
    /// Strictly require the hardware/software `wgpu` GPU backend (errors instead of fallback).
    Gpu,
    /// Attempt GPU rendering; gracefully fall back to CPU if GPU is unavailable or fails.
    #[default]
    Auto,
}

impl RenderBackendChoice {
    /// Parses a CLI `--backend` argument (`cpu`, `gpu`, `auto`).
    pub fn parse_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "cpu" | "software" => Some(Self::Cpu),
            "gpu" | "wgpu" => Some(Self::Gpu),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }
}

/// Which backend actually executed a render call.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ActiveBackend {
    /// Pure-Rust CPU software rasterizer (`helix-paint`).
    Cpu,
    /// `wgpu` GPU backend (`helix-gpu`).
    Gpu,
}

/// Result produced by [`PaintBackendEngine::render`].
#[derive(Clone, Debug)]
pub struct BackendRenderOutput {
    /// Straight-alpha RGBA8 rendered image.
    pub buffer: PixelBuffer,
    /// Backend that actually produced `buffer`.
    pub active_backend: ActiveBackend,
    /// Non-empty when `Auto` fell back from GPU to CPU.
    pub fallback_reason: Option<String>,
    /// CPU stats when executed by `SoftwareRasterizer`.
    pub cpu_stats: Option<PaintStats>,
    /// GPU stats when executed by `GpuRenderer`.
    pub gpu_stats: Option<GpuFrameStats>,
    /// Adapter summary when executed by `GpuRenderer`.
    pub adapter_info: Option<AdapterInfoSummary>,
}

/// Manages lazy GPU initialization and executes frames under `Cpu`, `Gpu`, or `Auto` policies.
pub struct PaintBackendEngine {
    gpu_config: GpuContextConfig,
    gpu_renderer: Option<GpuRenderer>,
}

impl PaintBackendEngine {
    /// Creates a new backend engine configured with `gpu_config` (GPU initialized lazily).
    pub fn new(gpu_config: GpuContextConfig) -> Self {
        Self {
            gpu_config,
            gpu_renderer: None,
        }
    }

    /// Borrows the initialized [`GpuRenderer`], if any.
    pub fn gpu_renderer(&self) -> Option<&GpuRenderer> {
        self.gpu_renderer.as_ref()
    }

    /// Renders `display_list` according to `choice`.
    ///
    /// - [`RenderBackendChoice::Cpu`]: executes `SoftwareRasterizer` with zero `wgpu` usage.
    /// - [`RenderBackendChoice::Gpu`]: fails loudly with [`GpuError`] if GPU cannot run.
    /// - [`RenderBackendChoice::Auto`]: attempts GPU and falls back to CPU with `fallback_reason`.
    ///
    /// # Errors
    /// Returns [`GpuError`] on CPU paint errors or when `Gpu` mode fails.
    #[allow(clippy::too_many_arguments, clippy::missing_panics_doc)]
    pub fn render(
        &mut self,
        choice: RenderBackendChoice,
        display_list: &DisplayList,
        width: u32,
        height: u32,
        clear_color: Color,
        shaper: &dyn TextShaper,
        paint_limits: PaintLimits,
    ) -> Result<BackendRenderOutput, GpuError> {
        match choice {
            RenderBackendChoice::Cpu => render_cpu(
                display_list,
                width,
                height,
                clear_color,
                shaper,
                paint_limits,
                None,
            ),
            RenderBackendChoice::Gpu => {
                self.ensure_gpu()?;
                let renderer = self.gpu_renderer.as_mut().expect("gpu initialized");
                let out = renderer.render_display_list(
                    display_list,
                    width,
                    height,
                    clear_color,
                    shaper,
                    paint_limits,
                )?;
                Ok(BackendRenderOutput {
                    buffer: out.buffer,
                    active_backend: ActiveBackend::Gpu,
                    fallback_reason: None,
                    cpu_stats: None,
                    gpu_stats: Some(out.stats),
                    adapter_info: Some(renderer.context().adapter_info().clone()),
                })
            }
            RenderBackendChoice::Auto => {
                if let Err(init_err) = self.ensure_gpu() {
                    return render_cpu(
                        display_list,
                        width,
                        height,
                        clear_color,
                        shaper,
                        paint_limits,
                        Some(init_err.to_string()),
                    );
                }
                let renderer = self.gpu_renderer.as_mut().expect("gpu initialized");
                match renderer.render_display_list(
                    display_list,
                    width,
                    height,
                    clear_color,
                    shaper,
                    paint_limits,
                ) {
                    Ok(out) => Ok(BackendRenderOutput {
                        buffer: out.buffer,
                        active_backend: ActiveBackend::Gpu,
                        fallback_reason: None,
                        cpu_stats: None,
                        gpu_stats: Some(out.stats),
                        adapter_info: Some(renderer.context().adapter_info().clone()),
                    }),
                    Err(gpu_err) => render_cpu(
                        display_list,
                        width,
                        height,
                        clear_color,
                        shaper,
                        paint_limits,
                        Some(gpu_err.to_string()),
                    ),
                }
            }
        }
    }

    fn ensure_gpu(&mut self) -> Result<(), GpuError> {
        if self.gpu_renderer.is_none() {
            self.gpu_renderer = Some(GpuRenderer::new(self.gpu_config)?);
        }
        Ok(())
    }
}

fn render_cpu(
    display_list: &DisplayList,
    width: u32,
    height: u32,
    clear_color: Color,
    shaper: &dyn TextShaper,
    paint_limits: PaintLimits,
    fallback_reason: Option<String>,
) -> Result<BackendRenderOutput, GpuError> {
    let (buffer, stats) = SoftwareRasterizer::new()
        .rasterize(
            display_list,
            width,
            height,
            clear_color,
            shaper,
            paint_limits,
        )
        .map_err(GpuError::PaintError)?;
    Ok(BackendRenderOutput {
        buffer,
        active_backend: ActiveBackend::Cpu,
        fallback_reason,
        cpu_stats: Some(stats),
        gpu_stats: None,
        adapter_info: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_choice_cli_parsing() {
        assert_eq!(
            RenderBackendChoice::parse_name("cpu"),
            Some(RenderBackendChoice::Cpu)
        );
        assert_eq!(
            RenderBackendChoice::parse_name("gpu"),
            Some(RenderBackendChoice::Gpu)
        );
        assert_eq!(
            RenderBackendChoice::parse_name("auto"),
            Some(RenderBackendChoice::Auto)
        );
        assert_eq!(RenderBackendChoice::parse_name("nope"), None);
    }
}
