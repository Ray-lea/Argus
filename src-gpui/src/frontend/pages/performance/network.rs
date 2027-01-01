//! Network adapter performance view and copyable IP/MAC address lists.
use super::super::super::*;
use super::{Device, MAIN_MIN, missing, split};
use charts::{ChartHeight, Line, Look, MetricFormat, RateScale, Scale};

#[derive(Clone, Copy)]
struct AddressCopy {
    action: &'static str,
    what: &'static str,
}

fn public_v6(address: &str) -> bool {
    address
        .split(['%', '/'])
        .next()
        .and_then(|raw| raw.trim().parse::<std::net::Ipv6Addr>().ok())
        .is_some_and(|ip| ip.segments()[0] & 0xe000 == 0x2000)
}

fn link_speed(bits: f64) -> String {
    crate::frontend::units::link_speed(bits)
}

impl Desktop {
    /// One network address with a button beside it to copy it.
    fn copyable_address(
        &self,
        id: String,
        address: String,
        copy: AddressCopy,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let id = SharedString::from(id);
        let tip = label(copy.action);
        let name = tip.clone();
        let copied = address.clone();
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(div().min_w_0().child(address))
            .child(
                Button::new(id.clone())
                    .relative()
                    .size(px(20.))
                    .my(px(-2.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .text_color(p.muted)
                    .hover(move |s| s.bg(p.hover).text_color(p.ink))
                    .active(move |s| s.bg(p.press).text_color(p.muted))
                    .accessibility_label(name)
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .child(self.moving_icon(&id, "CopyIcon", None, Some(px(13.))))
                    .child(self.icon_probe(&id))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(FrontendAction::Copy(copied.clone(), copy.what), window, cx)
                    })),
            )
            .into_any_element()
    }

    /// Addresses past the first three fold behind a toggle.
    fn addresses(
        &self,
        id: String,
        list: Vec<String>,
        copy: AddressCopy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const SHOWN: usize = 3;
        if list.is_empty() {
            return div().child(missing()).into_any_element();
        }
        let state = window.use_keyed_state(SharedString::from(id.clone()), cx, |_, _| false);
        let all = *state.read(cx);
        let private_by_default = list.iter().any(|address| public_v6(address));
        let privacy = SharedString::from(format!("{id}-privacy"));
        let reveal = window.use_keyed_state(privacy.clone(), cx, |_, _| false);
        let shown = *reveal.read(cx);
        let total = list.len();
        let p = self.nav.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(
                list.into_iter()
                    .take(if all { total } else { SHOWN })
                    .enumerate()
                    .map(|(index, address)| {
                        if !shown && public_v6(&address) {
                            return div().child("••••:••••:••••:••••").into_any_element();
                        }
                        self.copyable_address(format!("{id}-copy-{index}"), address, copy, cx)
                    }),
            )
            .when(private_by_default, |d| {
                let owner = cx.entity().downgrade();
                let text = label(if shown {
                    "performance.network.maskPublic"
                } else {
                    "performance.network.revealPublic"
                });
                d.child(
                    Button::new(privacy.clone())
                        .relative()
                        .self_start()
                        .text_size(theme::font(12.))
                        .text_color(p.accent)
                        .accessibility_label(text.clone())
                        .child(text)
                        .child(self.icon_probe(&privacy))
                        .on_click(move |_, _, cx| {
                            reveal.update(cx, |value, _| *value = !*value);
                            let _ = owner.update(cx, |_, cx| cx.notify());
                        }),
                )
            })
            .when(total > SHOWN, |d| {
                let owner = cx.entity().downgrade();
                let toggle = SharedString::from(format!("{id}-toggle"));
                d.child(
                    div()
                        .id(toggle.clone())
                        .relative()
                        .self_start()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(theme::font(12.))
                        .text_color(p.accent)
                        .cursor_pointer()
                        .child(if all {
                            label("performance.network.showFewer")
                        } else {
                            tr!("performance.network.showAll", count = total)
                        })
                        .child(
                            icon(if all { "ChevronUp" } else { "ChevronDown" }, p.accent)
                                .size(px(12.)),
                        )
                        .when(self.options.test, |d| {
                            let anchors = self.nav.anchors.clone();
                            d.child(
                                canvas(
                                    move |bounds, _, _| {
                                        anchors.borrow_mut().insert(toggle.clone(), bounds);
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                        })
                        .on_click(move |_, _, cx| {
                            state.update(cx, |all, _| *all = !*all);
                            let _ = owner.update(cx, |_, cx| cx.notify());
                        }),
                )
            })
            .into_any_element()
    }

    pub(super) fn nic_view(
        &self,
        device: &Device,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.nav.palette;
        let Some(nic) = self
            .snapshot
            .as_deref()
            .and_then(|snap| snap.hardware.nics.get(device.index))
        else {
            return Vec::new();
        };
        let info = &nic.info;
        let prefix = format!("hardware.nics.{}", device.index);
        let bits = self.net_bits();
        let rate_stat = |key: &str, bytes: f64| {
            let (value, unit) = split(charts::net_rate(bytes, bits));
            self.stat(
                label(key),
                value,
                unit,
                Some(charts::net_rate(bytes, !bits)),
            )
        };
        let stats = vec![
            rate_stat("performance.network.receive", nic.rx as f64),
            rate_stat("performance.network.send", nic.tx as f64),
        ];
        let plain = |value: String| div().child(value).into_any_element();
        let speed = |bits: u64| {
            plain(if bits > 0 {
                let bits = bits as f64;
                tr!(
                    "performance.withAlt",
                    value = link_speed(bits),
                    alt = charts::byte_rate(bits / 8.)
                )
            } else {
                missing()
            })
        };
        let (receive, transmit) = (info.receive_link_speed, info.transmit_link_speed);
        let link_rows =
            if crate::frontend::units::link_speed_per_direction(info.kind, receive, transmit) {
                vec![
                    (
                        label("performance.network.receiveLinkSpeed"),
                        speed(receive),
                    ),
                    (label("performance.network.sendLinkSpeed"), speed(transmit)),
                ]
            } else {
                vec![(label("performance.network.linkSpeed"), speed(receive))]
            };
        let nic_id = &info.id;
        let ipv4 = self.addresses(
            format!("nic-{nic_id}-ipv4"),
            info.ipv4.clone(),
            AddressCopy {
                action: "performance.network.copyIpv4",
                what: "performance.network.copied.ipv4",
            },
            window,
            cx,
        );
        let ipv6 = self.addresses(
            format!("nic-{nic_id}-ipv6"),
            info.ipv6.clone(),
            AddressCopy {
                action: "performance.network.copyIpv6",
                what: "performance.network.copied.ipv6",
            },
            window,
            cx,
        );
        let mac = match info.mac.as_deref().filter(|mac| !mac.is_empty()) {
            Some(mac) => self.copyable_address(
                format!("nic-{nic_id}-mac-copy"),
                mac.to_owned(),
                AddressCopy {
                    action: "performance.network.copyMac",
                    what: "performance.network.copied.mac",
                },
                cx,
            ),
            None => plain(missing()),
        };
        let mut rows = vec![(
            label("performance.network.connectionType"),
            plain(label(&format!(
                "performance.network.kind.{}",
                match info.kind {
                    "" => "other",
                    kind => kind,
                }
            ))),
        )];
        rows.extend(link_rows);
        rows.extend([
            (label("performance.network.ipv4"), ipv4),
            (label("performance.network.ipv6"), ipv6),
            (label("performance.network.mac"), mac),
        ]);
        let net_unit =
            argus_view_logic::unit_history::PerformanceUnit::Network(device.stable.clone());
        let net_look = self.unit_chart_look(
            "network-throughput",
            net_unit.clone(),
            Look::boxed(label("performance.network.throughput"))
                .format(MetricFormat::NetworkAlt(bits))
                .min_height(px(MAIN_MIN))
                .legend(vec![
                    (label("performance.network.receive"), false),
                    (label("performance.network.send"), true),
                ]),
            false,
            cx,
        );
        vec![
            self.perf_head(device.title.clone(), Some(device.model.clone()), None),
            self.chart_view(
                "network-throughput",
                &[
                    Line::new(format!("{prefix}.rx"), p.network)
                        .label(label("performance.network.receive")),
                    Line::new(format!("{prefix}.tx"), p.network)
                        .dashed()
                        .label(label("performance.network.send")),
                ],
                Some(Scale::Rate(RateScale::Network(bits))),
                ChartHeight::Fill,
                net_look,
                cx,
            ),
            self.perf_stats(stats, rows, false, window),
            self.unit_process_panel(net_unit, device.title.clone(), p.network, None, window, cx),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::public_v6;

    #[test]
    fn protect_global_v6_without_hiding_local_or_ipv4() {
        for address in ["2001:db8::1", "2001:db8::2/64", "3fff::1%7"] {
            assert!(public_v6(address));
        }
        for address in ["::1", "fe80::123%12", "fd00::1", "192.0.2.1", ""] {
            assert!(!public_v6(address));
        }
    }
}
