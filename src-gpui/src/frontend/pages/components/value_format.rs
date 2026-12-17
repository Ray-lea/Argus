//! The taskbar monitor's number format (`ValueFormat`): its presets as cards
//! with the monitor's look on sample readings (`format_sample`), and under
//! them the custom format, whose items unfold a row each. A format that no
//! preset matches is the custom one, summed up beside its name.
use super::*;
use crate::app_command::UiCommand;
use crate::frontend::monitors::MonitorPatch;
use crate::settings::{Decimals, TaskbarMonitorPatch, ValueFormat};
use argus_view_logic::units::{ByteUnit, MEGA};
use argus_view_logic::value_format::{self as formats, Figure, PRESETS, Unit};

/// The custom format's radio mark lines up with the presets' marks, and its
/// items' names with its own name.
const MARK_INSET: f32 = 1. + CARD_PADDING;
const ITEM_INSET: f32 = MARK_INSET + CAPTION_TEXT;
/// The least width of an item's name and description beside its choices;
/// with less room the choices go under them.
const ITEM_TEXT: f32 = 220.;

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
    /// The number format's card: the presets side by side, a click choosing
    /// one, then the custom format, whose items unfold under it.
    pub(super) fn format_card(
        &self,
        format: &ValueFormat,
        previews: &PagePreviews,
        cx: &mut Context<Self>,
    ) -> super::super::section_rail::SectionCard {
        let p = self.nav.palette;
        let units = ByteUnit::current();
        let chosen = PRESETS.iter().position(|(_, preset)| preset == format);
        // One scale for the three, where the cards are too narrow for them:
        // their figures stay the same size.
        let span = previews
            .formats
            .iter()
            .flatten()
            .map(|image| u32::from(image.size(0).width))
            .max();
        let presets = PRESETS
            .iter()
            .enumerate()
            .map(|(index, &(name, preset))| {
                self.preview_card(
                    format!("taskbarFormat-{name}"),
                    wording(&format!("{name}.title")),
                    Some(wording(&format!("{name}.desc"))),
                    chosen == Some(index),
                    Preview {
                        image: previews.formats.get(index).cloned().flatten(),
                        ground: previews.ground,
                        span,
                    },
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change_monitor(
                        MonitorPatch::Taskbar(TaskbarMonitorPatch {
                            format: Some(preset),
                            ..Default::default()
                        }),
                        window,
                        cx,
                    );
                }))
                .into_any_element()
            })
            .collect::<Vec<_>>();
        let open = self.monitors.format_open;
        let custom = chosen.is_none();
        let toggle = SharedString::from("taskbarFormat-toggle");
        let unfold = self
            .btn_small(
                toggle.clone(),
                wording(if open { "fold" } else { "unfold" }),
                None,
                Tone::Ghost,
            )
            .aria_expanded(open)
            .child(self.moving_icon(
                &toggle,
                if open { "ChevronUp" } else { "ChevronDown" },
                Some(p.ink),
                Some(px(12.)),
            ))
            .child(self.icon_probe(&toggle))
            .when(self.options.test, |button| {
                button.child(crate::frontend::layout::anchor_probe(
                    toggle.clone(),
                    self.nav.anchors.clone(),
                ))
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.monitors.format_open = !this.monitors.format_open;
                cx.notify();
            }));
        let custom_row = div()
            .mt(px(10.))
            .pt(px(6.))
            // As far from the items under it as from the line above.
            .when(open, |row| row.pb(px(6.)))
            .pl(px(MARK_INSET + CAPTION_PADDING))
            .border_t_1()
            .border_color(p.stroke)
            .flex()
            .items_center()
            .gap(px(MARK_GAP))
            .child(radio_mark(custom, p))
            .child(div().flex_shrink_0().child(wording("custom")))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ml(px(2.))
                    .truncate()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .when(custom, |row| row.child(summary(format, units))),
            )
            .child(unfold);
        let items = if open {
            self.format_items(format, units, cx)
        } else {
            Vec::new()
        };
        let body = div()
            .flex()
            .flex_col()
            .child(div().flex().gap(px(STYLE_GAP)).children(presets))
            .child(custom_row)
            .children(items)
            .into_any_element();
        self.setting_with_body_opt(
            "taskbarFormat",
            "NumberFormatIcon",
            "components.taskbar.format.title",
            None,
            body,
        )
    }

    /// The format's items, a row each: its name and what it does beside its
    /// choices; a rate's are written as the taskbar would write it.
    fn format_items(
        &self,
        format: &ValueFormat,
        units: ByteUnit,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.nav.palette;
        let row = |key: &str, desc: Option<String>, choices: Vec<(String, ValueFormat)>| {
            let control = self.segments(
                format!("setting-taskbarFormat-{key}"),
                choices
                    .into_iter()
                    .map(|(name, changed)| {
                        let action = FrontendAction::Invoke(UiCommand::SetTaskbarMonitor(
                            TaskbarMonitorPatch {
                                format: Some(changed),
                                ..Default::default()
                            },
                        ));
                        (name, None, action, changed == *format)
                    })
                    .collect(),
                cx,
            );
            div()
                .min_h(px(50.))
                .py(px(6.))
                .pl(px(ITEM_INSET))
                .border_t_1()
                .border_color(p.stroke)
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(16.))
                .gap_y(px(6.))
                .child(
                    div()
                        .flex_grow(1.)
                        .flex_basis(px(ITEM_TEXT))
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(wording(&format!("{key}.title")))
                        .when_some(desc, |d, desc| {
                            d.child(
                                div()
                                    .text_size(theme::font(12.))
                                    .text_color(p.muted)
                                    .child(desc),
                            )
                        }),
                )
                .child(control)
                .into_any_element()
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
