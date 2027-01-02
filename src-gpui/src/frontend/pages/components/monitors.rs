//! The desktop's and the taskbar's monitor on the components page: a card
//! each, which shows the monitor as it is, what is on it, its switch and the
//! way to its editor (`monitor_editor`). A search on the page also finds the
//! settings that are in the editor and opens it where they are.
use super::super::section_rail::SectionCard;
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::monitor_editor::{self, Sheet};
use crate::frontend::monitors::{Monitor, MonitorPatch};
use crate::settings::{
    DeskLayout, DeskStyle, DesktopMonitorPatch, TaskbarMonitorPatch, TaskbarStyle,
};

/// The card's picture: its width, and its height for the desktop's monitor
/// and for the taskbar's.
const PICTURE: f32 = 368.;
const DESK_PICTURE: f32 = 172.;
const BAR_PICTURE: f32 = 128.;
/// The least of its text beside the picture.
const TEXT: f32 = 260.;
/// The corners inside the card's border.
const CORNER: f32 = 5.;
/// The monitor's picture while the monitor is off.
const OFF: f32 = 0.45;

/// A setting in the editor: its page, its icon, its title and what else it
/// is found by (`components.*`).
struct Moved {
    sheet: Sheet,
    glyph: &'static str,
    title: &'static str,
    terms: &'static [&'static str],
}

const fn moved(
    sheet: Sheet,
    glyph: &'static str,
    title: &'static str,
    terms: &'static [&'static str],
) -> Moved {
    Moved {
        sheet,
        glyph,
        title,
        terms,
    }
}

const DESKTOP: [Moved; 17] = [
    moved(
        Sheet::Order,
        "SortIcon",
        "components.metrics.title",
        &["components.editor.device.names"],
    ),
    moved(
        Sheet::Home,
        "AppsIcon",
        "components.desktop.style.title",
        &[
            "components.desktop.style.tiles",
            "components.desktop.style.matrix",
            "components.desktop.style.list",
            "components.desktop.style.curves",
            "components.desktop.style.gauges",
            "components.desktop.style.classic",
            "components.desktop.style.plain",
            "components.desktop.layout.title",
            "components.desktop.layout.strip",
        ],
    ),
    moved(
        Sheet::Shape,
        "ChartIcon",
        "components.desktop.graph.title",
        &["components.desktop.graph.desc"],
    ),
    moved(
        Sheet::Shape,
        "AppsIcon",
        "components.desktop.grouping.title",
        &["components.desktop.corner.title"],
    ),
    moved(
        Sheet::Shape,
        "ColumnsIcon",
        "components.desktop.arrange.title",
        &[],
    ),
    moved(
        Sheet::Shape,
        "ColumnsIcon",
        "components.desktop.pairs.title",
        &[
            "components.desktop.pairs.stacked",
            "components.desktop.pairs.beside",
        ],
    ),
    moved(
        Sheet::Shape,
        "FitWidthIcon",
        "components.spacing.align.title",
        &[],
    ),
    moved(
        Sheet::Text,
        "FontFamilyIcon",
        "components.taskbar.font.title",
        &[],
    ),
    moved(
        Sheet::Text,
        "NumberFormatIcon",
        "components.taskbar.format.title",
        &[
            "components.taskbar.format.even.title",
            "components.taskbar.format.brief.title",
            "components.taskbar.format.decimals.title",
            "components.taskbar.format.average.title",
        ],
    ),
    moved(
        Sheet::Order,
        "ThemeIcon",
        "components.editor.card.color",
        &[],
    ),
    moved(
        Sheet::Shape,
        "FitWidthIcon",
        "components.desktop.width.title",
        &[],
    ),
    moved(
        Sheet::Shape,
        "SearchIcon",
        "components.desktop.zoom.title",
        &[],
    ),
    moved(
        Sheet::Text,
        "ThemeIcon",
        "components.desktop.color.title",
        &["components.desktop.color.desc"],
    ),
    moved(
        Sheet::Text,
        "AppIcon",
        "components.desktop.background.title",
        &[],
    ),
    moved(
        Sheet::Text,
        "EyeIcon",
        "components.desktop.opacity.title",
        &[],
    ),
    moved(
        Sheet::Spacing,
        "FitWidthIcon",
        "components.spacing.title",
        &[
            "components.spacing.compact",
            "components.spacing.loose",
            "components.spacing.edge",
            "components.spacing.groups",
            "components.spacing.inside",
            "components.spacing.within",
        ],
    ),
    moved(
        Sheet::Place,
        "PointerIcon",
        "components.desktop.card.title",
        &["components.desktop.card.desc"],
    ),
];

const TASKBAR: [Moved; 18] = [
    moved(
        Sheet::Order,
        "SortIcon",
        "components.metrics.title",
        &["components.editor.device.names"],
    ),
    moved(
        Sheet::Text,
        "NumberFormatIcon",
        "components.taskbar.format.title",
        &[
            "components.taskbar.format.brief.title",
            "components.taskbar.format.megabytes.title",
            "components.taskbar.format.decimals.title",
            "components.taskbar.format.percent.title",
            "components.taskbar.format.average.title",
        ],
    ),
    moved(
        Sheet::Place,
        "PointerIcon",
        "components.taskbar.card.title",
        &["components.taskbar.card.desc"],
    ),
    moved(
        Sheet::Home,
        "AppsIcon",
        "components.taskbar.style.title",
        &[
            "components.taskbar.style.labels",
            "components.taskbar.style.graphs",
            "components.taskbar.style.curves",
            "components.taskbar.style.capsules",
            "components.taskbar.style.figures",
        ],
    ),
    moved(
        Sheet::Shape,
        "ColumnsIcon",
        "components.taskbar.rows.title",
        &[],
    ),
    moved(
        Sheet::Shape,
        "ChartIcon",
        "components.desktop.graph.title",
        &[],
    ),
    moved(
        Sheet::Shape,
        "AppsIcon",
        "components.taskbar.plate.title",
        &[],
    ),
    moved(
        Sheet::Spacing,
        "FitWidthIcon",
        "components.spacing.title",
        &[
            "components.spacing.compact",
            "components.spacing.loose",
            "components.spacing.ends",
            "components.spacing.groups",
            "components.spacing.within",
        ],
    ),
    moved(
        Sheet::Shape,
        "FitWidthIcon",
        "components.spacing.align.title",
        &[],
    ),
    moved(
        Sheet::Shape,
        "ColumnsIcon",
        "components.spacing.separator.title",
        &[
            "components.spacing.separator.line",
            "components.spacing.separator.dot",
        ],
    ),
    moved(
        Sheet::Text,
        "FontFamilyIcon",
        "components.taskbar.font.title",
        &[],
    ),
    moved(
        Sheet::Text,
        "FontSizeIcon",
        "components.taskbar.size.title",
        &[],
    ),
    moved(
        Sheet::Text,
        "FontSizeIcon",
        "components.taskbar.fontWeight.title",
        &[],
    ),
    moved(
        Sheet::Text,
        "ThemeIcon",
        "components.taskbar.labelColor.title",
        &[],
    ),
    moved(
        Sheet::Text,
        "ThemeIcon",
        "components.taskbar.color.title",
        &["components.taskbar.color.desc"],
    ),
    moved(
        Sheet::Text,
        "EyeIcon",
        "components.taskbar.opacity.title",
        &[],
    ),
    moved(
        Sheet::Place,
        "DisplayIcon",
        "components.taskbar.display.title",
        &["components.taskbar.display.desc"],
    ),
    moved(
        Sheet::Place,
        "FitWidthIcon",
        "components.taskbar.place.title",
        &[
            "components.taskbar.offset.title",
            "components.taskbar.place.desc",
        ],
    ),
];

impl Desktop {
    /// Whether the editor offers the setting `title` in the style chosen.
    fn offers(&self, monitor: Monitor, title: &str) -> bool {
        let desktop = &self.held.settings.desktop_monitor;
        let panel = desktop.layout == DeskLayout::Panel;
        let tiles = desktop.style == DeskStyle::Tiles;
        match (monitor, title) {
            (Monitor::Desktop, "components.desktop.graph.title") => tiles,
            (_, "components.desktop.pairs.title") => !panel && desktop.style != DeskStyle::Plain,
            (
                Monitor::Desktop,
                "components.desktop.arrange.title" | "components.spacing.align.title",
            ) => tiles && panel,
            (_, "components.desktop.grouping.title") => {
                let style = desktop.shown_style();
                tiles || panel && matches!(style, DeskStyle::List | DeskStyle::Curves)
            }
            (_, "components.desktop.width.title") => panel && desktop.shown_style().blocks(),
            (_, "components.taskbar.rows.title") => {
                self.held.settings.taskbar_monitor.style == TaskbarStyle::Labels
            }
            (Monitor::Taskbar, "components.spacing.align.title") => self.bar_aligns(),
            _ => true,
        }
    }

    /// `monitor`'s cards: its own, and while the page is searched one for
    /// each of its settings in the editor.
    pub(super) fn monitor_cards(
        &mut self,
        monitor: Monitor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<SectionCard> {
        let mut cards = vec![self.monitor_card(monitor, window, cx)];
        if self
            .section_search_query("components", cx)
            .trim()
            .is_empty()
        {
            return cards;
        }
        let (key, settings): (_, &[Moved]) = match monitor {
            Monitor::Desktop => ("desktop", &DESKTOP),
            Monitor::Taskbar => ("taskbar", &TASKBAR),
        };
        for (index, setting) in settings.iter().enumerate() {
            if !self.offers(monitor, setting.title) {
                continue;
            }
            let sheet = setting.sheet;
            let id = format!("{key}-moved-{index}");
            let title = label(setting.title);
            let place = tr!(
                "components.editor.at",
                monitor = monitor_editor::monitor_name(monitor),
                tab = sheet.name(monitor)
            );
            let open = self
                .btn(
                    format!("{id}-open"),
                    label("components.editor.openAt"),
                    None,
                    Tone::Plain,
                )
                .relative()
                .accessibility_label(format!("{}: {title}", label("components.editor.openAt")))
                .child(anchor_probe(format!("{id}-open"), self.nav.anchors.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_editor(monitor, Some(sheet), window, cx);
                }))
                .into_any_element();
            let element = self.setting(
                &id,
                self.glyph(setting.glyph),
                title.clone(),
                Some(place.clone().into_any_element()),
                None,
                vec![open],
            );
            cards.push(
                SectionCard::new(element, [title, place])
                    .with_terms(setting.terms.iter().map(|term| label(term))),
            );
        }
        cards
    }

    /// What `monitor` is and shows, in a line: its style and its devices,
    /// the fullest text first and then ever shorter ones; what it does while
    /// it is off.
    fn monitor_summary(&self, monitor: Monitor) -> Vec<String> {
        let settings = &self.held.settings;
        let (on, desc, style) = match monitor {
            Monitor::Desktop => {
                let desktop = &settings.desktop_monitor;
                let style = if desktop.layout == DeskLayout::Strip {
                    "strip".to_owned()
                } else {
                    String::from(desktop.shown_style())
                };
                (
                    desktop.enabled,
                    "components.desktop.desc",
                    format!("components.desktop.menu.{style}"),
                )
            }
            Monitor::Taskbar => {
                let taskbar = &settings.taskbar_monitor;
                (
                    taskbar.enabled,
                    "components.taskbar.desc",
                    format!("components.taskbar.style.{}", String::from(taskbar.style)),
                )
            }
        };
        if !on {
            return vec![label(desc)];
        }
        let (names, count) = self.monitor_shows(monitor);
        summaries(&label(&style), &names, count)
    }

    fn monitor_card(
        &mut self,
        monitor: Monitor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let name = monitor_editor::monitor_name(monitor);
        let summary = self.monitor_summary(monitor);
        let (key, on, height) = match monitor {
            Monitor::Desktop => (
                "desktop",
                self.held.settings.desktop_monitor.enabled,
                DESK_PICTURE,
            ),
            Monitor::Taskbar => (
                "taskbar",
                self.held.settings.taskbar_monitor.enabled,
                BAR_PICTURE,
            ),
        };
        let shown = self.switch(
            format!("{key}Monitor"),
            name.clone(),
            on,
            false,
            move |this, on, window, cx| {
                let patch = match monitor {
                    Monitor::Desktop => MonitorPatch::Desktop(DesktopMonitorPatch {
                        enabled: Some(on),
                        ..Default::default()
                    }),
                    Monitor::Taskbar => MonitorPatch::Taskbar(TaskbarMonitorPatch {
                        enabled: Some(on),
                        ..Default::default()
                    }),
                };
                this.change_monitor(patch, window, cx);
            },
            window,
            cx,
        );
        let chips = (on && monitor == Monitor::Desktop).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(self.window_chips(cx))
        });
        let edit = SharedString::from(format!("{key}Edit"));
        let edit = self
            .btn(
                edit.clone(),
                label("components.editor.edit"),
                None,
                Tone::Plain,
            )
            .relative()
            .flex_none()
            .accessibility_label(format!("{}: {name}", label("components.editor.edit")))
            .child(anchor_probe(edit, self.nav.anchors.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_editor(monitor, None, window, cx);
            }));
        let picture = match monitor {
            Monitor::Desktop => self.desk_card_picture(window, cx),
            Monitor::Taskbar => self.bar_card_picture(window, cx),
        };
        let text = div()
            .flex_1()
            .min_w(px(TEXT))
            .min_h(px(height))
            .px(px(20.))
            .pt(px(16.))
            .pb(px(16.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::font(14.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(name.clone()),
                    )
                    .child(shown),
            )
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .map(|line| match summary.as_slice() {
                        // What the monitor does may take several lines.
                        [only] => line.child(only.clone()),
                        _ => line.child(first_fitting(summary.clone(), theme::font(12.))),
                    }),
            )
            .children(chips.map(|chips| chips.mt(px(12.))))
            .child(div().flex_1().min_h(px(14.)))
            .child(div().flex().child(edit));
        let element = div()
            .id(SharedString::from(format!("setting-{key}Monitor")))
            .relative()
            .flex()
            .border_1()
            .border_color(p.stroke)
            .rounded(px(CORNER + 1.))
            .bg(p.layer)
            .child(text)
            .child(
                div()
                    .relative()
                    .flex_basis(px(PICTURE))
                    .flex_shrink(1.)
                    .min_w(px(180.))
                    .min_h(px(height))
                    .overflow_hidden()
                    .rounded_r(px(CORNER))
                    .child(picture)
                    // Over the monitor, not faded with it: the desktop behind
                    // it stays as it is.
                    .child(anchor_probe(
                        format!("{key}Picture"),
                        self.nav.anchors.clone(),
                    )),
            )
            .into_any_element();
        let mut terms = vec![name];
        // The fullest names every kind of device.
        terms.extend(summary.into_iter().next());
        if monitor == Monitor::Desktop {
            terms.extend(
                ["topmost", "locked", "clickThrough"]
                    .map(|name| label(&format!("components.desktop.{name}.title"))),
            );
        }
        SectionCard::new(element, terms)
    }

    /// How the desktop's window behaves, as chips on its card.
    fn window_chips(&self, cx: &mut Context<Self>) -> [AnyElement; 3] {
        let desktop = &self.held.settings.desktop_monitor;
        type Patch = fn(bool) -> DesktopMonitorPatch;
        let chips: [(&str, &str, &str, bool, Patch); 3] = [
            (
                "desktopTopmost",
                "PinIcon",
                "topmost",
                desktop.topmost,
                |on| DesktopMonitorPatch {
                    topmost: Some(on),
                    ..Default::default()
                },
            ),
            (
                "desktopLocked",
                "LockIcon",
                "locked",
                desktop.locked,
                |on| DesktopMonitorPatch {
                    locked: Some(on),
                    ..Default::default()
                },
            ),
            (
                "desktopClickThrough",
                "PointerIcon",
                "clickThrough",
                desktop.click_through,
                |on| DesktopMonitorPatch {
                    click_through: Some(on),
                    ..Default::default()
                },
            ),
        ];
        chips.map(|(id, glyph, texts, on, patch)| {
            let tip = (texts == "clickThrough")
                .then(|| SharedString::from(label("components.desktop.clickThrough.desc")));
            let name = label(&format!("components.desktop.{texts}.title"));
            self.toggle_chip(id, [glyph; 2], name, on)
                .when_some(tip, |chip, tip| {
                    chip.tooltip(move |window, cx| {
                        widgets::wrapping_tooltip(tip.clone(), px(280.), window, cx)
                    })
                })
                .child(anchor_probe(id, self.nav.anchors.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change_monitor(MonitorPatch::Desktop(patch(!on)), window, cx);
                }))
                .into_any_element()
        })
    }

    /// The top of the desktop's monitor over a desktop.
    fn desk_card_picture(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let monitor = &self.held.settings.desktop_monitor;
        let strip = monitor.layout == DeskLayout::Strip;
        let extent = self.monitors.page_strip.clone();
        let was = extent.get();
        let picture = self.desk_picture(monitor, extent.clone(), None, window, cx);
        let owner = cx.entity().downgrade();
        // The strip says how large it got once it is laid out: its box
        // follows in the next frame.
        let settled = canvas(
            move |_, window, cx| {
                if strip && extent.get() != was {
                    let owner = owner.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0();
        let whole = picture.width <= PICTURE - 32.;
        div()
            .absolute()
            .inset_0()
            .child(monitor_editor::backdrop(self.stage_backdrop(), px(CORNER)))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .px(px(16.))
                    .flex()
                    // One wider than its place starts at its near end.
                    .map(|place| {
                        if whole {
                            place.justify_center()
                        } else {
                            place.justify_start()
                        }
                    })
                    .map(|place| {
                        if strip {
                            place.items_center()
                        } else {
                            place.items_start().pt(px(16.))
                        }
                    })
                    .when(!monitor.enabled, |place| place.opacity(OFF))
                    .child(div().flex_none().child(crate::frontend::crop::partly_shown(
                        picture.element,
                        point(true, true),
                    ))),
            )
            .child(settled)
            .into_any_element()
    }

    /// The taskbar's monitor on a taskbar at the bottom of a desktop.
    fn bar_card_picture(&mut self, window: &mut Window, cx: &App) -> AnyElement {
        let picture = self.page_bar_picture(window);
        let on = self.held.settings.taskbar_monitor.enabled;
        let picture = picture.map(|picture| {
            div()
                .flex_none()
                .when(!on, |place| place.opacity(OFF))
                .child(picture)
                .into_any_element()
        });
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .overflow_hidden()
                    .child(monitor_editor::backdrop(self.stage_backdrop(), px(0.))),
            )
            .child(
                self.taskbar_band(picture, 0, true, cx)
                    .rounded_br(px(CORNER)),
            )
            .into_any_element()
    }
}

/// A monitor's `style` and the `names` of what it shows, `count` devices:
/// all of them, then without the last, down to the first alone. Those that
/// leave devices out, or name several at once, say how many there are.
fn summaries(style: &str, names: &[String], count: usize) -> Vec<String> {
    if names.is_empty() {
        let names = label("components.editor.nothing");
        return vec![tr!("components.editor.shows", style = style, names = names)];
    }
    (1..=names.len())
        .rev()
        .map(|listed| {
            let names = names[..listed].join(&label("common.listSeparator"));
            if listed == count {
                tr!("components.editor.shows", style = style, names = names)
            } else {
                theme::counted(
                    "components.editor.showsMore",
                    count as u64,
                    &[("style", &style), ("names", &names)],
                )
            }
        })
        .collect()
}

/// A line of the first of `texts`, each shorter than the one before it, that
/// has room in it; of the last, cut short, if none has.
fn first_fitting(texts: Vec<String>, size: Pixels) -> impl IntoElement {
    let line = canvas(
        move |bounds, window, cx| {
            let fits = |text: &&String| {
                theme::text_width(text, size, window, cx).ceil() <= bounds.size.width
            };
            let text = texts.iter().find(fits).or(texts.last());
            let mut line = div()
                .w(bounds.size.width)
                .truncate()
                .children(text.cloned())
                .into_any_element();
            line.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
            line
        },
        |_, mut line, window, cx| line.paint(window, cx),
    );
    div()
        .relative()
        // As tall as a line of text.
        .child(div().invisible().child("0"))
        .child(line.absolute().inset_0())
}

#[cfg(test)]
mod tests {
    use super::{DESKTOP, TASKBAR, summaries};
    use crate::frontend::theme::label;

    /// A key that has no text would show as itself.
    #[test]
    fn a_search_shows_every_setting_of_the_editor_under_a_title() {
        crate::catalog::register();
        for setting in DESKTOP.iter().chain(&TASKBAR) {
            for key in std::iter::once(&setting.title).chain(setting.terms) {
                assert_ne!(label(key), *key);
            }
        }
    }

    #[test]
    fn a_summary_says_how_many_devices_it_does_not_name() {
        crate::catalog::register();
        let names = ["One", "Two", "Three"].map(str::to_owned);
        let whole = summaries("Style", &names, 3);
        assert_eq!(whole.len(), 3);
        assert!(names.iter().all(|name| whole[0].contains(name)));
        assert!(!whole[0].contains('3'));
        for (left_out, text) in whole.iter().enumerate().skip(1) {
            assert!(names[..3 - left_out].iter().all(|name| text.contains(name)));
            assert!(
                names[3 - left_out..]
                    .iter()
                    .all(|name| !text.contains(name))
            );
            assert!(text.contains('3'));
        }
        // Two of a kind go by one name.
        assert!(summaries("Style", &names, 4)[0].contains('4'));
        assert_eq!(summaries("Style", &[], 0).len(), 1);
    }
}
