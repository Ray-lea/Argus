//! Port-level network accounting and topology invariants.
//!
//! Interface counters are duplicated by virtual switches and host vNICs. Only
//! physical uplinks define the external total. Virtual link totals take the
//! sender's bytes once; paths are never added to the physical total. This
//! module is platform independent so the rules can be checked on every target.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

mod assoc;
mod collector;
mod firewall;
mod flows;
#[cfg(windows)]
pub(crate) mod host_sources;

pub use assoc::{
    AssociationInput, AssociationResult, HcnEndpointInfo, HcnNetworkInfo, NeighborInfo, RouteInfo,
    build_associations,
};
pub use collector::TopologyCollector;
#[cfg(windows)]
pub(crate) use firewall::FirewallTracker;
pub use firewall::{FirewallCollector, FirewallCounters};
pub use flows::{
    FlowCounters, FlowKey, FlowRecord, FlowTracker, MAX_TRACKED_FLOWS, PROTO_TCP, PROTO_UDP,
};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PortKind {
    Physical,
    Vnic,
    Veth,
    SwitchPort,
    RouteIf,
    Tunnel,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NetworkDomain {
    External,
    #[default]
    Internal,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Port {
    pub id: String,
    pub kind: PortKind,
    pub name: String,
    pub mac: Option<String>,
    pub domain: NetworkDomain,
    /// Cumulative interface-octet counters at `sampled_at`. `None` means the
    /// source does not provide a trustworthy counter, not zero traffic.
    pub rx_octets: Option<u64>,
    pub tx_octets: Option<u64>,
    pub rx_rate: Option<f64>,
    pub tx_rate: Option<f64>,
    /// Link capacity in bits per second. `None` means the adapter did not
    /// report a known speed, not an infinite or zero capacity.
    pub link_speed: Option<u64>,
    pub online: bool,
    /// Last observation before a VM or virtual adapter disappeared.
    pub last_seen: Option<i64>,
    /// Stable interface GUID as 32 lowercase hex digits (the same value as
    /// `NicInfo.history_guid`). Used to align HCN endpoints with host ports.
    #[serde(default)]
    pub interface_guid: Option<String>,
}

impl Port {
    pub fn contributes_to_physical(&self) -> bool {
        self.online && self.kind == PortKind::Physical && self.domain == NetworkDomain::External
    }

    pub fn contributes_to_all_ports(&self) -> bool {
        self.online
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Rx,
    #[default]
    Tx,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Edge {
    pub id: String,
    pub from_port: String,
    pub to_port: String,
    pub direction: Direction,
    /// Cumulative bytes attributed to this edge. `None` when the source can
    /// only report a port-wide counter or does not expose edge accounting.
    pub bytes: Option<u64>,
    /// Sender-to-receiver bytes per second attributed to this edge. This must
    /// not be replaced with the sender port's aggregate rate when the port
    /// carries several edges.
    pub rate: Option<f64>,
    pub path_id: Option<String>,
    pub internal: bool,
    /// The edge is carried by a blocked firewall policy. The canvas keeps the
    /// normal edge and adds a warning outline; it is never inferred from the
    /// edge's rate.
    pub blocked: bool,
    /// Which authoritative host source produced this edge. `None` only for
    /// hand-built fixtures and forward-compatible snapshots.
    #[serde(default)]
    pub source: Option<EdgeSource>,
    /// Evidence strength behind the edge. Weak same-MAC clues are never
    /// promoted to an edge.
    #[serde(default)]
    pub confidence: Option<EdgeConfidence>,
    /// Source-specific details shown in the UI; all fields are optional and
    /// carry functional network data only (never credentials or packet payloads).
    #[serde(default)]
    pub evidence: Option<EdgeEvidence>,
}

/// Authoritative Windows data source that reported an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EdgeSource {
    /// Host Compute Network: explicit Hyper-V virtual network/endpoint state.
    Hcn,
    /// Joint IP Helper routing table (`GetIpForwardTable2`) and neighbor
    /// table (`GetIpNetTable2`) resolution state.
    RouteNeighbor,
}

/// How directly the source proves the edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EdgeConfidence {
    /// Explicit hypervisor configuration (HCN network/endpoint alignment).
    Explicit,
    /// The live forwarding/neighbor tables jointly resolve the next hop to a
    /// local port. Time-sensitive; the evidence carries the observation time.
    ForwardingState,
}

/// Auditable details behind an automatically associated edge.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EdgeEvidence {
    pub network_id: Option<String>,
    pub network_name: Option<String>,
    pub endpoint_id: Option<String>,
    pub route_prefix: Option<String>,
    pub next_hop: Option<String>,
    pub neighbor_mac: Option<String>,
    pub neighbor_state: Option<String>,
    pub route_if_luid: Option<String>,
    pub observed_at_ms: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Path {
    pub id: String,
    pub in_port: String,
    pub out_port: String,
    pub policy: String,
    pub first_seen: Option<i64>,
    pub last_seen: Option<i64>,
    pub bytes: Option<u64>,
    pub rate: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TopologySnapshot {
    pub ts: i64,
    /// Interval used to derive rates. `None` before the first counter baseline
    /// or after an interval that cannot support a rate calculation.
    pub window_ms: Option<u64>,
    pub source_aligned: bool,
    /// The interface-table read failed; this is the last good snapshot, not a
    /// current sample. Totals and recent series must not treat it as new data.
    pub stale: bool,
    pub ports: Vec<Port>,
    pub edges: Vec<Edge>,
    pub paths: Vec<Path>,
    pub firewall: FirewallTotals,
    /// Bounded per-flow records derived from ETW kernel network events. Empty
    /// when the ETW source is unavailable; never synthesized from port totals.
    #[serde(default)]
    pub flows: Vec<FlowRecord>,
    /// `true` when the flow table hit its in-memory cap and new keys were
    /// dropped during the last aggregation window.
    #[serde(default)]
    pub flow_truncated: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FirewallTotals {
    /// Cumulative bytes admitted by firewall policies. Only a kernel-level
    /// source can measure bytes; the event-log source leaves these unknown.
    pub admitted_octets: Option<u64>,
    pub blocked_octets: Option<u64>,
    /// Total policy hits. When the source reports admitted and blocked event
    /// counts separately, this is their sum.
    pub hits: Option<u64>,
    pub observed_input_octets: Option<u64>,
    pub admitted_rate: Option<f64>,
    pub blocked_rate: Option<f64>,
    /// Cumulative admitted and blocked connection events from the Windows
    /// Filtering Platform audit log (Event IDs 5156 and 5157). `None` when the
    /// source does not provide event counts or the log is unreadable.
    pub admitted_hits: Option<u64>,
    pub blocked_hits: Option<u64>,
    /// Event rates per second, derived from the cumulative hit counters.
    pub admitted_hits_rate: Option<f64>,
    pub blocked_hits_rate: Option<f64>,
}

impl FirewallTotals {
    /// Returns `(admitted + blocked) / observed input` when all three counters
    /// are known. A ratio outside the expected range indicates a layering or
    /// attribution mismatch; it is not silently clamped.
    pub fn conservation_ratio(&self) -> Option<f64> {
        let input = self.observed_input_octets?;
        let admitted = self.admitted_octets?;
        let blocked = self.blocked_octets?;
        if input == 0 {
            return None;
        }
        Some((u128::from(admitted) + u128::from(blocked)) as f64 / input as f64)
    }

    /// Whether any firewall figure is known. A source that is unavailable
    /// leaves every field `None` instead of reporting zero.
    pub fn has_data(&self) -> bool {
        self.hits.is_some()
            || self.admitted_hits.is_some()
            || self.blocked_hits.is_some()
            || self.admitted_octets.is_some()
            || self.blocked_octets.is_some()
            || self.observed_input_octets.is_some()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DirectionalTotal {
    /// Sum of known receive rates. `None` means no source in this aggregate
    /// provided a trustworthy rate; `Some(0)` is measured zero traffic.
    pub rx: Option<f64>,
    pub tx: Option<f64>,
    /// Number of ports or edges contributing a known rate per direction.
    pub rx_known_sources: usize,
    pub tx_known_sources: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Totals {
    /// Only external physical uplinks. Never includes virtual ports or paths.
    pub physical: DirectionalTotal,
    /// Deliberately duplicative compatibility view; not an egress total.
    pub all_ports: DirectionalTotal,
    /// Sender-side rates attributed to distinct internal edges. A port-wide
    /// aggregate is never substituted for an edge that lacks its own rate.
    pub machine: DirectionalTotal,
    pub blocked_rate: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OctetDelta {
    pub rx: Option<u64>,
    pub tx: Option<u64>,
}

impl Port {
    /// Counter differences are unsigned and reject counter resets. A missing
    /// previous value or a reset stays unknown instead of becoming a huge rate.
    pub fn octets_since(&self, previous: &Port) -> OctetDelta {
        let delta = |current: Option<u64>, previous: Option<u64>| match (current, previous) {
            (Some(current), Some(previous)) if current >= previous => Some(current - previous),
            _ => None,
        };
        OctetDelta {
            rx: delta(self.rx_octets, previous.rx_octets),
            tx: delta(self.tx_octets, previous.tx_octets),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NodeLayout {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub collapsed: bool,
    pub pinned_metrics: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TopologyLayout {
    pub version: u32,
    pub zoom: f64,
    pub nodes: Vec<NodeLayout>,
    pub hidden_edge_kinds: Vec<String>,
}

impl TopologyLayout {
    pub fn normalized(mut self) -> Self {
        self.version = SCHEMA_VERSION;
        self.zoom = if self.zoom.is_finite() && self.zoom > 0.0 {
            self.zoom.clamp(0.4, 4.0)
        } else {
            1.0
        };
        let mut seen = HashSet::new();
        self.nodes.retain(|node| {
            node.x.is_finite() && node.y.is_finite() && seen.insert(node.id.clone())
        });
        for node in &mut self.nodes {
            node.x = (node.x / 8.0).round() * 8.0;
            node.y = (node.y / 8.0).round() * 8.0;
            node.pinned_metrics.sort();
            node.pinned_metrics.dedup();
        }
        self.hidden_edge_kinds.sort();
        self.hidden_edge_kinds.dedup();
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PortMapping {
    pub physical_id: String,
    pub virtual_id: String,
    pub mac: Option<String>,
    pub confidence: MappingConfidence,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MappingConfidence {
    /// Stable LUID/GUID or an explicit hypervisor relationship.
    Explicit,
    /// Same MAC alone is a clue: host vNIC and physical adapter can share it.
    #[default]
    SameMacOnly,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TopologyReport {
    pub duplicate_mac_groups: Vec<Vec<String>>,
    pub missing_edge_ports: Vec<String>,
    pub duplicate_internal_edges: Vec<String>,
}

fn add_rate(total: &mut Option<f64>, known: &mut usize, rate: Option<f64>) {
    if let Some(rate) = rate.filter(|v| v.is_finite() && *v >= 0.0) {
        *total = Some(total.unwrap_or(0.0) + rate);
        *known += 1;
    }
}

fn add_port(total: &mut DirectionalTotal, port: &Port) {
    add_rate(&mut total.rx, &mut total.rx_known_sources, port.rx_rate);
    add_rate(&mut total.tx, &mut total.tx_known_sources, port.tx_rate);
}

impl TopologySnapshot {
    pub fn totals(&self) -> Totals {
        if self.stale {
            return Totals::default();
        }
        let mut totals = Totals::default();
        for port in &self.ports {
            if port.contributes_to_physical() {
                add_port(&mut totals.physical, port);
            }
            if port.contributes_to_all_ports() {
                add_port(&mut totals.all_ports, port);
            }
        }
        let online = self
            .ports
            .iter()
            .filter(|port| port.online)
            .map(|port| port.id.as_str())
            .collect::<HashSet<_>>();
        let mut seen = HashSet::new();
        for edge in self.edges.iter().filter(|edge| edge.internal) {
            if !seen.insert(edge.id.as_str())
                || !online.contains(edge.from_port.as_str())
                || !online.contains(edge.to_port.as_str())
            {
                continue;
            }
            // Only an edge-attributed sender rate can enter the machine total.
            // The receiving-side counter remains a validation source and does
            // not create a second total.
            add_rate(
                &mut totals.machine.tx,
                &mut totals.machine.tx_known_sources,
                edge.rate,
            );
        }
        totals.blocked_rate = self
            .firewall
            .blocked_rate
            .filter(|rate| rate.is_finite() && *rate >= 0.0);
        totals
    }

    pub fn report(&self) -> TopologyReport {
        let mut by_mac: HashMap<&str, Vec<String>> = HashMap::new();
        for port in &self.ports {
            if let Some(mac) = port.mac.as_deref().filter(|mac| !mac.is_empty()) {
                by_mac.entry(mac).or_default().push(port.id.clone());
            }
        }
        let duplicate_mac_groups = by_mac
            .into_values()
            .filter(|ids| ids.len() > 1)
            .collect::<Vec<_>>();
        let ids = self
            .ports
            .iter()
            .map(|port| port.id.as_str())
            .collect::<HashSet<_>>();
        let mut missing_edge_ports = Vec::new();
        for edge in &self.edges {
            for port in [&edge.from_port, &edge.to_port] {
                if !ids.contains(port.as_str()) {
                    missing_edge_ports.push(format!("{}:{port}", edge.id));
                }
            }
        }
        let mut edge_ids = HashSet::new();
        let mut duplicate_internal_edges = Vec::new();
        for edge in self.edges.iter().filter(|edge| edge.internal) {
            if !edge_ids.insert(edge.id.as_str()) {
                duplicate_internal_edges.push(edge.id.clone());
            }
        }
        TopologyReport {
            duplicate_mac_groups,
            missing_edge_ports,
            duplicate_internal_edges,
        }
    }
}

/// Builds the physical/host-vNIC comparison table. Same MAC alone never proves
/// that two ports carry identical traffic; callers should display the
/// confidence and prefer an explicit LUID/hypervisor mapping when available.
pub fn map_shared_mac_ports(ports: &[Port]) -> Vec<PortMapping> {
    let mut by_mac: HashMap<&str, Vec<&Port>> = HashMap::new();
    for port in ports {
        if let Some(mac) = port.mac.as_deref().filter(|mac| !mac.is_empty()) {
            by_mac.entry(mac).or_default().push(port);
        }
    }
    let mut mappings = Vec::new();
    for (mac, group) in by_mac {
        let physical = group
            .iter()
            .find(|port| port.kind == PortKind::Physical && port.domain == NetworkDomain::External);
        let Some(physical) = physical else {
            continue;
        };
        for virtual_port in group.iter().filter(|port| {
            port.kind != PortKind::Physical
                && matches!(
                    port.kind,
                    PortKind::Veth | PortKind::Vnic | PortKind::SwitchPort
                )
        }) {
            mappings.push(PortMapping {
                physical_id: physical.id.clone(),
                virtual_id: virtual_port.id.clone(),
                mac: Some(mac.to_owned()),
                confidence: MappingConfidence::SameMacOnly,
            });
        }
    }
    mappings.sort_by(|a, b| (&a.physical_id, &a.virtual_id).cmp(&(&b.physical_id, &b.virtual_id)));
    mappings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(id: &str, kind: PortKind, domain: NetworkDomain, rx: f64, tx: f64) -> Port {
        Port {
            id: id.into(),
            kind,
            name: id.into(),
            domain,
            rx_rate: Some(rx),
            tx_rate: Some(tx),
            online: true,
            ..Port::default()
        }
    }

    #[test]
    fn u1_physical_total_is_not_doubled_by_a_shared_host_vnic() {
        let mut snapshot = TopologySnapshot {
            ports: vec![
                port(
                    "eth0",
                    PortKind::Physical,
                    NetworkDomain::External,
                    90.,
                    10.,
                ),
                port("veth0", PortKind::Veth, NetworkDomain::Internal, 88., 12.),
            ],
            ..TopologySnapshot::default()
        };
        snapshot.ports[1].mac = snapshot.ports[0].mac.clone();
        let totals = snapshot.totals();
        assert_eq!(totals.physical.rx, Some(90.));
        assert_eq!(totals.physical.tx, Some(10.));
        assert_eq!(totals.all_ports.rx, Some(178.));
        let ratio = totals.all_ports.rx.unwrap() / totals.physical.rx.unwrap();
        assert!((ratio - 1.).abs() > 0.9);
        assert_eq!(map_shared_mac_ports(&snapshot.ports).len(), 0);
    }

    #[test]
    fn u2_internal_link_counts_sender_once_even_when_both_directions_exist() {
        let mut snapshot = TopologySnapshot {
            ports: vec![
                port("vm1", PortKind::Vnic, NetworkDomain::Internal, 4., 40.),
                port("vm2", PortKind::Vnic, NetworkDomain::Internal, 40., 4.),
            ],
            ..TopologySnapshot::default()
        };
        snapshot.edges.push(Edge {
            id: "link1".into(),
            from_port: "vm1".into(),
            to_port: "vm2".into(),
            rate: Some(40.),
            internal: true,
            ..Edge::default()
        });
        let totals = snapshot.totals();
        assert_eq!(totals.physical.rx, None);
        assert_eq!(totals.physical.tx, None);
        assert_eq!(totals.machine.tx, Some(40.));
        assert_eq!(totals.machine.rx, None);
    }

    #[test]
    fn u3_paths_and_switch_ports_never_change_physical_total() {
        let mut snapshot = TopologySnapshot {
            ports: vec![
                port(
                    "uplink",
                    PortKind::Physical,
                    NetworkDomain::External,
                    100.,
                    20.,
                ),
                port(
                    "sw1",
                    PortKind::SwitchPort,
                    NetworkDomain::Internal,
                    80.,
                    70.,
                ),
                port(
                    "sw2",
                    PortKind::SwitchPort,
                    NetworkDomain::Internal,
                    60.,
                    50.,
                ),
            ],
            ..TopologySnapshot::default()
        };
        snapshot.paths.push(Path {
            id: "path-a".into(),
            in_port: "sw1".into(),
            out_port: "sw2".into(),
            ..Path::default()
        });
        assert_eq!(snapshot.totals().physical.tx, Some(20.));
        assert_eq!(snapshot.totals().all_ports.tx, Some(140.));
    }

    #[test]
    fn u5_offline_ports_keep_their_last_values_but_not_current_totals() {
        let mut offline = port("vm-off", PortKind::Vnic, NetworkDomain::Internal, 50., 20.);
        offline.online = false;
        offline.last_seen = Some(1234);
        let snapshot = TopologySnapshot {
            ports: vec![offline],
            ..TopologySnapshot::default()
        };
        assert_eq!(snapshot.totals().all_ports.rx, None);
        assert_eq!(snapshot.ports[0].rx_rate, Some(50.));
        assert_eq!(snapshot.ports[0].last_seen, Some(1234));
    }

    #[test]
    fn stale_snapshot_has_no_current_total() {
        let mut snapshot = TopologySnapshot {
            ports: vec![port(
                "eth0",
                PortKind::Physical,
                NetworkDomain::External,
                100.,
                20.,
            )],
            stale: true,
            ..TopologySnapshot::default()
        };
        assert_eq!(snapshot.totals().physical.rx, None);
        snapshot.stale = false;
        assert_eq!(snapshot.totals().physical.rx, Some(100.));
    }

    #[test]
    fn report_exposes_duplicate_macs_and_broken_edges() {
        let mut physical = port("eth0", PortKind::Physical, NetworkDomain::External, 0., 0.);
        physical.mac = Some("AA-BB-CC-DD-EE-FF".into());
        let mut virtual_port = port("veth0", PortKind::Veth, NetworkDomain::Internal, 0., 0.);
        virtual_port.mac = physical.mac.clone();
        let snapshot = TopologySnapshot {
            ports: vec![physical, virtual_port],
            edges: vec![Edge {
                id: "broken".into(),
                from_port: "veth0".into(),
                to_port: "missing".into(),
                internal: true,
                ..Edge::default()
            }],
            ..TopologySnapshot::default()
        };
        assert_eq!(
            map_shared_mac_ports(&snapshot.ports)[0].confidence,
            MappingConfidence::SameMacOnly
        );
        let report = snapshot.report();
        assert_eq!(report.duplicate_mac_groups.len(), 1);
        assert_eq!(report.missing_edge_ports, vec!["broken:missing"]);
    }

    #[test]
    fn published_download_counter_pairs_produce_the_observed_ratio() {
        let snapshot = TopologySnapshot {
            ports: vec![
                port(
                    "eth0",
                    PortKind::Physical,
                    NetworkDomain::External,
                    12_444_491.,
                    10_633_228.,
                ),
                port(
                    "veth0",
                    PortKind::Veth,
                    NetworkDomain::Internal,
                    12_186_739.,
                    10_353_314.,
                ),
            ],
            ..TopologySnapshot::default()
        };
        let totals = snapshot.totals();
        assert_eq!(totals.physical.rx, Some(12_444_491.));
        assert_eq!(totals.physical.tx, Some(10_633_228.));
        let rx_ratio = totals.all_ports.rx.unwrap() / totals.physical.rx.unwrap();
        let tx_ratio = totals.all_ports.tx.unwrap() / totals.physical.tx.unwrap();
        assert!((1.97..=1.98).contains(&rx_ratio), "rx ratio {rx_ratio}");
        assert!((1.97..=1.98).contains(&tx_ratio), "tx ratio {tx_ratio}");

        let previous = Port {
            rx_octets: Some(12_444_491),
            ..Port::default()
        };
        let reset = Port {
            rx_octets: Some(100),
            ..Port::default()
        };
        assert_eq!(reset.octets_since(&previous).rx, None);
    }

    #[test]
    fn snapshot_and_layout_accept_partial_json_with_defaults() {
        let snapshot: TopologySnapshot = serde_json::from_value(serde_json::json!({
            "ts": 1000,
            "ports": [{"id": "eth0", "kind": "physical", "online": true}]
        }))
        .unwrap();
        assert_eq!(snapshot.ts, 1000);
        assert_eq!(snapshot.ports[0].domain, NetworkDomain::Internal);
        assert!(snapshot.paths.is_empty());
        let layout = serde_json::from_value::<TopologyLayout>(serde_json::json!({
            "nodes": [{"id": "a", "x": 8, "y": 16}]
        }))
        .unwrap()
        .normalized();
        assert_eq!(layout.zoom, 1.0);
        assert_eq!(layout.nodes[0].id, "a");
    }

    #[test]
    fn u6_layout_clamps_zoom_snaps_grid_and_deduplicates_nodes() {
        let layout = TopologyLayout {
            zoom: 9.0,
            nodes: vec![
                NodeLayout {
                    id: "a".into(),
                    x: 13.,
                    y: 27.,
                    pinned_metrics: vec!["rx".into(), "rx".into()],
                    ..NodeLayout::default()
                },
                NodeLayout {
                    id: "a".into(),
                    x: 100.,
                    y: 100.,
                    ..NodeLayout::default()
                },
            ],
            hidden_edge_kinds: vec!["control".into(), "control".into()],
            ..TopologyLayout::default()
        }
        .normalized();
        assert_eq!(layout.zoom, 4.0);
        assert_eq!(layout.nodes.len(), 1);
        assert_eq!((layout.nodes[0].x, layout.nodes[0].y), (16., 24.));
        assert_eq!(layout.nodes[0].pinned_metrics, vec!["rx"]);
        assert_eq!(layout.hidden_edge_kinds, vec!["control"]);
    }

    #[test]
    fn u4_firewall_conservation_is_reported_without_joining_physical_total() {
        let snapshot = TopologySnapshot {
            ports: vec![port(
                "eth0",
                PortKind::Physical,
                NetworkDomain::External,
                100.,
                0.,
            )],
            firewall: FirewallTotals {
                admitted_octets: Some(70),
                blocked_octets: Some(29),
                hits: Some(3),
                observed_input_octets: Some(100),
                blocked_rate: Some(29.),
                ..FirewallTotals::default()
            },
            ..TopologySnapshot::default()
        };
        let totals = snapshot.totals();
        assert_eq!(totals.physical.rx, Some(100.));
        assert_eq!(totals.blocked_rate, Some(29.));
        assert!(snapshot.firewall.conservation_ratio().unwrap() >= 0.99);
    }
}
