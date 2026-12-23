//! CPU vs GPU parity suite comparing `GpuRenderer` against `helix-paint::SoftwareRasterizer`
//! on identical `DisplayList` inputs across 11 categories including Phase 6 showcase.

use helix_core::{Color, Point, Rect, Size};
use helix_css::{BorderStyleValue, Stylesheet};
use helix_dom::Document;
use helix_gpu::{AdapterPreference, BackendPreference, GpuContextConfig, GpuLimits, GpuRenderer};
use helix_layout::LayoutEngine;
use helix_paint::{
    compare_buffers, BorderRadii, BorderSide, BorderSpec, ClipRegion, DisplayItem, DisplayList,
    DisplayListBuilder, FixedMetricsBitmapShaper, PaintCommand, PaintLimits, ParleyTextShaper,
    SoftwareRasterizer, TextPaintRun, TextShaper, Transform2D,
};
use helix_style::{StyleResolver, Viewport};

fn try_renderer() -> Option<GpuRenderer> {
    let cfg = GpuContextConfig {
        adapter_preference: AdapterPreference::Auto,
        backend_preference: BackendPreference::All,
        limits: GpuLimits::default(),
        enable_timestamps: false,
    };
    match GpuRenderer::new(cfg) {
        Ok(r) => Some(r),
        Err(err) => {
            println!("[SKIPPED: no GPU adapter available: {err}]");
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_parity(
    name: &str,
    dl: &DisplayList,
    w: u32,
    h: u32,
    clear: Color,
    shaper: &dyn TextShaper,
    tolerance: u8,
    max_mismatch_ratio: f64,
) {
    let Some(mut gpu) = try_renderer() else {
        return;
    };
    let limits = PaintLimits::default();
    let (cpu_buf, _) = SoftwareRasterizer::new()
        .rasterize(dl, w, h, clear, shaper, limits)
        .expect("CPU rasterize");
    let gpu_out = gpu
        .render_display_list(dl, w, h, clear, shaper, limits)
        .expect("GPU render");
    let report = compare_buffers(&gpu_out.buffer, &cpu_buf, tolerance);
    println!(
        "PARITY {:<40} | tol={tolerance} | max_diff={:>3} | mismatch={:>5}/{} ({:.4}%)",
        name,
        report.max_channel_diff,
        report.mismatched_pixels,
        report.total_pixels,
        report.mismatch_ratio * 100.0
    );
    assert!(
        report.mismatch_ratio <= max_mismatch_ratio,
        "parity failure on {name}: ratio={:.5} > {max_mismatch_ratio:.5}, max_diff={}, bbox={:?}",
        report.mismatch_ratio,
        report.max_channel_diff,
        report.mismatch_bbox
    );
}

fn render_html_dl(html: &str, css: &str, w: u32, h: u32, shaper: &ParleyTextShaper) -> DisplayList {
    let vp = Viewport {
        width: w as f32,
        height: h as f32,
    };
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .with_viewport(vp)
        .compute_document(&doc)
        .unwrap();
    let layout = LayoutEngine::new(vp)
        .layout_document_with_measurer(&doc, &styles, shaper)
        .unwrap();
    DisplayListBuilder::new(Size::new(vp.width, vp.height))
        .build_from_layout(&layout)
        .unwrap()
        .display_list
}

#[test]
fn parity_solid_colors() {
    let dl = DisplayList::from_items(
        vec![DisplayItem {
            command: PaintCommand::SolidColor {
                color: Color::rgb(15, 23, 42),
            },
            bounds: Rect::new(0.0, 0.0, 64.0, 64.0),
        }],
        Size::new(64.0, 64.0),
        1,
    );
    check_parity(
        "solid_colors",
        &dl,
        64,
        64,
        Color::WHITE,
        &FixedMetricsBitmapShaper::default(),
        0,
        0.0,
    );
}

#[test]
fn parity_sharp_rectangles() {
    let dl = DisplayList::from_items(
        vec![
            DisplayItem {
                command: PaintCommand::FillRect {
                    rect: Rect::new(4.0, 6.0, 50.0, 30.0),
                    color: Color::rgb(56, 189, 248),
                },
                bounds: Rect::new(4.0, 6.0, 50.0, 30.0),
            },
            DisplayItem {
                command: PaintCommand::FillRect {
                    rect: Rect::new(20.0, 20.0, 60.0, 40.0),
                    color: Color::rgb(239, 68, 68),
                },
                bounds: Rect::new(20.0, 20.0, 60.0, 40.0),
            },
        ],
        Size::new(100.0, 80.0),
        1,
    );
    check_parity(
        "sharp_rectangles",
        &dl,
        100,
        80,
        Color::WHITE,
        &FixedMetricsBitmapShaper::default(),
        0,
        0.0,
    );
}

#[test]
fn parity_rounded_corners() {
    let dl = DisplayList::from_items(
        vec![
            DisplayItem {
                command: PaintCommand::FillRoundedRect {
                    rect: Rect::new(10.0, 10.0, 80.0, 50.0),
                    radii: BorderRadii::uniform(12.0),
                    color: Color::rgb(56, 189, 248),
                },
                bounds: Rect::new(10.0, 10.0, 80.0, 50.0),
            },
            DisplayItem {
                command: PaintCommand::FillRoundedRect {
                    rect: Rect::new(100.0, 10.0, 80.0, 50.0),
                    radii: BorderRadii {
                        top_left: [24.0, 10.0],
                        top_right: [10.0, 24.0],
                        bottom_right: [18.0, 18.0],
                        bottom_left: [4.0, 8.0],
                    },
                    color: Color::rgb(129, 140, 248),
                },
                bounds: Rect::new(100.0, 10.0, 80.0, 50.0),
            },
        ],
        Size::new(200.0, 80.0),
        1,
    );
    check_parity(
        "rounded_corners",
        &dl,
        200,
        80,
        Color::rgb(15, 23, 42),
        &FixedMetricsBitmapShaper::default(),
        2,
        0.005,
    );
}

#[test]
fn parity_borders_all_styles_and_mitered() {
    let make_border = |x: f32, y: f32, style: BorderStyleValue, r: f32| {
        let br = Rect::new(x, y, 56.0, 44.0);
        let pr = Rect::new(x + 5.0, y + 5.0, 46.0, 34.0);
        let side = |c| BorderSide {
            width: 5.0,
            style,
            color: c,
        };
        DisplayItem {
            command: PaintCommand::FillBorder {
                border_rect: br,
                padding_rect: pr,
                spec: BorderSpec {
                    top: side(Color::rgb(239, 68, 68)),
                    right: side(Color::rgb(34, 197, 94)),
                    bottom: side(Color::rgb(59, 130, 246)),
                    left: side(Color::rgb(245, 158, 11)),
                    radii: BorderRadii::uniform(r),
                },
            },
            bounds: br,
        }
    };
    let dl = DisplayList::from_items(
        vec![
            make_border(8.0, 8.0, BorderStyleValue::Solid, 0.0),
            make_border(72.0, 8.0, BorderStyleValue::Solid, 10.0),
            make_border(136.0, 8.0, BorderStyleValue::Dashed, 0.0),
            make_border(200.0, 8.0, BorderStyleValue::Dotted, 0.0),
            make_border(8.0, 60.0, BorderStyleValue::Double, 0.0),
            make_border(72.0, 60.0, BorderStyleValue::Groove, 0.0),
            make_border(136.0, 60.0, BorderStyleValue::Ridge, 0.0),
            make_border(200.0, 60.0, BorderStyleValue::Inset, 0.0),
            make_border(264.0, 60.0, BorderStyleValue::Outset, 0.0),
        ],
        Size::new(330.0, 116.0),
        1,
    );
    check_parity(
        "borders_all_styles_mitered",
        &dl,
        330,
        116,
        Color::rgb(15, 23, 42),
        &FixedMetricsBitmapShaper::default(),
        3,
        0.01,
    );
}

#[test]
fn parity_clipping_rect_nested_and_rounded() {
    let dl = DisplayList::from_items(
        vec![
            DisplayItem {
                command: PaintCommand::PushClip(ClipRegion {
                    rect: Rect::new(10.0, 10.0, 100.0, 80.0),
                    radii: BorderRadii::uniform(12.0),
                }),
                bounds: Rect::new(10.0, 10.0, 100.0, 80.0),
            },
            DisplayItem {
                command: PaintCommand::PushClip(ClipRegion {
                    rect: Rect::new(30.0, 0.0, 90.0, 70.0),
                    radii: BorderRadii::ZERO,
                }),
                bounds: Rect::new(30.0, 0.0, 90.0, 70.0),
            },
            DisplayItem {
                command: PaintCommand::FillRect {
                    rect: Rect::new(0.0, 0.0, 140.0, 120.0),
                    color: Color::rgb(34, 197, 94),
                },
                bounds: Rect::new(0.0, 0.0, 140.0, 120.0),
            },
            DisplayItem {
                command: PaintCommand::PopClip,
                bounds: Rect::ZERO,
            },
            DisplayItem {
                command: PaintCommand::PopClip,
                bounds: Rect::ZERO,
            },
        ],
        Size::new(140.0, 110.0),
        1,
    );
    check_parity(
        "clipping_rect_nested_rounded",
        &dl,
        140,
        110,
        Color::WHITE,
        &FixedMetricsBitmapShaper::default(),
        2,
        0.005,
    );
}

#[test]
fn parity_alpha_blending_straight_vs_premul() {
    let dl = DisplayList::from_items(
        vec![
            DisplayItem {
                command: PaintCommand::FillRect {
                    rect: Rect::new(0.0, 0.0, 80.0, 80.0),
                    color: Color::rgba(255, 0, 0, 128),
                },
                bounds: Rect::new(0.0, 0.0, 80.0, 80.0),
            },
            DisplayItem {
                command: PaintCommand::FillRect {
                    rect: Rect::new(20.0, 20.0, 80.0, 80.0),
                    color: Color::rgba(0, 128, 255, 140),
                },
                bounds: Rect::new(20.0, 20.0, 80.0, 80.0),
            },
            DisplayItem {
                command: PaintCommand::FillRect {
                    rect: Rect::new(35.0, 35.0, 50.0, 50.0),
                    color: Color::rgba(0, 255, 100, 90),
                },
                bounds: Rect::new(35.0, 35.0, 50.0, 50.0),
            },
        ],
        Size::new(120.0, 120.0),
        1,
    );
    check_parity(
        "alpha_blending",
        &dl,
        120,
        120,
        Color::TRANSPARENT,
        &FixedMetricsBitmapShaper::default(),
        3,
        0.005,
    );
}

#[test]
fn parity_nested_elements_and_transforms() {
    let dl = DisplayList::from_items(
        vec![
            DisplayItem {
                command: PaintCommand::PushTransform(Transform2D::translate(12.0, 8.0)),
                bounds: Rect::ZERO,
            },
            DisplayItem {
                command: PaintCommand::FillRect {
                    rect: Rect::new(0.0, 0.0, 40.0, 20.0),
                    color: Color::rgb(56, 189, 248),
                },
                bounds: Rect::new(0.0, 0.0, 40.0, 20.0),
            },
            DisplayItem {
                command: PaintCommand::PushTransform(Transform2D::scale(2.0, 1.5)),
                bounds: Rect::ZERO,
            },
            DisplayItem {
                command: PaintCommand::FillRoundedRect {
                    rect: Rect::new(10.0, 20.0, 30.0, 20.0),
                    radii: BorderRadii::uniform(4.0),
                    color: Color::rgb(245, 158, 11),
                },
                bounds: Rect::new(10.0, 20.0, 30.0, 20.0),
            },
            DisplayItem {
                command: PaintCommand::PopTransform,
                bounds: Rect::ZERO,
            },
            DisplayItem {
                command: PaintCommand::PopTransform,
                bounds: Rect::ZERO,
            },
        ],
        Size::new(120.0, 90.0),
        1,
    );
    check_parity(
        "nested_transforms",
        &dl,
        120,
        90,
        Color::rgb(15, 23, 42),
        &FixedMetricsBitmapShaper::default(),
        2,
        0.005,
    );
}

#[test]
fn parity_flex_layout_dashboard() {
    let shaper = ParleyTextShaper::new();
    let dl = render_html_dl(
        r#"<div class="row"><div class="c">A</div><div class="c">B</div><div class="c">C</div></div>"#,
        "body{margin:0;background:#0f172a;font-family:sans-serif}.row{display:flex;gap:10px;padding:12px}.c{flex:1;height:60px;padding:10px;background:#1e293b;border:2px solid #38bdf8;border-radius:8px;color:#f8fafc}",
        320,
        110,
        &shaper,
    );
    check_parity(
        "flex_layout_dashboard",
        &dl,
        320,
        110,
        Color::WHITE,
        &shaper,
        3,
        0.01,
    );
}

#[test]
fn parity_text_parley_and_fixed_shaper() {
    let text_dl = DisplayList::from_items(
        vec![DisplayItem {
            command: PaintCommand::DrawText(TextPaintRun {
                origin: Point::new(8.0, 8.0),
                baseline: 16.0,
                bounds: Rect::new(8.0, 8.0, 220.0, 28.0),
                text: String::from("Helix GPU Text Parity 123"),
                color: Color::rgb(248, 250, 252),
                font_size: 16.0,
                font_weight: 400,
                font_family: vec![String::from("sans-serif")],
            }),
            bounds: Rect::new(8.0, 8.0, 220.0, 28.0),
        }],
        Size::new(260.0, 48.0),
        1,
    );
    check_parity(
        "text_fixed_shaper",
        &text_dl,
        260,
        48,
        Color::rgb(15, 23, 42),
        &FixedMetricsBitmapShaper::default(),
        2,
        0.005,
    );
    let parley = ParleyTextShaper::new();
    check_parity(
        "text_parley_shaper",
        &text_dl,
        260,
        48,
        Color::rgb(15, 23, 42),
        &parley,
        3,
        0.015,
    );
}

#[test]
fn parity_stacking_contexts_and_opacity_layers() {
    let shaper = ParleyTextShaper::new();
    let dl = render_html_dl(
        r#"<div class="stage"><div class="a"></div><div class="b"></div></div>"#,
        "body{margin:0;background:#0f172a}.stage{position:relative;width:120px;height:80px}.a{position:absolute;left:10px;top:10px;width:60px;height:50px;z-index:2;background:#0ea5e9;opacity:0.75}.b{position:absolute;left:30px;top:25px;width:60px;height:40px;z-index:1;background:#ef4444}",
        140,
        100,
        &shaper,
    );
    check_parity(
        "stacking_and_opacity_layers",
        &dl,
        140,
        100,
        Color::WHITE,
        &shaper,
        3,
        0.005,
    );
}

#[test]
fn parity_phase6_showcase_full_page() {
    let html = include_str!("../../../tests/fixtures/paint/showcase.html");
    let css = include_str!("../../../tests/fixtures/paint/showcase.css");
    let shaper = ParleyTextShaper::new();
    let dl = render_html_dl(html, css, 640, 400, &shaper);
    check_parity(
        "phase6_showcase_640x400",
        &dl,
        640,
        400,
        Color::WHITE,
        &shaper,
        3,
        0.015,
    );
}
