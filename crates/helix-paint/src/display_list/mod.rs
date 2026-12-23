//! Immutable backend-agnostic Display List container.

pub mod command;
pub mod debug;

pub use command::{
    BorderRadii, BorderSide, BorderSpec, ClipRegion, DisplayItem, PaintCommand, TextPaintRun,
    Transform2D,
};
pub use debug::format_display_list;

use helix_core::Size;

/// Immutable, self-contained sequence of [`DisplayItem`]s in deterministic CSS paint order.
///
/// Owns all geometry, colors, and text runs so it holds zero borrows into `BoxTree`,
/// `FragmentTree`, or `Document`, making it directly consumable by both CPU rasterization
/// (Phase 6) and GPU backends (Phase 7 `wgpu`).
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayList {
    items: Vec<DisplayItem>,
    viewport: Size,
    stacking_context_count: usize,
}

impl DisplayList {
    /// Constructs a finalized immutable display list.
    pub(crate) fn new(
        items: Vec<DisplayItem>,
        viewport: Size,
        stacking_context_count: usize,
    ) -> Self {
        Self {
            items,
            viewport,
            stacking_context_count,
        }
    }

    /// Constructs a [`DisplayList`] from prebuilt items (used by backend tests and fuzzing).
    pub fn from_items(
        items: Vec<DisplayItem>,
        viewport: Size,
        stacking_context_count: usize,
    ) -> Self {
        Self::new(items, viewport, stacking_context_count)
    }

    /// Returns the ordered slice of [`DisplayItem`]s.
    pub fn items(&self) -> &[DisplayItem] {
        &self.items
    }

    /// Returns the number of commands in this list.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` if the list contains zero commands.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns the viewport dimensions in CSS pixels.
    pub const fn viewport(&self) -> Size {
        self.viewport
    }

    /// Returns the number of CSS stacking contexts built for this frame.
    pub const fn stacking_context_count(&self) -> usize {
        self.stacking_context_count
    }

    /// Returns approximate heap bytes occupied by `DisplayItem` storage (including text strings).
    pub fn memory_bytes(&self) -> usize {
        let base = self.items.len() * std::mem::size_of::<DisplayItem>();
        let extra: usize = self
            .items
            .iter()
            .map(|it| match &it.command {
                PaintCommand::DrawText(run) => {
                    run.text.capacity()
                        + run
                            .font_family
                            .iter()
                            .map(|f| std::mem::size_of::<String>() + f.capacity())
                            .sum::<usize>()
                }
                _ => 0,
            })
            .sum();
        base + extra
    }
}
