//! Paint-order hit testing matching CSS 2.2 Appendix E stacking order and rounded/rect clips.

use std::collections::HashMap;

use helix_core::{Point, Rect};
use helix_css::{OverflowValue, VisibilityValue};
use helix_dom::{Document, NodeId};
use helix_html::Namespace;
use helix_layout::{BoxTree, FragmentId, FragmentKind, FragmentTree};
use helix_paint::{
    build_stacking_tree_with_scrolls, rounded_rect_sdf, ClipRegion, PaintLimits, PaintRef,
    StackingContext,
};

/// Result of hit testing a document-space point against painted fragments.
#[derive(Clone, Debug, PartialEq)]
pub struct HitTestResult {
    /// Top-most visible fragment hit.
    pub fragment_id: FragmentId,
    /// Originating DOM node (if non-anonymous).
    pub node_id: Option<NodeId>,
    /// Nearest enclosing `<a href="...">` node and raw `href` value, if any.
    pub link_href: Option<(NodeId, String)>,
    /// Nearest enclosing scrollable fragment & DOM node (`overflow: scroll|auto`).
    pub scrollable_ancestor: Option<(NodeId, FragmentId)>,
    /// True if the hit fragment is a text run.
    pub is_text: bool,
}

/// Hit tests `point` (in root document CSS coordinates) in **reverse** paint order.
///
/// Honors `z-index` stacking contexts, rectangular and rounded `overflow` clips,
/// per-fragment scroll offsets, and `visibility: hidden`.
pub fn hit_test_document<S: std::hash::BuildHasher>(
    doc: &Document,
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    scroll_offsets: &HashMap<FragmentId, Point, S>,
    point: Point,
    limits: PaintLimits,
) -> Option<HitTestResult> {
    let root_ctx =
        build_stacking_tree_with_scrolls(box_tree, frag_tree, limits, scroll_offsets).ok()??;
    let frag_hit = hit_stacking_context(&root_ctx, box_tree, frag_tree, scroll_offsets, point)?;
    let node_id = frag_tree
        .get(frag_hit)
        .and_then(|f| f.dom_node)
        .or_else(|| find_nearest_dom_node(frag_tree, frag_hit));
    let is_text = frag_tree
        .get(frag_hit)
        .is_some_and(|f| matches!(f.kind, FragmentKind::Text { .. }));
    let link_href = node_id.and_then(|n| find_enclosing_link(doc, n));
    let scrollable_ancestor = find_scrollable_ancestor(box_tree, frag_tree, frag_hit);

    Some(HitTestResult {
        fragment_id: frag_hit,
        node_id,
        link_href,
        scrollable_ancestor,
        is_text,
    })
}

fn hit_stacking_context<S: std::hash::BuildHasher>(
    ctx: &StackingContext,
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    scroll_offsets: &HashMap<FragmentId, Point, S>,
    point: Point,
) -> Option<FragmentId> {
    if !clips_contain(&ctx.root.inherited_clips, point) {
        return None;
    }
    // Check own overflow clip for descendants while allowing own box hit outside children.
    let own_clip = frag_tree.get(ctx.root.frag_id).and_then(|f| {
        f.clip_rect.map(|c| {
            let abs = Rect::new(
                c.origin.x + ctx.root.parent_origin.x,
                c.origin.y + ctx.root.parent_origin.y,
                c.size.width,
                c.size.height,
            );
            ClipRegion {
                rect: abs,
                radii: helix_paint::BorderRadii::ZERO,
            }
        })
    });
    let inside_own_clip = own_clip.is_none_or(|c| clip_contains(c, point));

    if inside_own_clip {
        // Reverse Phase 7: non-negative child stacking contexts.
        for child_ctx in ctx.non_negative_contexts.iter().rev() {
            if let Some(hit) =
                hit_stacking_context(child_ctx, box_tree, frag_tree, scroll_offsets, point)
            {
                return Some(hit);
            }
        }
        // Reverse Phase 6: positioned auto descendants.
        for pos in ctx.positioned_auto.iter().rev() {
            if !clips_contain(&pos.inherited_clips, point) {
                continue;
            }
            if let Some(hit) = hit_positioned_subtree(
                pos.frag_id,
                pos.parent_origin,
                box_tree,
                frag_tree,
                scroll_offsets,
                point,
            ) {
                return Some(hit);
            }
        }
        // Reverse Phase 5: inline descendants (text runs & inline blocks).
        for inl in ctx.inlines.iter().rev() {
            if let Some(hit) = hit_ref(inl, box_tree, frag_tree, point) {
                return Some(hit);
            }
        }
        // Reverse Phase 4: floats.
        for fl in ctx.floats.iter().rev() {
            if let Some(hit) = hit_ref(fl, box_tree, frag_tree, point) {
                return Some(hit);
            }
        }
        // Reverse Phase 3: in-flow block descendants.
        for blk in ctx.blocks.iter().rev() {
            if let Some(hit) = hit_ref(blk, box_tree, frag_tree, point) {
                return Some(hit);
            }
        }
        // Reverse Phase 2: negative z-index stacking contexts.
        for neg_ctx in ctx.negative_contexts.iter().rev() {
            if let Some(hit) =
                hit_stacking_context(neg_ctx, box_tree, frag_tree, scroll_offsets, point)
            {
                return Some(hit);
            }
        }
    }

    // Phase 1: own background/border box.
    hit_ref(&ctx.root, box_tree, frag_tree, point)
}

fn hit_positioned_subtree<S: std::hash::BuildHasher>(
    frag_id: FragmentId,
    parent_origin: Point,
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    scroll_offsets: &HashMap<FragmentId, Point, S>,
    point: Point,
) -> Option<FragmentId> {
    let frag = frag_tree.get(frag_id)?;
    let scroll = scroll_offsets.get(&frag_id).copied().unwrap_or(Point::ZERO);
    let child_origin = Point::new(
        parent_origin.x + frag.geometry.content_rect.origin.x - scroll.x,
        parent_origin.y + frag.geometry.content_rect.origin.y - scroll.y,
    );
    let own_clip_ok = frag.clip_rect.is_none_or(|c| {
        let abs = Rect::new(
            c.origin.x + parent_origin.x,
            c.origin.y + parent_origin.y,
            c.size.width,
            c.size.height,
        );
        abs.contains(point)
    });
    if own_clip_ok {
        let children: Vec<FragmentId> = frag_tree.children(frag_id).collect();
        for cid in children.into_iter().rev() {
            if let Some(hit) = hit_positioned_subtree(
                cid,
                child_origin,
                box_tree,
                frag_tree,
                scroll_offsets,
                point,
            ) {
                return Some(hit);
            }
        }
    }
    if fragment_is_visible(box_tree, frag_tree, frag_id) {
        let r = offset_rect(frag.geometry.border_rect(), parent_origin);
        if r.contains(point) {
            return Some(frag_id);
        }
    }
    None
}

fn hit_ref(
    r: &PaintRef,
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    point: Point,
) -> Option<FragmentId> {
    if !clips_contain(&r.inherited_clips, point) {
        return None;
    }
    let frag = frag_tree.get(r.frag_id)?;
    if matches!(frag.kind, FragmentKind::Line | FragmentKind::Anonymous) {
        return None;
    }
    if !fragment_is_visible(box_tree, frag_tree, r.frag_id) {
        return None;
    }
    let bounds = if matches!(frag.kind, FragmentKind::Text { .. }) {
        offset_rect(frag.geometry.content_rect, r.parent_origin)
    } else {
        offset_rect(frag.geometry.border_rect(), r.parent_origin)
    };
    bounds.contains(point).then_some(r.frag_id)
}

fn fragment_is_visible(box_tree: &BoxTree, frag_tree: &FragmentTree, fid: FragmentId) -> bool {
    let Some(frag) = frag_tree.get(fid) else {
        return false;
    };
    frag.box_id
        .and_then(|bid| box_tree.get(bid))
        .is_none_or(|b| b.style.inherited.visibility == VisibilityValue::Visible)
}

fn clips_contain(clips: &[ClipRegion], p: Point) -> bool {
    clips.iter().all(|c| clip_contains(*c, p))
}

fn clip_contains(c: ClipRegion, p: Point) -> bool {
    if !c.rect.contains(p) {
        return false;
    }
    if c.radii.is_zero() {
        return true;
    }
    let norm = c.radii.normalized(c.rect.size.width, c.rect.size.height);
    let sdf = rounded_rect_sdf(p.x, p.y, c.rect, norm);
    sdf <= 0.0
}

fn offset_rect(r: Rect, origin: Point) -> Rect {
    Rect::new(
        r.origin.x + origin.x,
        r.origin.y + origin.y,
        r.size.width,
        r.size.height,
    )
}

fn find_nearest_dom_node(frag_tree: &FragmentTree, start: FragmentId) -> Option<NodeId> {
    let mut cur = Some(start);
    while let Some(fid) = cur {
        let f = frag_tree.get(fid)?;
        if let Some(n) = f.dom_node {
            return Some(n);
        }
        cur = f.parent;
    }
    None
}

fn find_enclosing_link(doc: &Document, start: NodeId) -> Option<(NodeId, String)> {
    let mut cur = Some(start);
    while let Some(nid) = cur {
        if matches!(doc.element_name(nid), Some((Namespace::Html, "a"))) {
            if let Some(href) = doc.get_attribute(nid, "href") {
                return Some((nid, href.to_owned()));
            }
        }
        cur = doc.parent_node(nid);
    }
    None
}

fn find_scrollable_ancestor(
    box_tree: &BoxTree,
    frag_tree: &FragmentTree,
    start: FragmentId,
) -> Option<(NodeId, FragmentId)> {
    let mut cur = Some(start);
    while let Some(fid) = cur {
        let f = frag_tree.get(fid)?;
        if let (Some(bid), Some(dom_id)) = (f.box_id, f.dom_node) {
            if let Some(b) = box_tree.get(bid) {
                let scrollable = matches!(
                    b.style.reset.overflow_x,
                    OverflowValue::Scroll | OverflowValue::Auto
                ) || matches!(
                    b.style.reset.overflow_y,
                    OverflowValue::Scroll | OverflowValue::Auto
                );
                if scrollable {
                    let pad = f.geometry.padding_rect();
                    let ov = f.scrollable_overflow;
                    if ov.bottom() > pad.bottom() + 0.5 || ov.right() > pad.right() + 0.5 {
                        return Some((dom_id, fid));
                    }
                }
            }
        }
        cur = f.parent;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use helix_css::Stylesheet;
    use helix_layout::LayoutEngine;
    use helix_style::{StyleResolver, Viewport};

    fn layout(html: &str, css: &str) -> (Document, helix_layout::LayoutOutput) {
        let doc = Document::parse_html(html).document;
        let styles = StyleResolver::new()
            .with_author_stylesheet(Stylesheet::parse(css))
            .with_viewport(Viewport {
                width: 300.0,
                height: 200.0,
            })
            .compute_document(&doc)
            .unwrap();
        let out = LayoutEngine::new(Viewport {
            width: 300.0,
            height: 200.0,
        })
        .layout_document(&doc, &styles)
        .unwrap();
        (doc, out)
    }

    #[test]
    fn respects_z_index_clip_and_link_targets() {
        let (doc, lo) = layout(
            r#"<div id="low"><a id="lnk" href="/next">Link</a></div><div id="high"></div><div id="clip"><div id="out"></div></div>"#,
            "body{margin:0}#low{position:relative;z-index:1;width:100px;height:40px}#lnk{display:block;width:100px;height:40px}#high{position:absolute;top:0;left:0;z-index:5;width:50px;height:40px}#clip{position:relative;width:40px;height:40px;overflow:hidden}#out{position:absolute;left:80px;top:0;width:30px;height:30px}",
        );
        let high = doc.get_element_by_id(doc.root(), "high").unwrap();
        let hit_high = hit_test_document(
            &doc,
            &lo.box_tree,
            &lo.fragment_tree,
            &HashMap::new(),
            Point::new(20.0, 20.0),
            PaintLimits::default(),
        )
        .unwrap();
        assert_eq!(hit_high.node_id, Some(high));

        // Right side of #low is uncovered -> resolves enclosing <a href="/next">.
        let hit_link = hit_test_document(
            &doc,
            &lo.box_tree,
            &lo.fragment_tree,
            &HashMap::new(),
            Point::new(70.0, 20.0),
            PaintLimits::default(),
        )
        .unwrap();
        assert_eq!(
            hit_link.link_href.as_ref().map(|(_, h)| h.as_str()),
            Some("/next")
        );

        // #out is clipped outside #clip, so hitting (90, 50) must NOT hit #out.
        let out_id = doc.get_element_by_id(doc.root(), "out").unwrap();
        let hit_clipped = hit_test_document(
            &doc,
            &lo.box_tree,
            &lo.fragment_tree,
            &HashMap::new(),
            Point::new(90.0, 50.0),
            PaintLimits::default(),
        );
        assert_ne!(hit_clipped.and_then(|h| h.node_id), Some(out_id));
    }
}
