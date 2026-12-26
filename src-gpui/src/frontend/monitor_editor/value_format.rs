//! The taskbar monitor's number format (`ValueFormat`), in its editor: one of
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

impl Desktop {
    /// Writes the taskbar monitor's readings as `format`; none unfolds the
    /// items of the one in use, to make one of one's own.
    pub(in crate::frontend) fn choose_format(
        &mut self,
        format: Option<ValueFormat>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.format_open = format.is_none();
        if format.is_some_and(|format| format != self.held.settings.taskbar_monitor.format) {
            let patch = TaskbarMonitorPatch {
                format,
                ..Default::default()
            };
            self.change_monitor(MonitorPatch::Taskbar(patch), window, cx);
        }
        self.notify_editor(cx);
    }

    /// The number format's card: the presets and one's own, what the one
    /// chosen does, and the items of one's own.
    pub(super) fn format_cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let format = self.held.settings.taskbar_monitor.format;
        let units = ByteUnit::current();
        let preset = PRESETS.iter().find(|(_, preset)| *preset == format);
        let own = self.editor.format_open || preset.is_none();
        let choices = PRESETS
            .iter()
            .map(|&(name, written)| {
                (
                    wording(&format!("{name}.title")),
                    None,
                    FrontendAction::TaskbarFormat(Some(written)),
                    !own && written == format,
                )
            })
            .chain([(
                wording("custom"),
                None,
                FrontendAction::TaskbarFormat(None),
                own,
            )])
            .collect();
        let segments =
            self.segments_moved_by(&self.editor.motions, "setting-taskbarFormat", choices, cx);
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
            rows.extend(self.format_items(&format, units, cx));
        }
        vec![self.editor_card(Some(label("components.taskbar.format.title")), rows)]
    }

    /// What a format is made of, a row each: its name and what it does beside
    /// its choices; a rate's are written as the taskbar would write it.
    fn format_items(
        &self,
        format: &ValueFormat,
        units: ByteUnit,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let row = |key: &str, desc: Option<String>, choices: Vec<(String, ValueFormat)>| {
            let control = self.monitor_segments(
                format!("setting-taskbarFormat-{key}"),
                choices
                    .into_iter()
                    .map(|(name, changed)| {
                        let patch = MonitorPatch::Taskbar(TaskbarMonitorPatch {
                            format: Some(changed),
                            ..Default::default()
                        });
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
