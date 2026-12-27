//! Clickable system readings between the version and the refresh controls.

use super::*;
use argus_core::Snapshot;
use argus_view_logic::status;
use units::{ByteUnit, GIGA, MEGA};

const UPTIME: &str = "status-uptime";
const MEMORY: &str = "status-memory";
const GPU: &str = "status-gpu";
const NPU: &str = "status-npu";
const BATTERY: &str = "status-battery";
const CPU: &str = "status-cpu";
const NETWORK: &str = "status-network";
const HUNG: &str = "status-hung";

struct Figure {
    id: &'static str,
    title: String,
    value: String,
    glyph: Option<&'static str>,
}

impl Figure {
    fn new(id: &'static str, key: &str, value: String) -> Self {
        Self {
            id,
            title: label(key),
            value,
            glyph: (id == HUNG).then_some("WarningIcon"),
        }
    }

    fn width(&self, window: &Window, cx: &App) -> Pixels {
        let text = |s: &str| theme::text_width(s, theme::font(12.), window, cx).ceil();
        let mut width = px(8.);
        if self.glyph.is_some() {
            width += px(13. + 4.);
        }
        if !self.title.is_empty() {
            width += text(&self.title) + px(4.);
        }
        width + text(&self.value)
    }
}

fn used_total(used: u64, total: u64) -> String {
    let units = ByteUnit::current();
    let scale = if (total as f64) < units.multiple(GIGA) {
        MEGA
    } else {
        GIGA
    };
    let total = total as f64 / units.multiple(scale);
    let used = used as f64 / units.multiple(scale);
    let digits = usize::from(total.fract() != 0.);
    crate::regional::number!("{used:.1} / {total:.digits$} {}", units.symbol(scale))
}

fn rates(snapshot: &Snapshot, bits: bool) -> (String, String) {
    let nics = &snapshot.hardware.nics;
    let rate = |bytes| {
        if bytes == 0. {
            theme::idle_rate(bits)
        } else {
            theme::network(bytes, bits)
        }
    };
    (
        rate(nics.iter().map(|n| n.rx as f64).sum()),
        rate(nics.iter().map(|n| n.tx as f64).sum()),
    )
}

impl Desktop {
    pub(super) fn status_figures(
        &self,
        (regular, compact): (Pixels, Pixels),
        window: &Window,
        cx: &Context<Self>,
    ) -> (bool, Div) {
        let mut row = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .h(px(17.) + theme::text_growth(12., 1.4));
        let Some(snapshot) = self.snapshot.as_deref() else {
            return (regular < px(0.), row);
        };
        let sys = &snapshot.system;
        let hw = &snapshot.hardware;
        let mut up = Figure::new(
            UPTIME,
            "shell.status.uptime",
            units::status_uptime(sys.uptime_ms as f64 / 1000.),
        );
        let hung = status::unresponsive(snapshot).len();
        let mut alert = (hung > 0)
            .then(|| Figure::new(HUNG, "processes.marks.hung", theme::count(hung as f64)));
        // Reserve the alert at the end, before adding optional figures. The
        // controls give up their labels before the uptime gives up its value.
        let mut up_width = up.width(window, cx);
        let mut alert_width = alert
            .as_ref()
            .map_or(px(0.), |a| a.width(window, cx) + px(12.));
        let narrow = regular < up_width + alert_width;
        let gap = px(if narrow { 4. } else { 12. });
        let room = if narrow { compact } else { regular };
        if room < up_width + alert_width
            && let Some(a) = &mut alert
        {
            a.title.clear();
            alert_width = a.width(window, cx) + gap;
        }
        if room < up_width + alert_width {
            up.title.clear();
            up_width = up.width(window, cx);
        }
        if room < up_width + alert_width {
            let minutes = sys.uptime_ms / 60_000;
            up.value = format!("{}:{:02}", minutes / 60, minutes % 60);
            up.glyph = Some("TimerIcon");
            up_width = up.width(window, cx);
        }
        if room < up_width + alert_width {
            up.glyph = None;
            up_width = up.width(window, cx);
        }
        if room < up_width + alert_width {
            up.value.clear();
            up.glyph = Some("TimerIcon");
            up_width = px(8. + 13.);
        }

        let p = self.nav.palette;
        let button = |figure: Figure| {
            let id = figure.id;
            let color = if id == HUNG { p.io } else { p.muted };
            let accessible = match id {
                UPTIME => format!(
                    "{} {}",
                    label("shell.status.uptime"),
                    units::status_uptime(sys.uptime_ms as f64 / 1000.)
                ),
                HUNG => format!("{} {}", label("processes.marks.hung"), figure.value),
                _ => format!("{} {}", figure.title, figure.value),
            };
            Button::new(id)
                .relative()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(4.))
                .px(px(4.))
                .h(px(20.) + theme::text_growth(12., 1.4))
                .rounded(px(4.))
                .text_color(if id == HUNG { color } else { p.faint })
                .hover(move |style| style.bg(p.hover))
                .active(move |style| style.bg(p.press))
                .accessibility_label(accessible)
                .when_some(figure.glyph, |b, glyph| {
                    b.child(icon(glyph, color).size(px(13.)))
                })
                .when(!figure.title.is_empty(), |b| b.child(figure.title))
                .when(!figure.value.is_empty(), |b| {
                    b.child(div().text_color(color).child(figure.value))
                })
                .child(anchor_probe(id, self.nav.anchors.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.open_status(id, window, cx)))
        };
        row = row.gap(gap);
        if up_width > room {
            return (narrow, row);
        }
        row = row.child(button(up));
        let mut left = room - up_width - alert_width;
        let mut add = |figure: Figure| {
            let width = figure.width(window, cx) + gap;
            if width <= left {
                left -= width;
                Some(button(figure))
            } else {
                None
            }
        };
        if let Some((_, seconds)) = status::runtime(hw) {
            row = row.children(add(Figure::new(
                BATTERY,
                "shell.status.runtime",
                pages::performance::duration(seconds.into()),
            )));
        }
        if self.nav.page == Page::Processes && self.vitals_target() > px(0.) {
            if sys.mem_total > 0 {
                row = row.children(add(Figure::new(
                    MEMORY,
                    "shell.status.availableMemory",
                    theme::memory(sys.mem_available as f64),
                )));
            }
            if let Some(gpu) = status::dedicated(hw) {
                row = row.children(add(Figure::new(
                    GPU,
                    "shell.status.dedicated",
                    used_total(gpu.dedicated_used, gpu.info.dedicated_total),
                )));
            }
        } else {
            row = row.children(add(Figure::new(
                CPU,
                "common.resource.cpu",
                format!("{}%", sys.cpu.round()),
            )));
            if let Some(percent) = status::used_percent(sys.mem_used, sys.mem_total) {
                row = row.children(add(Figure::new(
                    MEMORY,
                    "common.resource.memory",
                    format!("{}%", percent.round()),
                )));
            }
            if let Some(n) = argus_view_logic::monitor_projection::busiest_npu(hw) {
                row = row.children(add(Figure::new(
                    NPU,
                    "common.resource.npu",
                    n.util
                        .map(|v| format!("{}%", v.round()))
                        .unwrap_or_else(|| label("format.missing")),
                )));
            }
            if !hw.nics.is_empty() {
                let (rx, tx) = rates(
                    snapshot,
                    self.prefs.get::<String>("netUnit", "bytes".into()) == "bits",
                );
                row = row.children(add(Figure {
                    id: NETWORK,
                    title: String::new(),
                    value: format!("↓ {rx}   ↑ {tx}"),
                    glyph: None,
                }));
            }
        }
        if up_width + alert_width <= room
            && let Some(a) = alert
        {
            row = row.child(button(a));
        }
        (narrow, row)
    }

    fn open_status(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let items = if id == HUNG {
            let Some(snapshot) = self.snapshot.as_deref() else {
                return;
            };
            let targets = status::unresponsive(snapshot);
            let reveal = |p: &argus_core::ProcessRow| {
                FrontendAction::RevealProcess(json!({
                    "pid": p.pid, "createTime": p.create_time.0, "selectOnly": true
                }))
            };
            match targets.as_slice() {
                [] => return,
                [only] => return self.act(reveal(only), window, cx),
                _ => targets
                    .into_iter()
                    .map(|p| {
                        MenuItem::new(p.name.to_string(), reveal(p))
                            .icon("WarningIcon")
                            .detail(format!("PID {}", p.pid))
                    })
                    .collect(),
            }
        } else if let Some(items) = self.status_details(id) {
            items
        } else {
            return;
        };
        self.open_anchored(items, id, Side::AboveStart, window, cx);
    }

    /// The same snapshot supplies both the bar and an open reading.
    pub(in crate::frontend) fn status_details(&self, id: &str) -> Option<Vec<MenuItem>> {
        let snapshot = self.snapshot.as_deref()?;
        let sys = &snapshot.system;
        let hw = &snapshot.hardware;
        let item = |key: &str, value: String| {
            let mut row = MenuItem::new(label(key), FrontendAction::CloseOverlay)
                .disabled(true)
                .detail(value);
            row.reading = true;
            row
        };
        let count = |value: u32| theme::count(f64::from(value));
        let missing = || label("format.missing");
        Some(match id {
            UPTIME => vec![
                item(
                    "shell.status.boot",
                    status::started(snapshot)
                        .map_or_else(missing, |ms| pages::date_time(ms as f64)),
                ),
                item(
                    "shell.status.uptime",
                    units::status_uptime(sys.uptime_ms as f64 / 1000.),
                ),
                item("performance.cpu.processes", count(sys.process_count)),
                item("shell.status.threads", count(sys.thread_count)),
                item("shell.status.handles", count(sys.handle_count)),
            ],
            MEMORY => vec![
                item(
                    "shell.status.availableMemory",
                    theme::memory(sys.mem_available as f64),
                ),
                item(
                    "performance.memory.usage",
                    used_total(sys.mem_used, sys.mem_total),
                ),
                item("shell.status.cached", theme::memory(sys.cached as f64)),
                item(
                    "shell.status.pagedPool",
                    theme::memory(sys.kernel_paged as f64),
                ),
            ],
            NPU => hw
                .npus
                .iter()
                .enumerate()
                .map(|(index, n)| {
                    MenuItem::new(
                        format!("{} {index} · {}", label("common.resource.npu"), n.name),
                        FrontendAction::Device(format!("npu:{}", n.id)),
                    )
                    .detail(n.util.map_or_else(missing, |v| format!("{}%", v.round())))
                })
                .collect(),
            GPU => {
                if let Some(gpu) = status::dedicated(hw) {
                    vec![
                        item("common.resource.gpu", gpu.info.name.clone()),
                        item(
                            "shell.status.dedicated",
                            used_total(gpu.dedicated_used, gpu.info.dedicated_total),
                        ),
                        item(
                            "performance.memory.available",
                            theme::memory(
                                gpu.info.dedicated_total.saturating_sub(gpu.dedicated_used) as f64,
                            ),
                        ),
                    ]
                } else {
                    vec![item("shell.status.dedicated", missing())]
                }
            }
            BATTERY => {
                if let Some((battery, seconds)) = status::runtime(hw) {
                    let mut items = vec![
                        item(
                            "shell.status.runtime",
                            pages::performance::duration(seconds.into()),
                        ),
                        item(
                            "performance.battery.level",
                            format!("{}%", battery.percent.round()),
                        ),
                    ];
                    if let Some(mw) = battery.rate {
                        items.push(item(
                            "performance.battery.dischargeRate",
                            format!("{} W", units::watts(f64::from(mw).abs() / 1000.)),
                        ));
                    }
                    items
                } else {
                    vec![item("shell.status.runtime", missing())]
                }
            }
            CPU => {
                let mut items = vec![item(
                    "performance.cpu.utilization",
                    format!("{}%", sys.cpu.round()),
                )];
                if let Some(mhz) = hw.cpu_mhz {
                    items.push(item(
                        "performance.cpu.speed",
                        crate::regional::number!("{:.2} GHz", f64::from(mhz) / 1000.),
                    ));
                }
                items.push(item("shell.status.threads", count(sys.thread_count)));
                items
            }
            NETWORK => {
                let (rx, tx) = rates(
                    snapshot,
                    self.prefs.get::<String>("netUnit", "bytes".into()) == "bits",
                );
                vec![
                    item("performance.network.receive", rx),
                    item("performance.network.send", tx),
                ]
            }
            _ => return None,
        })
    }
}
