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

/// Presentation telemetry tracked by [`SurfaceManager`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SurfaceStats {
    /// Frames successfully submitted and presented to the swapchain.
    pub frames_presented: u64,
    /// Frames skipped (minimized/occluded/timeout).
    pub frames_skipped: u64,
    /// Frames presented with `Suboptimal` status.
    pub suboptimal_frames: u64,
    /// Swapchain reconfigurations executed.
    pub reconfigurations: u64,
    /// Non-zero resize operations applied.
    pub resize_events: u64,
    /// Recoveries triggered by `Outdated` or `Lost` surface states.
    pub lost_recoveries: u64,
}

/// Outcome of a [`crate::GpuRenderer::present_display_list`] call.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PresentStatus {
    /// Frame rendered directly into the swapchain and presented.
    Presented,
    /// Frame presented, but the swapchain reported suboptimal configuration and was reconfigured.
    PresentedSuboptimal,
    /// Swapchain was outdated or lost; it has been reconfigured and the caller should redraw.
    ReconfiguredNeedsRedraw,
    /// Frame skipped gracefully (e.g. minimized `0x0`, occluded, or acquire timeout).
    Skipped(SurfaceState),
}

/// Output returned by [`crate::GpuRenderer::present_display_list`].
#[derive(Copy, Clone, Debug)]
pub struct GpuPresentOutput {
    /// Swapchain presentation status.
    pub status: PresentStatus,
    /// GPU render telemetry (zeroed when skipped/reconfigured).
    pub stats: crate::renderer::GpuFrameStats,
    /// Cumulative surface health telemetry.
    pub surface_stats: SurfaceStats,
    /// Active swapchain texture format.
    pub format: wgpu::TextureFormat,
    /// Active swapchain present mode.
    pub present_mode: wgpu::PresentMode,
}

/// Owns a `wgpu::Surface<'static>` and manages non-sRGB format selection, resize guards
/// (`0x0` minimize safety), reconfiguration, and lifecycle telemetry.
pub struct SurfaceManager {
    surface: wgpu::Surface<'static>,
    config: SurfaceConfig,
    wgpu_config: Option<wgpu::SurfaceConfiguration>,
    configured: bool,
    stats: SurfaceStats,
}

impl SurfaceManager {
    /// Wraps `surface` and configures it immediately if `config` dimensions are non-zero.
    ///
    /// # Errors
    /// Returns [`GpuError`] if non-zero dimensions exceed limits or surface exposes no formats.
    pub fn new(
        surface: wgpu::Surface<'static>,
        ctx: &GpuContext,
        config: SurfaceConfig,
    ) -> Result<Self, GpuError> {
        let mut mgr = Self {
            surface,
            config,
            wgpu_config: None,
            configured: false,
            stats: SurfaceStats::default(),
        };
        if config.width > 0 && config.height > 0 {
            let wcfg = configure_wgpu_surface(&mgr.surface, ctx, config)?;
            mgr.wgpu_config = Some(wcfg);
            mgr.configured = true;
            mgr.stats.reconfigurations += 1;
        }
        Ok(mgr)
    }

    /// Borrows the underlying `wgpu::Surface`.
    pub fn surface(&self) -> &wgpu::Surface<'static> {
        &self.surface
    }

    /// Returns logical surface configuration requested by the caller.
    pub const fn config(&self) -> SurfaceConfig {
        self.config
    }

    /// Returns the active swapchain texture format, if configured.
    pub fn format(&self) -> Option<wgpu::TextureFormat> {
        self.wgpu_config.as_ref().map(|c| c.format)
    }

    /// Returns the active swapchain present mode, if configured.
    pub fn present_mode(&self) -> Option<wgpu::PresentMode> {
        self.wgpu_config.as_ref().map(|c| c.present_mode)
    }

    /// Returns `true` when the swapchain has valid non-zero dimensions and is configured.
    pub const fn is_configured(&self) -> bool {
        self.configured
    }

    /// Returns cumulative surface telemetry.
    pub const fn stats(&self) -> SurfaceStats {
        self.stats
    }

    /// Resizes the swapchain safely. `0x0` (minimized) marks the surface unconfigured without
    /// invoking `wgpu::Surface::configure`.
    ///
    /// Returns `Ok(true)` if configured to a non-zero size, `Ok(false)` if minimized.
    ///
    /// # Errors
    /// Returns [`GpuError`] if non-zero dimensions exceed limits or surface fails configuration.
    pub fn resize(
        &mut self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
    ) -> Result<bool, GpuError> {
        self.config.width = width;
        self.config.height = height;
        if width == 0 || height == 0 {
            self.configured = false;
            return Ok(false);
        }
        let wcfg = configure_wgpu_surface(&self.surface, ctx, self.config)?;
        self.wgpu_config = Some(wcfg);
        self.configured = true;
        self.stats.reconfigurations += 1;
        self.stats.resize_events += 1;
        Ok(true)
    }

    /// Reconfigures the swapchain after `Outdated`, `Lost`, or GPU device recovery.
    ///
    /// # Errors
    /// Returns [`GpuError`] if reconfiguration fails.
    pub fn reconfigure(&mut self, ctx: &GpuContext) -> Result<bool, GpuError> {
        if self.config.width == 0 || self.config.height == 0 {
            self.configured = false;
            return Ok(false);
        }
        let wcfg = configure_wgpu_surface(&self.surface, ctx, self.config)?;
        self.wgpu_config = Some(wcfg);
        self.configured = true;
        self.stats.reconfigurations += 1;
        self.stats.lost_recoveries += 1;
        Ok(true)
    }

    /// Acquires the next swapchain texture.
    pub fn acquire_frame(&self) -> wgpu::CurrentSurfaceTexture {
        self.surface.get_current_texture()
    }

    pub(crate) fn record_presented(&mut self, suboptimal: bool) {
        self.stats.frames_presented += 1;
        if suboptimal {
            self.stats.suboptimal_frames += 1;
        }
    }

    pub(crate) fn record_skipped(&mut self) {
        self.stats.frames_skipped += 1;
    }
}

/// Selects the preferred swapchain format, strongly favoring non-sRGB `Bgra8Unorm` / `Rgba8Unorm`
/// so Helix WGSL sRGB-encoded shader outputs are never double-gamma-encoded.
pub fn choose_surface_format(formats: &[wgpu::TextureFormat]) -> Option<wgpu::TextureFormat> {
    formats
        .iter()
        .copied()
        .find(|f| *f == wgpu::TextureFormat::Bgra8Unorm)
        .or_else(|| {
            formats
                .iter()
                .copied()
                .find(|f| *f == wgpu::TextureFormat::Rgba8Unorm)
        })
        .or_else(|| formats.first().copied())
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
    let format = choose_surface_format(&caps.formats).ok_or_else(|| {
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

    #[test]
    fn choose_surface_format_prefers_non_srgb() {
        assert_eq!(
            choose_surface_format(&[
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::TextureFormat::Bgra8Unorm,
                wgpu::TextureFormat::Rgba8Unorm,
            ]),
            Some(wgpu::TextureFormat::Bgra8Unorm)
        );
        assert_eq!(
            choose_surface_format(&[
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8Unorm,
            ]),
            Some(wgpu::TextureFormat::Rgba8Unorm)
        );
        assert_eq!(
            choose_surface_format(&[wgpu::TextureFormat::Bgra8UnormSrgb]),
            Some(wgpu::TextureFormat::Bgra8UnormSrgb)
        );
        assert_eq!(choose_surface_format(&[]), None);
    }
}
