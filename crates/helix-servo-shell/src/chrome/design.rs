//! Helix chrome typography, palette and vector icon family.
//!
//! Geometry is in DIPs. Text metrics are linear, while glyph outlines are
//! hinted at the monitor's actual scale. Only the browser's RGBA layer uses
//! this module. No fonts are bundled or registered with Servo.

use std::{cell::RefCell, collections::HashMap, path::PathBuf, sync::OnceLock};

use helix_core::Color;
use skrifa::{DrawMemory, Font, GlyphId, HintOptions, PathSink, RasterTarget, ScalerFont};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Mask, Paint, PathBuilder, PixmapMut, Rect, Stroke, Transform,
};

use super::UiRect;

pub(crate) const REGULAR: u16 = 400;
pub(crate) const MEDIUM: u16 = 500;
pub(crate) const SEMIBOLD: u16 = 600;
pub(crate) const TAB_TEXT: f32 = 13.0;
pub(crate) const MENU_TEXT: f32 = 13.0;
pub(crate) const BODY_TEXT: f32 = 14.0;
pub(crate) const TITLE_TEXT: f32 = 22.0;
pub(crate) const TOOLTIP_TEXT: f32 = 12.0;
pub(crate) const SPACE_4: f32 = 4.0;
pub(crate) const SPACE_8: f32 = 8.0;
pub(crate) const SPACE_12: f32 = 12.0;
pub(crate) const SPACE_16: f32 = 16.0;
pub(crate) const SPACE_20: f32 = 20.0;
pub(crate) const SPACE_24: f32 = 24.0;
pub(crate) const SPACE_32: f32 = 32.0;
pub(crate) const CONTROL_SIZE: f32 = SPACE_32;
pub(crate) const ROW_HEIGHT: f32 = SPACE_32;
pub(crate) const RADIUS_SM: f32 = 6.0;
pub(crate) const RADIUS_MD: f32 = 9.0;
pub(crate) const RADIUS_LG: f32 = SPACE_12;
pub(crate) const TOOLTIP_DELAY_MS: u64 = 550;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Palette {
    pub bg: Color,
    pub surface: Color,
    pub elevated: Color,
    pub bar: Color,
    pub field: Color,
    pub border: Color,
    pub text: Color,
    pub secondary: Color,
    pub muted: Color,
    pub accent: Color,
    pub hover: Color,
    pub selected: Color,
    pub error: Color,
    pub success: Color,
    pub warning: Color,
}

const fn rgb(value: u32) -> Color {
    Color::rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

pub(crate) const DARK: Palette = Palette {
    bg: rgb(0x15141b),
    surface: rgb(0x1e1d26),
    elevated: rgb(0x2c2b36),
    bar: rgb(0x25242d),
    field: rgb(0x17161e),
    border: rgb(0x413f50),
    text: rgb(0xf6f5fb),
    secondary: rgb(0xc1bfce),
    // Tuned from 0x908da1 -> 0xa6a3b7 so muted text passes WCAG AA (>= 4.69:1)
    // across every dark background including elevated, hover, and selected.
    muted: rgb(0xa6a3b7),
    accent: rgb(0xb194ff),
    hover: rgb(0x383643),
    selected: rgb(0x40315f),
    error: rgb(0xff8b92),
    success: rgb(0x73d9ac),
    warning: rgb(0xf7c378),
};

pub(crate) const LIGHT: Palette = Palette {
    bg: rgb(0xebeaf2),
    surface: rgb(0xf8f8fb),
    elevated: Color::WHITE,
    bar: Color::WHITE,
    field: rgb(0xf2f1f7),
    border: rgb(0xdcdbe6),
    text: rgb(0x211e30),
    secondary: rgb(0x534f64),
    muted: rgb(0x656275),
    accent: rgb(0x6535cd),
    hover: rgb(0xe6e4ee),
    selected: rgb(0xe9e0ff),
    error: rgb(0xb22c42),
    success: rgb(0x096d4a),
    warning: rgb(0x905309),
};

fn load_font(file: &str) -> Option<Font> {
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()));
    Font::new(std::fs::read(dir.join("Fonts").join(file)).ok()?, 0)
}

fn choose_face(weight: u16, mut load: impl FnMut(&str) -> Option<Font>) -> Option<Font> {
    // Stay within the preferred family when a weight-specific face is missing.
    let candidates: &[&str] = match weight {
        SEMIBOLD.. => &[
            "SegUIVar.ttf",
            "seguisb.ttf",
            "segoeui.ttf",
            "arialbd.ttf",
            "arial.ttf",
        ],
        _ => &["SegUIVar.ttf", "segoeui.ttf", "arial.ttf"],
    };
    candidates.iter().copied().find_map(&mut load)
}

fn primary_face(weight: u16) -> Option<&'static Font> {
    static NORMAL: OnceLock<Option<Font>> = OnceLock::new();
    static STRONG: OnceLock<Option<Font>> = OnceLock::new();
    static VARIABLE: OnceLock<Option<Font>> = OnceLock::new();
    let cache = if weight >= SEMIBOLD { &STRONG } else { &NORMAL };
    cache
        .get_or_init(|| {
            let face = choose_face(weight, |name| {
                if name == "SegUIVar.ttf" {
                    VARIABLE.get_or_init(|| load_font(name)).clone()
                } else {
                    load_font(name)
                }
            });
            #[cfg(not(windows))]
            let face = face.or_else(|| {
                Font::new(
                    std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?,
                    0,
                )
            });
            face
        })
        .as_ref()
}

fn fallback_face(ch: char) -> Option<&'static Font> {
    // Load additional script coverage only for text that needs it.
    static SYMBOLS: OnceLock<Option<Font>> = OnceLock::new();
    static CJK: OnceLock<Option<Font>> = OnceLock::new();
    static KOREAN: OnceLock<Option<Font>> = OnceLock::new();
    match ch {
        '\u{3040}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' => {
            CJK.get_or_init(|| load_font("msyh.ttc").or_else(|| load_font("YuGothR.ttc")))
        }
        '\u{ac00}'..='\u{d7af}' => KOREAN.get_or_init(|| load_font("malgun.ttf")),
        _ => SYMBOLS.get_or_init(|| load_font("seguisym.ttf").or_else(|| load_font("arial.ttf"))),
    }
    .as_ref()
}

struct Pen(PathBuilder);
impl PathSink for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(cx, -cy, x, -y);
    }
    fn curve_to(&mut self, cx: f32, cy: f32, dx: f32, dy: f32, x: f32, y: f32) {
        self.0.cubic_to(cx, -cy, dx, -dy, x, -y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

struct Stamp {
    x: i32,
    y: i32,
    alpha: Mask,
}

impl Stamp {
    fn render(face: &ScalerFont, id: GlyphId, fraction: f32) -> Option<Self> {
        let mut pen = Pen(PathBuilder::new());
        face.outline(id)?.draw(DrawMemory::Scratch, &mut pen).ok()?;
        let path = pen.0.finish()?;
        let bounds = path.bounds();
        let x = (bounds.left() + fraction).floor();
        let y = bounds.top().floor();
        let w = (bounds.right() + fraction).ceil() - x;
        let h = bounds.bottom().ceil() - y;
        if w > 256.0 || h > 256.0 {
            return None;
        }
        let mut alpha = Mask::new(w as u32, h as u32)?;
        alpha.fill_path(
            &path,
            FillRule::Winding,
            true,
            Transform::from_translate(fraction - x, -y),
        );
        Some(Self {
            x: x as i32,
            y: y as i32,
            alpha,
        })
    }
}

// Character advances are cheap to query when editing. Masks are created only
// for visible glyphs, at quarter-pixel horizontal positions. The cache holds
// no text runs, URLs, or page titles.
#[derive(Clone, Copy)]
struct Advance {
    width: f32,
    glyph: GlyphId,
    face: usize,
}

struct TextStyle {
    faces: Vec<ScalerFont>,
    fallback: HashMap<usize, usize>,
    advances: HashMap<char, Advance>,
    ppem: f32,
    baseline: f32,
}

/// Returns `true` when `ch` is a Unicode Combining Diacritical Mark (`U+0300..=U+036F`).
pub const fn is_combining_mark(ch: char) -> bool {
    matches!(ch, '\u{0300}'..='\u{036f}')
}

/// Converts an 8-bit sRGB channel value (`0..=255`) into linear light (`0.0..=1.0`).
pub fn srgb_to_linear(value: u8) -> f32 {
    let v = f32::from(value) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts a linear light value (`0.0..=1.0`) back into an 8-bit sRGB channel (`0..=255`).
pub fn linear_to_srgb(linear: f32) -> u8 {
    let l = linear.clamp(0.0, 1.0);
    let s = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055_f32.mul_add(l.powf(1.0 / 2.4), -0.055)
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Gamma-aware linear-RGB glyph compositing of `fg` over `bg` with `coverage` (`0..=255`).
///
/// For opaque backgrounds (`bg.a == 255`), blends exact linear light channels and returns an
/// opaque sRGB color. For translucent/transparent backgrounds, preserves `tiny_skia` premultiplied
/// alpha invariants (`c <= a`).
pub fn blend_srgb_gamma(bg: Color, fg: Color, coverage: u8) -> Color {
    if coverage == 0 || fg.a == 0 {
        return bg;
    }
    let src_a = (f32::from(coverage) * f32::from(fg.a)) / (255.0 * 255.0);
    if bg.a == 255 {
        let inv = 1.0 - src_a;
        let blend_ch = |b: u8, f: u8| -> u8 {
            let bl = srgb_to_linear(b);
            let fl = srgb_to_linear(f);
            linear_to_srgb(fl.mul_add(src_a, bl * inv))
        };
        return Color::rgba(
            blend_ch(bg.r, fg.r),
            blend_ch(bg.g, fg.g),
            blend_ch(bg.b, fg.b),
            255,
        );
    }

    let dst_a = f32::from(bg.a) / 255.0;
    let out_a = src_a + dst_a * (1.0 - src_a);
    let out_a_u8 = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    if out_a_u8 == 0 {
        return Color::TRANSPARENT;
    }
    let blend_premul = |b: u8, f: u8| -> u8 {
        let straight_bg = if dst_a > 0.0 {
            (f32::from(b) / dst_a).round().clamp(0.0, 255.0) as u8
        } else {
            0
        };
        let bl = srgb_to_linear(straight_bg);
        let fl = srgb_to_linear(f);
        let straight_out_lin = (fl * src_a + bl * dst_a * (1.0 - src_a)) / out_a;
        let straight_out = f32::from(linear_to_srgb(straight_out_lin));
        (straight_out * out_a)
            .round()
            .clamp(0.0, f32::from(out_a_u8)) as u8
    };
    Color::rgba(
        blend_premul(bg.r, fg.r),
        blend_premul(bg.g, fg.g),
        blend_premul(bg.b, fg.b),
        out_a_u8,
    )
}

/// Snaps a text baseline Y coordinate to the nearest integer physical pixel.
pub fn snap_baseline_px(rect_y: f32, rect_h: f32, scale: f32, baseline_offset_px: f32) -> i32 {
    ((rect_y + rect_h * 0.5) * scale + baseline_offset_px).round() as i32
}

fn scaler(font: Font, ppem: f32) -> ScalerFont {
    // Enable symmetric rendering bit (`skrifa 0.49` `HintOptions::with_symmetric_rendering`)
    // paired with linear-RGB gamma-aware blending in `Canvas::blit` for balanced horizontal
    // stems and crisp Vietnamese diacritics in both Light and Dark themes.
    let options = HintOptions::interpreter()
        .with_target(RasterTarget::Normal)
        .with_symmetric_rendering(true)
        .with_preserve_linear_metrics(true);
    ScalerFont::hinted(font, ppem, options)
}

impl TextStyle {
    fn new(size: f32, weight: u16, scale: f32) -> Option<Self> {
        let font = primary_face(weight)?
            .instance_builder()
            .variations([("wght", f32::from(weight)), ("opsz", size)])
            .build();
        let ppem = size * scale;
        let primary = scaler(font, ppem);
        let baseline = primary.metrics().cap_height().unwrap_or(ppem * 0.7) * 0.5;
        Some(Self {
            faces: vec![primary],
            fallback: HashMap::new(),
            advances: HashMap::new(),
            ppem,
            baseline,
        })
    }

    fn advance(&mut self, ch: char) -> Advance {
        if self.advances.len() >= 2048 {
            self.advances.clear();
        }
        *self.advances.entry(ch).or_insert_with(|| {
            let mut face = 0;
            let glyph = self.faces[0]
                .font()
                .charmap()
                .map_unicode(ch)
                .or_else(|| {
                    let font = fallback_face(ch)?;
                    let id = font.charmap().map_unicode(ch)?;
                    face = *self
                        .fallback
                        .entry(std::ptr::from_ref(font) as usize)
                        .or_insert_with(|| {
                            let index = self.faces.len();
                            self.faces.push(scaler(font.clone(), self.ppem));
                            index
                        });
                    Some(id)
                })
                .unwrap_or_default();
            let width = if is_combining_mark(ch) {
                0.0
            } else {
                self.faces[face].linear_glyph_metrics().h_advance(glyph)
            };
            Advance { width, glyph, face }
        })
    }

    fn fit(&mut self, text: &str, max: f32) -> (usize, bool, f32) {
        let ellipsis = self.advance('…').width;
        let mut width = 0.0;
        let mut end = (0, false, 0.0);
        for (offset, ch) in text.char_indices() {
            // Keep combining diacritics attached to their preceding base glyph on truncation.
            if !is_combining_mark(ch) && width + ellipsis <= max {
                end = (offset, true, width + ellipsis);
            }
            width += self.advance(ch).width;
            if width > max + 0.001 {
                return end;
            }
        }
        (text.len(), false, width)
    }
}

#[derive(Default)]
struct TypeCache {
    styles: HashMap<(u32, u16), Option<TextStyle>>,
    glyphs: HashMap<(u32, u16, char, u8), Option<Stamp>>,
    bytes: usize,
    scale: f32,
}

impl TypeCache {
    fn style(&mut self, size: f32, weight: u16, scale: f32) -> Option<&mut TextStyle> {
        if self.scale.to_bits() != scale.to_bits() || self.styles.len() >= 32 {
            self.styles.clear();
            self.glyphs.clear();
            self.bytes = 0;
            self.scale = scale;
        }
        self.styles
            .entry((size.to_bits(), weight))
            .or_insert_with(|| TextStyle::new(size, weight, scale))
            .as_mut()
    }
}

thread_local! {
    static TYPE: RefCell<TypeCache> = RefCell::new(TypeCache {scale:1.0,..TypeCache::default()});
    static ICONS: RefCell<HashMap<(Icon,u32),Mask>> = RefCell::new(HashMap::new());
}

pub(crate) fn measure(text: &str, size: f32, weight: u16) -> f32 {
    TYPE.with_borrow_mut(|cache| {
        let scale = cache.scale;
        let Some(style) = cache.style(size, weight, scale) else {
            return 0.0;
        };
        text.chars().map(|ch| style.advance(ch).width).sum::<f32>() / scale
    })
}

pub(crate) struct Canvas<'a> {
    buf: &'a mut [u8],
    width: u32,
    height: u32,
    scale: f32,
    pub p: Palette,
}

fn paint(c: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(c.r, c.g, c.b, c.a);
    paint
}

impl<'a> Canvas<'a> {
    pub(crate) fn new(buf: &'a mut [u8], width: u32, height: u32, scale: f32, light: bool) -> Self {
        Self {
            buf,
            width,
            height,
            scale: scale.max(0.1),
            p: if light { LIGHT } else { DARK },
        }
    }

    fn pixmap(&mut self) -> Option<PixmapMut<'_>> {
        PixmapMut::from_bytes(self.buf, self.width, self.height)
    }

    pub(crate) fn rect(&mut self, r: UiRect, c: Color) {
        let s = self.scale;
        // Snap both edges so adjacent surfaces always share a device pixel boundary.
        let Some(bounds) = Rect::from_ltrb(
            (r.x * s).round(),
            (r.y * s).round(),
            ((r.x + r.w) * s).round(),
            ((r.y + r.h) * s).round(),
        ) else {
            return;
        };
        if let Some(mut canvas) = self.pixmap() {
            canvas.fill_rect(bounds, &paint(c), Transform::identity(), None);
        }
    }

    pub(crate) fn round(&mut self, r: UiRect, radius: f32, c: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if radius <= 0.0 {
            self.rect(r, c);
            return;
        }
        let s = self.scale;
        let mut builder = PathBuilder::new();
        rounded(&mut builder, r.x, r.y, r.w, r.h, radius);
        if let (Some(path), Some(mut canvas)) = (builder.finish(), self.pixmap()) {
            canvas.fill_path(
                &path,
                &paint(c),
                FillRule::Winding,
                Transform::from_scale(s, s),
                None,
            );
        }
    }

    fn blit(
        &mut self,
        alpha: &Mask,
        left: i32,
        top: i32,
        color: Color,
        clip: (i32, i32, i32, i32),
    ) {
        let (x0, y0, x1, y1) = clip;
        let start = left.max(0).max(x0);
        let end = (left + alpha.width() as i32).min(self.width as i32).min(x1);
        if end <= start {
            return;
        }
        let len = (end - start) as usize;
        for y in top.max(0).max(y0)
            ..(top + alpha.height() as i32)
                .min(y1)
                .min(self.height as i32)
        {
            let dst = (y as usize * self.width as usize + start as usize) * 4;
            let src = (y - top) as usize * alpha.width() as usize + (start - left) as usize;
            let Some(row) = self.buf.get_mut(dst..dst + len * 4) else {
                return;
            };
            for (px, &coverage) in row.chunks_exact_mut(4).zip(&alpha.data()[src..src + len]) {
                if coverage == 0 {
                    continue;
                }
                let bg = Color::rgba(px[0], px[1], px[2], px[3]);
                let out = blend_srgb_gamma(bg, color, coverage);
                px[0] = out.r;
                px[1] = out.g;
                px[2] = out.b;
                px[3] = out.a;
            }
        }
    }

    pub(crate) fn text(&mut self, text: &str, r: UiRect, size: f32, weight: u16, c: Color) {
        self.label(text, r, size, weight, c, false);
    }

    pub(crate) fn center(&mut self, text: &str, r: UiRect, size: f32, weight: u16, c: Color) {
        self.label(text, r, size, weight, c, true);
    }

    pub(crate) fn measure(&self, text: &str, size: f32, weight: u16) -> f32 {
        measure(text, size, weight)
    }

    fn label(&mut self, text: &str, r: UiRect, size: f32, weight: u16, c: Color, center: bool) {
        if text.is_empty() || r.w <= 0.0 || r.h <= 0.0 || size <= 0.0 {
            return;
        }
        let s = self.scale;
        let clip = (
            (r.x * s).floor() as i32,
            (r.y * s).floor() as i32,
            ((r.x + r.w) * s).ceil() as i32,
            ((r.y + r.h) * s).ceil() as i32,
        );
        TYPE.with_borrow_mut(|cache| {
            let key = (size.to_bits(), weight);
            if cache.style(size, weight, s).is_none() {
                return;
            }
            let Some(Some(style)) = cache.styles.get_mut(&key) else {
                return;
            };
            let (len, elide, width) = style.fit(text, r.w * s);
            let mut x = r.x * s + if center { (r.w * s - width) * 0.5 } else { 0.0 };
            let baseline = snap_baseline_px(r.y, r.h, s, style.baseline);
            let mut last_base_x = x;
            let mut last_base_width = 0.0_f32;
            let mut combining_stack = 0_u32;
            for ch in text[..len].chars().chain(elide.then_some('…')) {
                let combining = is_combining_mark(ch);
                let advance = style.advance(ch);
                let anchor_x = if combining {
                    last_base_x + last_base_width
                } else {
                    x
                };
                let q = (anchor_x * 4.0).round() as i32;
                let fraction = q.rem_euclid(4) as u8;
                if cache.bytes >= 1_048_576 || cache.glyphs.len() >= 4096 {
                    cache.glyphs.clear();
                    cache.bytes = 0;
                }
                let stamp = cache
                    .glyphs
                    .entry((key.0, weight, ch, fraction))
                    .or_insert_with(|| {
                        let stamp = Stamp::render(
                            &style.faces[advance.face],
                            advance.glyph,
                            f32::from(fraction) * 0.25,
                        )?;
                        cache.bytes += stamp.alpha.data().len();
                        Some(stamp)
                    });
                if let Some(stamp) = stamp {
                    let (left, stack_dy) = if combining {
                        let lx = if stamp.x < 0 {
                            q.div_euclid(4) + stamp.x
                        } else {
                            (last_base_x + last_base_width * 0.5 - stamp.alpha.width() as f32 * 0.5)
                                .round() as i32
                        };
                        let dy = if combining_stack > 0 {
                            -((combining_stack as f32) * (style.ppem * 0.16).max(1.0)).round()
                                as i32
                        } else {
                            0
                        };
                        (lx, dy)
                    } else {
                        (q.div_euclid(4) + stamp.x, 0)
                    };
                    self.blit(&stamp.alpha, left, baseline + stamp.y + stack_dy, c, clip);
                }
                if combining {
                    combining_stack = combining_stack.saturating_add(1);
                } else {
                    last_base_x = x;
                    last_base_width = advance.width;
                    combining_stack = 0;
                    x += advance.width;
                }
            }
        });
    }

    pub(crate) fn icon(&mut self, icon: Icon, r: UiRect, c: Color) {
        let size = r.w.min(r.h).min(18.0);
        let n = (size * self.scale).round().clamp(0.0, 256.0) as u32;
        if n == 0 {
            return;
        }
        let left = ((r.x + r.w * 0.5) * self.scale - n as f32 * 0.5).round() as i32;
        let top = ((r.y + r.h * 0.5) * self.scale - n as f32 * 0.5).round() as i32;
        ICONS.with_borrow_mut(|icons| {
            if icons.len() >= 128 {
                icons.clear();
            }
            if let std::collections::hash_map::Entry::Vacant(entry) = icons.entry((icon, n)) {
                let Some(alpha) = icon_mask(icon, n) else {
                    return;
                };
                entry.insert(alpha);
            }
            self.blit(
                &icons[&(icon, n)],
                left,
                top,
                c,
                (0, 0, self.width as i32, self.height as i32),
            );
        });
    }

    /// A pair of folded violet ribbons, following the existing application icon.
    pub(crate) fn mark(&mut self, r: UiRect) {
        let p = self.p;
        let size = r.w.min(r.h);
        let x = r.x + (r.w - size) * 0.5;
        let y = r.y + (r.h - size) * 0.5;
        let s = size * self.scale / 20.0;
        let transform = Transform::from_row(s, 0.0, 0.0, s, x * self.scale, y * self.scale);
        if let Some(mut canvas) = self.pixmap() {
            for (path, color) in [
                (helix_stems(), rgb(0x8343f7)),
                (
                    helix_ribbon(),
                    if p.bg == DARK.bg {
                        p.accent
                    } else {
                        rgb(0x5022bd)
                    },
                ),
            ] {
                if let Some(path) = path.finish() {
                    canvas.fill_path(&path, &paint(color), FillRule::Winding, transform, None);
                }
            }
        }
    }
}

fn rounded(b: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, radius: f32) {
    let r = radius.min(w.min(h) * 0.5);
    let k = r * 0.552_284_8;
    let right = x + w;
    let bottom = y + h;
    b.move_to(x + r, y);
    b.line_to(right - r, y);
    b.cubic_to(right - r + k, y, right, y + r - k, right, y + r);
    b.line_to(right, bottom - r);
    b.cubic_to(
        right,
        bottom - r + k,
        right - r + k,
        bottom,
        right - r,
        bottom,
    );
    b.line_to(x + r, bottom);
    b.cubic_to(x + r - k, bottom, x, bottom - r + k, x, bottom - r);
    b.line_to(x, y + r);
    b.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    b.close();
}

impl Canvas<'_> {
    /// Browser-owned straight-alpha RGBA image, clipped and resampled for a tab slot.
    pub(crate) fn image(&mut self, r: UiRect, width: u32, height: u32, rgba: &[u8]) {
        let Some(count) = width.checked_mul(height).and_then(|n| n.checked_mul(4)) else {
            return;
        };
        if count == 0 || count as usize > rgba.len() {
            return;
        }
        let x = (r.x * self.scale).round() as i32;
        let y = (r.y * self.scale).round() as i32;
        let w = (r.w * self.scale).round() as i32;
        let h = (r.h * self.scale).round() as i32;
        for py in y.max(0)..(y + h).min(self.height as i32) {
            for px in x.max(0)..(x + w).min(self.width as i32) {
                let u = (((px - x) as f32 + 0.5) * width as f32 / w as f32 - 0.5)
                    .clamp(0., (width - 1) as f32);
                let v = (((py - y) as f32 + 0.5) * height as f32 / h as f32 - 0.5)
                    .clamp(0., (height - 1) as f32);
                let mut accum = [0.; 4];
                for (iy, fy) in [
                    (v.floor() as u32, 1. - v.fract()),
                    (v.ceil() as u32, v.fract()),
                ] {
                    for (ix, fx) in [
                        (u.floor() as u32, 1. - u.fract()),
                        (u.ceil() as u32, u.fract()),
                    ] {
                        let j = ((iy * width + ix) * 4) as usize;
                        let k = fx * fy * f32::from(rgba[j + 3]) / 255.;
                        for i in 0..3 {
                            accum[i] += k * f32::from(rgba[j + i]);
                        }
                        accum[3] += k * 255.;
                    }
                }
                let i = (py as usize * self.width as usize + px as usize) * 4;
                let remaining = 1. - accum[3] / 255.;
                if let Some(pixel) = self.buf.get_mut(i..i + 4) {
                    for (dst, a) in pixel.iter_mut().zip(accum) {
                        *dst = (a + f32::from(*dst) * remaining).round() as u8;
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Icon {
    Back,
    Forward,
    Reload,
    Stop,
    Plus,
    Close,
    Minimize,
    Maximize,
    Restore,
    Bookmark,
    StarFilled,
    Shield,
    Menu,
    Lock,
    Info,
    Private,
    Search,
    ZoomIn,
    ZoomOut,
    Download,
    History,
    Settings,
    Globe,
    ChevronRight,
    ChevronLeft,
    ChevronDown,
    Check,
    Window,
    Pin,
    Copy,
    Trash,
    Folder,
    Tab,
    More,
    Alert,
    Helix,
}

fn line(b: &mut PathBuilder, pts: &[(f32, f32)]) {
    let Some((&(x, y), rest)) = pts.split_first() else {
        return;
    };
    b.move_to(x, y);
    for &(x, y) in rest {
        b.line_to(x, y);
    }
}

fn helix_stems() -> PathBuilder {
    let mut b = PathBuilder::new();
    for x in [2., 13.] {
        line(&mut b, &[(x, 19.), (x, 5.)]);
        b.quad_to(x, 4., x + 1., 3.4);
        b.line_to(x + 5., 1.);
        b.line_to(x + 5., 15.);
        b.quad_to(x + 5., 16., x + 4., 16.6);
        b.close();
    }
    b
}

fn helix_ribbon() -> PathBuilder {
    let mut b = PathBuilder::new();
    b.move_to(2., 15.5);
    b.cubic_to(2., 3., 18., 12., 18., 3.5);
    b.line_to(18., 5.);
    b.cubic_to(18., 17., 2., 8., 2., 16.5);
    b.close();
    b
}

// Icons share a 20-unit view box, rounded terminals and joins. Cache coverage
// independently of tint so hover/selection never rebuilds vector outlines.
fn icon_mask(icon: Icon, n: u32) -> Option<Mask> {
    let mut b = PathBuilder::new();
    let s = n as f32 / 20.;
    let mut alpha = Mask::new(n, n)?;
    let transform = Transform::from_scale(s, s);
    match icon {
        Icon::Back | Icon::Forward => {
            let (a, z) = if icon == Icon::Back {
                (2., 18.)
            } else {
                (18., 2.)
            };
            line(&mut b, &[(10., 2.5), (a, 10.), (10., 17.5)]);
            line(&mut b, &[(a, 10.), (z, 10.)]);
        }
        Icon::Reload => {
            b.move_to(17.5, 7.);
            b.cubic_to(14., -1.4, 2., 1., 2., 10.);
            b.cubic_to(2., 19.3, 14.8, 20.8, 17.6, 12.);
            line(&mut b, &[(17.5, 2.), (17.5, 7.), (12.5, 7.)]);
        }
        Icon::Close | Icon::Stop => {
            line(&mut b, &[(4., 4.), (16., 16.)]);
            line(&mut b, &[(4., 16.), (16., 4.)]);
        }
        Icon::Plus => {
            line(&mut b, &[(10., 2.5), (10., 17.5)]);
            line(&mut b, &[(2.5, 10.), (17.5, 10.)]);
        }
        Icon::Minimize => line(&mut b, &[(4., 10.), (16., 10.)]),
        Icon::Maximize => rounded(&mut b, 4., 4., 12., 12., 1.),
        Icon::Restore | Icon::Copy => {
            rounded(&mut b, 3., 6.5, 10.5, 10.5, 1.5);
            line(
                &mut b,
                &[(6.5, 6.), (6.5, 3.), (17., 3.), (17., 13.5), (14., 13.5)],
            );
        }
        Icon::Bookmark | Icon::StarFilled => {
            line(
                &mut b,
                &[
                    (10., 1.6),
                    (12.65, 7.2),
                    (18.7, 8.),
                    (14.2, 12.3),
                    (15.4, 18.4),
                    (10., 15.4),
                    (4.6, 18.4),
                    (5.8, 12.3),
                    (1.3, 8.),
                    (7.35, 7.2),
                ],
            );
            b.close();
        }
        Icon::Shield => {
            line(&mut b, &[(10., 1.5), (17.5, 4.), (17.5, 8.5)]);
            b.cubic_to(17.5, 13., 14.8, 16.6, 10., 18.8);
            b.cubic_to(5.2, 16.6, 2.5, 13., 2.5, 8.5);
            b.line_to(2.5, 4.);
            b.close();
            line(&mut b, &[(6.7, 9.5), (9.1, 12.), (13.6, 7.4)]);
        }
        Icon::Menu => {
            for y in [4.5, 10., 15.5] {
                line(&mut b, &[(2.5, y), (17.5, y)]);
            }
        }
        Icon::Lock => {
            rounded(&mut b, 3.5, 8., 13., 10., 2.4);
            line(&mut b, &[(6., 8.), (6., 6.)]);
            b.cubic_to(6., 0., 14., 0., 14., 6.);
            b.line_to(14., 8.);
            line(&mut b, &[(10., 12.), (10., 14.)]);
        }
        Icon::Info | Icon::Alert => {
            b.push_circle(10., 10., 8.);
            let (a, z) = if icon == Icon::Info {
                (6., 14.)
            } else {
                (14., 6.)
            };
            line(&mut b, &[(10., a), (10., a + 0.2)]);
            line(&mut b, &[(10., 9.5), (10., z)]);
        }
        Icon::Private => {
            line(&mut b, &[(1.5, 9.), (18.5, 9.)]);
            line(
                &mut b,
                &[(4.5, 9.), (6.5, 3.), (10., 4.), (13.5, 3.), (15.5, 9.)],
            );
            b.push_circle(5.5, 14.5, 3.);
            b.push_circle(14.5, 14.5, 3.);
            line(&mut b, &[(8.5, 14.), (11.5, 14.)]);
        }
        Icon::Search | Icon::ZoomIn | Icon::ZoomOut => {
            b.push_circle(8.5, 8.5, 6.5);
            line(&mut b, &[(13.5, 13.5), (18., 18.)]);
            if icon != Icon::Search {
                line(&mut b, &[(5.5, 8.5), (11.5, 8.5)]);
            }
            if icon == Icon::ZoomIn {
                line(&mut b, &[(8.5, 5.5), (8.5, 11.5)]);
            }
        }
        Icon::Download => {
            line(&mut b, &[(10., 2.), (10., 13.)]);
            line(&mut b, &[(5.5, 8.5), (10., 13.), (14.5, 8.5)]);
            line(&mut b, &[(2., 13.), (2., 17.5), (18., 17.5), (18., 13.)]);
        }
        Icon::History => {
            b.move_to(2., 7.);
            b.cubic_to(5.3, -1.5, 18., 1., 18., 10.);
            b.cubic_to(18., 19., 5., 21., 2.2, 12.5);
            line(&mut b, &[(2., 2.), (2., 7.), (7., 7.)]);
            line(&mut b, &[(10., 5.5), (10., 10.), (13.5, 12.5)]);
        }
        Icon::Settings => {
            b.push_circle(10., 10., 3.);
            for i in 0..8 {
                let a = std::f32::consts::FRAC_PI_4 * i as f32;
                for (d, r) in [(-0.27, 6.8), (-0.14, 8.75), (0.14, 8.75), (0.27, 6.8)] {
                    let x = 10. + (a + d).cos() * r;
                    let y = 10. + (a + d).sin() * r;
                    if i == 0 && d < -0.2 {
                        b.move_to(x, y);
                    } else {
                        b.line_to(x, y);
                    }
                }
            }
            b.close();
        }
        Icon::Globe => {
            b.push_circle(10., 10., 8.4);
            b.push_oval(Rect::from_xywh(6.4, 1.6, 7.2, 16.8)?);
            line(&mut b, &[(1.6, 10.), (18.4, 10.)]);
        }
        Icon::ChevronLeft => line(&mut b, &[(13., 4.), (7., 10.), (13., 16.)]),
        Icon::ChevronRight => line(&mut b, &[(7., 4.), (13., 10.), (7., 16.)]),
        Icon::ChevronDown => line(&mut b, &[(4., 7.), (10., 13.), (16., 7.)]),
        Icon::Check => line(&mut b, &[(2.5, 10.), (7.9, 15.4), (17.5, 5.5)]),
        Icon::Window | Icon::Tab => {
            rounded(&mut b, 1.5, 3., 17., 14., 2.);
            if icon == Icon::Window {
                line(&mut b, &[(2., 7.), (18., 7.)]);
            } else {
                line(&mut b, &[(6.5, 10.), (13.5, 10.)]);
                line(&mut b, &[(10., 6.5), (10., 13.5)]);
            }
        }
        Icon::Pin => {
            line(
                &mut b,
                &[
                    (7., 6.),
                    (14., 13.),
                    (14., 10.),
                    (18., 6.),
                    (14., 2.),
                    (10., 6.),
                ],
            );
            b.close();
            line(&mut b, &[(10.5, 9.5), (2.5, 17.5)]);
        }
        Icon::Trash => {
            line(&mut b, &[(2., 5.), (18., 5.)]);
            line(&mut b, &[(7., 5.), (7., 2.), (13., 2.), (13., 5.)]);
            line(&mut b, &[(4., 5.), (5., 18.), (15., 18.), (16., 5.)]);
            for x in [8., 12.] {
                line(&mut b, &[(x, 8.), (x, 15.)]);
            }
        }
        Icon::Folder => {
            line(
                &mut b,
                &[
                    (1.5, 4.),
                    (7.5, 4.),
                    (10., 6.5),
                    (18.5, 6.5),
                    (18.5, 17.),
                    (1.5, 17.),
                ],
            );
            b.close();
        }
        Icon::More => {
            for x in [3.5, 10., 16.5] {
                b.push_circle(x, 10., 1.5);
            }
        }
        Icon::Helix => {
            b = helix_stems();
            alpha.fill_path(
                &helix_ribbon().finish()?,
                FillRule::Winding,
                true,
                transform,
            );
        }
    }
    let mut path = b.finish()?;
    if !matches!(icon, Icon::More | Icon::StarFilled | Icon::Helix) {
        let stroke = Stroke {
            width: if matches!(icon, Icon::Minimize | Icon::Maximize | Icon::Restore) {
                1.45
            } else {
                1.8
            },
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        path = path.stroke(&stroke, s)?;
    }
    alpha.fill_path(&path, FillRule::Winding, true, transform);
    Some(alpha)
}

/// Relative luminance of an opaque sRGB color per WCAG 2.1 (`0.0..=1.0`).
pub fn relative_luminance(c: Color) -> f32 {
    0.2126_f32 * srgb_to_linear(c.r)
        + 0.7152_f32 * srgb_to_linear(c.g)
        + 0.0722_f32 * srgb_to_linear(c.b)
}

/// WCAG 2.1 contrast ratio between two opaque sRGB colors (`1.0..=21.0`).
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    let la = relative_luminance(a) + 0.05;
    let lb = relative_luminance(b) + 0.05;
    la.max(lb) / la.min(lb)
}

/// Named foreground/background pair evaluated for WCAG AA compliance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContrastPair {
    /// Human-readable label (`"DARK text/bar"`, `"LIGHT focus_ring/selected"`, etc.).
    pub name: &'static str,
    /// Foreground or focus-ring color.
    pub fg: Color,
    /// Background color.
    pub bg: Color,
    /// `true` for normal text (`>= 4.5:1`), `false` for UI/focus indicator (`>= 3.0:1`).
    pub is_text: bool,
}

/// Returns every Dark and Light theme text and focus-ring pair for exhaustive WCAG AA auditing.
pub fn wcag_audit_pairs() -> Vec<ContrastPair> {
    let mut pairs = Vec::with_capacity(112);
    for (theme_name, p) in [("DARK", DARK), ("LIGHT", LIGHT)] {
        let bgs = [
            ("bg", p.bg),
            ("surface", p.surface),
            ("elevated", p.elevated),
            ("bar", p.bar),
            ("field", p.field),
            ("hover", p.hover),
            ("selected", p.selected),
        ];
        let fgs = [
            ("text", p.text),
            ("secondary", p.secondary),
            ("muted", p.muted),
            ("accent", p.accent),
            ("error", p.error),
            ("success", p.success),
            ("warning", p.warning),
        ];
        for (fg_name, fg) in fgs {
            for (bg_name, bg) in bgs {
                let name = match (theme_name, fg_name, bg_name) {
                    ("DARK", "text", "bg") => "DARK text/bg",
                    ("DARK", "text", "surface") => "DARK text/surface",
                    ("DARK", "text", "elevated") => "DARK text/elevated",
                    ("DARK", "text", "bar") => "DARK text/bar",
                    ("DARK", "text", "field") => "DARK text/field",
                    ("DARK", "text", "hover") => "DARK text/hover",
                    ("DARK", "text", "selected") => "DARK text/selected",
                    ("DARK", "secondary", "bg") => "DARK secondary/bg",
                    ("DARK", "secondary", "surface") => "DARK secondary/surface",
                    ("DARK", "secondary", "elevated") => "DARK secondary/elevated",
                    ("DARK", "secondary", "bar") => "DARK secondary/bar",
                    ("DARK", "secondary", "field") => "DARK secondary/field",
                    ("DARK", "secondary", "hover") => "DARK secondary/hover",
                    ("DARK", "secondary", "selected") => "DARK secondary/selected",
                    ("DARK", "muted", "bg") => "DARK muted/bg",
                    ("DARK", "muted", "surface") => "DARK muted/surface",
                    ("DARK", "muted", "elevated") => "DARK muted/elevated",
                    ("DARK", "muted", "bar") => "DARK muted/bar",
                    ("DARK", "muted", "field") => "DARK muted/field",
                    ("DARK", "muted", "hover") => "DARK muted/hover",
                    ("DARK", "muted", "selected") => "DARK muted/selected",
                    ("DARK", "accent", "bg") => "DARK accent/bg",
                    ("DARK", "accent", "surface") => "DARK accent/surface",
                    ("DARK", "accent", "elevated") => "DARK accent/elevated",
                    ("DARK", "accent", "bar") => "DARK accent/bar",
                    ("DARK", "accent", "field") => "DARK accent/field",
                    ("DARK", "accent", "hover") => "DARK accent/hover",
                    ("DARK", "accent", "selected") => "DARK accent/selected",
                    ("DARK", "error", "bg") => "DARK error/bg",
                    ("DARK", "error", "surface") => "DARK error/surface",
                    ("DARK", "error", "elevated") => "DARK error/elevated",
                    ("DARK", "error", "bar") => "DARK error/bar",
                    ("DARK", "error", "field") => "DARK error/field",
                    ("DARK", "error", "hover") => "DARK error/hover",
                    ("DARK", "error", "selected") => "DARK error/selected",
                    ("DARK", "success", "bg") => "DARK success/bg",
                    ("DARK", "success", "surface") => "DARK success/surface",
                    ("DARK", "success", "elevated") => "DARK success/elevated",
                    ("DARK", "success", "bar") => "DARK success/bar",
                    ("DARK", "success", "field") => "DARK success/field",
                    ("DARK", "success", "hover") => "DARK success/hover",
                    ("DARK", "success", "selected") => "DARK success/selected",
                    ("DARK", "warning", "bg") => "DARK warning/bg",
                    ("DARK", "warning", "surface") => "DARK warning/surface",
                    ("DARK", "warning", "elevated") => "DARK warning/elevated",
                    ("DARK", "warning", "bar") => "DARK warning/bar",
                    ("DARK", "warning", "field") => "DARK warning/field",
                    ("DARK", "warning", "hover") => "DARK warning/hover",
                    ("DARK", "warning", "selected") => "DARK warning/selected",
                    ("LIGHT", "text", "bg") => "LIGHT text/bg",
                    ("LIGHT", "text", "surface") => "LIGHT text/surface",
                    ("LIGHT", "text", "elevated") => "LIGHT text/elevated",
                    ("LIGHT", "text", "bar") => "LIGHT text/bar",
                    ("LIGHT", "text", "field") => "LIGHT text/field",
                    ("LIGHT", "text", "hover") => "LIGHT text/hover",
                    ("LIGHT", "text", "selected") => "LIGHT text/selected",
                    ("LIGHT", "secondary", "bg") => "LIGHT secondary/bg",
                    ("LIGHT", "secondary", "surface") => "LIGHT secondary/surface",
                    ("LIGHT", "secondary", "elevated") => "LIGHT secondary/elevated",
                    ("LIGHT", "secondary", "bar") => "LIGHT secondary/bar",
                    ("LIGHT", "secondary", "field") => "LIGHT secondary/field",
                    ("LIGHT", "secondary", "hover") => "LIGHT secondary/hover",
                    ("LIGHT", "secondary", "selected") => "LIGHT secondary/selected",
                    ("LIGHT", "muted", "bg") => "LIGHT muted/bg",
                    ("LIGHT", "muted", "surface") => "LIGHT muted/surface",
                    ("LIGHT", "muted", "elevated") => "LIGHT muted/elevated",
                    ("LIGHT", "muted", "bar") => "LIGHT muted/bar",
                    ("LIGHT", "muted", "field") => "LIGHT muted/field",
                    ("LIGHT", "muted", "hover") => "LIGHT muted/hover",
                    ("LIGHT", "muted", "selected") => "LIGHT muted/selected",
                    ("LIGHT", "accent", "bg") => "LIGHT accent/bg",
                    ("LIGHT", "accent", "surface") => "LIGHT accent/surface",
                    ("LIGHT", "accent", "elevated") => "LIGHT accent/elevated",
                    ("LIGHT", "accent", "bar") => "LIGHT accent/bar",
                    ("LIGHT", "accent", "field") => "LIGHT accent/field",
                    ("LIGHT", "accent", "hover") => "LIGHT accent/hover",
                    ("LIGHT", "accent", "selected") => "LIGHT accent/selected",
                    ("LIGHT", "error", "bg") => "LIGHT error/bg",
                    ("LIGHT", "error", "surface") => "LIGHT error/surface",
                    ("LIGHT", "error", "elevated") => "LIGHT error/elevated",
                    ("LIGHT", "error", "bar") => "LIGHT error/bar",
                    ("LIGHT", "error", "field") => "LIGHT error/field",
                    ("LIGHT", "error", "hover") => "LIGHT error/hover",
                    ("LIGHT", "error", "selected") => "LIGHT error/selected",
                    ("LIGHT", "success", "bg") => "LIGHT success/bg",
                    ("LIGHT", "success", "surface") => "LIGHT success/surface",
                    ("LIGHT", "success", "elevated") => "LIGHT success/elevated",
                    ("LIGHT", "success", "bar") => "LIGHT success/bar",
                    ("LIGHT", "success", "field") => "LIGHT success/field",
                    ("LIGHT", "success", "hover") => "LIGHT success/hover",
                    ("LIGHT", "success", "selected") => "LIGHT success/selected",
                    ("LIGHT", "warning", "bg") => "LIGHT warning/bg",
                    ("LIGHT", "warning", "surface") => "LIGHT warning/surface",
                    ("LIGHT", "warning", "elevated") => "LIGHT warning/elevated",
                    ("LIGHT", "warning", "bar") => "LIGHT warning/bar",
                    ("LIGHT", "warning", "field") => "LIGHT warning/field",
                    ("LIGHT", "warning", "hover") => "LIGHT warning/hover",
                    _ => "LIGHT warning/selected",
                };
                pairs.push(ContrastPair {
                    name,
                    fg,
                    bg,
                    is_text: true,
                });
            }
        }
        // Focus ring uses `p.accent` (2px stroke) and must satisfy >= 3.0:1 on every surface.
        for (bg_name, bg) in bgs {
            let name = match (theme_name, bg_name) {
                ("DARK", "bg") => "DARK focus_ring/bg",
                ("DARK", "surface") => "DARK focus_ring/surface",
                ("DARK", "elevated") => "DARK focus_ring/elevated",
                ("DARK", "bar") => "DARK focus_ring/bar",
                ("DARK", "field") => "DARK focus_ring/field",
                ("DARK", "hover") => "DARK focus_ring/hover",
                ("DARK", "selected") => "DARK focus_ring/selected",
                ("LIGHT", "bg") => "LIGHT focus_ring/bg",
                ("LIGHT", "surface") => "LIGHT focus_ring/surface",
                ("LIGHT", "elevated") => "LIGHT focus_ring/elevated",
                ("LIGHT", "bar") => "LIGHT focus_ring/bar",
                ("LIGHT", "field") => "LIGHT focus_ring/field",
                ("LIGHT", "hover") => "LIGHT focus_ring/hover",
                _ => "LIGHT focus_ring/selected",
            };
            pairs.push(ContrastPair {
                name,
                fg: p.accent,
                bg,
                is_text: false,
            });
        }
    }
    pairs
}

/// Renders a sample text run onto the theme's bar surface (`LIGHT.bar` or `DARK.bar`) for
/// typography verification at arbitrary DPI scales.
pub fn render_text_sample_rgba(
    text: &str,
    width: u32,
    height: u32,
    scale: f32,
    size: f32,
    weight: u16,
    light: bool,
) -> Vec<u8> {
    let palette = if light { LIGHT } else { DARK };
    let mut buf = vec![0_u8; (width as usize) * (height as usize) * 4];
    for px in buf.chunks_exact_mut(4) {
        px[0] = palette.bar.r;
        px[1] = palette.bar.g;
        px[2] = palette.bar.b;
        px[3] = 255;
    }
    let s = scale.max(0.1);
    let mut canvas = Canvas::new(&mut buf, width, height, s, light);
    canvas.text(
        text,
        UiRect::new(
            4.0,
            2.0,
            (width as f32 / s - 8.0).max(0.0),
            (height as f32 / s - 4.0).max(0.0),
        ),
        size,
        weight,
        palette.text,
    );
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_foreground_contrast() {
        for pair in wcag_audit_pairs() {
            let ratio = contrast_ratio(pair.fg, pair.bg);
            let min = if pair.is_text { 4.5 } else { 3.0 };
            assert!(
                ratio >= min,
                "WCAG AA fail {}: {ratio:.2}:1 < {min:.1}:1 ({:?} over {:?})",
                pair.name,
                pair.fg,
                pair.bg
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_ui_font_order_and_advances() {
        let normal = primary_face(REGULAR).expect("Windows UI fonts required");
        let first = choose_face(REGULAR, load_font).expect("primary typeface");
        assert_eq!(normal.num_glyphs(), first.num_glyphs());
        let mut attempts = Vec::new();
        let found = choose_face(REGULAR, |name| {
            attempts.push(name.to_owned());
            (name == "arial.ttf").then(|| load_font(name)).flatten()
        });
        assert!(found.is_some());
        assert_eq!(attempts, ["SegUIVar.ttf", "segoeui.ttf", "arial.ttf"]);
        assert!(measure("WWW", TAB_TEXT, REGULAR) > 2. * measure("iii", TAB_TEXT, REGULAR));
        for ch in "Tiếng Việt…".chars() {
            assert!(normal.charmap().map_unicode(ch).is_some());
        }
    }

    #[test]
    fn labels_are_clipped_and_proportional_at_monitor_scales() {
        for scale in [1., 1.25, 1.5] {
            let mut data = vec![0; 180 * 48 * 4];
            let mut canvas = Canvas::new(&mut data, 180, 48, scale, false);
            let before = canvas.measure("Helix", TAB_TEXT, SEMIBOLD);
            canvas.text(
                "Helix – Trình duyệt — A long title",
                UiRect::new(4., 2., 77., 24.),
                TAB_TEXT,
                SEMIBOLD,
                DARK.text,
            );
            let after = canvas.measure("Helix", TAB_TEXT, SEMIBOLD);
            assert!((before - after).abs() < 0.05);
            assert!(data.iter().filter(|&&v| v > 0).count() > 120);
            let max = (81. * scale).ceil() as usize;
            assert!(data
                .chunks_exact(180 * 4)
                .all(|row| row[max * 4..].iter().all(|&n| n == 0)));
        }
    }

    #[test]
    fn icon_masks_have_coverage() {
        for icon in [
            Icon::Back,
            Icon::Forward,
            Icon::Reload,
            Icon::Stop,
            Icon::Plus,
            Icon::Close,
            Icon::Minimize,
            Icon::Maximize,
            Icon::Restore,
            Icon::Bookmark,
            Icon::StarFilled,
            Icon::Shield,
            Icon::Menu,
            Icon::Lock,
            Icon::Info,
            Icon::Private,
            Icon::Search,
            Icon::ZoomIn,
            Icon::ZoomOut,
            Icon::Download,
            Icon::History,
            Icon::Settings,
            Icon::Globe,
            Icon::ChevronRight,
            Icon::ChevronLeft,
            Icon::ChevronDown,
            Icon::Check,
            Icon::Window,
            Icon::Pin,
            Icon::Copy,
            Icon::Trash,
            Icon::Folder,
            Icon::Tab,
            Icon::More,
            Icon::Alert,
            Icon::Helix,
        ] {
            for n in [18, 23, 27] {
                let mask = icon_mask(icon, n).expect("valid vector path");
                assert!(
                    mask.data().iter().filter(|&&a| a > 128).count() > 8,
                    "{icon:?} at {n}"
                );
            }
        }
    }
}
