//! Deterministic, evidence-backed association rules for topology edges.
//!
//! This module is platform independent: the Windows data source layer feeds
//! normalized HCN, routing and neighbor rows into [`build_associations`].
//!
//! Two and only two rules produce edges:
//!
//! * **R1 (HCN explicit)**: a Hyper-V Host Compute Network endpoint reports a
//!   network id plus a stable interface GUID (or its authoritative MAC) that
//!   aligns with a host port.
//! * **R2 (routing + neighbor state)**: a route's next hop is resolved by the
//!   neighbor table on the same interface to a MAC that belongs to another
//!   local online port.
//!
//! A shared MAC between two arbitrary ports (the old `sameMacOnly` clue),
//! traffic correlation and counter matching never create an edge here.

use std::collections::{HashMap, HashSet};

use super::{
    Direction, Edge, EdgeConfidence, EdgeEvidence, EdgeSource, NetworkDomain, Port, PortKind,
};

/// Normalized HCN virtual network row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HcnNetworkInfo {
    pub id: String,
    pub name: String,
    pub kind: Option<String>,
}

/// Normalized HCN endpoint row (a vNIC attached to a virtual network).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HcnEndpointInfo {
    pub id: String,
    pub network_id: String,
    pub name: Option<String>,
    pub mac: Option<String>,
    pub ip: Option<String>,
    pub interface_guid: Option<String>,
}

/// One unicast route from `GetIpForwardTable2`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteInfo {
    pub if_luid: u64,
    /// Destination prefix in CIDR notation, e.g. `192.0.2.0/24` or `::/0`.
    pub destination: String,
    /// Next-hop IP text; `None` for on-link prefixes.
    pub next_hop: Option<String>,
}

/// One neighbor/ARP row from `GetIpNetTable2`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NeighborInfo {
    pub if_luid: u64,
    pub ip: String,
    pub mac: Option<String>,
    /// Raw `NL_NEIGHBOR_STATE` value.
    pub state: u32,
}

/// All authoritative host rows sampled in one association pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssociationInput {
    pub hcn_networks: Vec<HcnNetworkInfo>,
    pub hcn_endpoints: Vec<HcnEndpointInfo>,
    pub routes: Vec<RouteInfo>,
    pub neighbors: Vec<NeighborInfo>,
    pub observed_at_ms: i64,
}

/// Result of [`build_associations`]: synthetic nodes to merge into the port
/// list plus the evidenced edges.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssociationResult {
    pub extra_ports: Vec<Port>,
    pub edges: Vec<Edge>,
    /// Number of ambiguous matches deliberately skipped (e.g. a MAC shared
    /// by several candidate ports). Exposed for diagnostics/tests.
    pub skipped_ambiguous: usize,
}

/// `NL_NEIGHBOR_STATE` values that prove a recently usable resolution:
/// Probe(2), Delay(3), Stale(4), Reachable(5), Permanent(6). Incomplete(1)
/// and Unreachable(0) are rejected.
fn neighbor_state_usable(state: u32) -> bool {
    (2..=6).contains(&state)
}

fn normalize_mac(value: &str) -> Option<String> {
    let hex: String = value
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (hex.len() == 12).then_some(hex)
}

fn normalize_guid(value: &str) -> Option<String> {
    // Strip braces/dashes and normalize to 32 lowercase hex digits.
    let hex: String = value
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (hex.len() == 32).then_some(hex)
}

fn is_unspecified_next_hop(ip: &str) -> bool {
    let trimmed = ip.trim();
    trimmed == "0.0.0.0" || trimmed == "::" || trimmed.is_empty()
}

fn hcn_network_port_id(network_id: &str) -> String {
    match normalize_guid(network_id) {
        Some(guid) => format!("hcn:network:{guid}"),
        None => format!("hcn:network:{}", network_id.trim()),
    }
}

/// Builds synthetic network nodes and evidenced edges from authoritative
/// host rows. `ports` is the current interface-table snapshot and is not
/// mutated; callers merge [`AssociationResult::extra_ports`] into the port
/// list before invoking the topology collector.
pub fn build_associations(input: &AssociationInput, ports: &[Port]) -> AssociationResult {
    let mut result = AssociationResult::default();
    let now = input.observed_at_ms;

    let by_guid: HashMap<String, &Port> = ports
        .iter()
        .filter_map(|p| {
            p.interface_guid
                .as_deref()
                .and_then(normalize_guid)
                .map(|g| (g, p))
        })
        .collect();
    let mut by_mac: HashMap<String, Vec<&Port>> = HashMap::new();
    let mut by_luid: HashMap<u64, &Port> = HashMap::new();
    for port in ports {
        if let Some(mac) = port.mac.as_deref().and_then(normalize_mac) {
            by_mac.entry(mac).or_default().push(port);
        }
        if let Ok(luid) = port.id.parse::<u64>() {
            by_luid.insert(luid, port);
        }
    }

    // --- R1: HCN explicit network/endpoint relationships -------------------
    let mut network_ports: HashMap<String, Port> = HashMap::new();
    // A synthetic switch node is only surfaced when at least one evidenced
    // edge connects a host port to it. Enumerated networks with no resolved
    // endpoint stay out of the topology instead of rendering as orphan nodes.
    let mut linked_network_ids: HashSet<String> = HashSet::new();
    for network in &input.hcn_networks {
        let node_id = hcn_network_port_id(&network.id);
        network_ports
            .entry(node_id.clone())
            .or_insert_with(|| Port {
                id: node_id,
                kind: PortKind::SwitchPort,
                name: if network.name.trim().is_empty() {
                    network.id.clone()
                } else {
                    network.name.clone()
                },
                mac: None,
                domain: NetworkDomain::Internal,
                online: true,
                last_seen: Some(now),
                interface_guid: None,
                ..Port::default()
            });
    }

    for endpoint in &input.hcn_endpoints {
        let Some(network) = input
            .hcn_networks
            .iter()
            .find(|n| n.id == endpoint.network_id)
        else {
            continue;
        };
        let network_node_id = hcn_network_port_id(&network.id);
        let host_port = endpoint
            .interface_guid
            .as_deref()
            .and_then(normalize_guid)
            .and_then(|guid| by_guid.get(&guid).copied())
            .or_else(|| {
                endpoint
                    .mac
                    .as_deref()
                    .and_then(normalize_mac)
                    .and_then(|mac| unique_mac_port(&by_mac, &mac))
            });
        let Some(host_port) = host_port else {
            continue;
        };
        if host_port.id == network_node_id {
            continue;
        }
        let edge_id = deterministic_edge_id("hcn", &host_port.id, &network_node_id);
        if result.edges.iter().any(|e| e.id == edge_id) {
            continue;
        }
        result.edges.push(Edge {
            id: edge_id,
            from_port: host_port.id.clone(),
            to_port: network_node_id.clone(),
            direction: Direction::Tx,
            internal: true,
            source: Some(EdgeSource::Hcn),
            confidence: Some(EdgeConfidence::Explicit),
            evidence: Some(EdgeEvidence {
                network_id: Some(network.id.clone()),
                network_name: Some(network.name.clone()).filter(|s| !s.is_empty()),
                endpoint_id: Some(endpoint.id.clone()),
                neighbor_mac: endpoint.mac.clone(),
                observed_at_ms: Some(now),
                ..EdgeEvidence::default()
            }),
            ..Edge::default()
        });
        linked_network_ids.insert(network_node_id.clone());
    }
    result.extra_ports.extend(
        network_ports
            .into_iter()
            .filter(|(id, _)| linked_network_ids.contains(id))
            .map(|(_, port)| port),
    );

    // --- R2: routing table + neighbor resolution ---------------------------
    let mut neighbor_index: HashMap<(u64, String), &NeighborInfo> = HashMap::new();
    for neighbor in &input.neighbors {
        let ip = neighbor.ip.trim().to_string();
        neighbor_index.insert((neighbor.if_luid, ip), neighbor);
    }

    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();
    for route in &input.routes {
        let Some(next_hop) = route
            .next_hop
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if is_unspecified_next_hop(next_hop) {
            continue;
        }
        let egress = match by_luid.get(&route.if_luid).copied() {
            Some(port) if port.online => port,
            _ => continue,
        };
        let Some(neighbor) = neighbor_index
            .get(&(route.if_luid, next_hop.to_string()))
            .copied()
        else {
            continue;
        };
        if !neighbor_state_usable(neighbor.state) {
            continue;
        }
        let Some(mac) = neighbor.mac.as_deref().and_then(normalize_mac) else {
            continue;
        };
        let Some(target) = unique_other_mac_port(&by_mac, &mac, &egress.id) else {
            result.skipped_ambiguous += 1;
            continue;
        };
        if !target.online || target.id == egress.id {
            continue;
        }
        let pair = ordered_pair(&egress.id, &target.id);
        if !seen_pairs.insert(pair.clone()) {
            continue;
        }
        let edge_id = deterministic_edge_id("rn", &pair.0, &pair.1);
        result.edges.push(Edge {
            id: edge_id,
            from_port: egress.id.clone(),
            to_port: target.id.clone(),
            direction: Direction::Tx,
            internal: true,
            source: Some(EdgeSource::RouteNeighbor),
            confidence: Some(EdgeConfidence::ForwardingState),
            evidence: Some(EdgeEvidence {
                route_prefix: Some(route.destination.clone()),
                next_hop: Some(next_hop.to_string()),
                neighbor_mac: Some(mac),
                neighbor_state: Some(format!("{}", neighbor.state)),
                route_if_luid: Some(route.if_luid.to_string()),
                observed_at_ms: Some(now),
                ..EdgeEvidence::default()
            }),
            ..Edge::default()
        });
    }

    result
}

fn unique_mac_port<'a>(by_mac: &'a HashMap<String, Vec<&'a Port>>, mac: &str) -> Option<&'a Port> {
    let group = by_mac.get(mac)?;
    let online: Vec<&Port> = group.iter().copied().filter(|p| p.online).collect();
    match online.len() {
        1 => Some(online[0]),
        _ => None,
    }
}

/// Resolves a neighbor MAC to a local port other than the route egress. When
/// several local ports share the MAC (common for a physical adapter and its
/// host vNIC), prefer the internal virtual port; otherwise ambiguity rejects
/// the match.
fn unique_other_mac_port<'a>(
    by_mac: &'a HashMap<String, Vec<&'a Port>>,
    mac: &str,
    egress_id: &str,
) -> Option<&'a Port> {
    let group = by_mac.get(mac)?;
    let mut candidates: Vec<&Port> = group
        .iter()
        .copied()
        .filter(|p| p.online && p.id != egress_id)
        .collect();
    match candidates.len() {
        0 => None,
        1 => Some(candidates.remove(0)),
        _ => candidates
            .iter()
            .copied()
            .find(|p| p.domain == NetworkDomain::Internal && p.kind != PortKind::Physical),
    }
}

fn ordered_pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

fn deterministic_edge_id(prefix: &str, a: &str, b: &str) -> String {
    let (lo, hi) = ordered_pair(a, b);
    format!("{prefix}:{lo}:{hi}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host_port(id: &str, guid: Option<&str>, mac: Option<&str>, kind: PortKind) -> Port {
        Port {
            id: id.into(),
            kind,
            name: id.into(),
            mac: mac.map(str::to_string),
            domain: NetworkDomain::Internal,
            online: true,
            interface_guid: guid.map(str::to_string),
            ..Port::default()
        }
    }

    #[test]
    fn r1_links_hcn_endpoint_to_guid_aligned_port() {
        let ports = vec![host_port(
            "123456",
            Some("ABCD-1234-9999-0000-111122223333"),
            Some("00-15-5D-01-04-01"),
            PortKind::Vnic,
        )];
        let input = AssociationInput {
            hcn_networks: vec![HcnNetworkInfo {
                id: "net-guid".into(),
                name: "ArgusSwitch".into(),
                ..Default::default()
            }],
            hcn_endpoints: vec![HcnEndpointInfo {
                id: "ep1".into(),
                network_id: "net-guid".into(),
                mac: Some("00-15-5D-01-04-01".into()),
                interface_guid: Some("{abcd1234-9999-0000-1111-22223333}".into()),
                ..Default::default()
            }],
            observed_at_ms: 42,
            ..Default::default()
        };
        let result = build_associations(&input, &ports);
        assert_eq!(result.extra_ports.len(), 1);
        assert_eq!(result.extra_ports[0].id, "hcn:network:net-guid");
        assert_eq!(result.edges.len(), 1);
        let edge = &result.edges[0];
        assert_eq!(edge.source, Some(EdgeSource::Hcn));
        assert_eq!(edge.confidence, Some(EdgeConfidence::Explicit));
        assert_eq!(edge.from_port, "123456");
        assert_eq!(edge.to_port, "hcn:network:net-guid");
        assert_eq!(
            edge.evidence.as_ref().unwrap().network_name.as_deref(),
            Some("ArgusSwitch")
        );
    }

    #[test]
    fn r1_falls_back_to_authoritative_endpoint_mac() {
        let ports = vec![host_port("77", None, Some("00155D010409"), PortKind::Vnic)];
        let input = AssociationInput {
            hcn_networks: vec![HcnNetworkInfo {
                id: "n".into(),
                ..Default::default()
            }],
            hcn_endpoints: vec![HcnEndpointInfo {
                id: "e".into(),
                network_id: "n".into(),
                mac: Some("00-15-5D-01-04-09".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let result = build_associations(&input, &ports);
        assert_eq!(result.edges.len(), 1);
    }

    #[test]
    fn r1_network_without_resolved_endpoint_adds_no_orphan_node() {
        // Enumerated network but no endpoint at all.
        let input = AssociationInput {
            hcn_networks: vec![HcnNetworkInfo {
                id: "net-guid".into(),
                name: "ArgusSwitch".into(),
                ..Default::default()
            }],
            observed_at_ms: 42,
            ..Default::default()
        };
        let result = build_associations(&input, &[]);
        assert!(result.edges.is_empty());
        assert!(result.extra_ports.is_empty());

        // Endpoint exists but matches no local port: still no orphan node.
        let input = AssociationInput {
            hcn_networks: vec![HcnNetworkInfo {
                id: "net-guid".into(),
                name: "ArgusSwitch".into(),
                ..Default::default()
            }],
            hcn_endpoints: vec![HcnEndpointInfo {
                id: "ep-x".into(),
                network_id: "net-guid".into(),
                mac: Some("00-15-5D-01-04-FF".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let result = build_associations(&input, &[]);
        assert!(result.edges.is_empty());
        assert!(result.extra_ports.is_empty());
    }

    #[test]
    fn r2_links_route_egress_to_neighbor_mac_port() {
        let ports = vec![
            host_port("100", None, Some("00-15-5D-0A-00-01"), PortKind::Veth),
            host_port("200", None, Some("00-15-5D-0A-00-10"), PortKind::Vnic),
        ];
        let input = AssociationInput {
            routes: vec![RouteInfo {
                if_luid: 100,
                destination: "192.0.2.0/24".into(),
                next_hop: Some("192.0.2.10".into()),
            }],
            neighbors: vec![NeighborInfo {
                if_luid: 100,
                ip: "192.0.2.10".into(),
                mac: Some("00-15-5D-0A-00-10".into()),
                state: 5,
            }],
            observed_at_ms: 7,
            ..Default::default()
        };
        let result = build_associations(&input, &ports);
        assert_eq!(result.edges.len(), 1);
        let edge = &result.edges[0];
        assert_eq!(edge.source, Some(EdgeSource::RouteNeighbor));
        assert_eq!(edge.confidence, Some(EdgeConfidence::ForwardingState));
        assert_eq!(edge.from_port, "100");
        assert_eq!(edge.to_port, "200");
        let ev = edge.evidence.as_ref().unwrap();
        assert_eq!(ev.route_prefix.as_deref(), Some("192.0.2.0/24"));
        assert_eq!(ev.next_hop.as_deref(), Some("192.0.2.10"));
        assert_eq!(ev.observed_at_ms, Some(7));
    }

    #[test]
    fn r2_rejects_incomplete_neighbor_and_unspecified_next_hop() {
        let ports = vec![
            host_port("100", None, Some("AA-BB-CC-00-00-01"), PortKind::Veth),
            host_port("200", None, Some("AA-BB-CC-00-00-02"), PortKind::Vnic),
        ];
        let input = AssociationInput {
            routes: vec![
                RouteInfo {
                    if_luid: 100,
                    destination: "0.0.0.0/0".into(),
                    next_hop: Some("0.0.0.0".into()),
                },
                RouteInfo {
                    if_luid: 100,
                    destination: "198.51.100.0/24".into(),
                    next_hop: Some("198.51.100.9".into()),
                },
            ],
            neighbors: vec![NeighborInfo {
                if_luid: 100,
                ip: "198.51.100.9".into(),
                mac: Some("AA-BB-CC-00-00-02".into()),
                state: 1, // Incomplete
            }],
            ..Default::default()
        };
        let result = build_associations(&input, &ports);
        assert!(result.edges.is_empty());
    }

    #[test]
    fn same_mac_clue_alone_never_creates_edge() {
        let ports = vec![
            host_port("1", None, Some("AA-BB-CC-DD-EE-FF"), PortKind::Physical),
            host_port("2", None, Some("AA-BB-CC-DD-EE-FF"), PortKind::Vnic),
        ];
        let result = build_associations(&AssociationInput::default(), &ports);
        assert!(result.edges.is_empty());
        assert!(result.extra_ports.is_empty());
    }

    #[test]
    fn duplicate_routes_produce_one_stable_edge_id() {
        let ports = vec![
            host_port("100", None, Some("AA-00-00-00-00-01"), PortKind::Veth),
            host_port("200", None, Some("AA-00-00-00-00-02"), PortKind::Vnic),
        ];
        let mut input = AssociationInput {
            neighbors: vec![NeighborInfo {
                if_luid: 100,
                ip: "198.51.100.2".into(),
                mac: Some("AA-00-00-00-00-02".into()),
                state: 6,
            }],
            ..Default::default()
        };
        for prefix in ["192.0.2.0/24", "198.51.100.0/24", "203.0.113.0/24"] {
            input.routes.push(RouteInfo {
                if_luid: 100,
                destination: prefix.into(),
                next_hop: Some("198.51.100.2".into()),
            });
        }
        let first = build_associations(&input, &ports);
        assert_eq!(first.edges.len(), 1);
        assert_eq!(first.edges[0].id, "rn:100:200");
        // Rebuilding yields the same id and ordering.
        let second = build_associations(&input, &ports);
        assert_eq!(second.edges[0].id, first.edges[0].id);
    }
}
