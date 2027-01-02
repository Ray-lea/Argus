//! Network adapter performance view and copyable IP/MAC address lists.
use super::super::super::*;
use super::super::section_rail::folding;
use super::{Device, MAIN_MIN, missing, split};
use charts::{ChartHeight, Line, Look, MetricFormat, RateScale, Scale};

/// Addresses of a kind past these fold behind a toggle.
const SHOWN: usize = 3;
/// The room between two addresses.
const ROW_GAP: f32 = 2.;
/// What stands in for an address hidden from view, whatever its length.
const MASK: &str = "••••:••••:••••:••••";
/// Addresses come into view from the top down, each a little after the one
/// above it, up to `REVEAL_STAGGER_MOST`; they go quicker and all at once.
const REVEAL_MS: u64 = 260;
const HIDE_MS: u64 = 200;
const REVEAL_STAGGER_MS: u64 = 24;
const REVEAL_STAGGER_MOST: u64 = 120;
/// How far an address and its mask move as one gives way to the other.
const REVEAL_SLIDE: f32 = 4.;

#[derive(Clone, Copy)]
struct AddressCopy {
    action: &'static str,
    what: &'static str,
}

/// The heights of an address and its mask as last laid out, zero before: a
/// long address takes two lines in a narrow column.
#[derive(Default)]
struct RowHeights {
    mask: Cell<f32>,
    address: Cell<f32>,
}

impl RowHeights {
    /// The row's height with the address `shown` (0 to 1) of the way in.
    fn at(&self, shown: f32) -> f32 {
        let (mask, address) = (self.mask.get(), self.address.get());
        if mask <= 0. || address <= 0. {
            return mask.max(address);
        }
        mask + (address - mask) * shown
    }
}

/// How opaque the mask and the address are with the address `shown` (0 to 1)
/// of the way in: one has gone before the other comes, so that the two are
/// never read through each other.
fn mask_and_address(shown: f32) -> (f32, f32) {
    const TURN: f32 = 0.35;
    (
        (1. - shown / TURN).clamp(0., 1.),
        ((shown - TURN) / (1. - TURN)).clamp(0., 1.),
    )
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

    /// The address `index` of a list whose addresses are masked until asked
    /// for (`shown`). In place, one fades out and the other in.
    #[allow(clippy::too_many_arguments)]
    fn private_address(
        &self,
        id: String,
        index: usize,
        address: String,
        copy: AddressCopy,
        shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let policy = if shown {
            let wait = (index as u64 * REVEAL_STAGGER_MS).min(REVEAL_STAGGER_MOST);
            theme::fluent(REVEAL_MS, theme::ease_move).delay(std::time::Duration::from_millis(wait))
        } else {
            theme::fluent(HIDE_MS, theme::ease_move)
        };
        let shown = gpui_kit::base::motion::transition(
            format!("{id}-shown"),
            if shown { 1f32 } else { 0. },
            policy,
            window,
            cx,
        );
        let heights = window
            .use_keyed_state(SharedString::from(format!("{id}-heights")), cx, |_, _| {
                Rc::new(RowHeights::default())
            })
            .read(cx)
            .clone();
        let measured = |side: fn(&RowHeights) -> &Cell<f32>| {
            let heights = heights.clone();
            canvas(
                move |bounds, _, _| side(&heights).set(f32::from(bounds.size.height)),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        };
        let mask = || div().child(MASK).child(measured(|heights| &heights.mask));
        if shown <= 0. {
            return mask().relative().into_any_element();
        }
        let address = div()
            .relative()
            .flex_shrink_0()
            .child(self.copyable_address(id, address, copy, cx))
            .child(measured(|heights| &heights.address));
        if shown >= 1. {
            return address.into_any_element();
        }
        let (masked, legible) = mask_and_address(shown);
        div()
            .relative()
            .flex()
            .flex_col()
            // Lines past the height it is at do not run into the next row.
            .overflow_hidden()
            .h(px(heights.at(shown)))
            .child(
                address
                    .opacity(legible)
                    .top(px(REVEAL_SLIDE * (1. - legible))),
            )
            .child(
                mask()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(-REVEAL_SLIDE * (1. - masked)))
                    .opacity(masked),
            )
            .into_any_element()
    }

    /// The addresses of one kind, a button beside each to copy it. Those past
    /// the first three fold behind a toggle; where they are `private`, every
    /// one is masked until asked for.
    fn addresses(
        &self,
        id: String,
        list: Vec<String>,
        copy: AddressCopy,
        private: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if list.is_empty() {
            return div().child(missing()).into_any_element();
        }
        let unfolded = window.use_keyed_state(SharedString::from(id.clone()), cx, |_, _| false);
        let all = *unfolded.read(cx);
        let privacy = SharedString::from(format!("{id}-privacy"));
        let reveal = window.use_keyed_state(privacy.clone(), cx, |_, _| false);
        let shown = *reveal.read(cx);
        let total = list.len();
        let p = self.nav.palette;
        let mut first = Vec::with_capacity(total);
        for (index, address) in list.into_iter().enumerate() {
            let row = format!("{id}-copy-{index}");
            first.push(if private {
                self.private_address(row, index, address, copy, shown, window, cx)
            } else {
                self.copyable_address(row, address, copy, cx)
            });
        }
        let rest = first.split_off(total.min(SHOWN));
        let column = || div().flex().flex_col().gap(px(ROW_GAP));
        let rest = (total > SHOWN)
            .then(|| {
                folding(
                    format!("{id}-rest").into(),
                    all,
                    0,
                    ROW_GAP,
                    column().children(rest).into_any_element(),
                    window,
                    cx,
                )
            })
            .flatten();
        let switch = |id: &SharedString, text: String, on: Entity<bool>| {
            let owner = cx.entity().downgrade();
            Button::new(id.clone())
                .relative()
                .self_start()
                .flex()
                .items_center()
                .gap_1()
                .text_size(theme::font(12.))
                // As the text around it: a button's own lines are tight.
                .line_height(theme::line_height())
                .text_color(p.accent)
                .cursor_pointer()
                .accessibility_label(text.clone())
                .child(text)
                .child(self.icon_probe(id))
                .on_click(move |_, _, cx| {
                    on.update(cx, |on, _| *on = !*on);
                    let _ = owner.update(cx, |_, cx| cx.notify());
                })
        };
        column()
            .children(first)
            .children(rest)
            .when(private, |d| {
                let text = label(if shown {
                    "performance.network.maskIpv6"
                } else {
                    "performance.network.revealIpv6"
                });
                d.child(switch(&privacy, text, reveal))
            })
            .when(total > SHOWN, |d| {
                let toggle = SharedString::from(format!("{id}-toggle"));
                let (text, chevron) = if all {
                    (label("performance.network.showFewer"), "ChevronUp")
                } else {
                    (
                        tr!("performance.network.showAll", count = total),
                        "ChevronDown",
                    )
                };
                d.child(
                    switch(&toggle, text, unfolded)
                        .aria_expanded(all)
                        .child(self.moving_icon(&toggle, chevron, Some(p.accent), Some(px(12.)))),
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
            false,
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
            true,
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
                Look::boxed(label("performance.network.throughput"))
                    .format(MetricFormat::NetworkAlt(bits))
                    .min_height(px(MAIN_MIN))
                    .legend(vec![
                        (label("performance.network.receive"), false),
                        (label("performance.network.send"), true),
                    ]),
                cx,
            ),
            self.perf_stats(stats, rows, false, window),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{RowHeights, mask_and_address};

    #[test]
    fn a_mask_and_its_address_never_show_together() {
        assert_eq!(mask_and_address(0.), (1., 0.));
        assert_eq!(mask_and_address(1.), (0., 1.));
        let mut before = mask_and_address(0.);
        for step in 1..=100 {
            let now = mask_and_address(step as f32 / 100.);
            assert!(now.0 == 0. || now.1 == 0., "{now:?}");
            assert!(now.0 <= before.0 && now.1 >= before.1, "{now:?}");
            before = now;
        }
    }

    #[test]
    fn a_row_grows_from_its_mask_to_its_address() {
        let heights = RowHeights::default();
        assert_eq!(heights.at(0.5), 0.);
        // Until both are laid out, the one that is gives the height.
        heights.mask.set(18.);
        assert_eq!(heights.at(0.5), 18.);
        heights.address.set(36.);
        assert_eq!(heights.at(0.), 18.);
        assert_eq!(heights.at(0.5), 27.);
        assert_eq!(heights.at(1.), 36.);
    }
}
