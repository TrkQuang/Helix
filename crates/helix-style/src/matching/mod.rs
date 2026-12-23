//! Selectors Level 4 matching, Bloom filtering, rule indexing, and invalidation hints.

pub mod bloom;
pub mod index;
pub mod invalidation;
pub mod matcher;
pub mod state;

pub use bloom::AncestorBloomFilter;
pub use index::{IndexedSelector, RuleIndex};
pub use invalidation::{build_invalidation_index, InvalidationReason, InvalidationSet};
pub use matcher::{matches_complex_selector, matches_compound, matches_selector_list};
pub use state::{ElementState, ElementStateProvider, NoopStateProvider};

#[cfg(test)]
mod tests {
    use super::*;
    use helix_css::{Rule, Stylesheet};
    use helix_dom::{Document, NodeId};

    struct HoverProvider(NodeId);
    impl ElementStateProvider for HoverProvider {
        fn element_state(&self, node: NodeId) -> ElementState {
            if node == self.0 {
                ElementState::HOVER
            } else {
                ElementState::NONE
            }
        }
    }

    fn first_selector(css: &str) -> helix_css::SelectorList {
        let sheet = Stylesheet::parse(&format!("{css} {{}}"));
        let Rule::Qualified(q) = &sheet.rules[0] else {
            panic!("expected qualified rule");
        };
        q.selector_list.clone().expect("valid selector")
    }

    #[test]
    fn matches_combinators_attributes_and_structural_pseudos() {
        let doc = Document::parse_html(
            r#"<div id="root" class="shell"><section><h2>Title</h2><p class="lead hero" data-lang="en-US">Hello</p><p class="second">World</p><button disabled>X</button><input checked></section></div>"#,
        )
        .document;

        let p_lead = doc.get_elements_by_class_name(doc.root(), "lead")[0];
        let h2 = doc.get_elements_by_tag_name(doc.root(), "h2")[0];
        let p_second = doc.get_elements_by_class_name(doc.root(), "second")[0];

        assert!(matches_selector_list(
            &doc,
            p_lead,
            &first_selector("div#root > section > p.lead"),
            &NoopStateProvider,
            None
        ));
        assert!(matches_selector_list(
            &doc,
            p_lead,
            &first_selector("h2 + p[data-lang|=\"en\"]"),
            &NoopStateProvider,
            None
        ));
        assert!(matches_selector_list(
            &doc,
            p_second,
            &first_selector("h2 ~ p.second"),
            &NoopStateProvider,
            None
        ));
        assert!(matches_selector_list(
            &doc,
            p_second,
            &first_selector("p:nth-of-type(2)"),
            &NoopStateProvider,
            None
        ));
        assert!(matches_selector_list(
            &doc,
            p_second,
            &first_selector(":nth-child(2 of p)"),
            &NoopStateProvider,
            None
        ));
        assert!(matches_selector_list(
            &doc,
            h2,
            &first_selector(":first-child"),
            &NoopStateProvider,
            None
        ));
    }

    #[test]
    fn matches_logical_relational_and_interactive_pseudos() {
        let doc = Document::parse_html(
            r#"<section><h2>Title</h2><p class="lead">Hi</p><button disabled>X</button><input checked></section>"#,
        )
        .document;
        let section = doc.get_elements_by_tag_name(doc.root(), "section")[0];
        let p_lead = doc.get_elements_by_class_name(doc.root(), "lead")[0];
        let btn = doc.get_elements_by_tag_name(doc.root(), "button")[0];
        let input = doc.get_elements_by_tag_name(doc.root(), "input")[0];

        assert!(matches_selector_list(
            &doc,
            section,
            &first_selector("section:has(> h2)"),
            &NoopStateProvider,
            None
        ));
        assert!(!matches_selector_list(
            &doc,
            p_lead,
            &first_selector("p:not(.lead)"),
            &NoopStateProvider,
            None
        ));
        assert!(matches_selector_list(
            &doc,
            p_lead,
            &first_selector("p:is(.lead, .other)"),
            &NoopStateProvider,
            None
        ));
        assert!(matches_selector_list(
            &doc,
            p_lead,
            &first_selector("p:where(.lead)"),
            &NoopStateProvider,
            None
        ));
        assert!(matches_selector_list(
            &doc,
            input,
            &first_selector(":checked:enabled"),
            &NoopStateProvider,
            None
        ));
        assert!(matches_selector_list(
            &doc,
            btn,
            &first_selector("button:disabled"),
            &NoopStateProvider,
            None
        ));
        // Interactive pseudo-class never fakes state under NoopStateProvider
        assert!(!matches_selector_list(
            &doc,
            btn,
            &first_selector("button:hover"),
            &NoopStateProvider,
            None
        ));
        assert!(matches_selector_list(
            &doc,
            btn,
            &first_selector("button:hover"),
            &HoverProvider(btn),
            None
        ));
    }

    #[test]
    fn rule_index_and_bloom_filter_match_brute_force() {
        let doc = Document::parse_html(
            r#"<main class="wrap"><article id="a1"><p class="copy">Hi</p></article><aside><span>Side</span></aside></main>"#,
        )
        .document;
        let rules = [
            first_selector("main article#a1 p.copy"),
            first_selector("aside > span"),
            first_selector(".missing p"),
            first_selector("*"),
        ];
        let mut index = RuleIndex::new();
        for (i, sel_list) in rules.iter().enumerate() {
            index.insert(i, &sel_list.0[0]);
        }

        let p = doc.get_elements_by_class_name(doc.root(), "copy")[0];
        let mut bloom = AncestorBloomFilter::new();
        let ancestors: Vec<NodeId> = doc.ancestors(p).collect();
        for a in ancestors.iter().rev() {
            bloom.push_element(&doc, *a);
        }

        let mut candidates = Vec::new();
        let (_examined, rejected) =
            index.collect_candidates(&doc, p, Some(&bloom), &mut candidates);
        assert!(rejected >= 1, "expected bloom filter to reject .missing p");
        let indexed_matches: Vec<usize> = candidates
            .into_iter()
            .filter(|&i| {
                matches_selector_list(&doc, p, &rules[i], &NoopStateProvider, Some(&bloom))
            })
            .collect();
        let brute_matches: Vec<usize> = (0..rules.len())
            .filter(|&i| matches_selector_list(&doc, p, &rules[i], &NoopStateProvider, None))
            .collect();
        assert_eq!(indexed_matches, brute_matches);
    }
}
