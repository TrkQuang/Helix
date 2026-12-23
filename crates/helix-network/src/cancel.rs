//! Cooperative cancellation primitives shared across navigation and worker threads.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Owner handle capable of cancelling one or more associated [`CancellationToken`]s.
#[derive(Clone, Debug, Default)]
pub struct CancellationSource {
    flag: Arc<AtomicBool>,
}

impl CancellationSource {
    /// Creates an active (non-cancelled) cancellation source.
    pub fn new() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Returns a read-only token linked to this source.
    pub fn token(&self) -> CancellationToken {
        CancellationToken {
            flag: Arc::clone(&self.flag),
        }
    }

    /// Marks the source and all derived tokens as cancelled.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    /// Returns `true` if [`Self::cancel`] has been invoked.
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
}

/// Thread-safe read-only cancellation handle checked by network loops and workers.
#[derive(Clone, Debug)]
pub struct CancellationToken {
    flag: Arc<AtomicBool>,
}

impl CancellationToken {
    /// Creates a token that is never cancelled (useful for simple synchronous calls).
    pub fn never() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Returns `true` if cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_propagates_across_clones() {
        let src = CancellationSource::new();
        let t1 = src.token();
        let t2 = t1.clone();
        assert!(!t1.is_cancelled());
        assert!(!t2.is_cancelled());
        src.cancel();
        assert!(src.is_cancelled());
        assert!(t1.is_cancelled());
        assert!(t2.is_cancelled());
    }
}
