//! Main-window pacing. Both settings are UI preferences, never sampler settings.
use super::*;
use crate::frontend::widgets::{ButtonExt, Field};
use argus_view_logic::frame_rate::{Choice, PRESETS, parse_custom};

const LIMIT: &str = "motion.frameRate";
const AUTO: &str = "motion.autoReduce";
const INPUT: &str = "customFrameRate";

impl Desktop {
    fn frame_choice(&self) -> Choice {
        self.prefs.get(LIMIT, Choice::Display).validated()
    }

    pub(in crate::frontend) fn current_frame_limit(&self) -> u16 {
        self.frame_pressure.limit(self.frame_choice().fps())
    }

    pub(in crate::frontend) fn apply_frame_limit(&self, window: &Window) {
        window.set_frame_rate_limit(self.current_frame_limit());
    }

    pub(in crate::frontend) fn auto_reduce(&self) -> bool {
        self.prefs.get(AUTO, false)
    }

    pub(in crate::frontend) fn observe_frame_pressure(
        &mut self,
        snapshot: &argus_core::Snapshot,
        latency: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The preference may have changed while the task was queued.
        if !self.auto_reduce() {
            return;
        }
        let load = snapshot
            .hardware
            .gpus
            .iter()
            .fold(snapshot.system.cpu, |load, gpu| load.max(gpu.util));
        if self.frame_pressure.observe(load, latency) {
            self.apply_frame_limit(window);
            self.apply_motion(cx);
            cx.notify();
        }
    }

    fn save_custom_rate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.overlay.inputs.get(INPUT)
            && let Some(rate) = parse_custom(&input.read(cx).value())
        {
            self.preference(LIMIT, json!(Choice::Custom(rate)), window, cx);
        }
    }

    pub(super) fn frame_rate_cards(
        &mut self,
        cards: &mut Vec<SectionCard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choice = self.frame_choice();
        let mut labels = vec![label("settings.motion.limit.display")];
        labels.extend(PRESETS.map(|fps| tr!("settings.motion.limit.rate", fps = fps)));
        labels.push(label("settings.motion.limit.custom"));
        let selected = match choice {
            Choice::Display => Some(0),
            Choice::Preset(fps) => PRESETS.iter().position(|v| *v == fps).map(|i| i + 1),
            Choice::Custom(_) => Some(labels.len() - 1),
        };
        let select = self.select(
            "frameRate",
            label("settings.motion.limit.title"),
            labels,
            selected,
            false,
            move |this, index, window, cx| {
                let next = match index {
                    0 => Choice::Display,
                    i if i <= PRESETS.len() => Choice::Preset(PRESETS[i - 1]),
                    _ => {
                        let rate = match choice {
                            Choice::Display => 24,
                            _ => choice.fps(),
                        };
                        if let Some(input) = this.overlay.inputs.get(INPUT) {
                            input.update(cx, |state, cx| {
                                state.set_value(rate.to_string(), window, cx)
                            });
                        }
                        Choice::Custom(rate)
                    }
                };
                this.preference(LIMIT, json!(next), window, cx);
            },
            cx,
        );
        let mut controls = vec![select];
        if let Choice::Custom(fps) = choice {
            let input =
                self.inline_input(INPUT, &fps.to_string(), Self::save_custom_rate, window, cx);
            let draft = parse_custom(&input.read(cx).value());
            let field = self.text_field(
                &input,
                widgets::input(&input).aria_label(label("settings.motion.limit.title")),
                Field::Boxed,
                label("settings.motion.limit.range").into(),
                true,
                window,
                cx,
            );
            controls.push(div().w(px(90.)).child(field).into_any_element());
            controls.push(
                self.btn(
                    "applyFrameRate",
                    label("settings.motion.limit.apply"),
                    None,
                    Tone::Plain,
                )
                .inert(draft.is_none() || draft == Some(fps))
                .on_click(cx.listener(|this, _, window, cx| this.save_custom_rate(window, cx)))
                .into_any_element(),
            );
        }
        cards.push(self.setting_text(
            "frameRate",
            "GaugeIcon",
            "settings.motion.limit.title",
            "settings.motion.limit.desc",
            controls,
        ));
        let automatic = self.toggle(
            "autoReduce",
            label("settings.motion.reduce.title"),
            self.auto_reduce(),
            false,
            |this, on, window, cx| {
                this.preference(AUTO, json!(on), window, cx);
            },
            window,
            cx,
        );
        cards.push(self.setting_text(
            "autoReduce",
            "BoltIcon",
            "settings.motion.reduce.title",
            if self.frame_pressure.reduced() {
                "settings.motion.reduce.active"
            } else {
                "settings.motion.reduce.desc"
            },
            vec![automatic],
        ));
    }
}
