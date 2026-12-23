//! Resource limit enforcement (all 13 `GpuLimits`) and malformed `DisplayList` fuzz tests.

use helix_core::{Color, HelixError, Point, Rect, Size};
use helix_gpu::{
    compile_display_list, AdapterPreference, BackendPreference, GpuContextConfig, GpuError,
    GpuLimits, GpuMemoryBudget, GpuRenderer, ResourceKind,
};
use helix_paint::{
    BorderRadii, ClipRegion, DisplayItem, DisplayList, FixedMetricsBitmapShaper, PaintCommand,
    PaintLimits, TextPaintRun, Transform2D,
};

fn assert_gpu_limit(res: Result<(), GpuError>, expected: &str) {
    match res {
        Err(GpuError::LimitExceeded(HelixError::LimitExceeded { resource, .. })) => {
            assert_eq!(resource, expected, "expected {expected}, got {resource}");
        }
        other => panic!("expected LimitExceeded('{expected}'), got {other:?}"),
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn enforces_all_gpu_limits() {
    // 1. max_texture_dimension
    assert_gpu_limit(
        GpuLimits {
            max_texture_dimension: 64,
            ..GpuLimits::default()
        }
        .check_texture_dimensions(65, 32, 4)
        .map(|_| ()),
        "gpu_texture_width",
    );

    // 2. max_texture_count
    let mut b = GpuMemoryBudget::new(GpuLimits {
        max_texture_count: 1,
        ..GpuLimits::default()
    });
    b.allocate(ResourceKind::Texture, 64, 64).unwrap();
    assert_gpu_limit(
        b.allocate(ResourceKind::Texture, 64, 64).map(|_| ()),
        "gpu_texture_count",
    );

    // 3. max_gpu_memory_bytes
    assert_gpu_limit(
        GpuLimits {
            max_gpu_memory_bytes: 100,
            ..GpuLimits::default()
        }
        .check_gpu_memory_bytes(101),
        "gpu_memory_bytes",
    );

    // 4. max_buffer_bytes
    assert_gpu_limit(
        GpuLimits {
            max_buffer_bytes: 256,
            ..GpuLimits::default()
        }
        .check_buffer_bytes(257),
        "gpu_buffer_bytes",
    );

    // 5. max_upload_bytes
    let rect_item = DisplayItem {
        command: PaintCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            color: Color::rgb(255, 0, 0),
        },
        bounds: Rect::new(0.0, 0.0, 10.0, 10.0),
    };
    let dl = DisplayList::from_items(vec![rect_item.clone()], Size::new(64.0, 64.0), 1);
    let shaper = FixedMetricsBitmapShaper::default();
    assert_gpu_limit(
        compile_display_list(
            &dl,
            64,
            64,
            Color::WHITE,
            &shaper,
            PaintLimits::default(),
            GpuLimits {
                max_upload_bytes: 16,
                ..GpuLimits::default()
            },
            |_| Ok(None),
        )
        .map(|_| ()),
        "gpu_upload_bytes",
    );

    // 6. max_staging_bytes
    assert_gpu_limit(
        GpuLimits {
            max_staging_bytes: 128,
            max_readback_bytes: 10_000,
            ..GpuLimits::default()
        }
        .check_readback_size(64, 4)
        .map(|_| ()),
        "gpu_staging_bytes",
    );

    // 7. max_readback_bytes
    assert_gpu_limit(
        GpuLimits {
            max_readback_bytes: 128,
            max_staging_bytes: 10_000,
            ..GpuLimits::default()
        }
        .check_readback_size(64, 4)
        .map(|_| ()),
        "gpu_readback_bytes",
    );

    // 8. max_render_passes
    let layer_dl = DisplayList::from_items(
        vec![
            DisplayItem {
                command: PaintCommand::BeginLayer {
                    bounds: Rect::new(0.0, 0.0, 20.0, 20.0),
                    opacity: 0.5,
                },
                bounds: Rect::new(0.0, 0.0, 20.0, 20.0),
            },
            DisplayItem {
                command: PaintCommand::EndLayer,
                bounds: Rect::ZERO,
            },
        ],
        Size::new(64.0, 64.0),
        1,
    );
    assert_gpu_limit(
        compile_display_list(
            &layer_dl,
            64,
            64,
            Color::WHITE,
            &shaper,
            PaintLimits::default(),
            GpuLimits {
                max_render_passes: 1,
                ..GpuLimits::default()
            },
            |_| Ok(None),
        )
        .map(|_| ()),
        "gpu_render_passes",
    );

    // 9. max_layers
    assert_gpu_limit(
        compile_display_list(
            &layer_dl,
            64,
            64,
            Color::WHITE,
            &shaper,
            PaintLimits::default(),
            GpuLimits {
                max_layers: 0,
                ..GpuLimits::default()
            },
            |_| Ok(None),
        )
        .map(|_| ()),
        "gpu_layers",
    );

    // 10. max_draw_calls (interleave clips to prevent batch coalescing)
    let split_dl = DisplayList::from_items(
        vec![
            DisplayItem {
                command: PaintCommand::PushClip(ClipRegion {
                    rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                    radii: BorderRadii::ZERO,
                }),
                bounds: Rect::new(0.0, 0.0, 20.0, 20.0),
            },
            rect_item.clone(),
            DisplayItem {
                command: PaintCommand::PopClip,
                bounds: Rect::ZERO,
            },
            rect_item,
        ],
        Size::new(64.0, 64.0),
        1,
    );
    assert_gpu_limit(
        compile_display_list(
            &split_dl,
            64,
            64,
            Color::WHITE,
            &shaper,
            PaintLimits::default(),
            GpuLimits {
                max_draw_calls: 1,
                ..GpuLimits::default()
            },
            |_| Ok(None),
        )
        .map(|_| ()),
        "gpu_draw_calls",
    );

    // 11. max_resource_cache_bytes
    assert_gpu_limit(
        GpuLimits {
            max_resource_cache_bytes: 128,
            ..GpuLimits::default()
        }
        .check_resource_cache_bytes(129),
        "gpu_resource_cache_bytes",
    );

    // 12. max_clip_depth
    let mut clips = Vec::new();
    for _ in 0..4 {
        clips.push(DisplayItem {
            command: PaintCommand::PushClip(ClipRegion {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                radii: BorderRadii::ZERO,
            }),
            bounds: Rect::new(0.0, 0.0, 20.0, 20.0),
        });
    }
    let clip_dl = DisplayList::from_items(clips, Size::new(64.0, 64.0), 1);
    assert_gpu_limit(
        compile_display_list(
            &clip_dl,
            64,
            64,
            Color::WHITE,
            &shaper,
            PaintLimits::default(),
            GpuLimits {
                max_clip_depth: 2,
                ..GpuLimits::default()
            },
            |_| Ok(None),
        )
        .map(|_| ()),
        "gpu_clip_depth",
    );

    // 13. max_transform_depth
    let mut txs = Vec::new();
    for _ in 0..4 {
        txs.push(DisplayItem {
            command: PaintCommand::PushTransform(Transform2D::translate(1.0, 1.0)),
            bounds: Rect::ZERO,
        });
    }
    let tx_dl = DisplayList::from_items(txs, Size::new(64.0, 64.0), 1);
    assert_gpu_limit(
        compile_display_list(
            &tx_dl,
            64,
            64,
            Color::WHITE,
            &shaper,
            PaintLimits::default(),
            GpuLimits {
                max_transform_depth: 2,
                ..GpuLimits::default()
            },
            |_| Ok(None),
        )
        .map(|_| ()),
        "gpu_transform_depth",
    );
}

#[test]
fn malformed_display_list_fuzz_never_panics() {
    let mut rng = 0x5EED_CAFE_BABE_1234_u64;
    let mut next_u64 = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let shaper = FixedMetricsBitmapShaper::default();
    let bad_vals = [
        0.0_f32,
        -10.0,
        1e9,
        -1e9,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        24.5,
    ];

    for _case in 0..200 {
        let count = 1 + (next_u64() as usize % 40);
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            let pick = next_u64() % 10;
            let x = bad_vals[next_u64() as usize % bad_vals.len()];
            let y = bad_vals[next_u64() as usize % bad_vals.len()];
            let w = bad_vals[next_u64() as usize % bad_vals.len()];
            let h = bad_vals[next_u64() as usize % bad_vals.len()];
            let rect = Rect::new(x, y, w, h);
            let cmd = match pick {
                0 => PaintCommand::SolidColor {
                    color: Color::rgba(1, 2, 3, (next_u64() % 256) as u8),
                },
                1 => PaintCommand::FillRect {
                    rect,
                    color: Color::rgba(200, 100, 50, 180),
                },
                2 => PaintCommand::FillRoundedRect {
                    rect,
                    radii: BorderRadii::uniform(x),
                    color: Color::rgb(10, 200, 100),
                },
                3 => PaintCommand::PushClip(ClipRegion {
                    rect,
                    radii: BorderRadii::uniform(y),
                }),
                4 => PaintCommand::PopClip,
                5 => PaintCommand::PushTransform(Transform2D {
                    scale_x: x,
                    scale_y: y,
                    translate_x: w,
                    translate_y: h,
                }),
                6 => PaintCommand::PopTransform,
                7 => PaintCommand::BeginLayer {
                    bounds: rect,
                    opacity: x,
                },
                8 => PaintCommand::EndLayer,
                _ => PaintCommand::DrawText(TextPaintRun {
                    origin: Point::new(x, y),
                    baseline: w,
                    bounds: rect,
                    text: String::from("Fuzz"),
                    color: Color::WHITE,
                    font_size: h,
                    font_weight: 400,
                    font_family: vec![],
                }),
            };
            items.push(DisplayItem {
                command: cmd,
                bounds: rect,
            });
        }
        let dl = DisplayList::from_items(items, Size::new(128.0, 128.0), 1);
        let _ = compile_display_list(
            &dl,
            128,
            128,
            Color::WHITE,
            &shaper,
            PaintLimits::default(),
            GpuLimits::default(),
            |_| Ok(None),
        );
    }
}

#[test]
fn invalid_dimensions_rejected_cleanly_on_gpu_renderer() {
    let cfg = GpuContextConfig {
        adapter_preference: AdapterPreference::Auto,
        backend_preference: BackendPreference::All,
        limits: GpuLimits::default(),
        enable_timestamps: false,
    };
    let Ok(mut renderer) = GpuRenderer::new(cfg) else {
        println!("[SKIPPED: no GPU adapter]");
        return;
    };
    let dl = DisplayList::from_items(vec![], Size::new(10.0, 10.0), 0);
    let shaper = FixedMetricsBitmapShaper::default();
    assert!(renderer
        .render_display_list(&dl, 0, 10, Color::WHITE, &shaper, PaintLimits::default())
        .is_err());
    assert!(renderer
        .render_display_list(
            &dl,
            u32::MAX,
            u32::MAX,
            Color::WHITE,
            &shaper,
            PaintLimits::default()
        )
        .is_err());
}
