//! Interactive element state hooks (never fabricates unimplemented browser state).

use helix_dom::NodeId;

/// Bitflags representing dynamic interaction states supplied by an embedding shell.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ElementState(u16);

impl ElementState {
    /// No active interaction flags.
    pub const NONE: Self = Self(0);
    /// Pointer hover state (`:hover`).
    pub const HOVER: Self = Self(1 << 0);
    /// Active pointer/key activation (`:active`).
    pub const ACTIVE: Self = Self(1 << 1);
    /// Keyboard/input focus (`:focus`).
    pub const FOCUS: Self = Self(1 << 2);
    /// Visited hyperlink state (`:visited`).
    pub const VISITED: Self = Self(1 << 3);

    /// Returns a state bitset with `other` enabled.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns `true` if all flags in `other` are set.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }
}

/// Provides live interaction states for DOM elements during selector matching.
pub trait ElementStateProvider {
    /// Returns the interaction state flags for `node`.
    fn element_state(&self, node: NodeId) -> ElementState;
}

/// Default provider reporting no interactive states (honest headless behavior).
#[derive(Copy, Clone, Debug, Default)]
pub struct NoopStateProvider;

impl ElementStateProvider for NoopStateProvider {
    fn element_state(&self, _node: NodeId) -> ElementState {
        ElementState::NONE
    }
}
