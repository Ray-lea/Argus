//! Data and history: the sampling interval and the background intervals
//! (the tray's is on the Components page), freeing memory while the window
//! is hidden, the byte and network units and clearing the history. The
//! history's own cards are in `history::settings`.
use super::super::section_rail::{SectionCard, folding};
use super::*;
use crate::frontend::backend::settings_edit::typed_power_calibration;
use crate::frontend::units::{self, ByteUnit, ByteUnitExt, MEGA};
use crate::settings::Settings;

/// The background interval the settings hold for `away` ("minimized" or
/// "tray"), ms.
fn background_interval(settings: &Settings, away: &str) -> u64 {
    if away == "minimized" {
        settings.minimized_interval
    } else {
        settings.tray_interval
    }
}

impl Desktop {
    // ---- Data -------------------------------------------------------------------

    pub(super) fn data_cards(
        &mut self,
        cards: &mut Vec<SectionCard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let intervals = [500u64, 1000, 2000, 5000];
        let current = self.interval;
        let interval = self.select(
            "sample-interval",
            label("shell.interval.label"),
            intervals
                .iter()
                .map(|ms| {
                    tr!(
                        "shell.interval.option",
                        seconds = crate::regional::seconds(*ms)
                    )
                })
                .collect(),
            intervals.iter().position(|ms| *ms == current),
            false,
            move |this, index, window, cx| {
                this.act(FrontendAction::Interval(intervals[index]), window, cx)
            },
            cx,
        );
        cards.push(self.setting_text(
            "interval",
            "TimerIcon",
            "shell.interval.label",
            "settings.data.intervalDesc",
            vec![interval],
        ));
        // The tray's interval is on the Components page.
        cards.push(self.background_card(
            "settings",
            "minimizedInterval",
            "MinimizeIcon",
            "minimized",
            window,
            cx,
        ));
        let minutes = self.release_hidden_minutes();
        let release = self.select(
            "settings-release-hidden",
            label("settings.data.releaseHidden.title"),
            RELEASE_HIDDEN_MINUTES
                .iter()
                .map(|m| match m {
                    0 => label("settings.data.releaseHidden.never"),
                    _ => tr!("settings.data.releaseHidden.option", minutes = *m),
                })
                .collect(),
            RELEASE_HIDDEN_MINUTES.iter().position(|m| *m == minutes),
            false,
            move |this, index, window, cx| {
                this.preference(
                    "memory.releaseHidden",
                    json!(RELEASE_HIDDEN_MINUTES[index]),
                    window,
                    cx,
                );
            },
            cx,
        );
        cards.push(self.setting_text(
            "releaseHidden",
            "MemoryIcon",
            "settings.data.releaseHidden.title",
            "settings.data.releaseHidden.desc",
            vec![release],
        ));
        let byte_unit = ByteUnit::load(&self.prefs);
        let byte_units = self.select(
            "settings-byte-unit",
            label("settings.data.byteUnit.title"),
            ByteUnit::ALL
                .iter()
                .map(|unit| label(&format!("settings.data.byteUnit.{}", unit.key())))
                .collect(),
            ByteUnit::ALL.iter().position(|unit| *unit == byte_unit),
            false,
            move |this, index, window, cx| {
                this.preference(
                    units::PREFERENCE,
                    json!(ByteUnit::ALL[index].key()),
                    window,
                    cx,
                );
            },
            cx,
        );
        cards.push(self.setting_text(
            "byteUnit",
            "ByteUnitIcon",
            "settings.data.byteUnit.title",
            "settings.data.byteUnit.desc",
            vec![byte_units],
        ));
        let unit = self.prefs.get::<String>("netUnit", "bytes".into());
        let units = self.segments(
            "setting-netUnit",
            vec![
                (
                    byte_unit.rate_symbol(MEGA).into(),
                    None,
                    FrontendAction::Preference("netUnit".into(), json!("bytes")),
                    unit != "bits",
                ),
                (
                    "Mbps".into(),
                    None,
                    FrontendAction::Preference("netUnit".into(), json!("bits")),
                    unit == "bits",
                ),
            ],
            cx,
        );
        cards.push(self.setting_text(
            "netUnit",
            "TransferIcon",
            "settings.data.netUnit.title",
            "settings.data.netUnit.desc",
            vec![units],
        ));
        let input = self.power_calibration_box(window, cx);
        let saved = factor_text(self.held.settings.power_calibration);
        // A box that is not being typed in shows the factor saved, which a
        // save answered or an import may change.
        if !input.read(cx).focus_handle(cx).is_focused(window) && input.read(cx).value() != saved {
            input.update(cx, |state, cx| state.set_value(saved, window, cx));
        }
        let field = self.labelled_text_field(
            &input,
            widgets::input(&input).suffix(
                div()
                    .flex_none()
                    .text_size(theme::font(13.))
                    .text_color(self.nav.palette.muted)
                    .child(label("settings.data.powerCalibration.unit")),
            ),
            SharedString::from("1"),
            label("settings.data.powerCalibration.title").into(),
            true,
            window,
            cx,
        );
        cards.push(self.setting_text(
            "powerCalibration",
            "PulseIcon",
            "settings.data.powerCalibration.title",
            "settings.data.powerCalibration.desc",
            vec![div().w(px(110.)).child(field).into_any_element()],
        ));
        self.history_cards(cards, window, cx);
    }

    /// The box of the power calibration factor, made once while the settings
    /// page is open: Enter or leaving it saves the factor typed, and text that
    /// is no factor of the allowed range gives way to the factor saved again.
    fn power_calibration_box(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        const BOX: &str = "powerCalibration";
        if let Some(input) = self.overlay.inputs.get(BOX).cloned() {
            return input;
        }
        let saved = factor_text(self.held.settings.power_calibration);
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(saved, window, cx);
            state
        });
        self.subscriptions.push(cx.subscribe_in(
            &input,
            window,
            move |this, input, event, window, cx| {
                if !matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    return;
                }
                let text = input.read(cx).value().to_string();
                match typed_power_calibration(&text) {
                    Some(edit) => this.edit_settings(edit, window, cx),
                    None => {
                        let saved = factor_text(this.held.settings.power_calibration);
                        input.update(cx, |state, cx| state.set_value(saved, window, cx));
                        cx.notify();
                    }
                }
            },
        ));
        self.overlay.inputs.insert(BOX.into(), input.clone());
        input
    }

    pub(in crate::frontend) fn clear_history(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let size = theme::bytes(
            self.held
                .history_usage
                .get()
                .map_or(0., |usage| usage.usage.bytes as f64),
            false,
        );
        self.ask(
            label("settings.data.history.confirm.title"),
            tr!("settings.data.history.confirm.body", size = size),
            label("settings.data.history.clear"),
            true,
            |this, window, cx| {
                if this.options.fixture.is_some() {
                    return;
                }
                this.overlay.busy.insert("clearHistory".into());
                this.request(
                    crate::app_command::AppCommand::ClearHistory,
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    /// How often to sample while minimized or in the tray. `superseded` while
    /// a monitor keeps sampling at the refresh interval (`background_superseded`):
    /// faded, yet it still takes a choice for when the interval applies again.
    pub(in crate::frontend) fn background_select(
        &self,
        place: &str,
        away: &'static str,
        superseded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = background_interval(&self.held.settings, away);
        let choices = crate::settings::BACKGROUND_INTERVALS;
        self.select_superseded(
            format!("{place}-background-{away}"),
            label(&format!("settings.data.{away}.title")),
            choices
                .iter()
                .map(|ms| {
                    tr!(
                        "shell.interval.option",
                        seconds = crate::regional::seconds(*ms)
                    )
                })
                .collect(),
            choices.iter().position(|ms| *ms == current),
            superseded,
            move |this, index, window, cx| {
                let ms = choices[index];
                this.edit_settings(
                    crate::frontend::backend::settings_edit::background_intervals(away, ms),
                    window,
                    cx,
                );
            },
            cx,
        )
    }

    /// A background interval's card, its description saying when it applies
    /// (`sampler::WindowState`): minimized to the taskbar, or closed to the
    /// background or hidden in the tray, so the two are not taken for each
    /// other. While the interval does not apply (the desktop or taskbar
    /// monitor keeps sampling at the refresh interval,
    /// `shell::sampling_state`), its drop-down is faded and a note under the
    /// description says which monitor and how often it samples instead. The
    /// note unfolds and folds away as a monitor turns on and off, saying
    /// what it said last while it goes.
    pub(in crate::frontend) fn background_card(
        &self,
        place: &str,
        id: &str,
        glyph: &str,
        away: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let superseded = self.background_superseded(away);
        let select = self.background_select(place, away, superseded.is_some(), cx);
        let title = label(&format!("settings.data.{away}.title"));
        let desc_text = label(&format!("settings.data.{away}.desc"));
        let note = SharedString::from(format!("{place}-{id}-pace"));
        let last = window
            .use_keyed_state(SharedString::from(format!("{note}-last")), cx, |_, _| {
                Cell::new((false, true))
            })
            .read(cx);
        let monitors = superseded
            .inspect(|&now| last.set(now))
            .unwrap_or(last.get());
        let note = folding(
            note,
            superseded.is_some(),
            0,
            0.,
            self.background_pace_note(monitors),
            window,
            cx,
        );
        let fast = superseded.is_none() && background_interval(&self.held.settings, away) < 5000;
        let fast_note = folding(
            SharedString::from(format!("{place}-{id}-fast")),
            fast,
            0,
            0.,
            self.background_fast_note(),
            window,
            cx,
        );
        let desc = div()
            .child(desc_text.clone())
            .children(note)
            .children(fast_note);
        SectionCard::new(
            self.setting(
                id,
                self.glyph(glyph),
                title.clone(),
                Some(desc.into_any_element()),
                None,
                vec![select],
            ),
            [title, desc_text],
        )
    }

    /// Whether the desktop and the taskbar monitor are on, when either is
    /// and so keeps sampling at the refresh interval instead of `away`'s;
    /// none while that is the refresh interval anyway.
    fn background_superseded(&self, away: &str) -> Option<(bool, bool)> {
        let settings = &self.held.settings;
        if background_interval(settings, away) == self.interval {
            return None;
        }
        // As `sync_monitors` and `shell::apply_taskbar_monitor` decide.
        let desktop =
            settings.desktop_monitor.enabled && !settings.desktop_monitor.metrics.is_empty();
        let taskbar = settings.taskbar_monitor.enabled;
        (desktop || taskbar).then_some((desktop, taskbar))
    }

    /// Which monitors keep the refresh interval, and how often that samples.
    fn background_pace_note(&self, (desktop, taskbar): (bool, bool)) -> AnyElement {
        let seconds = crate::regional::seconds(self.interval);
        let text = match (desktop, taskbar) {
            (true, true) => tr!("settings.data.monitorPace.both", seconds = seconds),
            (true, false) => tr!("settings.data.monitorPace.desktop", seconds = seconds),
            _ => tr!("settings.data.monitorPace.taskbar", seconds = seconds),
        };
        let p = self.nav.palette;
        div()
            .pt(px(6.))
            .flex()
            .gap(px(6.))
            .text_color(p.ink)
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(1.))
                    .child(icon("InfoIcon", p.accent)),
            )
            .child(div().flex_1().min_w_0().child(text))
            .into_any_element()
    }

    /// Soft inline note when a background interval under 5 s is selected.
    fn background_fast_note(&self) -> AnyElement {
        let p = self.nav.palette;
        div()
            .pt(px(6.))
            .flex()
            .gap(px(6.))
            .text_color(p.ink)
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(1.))
                    .child(icon("InfoIcon", p.heat)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(label("settings.data.background.fastHint")),
            )
            .into_any_element()
    }
}

/// The calibration factor as its box shows it: in the regional decimal
/// format, without trailing zeros ("1", "1.5"; "1,5" where the decimal
/// separator is a comma).
fn factor_text(factor: f32) -> String {
    crate::regional::decimal(f64::from(factor), 2)
}

#[cfg(test)]
mod tests {
    use super::factor_text;

    #[test]
    fn a_factor_shows_without_trailing_zeros() {
        assert_eq!(factor_text(1.0), "1");
        assert_eq!(factor_text(1.5), "1.5");
        assert_eq!(factor_text(2.25), "2.25");
        assert_eq!(factor_text(10.0), "10");
        assert_eq!(factor_text(0.1), "0.1");
    }
}
