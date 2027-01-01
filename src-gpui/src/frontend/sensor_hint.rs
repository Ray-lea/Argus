//! What the main window says of the readings only the kernel sensors give
//! while they give none (#448): why, and the way to the setting that turns
//! them on or mends what stands in the way. A bare "—" read as a fault of
//! Argus's own. The monitors and the reading card write the reason's short
//! word themselves (`monitor_projection::mark_sensor_gaps`).
use super::*;
use argus_core::hardware::{CpuSensors, SensorState};
use argus_core::monitors::Reading;
use argus_view_logic::monitor_projection::Gauge;
use argus_view_logic::sensor_gap::SensorGap;
use widgets::Tone;

/// The kind of sensor bar closed last on the performance page ("off" or
/// "failing"): that bar stays away, and one of the other kind still shows.
pub(super) const DISMISSED: &str = "sensorHintDismissed";

/// The card of Settings → Permissions that mends `gap`: the privileged
/// service's while the sensors cannot reach it, else the sensors' own.
pub(super) fn sensor_card(gap: Option<SensorGap>) -> &'static str {
    match gap {
        Some(SensorGap::Failing(SensorState::ServiceUnavailable)) => "privilegedService",
        _ => "kernelSensors",
    }
}

/// A gap's kind, as a closed bar is remembered.
fn kind(gap: SensorGap) -> &'static str {
    if gap.failing() { "failing" } else { "off" }
}

/// The kernel sensors' icon, as their card in Settings → Permissions shows
/// it: what marks the options whose readings need them.
const MARK: &str = "BoltIcon";

/// The mark's colour: the accent, the warning's while the sensors fail.
fn mark_tint(p: Palette, failing: bool) -> Hsla {
    if failing { p.heat } else { p.accent }
}

/// What leads a sensor bar, and whether it closes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Lead {
    /// A thermometer, or a warning while the sensors fail; a close button.
    Closable,
    /// The mark of the options it speaks of (`sensor_mark`); no close
    /// button.
    Mark,
}

impl Desktop {
    fn cpu_sensors(&self) -> Option<&CpuSensors> {
        self.snapshot.as_ref()?.hardware.cpu_sensors.as_ref()
    }

    /// Why the kernel sensors give nothing now (`SensorGap::of`).
    pub(super) fn sensor_gap(&self) -> Option<SensorGap> {
        SensorGap::of(
            self.kernel_sensors_supported(),
            self.held.settings.kernel_sensors,
            self.cpu_sensors(),
        )
    }

    /// Why a value only the kernel sensors give is missing
    /// (`SensorGap::for_missing`).
    pub(super) fn missing_sensor_gap(&self) -> Option<SensorGap> {
        SensorGap::for_missing(
            self.kernel_sensors_supported(),
            self.held.settings.kernel_sensors,
            self.cpu_sensors(),
        )
    }

    /// Opens Settings → Permissions at the card that mends `gap`, pointing
    /// it out.
    pub(super) fn go_to_sensors(
        &mut self,
        gap: Option<SensorGap>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.window_handle() == self.main_window {
            self.locate_setting("privilege", sensor_card(gap), window, cx);
            cx.notify();
            return;
        }
        // Asked from a window beside the main one, which has the page.
        crate::shell::show_main_at_page(&self.host);
        self.in_main(
            move |this, window, cx| {
                this.locate_setting("privilege", sensor_card(gap), window, cx);
                cx.notify();
            },
            cx,
        );
    }

    /// Says that a probe is left out after the service stopped uncleanly
    /// around it, with the guide's section on trying it again.
    pub(super) fn skipped_probe_note(
        &self,
        id: &str,
        texts: &[&str],
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .items_start()
            .text_color(self.nav.palette.muted)
            .text_size(theme::font(12.))
            .children(texts.iter().map(|text| label(text)))
            .child(self.help_link(id, crate::help::Help::SkippedProbe, cx))
            .into_any_element()
    }

    /// The performance page's bar under the CPU's figures while the sensors
    /// are off or fail: what turning them on gives, or what stands in the
    /// way, with the way to the setting. None where the setting cannot help
    /// and once closed for this kind of gap.
    pub(super) fn cpu_sensor_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let gap = self.sensor_gap()?;
        gap.remedy()?;
        if self.prefs.get::<String>(DISMISSED, String::new()) == kind(gap) {
            return None;
        }
        let body = match gap {
            SensorGap::Off => label(if crate::platform::PAWNIO_SENSOR_DRIVER_SUPPORTED {
                "common.sensorGap.offBody"
            } else {
                "common.sensorGap.offBodyAcpi"
            }),
            _ => gap.reason(),
        };
        Some(
            self.sensor_hint_bar(
                "cpu-sensors",
                gap,
                label(gap.title()),
                Some(body),
                Lead::Closable,
                cx,
            )
            .into_any_element(),
        )
    }

    /// Whether `gauge` says why the kernel sensors give it no value while
    /// they are off or fail (`Part::quiet`): what turning them on, or
    /// mending them, would show. Not for a value a processor does not give.
    pub(super) fn needs_sensors(&self, gauge: &Gauge) -> bool {
        self.sensor_gap()
            .is_some_and(|gap| gap != SensorGap::Unsupported)
            && gauge.parts.first().is_some_and(|part| part.quiet)
    }

    /// A monitor's readings card's bar over its options while some chosen
    /// readings need the kernel sensors (`needs_sensors`): they show a word
    /// in place of a value until then, as their options' tag says.
    pub(super) fn chosen_sensor_bar(
        &self,
        id: &'static str,
        chosen: &[Reading],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let gap = self.sensor_gap()?;
        if !self
            .preview_gauges(chosen)
            .iter()
            .any(|gauge| self.needs_sensors(gauge))
        {
            return None;
        }
        let word = label(gap.word());
        let text = if gap.failing() {
            tr!("common.sensorGap.chosenFailing", word = word)
        } else {
            tr!("common.sensorGap.chosenOff", word = word)
        };
        Some(
            self.sensor_hint_bar(id, gap, text, None, Lead::Mark, cx)
                .into_any_element(),
        )
    }

    /// The mark of an option whose reading needs the kernel sensors
    /// (`needs_sensors`): their icon, tinted as `chosen_sensor_bar`'s, which
    /// leads with it; its name in a tooltip and for assistive technology.
    pub(super) fn sensor_mark(&self, id: SharedString) -> Stateful<Div> {
        let tip = label("common.sensorGap.tag");
        let failing = self.sensor_gap().is_some_and(SensorGap::failing);
        div()
            .id(id)
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(icon(MARK, mark_tint(self.nav.palette, failing)).size(px(13.)))
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
    }

    /// A bar that says why readings only the kernel sensors give are
    /// missing: an icon as `lead` says, a title over a line if any, the
    /// button to the setting where it helps, and a close button for
    /// `Lead::Closable`. Solid fills and a border only: it may sit near a
    /// chart (the chart layer's note in `src-gpui/AGENTS.md`).
    pub(super) fn sensor_hint_bar(
        &self,
        id: &'static str,
        gap: SensorGap,
        title: String,
        body: Option<String>,
        lead: Lead,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.nav.palette;
        let failing = gap.failing();
        let closable = lead == Lead::Closable;
        let (glyph, tint) = match lead {
            Lead::Mark => (MARK, mark_tint(p, failing)),
            Lead::Closable if failing => ("WarningIcon", p.heat),
            Lead::Closable => ("ThermometerIcon", p.accent),
        };
        // Where tests press the buttons (`clickAnchor`).
        let test = self.options.test;
        let anchor = |name: SharedString| {
            let anchors = self.nav.anchors.clone();
            canvas(
                move |bounds, _, _| {
                    anchors.borrow_mut().insert(name.clone(), bounds);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        };
        let button = gap.remedy().map(|key| {
            let name = SharedString::from(format!("{id}-go"));
            self.btn_small(
                name.clone(),
                label(key),
                None,
                if failing { Tone::Plain } else { Tone::Accent },
            )
            .when(test, |button| button.child(anchor(name)))
            .on_click(
                cx.listener(move |this, _, window, cx| this.go_to_sensors(Some(gap), window, cx)),
            )
        });
        let close = closable.then(|| {
            let tip = label("common.close");
            let name = SharedString::from(format!("{id}-close"));
            self.btn_small(name.clone(), "", Some("DismissIcon"), Tone::Ghost)
                .when(test, |button| button.child(anchor(name)))
                .accessibility_label(tip.clone())
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(
                        FrontendAction::Preference(DISMISSED.into(), json!(kind(gap))),
                        window,
                        cx,
                    )
                }))
        });
        div()
            .id(id)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(12.))
            .gap_y(px(8.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(if failing {
                p.heat.opacity(0.45)
            } else {
                p.stroke
            })
            .bg(if failing {
                p.heat.opacity(0.08)
            } else {
                p.layer
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(icon(glyph, tint).size(px(16.)).mt(px(2.)).flex_shrink_0())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(theme::font(13.))
                                    .when(body.is_some(), |title| {
                                        title.font_weight(FontWeight::MEDIUM)
                                    })
                                    .text_color(p.ink)
                                    .child(title),
                            )
                            .children(body.map(|body| {
                                div()
                                    .text_size(theme::font(12.))
                                    .text_color(p.muted)
                                    .child(body)
                            })),
                    ),
            )
            .when(button.is_some() || close.is_some(), |bar| {
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .ml_auto()
                        .children(button)
                        .children(close),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::sensor_card;
    use argus_core::hardware::SensorState;
    use argus_view_logic::sensor_gap::SensorGap;

    #[test]
    fn only_a_missing_service_points_the_sensor_bar_at_the_service_card() {
        assert_eq!(
            sensor_card(Some(SensorGap::Failing(SensorState::ServiceUnavailable))),
            "privilegedService"
        );
        for gap in [
            None,
            Some(SensorGap::Off),
            Some(SensorGap::Unsupported),
            Some(SensorGap::Failing(SensorState::NoData)),
            Some(SensorGap::Failing(SensorState::DriverUnavailable)),
        ] {
            assert_eq!(sensor_card(gap), "kernelSensors", "{gap:?}");
        }
    }
}
