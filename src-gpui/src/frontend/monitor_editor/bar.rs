//! How the taskbar monitor looks and where it is, in its editor: its style
//! and text, its colours, and the display, the end of the taskbar and the
//! offset it has.
use super::look::Slide;
use super::parts::{Choice, Picture};
use super::*;
use crate::frontend::pages::components::{TASKBAR_STYLES, TaskbarChoice, display_choices};
use crate::frontend::state::ColorTarget;
use crate::frontend::widgets::ButtonExt;
use crate::settings::{ColorMode, TaskbarMonitor, TaskbarPlace, TaskbarSize};

fn picture(style: &str) -> Picture {
    match TaskbarStyle::from(style.to_owned()) {
        TaskbarStyle::Labels => Picture::Labels,
        TaskbarStyle::Graphs => Picture::Rows,
        TaskbarStyle::Curves => Picture::Boxes,
        TaskbarStyle::Capsules => Picture::Capsules,
        TaskbarStyle::Figures => Picture::Figures,
    }
}

impl Desktop {
    /// Segments that change one field of the taskbar monitor's: a text
    /// (`components.taskbar.*`), the field changed and whether it is so now
    /// for each.
    fn bar_segments(
        &self,
        id: &'static str,
        choices: Vec<(&str, TaskbarMonitorPatch, bool)>,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.monitor_segments(
            id,
            choices
                .into_iter()
                .map(|(text, patch, on)| {
                    (
                        label(&format!("components.taskbar.{text}")),
                        MonitorPatch::Taskbar(patch),
                        on,
                    )
                })
                .collect(),
            cx,
        )
    }

    /// What the taskbar monitor shows of a reading the pointer rests on.
    pub(super) fn bar_card_card(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let title = "components.taskbar.card.title";
        let toggle = self.setting_toggle(
            "editor-taskbarCard",
            title,
            self.held.settings.taskbar_monitor.card,
            |on| {
                AppCommand::SetTaskbarMonitor(TaskbarMonitorPatch {
                    card: Some(on),
                    ..Default::default()
                })
            },
            window,
            cx,
        );
        let desc = label("components.taskbar.card.desc");
        let row = self.editor_row(label(title), Some(desc), vec![toggle]);
        self.editor_card(None, vec![row])
    }

    /// Keep the layout controls beside the style choices so the text
    /// settings fit below them at the initial window height.
    pub(super) fn bar_look_cards(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let monitor = self.held.settings.taskbar_monitor.clone();
        let styles = self.bar_styles(&monitor, cx);
        let layout = self.bar_layout_rows(&monitor, window, cx);
        let layout = self.editor_card(Some(label("components.editor.look.layout")), layout);
        let text = self.bar_text_rows(&monitor, cx);
        let text = self.editor_card(Some(label("components.editor.look.text")), text);
        let mut colors = self.bar_color_rows(&monitor, cx);
        colors.push(self.slide_row(Slide::BarOpacity, window, cx));
        let colors = self.editor_card(Some(label("components.editor.look.colors")), colors);
        (vec![styles, text], vec![layout, colors])
    }

    fn bar_styles(&self, monitor: &TaskbarMonitor, cx: &mut Context<Self>) -> AnyElement {
        let choices = TASKBAR_STYLES
            .iter()
            .map(|&style| Choice {
                id: format!("taskbarStyle-{style}").into(),
                name: label(&format!("components.taskbar.style.{style}")),
                picture: picture(style),
                on: TaskbarStyle::from(style.to_owned()) == monitor.style,
                then: Rc::new(move |this: &mut Desktop, window, cx| {
                    this.taskbar_choice(TaskbarChoice::Style(style), window, cx);
                }),
            })
            .collect();
        let choices = self.editor_choices(choices, cx);
        self.editor_card(Some(label("components.taskbar.style.title")), vec![choices])
    }

    fn bar_layout_rows(
        &self,
        monitor: &TaskbarMonitor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if monitor.style == TaskbarStyle::Labels {
            let lines = self.bar_segments(
                "setting-taskbarRows",
                [("rows.two", 2u8), ("rows.one", 1u8)]
                    .into_iter()
                    .map(|(text, rows)| {
                        let patch = TaskbarMonitorPatch {
                            rows: Some(rows),
                            ..Default::default()
                        };
                        (text, patch, monitor.rows.clamp(1, 2) == rows)
                    })
                    .collect(),
                cx,
            );
            rows.push(self.editor_row(label("components.taskbar.rows.title"), None, vec![lines]));
        }
        let title = "components.taskbar.compactLayout";
        let compact = self.setting_toggle(
            "editor-taskbarCompactLayout",
            title,
            monitor.compact_layout,
            |on| {
                AppCommand::SetTaskbarMonitor(TaskbarMonitorPatch {
                    compact_layout: Some(on),
                    ..Default::default()
                })
            },
            window,
            cx,
        );
        rows.push(self.editor_row(label(title), None, vec![compact]));
        rows
    }

    fn bar_text_rows(&self, monitor: &TaskbarMonitor, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let size = self.bar_segments(
            "setting-taskbarSize",
            [
                ("size.small", TaskbarSize::Small),
                ("size.medium", TaskbarSize::Medium),
                ("size.large", TaskbarSize::Large),
            ]
            .into_iter()
            .map(|(text, size)| {
                let patch = TaskbarMonitorPatch {
                    size: Some(size),
                    ..Default::default()
                };
                (text, patch, monitor.size == size)
            })
            .collect(),
            cx,
        );
        let bold = monitor.font_weight >= 600;
        let weight = self.bar_segments(
            "setting-taskbarFontWeight",
            [
                ("fontWeight.standard", 0u16, !bold),
                ("fontWeight.bold", 700, bold),
            ]
            .into_iter()
            .map(|(text, weight, on)| {
                let patch = TaskbarMonitorPatch {
                    font_weight: Some(weight),
                    ..Default::default()
                };
                (text, patch, on)
            })
            .collect(),
            cx,
        );
        vec![
            self.bar_font_row(cx),
            self.editor_row(label("components.taskbar.size.title"), None, vec![size]),
            self.editor_row(
                label("components.taskbar.fontWeight.title"),
                None,
                vec![weight],
            ),
        ]
    }

    fn bar_color_rows(&self, monitor: &TaskbarMonitor, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let labels = self.bar_segments(
            "setting-taskbarLabelColor",
            [
                ("labelColor.system", ColorMode::Monochrome),
                ("labelColor.device", ColorMode::Colored),
                ("labelColor.custom", ColorMode::Custom),
            ]
            .into_iter()
            .map(|(text, mode)| {
                let patch = TaskbarMonitorPatch {
                    label_color_mode: Some(mode),
                    ..Default::default()
                };
                (text, patch, monitor.label_color_mode == mode)
            })
            .collect(),
            cx,
        );
        let label_pick = (monitor.label_color_mode == ColorMode::Custom).then(|| {
            self.color_swatch_button(
                ColorTarget::TaskbarLabel,
                label("components.taskbar.labelColor.pick"),
                &monitor.label_color,
                cx,
            )
        });
        let values = self.bar_segments(
            "setting-taskbarColor",
            [
                ("color.ink", ColorMode::Monochrome),
                ("color.tone", ColorMode::Colored),
                ("color.custom", ColorMode::Custom),
            ]
            .into_iter()
            .map(|(text, mode)| {
                let patch = TaskbarMonitorPatch {
                    value_color_mode: Some(mode),
                    ..Default::default()
                };
                (text, patch, monitor.value_color_mode == mode)
            })
            .collect(),
            cx,
        );
        let value_pick = (monitor.value_color_mode == ColorMode::Custom).then(|| {
            self.color_swatch_button(
                ColorTarget::TaskbarValue,
                label("components.taskbar.color.pick"),
                &monitor.value_color,
                cx,
            )
        });
        vec![
            self.editor_row(
                label("components.taskbar.labelColor.title"),
                None,
                label_pick.into_iter().chain([labels]).collect(),
            ),
            self.editor_row(
                label("components.taskbar.color.title"),
                Some(label("components.taskbar.color.desc")),
                value_pick.into_iter().chain([values]).collect(),
            ),
        ]
    }

    /// Where the taskbar monitor is.
    pub(super) fn bar_place_cards(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let monitor = &self.held.settings.taskbar_monitor;
        let choices = display_choices(&monitor.display, true);
        let chosen = choices.iter().position(|(key, _)| *key == monitor.display);
        let (keys, names): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
        let place = crate::shell::taskbar_place(monitor);
        let display = self.select(
            "components-taskbar-display",
            label("components.taskbar.display.title"),
            names,
            chosen,
            false,
            move |this, index, window, cx| {
                if let Some(key) = keys.get(index) {
                    this.taskbar_choice(TaskbarChoice::Display(key.clone()), window, cx);
                }
            },
            cx,
        );
        let ends = self.bar_segments(
            "setting-taskbarPlace",
            [
                ("place.tray", TaskbarPlace::Tray),
                ("place.start", TaskbarPlace::Start),
            ]
            .into_iter()
            .map(|(text, end)| {
                let patch = TaskbarMonitorPatch {
                    place: Some(end),
                    ..Default::default()
                };
                (text, patch, place == end)
            })
            .collect(),
            cx,
        );
        let offset = self.offset_row(window, cx);
        let adjust = self
            .btn(
                "editor-adjust",
                label("components.editor.place.adjust"),
                None,
                Tone::Plain,
            )
            // On a taskbar with no monitor there is nothing to drag.
            .inert_dimmed(crate::shell::taskbar_reach().is_none())
            .relative()
            .children(self.editor_anchor("editor-adjust"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.taskbar_choice(TaskbarChoice::Adjust, window, cx);
            }))
            .into_any_element();
        let place = vec![
            self.editor_row(
                label("components.taskbar.display.title"),
                Some(label("components.taskbar.display.desc")),
                vec![display],
            ),
            self.editor_row(
                label("components.editor.place.end"),
                Some(label("components.taskbar.place.desc")),
                vec![ends],
            ),
        ];
        let distance = vec![
            offset,
            self.editor_row(label("components.editor.place.drag"), None, vec![adjust]),
        ];
        (
            vec![self.editor_card(None, place)],
            vec![self.editor_card(None, distance)],
        )
    }
}
