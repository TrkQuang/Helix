//! Porter-Duff `source-over` straight-alpha compositing (CSS Compositing & Blending Level 1 §3.2).

use helix_core::Color;

/// Composites `src` over `dst` using standard straight-alpha Porter-Duff `source-over`.
pub fn src_over(dst: Color, src: Color) -> Color {
    src_over_coverage(dst, src, 1.0)
}

/// Composites `src` scaled by `coverage` (`0.0..=1.0`) over `dst`.
#[allow(clippy::cast_sign_loss)]
pub fn src_over_coverage(dst: Color, src: Color, coverage: f32) -> Color {
    if !coverage.is_finite() || coverage <= 0.0 || src.a == 0 {
        return dst;
    }
    let cov = coverage.min(1.0);
    if src.a == 255 && cov >= 1.0 - 1e-6 {
        return Color::rgb(src.r, src.g, src.b);
    }
    let sa = (f32::from(src.a) / 255.0) * cov;
    if dst.a == 0 {
        let out_a = (sa * 255.0).round().clamp(0.0, 255.0) as u8;
        return Color::rgba(src.r, src.g, src.b, out_a);
    }
    let da = f32::from(dst.a) / 255.0;
    let inv_sa = 1.0 - sa;
    let out_a = sa + da * inv_sa;
    if out_a <= 1e-6 {
        return Color::TRANSPARENT;
    }
    let blend_ch = |sc: u8, dc: u8| -> u8 {
        let v = (f32::from(sc) * sa + f32::from(dc) * da * inv_sa) / out_a;
        v.round().clamp(0.0, 255.0) as u8
    };
    Color::rgba(
        blend_ch(src.r, dst.r),
        blend_ch(src.g, dst.g),
        blend_ch(src.b, dst.b),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}
