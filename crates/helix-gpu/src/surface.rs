//! Optional headless-safe `wgpu::Surface` configuration and error handling.
//!
//! No windowing crate (`winit`) is pulled into `helix-gpu`; callers owning a window
//! can supply a `wgpu::Surface<'_>` and use these helpers to manage configuration,
//! resize validation, and swapchain recovery.

use crate::device::GpuContext;
use crate::error::GpuError;

/// Desired presentation pacing policy.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum PresentModePreference {
    /// Tear-free `VSync` (`Fifo`), universally supported on WebGPU platforms.
    #[default]
    Vsync,
    /// Low-latency mailbox presentation when supported, falling back to `Fifo`.
    LowLatency,
    /// Immediate presentation (may tear) when supported, falling back to `Fifo`.
    Immediate,
}

/// Configuration for an optional swapchain surface.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SurfaceConfig {
    /// Surface width in physical pixels.
    pub width: u32,
    /// Surface height in physical pixels.
    pub height: u32,
    /// Presentation pacing preference.
    pub present_mode: PresentModePreference,
}

/// Health classification of a presentation surface after frame acquisition.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SurfaceState {
    /// Surface is ready for rendering.
    Ready,
    /// Surface succeeded but is suboptimal and should be reconfigured soon.
    Suboptimal,
    /// Surface is occluded (e.g. minimized); skip drawing this frame.
    Occluded,
    /// Surface became outdated (e.g. window resize) and should be reconfigured.
    Outdated,
    /// Surface was lost and must be recreated.
    Lost,
    /// Acquisition timed out; skip this frame gracefully.
    Timeout,
}

/// Translates a `wgpu::CurrentSurfaceTexture` acquisition outcome into a [`SurfaceState`] or [`GpuError`].
///
/// # Errors
/// Returns [`GpuError::SurfaceError`] on surface validation failure.
pub fn handle_surface_result(
    result: &wgpu::CurrentSurfaceTexture,
) -> Result<SurfaceState, GpuError> {
    match result {
        wgpu::CurrentSurfaceTexture::Success(_) => Ok(SurfaceState::Ready),
        wgpu::CurrentSurfaceTexture::Suboptimal(_) => Ok(SurfaceState::Suboptimal),
        wgpu::CurrentSurfaceTexture::Occluded => Ok(SurfaceState::Occluded),
        wgpu::CurrentSurfaceTexture::Outdated => Ok(SurfaceState::Outdated),
        wgpu::CurrentSurfaceTexture::Lost => Ok(SurfaceState::Lost),
        wgpu::CurrentSurfaceTexture::Timeout => Ok(SurfaceState::Timeout),
        wgpu::CurrentSurfaceTexture::Validation => Err(GpuError::SurfaceError(String::from(
            "swapchain surface returned validation error",
        ))),
    }
}

/// Configures `surface` against `ctx`, validating dimensions against `GpuLimits`.
///
/// # Errors
/// Returns [`GpuError::InvalidDimensions`], [`GpuError::LimitExceeded`], or
/// [`GpuError::SurfaceError`] if the adapter cannot present to the surface.
pub fn configure_wgpu_surface(
    surface: &wgpu::Surface<'_>,
    ctx: &GpuContext,
    config: SurfaceConfig,
) -> Result<wgpu::SurfaceConfiguration, GpuError> {
    let _ = ctx
        .effective_limits()
        .check_texture_dimensions(config.width, config.height, 4)?;
    let caps = surface.get_capabilities(ctx.adapter());
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| *f == wgpu::TextureFormat::Rgba8Unorm)
        .or_else(|| caps.formats.first().copied())
        .ok_or_else(|| {
            GpuError::SurfaceError(String::from("surface exposes no texture formats"))
        })?;

    let desired_mode = match config.present_mode {
        PresentModePreference::Vsync => wgpu::PresentMode::Fifo,
        PresentModePreference::LowLatency => wgpu::PresentMode::Mailbox,
        PresentModePreference::Immediate => wgpu::PresentMode::Immediate,
    };
    let present_mode = if caps.present_modes.contains(&desired_mode) {
        desired_mode
    } else {
        wgpu::PresentMode::Fifo
    };
    let alpha_mode = caps
        .alpha_modes
        .first()
        .copied()
        .unwrap_or(wgpu::CompositeAlphaMode::Auto);

    let wgpu_cfg = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        color_space: wgpu::SurfaceColorSpace::Auto,
        width: config.width,
        height: config.height,
        present_mode,
        desired_maximum_frame_latency: 2,
        alpha_mode,
        view_formats: vec![],
    };
    surface.configure(ctx.device(), &wgpu_cfg);
    Ok(wgpu_cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_result_classification() {
        assert_eq!(
            handle_surface_result(&wgpu::CurrentSurfaceTexture::Outdated).unwrap(),
            SurfaceState::Outdated
        );
        assert_eq!(
            handle_surface_result(&wgpu::CurrentSurfaceTexture::Lost).unwrap(),
            SurfaceState::Lost
        );
        assert_eq!(
            handle_surface_result(&wgpu::CurrentSurfaceTexture::Timeout).unwrap(),
            SurfaceState::Timeout
        );
        assert_eq!(
            handle_surface_result(&wgpu::CurrentSurfaceTexture::Occluded).unwrap(),
            SurfaceState::Occluded
        );
        assert!(matches!(
            handle_surface_result(&wgpu::CurrentSurfaceTexture::Validation),
            Err(GpuError::SurfaceError(_))
        ));
    }
}
