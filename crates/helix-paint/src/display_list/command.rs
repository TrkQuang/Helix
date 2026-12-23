//! Backend-agnostic paint commands, geometry specs, clips, and 2D transforms.

use helix_core::{Color, Point, Rect};
use helix_css::BorderStyleValue;

/// Corner radii `[horizontal, vertical]` for all four corners of a CSS box.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct BorderRadii {
    /// Top-left `(rx, ry)` in CSS pixels.
    pub top_left: [f32; 2],
    /// Top-right `(rx, ry)` in CSS pixels.
    pub top_right: [f32; 2],
    /// Bottom-right `(rx, ry)` in CSS pixels.
    pub bottom_right: [f32; 2],
    /// Bottom-left `(rx, ry)` in CSS pixels.
    pub bottom_left: [f32; 2],
}

impl BorderRadii {
    /// All-zero sharp corners.
    pub const ZERO: Self = Self {
        top_left: [0.0, 0.0],
        top_right: [0.0, 0.0],
        bottom_right: [0.0, 0.0],
        bottom_left: [0.0, 0.0],
    };

    /// Uniform circular radius on all four corners.
    pub const fn uniform(r: f32) -> Self {
        let clamped = if r.is_finite() && r > 0.0 { r } else { 0.0 };
        Self {
            top_left: [clamped, clamped],
            top_right: [clamped, clamped],
            bottom_right: [clamped, clamped],
            bottom_left: [clamped, clamped],
        }
    }

    /// Returns `true` if every corner radius is zero.
    pub fn is_zero(self) -> bool {
        self.top_left == [0.0, 0.0]
            && self.top_right == [0.0, 0.0]
            && self.bottom_right == [0.0, 0.0]
            && self.bottom_left == [0.0, 0.0]
    }

    /// Reduces overlapping corner radii per CSS Backgrounds and Borders Level 3 §5.5.
    #[must_use]
    pub fn normalized(self, width: f32, height: f32) -> Self {
        let sanitize = |v: f32| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        let w = sanitize(width);
        let h = sanitize(height);
        let mut tl = [sanitize(self.top_left[0]), sanitize(self.top_left[1])];
        let mut tr = [sanitize(self.top_right[0]), sanitize(self.top_right[1])];
        let mut br = [
            sanitize(self.bottom_right[0]),
            sanitize(self.bottom_right[1]),
        ];
        let mut bl = [sanitize(self.bottom_left[0]), sanitize(self.bottom_left[1])];

        if w <= 0.0 || h <= 0.0 {
            return Self::ZERO;
        }

        let mut f = 1.0_f32;
        let top_sum = tl[0] + tr[0];
        if top_sum > 0.0 {
            f = f.min(w / top_sum);
        }
        let bot_sum = bl[0] + br[0];
        if bot_sum > 0.0 {
            f = f.min(w / bot_sum);
        }
        let left_sum = tl[1] + bl[1];
        if left_sum > 0.0 {
            f = f.min(h / left_sum);
        }
        let right_sum = tr[1] + br[1];
        if right_sum > 0.0 {
            f = f.min(h / right_sum);
        }
        if f < 1.0 {
            for c in [&mut tl, &mut tr, &mut br, &mut bl] {
                c[0] *= f;
                c[1] *= f;
            }
        }
        Self {
            top_left: tl,
            top_right: tr,
            bottom_right: br,
            bottom_left: bl,
        }
    }

    /// Computes inner (padding-box) corner radii by subtracting border widths per CSS §5.3.
    #[must_use]
    pub fn deflate(self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top_left: [
                (self.top_left[0] - left).max(0.0),
                (self.top_left[1] - top).max(0.0),
            ],
            top_right: [
                (self.top_right[0] - right).max(0.0),
                (self.top_right[1] - top).max(0.0),
            ],
            bottom_right: [
                (self.bottom_right[0] - right).max(0.0),
                (self.bottom_right[1] - bottom).max(0.0),
            ],
            bottom_left: [
                (self.bottom_left[0] - left).max(0.0),
                (self.bottom_left[1] - bottom).max(0.0),
            ],
        }
    }
}

/// Visual definition for one side of a CSS box border.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BorderSide {
    /// Computed border width in CSS pixels (`0.0` when `none`/`hidden`).
    pub width: f32,
    /// Computed border style.
    pub style: BorderStyleValue,
    /// Computed border color.
    pub color: Color,
}

impl BorderSide {
    /// Returns `true` if this border side emits visible pixels.
    pub fn is_visible(self) -> bool {
        self.width.is_finite()
            && self.width > 0.0
            && !matches!(
                self.style,
                BorderStyleValue::None | BorderStyleValue::Hidden
            )
            && self.color.a > 0
    }
}

/// Complete 4-side border & corner-radius paint specification.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BorderSpec {
    /// Top border side.
    pub top: BorderSide,
    /// Right border side.
    pub right: BorderSide,
    /// Bottom border side.
    pub bottom: BorderSide,
    /// Left border side.
    pub left: BorderSide,
    /// Outer border-box corner radii.
    pub radii: BorderRadii,
}

impl BorderSpec {
    /// Returns `true` if at least one border side is visible.
    pub fn has_visible_side(self) -> bool {
        self.top.is_visible()
            || self.right.is_visible()
            || self.bottom.is_visible()
            || self.left.is_visible()
    }
}

/// Clip region applied to subsequent paint commands (rectangular or rounded).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ClipRegion {
    /// Axis-aligned clipping rectangle in local coordinates.
    pub rect: Rect,
    /// Inner corner radii (`BorderRadii::ZERO` for rectangular clips).
    pub radii: BorderRadii,
}

/// Axis-aligned 2D affine transform supporting translation and scaling.
///
/// Designed as a clean extension point for full 3×3 / 4×4 CSS Transforms in future phases.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Transform2D {
    /// Horizontal scale factor (`1.0` = identity).
    pub scale_x: f32,
    /// Vertical scale factor (`1.0` = identity).
    pub scale_y: f32,
    /// Horizontal translation in CSS pixels.
    pub translate_x: f32,
    /// Vertical translation in CSS pixels.
    pub translate_y: f32,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform2D {
    /// Identity transform.
    pub const IDENTITY: Self = Self {
        scale_x: 1.0,
        scale_y: 1.0,
        translate_x: 0.0,
        translate_y: 0.0,
    };

    /// Creates a pure translation transform.
    pub const fn translate(tx: f32, ty: f32) -> Self {
        Self {
            scale_x: 1.0,
            scale_y: 1.0,
            translate_x: tx,
            translate_y: ty,
        }
    }

    /// Creates a pure scale transform.
    pub const fn scale(sx: f32, sy: f32) -> Self {
        Self {
            scale_x: sx,
            scale_y: sy,
            translate_x: 0.0,
            translate_y: 0.0,
        }
    }

    /// Composes `self` followed by `child`: `p' = self(child(p))`.
    #[must_use]
    pub fn then(self, child: Self) -> Self {
        Self {
            scale_x: self.scale_x * child.scale_x,
            scale_y: self.scale_y * child.scale_y,
            translate_x: self.scale_x * child.translate_x + self.translate_x,
            translate_y: self.scale_y * child.translate_y + self.translate_y,
        }
    }

    /// Returns `true` if this transform is effectively identity.
    pub fn is_identity(self) -> bool {
        (self.scale_x - 1.0).abs() < 1e-6
            && (self.scale_y - 1.0).abs() < 1e-6
            && self.translate_x.abs() < 1e-6
            && self.translate_y.abs() < 1e-6
    }

    /// Transforms a single point into parent space.
    pub fn apply_point(self, p: Point) -> Point {
        Point::new(
            self.scale_x * p.x + self.translate_x,
            self.scale_y * p.y + self.translate_y,
        )
    }

    /// Transforms an axis-aligned rectangle into parent space (handles negative scales safely).
    pub fn apply_rect(self, r: Rect) -> Rect {
        let p0 = self.apply_point(r.origin);
        let p1 = self.apply_point(Point::new(r.right(), r.bottom()));
        let min_x = p0.x.min(p1.x);
        let min_y = p0.y.min(p1.y);
        Rect::new(min_x, min_y, (p0.x - p1.x).abs(), (p0.y - p1.y).abs())
    }
}

/// Owned, self-contained text run command emitted into a [`crate::DisplayList`].
#[derive(Clone, Debug, PartialEq)]
pub struct TextPaintRun {
    /// Absolute top-left origin of the text fragment's content box.
    pub origin: Point,
    /// Baseline offset down from `origin.y` in CSS pixels.
    pub baseline: f32,
    /// Bounding rectangle in CSS pixels.
    pub bounds: Rect,
    /// Whitespace-processed display string.
    pub text: String,
    /// Foreground text color.
    pub color: Color,
    /// Computed `font-size` in CSS pixels.
    pub font_size: f32,
    /// Computed `font-weight` (`100..=1000`).
    pub font_weight: u16,
    /// Ordered CSS `font-family` candidate list.
    pub font_family: Vec<String>,
}

/// Backend-agnostic atomic paint command in deterministic paint order.
#[derive(Clone, Debug, PartialEq)]
pub enum PaintCommand {
    /// Clears the entire active surface with a solid color.
    SolidColor {
        /// Fill color.
        color: Color,
    },
    /// Fills an axis-aligned rectangle.
    FillRect {
        /// Target rectangle.
        rect: Rect,
        /// Fill color.
        color: Color,
    },
    /// Fills a rounded rectangle with circular or elliptical corner radii.
    FillRoundedRect {
        /// Outer rectangle.
        rect: Rect,
        /// Corner radii.
        radii: BorderRadii,
        /// Fill color.
        color: Color,
    },
    /// Strokes the interior perimeter of an axis-aligned rectangle.
    StrokeRect {
        /// Outer rectangle.
        rect: Rect,
        /// Stroke width in CSS pixels.
        width: f32,
        /// Stroke color.
        color: Color,
    },
    /// Draws a 4-side CSS border with mitered corners and optional rounded geometry.
    FillBorder {
        /// Outer border box.
        border_rect: Rect,
        /// Inner padding box.
        padding_rect: Rect,
        /// Per-side widths, styles, colors, and outer radii.
        spec: BorderSpec,
    },
    /// Shapes and draws a positioned text run.
    DrawText(TextPaintRun),
    /// Pushes a nested clipping region intersected with the active clip stack.
    PushClip(ClipRegion),
    /// Pops the most recent clipping region.
    PopClip,
    /// Pushes a 2D transform composed onto the active transform stack.
    PushTransform(Transform2D),
    /// Pops the most recent 2D transform.
    PopTransform,
    /// Opens an isolated offscreen compositing layer (e.g. group `opacity < 1.0`).
    BeginLayer {
        /// Layer bounds in current coordinates.
        bounds: Rect,
        /// Group opacity in `0.0..=1.0`.
        opacity: f32,
    },
    /// Composites the active offscreen layer back onto its parent surface.
    EndLayer,
}

/// Single command paired with its conservative paint bounding box.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayItem {
    /// Atomic paint command.
    pub command: PaintCommand,
    /// Conservative local bounding rectangle used for culling and debugging.
    pub bounds: Rect,
}
