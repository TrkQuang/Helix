//! Unified `parley 0.14` + `swash 0.2` text shaping and glyph rasterization adapter (ADR-0018).
//!
//! All `parley` and `swash` types are encapsulated strictly inside this module so none leak
//! into the rest of the Helix workspace.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::size_of;

use helix_core::HelixError;
use helix_layout::{FontMetrics, TextMeasurer, TextStyleKey};
use helix_style::ComputedLineHeight;
use parley::{
    FontContext, FontFamily, FontFamilyName, FontWeight, GenericFamily, Layout, LayoutContext,
    PositionedLayoutItem, StyleProperty,
};
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Format;
use swash::FontRef;

use crate::display_list::TextPaintRun;
use crate::limits::PaintLimits;
use crate::text::{ShapedGlyphBitmap, TextShaper};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct GlyphCacheKey {
    font_id: usize,
    glyph_id: u16,
    font_size_bits: u32,
}

#[derive(Clone, Debug)]
struct CachedGlyph {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    alpha: Vec<u8>,
}

struct ShaperInner {
    font_cx: FontContext,
    layout_cx: LayoutContext<()>,
    scale_cx: ScaleContext,
    glyph_cache: HashMap<GlyphCacheKey, CachedGlyph>,
    cached_bytes: usize,
}

/// Unified text backend powered by `parley 0.14` (font matching, shaping, kerning, ligatures,
/// fallback) and `swash 0.2` (anti-aliased outline rasterization).
///
/// Implements both [`helix_layout::TextMeasurer`] and [`TextShaper`] so layout line metrics
/// and painted glyph positions come from the exact same shaping pipeline.
pub struct ParleyTextShaper {
    inner: RefCell<ShaperInner>,
}

impl Default for ParleyTextShaper {
    fn default() -> Self {
        Self::new()
    }
}

impl ParleyTextShaper {
    /// Creates a shaper initialized with the host OS font database via `fontique`.
    pub fn new() -> Self {
        Self {
            inner: RefCell::new(ShaperInner {
                font_cx: FontContext::new(),
                layout_cx: LayoutContext::new(),
                scale_cx: ScaleContext::new(),
                glyph_cache: HashMap::new(),
                cached_bytes: 0,
            }),
        }
    }

    /// Returns bytes currently held inside the internal glyph bitmap cache.
    pub fn cached_glyph_bytes(&self) -> usize {
        self.inner.borrow().cached_bytes
    }

    /// Clears the internal glyph bitmap cache.
    pub fn clear_cache(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.glyph_cache.clear();
        inner.cached_bytes = 0;
    }

    fn build_layout(
        inner: &mut ShaperInner,
        text: &str,
        font_size: f32,
        font_weight: u16,
        families: &[String],
    ) -> Layout<()> {
        build_parley_layout(
            &mut inner.font_cx,
            &mut inner.layout_cx,
            text,
            font_size,
            font_weight,
            families,
        )
    }
}

fn build_parley_layout(
    font_cx: &mut FontContext,
    layout_cx: &mut LayoutContext<()>,
    text: &str,
    font_size: f32,
    font_weight: u16,
    families: &[String],
) -> Layout<()> {
    let fs = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        16.0
    };
    let weight = f32::from(font_weight.clamp(1, 1000));
    let family_list = build_font_family_list(families);

    let mut builder = layout_cx.ranged_builder(font_cx, text, 1.0, true);
    builder.push_default(StyleProperty::FontSize(fs));
    builder.push_default(StyleProperty::FontWeight(FontWeight::new(weight)));
    builder.push_default(StyleProperty::FontFamily(family_list));
    let mut layout: Layout<()> = builder.build(text);
    layout.break_all_lines(None);
    layout
}

fn build_font_family_list(families: &[String]) -> FontFamily<'static> {
    if families.is_empty() {
        return FontFamily::Single(FontFamilyName::Generic(GenericFamily::SansSerif));
    }
    let mut parsed: Vec<FontFamilyName<'static>> = Vec::with_capacity(families.len() + 1);
    for raw in families {
        let trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'');
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let entry = match lower.as_str() {
            "serif" => FontFamilyName::Generic(GenericFamily::Serif),
            "sans-serif" => FontFamilyName::Generic(GenericFamily::SansSerif),
            "monospace" => FontFamilyName::Generic(GenericFamily::Monospace),
            "cursive" => FontFamilyName::Generic(GenericFamily::Cursive),
            "fantasy" => FontFamilyName::Generic(GenericFamily::Fantasy),
            "system-ui" => FontFamilyName::Generic(GenericFamily::SystemUi),
            "ui-sans-serif" => FontFamilyName::Generic(GenericFamily::UiSansSerif),
            "ui-serif" => FontFamilyName::Generic(GenericFamily::UiSerif),
            "ui-monospace" => FontFamilyName::Generic(GenericFamily::UiMonospace),
            _ => FontFamilyName::Named(Cow::Owned(trimmed.to_owned())),
        };
        parsed.push(entry);
    }
    if parsed.is_empty() {
        FontFamily::Single(FontFamilyName::Generic(GenericFamily::SansSerif))
    } else if parsed.len() == 1 {
        FontFamily::Single(parsed.pop().unwrap())
    } else {
        FontFamily::List(Cow::Owned(parsed))
    }
}

impl TextMeasurer for ParleyTextShaper {
    fn font_metrics(&self, style: TextStyleKey) -> FontMetrics {
        self.font_metrics_with_family(style, &[])
    }

    fn measure_advance(&self, text: &str, style: TextStyleKey) -> f32 {
        self.measure_advance_with_family(text, style, &[])
    }

    fn char_advance(&self, ch: char, style: TextStyleKey) -> f32 {
        let mut buf = [0_u8; 4];
        let s = ch.encode_utf8(&mut buf);
        self.measure_advance_with_family(s, style, &[])
    }

    fn font_metrics_with_family(&self, style: TextStyleKey, families: &[String]) -> FontMetrics {
        let fs = style.font_size.max(0.0);
        let mut inner = self.inner.borrow_mut();
        let layout = Self::build_layout(&mut inner, "Hg", fs, style.font_weight, families);
        let (ascent, descent, x_height) = layout
            .lines()
            .next()
            .and_then(|line| line.runs().next())
            .map_or((fs * 0.8, fs * 0.2, fs * 0.5), |run| {
                let m = run.font_metrics();
                (m.ascent.max(0.0), m.descent.abs(), fs * 0.5)
            });
        let natural_lh = (ascent + descent).max(fs * 1.15);
        let line_height = match style.line_height {
            ComputedLineHeight::Normal => natural_lh,
            ComputedLineHeight::Number(n) => (fs * n).max(0.0),
            ComputedLineHeight::Px(px) => px.max(0.0),
        };
        FontMetrics {
            ascent,
            descent,
            line_height,
            x_height,
        }
    }

    fn measure_advance_with_family(
        &self,
        text: &str,
        style: TextStyleKey,
        families: &[String],
    ) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let mut inner = self.inner.borrow_mut();
        let layout = Self::build_layout(
            &mut inner,
            text,
            style.font_size,
            style.font_weight,
            families,
        );
        layout
            .lines()
            .map(|l| l.metrics().advance)
            .fold(0.0_f32, f32::max)
    }
}

impl TextShaper for ParleyTextShaper {
    #[allow(clippy::too_many_lines)]
    fn shape_and_rasterize(
        &self,
        run: &TextPaintRun,
        limits: PaintLimits,
        temp_bytes: &mut usize,
    ) -> Result<Vec<ShapedGlyphBitmap>, HelixError> {
        if run.text.is_empty() || !run.font_size.is_finite() || run.font_size <= 0.0 {
            return Ok(Vec::new());
        }
        let mut inner_guard = self.inner.borrow_mut();
        let inner = &mut *inner_guard;
        let layout = build_parley_layout(
            &mut inner.font_cx,
            &mut inner.layout_cx,
            &run.text,
            run.font_size,
            run.font_weight,
            &run.font_family,
        );
        let scale_cx = &mut inner.scale_cx;
        let glyph_cache = &mut inner.glyph_cache;
        let cached_bytes = &mut inner.cached_bytes;
        let mut out = Vec::new();
        let size_bits = run.font_size.to_bits();

        for line in layout.lines() {
            let line_baseline = line.metrics().baseline;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let font_run = glyph_run.run();
                let font_data = font_run.font();
                let Some(swash_font) =
                    FontRef::from_index(font_data.data.as_ref(), font_data.index as usize)
                else {
                    continue;
                };
                let font_key = font_data.data.as_ref().as_ptr() as usize;
                let run_font_size = font_run.font_size();
                let mut render = Render::new(&[Source::Outline]);
                let mut scaler = scale_cx
                    .builder(swash_font)
                    .size(run_font_size)
                    .hint(true)
                    .build();

                for glyph in glyph_run.positioned_glyphs() {
                    let Ok(glyph_id) = u16::try_from(glyph.id) else {
                        continue;
                    };
                    let cache_key = GlyphCacheKey {
                        font_id: font_key,
                        glyph_id,
                        font_size_bits: size_bits,
                    };
                    let cached = if let Some(hit) = glyph_cache.get(&cache_key) {
                        hit.clone()
                    } else {
                        let Some(image) =
                            render.format(Format::Alpha).render(&mut scaler, glyph_id)
                        else {
                            continue;
                        };
                        let w = image.placement.width;
                        let h = image.placement.height;
                        let expected = (w as usize).saturating_mul(h as usize);
                        let alpha = if image.data.len() == expected {
                            image.data
                        } else {
                            // Convert RGBA/subpixel masks defensively to grayscale alpha.
                            image.data.iter().copied().take(expected).collect()
                        };
                        let cg = CachedGlyph {
                            left: image.placement.left,
                            top: image.placement.top,
                            width: w,
                            height: h,
                            alpha,
                        };
                        let entry_bytes =
                            size_of::<GlyphCacheKey>() + size_of::<CachedGlyph>() + cg.alpha.len();
                        let next_cached = cached_bytes.saturating_add(entry_bytes);
                        if limits
                            .check_temporary_bytes(temp_bytes.saturating_add(entry_bytes))
                            .is_ok()
                        {
                            *cached_bytes = next_cached;
                            *temp_bytes = temp_bytes.saturating_add(entry_bytes);
                            glyph_cache.insert(cache_key, cg.clone());
                        } else {
                            // Evict cache rather than failing a normal text page if cache fills up.
                            glyph_cache.clear();
                            *temp_bytes = temp_bytes.saturating_sub(*cached_bytes);
                            *cached_bytes = 0;
                            limits.check_temporary_bytes(temp_bytes.saturating_add(entry_bytes))?;
                        }
                        cg
                    };

                    if cached.width > 0 && cached.height > 0 {
                        let gx = run.origin.x + glyph.x + cached.left as f32;
                        let gy = run.origin.y + run.baseline + (glyph.y - line_baseline)
                            - cached.top as f32;
                        out.push(ShapedGlyphBitmap {
                            x: gx,
                            y: gy,
                            width: cached.width,
                            height: cached.height,
                            alpha: cached.alpha,
                        });
                    }
                }
            }
        }
        Ok(out)
    }
}
