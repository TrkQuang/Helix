//! Per-document HTML §8.6 timer queue (`setTimeout` / `setInterval`) with zero OS threads.
//!
//! Integrates directly with `helix-window`'s single `winit` event loop via `ControlFlow::WaitUntil`.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use helix_js::{JsError, JsHostCallback, JsValue};
use helix_js_bindings::{arg_at, to_boolean, to_double, to_unsigned_long};

use crate::dom_host::SharedDomHost;

/// Timer nesting level after which HTML §8.6 clamps minimum delay to `4 ms`.
const NESTED_CLAMP_LEVEL: u32 = 5;
const NESTED_MIN_DELAY_MS: u64 = 4;

/// A single scheduled timeout or interval entry.
#[derive(Clone, Debug)]
struct TimerEntry {
    id: u32,
    due: Instant,
    delay: Duration,
    repeat: bool,
    nesting: u32,
}

/// Snapshot of a timer ready to execute on the main runtime thread.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DueTimer {
    /// Stable per-document timer ID.
    pub id: u32,
    /// True for `setInterval`, false for `setTimeout`.
    pub repeat: bool,
    /// HTML §8.6 nesting level captured when scheduled.
    pub nesting: u32,
}

/// Bounded per-document timer queue.
#[derive(Debug, Default)]
pub struct TimerQueue {
    next_id: u32,
    entries: BTreeMap<u32, TimerEntry>,
    /// Current executing timer nesting depth (0 when outside timer callback).
    pub current_nesting: u32,
}

impl TimerQueue {
    /// Creates an empty timer queue.
    pub fn new() -> Self {
        Self {
            next_id: 1,
            entries: BTreeMap::new(),
            current_nesting: 0,
        }
    }

    /// Schedules a new timer returning its monotonic `u32` ID.
    ///
    /// # Errors
    /// Returns [`JsError`] if `max_pending_timers` is exceeded.
    pub fn schedule(
        &mut self,
        now: Instant,
        delay_ms: f64,
        repeat: bool,
        max_pending: usize,
    ) -> Result<u32, JsError> {
        if self.entries.len() >= max_pending {
            return Err(JsError::new(
                helix_js::JsErrorKind::LimitExceeded,
                format!("pending timers limit ({max_pending}) exceeded"),
            ));
        }
        #[allow(clippy::cast_sign_loss)]
        let mut ms = if delay_ms.is_finite() && delay_ms > 0.0 {
            delay_ms.min(f64::from(u32::MAX)) as u64
        } else {
            0
        };
        let nesting = self.current_nesting.saturating_add(1);
        if nesting > NESTED_CLAMP_LEVEL && ms < NESTED_MIN_DELAY_MS {
            ms = NESTED_MIN_DELAY_MS;
        }
        let delay = Duration::from_millis(ms);
        let id = self.next_id.max(1);
        self.next_id = id.wrapping_add(1).max(1);
        self.entries.insert(
            id,
            TimerEntry {
                id,
                due: now + delay,
                delay,
                repeat,
                nesting,
            },
        );
        Ok(id)
    }

    /// Cancels a scheduled timeout or interval by ID.
    pub fn clear(&mut self, id: u32) -> bool {
        self.entries.remove(&id).is_some()
    }

    /// Returns the earliest upcoming timer deadline, if any.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.entries.values().map(|e| e.due).min()
    }

    /// Number of currently pending timers.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no timers are pending.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Pops all timers whose deadline `<= now`, rescheduling repeating intervals.
    pub fn pop_due(&mut self, now: Instant) -> Vec<DueTimer> {
        let due_ids: Vec<u32> = self
            .entries
            .values()
            .filter(|e| e.due <= now)
            .map(|e| e.id)
            .collect();
        let mut out = Vec::with_capacity(due_ids.len());
        for id in due_ids {
            if let Some(mut entry) = self.entries.remove(&id) {
                out.push(DueTimer {
                    id: entry.id,
                    repeat: entry.repeat,
                    nesting: entry.nesting,
                });
                if entry.repeat {
                    let step = entry.delay.max(Duration::from_millis(
                        if entry.nesting > NESTED_CLAMP_LEVEL {
                            NESTED_MIN_DELAY_MS
                        } else {
                            1
                        },
                    ));
                    entry.due = now + step;
                    self.entries.insert(id, entry);
                }
            }
        }
        out.sort_by_key(|t| t.id);
        out
    }

    /// Clears all pending timers (called on navigation / document disposal).
    pub fn clear_all(&mut self) {
        self.entries.clear();
        self.current_nesting = 0;
    }
}

/// Registers timer scheduling/cancellation bridge functions.
pub fn build_timer_bridge_fns(host: &SharedDomHost) -> Vec<(String, JsHostCallback)> {
    let mut fns: Vec<(String, JsHostCallback)> = Vec::new();
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("timerSchedule"),
            Box::new(move |args| {
                let delay_ms = to_double(arg_at(args, 0)).unwrap_or(0.0);
                let repeat = to_boolean(arg_at(args, 1));
                let mut st = h.borrow_mut();
                st.ensure_alive()?;
                let max = st.limits.max_pending_timers;
                let id = st.timers.schedule(Instant::now(), delay_ms, repeat, max)?;
                Ok(JsValue::String(id.to_string()))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("timerClear"),
            Box::new(move |args| {
                let id = match arg_at(args, 0) {
                    JsValue::String(s) => s.parse::<u32>().unwrap_or(0),
                    other => to_unsigned_long(other).unwrap_or(0),
                };
                if id == 0 {
                    return Ok(JsValue::Bool(false));
                }
                let mut st = h.borrow_mut();
                if st.disposed {
                    return Ok(JsValue::Bool(false));
                }
                Ok(JsValue::Bool(st.timers.clear(id)))
            }),
        ));
    }
    fns
}
