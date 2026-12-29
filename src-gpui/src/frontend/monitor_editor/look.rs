//! How the desktop monitor looks and behaves, in its editor: its style and
//! what goes with it, its size, its colours and how much it lets through;
//! and how its window answers the pointer and sits among the others.
use super::parts::{Choice, Picture};
use super::spacing::{gap_name, gap_patch, gap_widths};
use super::*;
use crate::frontend::state::ColorTarget;
use crate::frontend::widgets::Handler;
use crate::settings::{
    ColorMode, DEFAULT_TILES_WIDTH, DESK_ZOOM, DeskColumns, DeskGrouping, DeskStyle,
    DesktopMonitor, Gap, MONITOR_OPACITIES, TILES_WIDTH,
};
use argus_view_logic::desk_spacing::desk_gap_range;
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
    /// A gap in a monitor (`spacing`).
    Gap(Monitor, Gap),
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
    /// What tests know it by.
    fn key(self) -> &'static str {
        match self {
            Self::Background => "desktopBackground",
            Self::Zoom => "desktopZoom",
            Self::Width => "desktopWidth",
            Self::Opacity => "desktopOpacity",
            Self::BarOpacity => "taskbarOpacity",
            // The editor shows one monitor's at a time.
            Self::Gap(_, gap) => match gap {
                Gap::Edge => "gap-edge",
                Gap::Groups => "gap-groups",
                Gap::Inside => "gap-inside",
                Gap::Within => "gap-within",
                Gap::Name => "gap-name",
                Gap::Unit => "gap-unit",
                Gap::Rows => "gap-rows",
            },
        }
    }

    fn title(self) -> String {
        label(match self {
            Self::Background => "components.desktop.background.title",
            Self::Zoom => "components.desktop.zoom.title",
            Self::Width => "components.desktop.width.title",
            Self::Opacity => "components.desktop.opacity.title",
            Self::BarOpacity => "components.taskbar.opacity.title",
            Self::Gap(monitor, gap) => return gap_name(monitor, gap),
        })
    }

    /// The least and the most of it, and how far a step goes.
    pub(super) fn range(self) -> (u16, u16, u16) {
        match self {
            Self::Background => (0, 100, 5),
            Self::Zoom => (
                u16::from(*DESK_ZOOM.start()),
                u16::from(*DESK_ZOOM.end()),
                5,
            ),
            Self::Width => (*TILES_WIDTH.start(), *TILES_WIDTH.end(), 4),
            Self::Opacity | Self::BarOpacity => opacities(),
            Self::Gap(monitor, gap) => {
                let range = match monitor {
                    Monitor::Desktop => desk_gap_range(gap),
                    Monitor::Taskbar => gap.range(),
                };
                (u16::from(*range.start()), u16::from(*range.end()), 1)
            }
        }
    }

    /// What it is put back to; none where the monitor has nothing it sets.
    pub(super) fn usual(self, settings: &crate::settings::Settings) -> Option<u16> {
        Some(match self {
            Self::Background | Self::Zoom | Self::Opacity | Self::BarOpacity => 100,
            Self::Width => DEFAULT_TILES_WIDTH,
            Self::Gap(monitor, gap) => u16::from(gap_widths(settings, monitor, gap)?.1),
        })
    }

    fn of(self, settings: &crate::settings::Settings) -> u16 {
        let desktop = &settings.desktop_monitor;
        match self {
            Self::Background => u16::from(desktop.background),
            Self::Zoom => u16::from(desktop.zoom),
            Self::Width => desktop.tiles_width,
            Self::Opacity => u16::from(desktop.opacity),
            Self::BarOpacity => u16::from(settings.taskbar_monitor.opacity),
            Self::Gap(monitor, gap) => {
                gap_widths(settings, monitor, gap).map_or(0, |(width, _)| u16::from(width))
            }
        }
    }

    /// The change that sets it to `value` in `settings`. A gap as wide as
    /// its density has it follows that again.
    fn patch(self, value: u16, settings: &crate::settings::Settings) -> MonitorPatch {
        let percent = u8::try_from(value).ok();
        let desktop = match self {
            Self::Gap(monitor, gap) => {
                let own = percent.filter(|_| self.usual(settings) != Some(value));
                return gap_patch(monitor, gap, own);
            }
            Self::BarOpacity => {
                return MonitorPatch::Taskbar(TaskbarMonitorPatch {
                    opacity: percent,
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
            Self::Width | Self::Gap(..) => {
                format!("{value} {}", label("components.taskbar.offset.unit"))
            }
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
    /// How the desktop monitor's style lays out its readings, and how large
    /// it is.
    pub(super) fn desk_shape_cards(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let monitor = self.held.settings.desktop_monitor.clone();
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
        let style = self.desk_style_row(&monitor, cx);
        style
            .map(|row| self.editor_card(Some(style_name(monitor.style, false)), vec![row]))
            .into_iter()
            .chain([size])
            .collect()
    }

    /// The desktop monitor's colours, and how much it lets through.
    pub(super) fn desk_color_cards(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let monitor = self.held.settings.desktop_monitor.clone();
        let color = self.desk_color_row(&monitor, cx);
        let background = self.slide_row(Slide::Background, window, cx);
        let opacity = self.slide_row(Slide::Opacity, window, cx);
        vec![self.editor_card(
            Some(label("components.editor.look.colors")),
            vec![color, background, opacity],
        )]
    }

    /// The desktop monitor's styles, as a panel or as a strip.
    pub(super) fn desk_styles(&self, cx: &mut Context<Self>) -> AnyElement {
        let monitor = &self.held.settings.desktop_monitor;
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
        let choices = self.editor_choices(choices, cx);
        let layouts = self.monitor_segments(
            "editor-layout",
            [("panel", DeskLayout::Panel), ("strip", DeskLayout::Strip)]
                .into_iter()
                .map(|(name, layout)| {
                    (
                        label(&format!("components.desktop.layout.{name}")),
                        MonitorPatch::Desktop(DesktopMonitorPatch {
                            layout: Some(layout),
                            ..Default::default()
                        }),
                        monitor.layout == layout,
                    )
                })
                .collect(),
            cx,
        );
        self.headed(
            label("components.desktop.style.title"),
            vec![layouts],
            choices,
        )
    }

    /// What the style chosen can be set apart by, where there is anything.
    fn desk_style_row(
        &self,
        monitor: &DesktopMonitor,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let strip = monitor.layout == DeskLayout::Strip;
        match monitor.style {
            DeskStyle::Tiles => {
                let graphs = self.desk_graphs("setting-desktopGraph", monitor.graph, None, cx);
                Some(self.editor_row(
                    label("components.desktop.graph.title"),
                    Some(label("components.desktop.graph.desc")),
                    vec![graphs],
                ))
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
                Some(self.editor_row(
                    label("components.desktop.grouping.title"),
                    None,
                    vec![groupings],
                ))
            }
            _ => None,
        }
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
                (ColorMode::Colored, "device"),
                (ColorMode::Level, "level"),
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
        let (least, most, step) = slide.range();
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
        let settings = &self.held.settings.settings;
        if slide.of(settings) != value {
            let patch = slide.patch(value, settings);
            self.change_monitor(patch, window, cx);
        }
    }

    /// The row of `slide`: a slider, its value, and what puts it back.
    pub(super) fn slide_row(
        &mut self,
        slide: Slide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let settings = &self.held.settings.settings;
        let value = slide.of(settings);
        let usual = slide.usual(settings).unwrap_or(value);
        // A window that cannot let anything through has all its background.
        let fixed = slide == Slide::Background && gpui_kit::gpui::windows_opaque_window_requested();
        let slider = self.slider(slide, window, cx);
        slider.update(cx, |state, cx| {
            if (state.value().end() - f32::from(value)).abs() >= 0.5 {
                state.set_value(f32::from(value), window, cx);
            }
        });
        let desc = fixed.then(|| label("components.desktop.background.fixed"));
        let reset: Option<Handler> = (value != usual).then(|| {
            Rc::new(
                move |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                    this.set_slide(slide, usual, window, cx);
                },
            ) as Handler
        });
        let written = self.slider_value(slide.written(value));
        self.slider_row(
            slide.key(),
            slide.title(),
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
    use crate::frontend::monitors::Monitor;
    use crate::settings::{DeskStyle, Gap, MONITOR_OPACITIES, Settings};

    /// Every slider of a monitor that has all of its gaps.
    fn all(settings: &Settings) -> Vec<Slide> {
        let gaps = [Monitor::Desktop, Monitor::Taskbar]
            .into_iter()
            .flat_map(|monitor| Gap::ALL.map(|gap| Slide::Gap(monitor, gap)));
        [
            Slide::Background,
            Slide::Zoom,
            Slide::Width,
            Slide::Opacity,
            Slide::BarOpacity,
        ]
        .into_iter()
        .chain(gaps)
        .filter(|slide| slide.usual(settings).is_some())
        .collect()
    }

    #[test]
    fn a_slider_sets_what_it_shows_and_nothing_else() {
        let mut plain = Settings::default();
        plain.desktop_monitor.style = DeskStyle::Tiles;
        let all = all(&plain);
        // The tiles have five gaps, the labels six.
        assert_eq!(all.len(), 5 + 5 + 6);
        for &slide in &all {
            let (least, most, step) = slide.range();
            let usual = slide.usual(&plain).unwrap();
            assert_eq!(slide.of(&plain), usual);
            assert_eq!((usual - least) % step, 0);
            for value in [least, most, usual] {
                let mut settings = plain.clone();
                slide.patch(value, &plain).apply_to_held(&mut settings);
                assert_eq!(slide.of(&settings), value, "{slide:?}");
                for &other in all.iter().filter(|other| **other != slide) {
                    assert_eq!(other.of(&settings), other.of(&plain), "{other:?}");
                }
            }
        }
    }

    #[test]
    fn a_gap_put_back_follows_its_density_again() {
        let slide = Slide::Gap(Monitor::Taskbar, Gap::Groups);
        let mut settings = Settings::default();
        let usual = slide.usual(&settings).unwrap();
        slide
            .patch(usual + 5, &settings)
            .apply_to_held(&mut settings);
        assert_eq!(
            settings.taskbar_monitor.gaps.get(Gap::Groups),
            u8::try_from(usual + 5).ok()
        );
        assert_eq!(slide.usual(&settings), Some(usual));
        slide
            .patch(usual, &settings.clone())
            .apply_to_held(&mut settings);
        assert!(settings.taskbar_monitor.gaps.is_empty());
    }

    #[test]
    fn the_opacity_slider_stops_at_the_opacities_offered() {
        let (least, most, step) = Slide::Opacity.range();
        let mut stops = (least..=most)
            .step_by(usize::from(step))
            .collect::<Vec<_>>();
        stops.reverse();
        assert_eq!(stops, MONITOR_OPACITIES.map(u16::from));
    }
}
