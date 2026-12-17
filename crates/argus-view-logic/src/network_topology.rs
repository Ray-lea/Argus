//! Deterministic topology canvas layout, recent port series and edge encoding.
//!
//! Positions use canvas coordinates in logical pixels and are persisted by the
//! host. Existing nodes keep their positions; only newly observed ports are
//! assigned a free slot in their layer.

use std::collections::{HashMap, VecDeque};

use argus_core::network_topology::{NodeLayout, Port, PortKind, SCHEMA_VERSION, TopologyLayout};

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
}
