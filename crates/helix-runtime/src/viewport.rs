//! Viewport geometry, DPI coordinate conversion, and clamped document/container scrolling.

use std::collections::HashMap;

use helix_core::{Point, Rect, Size};
use helix_dom::NodeId;
use helix_layout::{FragmentId, FragmentTree};

/// Manages the four coordinate spaces (physical, logical window, content viewport, document)
/// and clamped scroll offsets for both the root document and nested `overflow: scroll|auto` boxes.
#[derive(Clone, Debug)]
pub struct BrowserViewport {
    /// Physical window surface width in device pixels.
    pub physical_width: u32,
    /// Physical window surface height in device pixels.
    pub physical_height: u32,
    /// OS DPI device scale factor (`>= 0.25`, finite).
    pub scale_factor: f32,
    /// Logical CSS height reserved at the top for isolated Browser Chrome UI.
    pub chrome_height: f32,
    /// Logical CSS width reserved on the right for the docked Browser Sidebar.
    pub content_right_inset: f32,
    /// Root document scroll offset in logical CSS pixels.
    pub document_scroll: Point,
    /// Total laid-out document scrollable extent in logical CSS pixels.
    pub content_size: Size,
    /// Per-DOM-node scroll offsets for nested scrollable containers (`overflow: scroll|auto`).
    pub container_scrolls: HashMap<NodeId, Point>,
}

impl Default for BrowserViewport {
    fn default() -> Self {
        Self::new(1280, 720, 1.0, 44.0)
    }
}

impl BrowserViewport {
    /// Creates a viewport with validated dimensions and DPI factor.
    pub fn new(
        physical_width: u32,
        physical_height: u32,
        scale_factor: f64,
        chrome_height: f32,
    ) -> Self {
        Self {
            physical_width,
            physical_height,
            scale_factor: sanitize_scale(scale_factor),
            chrome_height: chrome_height.max(0.0),
            content_right_inset: 0.0,
            document_scroll: Point::ZERO,
            content_size: Size::ZERO,
            container_scrolls: HashMap::new(),
        }
    }

    /// Updates physical surface size (e.g. on window resize) and re-clamps scrolling.
    pub fn set_physical_size(&mut self, width: u32, height: u32) {
        self.physical_width = width;
        self.physical_height = height;
        self.clamp_document_scroll();
    }

    /// Updates DPI scale factor and re-clamps scrolling.
    pub fn set_scale_factor(&mut self, scale_factor: f64) {
        self.scale_factor = sanitize_scale(scale_factor);
        self.clamp_document_scroll();
    }

    /// Total window size in logical CSS pixels.
    pub fn logical_window_size(&self) -> Size {
        Size::new(
            self.physical_width as f32 / self.scale_factor,
            self.physical_height as f32 / self.scale_factor,
        )
    }

    /// Web content viewport rectangle in logical window coordinates (below Browser Chrome
    /// and left of any open Browser Sidebar).
    pub fn content_viewport_rect(&self) -> Rect {
        let win = self.logical_window_size();
        let ch = self.chrome_height.min(win.height);
        let avail_w = (win.width - self.content_right_inset.max(0.0)).max(1.0);
        Rect::new(0.0, ch, avail_w, (win.height - ch).max(1.0))
    }

    /// Web content viewport size in logical CSS pixels passed to Style & Layout.
    pub fn content_size_css(&self) -> Size {
        self.content_viewport_rect().size
    }

    /// Converts a physical window coordinate into logical window coordinates.
    pub fn physical_to_logical(&self, phys_x: f64, phys_y: f64) -> Point {
        Point::new(
            (phys_x as f32) / self.scale_factor,
            (phys_y as f32) / self.scale_factor,
        )
    }

    /// Converts a logical window point to a content-viewport-relative point, returning `None`
    /// if the point lies inside the Browser Chrome toolbar.
    pub fn logical_to_content(&self, logical: Point) -> Option<Point> {
        let vp = self.content_viewport_rect();
        if logical.y < vp.origin.y
            || logical.y > vp.bottom()
            || logical.x < 0.0
            || logical.x > vp.right()
        {
            return None;
        }
        Some(Point::new(logical.x - vp.origin.x, logical.y - vp.origin.y))
    }

    /// Converts a logical window point directly into root document CSS coordinates.
    pub fn logical_to_document(&self, logical: Point) -> Option<Point> {
        let cp = self.logical_to_content(logical)?;
        Some(Point::new(
            cp.x + self.document_scroll.x,
            cp.y + self.document_scroll.y,
        ))
    }

    /// Returns maximum valid `(scroll_x, scroll_y)` for the root document.
    pub fn max_document_scroll(&self) -> Point {
        let vp = self.content_size_css();
        Point::new(
            (self.content_size.width - vp.width).max(0.0),
            (self.content_size.height - vp.height).max(0.0),
        )
    }

    /// Updates root content scrollable bounds from a freshly computed [`FragmentTree`].
    pub fn update_content_bounds(&mut self, frag_tree: &FragmentTree) {
        let Some(root_id) = frag_tree.root() else {
            self.content_size = Size::ZERO;
            self.document_scroll = Point::ZERO;
            return;
        };
        if let Some(root) = frag_tree.get(root_id) {
            let union = root.geometry.border_rect().union(root.scrollable_overflow);
            self.content_size = Size::new(union.right().max(0.0), union.bottom().max(0.0));
        }
        self.clamp_document_scroll();
    }

    /// Clamps `document_scroll` strictly within `[0, max_document_scroll]`.
    pub fn clamp_document_scroll(&mut self) {
        let max_s = self.max_document_scroll();
        self.document_scroll.x = self.document_scroll.x.clamp(0.0, max_s.x);
        self.document_scroll.y = self.document_scroll.y.clamp(0.0, max_s.y);
    }

    /// Scrolls the root document by `(dx, dy)` CSS pixels. Returns `true` if the offset changed.
    pub fn scroll_document_by(&mut self, dx: f32, dy: f32) -> bool {
        let old = self.document_scroll;
        self.document_scroll.x += dx;
        self.document_scroll.y += dy;
        self.clamp_document_scroll();
        (self.document_scroll.x - old.x).abs() > 0.01
            || (self.document_scroll.y - old.y).abs() > 0.01
    }

    /// Sets the root document scroll offset directly (e.g. history restore).
    pub fn set_document_scroll(&mut self, x: f32, y: f32) {
        self.document_scroll = Point::new(x, y);
        self.clamp_document_scroll();
    }

    /// Scrolls a nested scrollable container identified by `node` bounded by its fragment overflow.
    /// Returns `true` if the container offset actually moved.
    pub fn scroll_container_by(
        &mut self,
        node: NodeId,
        frag_tree: &FragmentTree,
        frag_id: FragmentId,
        dx: f32,
        dy: f32,
    ) -> bool {
        let Some(frag) = frag_tree.get(frag_id) else {
            return false;
        };
        let pad = frag.geometry.padding_rect();
        let ov = frag.scrollable_overflow;
        let max_x = (ov.right() - pad.right()).max(0.0);
        let max_y = (ov.bottom() - pad.bottom()).max(0.0);
        if max_x <= 0.01 && max_y <= 0.01 {
            return false;
        }
        let cur = self
            .container_scrolls
            .get(&node)
            .copied()
            .unwrap_or(Point::ZERO);
        let next = Point::new(
            (cur.x + dx).clamp(0.0, max_x),
            (cur.y + dy).clamp(0.0, max_y),
        );
        if (next.x - cur.x).abs() <= 0.01 && (next.y - cur.y).abs() <= 0.01 {
            return false;
        }
        self.container_scrolls.insert(node, next);
        true
    }

    /// Clears all scroll state for a newly loaded document.
    pub fn reset_scrolls(&mut self) {
        self.document_scroll = Point::ZERO;
        self.container_scrolls.clear();
    }

    /// Builds a `FragmentId -> Point` scroll-offset map for `helix-paint`.
    pub fn build_fragment_scroll_map(
        &self,
        frag_tree: &FragmentTree,
    ) -> HashMap<FragmentId, Point> {
        let mut out = HashMap::new();
        if self.container_scrolls.is_empty() {
            return out;
        }
        let Some(root) = frag_tree.root() else {
            return out;
        };
        let mut stack = vec![root];
        while let Some(fid) = stack.pop() {
            if let Some(frag) = frag_tree.get(fid) {
                if let Some(dom_id) = frag.dom_node {
                    if let Some(&scroll) = self.container_scrolls.get(&dom_id) {
                        if scroll.x != 0.0 || scroll.y != 0.0 {
                            out.insert(fid, scroll);
                        }
                    }
                }
                for child in frag_tree.children(fid) {
                    stack.push(child);
                }
            }
        }
        out
    }
}

fn sanitize_scale(raw: f64) -> f32 {
    if raw.is_finite() && (0.25..=8.0).contains(&raw) {
        raw as f32
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinate_mapping_handles_dpi_and_chrome_offset() {
        let mut vp = BrowserViewport::new(1600, 1200, 2.0, 44.0);
        vp.content_size = Size::new(800.0, 1200.0);
        vp.set_document_scroll(0.0, 100.0);

        assert_eq!(vp.logical_window_size(), Size::new(800.0, 600.0));
        let logical = vp.physical_to_logical(400.0, 288.0);
        assert_eq!(logical, Point::new(200.0, 144.0));
        assert!(vp.logical_to_content(Point::new(100.0, 20.0)).is_none());
        let doc = vp.logical_to_document(logical).unwrap();
        assert_eq!(doc, Point::new(200.0, 200.0));

        assert!(!vp.scroll_document_by(0.0, -9999.0) || vp.document_scroll.y == 0.0);
        assert_eq!(vp.document_scroll.y, 0.0);
        assert!(vp.scroll_document_by(0.0, 9999.0));
        assert_eq!(vp.document_scroll.y, 1200.0 - 556.0);
    }
}
