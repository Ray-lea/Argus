//! The device list's hover card. GPUI owns the delay and keeps the card
//! open while the pointer moves from the device to an application.
use super::super::super::*;
use super::rail_view::{Device, available_devices};
use argus_core::monitors::{Metric, Reading};
use std::sync::Weak;

fn card_metric(kind: &str) -> Option<Metric> {
    match kind {
        "cpu" => Some(Metric::Cpu),
        "memory" => Some(Metric::Memory),
        "gpu" => Some(Metric::Gpu),
        "disk" => Some(Metric::DiskActive),
        "network" => Some(Metric::Network),
        _ => None,
    }
}

/// Use the same keys as the monitors, including the suffix that tells
/// otherwise identical GPUs apart. The order of the rail can change.
fn reading(metric: Metric, stable: &str) -> Reading {
    Reading {
        metric,
        device: metric.per_device().then(|| stable.to_owned()),
    }
}

impl Device {
    pub(super) fn with_app_card(
        &self,
        row: Button,
        list: &ScrollHandle,
        opened: &Rc<Cell<Option<String>>>,
        cx: &Context<Desktop>,
    ) -> Button {
        let Some(metric) = card_metric(self.kind) else {
            return row;
        };
        let desktop = cx.entity().downgrade();
        let id = self.id.clone();
        let list = list.clone();
        let opened = opened.clone();
        row.child(keep_device_long_press())
            .hoverable_tooltip(move |window, cx| {
                opened.set(Some(id.clone()));
                let x = window.mouse_position().x;
                let edge = list.bounds().right();
                cx.new(|_| AppCard {
                    desktop: desktop.clone(),
                    id: id.clone(),
                    metric,
                    x,
                    edge,
                    sample: Weak::new(),
                    appearance: (false, 0),
                    content: None,
                    drawn: false,
                })
                .into()
            })
    }
}

/// GPUI tooltips normally claim a long press. Stop it before the tooltip
/// sees it, leaving Windows' default right click to open the device menu.
fn keep_device_long_press() -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        |_, hitbox, window, _| {
            let hitbox = hitbox.clone();
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && event.phase == TouchPhase::Started
                    && hitbox.is_hovered(window)
                {
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// GPUI places the tooltip one pixel from the pointer. Leave the space
/// over the list transparent so the next row still receives clicks.
fn card_layout(preferred: Pixels, viewport: Pixels, x: Pixels, edge: Pixels) -> (Pixels, Pixels) {
    let gap = (edge - x).max(px(0.));
    let room = viewport - x - gap - px(2.);
    if room >= px(240.) {
        return (gap, preferred.min(room));
    }
    // At the narrowest sizes let GPUI choose the wider side of the
    // pointer. Even if the card must overlap the rail, it cannot cover x.
    (px(0.), preferred.min(x.max(viewport - x) - px(2.)))
}

pub(in crate::frontend) struct AppCard {
    desktop: WeakEntity<Desktop>,
    id: String,
    metric: Metric,
    x: Pixels,
    edge: Pixels,
    // Reuse rankings across chart frames without keeping a snapshot alive.
    sample: Weak<argus_core::Snapshot>,
    // Device colors follow the theme. Icons also depend on the display scale.
    appearance: (bool, u32),
    content: Option<(Device, tray::ApplicationList)>,
    // A menu can hide the card without invalidating the cached sample.
    drawn: bool,
}

impl AppCard {
    pub(super) fn inspect(&self) -> Option<Value> {
        if !self.drawn {
            return None;
        }
        let (device, apps) = self.content.as_ref()?;
        Some(apps.inspect_device_card(&device.id))
    }

    fn card(&mut self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let owner = self.desktop.upgrade()?;
        let desktop = owner.read(cx);
        if desktop.nav.page != Page::Performance
            || menu_presence::in_the_way(cx)
            || desktop.overlay.modal.is_some()
            || desktop.nav.drag.is_some()
            || cx.has_active_drag()
        {
            return None;
        }
        let p = desktop.nav.palette;
        let snapshot = desktop.snapshot.as_ref()?;
        let scale = window.scale_factor();
        let appearance = (p.dark, scale.to_bits());
        if self.appearance != appearance
            || !std::ptr::eq(self.sample.as_ptr(), Arc::as_ptr(snapshot))
        {
            if desktop.options.fixture.is_some() {
                desktop.trace.device_card.replace(Some(cx.weak_entity()));
            }
            self.sample = Arc::downgrade(snapshot);
            self.appearance = appearance;
            self.content = available_devices(Some(snapshot), p)
                .into_iter()
                .find(|device| device.id == self.id)
                .and_then(|device| {
                    let reading = reading(self.metric, &device.stable);
                    Some((device, desktop.reading_applications(&reading, scale)?))
                });
        }
        let (device, apps) = self.content.as_ref()?;
        let (family, fallbacks) = theme::tooltip_font();
        let (gap, width) = card_layout(
            theme::font(340.),
            window.viewport_size().width,
            self.x,
            self.edge,
        );
        let mut card = div()
            .occlude()
            .w(width)
            .rounded(px(8.))
            .border_1()
            .border_color(p.stroke_strong)
            .bg(widgets::solid(p.tip))
            .text_color(p.ink)
            .font_family(family)
            .text_size(theme::font(13.))
            .line_height(relative(1.4))
            .pb(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .pt(px(12.))
                    .child(
                        div()
                            .size(px(8.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(device.color),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(device.title.clone()),
                    )
                    .when_some(device.model_line(), |line, model| {
                        line.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_right()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(model.to_owned()),
                        )
                    }),
            )
            .child(apps.view(p, device.color, Some(width), |index, app, body| {
                let owner = self.desktop.clone();
                let (pid, created) = app.target();
                app.button()
                    .hover(move |style| style.bg(p.hover))
                    .pr(px(8.))
                    .child(body)
                    .when(desktop.options.test, |row| {
                        row.child(layout::anchor_probe(
                            format!("device-app-{index}"),
                            desktop.nav.anchors.clone(),
                        ))
                    })
                    .on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |desktop, cx| {
                            desktop.reveal_process_payload(
                                json!({"pid": pid, "createTime": created}),
                                window,
                                cx,
                            );
                        });
                    })
                    .into_any_element()
            }));
        card.text_style().font_fallbacks = Some(fallbacks);
        Some(div().pl(gap).child(card))
    }
}

impl Render for AppCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = self.card(window, cx);
        self.drawn = card.is_some();
        charts::layered(card.unwrap_or_else(div))
    }
}

#[cfg(test)]
mod tests {
    use super::{card_layout, card_metric, reading};
    use argus_core::monitors::{Metric, Reading};
    use gpui_kit::px;

    #[test]
    fn a_click_at_the_hover_position_still_reaches_the_device() {
        for x in [110., 180., 315., 320., 380.] {
            let (gap, width) = card_layout(px(523.), px(640.), px(x), px(430.));
            assert!(width + gap + px(1.) <= px(x) || width + gap + px(x + 1.) <= px(640.));
        }
    }

    #[test]
    fn moving_down_the_list_keeps_the_rows_clear() {
        for x in [20., 130., 249.] {
            let (gap, width) = card_layout(px(340.), px(1120.), px(x), px(250.));
            assert_eq!(px(x) + gap, px(250.));
            assert_eq!(width, px(340.));
        }
    }

    #[test]
    fn rail_cards_follow_the_same_devices_as_monitor_readings() {
        for (kind, metric) in [("cpu", Metric::Cpu), ("memory", Metric::Memory)] {
            assert_eq!(
                reading(card_metric(kind).unwrap(), kind),
                Reading::from(metric)
            );
        }
        for (kind, metric) in [
            ("gpu", Metric::Gpu),
            ("network", Metric::Network),
            ("disk", Metric::DiskActive),
        ] {
            let key = format!("{kind}:contoso#2");
            let card = reading(card_metric(kind).unwrap(), &key);
            assert_eq!(card.metric, metric);
            assert_eq!(card.device.as_deref(), Some(key.as_str()));
            assert_eq!(Reading::parse(&card.text()), Some(card));
        }
        assert!(card_metric("npu").is_none());
        assert!(card_metric("battery").is_none());
    }
}
