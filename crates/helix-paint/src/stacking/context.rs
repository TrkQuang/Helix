//! CSS 2.2 §9.9 / Appendix E Stacking Context tree types.

use helix_core::{Point, Rect};
use helix_layout::FragmentId;

use crate::display_list::ClipRegion;

/// A fragment reference captured along with its parent content-box origin and enclosing clips.
#[derive(Clone, Debug)]
pub struct PaintRef {
    /// Target fragment handle.
    pub frag_id: FragmentId,
    /// Absolute canvas origin of this fragment's **parent** content box.
    pub parent_origin: Point,
    /// Absolute enclosing clip regions from non-static / overflow ancestors (outermost first).
    pub inherited_clips: Vec<ClipRegion>,
    /// Monotonic preorder index ensuring stable tie-breaking.
    pub tree_order: usize,
    /// Effective opacity when this fragment starts a compositing layer (`< 1.0`).
    pub opacity: f32,
}

/// A CSS stacking context partitioned into the 7 Appendix E paint phases.
#[derive(Clone, Debug)]
pub struct StackingContext {
    /// Root fragment of this stacking context.
    pub root: PaintRef,
    /// Effective integer stack level (`0` for root or `opacity`-only `z-index: auto` contexts).
    pub z_index: i32,
    /// Conservative canvas-space bounds used when opening an offscreen opacity layer.
    pub layer_bounds: Rect,
    /// Phase 2: descendant stacking contexts with `z_index < 0`.
    pub negative_contexts: Vec<StackingContext>,
    /// Phase 3: in-flow non-positioned block-level descendants (tree order).
    pub blocks: Vec<PaintRef>,
    /// Phase 4: floats bucket (reserved; empty until float placement is implemented).
    pub floats: Vec<PaintRef>,
    /// Phase 5: in-flow inline-level descendants (`Line`, `Text`, `InlineBlock`).
    pub inlines: Vec<PaintRef>,
    /// Phase 6: positioned descendants with `z-index: auto` (not establishing a stacking context).
    pub positioned_auto: Vec<PaintRef>,
    /// Phase 7: descendant stacking contexts with `z_index >= 0`.
    pub non_negative_contexts: Vec<StackingContext>,
}

impl StackingContext {
    /// Creates an empty stacking context rooted at `root`.
    pub fn new(root: PaintRef, z_index: i32, layer_bounds: Rect) -> Self {
        Self {
            root,
            z_index,
            layer_bounds,
            negative_contexts: Vec::new(),
            blocks: Vec::new(),
            floats: Vec::new(),
            inlines: Vec::new(),
            positioned_auto: Vec::new(),
            non_negative_contexts: Vec::new(),
        }
    }

    /// Recursively sorts negative and non-negative child stacking contexts stably
    /// by `(z_index, root.tree_order)`.
    pub fn sort_children(&mut self) {
        self.negative_contexts
            .sort_by_key(|c| (c.z_index, c.root.tree_order));
        for child in &mut self.negative_contexts {
            child.sort_children();
        }
        self.non_negative_contexts
            .sort_by_key(|c| (c.z_index, c.root.tree_order));
        for child in &mut self.non_negative_contexts {
            child.sort_children();
        }
    }

    /// Counts total stacking contexts rooted at `self` (inclusive).
    pub fn count(&self) -> usize {
        1 + self
            .negative_contexts
            .iter()
            .map(Self::count)
            .sum::<usize>()
            + self
                .non_negative_contexts
                .iter()
                .map(Self::count)
                .sum::<usize>()
    }
}
