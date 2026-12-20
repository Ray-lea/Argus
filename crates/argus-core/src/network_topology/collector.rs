//! Counter-difference state for the read-only host topology.
//!
//! The first observation only establishes a baseline. A reset, an invalid
//! interval or an adapter reappearing after absence keeps the affected rate
//! unknown. Disconnected entries retain their last values for a bounded time
//! so the canvas does not turn a missing VM into a zero-traffic node.

use std::collections::{HashMap, HashSet};

use super::{Edge, FirewallCollector, FirewallCounters, FlowRecord, Port, TopologySnapshot};

/// How long a disappeared port remains visible with its last known values.
pub const OFFLINE_RETENTION_MS: i64 = 5 * 60_000;
const MAX_RATE_INTERVAL_MS: i64 = 35_000;

#[derive(Clone, Copy, Debug)]
struct PreviousCounters {
    rx_octets: Option<u64>,
    tx_octets: Option<u64>,
    observed_at: i64,
}

#[derive(Clone, Debug)]
pub struct TopologyCollector {
    previous: HashMap<String, PreviousCounters>,
    last_ports: HashMap<String, Port>,
    offline: HashMap<String, Port>,
    retention_ms: i64,
    firewall: FirewallCollector,
}

impl Default for TopologyCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl TopologyCollector {
    pub fn new() -> Self {
        Self {
            previous: HashMap::new(),
            last_ports: HashMap::new(),
            offline: HashMap::new(),
            retention_ms: OFFLINE_RETENTION_MS,
            firewall: FirewallCollector::default(),
        }
    }

    #[cfg(test)]
    fn with_retention(retention_ms: i64) -> Self {
        Self {
            retention_ms: retention_ms.max(0),
            ..Self::new()
        }
    }

    /// Builds a snapshot from one aligned interface-table read. `observed_at`
    /// is Unix milliseconds and `elapsed_ms` is the actual time since the
    /// previous read, not the UI refresh interval.
    pub fn observe(
        &mut self,
        ports: Vec<Port>,
        observed_at: i64,
        elapsed_ms: Option<u64>,
    ) -> TopologySnapshot {
        self.observe_with_firewall(ports, observed_at, elapsed_ms, None)
    }

    /// Like [`Self::observe`], also applying the latest firewall sample.
    /// `firewall` carries the counters and the time they were read; a source
    /// that is unavailable passes `None`.
    pub fn observe_with_firewall(
        &mut self,
        ports: Vec<Port>,
        observed_at: i64,
        elapsed_ms: Option<u64>,
        firewall: Option<(FirewallCounters, i64)>,
    ) -> TopologySnapshot {
        self.observe_inner(
            ports,
            Vec::new(),
            Vec::new(),
            false,
            observed_at,
            elapsed_ms,
            firewall,
        )
    }

    /// Full observation entry point: authoritative association `edges`,
    /// bounded ETW `flows` and their truncation flag join the aligned port
    /// sample. Edge rates stay `None` unless an edge-level byte source exists.
    #[allow(clippy::too_many_arguments)]
    pub fn observe_with_topology(
        &mut self,
        ports: Vec<Port>,
        edges: Vec<Edge>,
        flows: Vec<FlowRecord>,
        flow_truncated: bool,
        observed_at: i64,
        elapsed_ms: Option<u64>,
        firewall: Option<(FirewallCounters, i64)>,
    ) -> TopologySnapshot {
        self.observe_inner(
            ports,
            edges,
            flows,
            flow_truncated,
            observed_at,
            elapsed_ms,
            firewall,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn observe_inner(
        &mut self,
        mut ports: Vec<Port>,
        edges: Vec<Edge>,
        flows: Vec<FlowRecord>,
        flow_truncated: bool,
        observed_at: i64,
        elapsed_ms: Option<u64>,
        firewall: Option<(FirewallCounters, i64)>,
    ) -> TopologySnapshot {
        let valid_elapsed = elapsed_ms
            .filter(|ms| *ms > 0 && *ms <= MAX_RATE_INTERVAL_MS as u64)
            .and_then(|ms| i64::try_from(ms).ok());
        let had_baseline = !self.previous.is_empty();
        let mut current_ids = HashSet::with_capacity(ports.len());
        for port in &mut ports {
            current_ids.insert(port.id.clone());
            let returning_after_absence = self.offline.remove(&port.id).is_some();
            let previous = self.previous.get(&port.id).copied();
            let interval = if returning_after_absence {
                None
            } else {
                valid_elapsed.or_else(|| {
                    let previous = previous?;
                    let elapsed = observed_at.checked_sub(previous.observed_at)?;
                    (elapsed > 0 && elapsed <= MAX_RATE_INTERVAL_MS).then_some(elapsed)
                })
            };
            match (previous, interval) {
                (Some(previous), Some(interval)) => {
                    let secs = interval as f64 / 1000.0;
                    port.rx_rate = rate(port.rx_octets, previous.rx_octets, secs);
                    port.tx_rate = rate(port.tx_octets, previous.tx_octets, secs);
                }
                _ => {
                    port.rx_rate = None;
                    port.tx_rate = None;
                }
            }
            self.previous.insert(
                port.id.clone(),
                PreviousCounters {
                    rx_octets: port.rx_octets,
                    tx_octets: port.tx_octets,
                    observed_at,
                },
            );
            port.online = true;
            port.last_seen = Some(observed_at);
            self.last_ports.insert(port.id.clone(), port.clone());
        }

        let absent = self
            .previous
            .keys()
            .filter(|id| !current_ids.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        for id in absent {
            // Do not compare counters across an absence or adapter reset.
            self.previous.remove(&id);
            if let Some(mut port) = self.last_ports.get(&id).cloned() {
                port.online = false;
                // Keep the last cumulative counters and rates together as a
                // single observation, explicitly marked offline.
                self.offline.insert(id, port);
            }
        }
        self.offline.retain(|id, port| {
            !current_ids.contains(id)
                && port
                    .last_seen
                    .is_some_and(|seen| observed_at.saturating_sub(seen) <= self.retention_ms)
        });
        self.last_ports
            .retain(|id, _| current_ids.contains(id) || self.offline.contains_key(id));
        ports.extend(self.offline.values().cloned());
        TopologySnapshot {
            ts: observed_at,
            window_ms: if had_baseline { valid_elapsed } else { None }
                .and_then(|ms| u64::try_from(ms).ok()),
            source_aligned: true,
            stale: false,
            ports,
            edges,
            paths: Vec::new(),
            firewall: self.firewall.observe(firewall),
            flows,
            flow_truncated,
        }
    }
}

fn rate(current: Option<u64>, previous: Option<u64>, secs: f64) -> Option<f64> {
    let current = current?;
    let previous = previous?;
    let delta = current.checked_sub(previous)?;
    Some(delta as f64 / secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network_topology::{NetworkDomain, PortKind};

    fn port(id: &str, rx: u64, tx: u64) -> Port {
        Port {
            id: id.into(),
            kind: PortKind::Physical,
            domain: NetworkDomain::External,
            rx_octets: Some(rx),
            tx_octets: Some(tx),
            ..Port::default()
        }
    }

    #[test]
    fn first_observation_is_unknown_not_zero() {
        let mut collector = TopologyCollector::new();
        let snapshot = collector.observe(vec![port("eth0", 1000, 500)], 10_000, None);
        assert_eq!(snapshot.window_ms, None);
        assert_eq!(snapshot.ports[0].rx_rate, None);
        assert_eq!(snapshot.ports[0].tx_rate, None);
        assert_eq!(snapshot.totals().physical.rx, None);
    }

    #[test]
    fn aligned_counter_differences_produce_rates() {
        let mut collector = TopologyCollector::new();
        collector.observe(vec![port("eth0", 1000, 500)], 10_000, None);
        let snapshot = collector.observe(vec![port("eth0", 5000, 2500)], 12_000, Some(2000));
        assert_eq!(snapshot.window_ms, Some(2000));
        assert_eq!(snapshot.ports[0].rx_rate, Some(2000.0));
        assert_eq!(snapshot.ports[0].tx_rate, Some(1000.0));
        assert_eq!(snapshot.totals().physical.rx, Some(2000.0));
    }

    #[test]
    fn reset_and_invalid_interval_remain_unknown() {
        let mut collector = TopologyCollector::new();
        collector.observe(vec![port("eth0", 5000, 2500)], 10_000, None);
        let reset = collector.observe(vec![port("eth0", 100, 2600)], 12_000, Some(2000));
        assert_eq!(reset.ports[0].rx_rate, None);
        assert_eq!(reset.ports[0].tx_rate, Some(50.0));

        let mut collector = TopologyCollector::new();
        collector.observe(vec![port("eth0", 100, 100)], 10_000, None);
        let invalid = collector.observe(vec![port("eth0", 200, 200)], 50_000, Some(40_000));
        assert_eq!(invalid.window_ms, None);
        assert_eq!(invalid.ports[0].rx_rate, None);
    }

    #[test]
    fn absent_port_keeps_last_values_until_retention_expires() {
        let mut collector = TopologyCollector::with_retention(5_000);
        collector.observe(vec![port("eth0", 100, 100)], 10_000, None);
        let second = collector.observe(vec![port("eth0", 300, 300)], 12_000, Some(2000));
        assert_eq!(second.ports[0].rx_rate, Some(100.0));

        let absent = collector.observe(Vec::new(), 14_000, Some(2000));
        assert_eq!(absent.ports.len(), 1);
        assert!(!absent.ports[0].online);
        assert_eq!(absent.ports[0].rx_rate, Some(100.0));
        assert_eq!(absent.totals().physical.rx, None);

        let expired = collector.observe(Vec::new(), 20_000, Some(2000));
        assert!(expired.ports.is_empty());
    }

    #[test]
    fn returning_port_does_not_use_pre_absence_counter_difference() {
        let mut collector = TopologyCollector::new();
        collector.observe(vec![port("eth0", 100, 100)], 10_000, None);
        collector.observe(Vec::new(), 12_000, Some(2000));
        let returned = collector.observe(vec![port("eth0", 10_000, 10_000)], 14_000, Some(2000));
        assert!(returned.ports[0].online);
        assert_eq!(returned.ports[0].rx_rate, None);
    }
}
