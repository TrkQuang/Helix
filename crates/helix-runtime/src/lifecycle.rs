//! Document navigation identifiers, lifecycle state machine, and active session ownership.

use helix_core::SecurityOrigin;
use helix_dom::DocumentId;
use helix_network::{CancellationSource, CancellationToken, HelixUrl};

use crate::error::RuntimeError;

/// Monotonic navigation identifier preventing stale background loads from clobbering new pages.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NavigationId(pub u64);

/// Explicit lifecycle states for a navigated [`DocumentSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentLifecycleState {
    /// Session constructed prior to network dispatch.
    Created,
    /// Fetching document HTML and/or external stylesheets.
    Loading,
    /// Parsing HTML into a DOM tree.
    Parsing,
    /// Computing CSS cascade and resolved styles.
    Styling,
    /// Constructing box and fragment geometry.
    Layout,
    /// Building the backend-agnostic `DisplayList`.
    Painting,
    /// At least one frame has been presented to a display or readback target.
    Presented,
    /// Navigation failed fatally (rendered via error page).
    Failed(String),
    /// Navigation was superseded or explicitly cancelled.
    Cancelled,
}

impl DocumentLifecycleState {
    /// Returns a compact human-readable label for diagnostics and logs.
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Created => "Created",
            Self::Loading => "Loading",
            Self::Parsing => "Parsing",
            Self::Styling => "Styling",
            Self::Layout => "Layout",
            Self::Painting => "Painting",
            Self::Presented => "Presented",
            Self::Failed(_) => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }

    /// Returns `true` for terminal states that cannot transition further.
    pub const fn is_terminal(&self) -> bool {
        matches!(self, Self::Failed(_) | Self::Cancelled)
    }

    /// Returns `true` while network or initial pipeline work is still active.
    pub const fn is_loading(&self) -> bool {
        matches!(
            self,
            Self::Created | Self::Loading | Self::Parsing | Self::Styling | Self::Layout
        )
    }

    /// Validates whether `self -> next` is a legal lifecycle transition.
    pub fn can_transition_to(&self, next: &Self) -> bool {
        if self.is_terminal() {
            return false;
        }
        if matches!(next, Self::Failed(_) | Self::Cancelled) {
            return true;
        }
        matches!(
            (self, next),
            (Self::Created, Self::Loading)
                | (Self::Loading, Self::Parsing | Self::Loading)
                | (Self::Parsing, Self::Loading | Self::Styling)
                | (Self::Styling, Self::Layout)
                | (Self::Layout, Self::Painting)
                | (Self::Painting, Self::Presented | Self::Painting)
                | (
                    Self::Presented,
                    Self::Styling | Self::Layout | Self::Painting | Self::Presented
                )
        )
    }
}

/// Tracks the identity, origin, cancellation handle, and lifecycle of a single navigation.
#[derive(Clone, Debug)]
pub struct DocumentSession {
    /// Unique navigation token echoed by `helix-network`.
    pub nav_id: NavigationId,
    /// Active DOM document identity (updated when HTML finishes parsing).
    pub document_id: Option<DocumentId>,
    /// Current canonical URL (updated after redirects).
    pub url: HelixUrl,
    /// Computed security origin of the active document.
    pub origin: SecurityOrigin,
    /// HTTP status code if loaded over HTTP(S).
    pub status_code: Option<u16>,
    /// Extracted `<title>` text, if present.
    pub title: String,
    /// Cooperative cancellation owner shared with all fetches of this navigation.
    cancel: CancellationSource,
    /// Current lifecycle state.
    pub state: DocumentLifecycleState,
    /// True when rendering an internal Helix error page.
    pub is_error_page: bool,
}

impl DocumentSession {
    /// Creates a new session in the [`DocumentLifecycleState::Created`] state.
    pub fn new(nav_id: NavigationId, url: HelixUrl, origin: SecurityOrigin) -> Self {
        Self {
            nav_id,
            document_id: None,
            url,
            origin,
            status_code: None,
            title: String::new(),
            cancel: CancellationSource::new(),
            state: DocumentLifecycleState::Created,
            is_error_page: false,
        }
    }

    /// Returns a read-only cancellation token bound to this navigation.
    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel.token()
    }

    /// Transitions to `next`, validating the state machine rules.
    ///
    /// # Errors
    /// Returns [`RuntimeError::InvalidLifecycleTransition`] if illegal.
    pub fn transition(&mut self, next: DocumentLifecycleState) -> Result<(), RuntimeError> {
        if !self.state.can_transition_to(&next) {
            return Err(RuntimeError::InvalidLifecycleTransition {
                from: self.state.label(),
                to: next.label(),
            });
        }
        if matches!(next, DocumentLifecycleState::Cancelled) {
            self.cancel.cancel();
        }
        self.state = next;
        Ok(())
    }

    /// Cancels all in-flight fetches and moves this session into [`DocumentLifecycleState::Cancelled`].
    pub fn cancel(&mut self) {
        self.cancel.cancel();
        if !self.state.is_terminal() {
            self.state = DocumentLifecycleState::Cancelled;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use helix_core::OriginGenerator;

    #[test]
    fn validates_happy_path_and_blocks_terminal_resurrection() {
        let mut gen = OriginGenerator::new();
        let url = HelixUrl::about_blank();
        let mut s = DocumentSession::new(NavigationId(1), url, gen.new_opaque());
        assert!(s.transition(DocumentLifecycleState::Loading).is_ok());
        assert!(s.transition(DocumentLifecycleState::Parsing).is_ok());
        assert!(s.transition(DocumentLifecycleState::Styling).is_ok());
        assert!(s.transition(DocumentLifecycleState::Layout).is_ok());
        assert!(s.transition(DocumentLifecycleState::Painting).is_ok());
        assert!(s.transition(DocumentLifecycleState::Presented).is_ok());
        // Restyle / repaint after presentation is allowed.
        assert!(s.transition(DocumentLifecycleState::Layout).is_ok());
        assert!(s.transition(DocumentLifecycleState::Painting).is_ok());
        assert!(s.transition(DocumentLifecycleState::Presented).is_ok());

        // Cancel is terminal.
        s.cancel();
        assert!(s.cancel_token().is_cancelled());
        assert!(s.transition(DocumentLifecycleState::Loading).is_err());
    }

    #[test]
    fn rejects_invalid_skip_transition() {
        let mut gen = OriginGenerator::new();
        let mut s =
            DocumentSession::new(NavigationId(2), HelixUrl::about_blank(), gen.new_opaque());
        assert!(s.transition(DocumentLifecycleState::Presented).is_err());
    }
}
