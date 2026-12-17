//! Read-only port topology canvas: observed adapters now, verified edges when
//! a forwarding source provides them. No connection is inferred from MAC
//! equality or from interface counters.

use super::super::super::*;
use super::missing;
use argus_core::network_topology::{Port, PortKind, TopologyLayout, TopologySnapshot};
use argus_view_logic::network_topology::{
    CANVAS_PADDING, MAX_ZOOM, MIN_ZOOM, NODE_HEIGHT, NODE_WIDTH, edge_width, fit_zoom,
    merged_layout, snap_coordinate,
};
use state::TopologyDrag;
use widgets::Tone;

const CANVAS_HEIGHT: f32 = 430.;
const PREF_LAYOUT: &str = "networkTopologyLayout";
const PREF_ENABLED: &str = "networkTopology";
/// Visible grid spacing in logical (unzoomed) coordinates; the snap step is 8
/// so every 5th grid line coincides with `snap_coordinate`.
const GRID_VISIBLE: f64 = 40.0;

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
                .into_any_element(),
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
            self.perf_stats(stats, Vec::new(), false, window),
        ]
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
        let mut path = PathBuilder::stroke(px(width));
        path.move_to(point(x1, y1));
        path.cubic_bezier_to(point(x2, y2), point(x1 + dx, y1), point(x2 - dx, y2));
        if let Ok(path) = path.build() {
            window.paint_path(
                path,
                if edge.rate.is_some() {
                    edge_color.opacity(0.72)
                } else {
                    unknown_edge_color.opacity(0.42)
                },
            );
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
