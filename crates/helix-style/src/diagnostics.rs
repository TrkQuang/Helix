//! Telemetry counters emitted by [`crate::StyleResolver`].

/// Aggregate performance and memory-sharing metrics for a document style computation pass.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleStats {
    /// Total DOM elements styled.
    pub elements_styled: usize,
    /// Total candidate rules pulled from [`crate::RuleIndex`] buckets.
    pub candidate_rules_examined: usize,
    /// Candidate rules rejected in O(1) by [`crate::AncestorBloomFilter`].
    pub bloom_rejections: usize,
    /// Total selector rules that matched an element.
    pub rules_matched: usize,
    /// Elements that reused their parent's `Rc<InheritedStyle>` with zero allocation.
    pub inherited_style_shares: usize,
    /// Inline `style=""` attributes parsed.
    pub inline_styles_parsed: usize,
}
