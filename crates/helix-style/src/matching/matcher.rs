//! Right-to-left Selectors Level 4 matcher operating directly on `helix_dom::Document`.

use helix_css::{
    AnPlusB, AttrCaseSensitivity, AttrOp, AttributeSelector, Combinator, ComplexSelector,
    CompoundSelector, PseudoClass, RelativeSelector, SelectorList, SimpleSelector,
};
use helix_dom::{Document, NodeId, NodeKind};
use helix_html::Namespace;

use crate::matching::bloom::AncestorBloomFilter;
use crate::matching::state::{ElementState, ElementStateProvider};

/// Returns `true` if `elem` matches any selector in `list`.
pub fn matches_selector_list(
    doc: &Document,
    elem: NodeId,
    list: &SelectorList,
    state_provider: &dyn ElementStateProvider,
    bloom: Option<&AncestorBloomFilter>,
) -> bool {
    list.0
        .iter()
        .any(|sel| matches_complex_selector(doc, elem, sel, state_provider, bloom))
}

/// Returns `true` if `elem` matches `selector` using right-to-left evaluation.
pub fn matches_complex_selector(
    doc: &Document,
    elem: NodeId,
    selector: &ComplexSelector,
    state_provider: &dyn ElementStateProvider,
    _bloom: Option<&AncestorBloomFilter>,
) -> bool {
    if doc.element_name(elem).is_none() || selector.parts.is_empty() {
        return false;
    }
    let last_idx = selector.parts.len() - 1;
    if !matches_compound(doc, elem, &selector.parts[last_idx], state_provider) {
        return false;
    }
    match_ancestors_or_siblings(doc, elem, selector, last_idx, state_provider)
}

fn match_ancestors_or_siblings(
    doc: &Document,
    current: NodeId,
    selector: &ComplexSelector,
    part_idx: usize,
    state_provider: &dyn ElementStateProvider,
) -> bool {
    if part_idx == 0 {
        return true;
    }
    let comb = selector.combinators[part_idx - 1];
    let target = &selector.parts[part_idx - 1];
    match comb {
        Combinator::Descendant => {
            let mut anc = doc.parent_node(current);
            while let Some(node) = anc {
                if doc.element_name(node).is_some()
                    && matches_compound(doc, node, target, state_provider)
                    && match_ancestors_or_siblings(
                        doc,
                        node,
                        selector,
                        part_idx - 1,
                        state_provider,
                    )
                {
                    return true;
                }
                anc = doc.parent_node(node);
            }
            false
        }
        Combinator::Child => {
            let Some(parent) = doc.parent_node(current) else {
                return false;
            };
            doc.element_name(parent).is_some()
                && matches_compound(doc, parent, target, state_provider)
                && match_ancestors_or_siblings(doc, parent, selector, part_idx - 1, state_provider)
        }
        Combinator::NextSibling => {
            let Some(prev) = prev_element_sibling(doc, current) else {
                return false;
            };
            matches_compound(doc, prev, target, state_provider)
                && match_ancestors_or_siblings(doc, prev, selector, part_idx - 1, state_provider)
        }
        Combinator::SubsequentSibling => {
            let mut prev = prev_element_sibling(doc, current);
            while let Some(sib) = prev {
                if matches_compound(doc, sib, target, state_provider)
                    && match_ancestors_or_siblings(doc, sib, selector, part_idx - 1, state_provider)
                {
                    return true;
                }
                prev = prev_element_sibling(doc, sib);
            }
            false
        }
    }
}

/// Evaluates whether `elem` matches a single [`CompoundSelector`].
pub fn matches_compound(
    doc: &Document,
    elem: NodeId,
    compound: &CompoundSelector,
    state_provider: &dyn ElementStateProvider,
) -> bool {
    compound
        .simple
        .iter()
        .all(|s| matches_simple(doc, elem, s, state_provider))
}

fn matches_simple(
    doc: &Document,
    elem: NodeId,
    simple: &SimpleSelector,
    state_provider: &dyn ElementStateProvider,
) -> bool {
    match simple {
        SimpleSelector::Universal => doc.element_name(elem).is_some(),
        SimpleSelector::Type(expected) => doc.element_name(elem).is_some_and(|(ns, local)| {
            if ns == Namespace::Html {
                local.eq_ignore_ascii_case(expected)
            } else {
                local == expected
            }
        }),
        SimpleSelector::Id(expected) => doc.element_id(elem) == Some(expected.as_str()),
        SimpleSelector::Class(expected) => doc.has_class(elem, expected),
        SimpleSelector::Attribute(attr) => matches_attribute(doc, elem, attr),
        SimpleSelector::PseudoClass(pc) => matches_pseudo_class(doc, elem, pc, state_provider),
    }
}

fn matches_attribute(doc: &Document, elem: NodeId, attr: &AttributeSelector) -> bool {
    let Some(actual) = doc.get_attribute(elem, &attr.name) else {
        return false;
    };
    let (Some(op), Some(expected)) = (attr.op, attr.value.as_deref()) else {
        return true;
    };
    let ci = match attr.case_sensitivity {
        AttrCaseSensitivity::AsciiCaseInsensitive => true,
        AttrCaseSensitivity::CaseSensitive | AttrCaseSensitivity::Default => false,
    };
    let eq = |a: &str, b: &str| {
        if ci {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };
    match op {
        AttrOp::Exact => eq(actual, expected),
        AttrOp::Includes => {
            !expected.is_empty() && actual.split_ascii_whitespace().any(|tok| eq(tok, expected))
        }
        AttrOp::DashMatch => {
            eq(actual, expected)
                || (actual.len() > expected.len()
                    && actual.as_bytes().get(expected.len()) == Some(&b'-')
                    && eq(&actual[..expected.len()], expected))
        }
        AttrOp::Prefix => {
            !expected.is_empty()
                && actual
                    .get(..expected.len())
                    .is_some_and(|prefix| eq(prefix, expected))
        }
        AttrOp::Suffix => {
            !expected.is_empty()
                && actual
                    .len()
                    .checked_sub(expected.len())
                    .and_then(|start| actual.get(start..))
                    .is_some_and(|suffix| eq(suffix, expected))
        }
        AttrOp::Substring => {
            if expected.is_empty() {
                return false;
            }
            if ci {
                actual
                    .to_ascii_lowercase()
                    .contains(&expected.to_ascii_lowercase())
            } else {
                actual.contains(expected)
            }
        }
    }
}

fn matches_pseudo_class(
    doc: &Document,
    elem: NodeId,
    pc: &PseudoClass,
    state_provider: &dyn ElementStateProvider,
) -> bool {
    match pc {
        PseudoClass::Root => {
            doc.parent_node(elem) == Some(doc.root()) && doc.element_name(elem).is_some()
        }
        PseudoClass::Empty => is_empty_element(doc, elem),
        PseudoClass::FirstChild => {
            prev_element_sibling(doc, elem).is_none() && has_parent(doc, elem)
        }
        PseudoClass::LastChild => {
            next_element_sibling(doc, elem).is_none() && has_parent(doc, elem)
        }
        PseudoClass::OnlyChild => {
            has_parent(doc, elem)
                && prev_element_sibling(doc, elem).is_none()
                && next_element_sibling(doc, elem).is_none()
        }
        PseudoClass::NthChild {
            pattern,
            of_selector,
        } => matches_nth_child(
            doc,
            elem,
            *pattern,
            of_selector.as_ref(),
            false,
            state_provider,
        ),
        PseudoClass::NthLastChild {
            pattern,
            of_selector,
        } => matches_nth_child(
            doc,
            elem,
            *pattern,
            of_selector.as_ref(),
            true,
            state_provider,
        ),
        PseudoClass::NthOfType(pattern) => matches_nth_of_type(doc, elem, *pattern, false),
        PseudoClass::NthLastOfType(pattern) => matches_nth_of_type(doc, elem, *pattern, true),
        PseudoClass::Not(list) => !matches_selector_list(doc, elem, list, state_provider, None),
        PseudoClass::Is(list) | PseudoClass::Where(list) => {
            matches_selector_list(doc, elem, list, state_provider, None)
        }
        PseudoClass::Has(rels) => rels
            .iter()
            .any(|rel| matches_relative_selector(doc, elem, rel, state_provider)),
        PseudoClass::Hover => state_provider
            .element_state(elem)
            .contains(ElementState::HOVER),
        PseudoClass::Active => state_provider
            .element_state(elem)
            .contains(ElementState::ACTIVE),
        PseudoClass::Focus => state_provider
            .element_state(elem)
            .contains(ElementState::FOCUS),
        PseudoClass::Visited => {
            is_link_element(doc, elem)
                && state_provider
                    .element_state(elem)
                    .contains(ElementState::VISITED)
        }
        PseudoClass::Link => {
            is_link_element(doc, elem)
                && !state_provider
                    .element_state(elem)
                    .contains(ElementState::VISITED)
        }
        PseudoClass::Disabled => is_disabled_element(doc, elem),
        PseudoClass::Enabled => is_form_control(doc, elem) && !is_disabled_element(doc, elem),
        PseudoClass::Checked => is_checked_element(doc, elem),
    }
}

fn has_parent(doc: &Document, elem: NodeId) -> bool {
    doc.parent_node(elem).is_some()
}

fn is_empty_element(doc: &Document, elem: NodeId) -> bool {
    for child in doc.children(elem) {
        match doc.node(child).map(|n| &n.kind) {
            Some(NodeKind::Element(_)) => return false,
            Some(NodeKind::Text(t)) if !t.is_empty() => return false,
            _ => {}
        }
    }
    true
}

fn matches_nth_child(
    doc: &Document,
    elem: NodeId,
    pattern: AnPlusB,
    of_selector: Option<&SelectorList>,
    from_end: bool,
    state_provider: &dyn ElementStateProvider,
) -> bool {
    if !has_parent(doc, elem) {
        return false;
    }
    if let Some(filter) = of_selector {
        if !matches_selector_list(doc, elem, filter, state_provider, None) {
            return false;
        }
    }
    let mut index = 1_usize;
    let mut scan = if from_end {
        next_element_sibling(doc, elem)
    } else {
        prev_element_sibling(doc, elem)
    };
    while let Some(sib) = scan {
        let counted = match of_selector {
            Some(filter) => matches_selector_list(doc, sib, filter, state_provider, None),
            None => true,
        };
        if counted {
            index += 1;
        }
        scan = if from_end {
            next_element_sibling(doc, sib)
        } else {
            prev_element_sibling(doc, sib)
        };
    }
    pattern.matches(index)
}

fn matches_nth_of_type(doc: &Document, elem: NodeId, pattern: AnPlusB, from_end: bool) -> bool {
    let Some((elem_ns, elem_name)) = doc.element_name(elem) else {
        return false;
    };
    if !has_parent(doc, elem) {
        return false;
    }
    let mut index = 1_usize;
    let mut scan = if from_end {
        next_element_sibling(doc, elem)
    } else {
        prev_element_sibling(doc, elem)
    };
    while let Some(sib) = scan {
        if let Some((ns, name)) = doc.element_name(sib) {
            if ns == elem_ns && name == elem_name {
                index += 1;
            }
        }
        scan = if from_end {
            next_element_sibling(doc, sib)
        } else {
            prev_element_sibling(doc, sib)
        };
    }
    pattern.matches(index)
}

fn matches_relative_selector(
    doc: &Document,
    anchor: NodeId,
    rel: &RelativeSelector,
    state_provider: &dyn ElementStateProvider,
) -> bool {
    match rel.leading_combinator {
        Combinator::Descendant => {
            for desc in doc.descendants_preorder(anchor) {
                if doc.element_name(desc).is_some()
                    && matches_relative_from(doc, desc, anchor, rel, state_provider)
                {
                    return true;
                }
            }
            false
        }
        Combinator::Child => doc.children(anchor).any(|child| {
            doc.element_name(child).is_some()
                && matches_relative_from(doc, child, anchor, rel, state_provider)
        }),
        Combinator::NextSibling => next_element_sibling(doc, anchor)
            .is_some_and(|sib| matches_relative_from(doc, sib, anchor, rel, state_provider)),
        Combinator::SubsequentSibling => {
            let mut cur = next_element_sibling(doc, anchor);
            while let Some(sib) = cur {
                if matches_relative_from(doc, sib, anchor, rel, state_provider) {
                    return true;
                }
                cur = next_element_sibling(doc, sib);
            }
            false
        }
    }
}

/// Evaluates `rel.selector` left-to-right starting at `first_node` (already constrained by `anchor`).
fn matches_relative_from(
    doc: &Document,
    first_node: NodeId,
    _anchor: NodeId,
    rel: &RelativeSelector,
    state_provider: &dyn ElementStateProvider,
) -> bool {
    if rel.selector.parts.is_empty()
        || !matches_compound(doc, first_node, &rel.selector.parts[0], state_provider)
    {
        return false;
    }
    match_forward(doc, first_node, &rel.selector, 0, state_provider)
}

fn match_forward(
    doc: &Document,
    current: NodeId,
    selector: &ComplexSelector,
    part_idx: usize,
    state_provider: &dyn ElementStateProvider,
) -> bool {
    if part_idx + 1 >= selector.parts.len() {
        return true;
    }
    let comb = selector.combinators[part_idx];
    let target = &selector.parts[part_idx + 1];
    match comb {
        Combinator::Descendant => {
            for desc in doc.descendants_preorder(current) {
                if doc.element_name(desc).is_some()
                    && matches_compound(doc, desc, target, state_provider)
                    && match_forward(doc, desc, selector, part_idx + 1, state_provider)
                {
                    return true;
                }
            }
            false
        }
        Combinator::Child => doc.children(current).any(|child| {
            doc.element_name(child).is_some()
                && matches_compound(doc, child, target, state_provider)
                && match_forward(doc, child, selector, part_idx + 1, state_provider)
        }),
        Combinator::NextSibling => next_element_sibling(doc, current).is_some_and(|sib| {
            matches_compound(doc, sib, target, state_provider)
                && match_forward(doc, sib, selector, part_idx + 1, state_provider)
        }),
        Combinator::SubsequentSibling => {
            let mut cur = next_element_sibling(doc, current);
            while let Some(sib) = cur {
                if matches_compound(doc, sib, target, state_provider)
                    && match_forward(doc, sib, selector, part_idx + 1, state_provider)
                {
                    return true;
                }
                cur = next_element_sibling(doc, sib);
            }
            false
        }
    }
}

fn prev_element_sibling(doc: &Document, node: NodeId) -> Option<NodeId> {
    let mut cur = doc.previous_sibling(node);
    while let Some(sib) = cur {
        if doc.element_name(sib).is_some() {
            return Some(sib);
        }
        cur = doc.previous_sibling(sib);
    }
    None
}

fn next_element_sibling(doc: &Document, node: NodeId) -> Option<NodeId> {
    let mut cur = doc.next_sibling(node);
    while let Some(sib) = cur {
        if doc.element_name(sib).is_some() {
            return Some(sib);
        }
        cur = doc.next_sibling(sib);
    }
    None
}

fn is_link_element(doc: &Document, elem: NodeId) -> bool {
    matches!(
        doc.element_name(elem),
        Some((Namespace::Html, "a" | "area"))
    ) && doc.has_attribute(elem, "href")
}

fn is_form_control(doc: &Document, elem: NodeId) -> bool {
    matches!(
        doc.element_name(elem),
        Some((
            Namespace::Html,
            "button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset"
        ))
    )
}

fn is_disabled_element(doc: &Document, elem: NodeId) -> bool {
    is_form_control(doc, elem) && doc.has_attribute(elem, "disabled")
}

fn is_checked_element(doc: &Document, elem: NodeId) -> bool {
    match doc.element_name(elem) {
        Some((Namespace::Html, "input")) => doc.has_attribute(elem, "checked"),
        Some((Namespace::Html, "option")) => doc.has_attribute(elem, "selected"),
        _ => false,
    }
}
