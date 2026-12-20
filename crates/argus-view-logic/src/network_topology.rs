//! Deterministic topology canvas layout, recent port series and edge encoding.
//!
//! Positions use canvas coordinates in logical pixels and are persisted by the
//! host. Existing nodes keep their positions; only newly observed ports are
//! assigned a free slot in their layer.

use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};

use argus_core::network_topology::{
    Edge, EdgeConfidence, EdgeSource, FlowRecord, NodeLayout, PROTO_TCP, PROTO_UDP, Port, PortKind,
    SCHEMA_VERSION, TopologyLayout, TopologySnapshot,
};

pub const NODE_WIDTH: f64 = 208.0;
pub const NODE_HEIGHT: f64 = 104.0;
pub const COLUMN_GAP: f64 = 72.0;
pub const ROW_GAP: f64 = 24.0;
pub const CANVAS_PADDING: f64 = 32.0;
pub const RECENT_SAMPLES: usize = 60;
const GRID: f64 = 8.0;

fn layer(kind: PortKind) -> usize {
    match kind {
        PortKind::Physical => 0,
        PortKind::RouteIf | PortKind::Tunnel | PortKind::Unknown => 1,
        PortKind::SwitchPort | PortKind::Vnic | PortKind::Veth => 2,
    }
}

pub fn snap_coordinate(value: f64) -> f64 {
    (value / GRID).round() * GRID
}

fn snap(value: f64) -> f64 {
    snap_coordinate(value)
}

fn position_key(x: f64, y: f64) -> (i64, i64) {
    ((x / GRID).round() as i64, (y / GRID).round() as i64)
}

/// Merges observed ports into a saved layout. The returned layout is
/// normalized, so invalid coordinates and duplicate ids are discarded.
pub fn merged_layout(ports: &[Port], saved: &TopologyLayout) -> TopologyLayout {
    let mut layout = saved.clone().normalized();
    let mut occupied = layout
        .nodes
        .iter()
        .map(|node| position_key(node.x, node.y))
        .collect::<std::collections::HashSet<_>>();
    let known = layout
        .nodes
        .iter()
        .map(|node| node.id.clone())
        .collect::<std::collections::HashSet<_>>();
    let mut additions = ports
        .iter()
        .filter(|port| !known.contains(&port.id))
        .collect::<Vec<_>>();
    additions.sort_by(|a, b| {
        layer(a.kind)
            .cmp(&layer(b.kind))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    for port in additions {
        let column = layer(port.kind);
        let x = snap(CANVAS_PADDING + column as f64 * (NODE_WIDTH + COLUMN_GAP));
        let mut row = 0_i64;
        loop {
            let y = snap(CANVAS_PADDING + row as f64 * (NODE_HEIGHT + ROW_GAP));
            if occupied.insert(position_key(x, y)) {
                layout.nodes.push(NodeLayout {
                    id: port.id.clone(),
                    x,
                    y,
                    ..NodeLayout::default()
                });
                break;
            }
            row += 1;
        }
    }
    layout.version = SCHEMA_VERSION;
    layout
}

/// A bounded in-memory series for a node's recent receive and send rates.
/// This is UI state only and is never written to the history format.
#[derive(Clone, Debug, Default)]
pub struct RecentPortSeries {
    pub rx: VecDeque<Option<f64>>,
    pub tx: VecDeque<Option<f64>>,
}

impl RecentPortSeries {
    pub fn push(&mut self, rx: Option<f64>, tx: Option<f64>) {
        for (queue, value) in [(&mut self.rx, rx), (&mut self.tx, tx)] {
            if queue.len() == RECENT_SAMPLES {
                queue.pop_front();
            }
            queue.push_back(value.filter(|value| value.is_finite() && *value >= 0.0));
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RecentTopologySeries {
    ports: HashMap<String, RecentPortSeries>,
}

impl RecentTopologySeries {
    pub fn observe(&mut self, ports: &[Port]) {
        let present = ports
            .iter()
            .map(|port| port.id.as_str())
            .collect::<std::collections::HashSet<_>>();
        self.ports.retain(|id, _| present.contains(id.as_str()));
        for port in ports.iter().filter(|port| port.online) {
            self.ports
                .entry(port.id.clone())
                .or_default()
                .push(port.rx_rate, port.tx_rate);
        }
    }

    pub fn get(&self, id: &str) -> Option<&RecentPortSeries> {
        self.ports.get(id)
    }
}

/// Zoom that fits the complete node bounds inside the visible canvas. Values
/// below the readable minimum stay at that minimum and leave scrolling available.
pub fn fit_zoom(
    content_width: f64,
    content_height: f64,
    viewport_width: f64,
    viewport_height: f64,
) -> f64 {
    let available_width = (viewport_width - 34.0).max(24.0);
    let available_height = (viewport_height - 24.0).max(24.0);
    let width_ratio = available_width / content_width.max(NODE_WIDTH);
    let height_ratio = available_height / content_height.max(NODE_HEIGHT);
    width_ratio.min(height_ratio).clamp(MIN_ZOOM, 1.0)
}

pub const MIN_ZOOM: f64 = 0.4;
pub const MAX_ZOOM: f64 = 4.0;

/// Edge thickness in logical pixels for an attributed byte rate. `None`
/// means the rate is unknown and must be drawn with a distinct unknown style.
pub fn edge_width(rate: Option<f64>) -> Option<f32> {
    let rate = rate.filter(|rate| rate.is_finite() && *rate >= 0.0)?;
    // Map 1 KiB/s through 1 GiB/s onto the full thickness range. The upper
    // bound is deliberately soft: faster links saturate instead of growing
    // without limit and obscuring nearby labels.
    let normalized = ((1.0 + rate / 1024.0).ln() / (1.0 + 1_048_576.0_f64).ln()).clamp(0.0, 1.0);
    Some((1.0 + 3.0 * normalized) as f32)
}

/// Authoritative provenance category driving edge visual encoding.
///
/// Every emitted edge is backed by an OS fact; this only distinguishes how
/// direct and time-sensitive that fact is. There is deliberately no "inferred"
/// or "guessed" variant: correlation-only clues never become edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeRole {
    /// Explicit HCN network/endpoint configuration.
    ExplicitNetwork,
    /// Live routing and neighbor-table joint resolution.
    ForwardingState,
    /// Provenance absent (hand-built fixtures or older snapshots); rendered
    /// neutrally and never relabelled as an authoritative source.
    Unspecified,
}

/// Resolves the edge role from its source and confidence fields. Source wins
/// when both are present; confidence alone covers forward-compatible cases.
pub fn edge_role(edge: &Edge) -> EdgeRole {
    match edge.source {
        Some(EdgeSource::Hcn) => EdgeRole::ExplicitNetwork,
        Some(EdgeSource::RouteNeighbor) => EdgeRole::ForwardingState,
        None => match edge.confidence {
            Some(EdgeConfidence::Explicit) => EdgeRole::ExplicitNetwork,
            Some(EdgeConfidence::ForwardingState) => EdgeRole::ForwardingState,
            None => EdgeRole::Unspecified,
        },
    }
}

/// Canvas presentation parameters for one authoritative edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeStyle {
    pub role: EdgeRole,
    /// Stroke opacity multiplier in `0..=1`; lower values mark less direct
    /// evidence without resorting to a "guess" dash pattern.
    pub alpha: f32,
    /// `true` for time-sensitive forwarding state that may change on the next
    /// route/neighbor read.
    pub dynamic: bool,
}

pub fn edge_style(edge: &Edge) -> EdgeStyle {
    let role = edge_role(edge);
    match role {
        EdgeRole::ExplicitNetwork => EdgeStyle {
            role,
            alpha: 0.95,
            dynamic: false,
        },
        EdgeRole::ForwardingState => EdgeStyle {
            role,
            alpha: 0.8,
            dynamic: true,
        },
        EdgeRole::Unspecified => EdgeStyle {
            role,
            alpha: 0.55,
            dynamic: false,
        },
    }
}

/// Upper bound of the sorted flow list handed to the panel. The core tracker
/// is already bounded (`MAX_TRACKED_FLOWS`); this additionally keeps rendering
/// and i18n work flat on a busy machine.
pub const FLOW_VIEW_LIMIT: usize = 200;

/// Finite non-negative combined rate used for ordering; missing or invalid
/// rates sort as zero.
fn rate_rank(flow: &FlowRecord) -> f64 {
    [flow.sent_rate, flow.recv_rate]
        .into_iter()
        .flatten()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .sum()
}

/// Activity ordering: current combined rate descending, then cumulative
/// octets descending, then the stable five-tuple/PID key ascending so equal
/// rows keep a deterministic order across snapshots.
pub fn compare_flows(a: &FlowRecord, b: &FlowRecord) -> Ordering {
    rate_rank(b)
        .partial_cmp(&rate_rank(a))
        .unwrap_or(Ordering::Equal)
        .then_with(|| {
            let a_bytes = a.counters.sent_octets + a.counters.recv_octets;
            let b_bytes = b.counters.sent_octets + b.counters.recv_octets;
            b_bytes.cmp(&a_bytes)
        })
        .then_with(|| a.key.cmp(&b.key))
}

/// Sorts flows in place for display. Rates are per-window values, so the order
/// is recomputed from each fresh snapshot rather than persisted.
pub fn sort_flows(flows: &mut [FlowRecord]) {
    flows.sort_by(compare_flows);
}

/// Returns references to the most active `limit` flows. Records are not cloned
/// (they own process-name strings) and the shared snapshot order is untouched.
pub fn top_flows(flows: &[FlowRecord], limit: usize) -> Vec<&FlowRecord> {
    let mut ranked: Vec<&FlowRecord> = flows.iter().collect();
    ranked.sort_by(|a, b| compare_flows(a, b));
    ranked.truncate(limit);
    ranked
}

/// Static transport label for the protocols the ETW side path decodes.
/// Unknown numbers return `None` so the UI can render the numeric value
/// without inventing a protocol name.
pub fn protocol_label(proto: u8) -> Option<&'static str> {
    match proto {
        PROTO_TCP => Some("TCP"),
        PROTO_UDP => Some("UDP"),
        _ => None,
    }
}

/// Counts of authoritative edges by provenance plus the flow table state,
/// backing the topology footer and empty-state decisions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TopologyEvidenceSummary {
    pub hcn_edges: usize,
    pub forwarding_edges: usize,
    pub unspecified_edges: usize,
    pub flows: usize,
    pub flow_truncated: bool,
}

pub fn evidence_summary(snapshot: &TopologySnapshot) -> TopologyEvidenceSummary {
    let mut summary = TopologyEvidenceSummary {
        flows: snapshot.flows.len(),
        flow_truncated: snapshot.flow_truncated,
        ..TopologyEvidenceSummary::default()
    };
    for edge in &snapshot.edges {
        match edge_role(edge) {
            EdgeRole::ExplicitNetwork => summary.hcn_edges += 1,
            EdgeRole::ForwardingState => summary.forwarding_edges += 1,
            EdgeRole::Unspecified => summary.unspecified_edges += 1,
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::network_topology::NetworkDomain;

    fn port(id: &str, kind: PortKind) -> Port {
        Port {
            id: id.into(),
            kind,
            name: id.into(),
            domain: if kind == PortKind::Physical {
                NetworkDomain::External
            } else {
                NetworkDomain::Internal
            },
            online: true,
            ..Port::default()
        }
    }

    #[test]
    fn new_ports_use_layers_and_keep_saved_positions() {
        let ports = vec![
            port("vm", PortKind::Veth),
            port("eth", PortKind::Physical),
            port("switch", PortKind::SwitchPort),
        ];
        let saved = TopologyLayout {
            nodes: vec![NodeLayout {
                id: "eth".into(),
                x: 400.0,
                y: 240.0,
                ..NodeLayout::default()
            }],
            ..TopologyLayout::default()
        };
        let layout = merged_layout(&ports, &saved);
        let node = |id: &str| layout.nodes.iter().find(|node| node.id == id).unwrap();
        assert_eq!((node("eth").x, node("eth").y), (400.0, 240.0));
        assert!(node("switch").x > node("eth").x);
        assert_eq!(node("vm").x, node("switch").x);
        assert_ne!(
            (node("vm").x, node("vm").y),
            (node("switch").x, node("switch").y)
        );
        let positions = layout
            .nodes
            .iter()
            .map(|node| position_key(node.x, node.y))
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(positions.len(), 3);
    }

    #[test]
    fn fit_zoom_uses_both_axes_and_clamps_to_readable_limits() {
        assert_eq!(fit_zoom(400., 200., 1000., 700.), 1.0);
        let narrow = fit_zoom(1000., 300., 500., 260.);
        assert!(narrow < 1.0);
        assert!(narrow > MIN_ZOOM);
        assert_eq!(fit_zoom(100_000., 100_000., 400., 300.), MIN_ZOOM);
    }

    #[test]
    fn unknown_edge_rate_has_no_measured_width() {
        assert_eq!(edge_width(None), None);
        assert_eq!(edge_width(Some(f64::NAN)), None);
        let zero = edge_width(Some(0.0)).unwrap();
        let busy = edge_width(Some(100_000_000.0)).unwrap();
        assert!(busy > zero);
        assert!(edge_width(Some(f64::INFINITY)).is_none());
    }

    #[test]
    fn recent_series_keeps_unknown_gaps_and_a_bounded_window() {
        let mut series = RecentPortSeries::default();
        for index in 0..(RECENT_SAMPLES + 5) {
            series.push((index % 2 == 0).then_some(index as f64), Some(index as f64));
        }
        assert_eq!(series.rx.len(), RECENT_SAMPLES);
        assert_eq!(series.rx.back(), Some(&Some(64.0)));
        assert_eq!(series.rx[0], None);
        assert_eq!(series.rx[1], Some(6.0));
    }

    fn edge_with(source: Option<EdgeSource>, confidence: Option<EdgeConfidence>) -> Edge {
        Edge {
            source,
            confidence,
            ..Edge::default()
        }
    }

    #[test]
    fn edge_role_and_style_follow_authoritative_source() {
        let hcn = edge_with(Some(EdgeSource::Hcn), Some(EdgeConfidence::Explicit));
        assert_eq!(edge_role(&hcn), EdgeRole::ExplicitNetwork);
        let hcn_style = edge_style(&hcn);
        assert!(!hcn_style.dynamic);
        assert_eq!(hcn_style.alpha, 0.95);

        let forwarding = edge_with(
            Some(EdgeSource::RouteNeighbor),
            Some(EdgeConfidence::ForwardingState),
        );
        assert_eq!(edge_role(&forwarding), EdgeRole::ForwardingState);
        let forwarding_style = edge_style(&forwarding);
        assert!(forwarding_style.dynamic);
        assert!(forwarding_style.alpha < hcn_style.alpha);

        // Source wins over a mismatched confidence field.
        let source_wins = edge_with(Some(EdgeSource::Hcn), Some(EdgeConfidence::ForwardingState));
        assert_eq!(edge_role(&source_wins), EdgeRole::ExplicitNetwork);
    }

    #[test]
    fn edge_role_falls_back_to_confidence_then_neutral() {
        assert_eq!(
            edge_role(&edge_with(None, Some(EdgeConfidence::Explicit))),
            EdgeRole::ExplicitNetwork
        );
        assert_eq!(
            edge_role(&edge_with(None, Some(EdgeConfidence::ForwardingState))),
            EdgeRole::ForwardingState
        );
        let unspecified = edge_with(None, None);
        assert_eq!(edge_role(&unspecified), EdgeRole::Unspecified);
        assert!(
            edge_style(&unspecified).alpha
                < edge_style(&edge_with(Some(EdgeSource::RouteNeighbor), None)).alpha
        );
    }

    fn flow(pid: u32, proto: u8, sent_rate: Option<f64>, sent_octets: u64) -> FlowRecord {
        let mut record = FlowRecord::default();
        record.key.pid = pid;
        record.key.proto = proto;
        record.sent_rate = sent_rate;
        record.counters.sent_octets = sent_octets;
        record
    }

    #[test]
    fn top_flows_orders_by_rate_then_cumulative_bytes_and_truncates() {
        let flows = vec![
            flow(1, PROTO_TCP, Some(10.0), 100),
            flow(2, PROTO_TCP, Some(500.0), 10),
            flow(3, PROTO_UDP, None, 9_999),
            flow(4, PROTO_TCP, Some(500.0), 5_000),
        ];
        let ranked = top_flows(&flows, 3);
        let pids: Vec<u32> = ranked.iter().map(|f| f.key.pid).collect();
        // Equal rates break on cumulative bytes; missing rates sort as zero.
        assert_eq!(pids, vec![4, 2, 1]);
        // Input slice is untouched.
        assert_eq!(flows.len(), 4);
    }

    #[test]
    fn sort_flows_keeps_deterministic_key_order_for_ties() {
        let mut flows = vec![
            flow(30, PROTO_TCP, Some(1.0), 0),
            flow(10, PROTO_TCP, Some(1.0), 0),
            flow(20, PROTO_UDP, Some(1.0), 0),
        ];
        sort_flows(&mut flows);
        // Same rate and bytes: protocol field of FlowKey orders TCP (6)
        // before UDP (17), then PID.
        let pids: Vec<u32> = flows.iter().map(|f| f.key.pid).collect();
        assert_eq!(pids, vec![10, 30, 20]);
    }

    #[test]
    fn evidence_summary_counts_sources_and_flow_state() {
        let snapshot = TopologySnapshot {
            edges: vec![
                edge_with(Some(EdgeSource::Hcn), None),
                edge_with(Some(EdgeSource::Hcn), None),
                edge_with(Some(EdgeSource::RouteNeighbor), None),
                edge_with(None, None),
            ],
            flows: vec![flow(1, PROTO_TCP, None, 0), flow(2, PROTO_UDP, None, 0)],
            flow_truncated: true,
            ..TopologySnapshot::default()
        };
        let summary = evidence_summary(&snapshot);
        assert_eq!(summary.hcn_edges, 2);
        assert_eq!(summary.forwarding_edges, 1);
        assert_eq!(summary.unspecified_edges, 1);
        assert_eq!(summary.flows, 2);
        assert!(summary.flow_truncated);
    }

    #[test]
    fn protocol_label_maps_only_decoded_transports() {
        assert_eq!(protocol_label(PROTO_TCP), Some("TCP"));
        assert_eq!(protocol_label(PROTO_UDP), Some("UDP"));
        assert_eq!(protocol_label(1), None);
    }
}
