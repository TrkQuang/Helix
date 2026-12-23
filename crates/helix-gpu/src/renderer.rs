//! End-to-end headless GPU renderer consuming `helix-paint::DisplayList`.

use std::time::Instant;

use helix_core::Color;
use helix_paint::{DisplayList, PaintLimits, PixelBuffer, TextShaper};

use crate::compositor::{compile_display_list, DrawOp};
use crate::device::{GpuContext, GpuContextConfig};
use crate::error::GpuError;
use crate::readback::readback_texture_to_pixel_buffer;
use crate::resource::{
    BufferPool, GpuMemoryBudget, OffscreenTargetPool, PipelineCache, PipelineKind,
};
use crate::surface::{
    GpuPresentOutput, PresentStatus, SurfaceConfig, SurfaceManager, SurfaceState,
};
use crate::sync::block_on;
use crate::texture::{AtlasInsertStatus, GlyphAtlas, DEFAULT_ATLAS_DIM};
use crate::upload::{
    encode_layer_uniform, encode_rounded_clip_table, encode_viewport_uniform,
    UNIT_QUAD_INDICES_BYTES, UNIT_QUAD_VERTICES_BYTES,
};

/// Detailed per-frame timing, draw-call, cache, and memory telemetry from [`GpuRenderer`].
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct GpuFrameStats {
    /// Time spent compiling `DisplayList` into batches + shaping glyphs (ns).
    pub compile_and_shape_ns: u64,
    /// Time spent uploading vertex/storage/uniform/glyph payloads (ns).
    pub upload_ns: u64,
    /// Time spent encoding WebGPU render passes (ns).
    pub encode_ns: u64,
    /// Time spent submitting command buffers and waiting for GPU completion (ns).
    pub submit_wait_ns: u64,
    /// Time spent on texture-to-CPU readback, depadding, and un-premultiplying (ns).
    pub readback_ns: u64,
    /// Hardware GPU execution time from timestamp queries, if supported and enabled (ns).
    pub gpu_timestamp_ns: Option<u64>,
    /// Total draw calls issued across all render passes.
    pub draw_calls: usize,
    /// Total coalesced primitive batches emitted.
    pub batch_count: usize,
    /// Total render passes executed (root + compositing layers).
    pub render_passes: usize,
    /// Total rectangle/rounded-rectangle instances drawn.
    pub rect_instances: u32,
    /// Total border instances drawn.
    pub border_instances: u32,
    /// Total glyph instances drawn.
    pub glyph_instances: u32,
    /// Total offscreen compositing layers created.
    pub layer_count: usize,
    /// Live tracked GPU textures (targets + atlas).
    pub live_textures: usize,
    /// Live tracked GPU buffers (excluding staging).
    pub live_buffers: usize,
    /// Exact tracked GPU allocation bytes across pools and glyph atlas.
    pub tracked_gpu_bytes: usize,
    /// Aligned/padded GPU memory estimate in bytes.
    pub estimated_gpu_bytes: usize,
    /// CPU-visible staging buffer bytes used for readback.
    pub staging_bytes: usize,
    /// Total driver-reported physical VRAM bytes (`None` on standard WebGPU).
    pub driver_reported_memory_bytes: Option<u64>,
    /// Cumulative pipeline cache hits.
    pub pipeline_cache_hits: u64,
    /// Cumulative pipeline cache misses.
    pub pipeline_cache_misses: u64,
    /// Cumulative glyph atlas hits.
    pub glyph_atlas_hits: u64,
    /// Cumulative glyph atlas misses.
    pub glyph_atlas_misses: u64,
    /// Logical upload bytes written this frame (buffers + glyph uploads).
    pub uploaded_bytes: usize,
    /// Number of times glyph atlas filled and reset during rendering.
    pub atlas_resets: u64,
}

/// Output returned by [`GpuRenderer::render_display_list`].
#[derive(Clone, Debug)]
pub struct GpuRenderOutput {
    /// Straight-alpha RGBA8 rendered image read back from the GPU.
    pub buffer: PixelBuffer,
    /// Measured per-frame telemetry.
    pub stats: GpuFrameStats,
}

/// Hardware-accelerated `wgpu` rendering backend consuming immutable [`DisplayList`]s.
pub struct GpuRenderer {
    ctx: GpuContext,
    budget: GpuMemoryBudget,
    buffer_pool: BufferPool,
    target_pool: OffscreenTargetPool,
    pipeline_cache: PipelineCache,
    glyph_atlas: Option<GlyphAtlas>,
    quad_vbuf: Option<wgpu::Buffer>,
    quad_ibuf: Option<wgpu::Buffer>,
    frame_counter: u64,
}

impl GpuRenderer {
    /// Initializes a GPU context, resource pools, and glyph atlas.
    ///
    /// # Errors
    /// Returns [`GpuError`] if no suitable adapter exists, device creation fails, or limits fail.
    pub fn new(config: GpuContextConfig) -> Result<Self, GpuError> {
        let ctx = GpuContext::new(config)?;
        Self::from_context(ctx)
    }

    /// Initializes a GPU context, swapchain [`SurfaceManager`], resource pools, and glyph atlas
    /// compatible with the provided window `target` (`Arc<Window>`).
    ///
    /// # Errors
    /// Returns [`GpuError`] if surface creation, adapter selection, device creation, or surface
    /// configuration fails.
    pub fn new_with_surface(
        config: GpuContextConfig,
        target: impl Into<wgpu::SurfaceTarget<'static>>,
        surface_config: SurfaceConfig,
    ) -> Result<(Self, SurfaceManager), GpuError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(target)
            .map_err(|e| GpuError::SurfaceError(e.to_string()))?;
        let ctx = GpuContext::from_instance_for_surface(instance, config, &surface)?;
        let surface_mgr = SurfaceManager::new(surface, &ctx, surface_config)?;
        let renderer = Self::from_context(ctx)?;
        Ok((renderer, surface_mgr))
    }

    fn from_context(ctx: GpuContext) -> Result<Self, GpuError> {
        let effective = ctx.effective_limits();
        let mut budget = GpuMemoryBudget::new(effective);
        let glyph_atlas = Some(GlyphAtlas::new(
            ctx.device(),
            &mut budget,
            DEFAULT_ATLAS_DIM,
        )?);
        let (quad_vert_buf, quad_idx_buf) = create_unit_quad_buffers(ctx.device());
        Ok(Self {
            ctx,
            budget,
            buffer_pool: BufferPool::new(),
            target_pool: OffscreenTargetPool::new(),
            pipeline_cache: PipelineCache::new(),
            glyph_atlas,
            quad_vbuf: Some(quad_vert_buf),
            quad_ibuf: Some(quad_idx_buf),
            frame_counter: 0,
        })
    }

    /// Borrows the active [`GpuContext`].
    pub fn context(&self) -> &GpuContext {
        &self.ctx
    }

    /// Returns current GPU memory accounting snapshot.
    pub fn memory_accounting(&self) -> crate::resource::GpuMemoryAccounting {
        self.budget.accounting()
    }

    /// Returns cumulative pipeline cache hit rate (`0.0..=1.0`).
    pub fn pipeline_cache_hit_rate(&self) -> f64 {
        self.pipeline_cache.hit_rate()
    }

    /// Returns current glyph atlas telemetry.
    pub fn glyph_atlas_stats(&self) -> crate::texture::GlyphAtlasStats {
        self.glyph_atlas
            .as_ref()
            .map_or_else(Default::default, GlyphAtlas::stats)
    }

    /// Attempts to recover after a device-loss event, recreating pools, pipelines, and atlas.
    ///
    /// # Errors
    /// Returns [`GpuError`] if device recovery fails.
    pub fn recover_device(&mut self) -> Result<(), GpuError> {
        self.recover_device_inner(None)
    }

    /// Recovers after a device-loss event and reconfigures `surface_mgr` against the new device.
    ///
    /// # Errors
    /// Returns [`GpuError`] if recovery or swapchain reconfiguration fails.
    pub fn recover_device_for_surface(
        &mut self,
        surface_mgr: &mut SurfaceManager,
    ) -> Result<(), GpuError> {
        self.recover_device_inner(Some(surface_mgr.surface()))?;
        let _ = surface_mgr.reconfigure(&self.ctx)?;
        Ok(())
    }

    fn recover_device_inner(
        &mut self,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<(), GpuError> {
        self.pipeline_cache.clear();
        self.buffer_pool.clear(&mut self.budget);
        self.target_pool.clear(&mut self.budget);
        if let Some(atlas) = self.glyph_atlas.take() {
            atlas.release_budget(&mut self.budget);
        }
        self.quad_vbuf = None;
        self.quad_ibuf = None;
        self.budget.reset_live();

        self.ctx.recover_for_surface(surface)?;
        self.budget.set_limits(self.ctx.effective_limits());
        self.glyph_atlas = Some(GlyphAtlas::new(
            self.ctx.device(),
            &mut self.budget,
            DEFAULT_ATLAS_DIM,
        )?);
        let (vbuf, ibuf) = create_unit_quad_buffers(self.ctx.device());
        self.quad_vbuf = Some(vbuf);
        self.quad_ibuf = Some(ibuf);
        Ok(())
    }

    /// Renders `display_list` on the GPU into a headless offscreen texture and reads back RGBA8.
    ///
    /// # Errors
    /// Returns [`GpuError`] on invalid dimensions, limit breaches, validation/OOM errors,
    /// device loss, or readback failures. Never silently falls back to CPU.
    #[allow(clippy::too_many_lines)]
    pub fn render_display_list(
        &mut self,
        display_list: &DisplayList,
        width: u32,
        height: u32,
        clear_color: Color,
        shaper: &dyn TextShaper,
        paint_limits: PaintLimits,
    ) -> Result<GpuRenderOutput, GpuError> {
        if self.ctx.is_device_lost() {
            self.recover_device()?;
        }
        let gpu_limits = self.ctx.effective_limits();
        self.budget.set_limits(gpu_limits);
        let _ = paint_limits
            .check_image_dimensions(width, height)
            .map_err(GpuError::PaintError)?;
        let _ = gpu_limits.check_texture_dimensions(width, height, 4)?;
        let _ = gpu_limits.check_readback_size(width, height)?;

        self.frame_counter = self.frame_counter.wrapping_add(1);
        let frame_id = self.frame_counter;
        let target_format = wgpu::TextureFormat::Rgba8Unorm;

        // Open error scopes so driver OOM/validation issues surface cleanly instead of panicking.
        let oom_scope = self
            .ctx
            .device()
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = self
            .ctx
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);

        let result = self.render_frame_inner(
            display_list,
            width,
            height,
            clear_color,
            shaper,
            paint_limits,
            gpu_limits,
            frame_id,
            target_format,
            None,
        );

        let val_err = block_on(val_scope.pop());
        let oom_err = block_on(oom_scope.pop());

        // Always return per-frame resources to pools even on error.
        self.target_pool.end_frame(&mut self.budget);
        self.buffer_pool.end_frame(&mut self.budget);

        if let Some(err) = oom_err {
            return Err(GpuError::OutOfMemory(err.to_string()));
        }
        if let Some(err) = val_err {
            return Err(GpuError::ValidationError(err.to_string()));
        }
        result
    }

    /// Renders `display_list` directly into `surface_mgr`'s swapchain texture and presents it
    /// with **zero** GPU-to-CPU readback stall.
    ///
    /// Child opacity layers still render into pooled `Rgba8Unorm` offscreen textures and
    /// composite cleanly into the swapchain's native format (preferring non-sRGB `Bgra8Unorm`).
    ///
    /// # Errors
    /// Returns [`GpuError`] on limit breaches, device loss, or surface validation failures.
    #[allow(clippy::too_many_lines)]
    pub fn present_display_list(
        &mut self,
        surface_mgr: &mut SurfaceManager,
        display_list: &DisplayList,
        clear_color: Color,
        shaper: &dyn TextShaper,
        paint_limits: PaintLimits,
    ) -> Result<GpuPresentOutput, GpuError> {
        if self.ctx.is_device_lost() {
            self.recover_device_for_surface(surface_mgr)?;
        }
        let cfg = surface_mgr.config();
        let format = surface_mgr
            .format()
            .unwrap_or(wgpu::TextureFormat::Bgra8Unorm);
        let present_mode = surface_mgr
            .present_mode()
            .unwrap_or(wgpu::PresentMode::Fifo);

        if !surface_mgr.is_configured() || cfg.width == 0 || cfg.height == 0 {
            surface_mgr.record_skipped();
            return Ok(GpuPresentOutput {
                status: PresentStatus::Skipped(SurfaceState::Occluded),
                stats: GpuFrameStats::default(),
                surface_stats: surface_mgr.stats(),
                format,
                present_mode,
            });
        }

        let (surface_tex, suboptimal) = match surface_mgr.acquire_frame() {
            wgpu::CurrentSurfaceTexture::Success(t) => (t, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(t) => (t, true),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                let _ = surface_mgr.reconfigure(&self.ctx)?;
                return Ok(GpuPresentOutput {
                    status: PresentStatus::ReconfiguredNeedsRedraw,
                    stats: GpuFrameStats::default(),
                    surface_stats: surface_mgr.stats(),
                    format: surface_mgr.format().unwrap_or(format),
                    present_mode: surface_mgr.present_mode().unwrap_or(present_mode),
                });
            }
            wgpu::CurrentSurfaceTexture::Occluded => {
                surface_mgr.record_skipped();
                return Ok(GpuPresentOutput {
                    status: PresentStatus::Skipped(SurfaceState::Occluded),
                    stats: GpuFrameStats::default(),
                    surface_stats: surface_mgr.stats(),
                    format,
                    present_mode,
                });
            }
            wgpu::CurrentSurfaceTexture::Timeout => {
                surface_mgr.record_skipped();
                return Ok(GpuPresentOutput {
                    status: PresentStatus::Skipped(SurfaceState::Timeout),
                    stats: GpuFrameStats::default(),
                    surface_stats: surface_mgr.stats(),
                    format,
                    present_mode,
                });
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(GpuError::SurfaceError(String::from(
                    "swapchain returned validation error",
                )));
            }
        };

        let gpu_limits = self.ctx.effective_limits();
        self.budget.set_limits(gpu_limits);
        let _ = gpu_limits.check_texture_dimensions(cfg.width, cfg.height, 4)?;
        self.frame_counter = self.frame_counter.wrapping_add(1);
        let frame_id = self.frame_counter;
        let view = surface_tex
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let oom_scope = self
            .ctx
            .device()
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let val_scope = self
            .ctx
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);

        let stats_res = self.render_frame_inner(
            display_list,
            cfg.width,
            cfg.height,
            clear_color,
            shaper,
            paint_limits,
            gpu_limits,
            frame_id,
            format,
            Some(&view),
        );

        let val_err = block_on(val_scope.pop());
        let oom_err = block_on(oom_scope.pop());
        self.target_pool.end_frame(&mut self.budget);
        self.buffer_pool.end_frame(&mut self.budget);

        if let Some(err) = oom_err {
            return Err(GpuError::OutOfMemory(err.to_string()));
        }
        if let Some(err) = val_err {
            return Err(GpuError::ValidationError(err.to_string()));
        }
        let frame_stats = stats_res?.stats;
        self.ctx.queue().present(surface_tex);
        surface_mgr.record_presented(suboptimal);
        let status = if suboptimal {
            let _ = surface_mgr.reconfigure(&self.ctx);
            PresentStatus::PresentedSuboptimal
        } else {
            PresentStatus::Presented
        };
        Ok(GpuPresentOutput {
            status,
            stats: frame_stats,
            surface_stats: surface_mgr.stats(),
            format,
            present_mode,
        })
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)]
    fn render_frame_inner(
        &mut self,
        display_list: &DisplayList,
        width: u32,
        height: u32,
        clear_color: Color,
        shaper: &dyn TextShaper,
        paint_limits: PaintLimits,
        gpu_limits: crate::limits::GpuLimits,
        frame_id: u64,
        root_format: wgpu::TextureFormat,
        root_surface_view: Option<&wgpu::TextureView>,
    ) -> Result<GpuRenderOutput, GpuError> {
        let mut stats = GpuFrameStats::default();
        let t_compile = Instant::now();
        let mut upload_bytes_accum = 0_usize;
        let atlas_before = self.glyph_atlas_stats();

        let atlas = self.glyph_atlas.as_mut().ok_or_else(|| {
            GpuError::DeviceLost(String::from("glyph atlas missing after device reset"))
        })?;
        // Reset before frame compilation when nearly full so earlier glyphs in the
        // same command buffer never suffer mid-frame UV aliasing.
        if atlas.utilization_ratio() > 0.85 {
            atlas.reset(&mut self.budget);
        }
        let queue = self.ctx.queue();
        let compiled = compile_display_list(
            display_list,
            width,
            height,
            clear_color,
            shaper,
            paint_limits,
            gpu_limits,
            |bitmap| {
                match atlas.try_get_or_insert(
                    queue,
                    bitmap,
                    frame_id,
                    &mut upload_bytes_accum,
                    gpu_limits.max_upload_bytes,
                ) {
                    Ok(region) => Ok(region.map(|r| r.uv_rect)),
                    Err(AtlasInsertStatus::AtlasFull) => {
                        // Reset atlas once when full; single-glyph retry ensures forward progress.
                        atlas.reset(&mut self.budget);
                        match atlas.try_get_or_insert(
                            queue,
                            bitmap,
                            frame_id,
                            &mut upload_bytes_accum,
                            gpu_limits.max_upload_bytes,
                        ) {
                            Ok(region) => Ok(region.map(|r| r.uv_rect)),
                            Err(_) => Ok(None),
                        }
                    }
                    Err(AtlasInsertStatus::UploadLimitExceeded { actual, limit }) => Err(
                        GpuError::LimitExceeded(helix_core::HelixError::LimitExceeded {
                            resource: "gpu_upload_bytes",
                            actual,
                            limit,
                        }),
                    ),
                }
            },
        )?;
        stats.compile_and_shape_ns = ns_since(t_compile);
        stats.rect_instances = compiled.rect_instances;
        stats.border_instances = compiled.border_instances;
        stats.glyph_instances = compiled.glyph_instances;
        stats.layer_count = compiled.layer_count;
        stats.render_passes = compiled.passes.len();

        let atlas_after = self.glyph_atlas_stats();
        stats.glyph_atlas_hits = atlas_after.hits;
        stats.glyph_atlas_misses = atlas_after.misses;
        stats.atlas_resets = atlas_after
            .atlas_resets
            .saturating_sub(atlas_before.atlas_resets);

        let t_upload = Instant::now();
        let device = self.ctx.device();
        let queue = self.ctx.queue();

        let layer_format = wgpu::TextureFormat::Rgba8Unorm;
        // Pre-warm pipelines for both root surface format and child layer format (`Rgba8Unorm`).
        let _ = self
            .pipeline_cache
            .get_or_create(device, PipelineKind::Rect, root_format);
        let _ = self
            .pipeline_cache
            .get_or_create(device, PipelineKind::Border, root_format);
        let _ = self
            .pipeline_cache
            .get_or_create(device, PipelineKind::Glyph, root_format);
        let _ = self
            .pipeline_cache
            .get_or_create(device, PipelineKind::Layer, root_format);
        if root_format != layer_format {
            let _ = self
                .pipeline_cache
                .get_or_create(device, PipelineKind::Rect, layer_format);
            let _ = self
                .pipeline_cache
                .get_or_create(device, PipelineKind::Border, layer_format);
            let _ = self
                .pipeline_cache
                .get_or_create(device, PipelineKind::Glyph, layer_format);
            let _ = self
                .pipeline_cache
                .get_or_create(device, PipelineKind::Layer, layer_format);
        }
        let _ = self.pipeline_cache.nearest_sampler(device);

        // Acquire per-frame render targets (root pass skips pool when rendering straight to swapchain).
        let mut pass_targets: Vec<Option<usize>> = Vec::with_capacity(compiled.passes.len());
        for (i, pass) in compiled.passes.iter().enumerate() {
            if i == compiled.root_pass && root_surface_view.is_some() {
                pass_targets.push(None);
                continue;
            }
            let label = if i == compiled.root_pass {
                "helix-gpu-root-target"
            } else {
                "helix-gpu-layer-target"
            };
            let tidx = self.target_pool.acquire_target(
                device,
                &mut self.budget,
                pass.width,
                pass.height,
                frame_id,
                label,
            )?;
            pass_targets.push(Some(tidx));
        }

        // Upload rounded clip table once per frame.
        let clip_table_bytes = encode_rounded_clip_table(&compiled.rounded_clips);
        upload_bytes_accum = upload_bytes_accum.saturating_add(clip_table_bytes.len());
        gpu_limits.check_upload_bytes(upload_bytes_accum)?;
        let clip_ubuf_idx = self.buffer_pool.acquire(
            device,
            &mut self.budget,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            clip_table_bytes.len(),
            frame_id,
            "helix-gpu-clip-table",
        )?;
        queue.write_buffer(
            &self.buffer_pool.get_in_use(clip_ubuf_idx).buffer,
            0,
            &clip_table_bytes,
        );

        // Upload instanced primitive buffers (rects, borders, glyphs).
        let rect_buf_idx = if compiled.rect_bytes.is_empty() {
            None
        } else {
            upload_bytes_accum = upload_bytes_accum.saturating_add(compiled.rect_bytes.len());
            gpu_limits.check_upload_bytes(upload_bytes_accum)?;
            let idx = self.buffer_pool.acquire(
                device,
                &mut self.budget,
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                compiled.rect_bytes.len(),
                frame_id,
                "helix-gpu-rect-instances",
            )?;
            queue.write_buffer(
                &self.buffer_pool.get_in_use(idx).buffer,
                0,
                compiled.rect_bytes.as_bytes(),
            );
            Some(idx)
        };

        let border_buf_idx = {
            let min_sz = compiled.border_bytes.len().max(256);
            if !compiled.border_bytes.is_empty() {
                upload_bytes_accum = upload_bytes_accum.saturating_add(compiled.border_bytes.len());
                gpu_limits.check_upload_bytes(upload_bytes_accum)?;
            }
            let idx = self.buffer_pool.acquire(
                device,
                &mut self.budget,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                min_sz,
                frame_id,
                "helix-gpu-border-storage",
            )?;
            if !compiled.border_bytes.is_empty() {
                queue.write_buffer(
                    &self.buffer_pool.get_in_use(idx).buffer,
                    0,
                    compiled.border_bytes.as_bytes(),
                );
            }
            idx
        };

        let glyph_buf_idx = if compiled.glyph_bytes.is_empty() {
            None
        } else {
            upload_bytes_accum = upload_bytes_accum.saturating_add(compiled.glyph_bytes.len());
            gpu_limits.check_upload_bytes(upload_bytes_accum)?;
            let idx = self.buffer_pool.acquire(
                device,
                &mut self.budget,
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                compiled.glyph_bytes.len(),
                frame_id,
                "helix-gpu-glyph-instances",
            )?;
            queue.write_buffer(
                &self.buffer_pool.get_in_use(idx).buffer,
                0,
                compiled.glyph_bytes.as_bytes(),
            );
            Some(idx)
        };

        // Pre-allocate viewport uniform buffers (one per pass) & layer composite uniform buffers.
        let mut vp_buf_indices = Vec::with_capacity(compiled.passes.len());
        for pass in &compiled.passes {
            let bytes = encode_viewport_uniform(pass.width as f32, pass.height as f32);
            let idx = self.buffer_pool.acquire(
                device,
                &mut self.budget,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                bytes.len(),
                frame_id,
                "helix-gpu-viewport-uniform",
            )?;
            queue.write_buffer(&self.buffer_pool.get_in_use(idx).buffer, 0, &bytes);
            vp_buf_indices.push(idx);
        }

        let mut layer_ubufs: Vec<usize> = Vec::new();
        for &pass_idx in &compiled.execution_order {
            let pass = &compiled.passes[pass_idx];
            for op in &pass.ops {
                if let DrawOp::CompositeLayer {
                    dst_rect,
                    opacity,
                    clip_start,
                    clip_count,
                    ..
                } = *op
                {
                    let bytes = encode_layer_uniform(dst_rect, opacity, clip_start, clip_count);
                    let idx = self.buffer_pool.acquire(
                        device,
                        &mut self.budget,
                        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        bytes.len(),
                        frame_id,
                        "helix-gpu-layer-uniform",
                    )?;
                    queue.write_buffer(&self.buffer_pool.get_in_use(idx).buffer, 0, &bytes);
                    layer_ubufs.push(idx);
                }
            }
        }
        stats.upload_ns = ns_since(t_upload);
        stats.uploaded_bytes = upload_bytes_accum;

        // Build bind groups & encode render passes in bottom-up execution order.
        let t_encode = Instant::now();
        let rect_bundle_root =
            self.pipeline_cache
                .get_or_create(device, PipelineKind::Rect, root_format);
        let rect_global_bgl = rect_bundle_root.global_layout.clone();
        let rect_pipe_root = rect_bundle_root.pipeline.clone();
        let rect_pipe_layer = self
            .pipeline_cache
            .get_or_create(device, PipelineKind::Rect, layer_format)
            .pipeline
            .clone();

        let border_bundle_root =
            self.pipeline_cache
                .get_or_create(device, PipelineKind::Border, root_format);
        let border_global_bgl = border_bundle_root.global_layout.clone();
        let border_pipe_root = border_bundle_root.pipeline.clone();
        let border_pipe_layer = self
            .pipeline_cache
            .get_or_create(device, PipelineKind::Border, layer_format)
            .pipeline
            .clone();

        let glyph_bundle_root =
            self.pipeline_cache
                .get_or_create(device, PipelineKind::Glyph, root_format);
        let glyph_global_bgl = glyph_bundle_root.global_layout.clone();
        let glyph_res_bgl = glyph_bundle_root
            .resource_layout
            .clone()
            .expect("glyph resource layout");
        let glyph_pipe_root = glyph_bundle_root.pipeline.clone();
        let glyph_pipe_layer = self
            .pipeline_cache
            .get_or_create(device, PipelineKind::Glyph, layer_format)
            .pipeline
            .clone();

        let layer_bundle_root =
            self.pipeline_cache
                .get_or_create(device, PipelineKind::Layer, root_format);
        let layer_global_bgl = layer_bundle_root.global_layout.clone();
        let layer_res_bgl = layer_bundle_root
            .resource_layout
            .clone()
            .expect("layer resource layout");
        let layer_pipe_root = layer_bundle_root.pipeline.clone();
        let layer_pipe_layer = self
            .pipeline_cache
            .get_or_create(device, PipelineKind::Layer, layer_format)
            .pipeline
            .clone();

        let sampler = self.pipeline_cache.nearest_sampler(device).clone();
        let atlas_view = self.glyph_atlas.as_ref().expect("atlas live").view();
        let glyph_atlas_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("helix-gpu-glyph-atlas-bg"),
            layout: &glyph_res_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let clip_ubuf = &self.buffer_pool.get_in_use(clip_ubuf_idx).buffer;
        let border_sbuf = &self.buffer_pool.get_in_use(border_buf_idx).buffer;
        let quad_vert_buf = self.quad_vbuf.as_ref().expect("quad vbuf live");
        let quad_idx_buf = self.quad_ibuf.as_ref().expect("quad ibuf live");

        // Skip hardware timestamp readback stalls during direct swapchain presentation.
        let ts_resources = if root_surface_view.is_some() {
            None
        } else {
            self.ctx.timestamp_period_ns().map(|period_ns| {
                let qs = device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("helix-gpu-ts-queries"),
                    ty: wgpu::QueryType::Timestamp,
                    count: 2,
                });
                let resolve_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("helix-gpu-ts-resolve"),
                    size: 16,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                });
                let read_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("helix-gpu-ts-read"),
                    size: 16,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                (period_ns, qs, resolve_buf, read_buf)
            })
        };

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("helix-gpu-frame-encoder"),
        });

        let mut layer_ubuf_cursor = 0_usize;
        let exec_len = compiled.execution_order.len();
        for (exec_pos, &pass_idx) in compiled.execution_order.iter().enumerate() {
            let pass = &compiled.passes[pass_idx];
            let is_root = pass_idx == compiled.root_pass;
            let target_view = if is_root {
                if let Some(sv) = root_surface_view {
                    sv
                } else {
                    &self
                        .target_pool
                        .get_in_use(pass_targets[pass_idx].expect("root target pooled"))
                        .view
                }
            } else {
                &self
                    .target_pool
                    .get_in_use(pass_targets[pass_idx].expect("layer target pooled"))
                    .view
            };
            let rect_pipe = if is_root {
                &rect_pipe_root
            } else {
                &rect_pipe_layer
            };
            let border_pipe = if is_root {
                &border_pipe_root
            } else {
                &border_pipe_layer
            };
            let glyph_pipe = if is_root {
                &glyph_pipe_root
            } else {
                &glyph_pipe_layer
            };
            let layer_pipe = if is_root {
                &layer_pipe_root
            } else {
                &layer_pipe_layer
            };
            let vp_buf = &self.buffer_pool.get_in_use(vp_buf_indices[pass_idx]).buffer;

            let rect_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("helix-gpu-rect-bg"),
                layout: &rect_global_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: vp_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: clip_ubuf.as_entire_binding(),
                    },
                ],
            });
            let border_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("helix-gpu-border-bg"),
                layout: &border_global_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: vp_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: clip_ubuf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: border_sbuf.as_entire_binding(),
                    },
                ],
            });
            let glyph_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("helix-gpu-glyph-bg"),
                layout: &glyph_global_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: vp_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: clip_ubuf.as_entire_binding(),
                    },
                ],
            });
            let layer_g_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("helix-gpu-layer-g-bg"),
                layout: &layer_global_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: vp_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: clip_ubuf.as_entire_binding(),
                    },
                ],
            });

            // Premultiplied clear color matching straight-alpha CPU clear.
            let ca = f64::from(pass.clear_color.a) / 255.0;
            let clear = wgpu::Color {
                r: (f64::from(pass.clear_color.r) / 255.0) * ca,
                g: (f64::from(pass.clear_color.g) / 255.0) * ca,
                b: (f64::from(pass.clear_color.b) / 255.0) * ca,
                a: ca,
            };

            let ts_writes = ts_resources.as_ref().and_then(|(_, qs, _, _)| {
                let begin = (exec_pos == 0).then_some(0_u32);
                let end = (exec_pos + 1 == exec_len).then_some(1_u32);
                (begin.is_some() || end.is_some()).then_some(wgpu::RenderPassTimestampWrites {
                    query_set: qs,
                    beginning_of_pass_write_index: begin,
                    end_of_pass_write_index: end,
                })
            });

            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("helix-gpu-render-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: ts_writes,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            rpass.set_vertex_buffer(0, quad_vert_buf.slice(..));
            rpass.set_index_buffer(quad_idx_buf.slice(..), wgpu::IndexFormat::Uint16);

            for op in &pass.ops {
                match *op {
                    DrawOp::Rects {
                        scissor,
                        start,
                        count,
                    } => {
                        let Some(rb_idx) = rect_buf_idx else {
                            continue;
                        };
                        let rbuf = &self.buffer_pool.get_in_use(rb_idx).buffer;
                        rpass.set_pipeline(rect_pipe);
                        rpass.set_bind_group(0, &rect_bg, &[]);
                        rpass.set_scissor_rect(scissor.x, scissor.y, scissor.width, scissor.height);
                        rpass.set_vertex_buffer(1, rbuf.slice(..));
                        rpass.draw_indexed(0..6, 0, start..start + count);
                        stats.draw_calls += 1;
                        stats.batch_count += 1;
                    }
                    DrawOp::Borders {
                        scissor,
                        start,
                        count,
                    } => {
                        rpass.set_pipeline(border_pipe);
                        rpass.set_bind_group(0, &border_bg, &[]);
                        rpass.set_scissor_rect(scissor.x, scissor.y, scissor.width, scissor.height);
                        rpass.draw_indexed(0..6, 0, start..start + count);
                        stats.draw_calls += 1;
                        stats.batch_count += 1;
                    }
                    DrawOp::Glyphs {
                        scissor,
                        start,
                        count,
                    } => {
                        let Some(gb_idx) = glyph_buf_idx else {
                            continue;
                        };
                        let gbuf = &self.buffer_pool.get_in_use(gb_idx).buffer;
                        rpass.set_pipeline(glyph_pipe);
                        rpass.set_bind_group(0, &glyph_bg, &[]);
                        rpass.set_bind_group(1, &glyph_atlas_bg, &[]);
                        rpass.set_scissor_rect(scissor.x, scissor.y, scissor.width, scissor.height);
                        rpass.set_vertex_buffer(1, gbuf.slice(..));
                        rpass.draw_indexed(0..6, 0, start..start + count);
                        stats.draw_calls += 1;
                        stats.batch_count += 1;
                    }
                    DrawOp::CompositeLayer {
                        scissor, layer_idx, ..
                    } => {
                        let u_idx = layer_ubufs[layer_ubuf_cursor];
                        layer_ubuf_cursor += 1;
                        let child_view = &self
                            .target_pool
                            .get_in_use(pass_targets[layer_idx].expect("child layer pooled"))
                            .view;
                        let l_ubuf = &self.buffer_pool.get_in_use(u_idx).buffer;
                        let l_res_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("helix-gpu-layer-res-bg"),
                            layout: &layer_res_bgl,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: wgpu::BindingResource::TextureView(child_view),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::Sampler(&sampler),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 2,
                                    resource: l_ubuf.as_entire_binding(),
                                },
                            ],
                        });
                        rpass.set_pipeline(layer_pipe);
                        rpass.set_bind_group(0, &layer_g_bg, &[]);
                        rpass.set_bind_group(1, &l_res_bg, &[]);
                        rpass.set_scissor_rect(scissor.x, scissor.y, scissor.width, scissor.height);
                        rpass.draw_indexed(0..6, 0, 0..1);
                        stats.draw_calls += 1;
                        stats.batch_count += 1;
                    }
                }
            }
        }

        if let Some((_, ref qs, ref resolve_buf, ref read_buf)) = ts_resources {
            encoder.resolve_query_set(qs, 0..2, resolve_buf, 0);
            encoder.copy_buffer_to_buffer(resolve_buf, 0, read_buf, 0, 16);
        }
        stats.encode_ns = ns_since(t_encode);

        let t_submit = Instant::now();
        queue.submit([encoder.finish()]);
        let buffer = if root_surface_view.is_some() {
            stats.submit_wait_ns = ns_since(t_submit);
            PixelBuffer::new(1, 1, Color::TRANSPARENT, paint_limits)
                .map_err(GpuError::PaintError)?
        } else {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            stats.submit_wait_ns = ns_since(t_submit);

            if let Some((period_ns, _, _, ref read_buf)) = ts_resources {
                stats.gpu_timestamp_ns = read_timestamp_delta_ns(device, read_buf, period_ns);
            }

            // Read back root texture to straight-alpha PixelBuffer.
            let root_tex = &self
                .target_pool
                .get_in_use(pass_targets[compiled.root_pass].expect("root target pooled"))
                .texture;
            let (buf, rb_metrics) = readback_texture_to_pixel_buffer(
                &self.ctx,
                &mut self.buffer_pool,
                &mut self.budget,
                root_tex,
                width,
                height,
                gpu_limits,
                paint_limits,
                frame_id,
            )?;
            stats.readback_ns = rb_metrics.readback_time_ns;
            stats.staging_bytes = rb_metrics.staging_bytes;
            buf
        };

        let acct = self.budget.accounting();
        stats.live_textures = acct.live_textures;
        stats.live_buffers = acct.live_buffers;
        stats.tracked_gpu_bytes = acct.tracked_gpu_allocations_bytes;
        stats.estimated_gpu_bytes = acct.estimated_gpu_memory_bytes;
        stats.driver_reported_memory_bytes = acct.driver_reported_memory_bytes;
        stats.pipeline_cache_hits = self.pipeline_cache.hits();
        stats.pipeline_cache_misses = self.pipeline_cache.misses();

        Ok(GpuRenderOutput { buffer, stats })
    }
}

fn create_unit_quad_buffers(device: &wgpu::Device) -> (wgpu::Buffer, wgpu::Buffer) {
    let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("helix-gpu-unit-quad-vbuf"),
        size: UNIT_QUAD_VERTICES_BYTES.len() as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    vbuf.slice(..)
        .get_mapped_range_mut()
        .expect("freshly mapped unit quad vertex buffer")
        .copy_from_slice(&UNIT_QUAD_VERTICES_BYTES);
    vbuf.unmap();

    let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("helix-gpu-unit-quad-ibuf"),
        size: UNIT_QUAD_INDICES_BYTES.len() as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    ibuf.slice(..)
        .get_mapped_range_mut()
        .expect("freshly mapped unit quad index buffer")
        .copy_from_slice(&UNIT_QUAD_INDICES_BYTES);
    ibuf.unmap();
    (vbuf, ibuf)
}

fn read_timestamp_delta_ns(
    device: &wgpu::Device,
    read_buf: &wgpu::Buffer,
    period_ns: f32,
) -> Option<u64> {
    let slice = read_buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
    rx.recv().ok()?.ok()?;
    let delta = {
        let view = slice.get_mapped_range().ok()?;
        let t0 = u64::from_le_bytes(view[0..8].try_into().ok()?);
        let t1 = u64::from_le_bytes(view[8..16].try_into().ok()?);
        t1.saturating_sub(t0)
    };
    read_buf.unmap();
    let ns = (delta as f64) * f64::from(period_ns);
    #[allow(clippy::cast_sign_loss)]
    let out = ns.round().max(0.0) as u64;
    ns.is_finite().then_some(out)
}

fn ns_since(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX)
}
