//! How the desktop monitor looks and behaves, in its editor: its style and
//! what goes with it, its size, its colours and how much it lets through;
//! and how its window answers the pointer and sits among the others.
use super::parts::{Choice, Picture};
use super::*;
use crate::frontend::state::ColorTarget;
use crate::frontend::widgets::Handler;
use crate::settings::{
    ColorMode, DEFAULT_TASKBAR_BACKGROUND_OPACITY, DEFAULT_TILES_WIDTH, DESK_ZOOM, DeskColumns,
    DeskGrouping, DeskStyle, DesktopMonitor, MONITOR_OPACITIES, TILES_WIDTH,
};
use gpui_kit::component::slider::SliderEvent;

/// A number of a monitor's a slider sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::frontend) enum Slide {
    Background,
    Zoom,
    Width,
    /// How opaque all of the desktop's monitor is, and the taskbar's.
    Opacity,
    BarOpacity,
    /// How opaque the taskbar monitor's background card is.
    BarBackground,
}

/// The least and the most of the opacities offered, and how far apart they
/// are.
fn opacities() -> (u16, u16, u16) {
    let least = MONITOR_OPACITIES.iter().copied().min().unwrap_or(60);
    let most = MONITOR_OPACITIES.iter().copied().max().unwrap_or(100);
    let steps = MONITOR_OPACITIES.len().max(2) as u16 - 1;
    let (least, most) = (u16::from(least), u16::from(most));
    (least, most, (most - least) / steps)
}

impl Slide {
    /// What tests know it by, and its texts.
    fn key(self) -> (&'static str, &'static str) {
        match self {
            Self::Background => ("desktopBackground", "components.desktop.background"),
            Self::Zoom => ("desktopZoom", "components.desktop.zoom"),
            Self::Width => ("desktopWidth", "components.desktop.width"),
            Self::Opacity => ("desktopOpacity", "components.desktop.opacity"),
            Self::BarOpacity => ("taskbarOpacity", "components.taskbar.opacity"),
            Self::BarBackground => (
                "taskbarBackgroundOpacity",
                "components.taskbar.background.opacity",
            ),
        }
    }

    /// The least and the most of it, how far a step goes, and what it is
    /// put back to.
    fn range(self) -> (u16, u16, u16, u16) {
        match self {
            Self::Background => (0, 100, 5, 100),
            Self::Zoom => (
                u16::from(*DESK_ZOOM.start()),
                u16::from(*DESK_ZOOM.end()),
                5,
                100,
            ),
            Self::Width => (
                *TILES_WIDTH.start(),
                *TILES_WIDTH.end(),
                4,
                DEFAULT_TILES_WIDTH,
            ),
            Self::Opacity | Self::BarOpacity => {
                let (least, most, step) = opacities();
                (least, most, step, 100)
            }
            Self::BarBackground => (0, 100, 1, u16::from(DEFAULT_TASKBAR_BACKGROUND_OPACITY)),
        }
    }

    fn of(self, settings: &crate::settings::Settings) -> u16 {
        let desktop = &settings.desktop_monitor;
        match self {
            Self::Background => u16::from(desktop.background),
            Self::Zoom => u16::from(desktop.zoom),
            Self::Width => desktop.tiles_width,
            Self::Opacity => u16::from(desktop.opacity),
            Self::BarOpacity => u16::from(settings.taskbar_monitor.opacity),
            Self::BarBackground => u16::from(settings.taskbar_monitor.background_opacity),
        }
    }

    fn patch(self, value: u16) -> MonitorPatch {
        let percent = u8::try_from(value).ok();
        let desktop = match self {
            Self::BarOpacity => {
                return MonitorPatch::Taskbar(TaskbarMonitorPatch {
                    opacity: percent,
                    ..Default::default()
                });
            }
            Self::BarBackground => {
                return MonitorPatch::Taskbar(TaskbarMonitorPatch {
                    background: Some(Box::new(crate::settings::TaskbarBackgroundPatch {
                        opacity: percent,
                        ..Default::default()
                    })),
                    ..Default::default()
                });
            }
            Self::Background => DesktopMonitorPatch {
                background: percent,
                ..Default::default()
            },
            Self::Zoom => DesktopMonitorPatch {
                zoom: percent,
                ..Default::default()
            },
            Self::Width => DesktopMonitorPatch {
                tiles_width: Some(value),
                ..Default::default()
            },
            Self::Opacity => DesktopMonitorPatch {
                opacity: percent,
                ..Default::default()
            },
        };
        MonitorPatch::Desktop(desktop)
    }

    fn written(self, value: u16) -> String {
        match self {
            Self::Width => format!("{value} {}", label("components.taskbar.offset.unit")),
            _ => format!("{value}%"),
        }
    }
}

/// The styles offered: every one for the panel; for the strip, which looks
/// one way in all but the tiles and the matrix, those and that one.
fn styles(strip: bool) -> &'static [DeskStyle] {
    if strip {
        &[DeskStyle::Tiles, DeskStyle::Matrix, DeskStyle::List]
    } else {
        &DeskStyle::ALL
    }
}

/// What `style` is called among `styles`.
pub(in crate::frontend) fn style_name(style: DeskStyle, strip: bool) -> String {
    if strip && !style.blocks() {
        label("components.desktop.style.classic")
    } else {
        label(&format!("components.desktop.style.{}", String::from(style)))
    }
}

fn picture(style: DeskStyle, strip: bool) -> Picture {
    match style {
        DeskStyle::Tiles => Picture::Tiles,
        DeskStyle::Matrix => Picture::Matrix,
        _ if strip => Picture::Strip,
        DeskStyle::List => Picture::List,
        DeskStyle::Curves => Picture::Curves,
        DeskStyle::Gauges => Picture::Gauges,
    }
}

impl Desktop {
    /// The desktop monitor's look: its style and size first, then its
    /// colours.
    pub(super) fn desk_look_cards(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let monitor = self.held.settings.desktop_monitor.clone();
        let style = self.desk_style_rows(&monitor, cx);
        let style = self.editor_card(Some(label("components.desktop.style.title")), style);
        let mut size = Vec::new();
        if monitor.layout == DeskLayout::Panel {
            match monitor.style {
                DeskStyle::Tiles => size.push(self.slide_row(Slide::Width, window, cx)),
                DeskStyle::Matrix => size.push(self.columns_row(&monitor, cx)),
                _ => {}
            }
        }
        size.push(self.slide_row(Slide::Zoom, window, cx));
        let size = self.editor_card(Some(label("components.editor.look.size")), size);
        let color = self.desk_color_row(&monitor, cx);
        let background = self.slide_row(Slide::Background, window, cx);
        let opacity = self.slide_row(Slide::Opacity, window, cx);
        let colors = self.editor_card(
            Some(label("components.editor.look.colors")),
            vec![color, background, opacity],
        );
        (vec![style, size], vec![colors])
    }

    /// The styles, and what the one chosen can be set apart by.
    fn desk_style_rows(&self, monitor: &DesktopMonitor, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let strip = monitor.layout == DeskLayout::Strip;
        let chosen = monitor.style;
        let choices = styles(strip)
            .iter()
            .map(|&style| Choice {
                id: format!("desktopStyle-{}", String::from(style)).into(),
                name: style_name(style, strip),
                picture: picture(style, strip),
                // The strip's one other look stands for three styles: the
                // one there is stays.
                on: style == chosen || (strip && !style.blocks() && !chosen.blocks()),
                then: Rc::new(move |this: &mut Desktop, window, cx| {
                    this.desk_look(
                        DesktopMonitorPatch {
                            style: Some(style),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                }),
            })
            .collect();
        let mut rows = vec![self.editor_choices(choices, cx)];
        match chosen {
            DeskStyle::Tiles => {
                let graphs = self.desk_graphs("setting-desktopGraph", monitor.graph, None, cx);
                rows.push(self.editor_row(
                    label("components.desktop.graph.title"),
                    Some(label("components.desktop.graph.desc")),
                    vec![graphs],
                ));
            }
            // The matrix and the gauges set their devices apart already, as
            // the strip does.
            DeskStyle::List | DeskStyle::Curves if !strip => {
                let groupings = self.monitor_segments(
                    "setting-desktopGrouping",
                    [
                        ("cards", DeskGrouping::Cards),
                        ("stripes", DeskGrouping::Stripes),
                        ("rules", DeskGrouping::Rules),
                    ]
                    .into_iter()
                    .map(|(name, grouping)| {
                        (
                            label(&format!("components.desktop.grouping.{name}")),
                            MonitorPatch::Desktop(DesktopMonitorPatch {
                                grouping: Some(grouping),
                                ..Default::default()
                            }),
                            monitor.grouping == grouping,
                        )
                    })
                    .collect(),
                    cx,
                );
                rows.push(self.editor_row(
                    label("components.desktop.grouping.title"),
                    None,
                    vec![groupings],
                ));
            }
            _ => {}
        }
        rows
    }

    /// The matrix's forms, each with a width of its own.
    fn columns_row(&self, monitor: &DesktopMonitor, cx: &Context<Self>) -> AnyElement {
        let forms = self.monitor_segments(
            "setting-desktopColumns",
            [
                ("brief", DeskColumns::Brief),
                ("full", DeskColumns::Full),
                ("double", DeskColumns::Double),
            ]
            .into_iter()
            .map(|(name, columns)| {
                (
                    label(&format!("components.desktop.width.{name}")),
                    MonitorPatch::Desktop(DesktopMonitorPatch {
                        columns: Some(columns),
                        ..Default::default()
                    }),
                    monitor.columns == columns,
                )
            })
            .collect(),
            cx,
        );
        self.editor_row(label("components.desktop.width.title"), None, vec![forms])
    }

    fn desk_color_row(&self, monitor: &DesktopMonitor, cx: &mut Context<Self>) -> AnyElement {
        let modes = self.monitor_segments(
            "setting-desktopColor",
            [
                (ColorMode::Monochrome, "default"),
                (ColorMode::Custom, "custom"),
            ]
            .into_iter()
            .map(|(mode, name)| {
                (
                    label(&format!("components.desktop.color.{name}")),
                    MonitorPatch::Desktop(DesktopMonitorPatch {
                        value_color_mode: Some(mode),
                        ..Default::default()
                    }),
                    monitor.value_color_mode == mode,
                )
            })
            .collect(),
            cx,
        );
        let pick = (monitor.value_color_mode == ColorMode::Custom).then(|| {
            self.color_swatch_button(
                ColorTarget::DesktopValue,
                label("components.desktop.color.pick"),
                &monitor.value_color,
                cx,
            )
        });
        self.editor_row(
            label("components.desktop.color.title"),
            Some(label("components.desktop.color.desc")),
            pick.into_iter().chain([modes]).collect(),
        )
    }

    /// A change to the desktop monitor's look: shown at once, in the editor
    /// and by the monitor, and saved.
    pub(in crate::frontend) fn desk_look(
        &mut self,
        patch: DesktopMonitorPatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_monitor(MonitorPatch::Desktop(patch), window, cx);
    }

    /// How the desktop monitor's window behaves.
    pub(super) fn desk_window_cards(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let monitor = &self.held.settings.desktop_monitor;
        type Make = fn(bool) -> AppCommand;
        let settings: [(&str, &str, bool, bool, Make); 4] = [
            (
                "editor-desktopTopmost",
                "topmost",
                monitor.topmost,
                false,
                |on| {
                    AppCommand::SetDesktopMonitor(DesktopMonitorPatch {
                        topmost: Some(on),
                        ..Default::default()
                    })
                },
            ),
            (
                "editor-desktopLocked",
                "locked",
                monitor.locked,
                false,
                |on| {
                    AppCommand::SetDesktopMonitor(DesktopMonitorPatch {
                        locked: Some(on),
                        ..Default::default()
                    })
                },
            ),
            (
                "editor-desktopClickThrough",
                "clickThrough",
                monitor.click_through,
                true,
                |on| {
                    AppCommand::SetDesktopMonitor(DesktopMonitorPatch {
                        click_through: Some(on),
                        ..Default::default()
                    })
                },
            ),
            ("editor-desktopCard", "card", monitor.card, true, |on| {
                AppCommand::SetDesktopMonitor(DesktopMonitorPatch {
                    card: Some(on),
                    ..Default::default()
                })
            }),
        ];
        let rows = settings
            .into_iter()
            .map(|(id, texts, on, described, make)| {
                let title = format!("components.desktop.{texts}.title");
                let toggle = self.setting_toggle(id, &title, on, make, window, cx);
                let desc = described.then(|| label(&format!("components.desktop.{texts}.desc")));
                self.editor_row(label(&title), desc, vec![toggle])
            })
            .collect();
        vec![self.editor_card(None, rows)]
    }

    /// The slider of `slide`, made once while the editor is open: moving it
    /// changes the monitor at once.
    fn slider(
        &mut self,
        slide: Slide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SliderState> {
        if let Some(slider) = self.editor.sliders.get(&slide) {
            return slider.clone();
        }
        let (least, most, step, _) = slide.range();
        let slider = cx.new(|_| {
            SliderState::new()
                .min(f32::from(least))
                .max(f32::from(most))
                .step(f32::from(step))
        });
        self.editor.subscriptions.push(cx.subscribe_in(
            &slider,
            window,
            move |this, _, event: &SliderEvent, window, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let value = value.end().round() as u16;
                this.set_slide(slide, value, window, cx);
            },
        ));
        self.editor.sliders.insert(slide, slider.clone());
        slider
    }

    pub(super) fn set_slide(
        &mut self,
        slide: Slide,
        value: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if slide.of(&self.held.settings.settings) != value {
            self.change_monitor(slide.patch(value), window, cx);
        }
    }

    /// The row of `slide`: a slider, its value, and what puts it back.
    pub(super) fn slide_row(
        &mut self,
        slide: Slide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, texts) = slide.key();
        let (.., usual) = slide.range();
        let value = slide.of(&self.held.settings.settings);
        // A window that cannot let anything through has all its background.
        let fixed = slide == Slide::Background && gpui_kit::gpui::windows_opaque_window_requested();
        let slider = self.slider(slide, window, cx);
        slider.update(cx, |state, cx| {
            if (state.value().end() - f32::from(value)).abs() >= 0.5 {
                state.set_value(f32::from(value), window, cx);
            }
        });
        let desc = fixed.then(|| label(&format!("{texts}.fixed")));
        let reset: Option<Handler> = (value != usual).then(|| {
            Rc::new(
                move |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                    this.set_slide(slide, usual, window, cx);
                },
            ) as Handler
        });
        let written = self.slider_value(slide.written(value));
        self.slider_row(
            id,
            label(&format!("{texts}.title")),
            desc,
            &slider,
            fixed,
            None,
            written,
            reset,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Slide;
    use crate::settings::{MONITOR_OPACITIES, Settings};

    const ALL: [Slide; 6] = [
        Slide::Background,
        Slide::Zoom,
        Slide::Width,
        Slide::Opacity,
        Slide::BarOpacity,
        Slide::BarBackground,
    ];

    #[test]
    fn a_slider_sets_what_it_shows_and_nothing_else() {
        for slide in ALL {
            let (least, most, step, usual) = slide.range();
            assert_eq!(slide.of(&Settings::default()), usual);
            assert_eq!((usual - least) % step, 0);
            for value in [least, most, usual] {
                let mut settings = Settings::default();
                slide.patch(value).apply_to_held(&mut settings);
                assert_eq!(slide.of(&settings), value);
                for other in ALL {
                    if other != slide {
                        assert_eq!(other.of(&settings), other.range().3);
                    }
                }
            }
        }
    }

    #[test]
    fn the_opacity_slider_stops_at_the_opacities_offered() {
        let (least, most, step, _) = Slide::Opacity.range();
        let mut stops = (least..=most)
            .step_by(usize::from(step))
            .collect::<Vec<_>>();
        stops.reverse();
        assert_eq!(stops, MONITOR_OPACITIES.map(u16::from));
    }
}
