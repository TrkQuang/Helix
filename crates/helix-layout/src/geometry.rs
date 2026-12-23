//! CSS box model geometry and containing-block constraints.

use helix_core::{EdgeSizes, Point, Rect, Size};

/// Resolved CSS box model geometry for a fragment.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct BoxGeometry {
    /// Content box rectangle in parent-fragment-relative coordinates (or root-relative after placement).
    pub content_rect: Rect,
    /// Resolved padding edge sizes in CSS pixels.
    pub padding: EdgeSizes,
    /// Resolved border edge sizes in CSS pixels.
    pub border: EdgeSizes,
    /// Resolved margin edge sizes in CSS pixels.
    pub margin: EdgeSizes,
}

impl BoxGeometry {
    /// Returns the padding box (`content_rect` expanded by `padding`).
    pub fn padding_rect(self) -> Rect {
        self.content_rect.outset(self.padding)
    }

    /// Returns the border box (`padding_rect` expanded by `border`).
    pub fn border_rect(self) -> Rect {
        self.padding_rect().outset(self.border)
    }

    /// Returns the margin box (`border_rect` expanded by `margin`).
    pub fn margin_rect(self) -> Rect {
        self.border_rect().outset(self.margin)
    }

    /// Returns the content box size.
    pub fn content_size(self) -> Size {
        self.content_rect.size
    }

    /// Returns the border box size.
    pub fn border_box_size(self) -> Size {
        self.border_rect().size
    }

    /// Returns the margin box size.
    pub fn margin_box_size(self) -> Size {
        self.margin_rect().size
    }

    /// Shifts all rectangles by `(dx, dy)`.
    #[must_use]
    pub fn translated(self, dx: f32, dy: f32) -> Self {
        Self {
            content_rect: Rect::from_origin_size(
                self.content_rect.origin.offset(dx, dy),
                self.content_rect.size,
            ),
            ..self
        }
    }
}

/// Containing-block dimensions passed into formatting contexts.
///
/// Indefinite dimensions are explicitly represented as `None` per CSS Box Sizing 3.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ContainingBlock {
    /// Definite inline/horizontal size, or `None` when indefinite (shrink-to-fit).
    pub width: Option<f32>,
    /// Definite block/vertical size, or `None` when indefinite (content-sized).
    pub height: Option<f32>,
    /// Origin offset of the containing block.
    pub origin: Point,
}

impl ContainingBlock {
    /// Creates a definite containing block at `(0, 0)`.
    pub const fn definite(width: f32, height: f32) -> Self {
        Self {
            width: Some(width),
            height: Some(height),
            origin: Point::ZERO,
        }
    }

    /// Creates a containing block with definite width and indefinite height.
    pub const fn with_width(width: f32) -> Self {
        Self {
            width: Some(width),
            height: None,
            origin: Point::ZERO,
        }
    }
}
