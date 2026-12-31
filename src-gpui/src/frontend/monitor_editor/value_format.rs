//! A monitor's number format (`ValueFormat`), in its editor: one of
//! the presets, which the stage shows at once, or one's own, whose items
//! unfold a row each. A format that no preset matches is one's own.
use super::*;
use crate::settings::{Decimals, ValueFormat};
use argus_view_logic::units::{ByteUnit, MEGA};
use argus_view_logic::value_format::{self as formats, Figure, PRESETS, Unit};

/// A text of the format's (`components.taskbar.format.*`).
fn wording(key: &str) -> String {
    label(&format!("components.taskbar.format.{key}"))
}

/// What a format that no preset matches sets apart from the standard one:
/// "简洁写法、至少 MB/s、2 次平均".
fn summary(format: &ValueFormat, units: ByteUnit) -> String {
    let mut parts = Vec::new();
    if format.brief {
        parts.push(wording("summary.brief"));
    }
    if format.megabytes {
        parts.push(tr!(
            "components.taskbar.format.summary.megabytes",
            unit = units.rate_symbol(MEGA)
        ));
    }
    match format.decimals {
        Decimals::Auto => {}
        Decimals::None => parts.push(wording("summary.whole")),
        Decimals::One => parts.push(wording("summary.tenths")),
        Decimals::Even => parts.push(wording("summary.even")),
    }
    if format.bare {
        parts.push(wording("summary.bare"));
    }
    match format.average {
        2 => parts.push(wording("average.two")),
        3 => parts.push(wording("average.three")),
        _ => {}
    }
    parts.join(&label("common.listSeparator"))
}

/// What tests know `monitor`'s format by.
fn format_id(monitor: Monitor) -> &'static str {
    match monitor {
        Monitor::Desktop => "setting-desktopFormat",
        Monitor::Taskbar => "setting-taskbarFormat",
    }
}

/// What writes the readings of `monitor` as `format`.
fn format_patch(monitor: Monitor, format: ValueFormat) -> MonitorPatch {
    let format = Some(format);
    match monitor {
        Monitor::Desktop => MonitorPatch::Desktop(DesktopMonitorPatch {
            format,
            ..Default::default()
        }),
        Monitor::Taskbar => MonitorPatch::Taskbar(TaskbarMonitorPatch {
            format,
            ..Default::default()
        }),
    }
}

impl Desktop {
    pub(super) fn monitor_format(&self, monitor: Monitor) -> ValueFormat {
        match monitor {
            Monitor::Desktop => self.held.settings.desktop_monitor.format,
            Monitor::Taskbar => self.held.settings.taskbar_monitor.format,
        }
    }

    /// Writes the readings of `monitor` as `format`; none unfolds the items
    /// of the one in use, to make one of one's own.
    pub(in crate::frontend) fn choose_format(
        &mut self,
        monitor: Monitor,
        format: Option<ValueFormat>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.format_open = format.is_none();
        if let Some(format) = format.filter(|format| *format != self.monitor_format(monitor)) {
            self.change_monitor(format_patch(monitor, format), window, cx);
        }
        self.notify_editor(cx);
    }

    /// What the format of `monitor` is called: a preset's name, or what one's
    /// own sets apart; none for the standard one.
    pub(super) fn format_says(&self, monitor: Monitor) -> Option<String> {
        let format = self.monitor_format(monitor);
        match PRESETS.iter().position(|(_, preset)| *preset == format) {
            Some(0) => None,
            Some(at) => Some(wording(&format!("{}.title", PRESETS[at].0))),
            None => Some(summary(&format, ByteUnit::current())),
        }
    }

    /// The number format's card: the presets and one's own, what the one
    /// chosen does, and the items of one's own.
    pub(super) fn format_card(&self, monitor: Monitor, cx: &mut Context<Self>) -> AnyElement {
        let format = self.monitor_format(monitor);
        let units = ByteUnit::current();
        let preset = PRESETS.iter().find(|(_, preset)| *preset == format);
        let own = self.editor.format_open || preset.is_none();
        let choices = PRESETS
            .iter()
            .map(|&(name, written)| {
                (
                    wording(&format!("{name}.title")),
                    None,
                    FrontendAction::MonitorFormat(monitor, Some(written)),
                    !own && written == format,
                )
            })
            .chain([(
                wording("custom"),
                None,
                FrontendAction::MonitorFormat(monitor, None),
                own,
            )])
            .collect();
        let segments =
            self.segments_moved_by(&self.editor.motions, format_id(monitor), choices, cx);
        let note = match preset {
            Some((name, _)) => wording(&format!("{name}.desc")),
            None => summary(&format, units),
        };
        let mut rows = vec![
            div()
                .p(px(super::parts::SIDE))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().flex().child(segments))
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(self.nav.palette.muted)
                        .child(note),
                )
                .into_any_element(),
        ];
        if own {
            rows.extend(self.format_items(monitor, &format, units, cx));
        }
        self.editor_card(Some(label("components.taskbar.format.title")), rows)
    }

    /// What a format is made of, a row each: its name and what it does beside
    /// its choices; a rate's are written as the monitor would write it.
    fn format_items(
        &self,
        monitor: Monitor,
        format: &ValueFormat,
        units: ByteUnit,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let row = |key: &str, desc: Option<String>, choices: Vec<(String, ValueFormat)>| {
            let control = self.monitor_segments(
                format!("{}-{key}", format_id(monitor)),
                choices
                    .into_iter()
                    .map(|(name, changed)| {
                        let patch = format_patch(monitor, changed);
                        (name, patch, changed == *format)
                    })
                    .collect(),
                cx,
            );
            self.editor_row(wording(&format!("{key}.title")), desc, vec![control])
        };
        let rate = |brief: bool| {
            formats::write(
                Figure {
                    unit: Unit::Rate { bits: false },
                    value: 1.2 * units.multiple(MEGA),
                },
                &ValueFormat {
                    brief,
                    ..ValueFormat::default()
                },
                units,
            )
        };
        let unit = units.rate_symbol(MEGA);
        let format = *format;
        vec![
            row(
                "brief",
                Some(wording("brief.desc")),
                vec![
                    (
                        rate(false),
                        ValueFormat {
                            brief: false,
                            ..format
                        },
                    ),
                    (
                        rate(true),
                        ValueFormat {
                            brief: true,
                            ..format
                        },
                    ),
                ],
            ),
            row(
                "megabytes",
                Some(tr!("components.taskbar.format.megabytes.desc", unit = unit)),
                vec![
                    (
                        wording("megabytes.auto"),
                        ValueFormat {
                            megabytes: false,
                            ..format
                        },
                    ),
                    (
                        unit.to_owned(),
                        ValueFormat {
                            megabytes: true,
                            ..format
                        },
                    ),
                ],
            ),
            row(
                "decimals",
                Some(wording("decimals.desc")),
                [
                    ("auto", Decimals::Auto),
                    ("none", Decimals::None),
                    ("one", Decimals::One),
                    ("even", Decimals::Even),
                ]
                .into_iter()
                .map(|(name, decimals)| {
                    (
                        wording(&format!("decimals.{name}")),
                        ValueFormat { decimals, ..format },
                    )
                })
                .collect(),
            ),
            row(
                "percent",
                None,
                vec![
                    (
                        wording("percent.show"),
                        ValueFormat {
                            bare: false,
                            ..format
                        },
                    ),
                    (
                        wording("percent.hide"),
                        ValueFormat {
                            bare: true,
                            ..format
                        },
                    ),
                ],
            ),
            row(
                "average",
                Some(wording("average.desc")),
                [("off", 1), ("two", 2), ("three", 3)]
                    .into_iter()
                    .map(|(name, average)| {
                        (
                            wording(&format!("average.{name}")),
                            ValueFormat { average, ..format },
                        )
                    })
                    .collect(),
            ),
        ]
    }
}
