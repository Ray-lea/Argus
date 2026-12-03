//! Motion: the interface motion switch, the chart animation choice (both
//! shown in the onboarding as well), and the rendering GPU choice.
use super::*;
use crate::settings::{GraphicsAdapter, SelectedAdapter, adapter_ordinals};

fn clipped_gpu(name: &str) -> String {
    const MAX: usize = 56;
    if name.chars().count() <= MAX {
        name.to_owned()
    } else {
        name.chars().take(MAX - 1).chain(Some('…')).collect()
    }
}

impl Desktop {
    /// The interface motion toggle (also used by the onboarding).
    pub(in crate::frontend) fn motion_toggle(
        &self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.toggle(
            id.to_owned(),
            label("settings.motion.ui.title"),
            !cx.reduce_motion(),
            false,
            |this, on, window, cx| {
                this.preference("uiMotion", json!(if on { "on" } else { "off" }), window, cx);
            },
            window,
            cx,
        )
    }

    /// The chart animation choice, labelled with frame rates (also used by the onboarding).
    pub(in crate::frontend) fn chart_select(
        &self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fps = |mode| {
            (1. / motion::frame_period(mode, window.refresh_interval(cx)).as_secs_f64()).round()
                as u32
        };
        let modes = ["fluid", "balanced", "pixel", "off"];
        let current = self
            .prefs
            .get::<Option<String>>("motion.chartMode", None)
            .unwrap_or_else(|| {
                if crate::platform::system_motion() {
                    "fluid"
                } else {
                    "off"
                }
                .into()
            });
        self.select(
            id.to_owned(),
            label("settings.motion.chart.title"),
            vec![
                tr!(
                    "settings.motion.chart.fluid",
                    fps = fps(motion::Mode::Fluid)
                ),
                tr!(
                    "settings.motion.chart.balanced",
                    fps = fps(motion::Mode::Balanced)
                ),
                label("settings.motion.chart.pixel"),
                label("settings.motion.chart.off"),
            ],
            modes.iter().position(|m| *m == current),
            false,
            move |this, index, window, cx| {
                this.preference("motion.chartMode", json!(modes[index]), window, cx);
            },
            cx,
        )
    }

    /// The graphics card that draws the interface while hardware acceleration
    /// is on (`set_graphics_adapter`). Faded (`superseded`) while hardware
    /// acceleration is off, yet still openable so the choice is ready when
    /// hardware acceleration is turned back on.
    pub(super) fn gpu_select(
        &self,
        settings: &Value,
        superseded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let adapters: Vec<SelectedAdapter> =
            serde_json::from_value(settings["graphicsAdapters"].clone()).unwrap_or_default();
        let current: GraphicsAdapter =
            serde_json::from_value(settings["graphicsAdapter"].clone()).unwrap_or_default();
        let ordinals = adapter_ordinals(&adapters);
        let mut choices = Vec::with_capacity(adapters.len() + 2);
        let mut labels = Vec::with_capacity(adapters.len() + 2);
        choices.push(GraphicsAdapter::Auto);
        labels.push(label("settings.motion.gpu.auto"));
        for (adapter, ordinal) in adapters.iter().zip(ordinals) {
            let short = clipped_gpu(&adapter.name);
            labels.push(match ordinal {
                Some(index) => tr!("settings.motion.gpu.numbered", name = short, index = index),
                None => short,
            });
            choices.push(GraphicsAdapter::Adapter(adapter.clone()));
        }
        let selected = match &current {
            GraphicsAdapter::Auto => Some(0),
            GraphicsAdapter::Adapter(saved) => match saved.select(&adapters) {
                Some(index) => Some(index + 1),
                None => {
                    let fallback = if saved.name.is_empty() {
                        format!("0x{:04X}:0x{:04X}", saved.vendor_id, saved.device_id)
                    } else {
                        clipped_gpu(&saved.name)
                    };
                    labels.push(tr!("settings.motion.gpu.unavailable", name = fallback));
                    choices.push(GraphicsAdapter::Adapter(saved.clone()));
                    Some(choices.len() - 1)
                }
            },
        };
        self.select_superseded(
            "graphicsAdapter",
            label("settings.motion.gpu.title"),
            labels,
            selected,
            superseded,
            move |this, index, window, cx| {
                if let Some(choice) = choices.get(index) {
                    this.request(
                        crate::app_command::AppCommand::SetGraphicsAdapter {
                            adapter: choice.clone(),
                        },
                        Some(Answer::Settings),
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                }
            },
            cx,
        )
    }
}
