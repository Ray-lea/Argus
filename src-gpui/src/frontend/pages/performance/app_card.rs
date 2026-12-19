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
    pub(super) fn with_app_card(&self, row: Button, cx: &Context<Desktop>) -> Button {
        let Some(metric) = card_metric(self.kind) else {
            return row;
        };
        let desktop = cx.entity().downgrade();
        let id = self.id.clone();
        row.child(keep_device_long_press())
            .hoverable_tooltip(move |window, cx| {
                let x = window.mouse_position().x;
                cx.new(|_| AppCard {
                    desktop: desktop.clone(),
                    id: id.clone(),
                    metric,
                    x,
                    sample: Weak::new(),
                    content: None,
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

/// Keep the initial pointer outside the card even when it fits neither
/// above nor below the row. A click there must still select the device.
fn card_width(preferred: Pixels, viewport: Pixels, x: Pixels) -> Pixels {
    preferred.min(x.max(viewport - x) - px(2.))
}

struct AppCard {
    desktop: WeakEntity<Desktop>,
    id: String,
    metric: Metric,
    x: Pixels,
    // Chart frames can repaint the tooltip between samples. Rank the
    // processes just once per sample and never keep an old snapshot alive.
    sample: Weak<argus_core::Snapshot>,
    content: Option<(Device, tray::ApplicationList)>,
}

impl AppCard {
    fn card(&mut self, window: &Window, cx: &App) -> Option<Div> {
        let owner = self.desktop.upgrade()?;
        let desktop = owner.read(cx);
        if desktop.nav.page != Page::Performance
            || menus::in_the_way(cx)
            || desktop.overlay.modal.is_some()
            || desktop.nav.drag.is_some()
            || cx.has_active_drag()
        {
            return None;
        }
        let p = desktop.nav.palette;
        let snapshot = desktop.snapshot.as_ref()?;
        if !std::ptr::eq(self.sample.as_ptr(), Arc::as_ptr(snapshot)) {
            let device = available_devices(Some(snapshot), p)
                .into_iter()
                .find(|device| device.id == self.id)?;
            let reading = reading(self.metric, &device.stable);
            let apps = desktop.reading_applications(&reading)?;
            self.sample = Arc::downgrade(snapshot);
            self.content = Some((device, apps));
        }
        let (device, apps) = self.content.as_ref()?;
        let (family, fallbacks) = theme::tooltip_font();
        let width = card_width(theme::font(340.), window.viewport_size().width, self.x);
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
            .child(apps.view(p, device.color, width, 8., |index, app, body| {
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
        Some(card)
    }
}

impl Render for AppCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        charts::layered(self.card(window, cx).unwrap_or_else(div))
    }
}

#[cfg(test)]
mod tests {
    use super::{card_metric, card_width, reading};
    use argus_core::monitors::{Metric, Reading};
    use gpui_kit::px;

    #[test]
    fn a_click_at_the_hover_position_still_reaches_the_device() {
        for x in [110., 180., 315., 320., 380.] {
            let width = card_width(px(523.), px(640.), px(x));
            assert!(width + px(1.) <= px(x) || width + px(x + 1.) <= px(640.));
        }
        assert_eq!(card_width(px(340.), px(1120.), px(130.)), px(340.));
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
