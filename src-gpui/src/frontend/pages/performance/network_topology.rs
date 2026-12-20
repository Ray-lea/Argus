//! Read-only port topology canvas: observed adapters now, verified edges when
//! a forwarding source provides them. No connection is inferred from MAC
//! equality or from interface counters.

use super::super::super::*;
use super::missing;
use argus_core::network_topology::{
    MAX_TRACKED_FLOWS, Port, PortKind, TopologyLayout, TopologySnapshot,
};
use argus_view_logic::network_topology::{
    CANVAS_PADDING, EdgeRole, FLOW_VIEW_LIMIT, MAX_ZOOM, MIN_ZOOM, NODE_HEIGHT, NODE_WIDTH,
    edge_role, edge_style, edge_width, evidence_summary, fit_zoom, merged_layout, protocol_label,
    snap_coordinate, top_flows,
};
use state::TopologyDrag;
use widgets::Tone;

const CANVAS_HEIGHT: f32 = 430.;
const PREF_LAYOUT: &str = "networkTopologyLayout";
const PREF_ENABLED: &str = "networkTopology";
/// Visible grid spacing in logical (unzoomed) coordinates; the snap step is 8
/// so every 5th grid line coincides with `snap_coordinate`.
const GRID_VISIBLE: f64 = 40.0;
/// External download page, opened only by an explicit button click.
const WIRESHARK_WEBSITE: &str = "https://www.wireshark.org/";
/// Built-in Windows Security center protocol. Opens the app home rather than
/// a deep firewall page whose target differs across Windows builds.
const WINDOWS_SECURITY_URI: &str = "windowsdefender://";

fn rate_text(rate: Option<f64>, bits: bool) -> (String, Option<String>) {
    match rate {
        Some(rate) => {
            let (value, unit) = super::split(charts::net_rate(rate, bits));
            (value, unit)
        }
        None => (missing(), None),
    }
}

fn port_kind(kind: PortKind) -> String {
    let key = match kind {
        PortKind::Physical => "physical",
        PortKind::Vnic => "vnic",
        PortKind::Veth => "veth",
        PortKind::SwitchPort => "switchPort",
        PortKind::RouteIf => "routeIf",
        PortKind::Tunnel => "tunnel",
        PortKind::Unknown => "unknown",
    };
    label(&format!("performance.network.topologyKind.{key}"))
}

/// Localized product name for known catalog ids. An unknown forward-compatible
/// id falls back to the vendor proper name carried by the core product.
/// Explicit mapping is required because product casing is not title case
/// (`tinywall` -> `TinyWall`, not `Tinywall`).
fn firewall_product_name(product: &argus_core::firewall_center::FirewallProduct) -> String {
    let key = match product.id.as_str() {
        "defender" => "performance.firewallCenter.productDefender",
        "simplewall" => "performance.firewallCenter.productSimplewall",
        "tinywall" => "performance.firewallCenter.productTinyWall",
        "portmaster" => "performance.firewallCenter.productPortmaster",
        _ => return product.display_name.clone(),
    };
    label(key)
}

impl Desktop {
    pub(super) fn network_view_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let topology = self.perf.network_topology;
        let button = |this: &Desktop, id: &'static str, text: String, selected: bool| {
            this.btn_small(
                id,
                text,
                None,
                if selected { Tone::Accent } else { Tone::Plain },
            )
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                button(
                    self,
                    "network-page-performance",
                    label("performance.network.viewPerformance"),
                    !topology,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_network_topology(false, cx);
                })),
            )
            .child(
                button(
                    self,
                    "network-page-topology",
                    label("performance.network.viewTopology"),
                    topology,
                )
                .when(self.options.test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "network-page-topology",
                        self.nav.anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_network_topology(true, cx);
                })),
            )
            .into_any_element()
    }

    fn set_network_topology(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.perf.network_topology != enabled {
            self.perf.network_topology = enabled;
            self.perf.topology_drag = None;
            self.prefs.set(PREF_ENABLED, enabled);
        }
        cx.notify();
    }

    fn merge_topology_layout(&mut self) {
        if let Some(snapshot) = self.snapshot.as_deref() {
            self.perf.topology_layout = merged_layout(
                &snapshot.hardware.topology.ports,
                &self.perf.topology_layout,
            );
        }
    }

    fn save_topology_layout(&mut self) {
        self.merge_topology_layout();
        self.perf.topology_layout = self.perf.topology_layout.clone().normalized();
        self.prefs.set(PREF_LAYOUT, &self.perf.topology_layout);
    }

    fn save_topology_view(&mut self) {
        self.prefs.set(PREF_LAYOUT, &self.perf.topology_layout);
    }

    fn set_topology_zoom(&mut self, factor: f64, cx: &mut Context<Self>) {
        self.merge_topology_layout();
        let zoom = self.perf.topology_layout.zoom;
        self.perf.topology_layout.zoom = (zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.save_topology_view();
        cx.notify();
    }

    fn fit_topology_canvas(
        &mut self,
        viewport_width: f32,
        viewport_height: f32,
        cx: &mut Context<Self>,
    ) {
        self.merge_topology_layout();
        let nodes = &self.perf.topology_layout.nodes;
        let Some((width, height)) = nodes
            .iter()
            .map(|node| (node.x + NODE_WIDTH, node.y + NODE_HEIGHT))
            .reduce(|(right, bottom), (next_right, next_bottom)| {
                (right.max(next_right), bottom.max(next_bottom))
            })
        else {
            return;
        };
        self.perf.topology_layout.zoom = fit_zoom(
            width,
            height,
            f64::from(viewport_width),
            f64::from(viewport_height),
        );
        self.save_topology_view();
        self.perf.topology_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn topology_stat(
        &self,
        title: String,
        rx: Option<f64>,
        tx: Option<f64>,
        bits: bool,
        send_label: bool,
    ) -> AnyElement {
        let (value, unit) = rate_text(rx, bits);
        let note = if send_label {
            let (send, send_unit) = rate_text(tx, bits);
            Some(format!(
                "{} {send}{}",
                label("performance.network.send"),
                send_unit.map(|unit| format!(" {unit}")).unwrap_or_default()
            ))
        } else {
            None
        };
        self.stat(title, value, unit, note)
    }

    /// A firewall figure. Event counts arrive from the audit log; a byte rate
    /// is shown instead when a kernel source provides one.
    fn firewall_stat(
        &self,
        title: String,
        byte_rate: Option<f64>,
        event_rate: Option<f64>,
        bits: bool,
    ) -> AnyElement {
        match event_rate {
            Some(rate) => self.stat(
                title,
                format!("{rate:.1}"),
                Some(label("performance.network.eventsPerSecond")),
                None,
            ),
            None => self.topology_stat(title, byte_rate, None, bits, false),
        }
    }

    pub(super) fn topology_view(
        &mut self,
        snapshot: &TopologySnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.merge_topology_layout();
        let p = self.nav.palette;
        let bits = self.net_bits();
        let totals = snapshot.totals();
        let stats = vec![
            self.topology_stat(
                label("performance.network.physicalTotal"),
                totals.physical.rx,
                totals.physical.tx,
                bits,
                true,
            ),
            self.topology_stat(
                label("performance.network.allPortsTotal"),
                totals.all_ports.rx,
                totals.all_ports.tx,
                bits,
                true,
            ),
            self.topology_stat(
                label("performance.network.machineTotal"),
                totals.machine.tx,
                None,
                bits,
                false,
            ),
            self.firewall_stat(
                label("performance.network.admittedTotal"),
                snapshot.firewall.admitted_rate,
                snapshot.firewall.admitted_hits_rate,
                bits,
            ),
            self.firewall_stat(
                label("performance.network.blockedTotal"),
                snapshot.firewall.blocked_rate,
                snapshot.firewall.blocked_hits_rate,
                bits,
            ),
        ];
        let layout = merged_layout(&snapshot.ports, &self.perf.topology_layout);
        let canvas = self.topology_canvas(snapshot, &layout, window, cx);
        let zoom = layout.zoom;
        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(6.))
            .child(self.network_view_controls(cx))
            .child(div().w(px(4.)))
            .child(
                self.btn_small_icon_named(
                    "topology-zoom-out",
                    label("performance.network.zoomOut"),
                    "MinusIcon",
                    14.,
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_topology_zoom(1.0 / 1.25, cx);
                })),
            )
            .child(
                div()
                    .min_w(px(44.))
                    .text_center()
                    .text_size(theme::font(11.))
                    .text_color(p.muted)
                    .child(format!("{:.0}%", zoom * 100.)),
            )
            .child(
                self.btn_small_icon_named(
                    "topology-zoom-in",
                    label("performance.network.zoomIn"),
                    "PlusIcon",
                    14.,
                    Tone::Plain,
                )
                .when(self.options.test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "topology-zoom-in",
                        self.nav.anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_topology_zoom(1.25, cx);
                })),
            )
            .child(
                self.btn_small(
                    "topology-fit-canvas",
                    label("performance.network.fitCanvas"),
                    Some("MaximizeIcon"),
                    Tone::Plain,
                )
                .when(self.options.test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "topology-fit-canvas",
                        self.nav.anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    let bounds = this.perf.topology_scroll.bounds().size;
                    let width = f32::from(bounds.width);
                    let height = f32::from(bounds.height);
                    this.fit_topology_canvas(
                        if width > 0. { width } else { 480. },
                        if height > 0. { height } else { CANVAS_HEIGHT },
                        cx,
                    );
                })),
            )
            .child(
                self.btn_small(
                    "topology-reset-layout",
                    label("performance.network.resetLayout"),
                    Some("LayoutDashboardIcon"),
                    Tone::Plain,
                )
                .when(self.options.test, |button| {
                    button.child(crate::frontend::layout::anchor_probe(
                        "topology-reset-layout",
                        self.nav.anchors.clone(),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.perf.topology_layout = TopologyLayout::default();
                    this.prefs.set(PREF_LAYOUT, &this.perf.topology_layout);
                    this.perf.topology_selected.clear();
                    this.perf.topology_drag = None;
                    cx.notify();
                })),
            );
        vec![
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_x(px(12.))
                .gap_y(px(8.))
                .mb(px(14.))
                .child(
                    div()
                        .text_size(theme::font_dimension("pageTitleSize"))
                        .font_weight(theme::LABEL_WEIGHT)
                        .child(label("performance.network.topologyTitle")),
                )
                .child(controls)
                .into_any_element(),
            if snapshot.stale {
                div()
                    .mb(px(10.))
                    .text_size(theme::font(11.5))
                    .text_color(p.danger)
                    .child(label("performance.network.stale"))
                    .into_any_element()
            } else if !snapshot.source_aligned && snapshot.ts != 0 {
                div()
                    .mb(px(10.))
                    .text_size(theme::font(11.5))
                    .text_color(p.danger)
                    .child(label("performance.network.sourceNotAligned"))
                    .into_any_element()
            } else {
                div().into_any_element()
            },
            canvas,
            div()
                .mt(px(8.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(10.))
                .gap_y(px(2.))
                .text_size(theme::font(11.5))
                .text_color(p.faint)
                .child(if snapshot.edges.is_empty() {
                    label("performance.network.noVerifiedEdges")
                } else {
                    tr!(
                        "performance.network.edgeCount",
                        count = snapshot.edges.len()
                    )
                })
                .when(!snapshot.edges.is_empty(), |row| {
                    let summary = evidence_summary(snapshot);
                    row.child(div().child(tr!(
                        "performance.network.edgeProvenanceSummary",
                        hcn = summary.hcn_edges,
                        forwarding = summary.forwarding_edges,
                    )))
                })
                .into_any_element(),
            self.topology_edge_evidence(snapshot),
            div()
                .mt(px(4.))
                .text_size(theme::font(11.5))
                .text_color(p.faint)
                .child(if snapshot.paths.is_empty() {
                    label("performance.network.noPaths")
                } else {
                    tr!(
                        "performance.network.pathCount",
                        count = snapshot.paths.len()
                    )
                })
                .into_any_element(),
            {
                let firewall = snapshot.firewall;
                if !firewall.has_data() {
                    div()
                        .mt(px(4.))
                        .text_size(theme::font(11.5))
                        .text_color(p.faint)
                        .child(label("performance.network.noFirewall"))
                        .into_any_element()
                } else {
                    let hits = firewall
                        .hits
                        .map(|value| value.to_string())
                        .unwrap_or_else(missing);
                    let admitted = firewall
                        .admitted_hits
                        .map(|value| value.to_string())
                        .unwrap_or_else(missing);
                    let blocked = firewall
                        .blocked_hits
                        .map(|value| value.to_string())
                        .unwrap_or_else(missing);
                    let mut line = div()
                        .mt(px(4.))
                        .text_size(theme::font(11.5))
                        .text_color(p.faint)
                        .child(tr!(
                            "performance.network.firewallSummary",
                            hits = hits,
                            admitted = admitted,
                            blocked = blocked,
                        ));
                    if let Some(ratio) = firewall.conservation_ratio() {
                        let color = if (ratio - 1.0).abs() > 0.05 {
                            p.danger
                        } else {
                            p.faint
                        };
                        line = line.child(div().text_color(color).child(tr!(
                            "performance.network.firewallConservation",
                            ratio = format!("{ratio:.2}"),
                        )));
                    }
                    line.into_any_element()
                }
            },
            self.topology_flows_panel(snapshot, bits),
            self.topology_analysis_panel(cx),
            self.topology_firewall_center_panel(cx),
            self.perf_stats(stats, Vec::new(), false, window),
        ]
    }

    /// Auditable list of authoritative edges: provenance tag, endpoint names
    /// and the source-specific evidence (HCN network name or route next hop).
    /// This is the accessible textual counterpart of the canvas strokes.
    fn topology_edge_evidence(&self, snapshot: &TopologySnapshot) -> AnyElement {
        let p = self.nav.palette;
        let names: std::collections::HashMap<&str, &str> = snapshot
            .ports
            .iter()
            .map(|port| (port.id.as_str(), port.name.as_str()))
            .collect();
        let mut list = div()
            .id("topology-edge-evidence")
            .mt(px(6.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .max_h(px(132.))
            .overflow_y_scroll()
            .pr(px(4.));
        if snapshot.edges.is_empty() {
            return list.into_any_element();
        }
        for edge in snapshot.edges.iter().take(12) {
            let role = edge_role(edge);
            let (tag_key, tag_color) = match role {
                EdgeRole::ExplicitNetwork => ("performance.network.edgeSourceHcn", p.network),
                EdgeRole::ForwardingState => ("performance.network.edgeSourceRouteNeighbor", p.io),
                EdgeRole::Unspecified => ("performance.network.edgeSourceUnknown", p.faint),
            };
            let from = names
                .get(edge.from_port.as_str())
                .copied()
                .unwrap_or(edge.from_port.as_str());
            let to = names
                .get(edge.to_port.as_str())
                .copied()
                .unwrap_or(edge.to_port.as_str());
            let evidence_text = edge.evidence.as_ref().and_then(|evidence| {
                if let Some(name) = evidence
                    .network_name
                    .as_deref()
                    .filter(|name| !name.is_empty())
                {
                    return Some(name.to_owned());
                }
                match (
                    evidence.route_prefix.as_deref(),
                    evidence.next_hop.as_deref(),
                ) {
                    (Some(prefix), Some(hop)) if !prefix.is_empty() => {
                        Some(format!("{prefix} → {hop}"))
                    }
                    (Some(prefix), _) if !prefix.is_empty() => Some(prefix.to_owned()),
                    _ => None,
                }
            });
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(8.))
                .gap_y(px(2.))
                .text_size(theme::font(11.));
            row = row.child(
                div()
                    .flex_none()
                    .rounded(px(4.))
                    .px(px(6.))
                    .py(px(1.))
                    .bg(tag_color.opacity(0.14))
                    .text_color(tag_color)
                    .child(label(tag_key)),
            );
            row = row.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(p.ink)
                    .child(format!("{from} → {to}")),
            );
            if let Some(detail) = evidence_text {
                row = row.child(div().min_w_0().truncate().text_color(p.faint).child(detail));
            }
            list = list.child(row);
        }
        if snapshot.edges.len() > 12 {
            list = list.child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(tr!(
                        "performance.network.edgeEvidenceMore",
                        count = snapshot.edges.len() - 12
                    )),
            );
        }
        list.into_any_element()
    }

    /// Bounded Top-N table of decoded five-tuple flows. Rows are rebuilt from
    /// each fresh snapshot; the view never persists per-flow state.
    fn topology_flows_panel(&self, snapshot: &TopologySnapshot, bits: bool) -> AnyElement {
        let p = self.nav.palette;
        let ranked = top_flows(&snapshot.flows, FLOW_VIEW_LIMIT);
        let mut panel = div()
            .mt(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke.opacity(0.7))
            .bg(p.layer.opacity(0.5))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(6.));
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_x(px(8.))
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.ink)
                        .child(tr!(
                            "performance.network.flowPanelTitle",
                            count = snapshot.flows.len()
                        )),
                )
                .child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(p.faint)
                        .child(label("performance.network.flowPanelHint")),
                ),
        );
        if ranked.is_empty() {
            panel = panel.child(
                div()
                    .py(px(6.))
                    .text_size(theme::font(11.5))
                    .text_color(p.faint)
                    .child(label("performance.network.flowEmpty")),
            );
            return panel.into_any_element();
        }

        // Fixed-width columns keep header and rows aligned without a table
        // widget; the endpoint column flexes and truncates.
        let columns = div()
            .flex()
            .items_center()
            .gap_x(px(8.))
            .text_size(theme::font(10.5))
            .text_color(p.faint)
            .child(
                div()
                    .w(px(150.))
                    .flex_none()
                    .child(label("connections.column.process")),
            )
            .child(
                div()
                    .w(px(42.))
                    .flex_none()
                    .child(label("connections.column.protocol")),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(label("performance.network.flowColEndpoints")),
            )
            .child(
                div()
                    .w(px(86.))
                    .flex_none()
                    .text_right()
                    .child(label("performance.network.receive")),
            )
            .child(
                div()
                    .w(px(86.))
                    .flex_none()
                    .text_right()
                    .child(label("performance.network.send")),
            );
        panel = panel.child(columns);

        let mut rows = div()
            .id("topology-flows-scroll")
            .flex()
            .flex_col()
            .max_h(px(196.))
            .overflow_y_scroll();
        for flow in &ranked {
            let (recv_value, recv_unit) = rate_text(flow.recv_rate, bits);
            let (sent_value, sent_unit) = rate_text(flow.sent_rate, bits);
            let process = flow
                .process_name
                .clone()
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| format!("PID {}", flow.key.pid));
            let protocol = protocol_label(flow.key.proto)
                .map(str::to_owned)
                .unwrap_or_else(|| flow.key.proto.to_string());
            let endpoints = format!(
                "{}:{} → {}:{}",
                flow.key.local_ip, flow.key.local_port, flow.key.remote_ip, flow.key.remote_port
            );
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_x(px(8.))
                    .py(px(2.))
                    .border_b_1()
                    .border_color(p.stroke.opacity(0.4))
                    .text_size(theme::font(11.))
                    .child(
                        div()
                            .w(px(150.))
                            .flex_none()
                            .truncate()
                            .text_color(p.ink)
                            .child(process),
                    )
                    .child(
                        div()
                            .w(px(42.))
                            .flex_none()
                            .text_color(p.io)
                            .child(protocol),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(p.muted)
                            .child(endpoints),
                    )
                    .child(
                        div()
                            .w(px(86.))
                            .flex_none()
                            .text_right()
                            .text_color(p.muted)
                            .child(Self::rate_cell(recv_value, recv_unit)),
                    )
                    .child(
                        div()
                            .w(px(86.))
                            .flex_none()
                            .text_right()
                            .text_color(p.muted)
                            .child(Self::rate_cell(sent_value, sent_unit)),
                    ),
            );
        }
        panel = panel.child(rows);
        if snapshot.flow_truncated || snapshot.flows.len() > FLOW_VIEW_LIMIT {
            panel = panel.child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(tr!(
                        "performance.network.flowTruncated",
                        shown = ranked.len(),
                        cap = MAX_TRACKED_FLOWS,
                    )),
            );
        }
        panel.into_any_element()
    }

    /// Offline capture analysis card. Packet and conversation rows come only
    /// from decoded file facts; Wireshark receives a typed five-tuple filter.
    /// Nothing here creates topology edges.
    fn topology_analysis_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let analysis = &self.perf.network_analysis;
        let mut panel = div()
            .id("topology-analysis-panel")
            .mt(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke.opacity(0.7))
            .bg(p.layer.opacity(0.5))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(6.));
        let toggle_text = if analysis.expanded {
            label("performance.network.analysisCollapse")
        } else {
            label("performance.network.analysisExpand")
        };
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_x(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .text_color(p.ink)
                                .child(label("performance.network.analysisTitle")),
                        )
                        .child(
                            div()
                                .text_size(theme::font(10.5))
                                .text_color(p.faint)
                                .child(label("performance.network.analysisHint")),
                        ),
                )
                .child(
                    self.btn_small("network-analysis-toggle", toggle_text, None, Tone::Plain)
                        .when(self.options.test, |button| {
                            button.child(crate::frontend::layout::anchor_probe(
                                "network-analysis-toggle",
                                self.nav.anchors.clone(),
                            ))
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_network_analysis(window, cx);
                        })),
                ),
        );
        if !analysis.expanded {
            let brief = if analysis.detecting {
                label("performance.network.analysisDetecting")
            } else if analysis
                .install
                .as_ref()
                .is_some_and(|install| install.gui_available())
            {
                label("performance.network.analysisReady")
            } else if analysis.detect_attempted {
                label("performance.network.analysisMissing")
            } else {
                label("performance.network.analysisDetectIdle")
            };
            return panel
                .child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(p.faint)
                        .child(brief),
                )
                .into_any_element();
        }

        let status = if analysis.detecting {
            label("performance.network.analysisDetecting")
        } else if let Some(install) = analysis.install.as_ref() {
            if let Some(version) = install.version.as_deref().filter(|value| !value.is_empty()) {
                tr!(
                    "performance.network.analysisReadyVersion",
                    version = version.to_string()
                )
            } else if install.gui_available() {
                label("performance.network.analysisReady")
            } else {
                label("performance.network.analysisTsharkOnly")
            }
        } else {
            label("performance.network.analysisMissing")
        };
        let can_gui = analysis
            .install
            .as_ref()
            .is_some_and(|install| install.gui_available());
        let mut detect_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(8.))
            .gap_y(px(4.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_size(theme::font(11.))
                    .text_color(p.muted)
                    .child(status),
            );
        if can_gui {
            detect_row = detect_row.child(
                self.btn_small(
                    "network-analysis-open-wireshark",
                    label("performance.network.analysisOpenWireshark"),
                    None,
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.launch_wireshark(None, cx);
                })),
            );
        } else {
            detect_row = detect_row.child(
                self.btn_small(
                    "network-analysis-wireshark-website",
                    label("performance.network.analysisWebsite"),
                    None,
                    Tone::Plain,
                )
                .on_click(cx.listener(|_this, _, _, cx| {
                    cx.background_executor()
                        .spawn(async {
                            let _ = crate::shell::open_url(WIRESHARK_WEBSITE);
                        })
                        .detach();
                })),
            );
            detect_row = detect_row.child(
                self.btn_small(
                    "network-analysis-retry-detect",
                    label("performance.network.analysisRetryDetect"),
                    None,
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.perf.network_analysis.detect_attempted = false;
                    this.ensure_wireshark_detection(window, cx);
                })),
            );
        }
        panel = panel.child(detect_row);

        let mut actions = div().flex().flex_wrap().items_center().gap(px(6.));
        actions = actions.child(
            self.btn_small(
                "network-analysis-open-file",
                label("performance.network.analysisOpenCapture"),
                None,
                Tone::Accent,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_analysis_capture(window, cx);
            })),
        );
        actions = actions.child(
            self.btn_small(
                "network-analysis-load-sample",
                label("performance.network.analysisLoadSample"),
                None,
                Tone::Plain,
            )
            .when(self.options.test, |button| {
                button.child(crate::frontend::layout::anchor_probe(
                    "network-analysis-load-sample",
                    self.nav.anchors.clone(),
                ))
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.load_sample_capture(window, cx);
            })),
        );
        if analysis.loading {
            actions = actions.child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(label("performance.network.analysisLoading")),
            );
        }
        panel = panel.child(actions);

        if let Some(error) = analysis.error.as_ref() {
            panel = panel.child(
                div()
                    .rounded(px(4.))
                    .px(px(8.))
                    .py(px(4.))
                    .text_size(theme::font(10.5))
                    .text_color(p.danger)
                    .child(tr!(
                        "performance.network.analysisError",
                        error = error.clone()
                    )),
            );
        }

        if let Some(summary) = analysis.summary.as_ref() {
            panel = panel.child(self.analysis_summary_block(summary, cx));
        } else {
            panel = panel.child(
                div()
                    .py(px(6.))
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("performance.network.analysisNoCapture")),
            );
        }

        panel = panel.child(self.analysis_pktmon_block());
        panel.into_any_element()
    }

    fn analysis_summary_block(
        &self,
        summary: &argus_core::network_analysis::CaptureSummary,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let tab = self.perf.network_analysis.tab;
        let can_analyze = self
            .perf
            .network_analysis
            .install
            .as_ref()
            .is_some_and(|install| install.gui_available())
            && self.perf.network_analysis.file_path.is_some();
        let mut block = div().flex().flex_col().gap(px(6.));
        block = block.child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(10.))
                .gap_y(px(2.))
                .text_size(theme::font(10.5))
                .text_color(p.faint)
                .child(tr!(
                    "performance.network.analysisSummary",
                    format = summary.format.clone(),
                    shown = summary.packet_count,
                    total = summary.total_packets,
                    conversations = summary.conversations.len()
                )),
        );
        if summary.truncated || summary.packet_count < summary.total_packets {
            block = block.child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(p.danger)
                    .child(tr!(
                        "performance.network.analysisTruncated",
                        shown = summary.packet_count,
                        total = summary.total_packets
                    )),
            );
        }
        block = block.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(self.analysis_tab_button(
                    "network-analysis-tab-packets",
                    label("performance.network.analysisTabPackets"),
                    tab == state::NetworkAnalysisTab::Packets,
                    state::NetworkAnalysisTab::Packets,
                    cx,
                ))
                .child(self.analysis_tab_button(
                    "network-analysis-tab-conversations",
                    label("performance.network.analysisTabConversations"),
                    tab == state::NetworkAnalysisTab::Conversations,
                    state::NetworkAnalysisTab::Conversations,
                    cx,
                )),
        );
        match tab {
            state::NetworkAnalysisTab::Packets => {
                block = block.child(self.analysis_packets_table(summary));
            }
            state::NetworkAnalysisTab::Conversations => {
                block = block.child(self.analysis_conversations_table(summary, can_analyze, cx));
            }
        }
        block.into_any_element()
    }

    fn analysis_tab_button(
        &self,
        id: &'static str,
        text: String,
        selected: bool,
        tab: state::NetworkAnalysisTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.btn_small(
            id,
            text,
            None,
            if selected { Tone::Accent } else { Tone::Plain },
        )
        .when(self.options.test, |button| {
            button.child(crate::frontend::layout::anchor_probe(
                id,
                self.nav.anchors.clone(),
            ))
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.perf.network_analysis.tab = tab;
            cx.notify();
        }))
        .into_any_element()
    }

    fn analysis_packets_table(
        &self,
        summary: &argus_core::network_analysis::CaptureSummary,
    ) -> AnyElement {
        let p = self.nav.palette;
        let base_ms = summary
            .packets
            .first()
            .map(|packet| packet.timestamp_ms)
            .unwrap_or(0);
        let header = div()
            .flex()
            .items_center()
            .gap_x(px(8.))
            .text_size(theme::font(10.5))
            .text_color(p.faint)
            .child(
                div()
                    .w(px(40.))
                    .flex_none()
                    .child(label("performance.network.analysisColIndex")),
            )
            .child(
                div()
                    .w(px(76.))
                    .flex_none()
                    .child(label("performance.network.analysisColTime")),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(label("performance.network.analysisColSource")),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(label("performance.network.analysisColDestination")),
            )
            .child(
                div()
                    .w(px(52.))
                    .flex_none()
                    .child(label("performance.network.analysisColProtocol")),
            )
            .child(
                div()
                    .w(px(64.))
                    .flex_none()
                    .text_right()
                    .child(label("performance.network.analysisColLength")),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(label("performance.network.analysisColInfo")),
            );
        let mut rows = div()
            .id("network-analysis-packets-scroll")
            .flex()
            .flex_col()
            .max_h(px(220.))
            .overflow_y_scroll();
        if summary.packets.is_empty() {
            rows = rows.child(
                div()
                    .py(px(6.))
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("performance.network.analysisPacketsEmpty")),
            );
        }
        for packet in &summary.packets {
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_x(px(8.))
                    .py(px(2.))
                    .border_b_1()
                    .border_color(p.stroke.opacity(0.4))
                    .text_size(theme::font(11.))
                    .child(
                        div()
                            .w(px(40.))
                            .flex_none()
                            .text_color(p.faint)
                            .child(packet.index.to_string()),
                    )
                    .child(
                        div()
                            .w(px(76.))
                            .flex_none()
                            .text_color(p.faint)
                            .child(capture_time_text(packet.timestamp_ms, base_ms)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(p.ink)
                            .child(endpoint_with_port(&packet.source, packet.src_port)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(p.ink)
                            .child(endpoint_with_port(&packet.destination, packet.dst_port)),
                    )
                    .child(
                        div()
                            .w(px(52.))
                            .flex_none()
                            .text_color(p.io)
                            .child(packet.protocol.clone()),
                    )
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .text_right()
                            .text_color(p.muted)
                            .child(
                                argus_view_logic::units::ByteUnit::current()
                                    .size(packet.length as f64),
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(p.muted)
                            .child(packet.info.clone()),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(header)
            .child(rows)
            .into_any_element()
    }

    fn analysis_conversations_table(
        &self,
        summary: &argus_core::network_analysis::CaptureSummary,
        can_analyze: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let header = div()
            .flex()
            .items_center()
            .gap_x(px(8.))
            .text_size(theme::font(10.5))
            .text_color(p.faint)
            .child(
                div()
                    .w(px(52.))
                    .flex_none()
                    .child(label("performance.network.analysisColProtocol")),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(label("performance.network.analysisConvEndpointA")),
            )
            .child(div().w(px(16.)).flex_none().text_center().child("↔"))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(label("performance.network.analysisConvEndpointB")),
            )
            .child(
                div()
                    .w(px(56.))
                    .flex_none()
                    .text_right()
                    .child(label("performance.network.analysisConvPackets")),
            )
            .child(
                div()
                    .w(px(64.))
                    .flex_none()
                    .text_right()
                    .child(label("performance.network.analysisConvBytes")),
            )
            .child(div().w(px(96.)).flex_none());
        let mut rows = div()
            .id("network-analysis-conversations-scroll")
            .flex()
            .flex_col()
            .max_h(px(220.))
            .overflow_y_scroll();
        if summary.conversations.is_empty() {
            rows = rows.child(
                div()
                    .py(px(6.))
                    .text_size(theme::font(11.))
                    .text_color(p.faint)
                    .child(label("performance.network.analysisConversationsEmpty")),
            );
        }
        for (index, conversation) in summary.conversations.iter().enumerate() {
            let analyze = self
                .btn_small(
                    format!("network-analysis-conv-ws-{index}"),
                    label("performance.network.analysisConvAnalyze"),
                    None,
                    Tone::Plain,
                )
                .disabled(!can_analyze)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let filter = this
                        .perf
                        .network_analysis
                        .summary
                        .as_ref()
                        .and_then(|summary| summary.conversations.get(index))
                        .and_then(|conversation| conversation.display_filter.clone());
                    this.launch_wireshark(filter, cx);
                }));
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_x(px(8.))
                    .py(px(2.))
                    .border_b_1()
                    .border_color(p.stroke.opacity(0.4))
                    .text_size(theme::font(11.))
                    .child(
                        div()
                            .w(px(52.))
                            .flex_none()
                            .text_color(p.io)
                            .child(conversation.protocol.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(p.ink)
                            .child(conversation.endpoint_a.clone()),
                    )
                    .child(
                        div()
                            .w(px(16.))
                            .flex_none()
                            .text_center()
                            .text_color(p.faint)
                            .child("↔"),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(p.ink)
                            .child(conversation.endpoint_b.clone()),
                    )
                    .child(
                        div()
                            .w(px(56.))
                            .flex_none()
                            .text_right()
                            .text_color(p.muted)
                            .child(conversation.packets.to_string()),
                    )
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .text_right()
                            .text_color(p.muted)
                            .child(
                                argus_view_logic::units::ByteUnit::current()
                                    .size(conversation.bytes as f64),
                            ),
                    )
                    .child(div().w(px(96.)).flex_none().child(analyze)),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(header)
            .child(rows)
            .into_any_element()
    }

    /// Honest placeholder for the privileged `pktmon` execution channel: the
    /// core already builds arguments and retention plans, but start/stop and
    /// ETL conversion are not wired to the service IPC in this revision.
    fn analysis_pktmon_block(&self) -> AnyElement {
        let p = self.nav.palette;
        div()
            .mt(px(2.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke.opacity(0.5))
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(theme::font(11.5))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.ink)
                    .child(label("performance.network.analysisPktmonTitle")),
            )
            .child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(label("performance.network.analysisPktmonHint")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        self.btn_small(
                            "network-analysis-pktmon-start",
                            label("performance.network.analysisPktmonStart"),
                            None,
                            Tone::Plain,
                        )
                        .disabled(true),
                    )
                    .child(
                        div()
                            .text_size(theme::font(10.5))
                            .text_color(p.faint)
                            .child(label("performance.network.analysisPktmonUnavailable")),
                    ),
            )
            .into_any_element()
    }

    /// Read-only firewall catalog card. Every product state is an OS fact
    /// assembled in `argus_core::firewall_center`; the rule-write area remains
    /// a disabled placeholder until the privileged service protocol exists.
    fn topology_firewall_center_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let firewall = &self.perf.firewall_center;
        let mut panel = div()
            .id("topology-firewall-center-panel")
            .mt(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke.opacity(0.7))
            .bg(p.layer.opacity(0.5))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(6.));
        let toggle_text = if firewall.expanded {
            label("performance.firewallCenter.collapse")
        } else {
            label("performance.firewallCenter.expand")
        };
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_x(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .text_color(p.ink)
                                .child(label("performance.firewallCenter.title")),
                        )
                        .child(
                            div()
                                .text_size(theme::font(10.5))
                                .text_color(p.faint)
                                .child(label("performance.firewallCenter.hint")),
                        ),
                )
                .child(
                    self.btn_small("firewall-center-toggle", toggle_text, None, Tone::Plain)
                        .when(self.options.test, |button| {
                            button.child(crate::frontend::layout::anchor_probe(
                                "firewall-center-toggle",
                                self.nav.anchors.clone(),
                            ))
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_firewall_center(window, cx);
                        })),
                ),
        );
        if !firewall.expanded {
            let brief = if firewall.detecting {
                label("performance.firewallCenter.detecting")
            } else if firewall.detect_attempted && !firewall.products.is_empty() {
                tr!(
                    "performance.firewallCenter.briefSummary",
                    total = firewall.products.len(),
                    installed = firewall
                        .products
                        .iter()
                        .filter(|item| item.installed)
                        .count(),
                    running = firewall.products.iter().filter(|item| item.running).count(),
                )
            } else {
                label("performance.firewallCenter.detectIdle")
            };
            return panel
                .child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(p.faint)
                        .child(brief),
                )
                .into_any_element();
        }

        let installed_count = firewall
            .products
            .iter()
            .filter(|item| item.installed)
            .count();
        let running_count = firewall.products.iter().filter(|item| item.running).count();
        let summary = if firewall.detecting {
            label("performance.firewallCenter.detecting")
        } else {
            tr!(
                "performance.firewallCenter.detectedSummary",
                total = firewall.products.len(),
                installed = installed_count,
                running = running_count,
            )
        };
        panel = panel.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(8.))
                .gap_y(px(4.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(theme::font(11.))
                        .text_color(p.muted)
                        .child(summary),
                )
                .child(
                    self.btn_small(
                        "firewall-center-refresh",
                        label("performance.firewallCenter.refresh"),
                        None,
                        Tone::Plain,
                    )
                    .when(self.options.test, |button| {
                        button.child(crate::frontend::layout::anchor_probe(
                            "firewall-center-refresh",
                            self.nav.anchors.clone(),
                        ))
                    })
                    .disabled(firewall.detecting)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.refresh_firewall_detection(window, cx);
                    })),
                ),
        );

        let mut list = div().flex().flex_col().gap(px(6.));
        for product in &firewall.products {
            list = list.child(self.firewall_product_row(product, cx));
        }
        panel = panel.child(list);

        if let Some(error) = firewall.error.as_ref() {
            panel = panel.child(
                div()
                    .rounded(px(4.))
                    .px(px(8.))
                    .py(px(4.))
                    .text_size(theme::font(10.5))
                    .text_color(p.danger)
                    .child(tr!(
                        "performance.firewallCenter.launchError",
                        error = error.clone()
                    )),
            );
        }

        // Honest placeholder for privileged rule writes: list/add/remove and
        // rollback ride the same service protocol revision as `pktmon`
        // execution; no success is simulated before that channel exists.
        panel = panel.child(
            div()
                .mt(px(2.))
                .rounded(px(6.))
                .border_1()
                .border_color(p.stroke.opacity(0.5))
                .p(px(8.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(theme::font(11.5))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.ink)
                        .child(label("performance.firewallCenter.rulesTitle")),
                )
                .child(
                    div()
                        .text_size(theme::font(10.5))
                        .text_color(p.faint)
                        .child(label("performance.firewallCenter.rulesNote")),
                )
                .child(
                    self.btn_small(
                        "firewall-center-rules-soon",
                        label("performance.firewallCenter.rulesEntry"),
                        None,
                        Tone::Plain,
                    )
                    .disabled(true),
                ),
        );
        panel.into_any_element()
    }

    /// One firewall product row: localized name, version, an OS-fact status
    /// badge and the only allowed actions (open the installed GUI or the
    /// official project page).
    fn firewall_product_row(
        &self,
        product: &argus_core::firewall_center::FirewallProduct,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let name_text = firewall_product_name(product);
        let (status_key, status_color) = if product.running {
            ("performance.firewallCenter.statusRunning", p.network)
        } else if product.installed {
            ("performance.firewallCenter.statusInstalled", p.muted)
        } else {
            ("performance.firewallCenter.statusNotInstalled", p.faint)
        };

        let mut info = div().min_w_0().flex_1().flex().flex_col().gap(px(3.));
        let mut title_row = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(px(8.))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .text_color(p.ink)
                    .child(name_text),
            );
        if let Some(version) = product.version.as_ref().filter(|value| !value.is_empty()) {
            title_row = title_row.child(
                div()
                    .text_size(theme::font(10.5))
                    .text_color(p.faint)
                    .child(tr!(
                        "performance.firewallCenter.version",
                        version = version.clone()
                    )),
            );
        }
        info = info.child(title_row).child(
            div().flex().child(
                div()
                    .rounded(px(4.))
                    .px(px(6.))
                    .py(px(1.))
                    .bg(status_color.opacity(0.14))
                    .text_color(status_color)
                    .text_size(theme::font(10.5))
                    .child(label(status_key)),
            ),
        );

        let mut actions = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.));
        if product.builtin {
            actions = actions.child(
                self.btn_small(
                    format!("firewall-center-open-{}", product.id),
                    label("performance.firewallCenter.openSystem"),
                    None,
                    Tone::Plain,
                )
                .on_click(cx.listener(|_this, _, _, cx| {
                    cx.background_executor()
                        .spawn(async {
                            let _ = crate::shell::open_url(WINDOWS_SECURITY_URI);
                        })
                        .detach();
                })),
            );
        } else {
            if let Some(exe) = product.exe_path.clone().filter(|path| !path.is_empty()) {
                actions = actions.child(
                    self.btn_small(
                        format!("firewall-center-open-{}", product.id),
                        label("performance.firewallCenter.open"),
                        None,
                        Tone::Accent,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.launch_firewall_exe(exe.clone(), cx);
                    })),
                );
            }
            if !product.website.is_empty() {
                let website = product.website.clone();
                actions = actions.child(
                    self.btn_small(
                        format!("firewall-center-website-{}", product.id),
                        label("performance.firewallCenter.website"),
                        None,
                        Tone::Plain,
                    )
                    .on_click(cx.listener(move |_this, _, _, cx| {
                        let url = website.clone();
                        cx.background_executor()
                            .spawn(async move {
                                let _ = crate::shell::open_url(&url);
                            })
                            .detach();
                    })),
                );
            }
        }

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .gap_y(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke.opacity(0.5))
            .px(px(8.))
            .py(px(6.))
            .child(info)
            .child(actions)
            .into_any_element()
    }

    fn toggle_network_analysis(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.perf.network_analysis.expanded = !self.perf.network_analysis.expanded;
        if self.perf.network_analysis.expanded {
            self.ensure_wireshark_detection(window, cx);
        }
        cx.notify();
    }

    fn ensure_wireshark_detection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.perf.network_analysis.detect_attempted || self.perf.network_analysis.detecting {
            return;
        }
        self.perf.network_analysis.detect_attempted = true;
        self.perf.network_analysis.detecting = true;
        let detection = cx
            .background_executor()
            .spawn(async { argus_core::network_analysis::detect_wireshark() });
        cx.spawn_in(window, async move |this, cx| {
            let install = detection.await;
            let _ = this.update_in(cx, |this, _window, cx| {
                this.perf.network_analysis.detecting = false;
                this.perf.network_analysis.install = install;
                cx.notify();
            });
        })
        .detach();
    }

    fn open_analysis_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.start_picker(
            window,
            cx,
            "capture",
            rfd::FileDialog::new()
                .add_filter(
                    label("performance.network.analysisCaptureFilter"),
                    &["pcap", "pcapng", "cap"],
                )
                .set_title(label("performance.network.analysisOpenCapture")),
            crate::platform::file_picker::Pick::File,
        ) else {
            return;
        };
        self.perf.network_analysis.loading = true;
        self.perf.network_analysis.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picker.choose().await else {
                let _ = this.update_in(cx, |this, _window, cx| {
                    this.perf.network_analysis.loading = false;
                    cx.notify();
                });
                return;
            };
            let parse_path = path.clone();
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let bytes = std::fs::read(&parse_path)?;
                    argus_core::network_analysis::parse_capture(&bytes, 500).map_err(|error| {
                        std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string())
                    })
                })
                .await;
            let _ = this.update_in(cx, |this, _window, cx| {
                this.perf.network_analysis.loading = false;
                match outcome {
                    Ok(summary) => {
                        let file_name = path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        this.perf.network_analysis.file_name = Some(file_name);
                        this.perf.network_analysis.file_path = Some(path);
                        this.perf.network_analysis.summary = Some(summary);
                        this.perf.network_analysis.error = None;
                    }
                    Err(error) => {
                        this.perf.network_analysis.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_sample_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.perf.network_analysis.loading = true;
        self.perf.network_analysis.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async {
                    let bytes = argus_core::network_analysis::pcap::sample::sample_capture_bytes();
                    argus_core::network_analysis::parse_capture(&bytes, 500)
                        .map_err(|error| error.to_string())
                })
                .await;
            let _ = this.update_in(cx, |this, _window, cx| {
                this.perf.network_analysis.loading = false;
                match outcome {
                    Ok(summary) => {
                        this.perf.network_analysis.file_name =
                            Some(label("performance.network.analysisSampleName"));
                        this.perf.network_analysis.file_path = None;
                        this.perf.network_analysis.summary = Some(summary);
                        this.perf.network_analysis.error = None;
                    }
                    Err(error) => {
                        this.perf.network_analysis.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Launches the installed Wireshark GUI through the standard-token task
    /// path so an elevated Argus still starts it as the ordinary user. The
    /// filter is a typed five-tuple expression built in `argus-core`.
    fn launch_wireshark(&mut self, filter: Option<String>, cx: &mut Context<Self>) {
        let Some(install) = self.perf.network_analysis.install.clone() else {
            return;
        };
        let Some(exe) = install.wireshark_exe.filter(|path| !path.is_empty()) else {
            self.perf.network_analysis.error = Some(label("performance.network.analysisMissing"));
            cx.notify();
            return;
        };
        let file_path = self.perf.network_analysis.file_path.clone();
        let args = argus_core::network_analysis::gui_args(file_path.as_deref(), filter.as_deref());
        let mut command = argus_app::tasks::quote(&exe);
        for arg in &args {
            command.push(' ');
            command.push_str(&argus_app::tasks::quote(arg));
        }
        if let Err(error) = argus_app::tasks::launch(0, command, false) {
            let message = argus_core::os_message::io_error(&std::io::Error::from_raw_os_error(
                error.code as i32,
            ));
            self.perf.network_analysis.error = Some(message);
            cx.notify();
        }
    }

    fn toggle_firewall_center(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.perf.firewall_center.expanded = !self.perf.firewall_center.expanded;
        if self.perf.firewall_center.expanded {
            self.ensure_firewall_detection(window, cx);
        }
        cx.notify();
    }

    fn ensure_firewall_detection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.perf.firewall_center.detect_attempted || self.perf.firewall_center.detecting {
            return;
        }
        self.perf.firewall_center.detect_attempted = true;
        self.perf.firewall_center.detecting = true;
        let detection = cx
            .background_executor()
            .spawn(async { argus_core::firewall_center::detect_firewalls() });
        cx.spawn_in(window, async move |this, cx| {
            let products = detection.await;
            let _ = this.update_in(cx, |this, _window, cx| {
                this.perf.firewall_center.detecting = false;
                this.perf.firewall_center.products = products;
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_firewall_detection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.perf.firewall_center.detecting {
            return;
        }
        self.perf.firewall_center.detect_attempted = false;
        self.ensure_firewall_detection(window, cx);
    }

    /// Starts the located firewall GUI through the standard-token task path,
    /// so an elevated Argus still launches it as the ordinary user.
    fn launch_firewall_exe(&mut self, exe: String, cx: &mut Context<Self>) {
        let command = argus_app::tasks::quote(&exe);
        if let Err(error) = argus_app::tasks::launch(0, command, false) {
            let message = argus_core::os_message::io_error(&std::io::Error::from_raw_os_error(
                error.code as i32,
            ));
            self.perf.firewall_center.error = Some(message);
            cx.notify();
        }
    }

    fn rate_cell(value: String, unit: Option<String>) -> AnyElement {
        let mut line = div()
            .flex()
            .flex_row()
            .items_baseline()
            .justify_end()
            .gap_x(px(3.));
        line = line.child(value);
        if let Some(unit) = unit {
            line = line.child(div().text_size(theme::font(9.5)).child(unit));
        }
        line.into_any_element()
    }

    fn topology_canvas(
        &self,
        snapshot: &TopologySnapshot,
        layout: &TopologyLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let zoom = layout.zoom;
        let bits = self.net_bits();
        let mut max_x: f64 = 720.;
        let mut max_y: f64 = 360.;
        for node in &layout.nodes {
            max_x = max_x.max(node.x + NODE_WIDTH + CANVAS_PADDING);
            max_y = max_y.max(node.y + NODE_HEIGHT + CANVAS_PADDING);
        }
        let content_size =
            gpui_kit::gpui::size(px((max_x * zoom) as f32), px((max_y * zoom) as f32));
        let node_bounds = Rc::new(RefCell::new(HashMap::new()));
        let nodes = snapshot
            .ports
            .iter()
            .filter_map(|port| {
                let node = layout.nodes.iter().find(|node| node.id == port.id)?;
                Some(self.topology_node(port, node, zoom, bits, layout, &node_bounds, window, cx))
            })
            .collect::<Vec<_>>();
        let edge_snapshot = snapshot.clone();
        let edge_layout = layout.clone();
        let edge_color = p.network;
        let unknown_edge_color = p.faint;
        let blocked_edge_color = p.danger;
        let edge_canvas = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                paint_edges(
                    window,
                    bounds,
                    &edge_snapshot,
                    &edge_layout,
                    edge_color,
                    unknown_edge_color,
                    blocked_edge_color,
                );
            },
        )
        .absolute()
        .inset_0();
        // Faint alignment grid beneath edges and nodes.
        let grid_color = p.stroke_strong.opacity(0.22);
        let grid_canvas = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                paint_grid(window, bounds, max_x, max_y, zoom, grid_color);
            },
        )
        .absolute()
        .inset_0();
        let scroll = self.perf.topology_scroll.clone();
        let mut surface = div()
            .id("network-topology-canvas")
            .relative()
            .w_full()
            .h(px(CANVAS_HEIGHT))
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke.opacity(0.7))
            .bg(p.chart_surface.opacity(0.55))
            .overflow_scroll()
            .track_scroll(&scroll)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.perf.topology_drag = None;
                    this.perf.topology_selected.clear();
                    this.perf.topology_marquee = Some(state::TopologyMarquee {
                        start: event.position,
                        end: event.position,
                    });
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if let Some(marquee) = this.perf.topology_marquee.as_mut() {
                    if event.dragging() {
                        marquee.end = event.position;
                        let rect = marquee_rect(*marquee);
                        let canvas = this.perf.topology_scroll.bounds();
                        let offset = this.perf.topology_scroll.offset();
                        let zoom = this.perf.topology_layout.zoom;
                        this.perf.topology_selected = this
                            .snapshot
                            .as_deref()
                            .map(|snapshot| {
                                snapshot
                                    .hardware
                                    .topology
                                    .ports
                                    .iter()
                                    .filter(|port| {
                                        this.perf
                                            .topology_layout
                                            .nodes
                                            .iter()
                                            .find(|node| node.id == port.id)
                                            .is_some_and(|node| {
                                                let origin = point(
                                                    canvas.origin.x
                                                        + offset.x
                                                        + px((node.x * zoom) as f32),
                                                    canvas.origin.y
                                                        + offset.y
                                                        + px((node.y * zoom) as f32),
                                                );
                                                let bounds = Bounds::new(
                                                    origin,
                                                    size(
                                                        px((NODE_WIDTH * zoom) as f32),
                                                        px((NODE_HEIGHT * zoom) as f32),
                                                    ),
                                                );
                                                bounds.intersects(&rect)
                                            })
                                    })
                                    .map(|port| port.id.clone())
                                    .collect()
                            })
                            .unwrap_or_default();
                        cx.notify();
                    } else {
                        this.perf.topology_marquee = None;
                    }
                    return;
                }
                if this.perf.topology_drag.is_none() {
                    return;
                }
                if !event.dragging() {
                    this.perf.topology_drag = None;
                    return;
                }
                let drag = this.perf.topology_drag.as_ref().unwrap();
                let start = drag.start;
                let origins = drag.origins.clone();
                let zoom = this.perf.topology_layout.zoom;
                let dx = f64::from(event.position.x - start.x) / zoom;
                let dy = f64::from(event.position.y - start.y) / zoom;
                for (id, origin_x, origin_y) in origins {
                    if let Some(node) = this
                        .perf
                        .topology_layout
                        .nodes
                        .iter_mut()
                        .find(|node| node.id == id)
                    {
                        node.x = snap_coordinate(origin_x + dx);
                        node.y = snap_coordinate(origin_y + dy);
                    }
                }
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let moved = this.perf.topology_drag.take().is_some();
                    let selected = this.perf.topology_marquee.take().is_some();
                    if moved {
                        this.save_topology_layout();
                    }
                    if moved || selected {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let moved = this.perf.topology_drag.take().is_some();
                    this.perf.topology_marquee = None;
                    if moved {
                        this.save_topology_layout();
                    }
                    cx.notify();
                }),
            );
        let content = div()
            .relative()
            .w(content_size.width)
            .h(content_size.height)
            .child(grid_canvas)
            .child(edge_canvas)
            .children(nodes);
        if let Some(marquee) = self.perf.topology_marquee {
            let rect = marquee_rect(marquee);
            let origin = self.perf.topology_scroll.bounds().origin;
            surface = surface.child(
                div()
                    .absolute()
                    .left(rect.origin.x - origin.x)
                    .top(rect.origin.y - origin.y)
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .border_1()
                    .border_color(p.accent.opacity(0.8))
                    .bg(p.accent.opacity(0.08)),
            );
        }
        if snapshot.ports.is_empty() {
            surface = surface.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(theme::font(12.))
                    .text_color(p.faint)
                    .child(missing()),
            );
        } else {
            surface = surface.child(content);
        }
        surface.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn topology_node(
        &self,
        port: &Port,
        node: &argus_core::network_topology::NodeLayout,
        zoom: f64,
        bits: bool,
        layout: &TopologyLayout,
        bounds: &Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let selected = self.perf.topology_selected.contains(&port.id);
        let kind_color = match port.kind {
            PortKind::Physical => p.network,
            PortKind::SwitchPort | PortKind::RouteIf => p.io,
            PortKind::Tunnel | PortKind::Unknown => p.faint,
            PortKind::Vnic | PortKind::Veth => p.memory,
        };
        let id = port.id.clone();
        let event_id = id.clone();
        let current_layout = layout.clone();
        let (rx, rx_unit) = rate_text(port.rx_rate, bits);
        let (tx, tx_unit) = rate_text(port.tx_rate, bits);
        let trend = self
            .perf
            .topology_series
            .get(&port.id)
            .map(|series| series.tx.iter().copied().collect::<Vec<_>>());
        let show_sparkline = zoom >= 0.65 && trend.as_ref().is_some_and(|values| values.len() > 1);
        let font = |size: f32| px(size * zoom as f32);
        let pad = 10. * zoom as f32;
        let focus = window
            .use_keyed_state(
                SharedString::from(format!("topology-node-focus-{}", port.id)),
                cx,
                |_, cx| cx.focus_handle().tab_stop(true),
            )
            .read(cx)
            .clone();
        let with_unit = |value: &str, unit: &Option<String>| {
            format!(
                "{value}{}",
                unit.as_ref()
                    .map(|unit| format!(" {unit}"))
                    .unwrap_or_default()
            )
        };
        let accessibility = tr!(
            "performance.network.nodeAccessibility",
            name = port.name.clone(),
            state = if port.online {
                port_kind(port.kind)
            } else {
                label("performance.network.offline")
            },
            rx = with_unit(&rx, &rx_unit),
            tx = with_unit(&tx, &tx_unit),
        );
        div()
            .id(SharedString::from(format!("topology-node-{}", port.id)))
            .track_focus(&focus)
            .aria_label(accessibility)
            .absolute()
            .left(px((node.x * zoom) as f32))
            .top(px((node.y * zoom) as f32))
            .w(px((NODE_WIDTH * zoom) as f32))
            .h(px((NODE_HEIGHT * zoom) as f32))
            .overflow_hidden()
            .rounded(px((8. * zoom as f32).max(2.)))
            .border_1()
            .border_color(if selected { p.accent } else { p.stroke })
            .bg(p.layer)
            .flex()
            .flex_row()
            .child(
                div()
                    .w(px((3. * zoom as f32).max(1.)))
                    .h_full()
                    .rounded_l(px((8. * zoom as f32).max(2.)))
                    .bg(if port.online { kind_color } else { p.faint }),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px((4. * zoom as f32).max(1.)))
                    .p(px(pad))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .whitespace_nowrap()
                            .text_size(font(12.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(if port.online { p.ink } else { p.faint })
                            .child(port.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .whitespace_nowrap()
                            .text_size(font(9.5))
                            .text_color(p.muted)
                            .child(if port.online {
                                port_kind(port.kind)
                            } else {
                                label("performance.network.offline")
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .whitespace_nowrap()
                            .text_size(font(9.5))
                            .text_color(p.muted)
                            .child(format!(
                                "↓ {rx}{}  ↑ {tx}{}",
                                rx_unit.map(|unit| format!(" {unit}")).unwrap_or_default(),
                                tx_unit.map(|unit| format!(" {unit}")).unwrap_or_default()
                            )),
                    )
                    .when(show_sparkline, |column| {
                        let trend = trend.unwrap_or_default();
                        let color = kind_color;
                        column.child(
                            div()
                                .mt(px((2. * zoom as f32).max(0.)))
                                .w_full()
                                .h(px((18. * zoom as f32).max(8.)))
                                .child(
                                    canvas(
                                        |_, _, _| {},
                                        move |bounds, _, window, _| {
                                            let scale = window.scale_factor();
                                            let size = (
                                                (f32::from(bounds.size.width) * scale).round()
                                                    as u32,
                                                (f32::from(bounds.size.height) * scale).round()
                                                    as u32,
                                            );
                                            if size.0 == 0 || size.1 == 0 {
                                                return;
                                            }
                                            if let Some(image) = charts::topology_sparkline_image(
                                                &trend, size, scale, color, window,
                                            ) {
                                                let _ = window.paint_image(
                                                    bounds,
                                                    bounds,
                                                    Corners::default(),
                                                    image,
                                                    0,
                                                    false,
                                                );
                                            }
                                        },
                                    )
                                    .size_full(),
                                ),
                        )
                    }),
            )
            .child(
                canvas(
                    {
                        let id = port.id.clone();
                        let bounds = bounds.clone();
                        move |rect, _, _| {
                            bounds.borrow_mut().insert(id, rect);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .when(self.options.test, |node| {
                node.child(crate::frontend::layout::anchor_probe(
                    SharedString::from(format!("topology-node-{}", port.id)),
                    self.nav.anchors.clone(),
                ))
            })
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let key = mirror::logical_key(event.keystroke.key.as_str());
                if key == "enter" || key == "space" {
                    if event.keystroke.modifiers.control || event.keystroke.modifiers.shift {
                        if !this.perf.topology_selected.remove(&event_id) {
                            this.perf.topology_selected.insert(event_id.clone());
                        }
                    } else {
                        this.perf.topology_selected.clear();
                        this.perf.topology_selected.insert(event_id.clone());
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                let (dx, dy) = match key {
                    "left" => (-8., 0.),
                    "right" => (8., 0.),
                    "up" => (0., -8.),
                    "down" => (0., 8.),
                    _ => return,
                };
                if !this.perf.topology_selected.contains(&event_id) {
                    this.perf.topology_selected.clear();
                    this.perf.topology_selected.insert(event_id.clone());
                }
                let selected = this.perf.topology_selected.clone();
                for node in &mut this.perf.topology_layout.nodes {
                    if selected.contains(&node.id) {
                        node.x = snap_coordinate(node.x + dx);
                        node.y = snap_coordinate(node.y + dy);
                    }
                }
                this.save_topology_layout();
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    focus.focus(window, cx);
                    let event_id = id.clone();
                    let additive = event.modifiers.control || event.modifiers.shift;
                    if !this.perf.topology_selected.contains(&event_id) {
                        if !additive {
                            this.perf.topology_selected.clear();
                        }
                        this.perf.topology_selected.insert(event_id.clone());
                    } else if additive {
                        this.perf.topology_selected.remove(&event_id);
                    }
                    this.perf.topology_layout = current_layout.clone();
                    let selected = this.perf.topology_selected.clone();
                    let origins = current_layout
                        .nodes
                        .iter()
                        .filter(|node| selected.contains(&node.id))
                        .map(|node| (node.id.clone(), node.x, node.y))
                        .collect::<Vec<_>>();
                    this.perf.topology_drag = Some(TopologyDrag {
                        start: event.position,
                        origins,
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}

/// Relative capture timestamp as `m:ss.mmm` from the first packet. Negative
/// deltas (out-of-order timestamps) clamp to zero.
fn capture_time_text(timestamp_ms: i64, base_ms: i64) -> String {
    let delta = (timestamp_ms - base_ms).max(0);
    let minutes = delta / 60_000;
    let seconds = (delta % 60_000) / 1_000;
    let millis = delta % 1_000;
    format!("{minutes}:{seconds:02}.{millis:03}")
}

/// Renders a packet endpoint as `ip:port`; port 0 (network-layer protocols)
/// shows the address alone.
fn endpoint_with_port(ip: &str, port: u16) -> String {
    if port == 0 {
        ip.to_string()
    } else {
        format!("{ip}:{port}")
    }
}

fn marquee_rect(marquee: state::TopologyMarquee) -> Bounds<Pixels> {
    let left = marquee.start.x.min(marquee.end.x);
    let top = marquee.start.y.min(marquee.end.y);
    let right = marquee.start.x.max(marquee.end.x);
    let bottom = marquee.start.y.max(marquee.end.y);
    Bounds::new(point(left, top), size(right - left, bottom - top))
}

fn paint_edges(
    window: &mut gpui_kit::gpui::Window,
    bounds: gpui_kit::gpui::Bounds<Pixels>,
    snapshot: &TopologySnapshot,
    layout: &TopologyLayout,
    edge_color: Hsla,
    unknown_edge_color: Hsla,
    blocked_edge_color: Hsla,
) {
    use gpui_kit::gpui::{PathBuilder, point};
    let zoom = layout.zoom as f32;
    let nodes = layout
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect::<HashMap<_, _>>();
    for edge in &snapshot.edges {
        let (Some(from), Some(to)) = (
            nodes.get(edge.from_port.as_str()),
            nodes.get(edge.to_port.as_str()),
        ) else {
            continue;
        };
        let (x1, y1) = (
            bounds.origin.x + px(((from.x + NODE_WIDTH) * layout.zoom) as f32),
            bounds.origin.y + px(((from.y + NODE_HEIGHT / 2.) * layout.zoom) as f32),
        );
        let (x2, y2) = (
            bounds.origin.x + px((to.x * layout.zoom) as f32),
            bounds.origin.y + px(((to.y + NODE_HEIGHT / 2.) * layout.zoom) as f32),
        );
        let dx = ((x2 - x1).abs() * 0.45).max(px(36. * zoom));
        let width = edge_width(edge.rate).unwrap_or(1.0);
        // Provenance drives the base color and opacity: explicit HCN links are
        // strongest, live forwarding state slightly softer, unmarked legacy
        // edges stay neutral. Measured rates only brighten the same stroke.
        let style = edge_style(edge);
        let (base_color, base_alpha) = match style.role {
            EdgeRole::ExplicitNetwork => (edge_color, 0.85_f32),
            EdgeRole::ForwardingState => (edge_color, 0.6_f32),
            EdgeRole::Unspecified => (unknown_edge_color, 0.42_f32),
        };
        let alpha = if edge.rate.is_some() {
            (base_alpha + 0.1).min(0.95)
        } else {
            base_alpha
        };
        let mut path = PathBuilder::stroke(px(width));
        path.move_to(point(x1, y1));
        path.cubic_bezier_to(point(x2, y2), point(x1 + dx, y1), point(x2 - dx, y2));
        if let Ok(path) = path.build() {
            window.paint_path(path, base_color.opacity(alpha));
        }
        if edge.blocked {
            let mut halo = PathBuilder::stroke(px(width + 2.5));
            halo.move_to(point(x1, y1));
            halo.cubic_bezier_to(point(x2, y2), point(x1 + dx, y1), point(x2 - dx, y2));
            if let Ok(halo) = halo.build() {
                window.paint_path(halo, blocked_edge_color.opacity(0.55));
            }
        }
    }
}

/// Paints the faint background grid that helps align nodes visually.
/// Lines sit on multiples of [`GRID_VISIBLE`] in logical coordinates so the
/// spacing stays consistent across zoom levels.
fn paint_grid(
    window: &mut gpui_kit::gpui::Window,
    bounds: gpui_kit::gpui::Bounds<Pixels>,
    content_width: f64,
    content_height: f64,
    zoom: f64,
    color: Hsla,
) {
    use gpui_kit::gpui::{PathBuilder, point};
    let step_x = px((GRID_VISIBLE * zoom) as f32);
    let step_y = px((GRID_VISIBLE * zoom) as f32);
    let right = bounds.origin.x + px((content_width * zoom) as f32);
    let bottom = bounds.origin.y + px((content_height * zoom) as f32);
    let origin_x = bounds.origin.x;
    let origin_y = bounds.origin.y;

    for x in (0..=(content_width as i64)).step_by(GRID_VISIBLE as usize) {
        let px_x = origin_x + px(((x as f64) * zoom) as f32);
        let mut path = PathBuilder::stroke(px(1.));
        path.move_to(point(px_x, origin_y));
        path.line_to(point(px_x, bottom));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
    for y in (0..=(content_height as i64)).step_by(GRID_VISIBLE as usize) {
        let px_y = origin_y + px(((y as f64) * zoom) as f32);
        let mut path = PathBuilder::stroke(px(1.));
        path.move_to(point(origin_x, px_y));
        path.line_to(point(right, px_y));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
    // Keep the unused variables referenced when computing the stroke width;
    // prevents warnings if the step ever changes.
    let _ = (step_x, step_y);
}
