//! 2D geometry primitives used by layout, painting, and hit testing.

/// A 2D point in CSS pixel coordinates.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Point {
    /// Horizontal coordinate.
    pub x: f32,
    /// Vertical coordinate.
    pub y: f32,
}

impl Point {
    /// Origin point `(0.0, 0.0)`.
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    /// Creates a new point.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Returns a point translated by `(dx, dy)`.
    #[must_use]
    pub fn offset(self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy)
    }
}

/// A 2D size in CSS pixel units.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Size {
    /// Extent along the horizontal axis.
    pub width: f32,
    /// Extent along the vertical axis.
    pub height: f32,
}

impl Size {
    /// Zero size `(0.0, 0.0)`.
    pub const ZERO: Self = Self {
        width: 0.0,
        height: 0.0,
    };

    /// Creates a new size.
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// Returns `true` if width or height is non-positive or `NaN`.
    pub fn is_empty(self) -> bool {
        !(self.width > 0.0 && self.height > 0.0)
    }
}

/// Four-sided box edge sizes (used for margin, border, and padding).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct EdgeSizes {
    /// Top edge extent.
    pub top: f32,
    /// Right edge extent.
    pub right: f32,
    /// Bottom edge extent.
    pub bottom: f32,
    /// Left edge extent.
    pub left: f32,
}

impl EdgeSizes {
    /// Zero edges on all sides.
    pub const ZERO: Self = Self {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    };

    /// Creates explicit edge sizes.
    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Creates uniform edge sizes on all four sides.
    pub const fn uniform(value: f32) -> Self {
        Self::new(value, value, value, value)
    }

    /// Creates symmetric vertical and horizontal edge sizes.
    pub const fn symmetric(vertical: f32, horizontal: f32) -> Self {
        Self::new(vertical, horizontal, vertical, horizontal)
    }

    /// Sum of left and right edges.
    pub fn horizontal_sum(self) -> f32 {
        self.left + self.right
    }

    /// Sum of top and bottom edges.
    pub fn vertical_sum(self) -> f32 {
        self.top + self.bottom
    }
}

/// An axis-aligned rectangle defined by its top-left origin and size.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Rect {
    /// Top-left corner.
    pub origin: Point,
    /// Width and height.
    pub size: Size,
}

impl Rect {
    /// Empty rectangle at the origin.
    pub const ZERO: Self = Self {
        origin: Point::ZERO,
        size: Size::ZERO,
    };

    /// Creates a rectangle from coordinates and dimensions.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            origin: Point::new(x, y),
            size: Size::new(width, height),
        }
    }

    /// Creates a rectangle from an origin point and size.
    pub const fn from_origin_size(origin: Point, size: Size) -> Self {
        Self { origin, size }
    }

    /// Right edge coordinate (`origin.x + size.width`).
    pub fn right(self) -> f32 {
        self.origin.x + self.size.width
    }

    /// Bottom edge coordinate (`origin.y + size.height`).
    pub fn bottom(self) -> f32 {
        self.origin.y + self.size.height
    }

    /// Returns `true` if either dimension is non-positive or `NaN`.
    pub fn is_empty(self) -> bool {
        self.size.is_empty()
    }

    /// Returns `true` if `point` lies within `[x, right) × [y, bottom)`.
    pub fn contains(self, point: Point) -> bool {
        !self.is_empty()
            && point.x >= self.origin.x
            && point.x < self.right()
            && point.y >= self.origin.y
            && point.y < self.bottom()
    }

    /// Returns `true` if `self` and `other` have a non-empty overlap.
    pub fn intersects(self, other: Rect) -> bool {
        self.intersection(other).is_some()
    }

    /// Returns the overlapping rectangle, or `None` if disjoint or empty.
    pub fn intersection(self, other: Rect) -> Option<Rect> {
        if self.is_empty() || other.is_empty() {
            return None;
        }
        let x0 = self.origin.x.max(other.origin.x);
        let y0 = self.origin.y.max(other.origin.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        if x1 > x0 && y1 > y0 {
            Some(Self::new(x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        }
    }

    /// Returns the smallest rectangle enclosing both `self` and `other`.
    #[must_use]
    pub fn union(self, other: Rect) -> Rect {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let x0 = self.origin.x.min(other.origin.x);
        let y0 = self.origin.y.min(other.origin.y);
        let x1 = self.right().max(other.right());
        let y1 = self.bottom().max(other.bottom());
        Self::new(x0, y0, x1 - x0, y1 - y0)
    }

    /// Shrinks the rectangle inward by `edges`, clamping width and height to `0.0`.
    #[must_use]
    pub fn inset(self, edges: EdgeSizes) -> Rect {
        let width = (self.size.width - edges.horizontal_sum()).max(0.0);
        let height = (self.size.height - edges.vertical_sum()).max(0.0);
        Self::new(
            self.origin.x + edges.left,
            self.origin.y + edges.top,
            width,
            height,
        )
    }

    /// Expands the rectangle outward by `edges`.
    #[must_use]
    pub fn outset(self, edges: EdgeSizes) -> Rect {
        Self::new(
            self.origin.x - edges.left,
            self.origin.y - edges.top,
            self.size.width + edges.horizontal_sum(),
            self.size.height + edges.vertical_sum(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_rect_emptiness_handles_zero_negative_and_nan() {
        assert!(Rect::ZERO.is_empty());
        assert!(Rect::new(0.0, 0.0, -5.0, 10.0).is_empty());
        assert!(Rect::new(0.0, 0.0, 10.0, 0.0).is_empty());
        assert!(Rect::new(0.0, 0.0, f32::NAN, 10.0).is_empty());
        assert!(!Rect::new(1.0, 2.0, 3.0, 4.0).is_empty());
    }

    #[test]
    fn point_offset_and_rect_contains() {
        let p = Point::new(1.0, 2.0).offset(3.0, -1.0);
        assert_eq!(p, Point::new(4.0, 1.0));

        let r = Rect::new(10.0, 20.0, 100.0, 50.0);
        assert!(r.contains(Point::new(10.0, 20.0)));
        assert!(r.contains(Point::new(109.9, 69.9)));
        assert!(!r.contains(Point::new(110.0, 20.0)));
        assert!(!r.contains(Point::new(10.0, 70.0)));
        assert!(!Rect::ZERO.contains(Point::ZERO));
    }

    #[test]
    fn intersection_and_intersects_cover_overlap_touching_and_disjoint() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let overlap = Rect::new(5.0, 5.0, 10.0, 10.0);
        let touching = Rect::new(10.0, 0.0, 10.0, 10.0);
        let disjoint = Rect::new(20.0, 20.0, 5.0, 5.0);

        assert!(a.intersects(overlap));
        assert_eq!(a.intersection(overlap), Some(Rect::new(5.0, 5.0, 5.0, 5.0)));
        assert!(!a.intersects(touching));
        assert_eq!(a.intersection(touching), None);
        assert!(!a.intersects(disjoint));
        assert_eq!(a.intersection(disjoint), None);
    }

    #[test]
    fn union_handles_empty_and_non_empty_rects() {
        let a = Rect::new(10.0, 20.0, 30.0, 40.0);
        let b = Rect::new(0.0, 25.0, 15.0, 50.0);
        assert_eq!(a.union(Rect::ZERO), a);
        assert_eq!(Rect::ZERO.union(a), a);
        assert_eq!(a.union(b), Rect::new(0.0, 20.0, 40.0, 55.0));
    }

    #[test]
    fn inset_clamps_to_zero_and_outset_expands() {
        let r = Rect::new(10.0, 10.0, 20.0, 10.0);
        let edges = EdgeSizes::new(2.0, 3.0, 4.0, 5.0);
        assert_eq!(edges.horizontal_sum(), 8.0);
        assert_eq!(edges.vertical_sum(), 6.0);
        assert_eq!(r.inset(edges), Rect::new(15.0, 12.0, 12.0, 4.0));
        assert_eq!(r.outset(edges), Rect::new(5.0, 8.0, 28.0, 16.0));

        let crushed = r.inset(EdgeSizes::uniform(50.0));
        assert_eq!(crushed.size.width, 0.0);
        assert_eq!(crushed.size.height, 0.0);
        assert!(crushed.is_empty());
    }
}
