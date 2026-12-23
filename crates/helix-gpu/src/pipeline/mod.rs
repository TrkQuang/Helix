//! WGSL render pipeline construction for rectangles, borders, glyphs, and compositing layers.

use crate::upload::{GLYPH_INSTANCE_BYTES, RECT_INSTANCE_BYTES};

/// Bundled `wgpu::RenderPipeline` and its bind group layouts.
pub struct PipelineBundle {
    /// Compiled render pipeline targeting a specific texture format.
    pub pipeline: wgpu::RenderPipeline,
    /// Group 0 layout (viewport + rounded clip table, plus optional border storage buffer).
    pub global_layout: wgpu::BindGroupLayout,
    /// Optional Group 1 layout (glyph atlas or compositing layer texture/sampler/uniform).
    pub resource_layout: Option<wgpu::BindGroupLayout>,
}

fn premul_blend() -> wgpu::BlendState {
    wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING
}

fn unit_quad_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
        offset: 0,
        shader_location: 0,
        format: wgpu::VertexFormat::Float32x2,
    }];
    wgpu::VertexBufferLayout {
        array_stride: 8,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &ATTRS,
    }
}

fn global_uniform_entries(with_border_storage: bool) -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = vec![
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
    ];
    if with_border_storage {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
    }
    entries
}

fn make_pipeline(
    device: &wgpu::Device,
    label: &'static str,
    shader_src: &'static str,
    global_layout: &wgpu::BindGroupLayout,
    resource_layout: Option<&wgpu::BindGroupLayout>,
    vertex_buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(shader_src)),
    });
    let mut layouts = vec![Some(global_layout)];
    if let Some(rl) = resource_layout {
        layouts.push(Some(rl));
    }
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            buffers: vertex_buffers,
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(premul_blend()),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Builds the instanced solid + SDF-rounded rectangle render pipeline.
pub fn build_rect_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> PipelineBundle {
    const RECT_ATTRS: [wgpu::VertexAttribute; 5] = [
        wgpu::VertexAttribute {
            offset: 0,
            shader_location: 1,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 16,
            shader_location: 2,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 32,
            shader_location: 3,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 48,
            shader_location: 4,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 64,
            shader_location: 5,
            format: wgpu::VertexFormat::Uint32x4,
        },
    ];
    let global_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("helix-rect-global-bgl"),
        entries: &global_uniform_entries(false),
    });
    let inst_layout = wgpu::VertexBufferLayout {
        array_stride: RECT_INSTANCE_BYTES as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &RECT_ATTRS,
    };
    let buffers = [Some(unit_quad_layout()), Some(inst_layout)];
    let pipeline = make_pipeline(
        device,
        "helix-rect-pipeline",
        include_str!("../shaders/rect.wgsl"),
        &global_layout,
        None,
        &buffers,
        format,
    );
    PipelineBundle {
        pipeline,
        global_layout,
        resource_layout: None,
    }
}

/// Builds the mitered 4-side CSS border pipeline (storage-buffer instancing).
pub fn build_border_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> PipelineBundle {
    let global_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("helix-border-global-bgl"),
        entries: &global_uniform_entries(true),
    });
    let buffers = [Some(unit_quad_layout())];
    let pipeline = make_pipeline(
        device,
        "helix-border-pipeline",
        include_str!("../shaders/border.wgsl"),
        &global_layout,
        None,
        &buffers,
        format,
    );
    PipelineBundle {
        pipeline,
        global_layout,
        resource_layout: None,
    }
}

/// Builds the instanced `R8Unorm` glyph-atlas render pipeline.
pub fn build_glyph_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> PipelineBundle {
    const GLYPH_ATTRS: [wgpu::VertexAttribute; 4] = [
        wgpu::VertexAttribute {
            offset: 0,
            shader_location: 1,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 16,
            shader_location: 2,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 32,
            shader_location: 3,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 48,
            shader_location: 4,
            format: wgpu::VertexFormat::Uint32x4,
        },
    ];
    let global_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("helix-glyph-global-bgl"),
        entries: &global_uniform_entries(false),
    });
    let resource_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("helix-glyph-atlas-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let inst_layout = wgpu::VertexBufferLayout {
        array_stride: GLYPH_INSTANCE_BYTES as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &GLYPH_ATTRS,
    };
    let buffers = [Some(unit_quad_layout()), Some(inst_layout)];
    let pipeline = make_pipeline(
        device,
        "helix-glyph-pipeline",
        include_str!("../shaders/glyph.wgsl"),
        &global_layout,
        Some(&resource_layout),
        &buffers,
        format,
    );
    PipelineBundle {
        pipeline,
        global_layout,
        resource_layout: Some(resource_layout),
    }
}

/// Builds the offscreen compositing-layer blit pipeline.
pub fn build_layer_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> PipelineBundle {
    let global_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("helix-layer-global-bgl"),
        entries: &global_uniform_entries(false),
    });
    let resource_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("helix-layer-tex-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let buffers = [Some(unit_quad_layout())];
    let pipeline = make_pipeline(
        device,
        "helix-layer-pipeline",
        include_str!("../shaders/layer.wgsl"),
        &global_layout,
        Some(&resource_layout),
        &buffers,
        format,
    );
    PipelineBundle {
        pipeline,
        global_layout,
        resource_layout: Some(resource_layout),
    }
}
