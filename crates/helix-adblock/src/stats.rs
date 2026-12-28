//! Bounded statistics and latency percentile tracking for Helix Shields.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

/// Maximum number of recent match latency samples retained in the ring buffer.
pub const LATENCY_RING_CAPACITY: usize = 1024;

/// Maximum number of distinct first-party hostnames tracked in per-site counters.
const MAX_TRACKED_SITES: usize = 4096;

/// Maximum number of top sites returned in a [`ShieldsStatsSnapshot`].
const MAX_SNAPSHOT_SITES: usize = 64;

/// Point-in-time snapshot of Helix Shields runtime statistics.
#[derive(Clone, Debug, Default)]
pub struct ShieldsStatsSnapshot {
    /// Total network requests evaluated by Shields.
    pub evaluated_requests: u64,
    /// Total network requests blocked by Shields.
    pub blocked_requests: u64,
    /// Total cosmetic stylesheet injections reported by page hooks.
    pub cosmetic_injections: u64,
    /// Total active parsed filter rules across loaded engines.
    pub active_rule_count: usize,
    /// Duration of the most recent engine build/load in milliseconds.
    pub engine_load_ms: u64,
    /// Median request evaluation latency in microseconds across recent samples.
    pub median_match_us: f64,
    /// 95th-percentile request evaluation latency in microseconds across recent samples.
    pub p95_match_us: f64,
    /// Blocked request counts grouped by resource type label, sorted descending.
    pub blocked_by_type: Vec<(String, u64)>,
    /// Blocked request counts grouped by normalized first-party host, sorted descending.
    pub blocked_by_site: Vec<(String, u64)>,
}

struct LatencyRing {
    samples: [u64; LATENCY_RING_CAPACITY],
    write_idx: usize,
    len: usize,
}

impl Default for LatencyRing {
    fn default() -> Self {
        Self {
            samples: [0; LATENCY_RING_CAPACITY],
            write_idx: 0,
            len: 0,
        }
    }
}

impl LatencyRing {
    fn push(&mut self, latency_ns: u64) {
        self.samples[self.write_idx] = latency_ns;
        self.write_idx = (self.write_idx + 1) % LATENCY_RING_CAPACITY;
        if self.len < LATENCY_RING_CAPACITY {
            self.len += 1;
        }
    }

    fn percentiles_us(&self) -> (f64, f64) {
        if self.len == 0 {
            return (0.0, 0.0);
        }
        let mut sorted = self.samples[..self.len].to_vec();
        sorted.sort_unstable();
        let median_us = percentile_ns(&sorted, 50) as f64 / 1000.0;
        let p95_us = percentile_ns(&sorted, 95) as f64 / 1000.0;
        (median_us, p95_us)
    }
}

fn percentile_ns(sorted: &[u64], percentile: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let last = sorted.len() - 1;
    let idx = (last.saturating_mul(percentile) + 50) / 100;
    sorted[idx.min(last)]
}

#[derive(Default)]
struct CounterMaps {
    by_type: HashMap<&'static str, u64>,
    by_site: HashMap<String, u64>,
    latency: LatencyRing,
}

/// Thread-safe, bounded telemetry collector for [`crate::HelixShieldsService`].
pub struct StatsTracker {
    evaluated_requests: AtomicU64,
    blocked_requests: AtomicU64,
    cosmetic_injections: AtomicU64,
    active_rule_count: AtomicUsize,
    engine_load_ms: AtomicU64,
    maps: Mutex<CounterMaps>,
}

impl Default for StatsTracker {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl StatsTracker {
    /// Creates a new tracker initialized with the active rule count and load duration.
    pub fn new(active_rule_count: usize, engine_load_ms: u64) -> Self {
        Self {
            evaluated_requests: AtomicU64::new(0),
            blocked_requests: AtomicU64::new(0),
            cosmetic_injections: AtomicU64::new(0),
            active_rule_count: AtomicUsize::new(active_rule_count),
            engine_load_ms: AtomicU64::new(engine_load_ms),
            maps: Mutex::new(CounterMaps::default()),
        }
    }

    /// Updates engine-level rule count and load duration after an atomic engine swap.
    pub fn update_engine_metrics(&self, active_rule_count: usize, engine_load_ms: u64) {
        self.active_rule_count
            .store(active_rule_count, Ordering::Relaxed);
        self.engine_load_ms.store(engine_load_ms, Ordering::Relaxed);
    }

    /// Records the outcome and latency of one network request evaluation.
    pub fn record_evaluation(
        &self,
        blocked: bool,
        type_label: &'static str,
        first_party_host: Option<&str>,
        latency_ns: u64,
    ) {
        self.evaluated_requests.fetch_add(1, Ordering::Relaxed);
        if blocked {
            self.blocked_requests.fetch_add(1, Ordering::Relaxed);
        }

        let mut guard = self.maps.lock().unwrap_or_else(PoisonError::into_inner);
        guard.latency.push(latency_ns);
        if blocked {
            *guard.by_type.entry(type_label).or_insert(0) += 1;
            if let Some(host) = first_party_host {
                if guard.by_site.contains_key(host) || guard.by_site.len() < MAX_TRACKED_SITES {
                    *guard.by_site.entry(host.to_string()).or_insert(0) += 1;
                }
            }
        }
    }

    /// Increments the cosmetic stylesheet injection counter.
    pub fn record_cosmetic_injection(&self) {
        self.cosmetic_injections.fetch_add(1, Ordering::Relaxed);
    }

    /// Returns the number of blocked requests recorded for a normalized hostname.
    pub fn site_blocked_count(&self, normalized_host: &str) -> u64 {
        let guard = self.maps.lock().unwrap_or_else(PoisonError::into_inner);
        guard.by_site.get(normalized_host).copied().unwrap_or(0)
    }

    /// Builds a consistent snapshot of all counters and latency percentiles.
    pub fn snapshot(&self) -> ShieldsStatsSnapshot {
        let (median_match_us, p95_match_us, mut blocked_by_type, mut blocked_by_site) = {
            let guard = self.maps.lock().unwrap_or_else(PoisonError::into_inner);
            let (median, p95) = guard.latency.percentiles_us();
            let by_type: Vec<(String, u64)> = guard
                .by_type
                .iter()
                .map(|(k, v)| ((*k).to_string(), *v))
                .collect();
            let by_site: Vec<(String, u64)> =
                guard.by_site.iter().map(|(k, v)| (k.clone(), *v)).collect();
            (median, p95, by_type, by_site)
        };

        blocked_by_type.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        blocked_by_site.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        blocked_by_site.truncate(MAX_SNAPSHOT_SITES);

        ShieldsStatsSnapshot {
            evaluated_requests: self.evaluated_requests.load(Ordering::Relaxed),
            blocked_requests: self.blocked_requests.load(Ordering::Relaxed),
            cosmetic_injections: self.cosmetic_injections.load(Ordering::Relaxed),
            active_rule_count: self.active_rule_count.load(Ordering::Relaxed),
            engine_load_ms: self.engine_load_ms.load(Ordering::Relaxed),
            median_match_us,
            p95_match_us,
            blocked_by_type,
            blocked_by_site,
        }
    }
}
