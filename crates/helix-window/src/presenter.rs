//! Dual window presenter: direct `wgpu` swapchain (`SurfaceManager`) and pure-CPU `softbuffer`.

use std::num::NonZeroU32;
use std::sync::Arc;

use helix_gpu::{
    ActiveBackend, AdapterPreference, BackendPreference, GpuContextConfig, GpuLimits, GpuRenderer,
    PresentModePreference, PresentStatus, RenderBackendChoice, SurfaceConfig, SurfaceManager,
};
use helix_paint::{PaintLimits, PixelBuffer, SoftwareRasterizer, TextShaper};
use helix_runtime::CompositeFrame;
use winit::window::Window;

/// Result of attempting to present one [`CompositeFrame`] to the OS window.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PresentOutcome {
    /// Frame presented cleanly.
    Presented,
    /// Frame skipped (minimized `0x0`, occluded, or timeout).
    Skipped,
    /// Swapchain reconfigured; caller should request another redraw.
    NeedsRedraw,
}

/// Abstracts GPU swapchain presentation and pure-CPU `softbuffer` fallback behind one API.
pub enum WindowPresenter {
    /// Hardware/WebGPU direct swapchain presentation (zero readback stall).
    Gpu {
        /// Active `wgpu` renderer.
        renderer: Box<GpuRenderer>,
        /// Swapchain surface manager.
        surface: Box<SurfaceManager>,
    },
    /// Pure-Rust CPU software rasterizer presenting via `softbuffer` (zero `wgpu`).
    Cpu {
        /// Retained `softbuffer` display context (kept alive alongside `surface`).
        _context: softbuffer::Context<Arc<Window>>,
        /// Window CPU pixel buffer surface.
        surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
        /// Stateless software rasterizer from `helix-paint`.
        rasterizer: SoftwareRasterizer,
    },
}

impl WindowPresenter {
    /// Creates a presenter honoring `choice` (`Cpu`, strict `Gpu`, or `Auto` with CPU fallback).
    ///
    /// Returns `(presenter, fallback_reason)`. Never silently falls back when `Gpu` is requested.
    ///
    /// # Errors
    /// Returns a descriptive error string if strict `Gpu` or `softbuffer` initialization fails.
    pub fn create(
        choice: RenderBackendChoice,
        adapter_preference: AdapterPreference,
        present_mode: PresentModePreference,
        window: &Arc<Window>,
        width: u32,
        height: u32,
    ) -> Result<(Self, Option<String>), String> {
        let init_software = || -> Result<Self, String> {
            let ctx = softbuffer::Context::new(Arc::clone(window))
                .map_err(|e| format!("softbuffer context init failed: {e}"))?;
            let surface = softbuffer::Surface::new(&ctx, Arc::clone(window))
                .map_err(|e| format!("softbuffer surface init failed: {e}"))?;
            Ok(Self::Cpu {
                _context: ctx,
                surface,
                rasterizer: SoftwareRasterizer::new(),
            })
        };

        let init_hardware = || -> Result<Self, String> {
            let gpu_cfg = GpuContextConfig {
                adapter_preference,
                backend_preference: BackendPreference::All,
                limits: GpuLimits::default(),
                enable_timestamps: false,
            };
            let surf_cfg = SurfaceConfig {
                width,
                height,
                present_mode,
            };
            let (renderer, surface) =
                GpuRenderer::new_with_surface(gpu_cfg, Arc::clone(window), surf_cfg)
                    .map_err(|e| e.to_string())?;
            Ok(Self::Gpu {
                renderer: Box::new(renderer),
                surface: Box::new(surface),
            })
        };

        match choice {
            RenderBackendChoice::Cpu => Ok((init_software()?, None)),
            RenderBackendChoice::Gpu => Ok((init_hardware()?, None)),
            RenderBackendChoice::Auto => match init_hardware() {
                Ok(gpu) => Ok((gpu, None)),
                Err(reason) => Ok((init_software()?, Some(reason))),
            },
        }
    }

    /// Returns which backend is actively presenting frames.
    pub const fn active_backend(&self) -> ActiveBackend {
        match self {
            Self::Gpu { .. } => ActiveBackend::Gpu,
            Self::Cpu { .. } => ActiveBackend::Cpu,
        }
    }

    /// Returns adapter summary name when running on the GPU backend.
    pub fn adapter_name(&self) -> Option<String> {
        match self {
            Self::Gpu { renderer, .. } => Some(renderer.context().adapter_info().name.clone()),
            Self::Cpu { .. } => None,
        }
    }

    /// Returns swapchain pixel format label when running on the GPU backend.
    pub fn surface_format_label(&self) -> Option<String> {
        match self {
            Self::Gpu { surface, .. } => surface.format().map(|f| format!("{f:?}")),
            Self::Cpu { .. } => Some(String::from("SoftbufferRgb32")),
        }
    }

    /// Resizes the active presentation surface. `0x0` (minimized) is ignored safely.
    ///
    /// # Errors
    /// Returns a descriptive error string if reconfiguration fails.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        match self {
            Self::Gpu { renderer, surface } => {
                let _ = surface
                    .resize(renderer.context(), width, height)
                    .map_err(|e| e.to_string())?;
                Ok(())
            }
            Self::Cpu { surface, .. } => {
                if let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) {
                    surface
                        .resize(w, h)
                        .map_err(|e| format!("softbuffer resize failed: {e}"))?;
                }
                Ok(())
            }
        }
    }

    /// Presents `frame` to the OS window surface.
    ///
    /// # Errors
    /// Returns a descriptive error string if rendering or presentation fails fatally.
    pub fn present(
        &mut self,
        frame: &CompositeFrame,
        shaper: &dyn TextShaper,
        paint_limits: PaintLimits,
    ) -> Result<PresentOutcome, String> {
        match self {
            Self::Gpu { renderer, surface } => {
                let out = renderer
                    .present_display_list(
                        surface,
                        &frame.display_list,
                        frame.clear_color,
                        shaper,
                        paint_limits,
                    )
                    .map_err(|e| e.to_string())?;
                match out.status {
                    PresentStatus::Presented => Ok(PresentOutcome::Presented),
                    PresentStatus::PresentedSuboptimal | PresentStatus::ReconfiguredNeedsRedraw => {
                        Ok(PresentOutcome::NeedsRedraw)
                    }
                    PresentStatus::Skipped(_) => Ok(PresentOutcome::Skipped),
                }
            }
            Self::Cpu {
                surface,
                rasterizer,
                ..
            } => {
                let (Some(w), Some(h)) = (
                    NonZeroU32::new(frame.physical_width),
                    NonZeroU32::new(frame.physical_height),
                ) else {
                    return Ok(PresentOutcome::Skipped);
                };
                surface
                    .resize(w, h)
                    .map_err(|e| format!("softbuffer resize failed: {e}"))?;
                let (px, _) = rasterizer
                    .rasterize(
                        &frame.display_list,
                        w.get(),
                        h.get(),
                        frame.clear_color,
                        shaper,
                        paint_limits,
                    )
                    .map_err(|e| e.to_string())?;
                let mut buffer = surface
                    .buffer_mut()
                    .map_err(|e| format!("softbuffer buffer_mut failed: {e}"))?;
                rgba8_to_xrgb32(px.data(), &mut buffer);
                buffer
                    .present()
                    .map_err(|e| format!("softbuffer present failed: {e}"))?;
                Ok(PresentOutcome::Presented)
            }
        }
    }

    /// Renders `frame` to a straight-alpha [`PixelBuffer`] suitable for PNG screenshot capture.
    ///
    /// # Errors
    /// Returns a descriptive error string if offscreen rendering fails.
    pub fn render_screenshot(
        &mut self,
        frame: &CompositeFrame,
        shaper: &dyn TextShaper,
        paint_limits: PaintLimits,
    ) -> Result<PixelBuffer, String> {
        match self {
            Self::Gpu { renderer, .. } => renderer
                .render_display_list(
                    &frame.display_list,
                    frame.physical_width,
                    frame.physical_height,
                    frame.clear_color,
                    shaper,
                    paint_limits,
                )
                .map(|o| o.buffer)
                .map_err(|e| e.to_string()),
            Self::Cpu { rasterizer, .. } => rasterizer
                .rasterize(
                    &frame.display_list,
                    frame.physical_width,
                    frame.physical_height,
                    frame.clear_color,
                    shaper,
                    paint_limits,
                )
                .map(|(b, _)| b)
                .map_err(|e| e.to_string()),
        }
    }
}

/// Converts packed RGBA8 bytes into `softbuffer`'s `0x00RRGGBB` pixel format.
pub fn rgba8_to_xrgb32(rgba: &[u8], dst: &mut [u32]) {
    let (pixels, _) = rgba.as_chunks::<4>();
    for (pixel_out, &[r, g, b, _a]) in dst.iter_mut().zip(pixels) {
        *pixel_out = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_rgba8_to_xrgb32_accurately() {
        let src = [0x12_u8, 0x34, 0x56, 0xFF, 0xAB, 0xCD, 0xEF, 0x80];
        let mut dst = [0_u32; 2];
        rgba8_to_xrgb32(&src, &mut dst);
        assert_eq!(dst, [0x0012_3456, 0x00AB_CDEF]);
    }
}
