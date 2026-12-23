//! Clip stack, transform stack, and exact signed-distance coverage for rounded rectangles.

use helix_core::{HelixError, Rect};

use crate::display_list::{BorderRadii, ClipRegion, Transform2D};
use crate::limits::PaintLimits;

/// Active clip stack storing exact rectangle intersections plus any rounded corner masks.
#[derive(Clone, Debug)]
pub struct ClipStack {
    entries: Vec<(Rect, Option<ClipRegion>)>,
    bounds: Rect,
}

impl ClipStack {
    /// Creates a root clip stack covering `[0, 0, width, height]`.
    pub fn new(width: u32, height: u32) -> Self {
        let bounds = Rect::new(0.0, 0.0, width as f32, height as f32);
        Self {
            entries: vec![(bounds, None)],
            bounds,
        }
    }

    /// Returns the active intersected axis-aligned clip rectangle.
    pub fn current_rect(&self) -> Rect {
        self.entries.last().map_or(self.bounds, |e| e.0)
    }

    /// Pushes `region` intersected with the active clip rectangle.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] if `max_clip_depth` is exceeded.
    pub fn push(&mut self, region: ClipRegion, limits: PaintLimits) -> Result<(), HelixError> {
        let next_depth = self.entries.len();
        limits.check_clip_depth(next_depth)?;
        let prev = self.current_rect();
        let next_rect = prev.intersection(region.rect).unwrap_or(Rect::ZERO);
        let rounded = (!region.radii.is_zero()).then_some(region);
        self.entries.push((next_rect, rounded));
        Ok(())
    }

    /// Pops the top clip region (never pops the root viewport entry).
    pub fn pop(&mut self) {
        if self.entries.len() > 1 {
            let _ = self.entries.pop();
        }
    }

    /// Returns `true` if any active clip has rounded corners.
    pub fn has_rounded_clips(&self) -> bool {
        self.entries.iter().any(|e| e.1.is_some())
    }

    /// Evaluates combined rounded-clip coverage (`0.0..=1.0`) at pixel `(x, y)`.
    pub fn rounded_coverage(&self, x: f32, y: f32) -> f32 {
        let mut cov = 1.0_f32;
        for (_, maybe_round) in &self.entries {
            if let Some(region) = maybe_round {
                cov *= rounded_rect_coverage(x, y, region.rect, region.radii);
                if cov <= 0.0 {
                    return 0.0;
                }
            }
        }
        cov
    }

    /// Clamps `rect` to the active clip rectangle and returns integer scanline bounds
    /// `(x0, y0, x1, y1)` (`x1`/`y1` exclusive), safely handling NaN, Inf, negative sizes,
    /// and huge coordinates.
    #[allow(clippy::cast_sign_loss)]
    pub fn clip_pixel_bounds(&self, rect: Rect) -> Option<(u32, u32, u32, u32)> {
        if !is_finite_non_empty(rect) {
            return None;
        }
        let clip = self.current_rect();
        let inter = clip.intersection(rect)?;
        let max_w = self.bounds.size.width;
        let max_h = self.bounds.size.height;
        let x0 = inter.origin.x.floor().clamp(0.0, max_w) as u32;
        let y0 = inter.origin.y.floor().clamp(0.0, max_h) as u32;
        let x1 = inter.right().ceil().clamp(0.0, max_w) as u32;
        let y1 = inter.bottom().ceil().clamp(0.0, max_h) as u32;
        (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
    }
}

/// Active transform composition stack.
#[derive(Clone, Debug)]
pub struct TransformStack {
    entries: Vec<Transform2D>,
}

impl Default for TransformStack {
    fn default() -> Self {
        Self::new()
    }
}

impl TransformStack {
    /// Creates a stack initialized with [`Transform2D::IDENTITY`].
    pub fn new() -> Self {
        Self {
            entries: vec![Transform2D::IDENTITY],
        }
    }

    /// Returns the composed active transform.
    pub fn current(&self) -> Transform2D {
        self.entries
            .last()
            .copied()
            .unwrap_or(Transform2D::IDENTITY)
    }

    /// Pushes `child` composed on top of the current transform.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] if `max_transform_depth` is exceeded.
    pub fn push(&mut self, child: Transform2D, limits: PaintLimits) -> Result<(), HelixError> {
        let next_depth = self.entries.len();
        limits.check_transform_depth(next_depth)?;
        let composed = self.current().then(child);
        self.entries.push(composed);
        Ok(())
    }

    /// Pops the top transform (never pops the root identity entry).
    pub fn pop(&mut self) {
        if self.entries.len() > 1 {
            let _ = self.entries.pop();
        }
    }
}

/// Returns `true` when `rect` has finite coordinates and strictly positive dimensions.
pub fn is_finite_non_empty(rect: Rect) -> bool {
    rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.width.is_finite()
        && rect.size.height.is_finite()
        && rect.size.width > 0.0
        && rect.size.height > 0.0
}

/// Computes pixel coverage (`0.0..=1.0`) for a rounded rectangle at pixel index `(px, py)`
/// using the pixel center `(px + 0.5, py + 0.5)` and CSS Backgrounds 3 §5.5 radius scaling.
pub fn rounded_rect_coverage(px: f32, py: f32, rect: Rect, radii: BorderRadii) -> f32 {
    if !is_finite_non_empty(rect) {
        return 0.0;
    }
    let x = px + 0.5;
    let y = py + 0.5;
    if radii.is_zero() {
        return if x >= rect.origin.x
            && x <= rect.right()
            && y >= rect.origin.y
            && y <= rect.bottom()
        {
            1.0
        } else {
            0.0
        };
    }

    let r = radii.normalized(rect.size.width, rect.size.height);
    let sdf = rounded_rect_sdf(x, y, rect, r);
    (0.5 - sdf).clamp(0.0, 1.0)
}

/// Exact signed distance (negative inside, positive outside) for a rectangle with
/// independent elliptical radii per corner.
pub fn rounded_rect_sdf(x: f32, y: f32, rect: Rect, radii: BorderRadii) -> f32 {
    let x0 = rect.origin.x;
    let y0 = rect.origin.y;
    let x1 = rect.right();
    let y1 = rect.bottom();

    // Check whether point lies in one of the four corner quadrants.
    let corner = if x < x0 + radii.top_left[0] && y < y0 + radii.top_left[1] {
        Some((
            x0 + radii.top_left[0] - x,
            y0 + radii.top_left[1] - y,
            radii.top_left[0],
            radii.top_left[1],
        ))
    } else if x > x1 - radii.top_right[0] && y < y0 + radii.top_right[1] {
        Some((
            x - (x1 - radii.top_right[0]),
            y0 + radii.top_right[1] - y,
            radii.top_right[0],
            radii.top_right[1],
        ))
    } else if x > x1 - radii.bottom_right[0] && y > y1 - radii.bottom_right[1] {
        Some((
            x - (x1 - radii.bottom_right[0]),
            y - (y1 - radii.bottom_right[1]),
            radii.bottom_right[0],
            radii.bottom_right[1],
        ))
    } else if x < x0 + radii.bottom_left[0] && y > y1 - radii.bottom_left[1] {
        Some((
            x0 + radii.bottom_left[0] - x,
            y - (y1 - radii.bottom_left[1]),
            radii.bottom_left[0],
            radii.bottom_left[1],
        ))
    } else {
        None
    };

    if let Some((dx, dy, rx, ry)) = corner {
        if rx > 0.0 && ry > 0.0 {
            let nx = dx / rx;
            let ny = dy / ry;
            let norm = (nx * nx + ny * ny).sqrt();
            if norm < 1e-6 {
                return -rx.min(ry);
            }
            let grad_len = ((nx / rx).powi(2) + (ny / ry).powi(2)).sqrt();
            return (norm - 1.0) / grad_len;
        }
    }

    // Outside corner arcs: signed distance to axis-aligned box edges.
    let d_left = x0 - x;
    let d_right = x - x1;
    let d_top = y0 - y;
    let d_bottom = y - y1;
    d_left.max(d_right).max(d_top).max(d_bottom)
}
