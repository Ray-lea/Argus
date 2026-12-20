//! Bounded per-flow aggregation for ETW kernel network events.
//!
//! A flow is identified by the transport protocol, the IPv4/IPv6 five-tuple
//! and the owning process. Events carry byte *deltas*, so the tracker both
//! accumulates counters and derives per-window rates against the previous
//! snapshot. The table is bounded and idle flows are evicted; a saturated
//! table drops only new keys and reports the truncation instead of growing
//! without limit on a high-packet machine.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::IpAddr;

/// Maximum number of distinct flows retained in memory.
pub const MAX_TRACKED_FLOWS: usize = 4096;
/// Idle flows older than this are evicted on the next snapshot.
pub const FLOW_IDLE_MS: i64 = 120_000;

/// Transport protocol numbers matching the IP protocol field (6 = TCP,
/// 17 = UDP).
pub const PROTO_TCP: u8 = 6;
pub const PROTO_UDP: u8 = 17;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowKey {
    pub proto: u8,
    pub local_ip: IpAddr,
    pub local_port: u16,
    pub remote_ip: IpAddr,
    pub remote_port: u16,
    pub pid: u32,
}

impl FlowKey {
    pub fn new(
        proto: u8,
        local_ip: IpAddr,
        local_port: u16,
        remote_ip: IpAddr,
        remote_port: u16,
        pid: u32,
    ) -> Self {
        Self {
            proto,
            local_ip,
            local_port,
            remote_ip,
            remote_port,
            pid,
        }
    }
}

impl Default for FlowKey {
    fn default() -> Self {
        Self {
            proto: 0,
            local_ip: IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
            local_port: 0,
            remote_ip: IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
            remote_port: 0,
            pid: 0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FlowCounters {
    pub sent_octets: u64,
    pub recv_octets: u64,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FlowRecord {
    pub key: FlowKey,
    /// Sender bytes per second during the last snapshot window. `None` until
    /// a second observation establishes a comparable baseline.
    pub sent_rate: Option<f64>,
    pub recv_rate: Option<f64>,
    pub counters: FlowCounters,
    /// Best-effort process name filled in by the collection layer.
    pub process_name: Option<String>,
}

impl FlowRecord {
    /// Combined known rate, used for stable ordering.
    pub fn total_rate(&self) -> f64 {
        self.sent_rate.unwrap_or(0.0) + self.recv_rate.unwrap_or(0.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct Baseline {
    sent: u64,
    recv: u64,
    at_ms: i64,
}

/// Accumulates byte deltas and produces bounded, rate-annotated snapshots.
#[derive(Debug)]
pub struct FlowTracker {
    flows: HashMap<FlowKey, FlowCounters>,
    baseline: HashMap<FlowKey, Baseline>,
    /// Set when at least one new key was rejected since the last snapshot.
    saturated_since_snapshot: bool,
    dropped_total: u64,
}

impl Default for FlowTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl FlowTracker {
    pub fn new() -> Self {
        Self {
            flows: HashMap::new(),
            baseline: HashMap::new(),
            saturated_since_snapshot: false,
            dropped_total: 0,
        }
    }

    /// Adds one event's byte deltas. A new key beyond [`MAX_TRACKED_FLOWS`]
    /// is dropped; existing keys keep accumulating so active flows are not
    /// starved by a burst of short-lived ones.
    pub fn record(&mut self, key: FlowKey, sent_delta: u64, recv_delta: u64, observed_at_ms: i64) {
        if let Some(counters) = self.flows.get_mut(&key) {
            counters.sent_octets = counters.sent_octets.saturating_add(sent_delta);
            counters.recv_octets = counters.recv_octets.saturating_add(recv_delta);
            counters.last_seen_ms = observed_at_ms;
            return;
        }
        if self.flows.len() >= MAX_TRACKED_FLOWS {
            self.saturated_since_snapshot = true;
            self.dropped_total = self.dropped_total.saturating_add(1);
            return;
        }
        self.flows.insert(
            key,
            FlowCounters {
                sent_octets: sent_delta,
                recv_octets: recv_delta,
                first_seen_ms: observed_at_ms,
                last_seen_ms: observed_at_ms,
            },
        );
    }

    /// Number of new-flow events dropped since tracker creation.
    pub fn dropped_total(&self) -> u64 {
        self.dropped_total
    }

    pub fn len(&self) -> usize {
        self.flows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.flows.is_empty()
    }

    /// Evicts idle flows and returns rate-annotated records sorted by key
    /// for deterministic snapshots. The truncation flag reflects drops
    /// since the previous call.
    pub fn snapshot(&mut self, observed_at_ms: i64) -> (Vec<FlowRecord>, bool) {
        let cutoff = observed_at_ms.saturating_sub(FLOW_IDLE_MS);
        let mut evicted = Vec::new();
        self.flows.retain(|key, counters| {
            let keep = counters.last_seen_ms >= cutoff;
            if !keep {
                evicted.push(key.clone());
            }
            keep
        });
        for key in &evicted {
            self.baseline.remove(key);
        }

        let mut records = Vec::with_capacity(self.flows.len());
        for (key, counters) in &self.flows {
            let baseline = self.baseline.get(key).copied();
            let (sent_rate, recv_rate) = match baseline {
                Some(base) => {
                    let elapsed_ms = observed_at_ms.saturating_sub(base.at_ms);
                    if elapsed_ms <= 0 {
                        (None, None)
                    } else {
                        let secs = elapsed_ms as f64 / 1000.0;
                        let sent = counters
                            .sent_octets
                            .checked_sub(base.sent)
                            .map(|delta| delta as f64 / secs);
                        let recv = counters
                            .recv_octets
                            .checked_sub(base.recv)
                            .map(|delta| delta as f64 / secs);
                        (sent, recv)
                    }
                }
                None => (None, None),
            };
            self.baseline.insert(
                key.clone(),
                Baseline {
                    sent: counters.sent_octets,
                    recv: counters.recv_octets,
                    at_ms: observed_at_ms,
                },
            );
            records.push(FlowRecord {
                key: key.clone(),
                sent_rate,
                recv_rate,
                counters: counters.clone(),
                process_name: None,
            });
        }
        records.sort_by(|a, b| a.key.cmp(&b.key));
        let truncated = self.saturated_since_snapshot;
        self.saturated_since_snapshot = false;
        (records, truncated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn key(pid: u32, local_port: u16, remote_port: u16) -> FlowKey {
        FlowKey::new(
            PROTO_TCP,
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            local_port,
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)),
            remote_port,
            pid,
        )
    }

    #[test]
    fn first_snapshot_has_no_rate_then_deltas_become_rates() {
        let mut tracker = FlowTracker::new();
        tracker.record(key(7, 5000, 443), 1000, 4000, 1_000);
        let (first, truncated) = tracker.snapshot(1_000);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].sent_rate, None);
        assert!(!truncated);

        tracker.record(key(7, 5000, 443), 2000, 8000, 3_000);
        let (second, _) = tracker.snapshot(3_000);
        assert_eq!(second[0].counters.sent_octets, 3000);
        assert_eq!(second[0].counters.recv_octets, 12000);
        // 2000 sent bytes / 2 s = 1000 B/s; 8000 / 2 s = 4000 B/s.
        assert_eq!(second[0].sent_rate, Some(1000.0));
        assert_eq!(second[0].recv_rate, Some(4000.0));
    }

    #[test]
    fn idle_flows_are_evicted() {
        let mut tracker = FlowTracker::new();
        tracker.record(key(1, 10, 80), 1, 1, 0);
        let _ = tracker.snapshot(0);
        let (after_idle, _) = tracker.snapshot(FLOW_IDLE_MS + 1);
        assert!(after_idle.is_empty());
        assert!(tracker.is_empty());
    }

    #[test]
    fn table_is_bounded_and_reports_truncation() {
        let mut tracker = FlowTracker::new();
        for i in 0..(MAX_TRACKED_FLOWS as u32 + 50) {
            tracker.record(key(i, (1000 + i % 100) as u16, 443), 1, 1, 0);
        }
        assert_eq!(tracker.len(), MAX_TRACKED_FLOWS);
        assert_eq!(tracker.dropped_total(), 50);
        let (_, truncated) = tracker.snapshot(1_000);
        assert!(truncated);
        // Flag is reset on the next snapshot even without new drops.
        let (_, truncated_again) = tracker.snapshot(2_000);
        assert!(!truncated_again);
    }

    #[test]
    fn ipv6_keys_are_distinct_and_orderable() {
        let a = FlowKey::new(
            PROTO_UDP,
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            1,
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            53,
            9,
        );
        let b = key(9, 1, 53);
        assert_ne!(a, b);
        let mut keys = vec![b.clone(), a.clone()];
        keys.sort();
        // Derived ordering compares `proto` first, so TCP (6) precedes UDP (17).
        assert_eq!(keys, vec![b, a]);
    }
}
