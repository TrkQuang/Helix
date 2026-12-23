//! Arena-backed Box Tree node types using intrusive doubly-linked sibling pointers.

use helix_core::Index;
use helix_dom::NodeId;
use helix_style::ComputedStyle;

/// Generational handle referencing a [`LayoutBox`] in a [`crate::BoxTree`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BoxId(pub Index);

/// CSS formatting context established by a [`LayoutBox`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FormattingContextKind {
    /// Block Formatting Context (CSS 2.2 §9.4.1).
    Block,
    /// Inline Formatting Context (CSS 2.2 §9.4.2).
    Inline,
    /// Flex Formatting Context (CSS Flexbox Level 1 §3).
    Flex,
    /// Non-container leaf (e.g. text run).
    None,
}

/// Classification of a node in the Box Tree (independent of raw HTML tag names).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoxKind {
    /// Block-level box container.
    BlockContainer,
    /// Inline-level non-replaced box (`display: inline`).
    InlineBox,
    /// Inline-level block container (`display: inline-block`).
    InlineBlock,
    /// Flex container (`display: flex` or `display: inline-flex`).
    FlexContainer,
    /// Leaf text run belonging to an inline formatting context.
    TextRun(String),
    /// Compiler-synthesized anonymous block box wrapping consecutive inline siblings.
    AnonymousBlock,
    /// Compiler-synthesized anonymous inline box / flex item wrapper.
    AnonymousInline,
}

/// A node in the [`crate::BoxTree`] with intrusive sibling pointers (zero child `Vec`).
#[derive(Clone, Debug)]
pub struct LayoutBox {
    /// Originating DOM node (`None` for anonymous boxes).
    pub dom_node: Option<NodeId>,
    /// Layout box kind.
    pub kind: BoxKind,
    /// Formatting context established or participated in by this box.
    pub formatting_context: FormattingContextKind,
    /// Computed style (`Rc<InheritedStyle>` is shared directly from `helix-style`).
    pub style: ComputedStyle,
    /// Whether this box is out-of-flow (`position: absolute` or `position: fixed`).
    pub is_out_of_flow: bool,
    /// Parent box handle.
    pub parent: Option<BoxId>,
    /// First child box handle.
    pub first_child: Option<BoxId>,
    /// Last child box handle.
    pub last_child: Option<BoxId>,
    /// Previous sibling box handle.
    pub prev_sibling: Option<BoxId>,
    /// Next sibling box handle.
    pub next_sibling: Option<BoxId>,
}

impl LayoutBox {
    pub(crate) fn new(
        dom_node: Option<NodeId>,
        kind: BoxKind,
        formatting_context: FormattingContextKind,
        style: ComputedStyle,
        is_out_of_flow: bool,
    ) -> Self {
        Self {
            dom_node,
            kind,
            formatting_context,
            style,
            is_out_of_flow,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
        }
    }

    /// Returns `true` if this box participates as a block-level box in normal flow.
    pub const fn is_block_level(&self) -> bool {
        matches!(
            self.kind,
            BoxKind::BlockContainer | BoxKind::FlexContainer | BoxKind::AnonymousBlock
        )
    }

    /// Returns `true` if this box establishes an independent Block Formatting Context.
    pub fn establishes_bfc(&self) -> bool {
        self.parent.is_none()
            || self.is_out_of_flow
            || matches!(self.kind, BoxKind::FlexContainer | BoxKind::InlineBlock)
            || !matches!(
                self.style.reset.overflow_x,
                helix_css::OverflowValue::Visible
            )
            || !matches!(
                self.style.reset.overflow_y,
                helix_css::OverflowValue::Visible
            )
    }
}
