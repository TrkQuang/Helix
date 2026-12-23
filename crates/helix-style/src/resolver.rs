//! Document-level CSS style resolver integrating `helix-css` with `helix-dom`.

use std::collections::HashMap;

use helix_core::{DiagnosticSink, HelixError};
use helix_css::{
    parse_declaration_list, AtRuleBlock, AtRuleKind, ComplexSelector, CssLimits, CssWideKeyword,
    Declaration, PropertyRegistry, Rule, Stylesheet,
};
use helix_dom::{Document, DocumentId, NodeId};
use helix_html::Namespace;

use crate::cascade::{
    CascadeOrigin, CascadePriority, CascadedDeclarations, CustomCascadeValue, Importance, LayerId,
    LayerRegistry,
};
use crate::computed::{ComputedStyle, Viewport};
use crate::diagnostics::StyleStats;
use crate::inheritance::compute_style_with_root_flag;
use crate::matching::{
    matches_complex_selector, AncestorBloomFilter, ElementStateProvider, NoopStateProvider,
    RuleIndex,
};
use crate::ua::html_ua_stylesheet;

/// Result of computing styles for a single [`Document`].
#[derive(Debug)]
pub struct ComputedStyleMap {
    document_id: DocumentId,
    styles: HashMap<NodeId, ComputedStyle>,
    /// Bounded diagnostics gathered from `<style>` elements and inline `style=""` attributes.
    pub diagnostics: DiagnosticSink,
    /// Style computation metrics.
    pub stats: StyleStats,
}

impl ComputedStyleMap {
    /// Looks up the computed style for `node` inside `doc`.
    ///
    /// Returns `None` if `doc.id()` does not match the document this map was computed for
    /// (preventing cross-document [`NodeId`] leakage).
    pub fn get(&self, doc: &Document, node: NodeId) -> Option<&ComputedStyle> {
        if doc.id() != self.document_id {
            return None;
        }
        self.styles.get(&node)
    }

    /// Looks up a computed style directly by [`NodeId`].
    ///
    /// Caller must ensure `node` belongs to the same [`Document`] passed to
    /// [`StyleResolver::compute_document`].
    pub fn get_unchecked_node_id(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.styles.get(&node)
    }

    /// Returns the logical [`DocumentId`] that owns every [`NodeId`] key in this map.
    pub const fn document_id(&self) -> DocumentId {
        self.document_id
    }

    /// Returns the number of styled elements stored.
    pub fn len(&self) -> usize {
        self.styles.len()
    }

    /// Returns `true` if no elements were styled.
    pub fn is_empty(&self) -> bool {
        self.styles.is_empty()
    }
}

enum WalkFrame {
    Enter {
        node: NodeId,
        parent_style: Box<ComputedStyle>,
        depth: usize,
        is_root_elem: bool,
    },
    Exit {
        node: NodeId,
    },
}

struct PreparedRule {
    origin: CascadeOrigin,
    layer: LayerId,
    selector: ComplexSelector,
    declarations: Vec<Declaration>,
    source_order_base: u32,
}

/// High-level style resolution engine turning stylesheets + a [`Document`] into a [`ComputedStyleMap`].
#[derive(Debug)]
pub struct StyleResolver {
    stylesheets: Vec<(CascadeOrigin, Stylesheet)>,
    viewport: Viewport,
    limits: CssLimits,
    max_dom_depth: usize,
    use_bloom_filter: bool,
}

impl Default for StyleResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl StyleResolver {
    /// Creates a resolver preloaded with the default HTML User-Agent stylesheet.
    pub fn new() -> Self {
        let mut r = Self::without_ua_stylesheet();
        r.stylesheets
            .push((CascadeOrigin::UserAgent, html_ua_stylesheet()));
        r
    }

    /// Creates a resolver with no User-Agent stylesheet (useful for isolated unit tests).
    pub fn without_ua_stylesheet() -> Self {
        Self {
            stylesheets: Vec::new(),
            viewport: Viewport::default(),
            limits: CssLimits::default(),
            max_dom_depth: 512,
            use_bloom_filter: true,
        }
    }

    /// Attaches a stylesheet at the given [`CascadeOrigin`].
    #[must_use]
    pub fn with_stylesheet(mut self, origin: CascadeOrigin, stylesheet: Stylesheet) -> Self {
        self.stylesheets.push((origin, stylesheet));
        self
    }

    /// Attaches an author-origin stylesheet.
    #[must_use]
    pub fn with_author_stylesheet(self, stylesheet: Stylesheet) -> Self {
        self.with_stylesheet(CascadeOrigin::Author, stylesheet)
    }

    /// Configures viewport dimensions for `vw`/`vh`/`vmin`/`vmax` resolution.
    #[must_use]
    pub fn with_viewport(mut self, viewport: Viewport) -> Self {
        self.viewport = viewport;
        self
    }

    /// Configures defensive CSS parsing limits for `<style>` and inline `style=""` attributes.
    #[must_use]
    pub fn with_limits(mut self, limits: CssLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Configures maximum DOM depth traversed during style resolution.
    #[must_use]
    pub fn with_max_dom_depth(mut self, max_dom_depth: usize) -> Self {
        self.max_dom_depth = max_dom_depth;
        self
    }

    /// Enables or disables the counting ancestor Bloom filter during selector matching.
    #[must_use]
    pub fn with_bloom_filter(mut self, enabled: bool) -> Self {
        self.use_bloom_filter = enabled;
        self
    }

    /// Computes styles for all connected elements in `document` using [`NoopStateProvider`].
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] if the document exceeds `max_dom_depth`.
    pub fn compute_document(&self, document: &Document) -> Result<ComputedStyleMap, HelixError> {
        self.compute_document_with_state(document, &NoopStateProvider)
    }

    /// Computes styles for all connected elements in `document` with custom interaction state.
    ///
    /// # Errors
    ///
    /// Returns [`HelixError::LimitExceeded`] if the document exceeds `max_dom_depth`.
    #[allow(clippy::too_many_lines)]
    pub fn compute_document_with_state(
        &self,
        document: &Document,
        state_provider: &dyn ElementStateProvider,
    ) -> Result<ComputedStyleMap, HelixError> {
        let mut diagnostics = DiagnosticSink::new(self.limits.max_diagnostics);
        let mut layers = LayerRegistry::new();
        let mut prepared = Vec::new();
        let mut rule_index = RuleIndex::new();
        let mut order_counter = 0_u32;

        // 1. Flatten attached stylesheets (UA, User, Author).
        for (origin, sheet) in &self.stylesheets {
            diagnostics.merge_from(&sheet.diagnostics);
            collect_rules(
                &sheet.rules,
                *origin,
                LayerId::UNLAYERED,
                &mut layers,
                &mut prepared,
                &mut rule_index,
                &mut order_counter,
            );
        }

        // 2. Collect connected HTML `<style>` elements in document order (skips inert `<template>.content`).
        let mut doc_style_sheets = Vec::new();
        for node_id in document.descendants_preorder(document.root()) {
            if matches!(
                document.element_name(node_id),
                Some((Namespace::Html, "style"))
            ) {
                let css_text = document.text_content(node_id);
                if !css_text.trim().is_empty() {
                    let parsed = Stylesheet::parse_with_limits(&css_text, self.limits);
                    diagnostics.merge_from(&parsed.diagnostics);
                    doc_style_sheets.push(parsed);
                }
            }
        }
        for sheet in &doc_style_sheets {
            collect_rules(
                &sheet.rules,
                CascadeOrigin::Author,
                LayerId::UNLAYERED,
                &mut layers,
                &mut prepared,
                &mut rule_index,
                &mut order_counter,
            );
        }

        // 3. Explicit stack top-down traversal (no Rust recursion -> safe on deep DOM trees).
        let mut styles: HashMap<NodeId, ComputedStyle> = HashMap::new();
        let mut stats = StyleStats::default();
        let mut bloom = AncestorBloomFilter::new();
        let mut candidates = Vec::new();
        let root_initial = ComputedStyle::initial();
        let mut root_font_px = 16.0_f32;

        let Some(doc_elem) = document.document_element() else {
            return Ok(ComputedStyleMap {
                document_id: document.id(),
                styles,
                diagnostics,
                stats,
            });
        };

        let mut stack = vec![WalkFrame::Enter {
            node: doc_elem,
            parent_style: Box::new(root_initial),
            depth: 1,
            is_root_elem: true,
        }];

        while let Some(frame) = stack.pop() {
            match frame {
                WalkFrame::Exit { node } => {
                    if self.use_bloom_filter {
                        bloom.pop_element(document, node);
                    }
                }
                WalkFrame::Enter {
                    node,
                    parent_style,
                    depth,
                    is_root_elem,
                } => {
                    if depth > self.max_dom_depth {
                        return Err(HelixError::LimitExceeded {
                            resource: "dom_depth",
                            actual: depth,
                            limit: self.max_dom_depth,
                        });
                    }
                    if document.element_name(node).is_none() {
                        continue;
                    }

                    let bloom_ref = self.use_bloom_filter.then_some(&bloom);
                    let (examined, rejected) =
                        rule_index.collect_candidates(document, node, bloom_ref, &mut candidates);
                    stats.candidate_rules_examined += examined;
                    stats.bloom_rejections += rejected;

                    let mut cascaded = CascadedDeclarations::new();
                    for &rule_idx in &candidates {
                        let rule = &prepared[rule_idx];
                        if matches_complex_selector(
                            document,
                            node,
                            &rule.selector,
                            state_provider,
                            bloom_ref,
                        ) {
                            stats.rules_matched += 1;
                            let spec = rule.selector.specificity();
                            push_declarations(
                                &mut cascaded,
                                &rule.declarations,
                                rule.origin,
                                false,
                                rule.layer,
                                spec,
                                rule.source_order_base,
                            );
                        }
                    }

                    if let Some(inline_attr) = document.get_attribute(node, "style") {
                        stats.inline_styles_parsed += 1;
                        let inline_parsed = parse_declaration_list(inline_attr, self.limits);
                        diagnostics.merge_from(&inline_parsed.diagnostics);
                        push_declarations(
                            &mut cascaded,
                            &inline_parsed.declarations,
                            CascadeOrigin::Author,
                            true,
                            LayerId::UNLAYERED,
                            helix_css::Specificity::ZERO,
                            order_counter,
                        );
                        order_counter = order_counter
                            .saturating_add(inline_parsed.declarations.len() as u32 + 1);
                    }

                    let (computed, shared) = compute_style_with_root_flag(
                        &parent_style,
                        root_font_px,
                        self.viewport,
                        &cascaded,
                        is_root_elem,
                    );
                    if is_root_elem {
                        root_font_px = computed.font_size();
                    }
                    stats.elements_styled += 1;
                    if shared {
                        stats.inherited_style_shares += 1;
                    }

                    if self.use_bloom_filter {
                        bloom.push_element(document, node);
                        stack.push(WalkFrame::Exit { node });
                    }
                    // Push children in reverse so first child is processed first.
                    let children: Vec<NodeId> = document
                        .children_rev(node)
                        .filter(|&c| document.element_name(c).is_some())
                        .collect();
                    for child in children {
                        stack.push(WalkFrame::Enter {
                            node: child,
                            parent_style: Box::new(computed.clone()),
                            depth: depth + 1,
                            is_root_elem: false,
                        });
                    }
                    styles.insert(node, computed);
                }
            }
        }

        Ok(ComputedStyleMap {
            document_id: document.id(),
            styles,
            diagnostics,
            stats,
        })
    }
}

fn collect_rules(
    rules: &[Rule],
    origin: CascadeOrigin,
    current_layer: LayerId,
    layers: &mut LayerRegistry,
    prepared: &mut Vec<PreparedRule>,
    index: &mut RuleIndex,
    order_counter: &mut u32,
) {
    for rule in rules {
        match rule {
            Rule::Qualified(q) => {
                let Some(ref sel_list) = q.selector_list else {
                    continue;
                };
                for complex in &sel_list.0 {
                    let rule_idx = prepared.len();
                    let base = *order_counter;
                    *order_counter = order_counter.saturating_add(q.declarations.len() as u32 + 1);
                    prepared.push(PreparedRule {
                        origin,
                        layer: current_layer,
                        selector: complex.clone(),
                        declarations: q.declarations.clone(),
                        source_order_base: base,
                    });
                    index.insert(rule_idx, complex);
                }
            }
            Rule::At(at) if at.kind == AtRuleKind::Layer => {
                let names = at.layer_names();
                match &at.block {
                    None => {
                        for name in names {
                            layers.register(&name);
                        }
                    }
                    Some(AtRuleBlock::Rules(nested)) => {
                        let layer_id = if let Some(first_name) = names.first() {
                            layers.register(first_name)
                        } else {
                            layers.register_anonymous()
                        };
                        collect_rules(
                            nested,
                            origin,
                            layer_id,
                            layers,
                            prepared,
                            index,
                            order_counter,
                        );
                    }
                    Some(AtRuleBlock::Declarations(_) | AtRuleBlock::Raw(_)) => {}
                }
            }
            // Other at-rules (@media, @supports, @container, @font-face, @keyframes, etc.)
            // are preserved in the parsed Stylesheet AST but not conditionally evaluated in Phase 4.
            Rule::At(_) => {}
        }
    }
}

fn push_declarations(
    cascaded: &mut CascadedDeclarations,
    declarations: &[Declaration],
    origin: CascadeOrigin,
    is_inline: bool,
    layer: LayerId,
    specificity: helix_css::Specificity,
    order_base: u32,
) {
    for (i, decl) in declarations.iter().enumerate() {
        let priority = CascadePriority {
            origin,
            importance: if decl.important {
                Importance::Important
            } else {
                Importance::Normal
            },
            is_inline,
            layer,
            specificity,
            source_order: order_base.saturating_add(i as u32),
        };
        if decl.is_custom_property {
            let val = CssWideKeyword::parse(&decl.value).map_or_else(
                || CustomCascadeValue::Tokens(decl.value.clone()),
                CustomCascadeValue::Wide,
            );
            cascaded.insert_custom_property(decl.name.clone(), priority, val);
        } else if let Some(expanded) = PropertyRegistry::parse_and_expand(&decl.name, &decl.value) {
            for e in expanded {
                cascaded.insert_property(e.id, priority, e.value);
            }
        }
    }
}
