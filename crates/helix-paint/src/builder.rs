//! Builds an immutable [`DisplayList`] from `(&BoxTree, &FragmentTree)` following
//! CSS 2.2 Appendix E painting order, clipping, opacity layers, and `visibility`.

use std::collections::HashMap;

use helix_core::{Color, HelixError, Point, Rect, Size};
use helix_css::{BorderStyleValue, VisibilityValue};
use helix_layout::{BoxTree, FragmentId, FragmentKind, FragmentTree, LayoutOutput};

use crate::display_list::{
    BorderSide, BorderSpec, ClipRegion, DisplayItem, DisplayList, PaintCommand, TextPaintRun,
};
use crate::limits::{PaintLimits, PaintStats};
use crate::stacking::{
    build_stacking_tree_with_scrolls, fragment_clip_region, resolve_border_radii, PaintRef,
    StackingContext,
};

/// Result of constructing a [`DisplayList`] together with build telemetry.
#[derive(Clone, Debug)]
pub struct DisplayListOutput {
    /// Finalized immutable, backend-agnostic display list.
    pub display_list: DisplayList,
    /// Display-list construction counters.
    pub stats: PaintStats,
}

/// Configurable display-list builder consuming `helix-layout` outputs with zero DOM dependency.
#[derive(Clone, Debug)]
pub struct DisplayListBuilder {
    viewport: Size,
    limits: PaintLimits,
    scroll_offsets: HashMap<FragmentId, Point>,
}

impl DisplayListBuilder {
    /// Creates a builder targeting `viewport` with default [`PaintLimits`].
    pub fn new(viewport: Size) -> Self {
        Self {
            viewport,
            limits: PaintLimits::default(),
            scroll_offsets: HashMap::new(),
        }
    }

    /// Overrides defensive [`PaintLimits`].
    #[must_use]
    pub const fn with_limits(mut self, limits: PaintLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Applies per-fragment container scroll offsets without mutating layout geometry.
    #[must_use]
    pub fn with_scroll_offsets(mut self, scroll_offsets: HashMap<FragmentId, Point>) -> Self {
        self.scroll_offsets = scroll_offsets;
        self
    }

    /// Builds a [`DisplayList`] from a full [`LayoutOutput`].
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] if any configured ceiling is breached.
    pub fn build_from_layout(
        &self,
        layout: &LayoutOutput,
    ) -> Result<DisplayListOutput, HelixError> {
        self.build(&layout.box_tree, &layout.fragment_tree)
    }

    /// Builds a [`DisplayList`] directly from `(&BoxTree, &FragmentTree)`.
    ///
    /// # Errors
    /// Returns [`HelixError::LimitExceeded`] if any configured ceiling is breached.
    pub fn build(
        &self,
        box_tree: &BoxTree,
        frag_tree: &FragmentTree,
    ) -> Result<DisplayListOutput, HelixError> {
        let mut stats = PaintStats::default();
        let mut items = Vec::new();
        let mut clip_stack: Vec<Rect> = Vec::new();

        let root_ctx = build_stacking_tree_with_scrolls(
            box_tree,
            frag_tree,
            self.limits,
            &self.scroll_offsets,
        )?;
        let Some(root_ctx) = root_ctx else {
            return Ok(DisplayListOutput {
                display_list: DisplayList::new(items, self.viewport, 0),
                stats,
            });
        };
        stats.stacking_contexts = root_ctx.count();

        // CSS Backgrounds & Borders Level 3 §2.11.2: canvas background propagation.
        let canvas_bg_source = detect_canvas_background(box_tree, frag_tree, root_ctx.root.frag_id);
        let propagated_bg_frag = if let Some((src_frag, bg)) = canvas_bg_source {
            let vp_rect = Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height);
            push_item(
                &mut items,
                PaintCommand::SolidColor { color: bg },
                vp_rect,
                self.limits,
            )?;
            Some(src_frag)
        } else {
            None
        };

        let mut emitter = Emitter {
            box_tree,
            frag_tree,
            limits: self.limits,
            stats: &mut stats,
            items: &mut items,
            clip_stack: &mut clip_stack,
            propagated_bg_frag,
            scroll_offsets: &self.scroll_offsets,
        };
        emitter.emit_stacking_context(&root_ctx)?;

        let display_list = DisplayList::new(items, self.viewport, stats.stacking_contexts);
        stats.display_items = display_list.len();
        stats.display_list_bytes = display_list.memory_bytes();
        Ok(DisplayListOutput {
            display_list,
            stats,
        })
    }
}

fn detect_canvas_background(
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    root_frag: FragmentId,
) -> Option<(FragmentId, Color)> {
    let rf = frag_tree.get(root_frag)?;
    if rf.background_color.a > 0 {
        return Some((root_frag, rf.background_color));
    }
    // Check first Box child (`<body>`) when `<html>` has transparent background.
    for child in frag_tree.children(root_frag) {
        if let Some(cf) = frag_tree.get(child) {
            if cf.kind == FragmentKind::Box && cf.background_color.a > 0 {
                let _ = box_tree;
                return Some((child, cf.background_color));
            }
        }
    }
    None
}

struct Emitter<'a> {
    box_tree: &'a BoxTree,
    frag_tree: &'a FragmentTree,
    limits: PaintLimits,
    stats: &'a mut PaintStats,
    items: &'a mut Vec<DisplayItem>,
    clip_stack: &'a mut Vec<Rect>,
    propagated_bg_frag: Option<FragmentId>,
    scroll_offsets: &'a HashMap<FragmentId, Point>,
}

impl Emitter<'_> {
    fn current_clip(&self) -> Option<Rect> {
        self.clip_stack.last().copied()
    }

    fn is_culled(&mut self, bounds: Rect) -> bool {
        if let Some(clip) = self.current_clip() {
            if clip.intersection(bounds).is_none() {
                self.stats.clips_culled += 1;
                return true;
            }
        }
        false
    }

    fn push_clip(&mut self, clip: ClipRegion) -> Result<(), HelixError> {
        let next_depth = self.clip_stack.len() + 1;
        self.limits.check_clip_depth(next_depth)?;
        let intersected = match self.current_clip() {
            Some(prev) => prev.intersection(clip.rect).unwrap_or(Rect::ZERO),
            None => clip.rect,
        };
        self.clip_stack.push(intersected);
        self.stats.clips_pushed += 1;
        push_item(
            self.items,
            PaintCommand::PushClip(clip),
            clip.rect,
            self.limits,
        )
    }

    fn pop_clip(&mut self) -> Result<(), HelixError> {
        let _ = self.clip_stack.pop();
        push_item(self.items, PaintCommand::PopClip, Rect::ZERO, self.limits)
    }

    fn emit_with_clips<F>(&mut self, clips: &[ClipRegion], f: F) -> Result<(), HelixError>
    where
        F: FnOnce(&mut Self) -> Result<(), HelixError>,
    {
        for &c in clips {
            self.push_clip(c)?;
        }
        f(self)?;
        for _ in clips {
            self.pop_clip()?;
        }
        Ok(())
    }

    fn emit_stacking_context(&mut self, ctx: &StackingContext) -> Result<(), HelixError> {
        let root_clips = ctx.root.inherited_clips.clone();
        let opacity = ctx.root.opacity;
        let needs_layer = opacity < 1.0;

        self.emit_with_clips(&root_clips, |em| {
            if needs_layer {
                em.stats.layers_pushed += 1;
                push_item(
                    em.items,
                    PaintCommand::BeginLayer {
                        bounds: ctx.layer_bounds,
                        opacity,
                    },
                    ctx.layer_bounds,
                    em.limits,
                )?;
            }

            // Phase 1: own background and border.
            em.emit_box_decoration(ctx.root.frag_id, ctx.root.parent_origin)?;

            let own_clip = fragment_clip_region(
                em.box_tree,
                em.frag_tree,
                ctx.root.frag_id,
                ctx.root.parent_origin,
            );
            let pushed_own = own_clip.is_some();
            if let Some(c) = own_clip {
                em.push_clip(c)?;
            }

            // Phase 2: descendant stacking contexts with z-index < 0.
            for neg in &ctx.negative_contexts {
                em.emit_stacking_context(neg)?;
            }

            // Phase 3: in-flow non-positioned block-level descendants.
            for blk in &ctx.blocks {
                let clips = blk.inherited_clips.clone();
                em.emit_with_clips(&clips, |e| {
                    e.emit_box_decoration(blk.frag_id, blk.parent_origin)
                })?;
            }

            // Phase 4: floats bucket (reserved, empty until float placement lands).
            for fl in &ctx.floats {
                let clips = fl.inherited_clips.clone();
                em.emit_with_clips(&clips, |e| {
                    e.emit_box_decoration(fl.frag_id, fl.parent_origin)
                })?;
            }

            // Phase 5: in-flow inline-level descendants.
            for inl in &ctx.inlines {
                let clips = inl.inherited_clips.clone();
                em.emit_with_clips(&clips, |e| e.emit_inline_ref(inl))?;
            }

            // Phase 6: positioned descendants with `z-index: auto`.
            for pos in &ctx.positioned_auto {
                let clips = pos.inherited_clips.clone();
                em.emit_with_clips(&clips, |e| {
                    e.emit_positioned_auto_subtree(pos.frag_id, pos.parent_origin)
                })?;
            }

            // Phase 7: descendant stacking contexts with z-index >= 0.
            for pos_ctx in &ctx.non_negative_contexts {
                em.emit_stacking_context(pos_ctx)?;
            }

            if pushed_own {
                em.pop_clip()?;
            }
            if needs_layer {
                push_item(em.items, PaintCommand::EndLayer, Rect::ZERO, em.limits)?;
            }
            Ok(())
        })
    }

    fn emit_inline_ref(&mut self, r: &PaintRef) -> Result<(), HelixError> {
        let Some(frag) = self.frag_tree.get(r.frag_id) else {
            return Ok(());
        };
        match &frag.kind {
            FragmentKind::Text { text, baseline } => {
                self.emit_text_fragment(r.frag_id, r.parent_origin, text, *baseline)
            }
            FragmentKind::Box | FragmentKind::Anonymous => {
                self.emit_box_decoration(r.frag_id, r.parent_origin)
            }
            FragmentKind::Line => Ok(()),
        }
    }

    fn emit_positioned_auto_subtree(
        &mut self,
        frag_id: FragmentId,
        parent_origin: Point,
    ) -> Result<(), HelixError> {
        let Some(frag) = self.frag_tree.get(frag_id) else {
            return Ok(());
        };
        self.emit_box_decoration(frag_id, parent_origin)?;
        let own_clip = fragment_clip_region(self.box_tree, self.frag_tree, frag_id, parent_origin);
        if let Some(c) = own_clip {
            self.push_clip(c)?;
        }
        let scroll = self
            .scroll_offsets
            .get(&frag_id)
            .copied()
            .unwrap_or(Point::ZERO);
        let child_origin = Point::new(
            parent_origin.x + frag.geometry.content_rect.origin.x - scroll.x,
            parent_origin.y + frag.geometry.content_rect.origin.y - scroll.y,
        );
        for child_id in self.frag_tree.children(frag_id) {
            let Some(child) = self.frag_tree.get(child_id) else {
                continue;
            };
            // Skip child stacking contexts — already hoisted into parent stacking context.
            if self.is_hoisted_stacking_context(child_id) {
                continue;
            }
            match &child.kind {
                FragmentKind::Text { text, baseline } => {
                    self.emit_text_fragment(child_id, child_origin, text, *baseline)?;
                }
                _ => {
                    self.emit_positioned_auto_subtree(child_id, child_origin)?;
                }
            }
        }
        if own_clip.is_some() {
            self.pop_clip()?;
        }
        Ok(())
    }

    fn is_hoisted_stacking_context(&self, frag_id: FragmentId) -> bool {
        let Some(frag) = self.frag_tree.get(frag_id) else {
            return false;
        };
        let Some(box_id) = frag.box_id else {
            return false;
        };
        let Some(lbox) = self.box_tree.get(box_id) else {
            return false;
        };
        if lbox.style.opacity() < 1.0 {
            return true;
        }
        let is_pos = lbox.style.position() != helix_css::PositionValue::Static;
        let is_flex_item = lbox
            .parent
            .and_then(|pid| self.box_tree.get(pid))
            .is_some_and(|p| matches!(p.kind, helix_layout::BoxKind::FlexContainer));
        (is_pos || is_flex_item) && (lbox.style.z_index().is_some() || frag.z_index.is_some())
    }

    fn emit_box_decoration(
        &mut self,
        frag_id: FragmentId,
        parent_origin: Point,
    ) -> Result<(), HelixError> {
        let Some(frag) = self.frag_tree.get(frag_id) else {
            return Ok(());
        };
        if matches!(frag.kind, FragmentKind::Line | FragmentKind::Anonymous) {
            return Ok(());
        }
        let style = frag
            .box_id
            .and_then(|bid| self.box_tree.get(bid))
            .map(|b| &b.style);
        if let Some(st) = style {
            if st.inherited.visibility != VisibilityValue::Visible {
                return Ok(());
            }
        }

        let local_border = frag.geometry.border_rect();
        let local_padding = frag.geometry.padding_rect();
        let border_rect = offset_rect(local_border, parent_origin);
        let padding_rect = offset_rect(local_padding, parent_origin);
        let radii = style.map_or(crate::display_list::BorderRadii::ZERO, |st| {
            resolve_border_radii(st, local_border)
        });

        let skip_bg = self.propagated_bg_frag == Some(frag_id);
        let bg = frag.background_color;
        if !skip_bg
            && bg.a > 0
            && border_rect.size.width > 0.0
            && border_rect.size.height > 0.0
            && !self.is_culled(border_rect)
        {
            let cmd = if radii.is_zero() {
                PaintCommand::FillRect {
                    rect: border_rect,
                    color: bg,
                }
            } else {
                PaintCommand::FillRoundedRect {
                    rect: border_rect,
                    radii,
                    color: bg,
                }
            };
            push_item(self.items, cmd, border_rect, self.limits)?;
        }

        if let Some(st) = style {
            let spec = BorderSpec {
                top: BorderSide {
                    width: st.reset.border_width[0],
                    style: st.reset.border_style[0],
                    color: st.reset.border_color[0],
                },
                right: BorderSide {
                    width: st.reset.border_width[1],
                    style: st.reset.border_style[1],
                    color: st.reset.border_color[1],
                },
                bottom: BorderSide {
                    width: st.reset.border_width[2],
                    style: st.reset.border_style[2],
                    color: st.reset.border_color[2],
                },
                left: BorderSide {
                    width: st.reset.border_width[3],
                    style: st.reset.border_style[3],
                    color: st.reset.border_color[3],
                },
                radii,
            };
            if spec.has_visible_side()
                && border_rect.size.width > 0.0
                && border_rect.size.height > 0.0
                && !self.is_culled(border_rect)
            {
                let _ = BorderStyleValue::Solid;
                push_item(
                    self.items,
                    PaintCommand::FillBorder {
                        border_rect,
                        padding_rect,
                        spec,
                    },
                    border_rect,
                    self.limits,
                )?;
            }
        }
        Ok(())
    }

    fn emit_text_fragment(
        &mut self,
        frag_id: FragmentId,
        parent_origin: Point,
        text: &str,
        baseline: f32,
    ) -> Result<(), HelixError> {
        if text.is_empty() {
            return Ok(());
        }
        let Some(frag) = self.frag_tree.get(frag_id) else {
            return Ok(());
        };
        let style = frag
            .box_id
            .and_then(|bid| self.box_tree.get(bid))
            .map(|b| &b.style);
        if let Some(st) = style {
            if st.inherited.visibility != VisibilityValue::Visible {
                return Ok(());
            }
        }
        let color = frag.color;
        if color.a == 0 {
            return Ok(());
        }
        let content_rect = offset_rect(frag.geometry.content_rect, parent_origin);
        if self.is_culled(content_rect) {
            return Ok(());
        }
        let (font_size, font_weight, font_family) = style.map_or_else(
            || (16.0_f32, 400_u16, vec![String::from("serif")]),
            |st| {
                (
                    st.inherited.font_size,
                    st.inherited.font_weight,
                    st.inherited.font_family.clone(),
                )
            },
        );
        self.stats.text_runs_painted += 1;
        push_item(
            self.items,
            PaintCommand::DrawText(TextPaintRun {
                origin: content_rect.origin,
                baseline,
                bounds: content_rect,
                text: text.to_owned(),
                color,
                font_size,
                font_weight,
                font_family,
            }),
            content_rect,
            self.limits,
        )
    }
}

fn offset_rect(r: Rect, origin: Point) -> Rect {
    Rect::new(
        r.origin.x + origin.x,
        r.origin.y + origin.y,
        r.size.width,
        r.size.height,
    )
}

fn push_item(
    items: &mut Vec<DisplayItem>,
    command: PaintCommand,
    bounds: Rect,
    limits: PaintLimits,
) -> Result<(), HelixError> {
    limits.check_display_items(items.len() + 1)?;
    items.push(DisplayItem { command, bounds });
    Ok(())
}
