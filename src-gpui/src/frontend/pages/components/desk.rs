//! The desktop monitor's look on the components page: its style, with a
//! preview of each; the tiles or the matrix as they are now; what each of
//! their devices is called and shows; and the sizes a slider sets, its
//! width, its zoom and how opaque its background is.
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::monitors::{MonitorPatch, Named, Naming};
use crate::frontend::widgets::ButtonExt;
use crate::settings::{
    DEFAULT_TILES_WIDTH, DESK_ZOOM, DeskColumns, DeskGraph, DesktopMonitor, DesktopMonitorPatch,
    TILES_WIDTH,
};
use argus_view_logic::desk_blocks::{Block, Cell as Value};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};

/// The least a style's card is wide: what the list needs for its values. The
/// page holds three of them in a row at most.
const PANEL_CARD: f32 = 210.;
const STRIP_CARD: f32 = 180.;
/// The height of a strip's preview: one row of it.
const STRIP_PREVIEW: f32 = 76.;
/// A slider's width, and its value's beside it.
const SLIDER: f32 = 180.;
const SLID: f32 = 56.;
/// How far the slider's knob, with the ring around it, reaches past either
/// end: a setting's controls are clipped to the room they take.
const KNOB: f32 = 11.;

/// A number of the desktop monitor's a slider sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::frontend) enum DeskSlide {
    Background,
    Zoom,
    Width,
}

impl DeskSlide {
    /// The key of its card and of its texts (`components.desktop.*`).
    fn key(self) -> (&'static str, &'static str) {
        match self {
            Self::Background => ("desktopBackground", "background"),
            Self::Zoom => ("desktopZoom", "zoom"),
            Self::Width => ("desktopWidth", "width"),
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
        }
    }

    fn of(self, monitor: &DesktopMonitor) -> u16 {
        match self {
            Self::Background => u16::from(monitor.background),
            Self::Zoom => u16::from(monitor.zoom),
            Self::Width => monitor.tiles_width,
        }
    }

    fn patch(self, value: u16) -> DesktopMonitorPatch {
        let percent = u8::try_from(value).ok();
        match self {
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
        }
    }

    fn written(self, value: u16) -> String {
        match self {
            Self::Background | Self::Zoom => format!("{value}%"),
            Self::Width => format!("{value} {}", label("components.taskbar.offset.unit")),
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
fn style_name(style: DeskStyle, strip: bool) -> String {
    if strip && !style.blocks() {
        label("components.desktop.style.classic")
    } else {
        label(&format!("components.desktop.style.{}", String::from(style)))
    }
}

const GRAPHS: [DeskGraph; 3] = [DeskGraph::Curve, DeskGraph::Bar, DeskGraph::None];

impl Desktop {
    /// The desktop monitor's styles: a card each with its first two groups
    /// in that style, and its name beside a radio mark; a click chooses one.
    pub(super) fn desk_style_card(
        &mut self,
        monitor: &DesktopMonitor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let (test, anchors) = (self.options.test, self.nav.anchors.clone());
        let strip = monitor.layout == DeskLayout::Strip;
        let chosen = monitor.style;
        let least = px(if strip { STRIP_CARD } else { PANEL_CARD });
        let cards = styles(strip)
            .iter()
            .map(|&style| {
                let on = style == chosen || (strip && !style.blocks() && !chosen.blocks());
                let key = String::from(style);
                let name = style_name(style, strip);
                let anchor = SharedString::from(format!("desktopStyle-{key}"));
                Button::new(anchor.clone())
                    .relative()
                    .flex_1()
                    .min_w(least)
                    .flex_col()
                    .items_stretch()
                    .justify_start()
                    .gap(px(6.))
                    .p(px(4.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if on { p.accent } else { p.stroke_strong })
                    .when(on, |card| card.bg(p.accent.opacity(0.08)))
                    .hover(move |card| card.bg(if on { p.accent.opacity(0.12) } else { p.hover }))
                    .active(move |card| card.bg(p.press))
                    .role(Role::RadioButton)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .accessibility_label(name.clone())
                    .child(
                        div()
                            .h(px(if strip { STRIP_PREVIEW } else { DESK_PREVIEW }))
                            .rounded(px(4.))
                            .bg(p.layer)
                            .overflow_hidden()
                            .flex()
                            .items_start()
                            .p(px(8.))
                            // Cut short below, and a strip at its end, on
                            // purpose (`DESK_PREVIEW`).
                            .child(crate::frontend::crop::partly_shown(
                                self.desk_preview(style, monitor.layout, window, cx),
                                point(strip || style == DeskStyle::Matrix, true),
                            )),
                    )
                    .child(style_caption(name, on, p))
                    // Where tests take hold of it.
                    .when(test, |card| {
                        card.child(anchor_probe(anchor, anchors.clone()))
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        // The strip's one other look stands for three styles:
                        // the one there is stays.
                        if on {
                            return;
                        }
                        this.desk_look(
                            DesktopMonitorPatch {
                                style: Some(style),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let body = div()
            .flex()
            .flex_wrap()
            .gap(px(STYLE_GAP))
            .children(cards)
            // The place of a sixth: the last row's are as wide as the others.
            // It has their padding and border: a row shares out what those leave.
            .when(!strip, |body| {
                body.child(div().flex_1().min_w(least).px(px(5.)))
            })
            .into_any_element();
        let title = label("components.desktop.style.title");
        let mut terms = vec![title.clone()];
        terms.extend(styles(strip).iter().map(|style| style_name(*style, strip)));
        let element = self.setting_card(
            "desktopStyle",
            self.glyph("ThemeIcon"),
            title,
            None,
            None,
            Vec::new(),
            Some(body),
        );
        SectionCard::new(element, terms)
    }

    /// The cards of the tiles and the matrix after the styles', with the
    /// keys they fold by: the monitor as it is, its devices, what tiles
    /// show, and its width.
    pub(super) fn desk_block_cards(
        &mut self,
        monitor: &DesktopMonitor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(&'static str, SectionCard)> {
        let tiles = monitor.style == DeskStyle::Tiles;
        let panel = monitor.layout == DeskLayout::Panel;
        let mut cards = Vec::new();
        if panel {
            cards.push((
                "desktopPreview",
                self.desk_preview_card(monitor, window, cx),
            ));
        }
        cards.push(("desktopDevices", self.desk_devices_card(monitor, cx)));
        if tiles {
            let graphs = self.desk_graphs("setting-desktopGraph", monitor.graph, None, cx);
            cards.push((
                "desktopGraph",
                self.setting_text(
                    "desktopGraph",
                    "PulseIcon",
                    "components.desktop.graph.title",
                    "components.desktop.graph.desc",
                    vec![graphs],
                ),
            ));
        }
        if panel && tiles {
            cards.push((
                "desktopWidth",
                self.desk_slide_card(DeskSlide::Width, "FitWidthIcon", monitor, window, cx),
            ));
        } else if panel {
            let forms = self.segments(
                "setting-desktopColumns",
                [
                    ("brief", DeskColumns::Brief),
                    ("full", DeskColumns::Full),
                    ("double", DeskColumns::Double),
                ]
                .iter()
                .map(|&(name, columns)| {
                    (
                        label(&format!("components.desktop.width.{name}")),
                        None,
                        FrontendAction::Invoke(crate::app_command::UiCommand::SetDesktopMonitor(
                            DesktopMonitorPatch {
                                columns: Some(columns),
                                ..Default::default()
                            },
                        )),
                        monitor.columns == columns,
                    )
                })
                .collect(),
                cx,
            );
            cards.push((
                "desktopWidth",
                self.setting_text(
                    "desktopWidth",
                    "FitWidthIcon",
                    "components.desktop.width.title",
                    "components.desktop.width.desc",
                    vec![forms],
                ),
            ));
        }
        cards
    }

    /// What a tile shows beside its values: of every device, or of the one
    /// whose settings are kept under `device`.
    fn desk_graphs(
        &self,
        id: impl Into<SharedString>,
        chosen: DeskGraph,
        device: Option<&str>,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.segments(
            id,
            GRAPHS
                .iter()
                .map(|&graph| {
                    let patch = match device {
                        None => DesktopMonitorPatch {
                            graph: Some(graph),
                            ..Default::default()
                        },
                        Some(device) => DesktopMonitorPatch {
                            graphs: Some([(device.to_owned(), Some(graph))].into()),
                            ..Default::default()
                        },
                    };
                    (
                        label(&format!("components.desktop.graph.{}", String::from(graph))),
                        None,
                        FrontendAction::Invoke(crate::app_command::UiCommand::SetDesktopMonitor(
                            patch,
                        )),
                        graph == chosen,
                    )
                })
                .collect(),
            cx,
        )
    }

    /// The tiles or the matrix as they are now, and once their background is
    /// not whole, over a dark and a light half, which it lets through.
    fn desk_preview_card(
        &mut self,
        monitor: &DesktopMonitor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let whole = monitor.background >= 100;
        let shown = self.desk_live_preview(monitor, window, cx);
        // The preview is as high at any width as at the usual one, so that
        // what is below it, the width's slider too, stays where it is while
        // the width changes: a higher one scrolls. The curves' tiles are the
        // highest.
        let usual = DesktopMonitor {
            tiles_width: DEFAULT_TILES_WIDTH,
            columns: DeskColumns::Full,
            graph: DeskGraph::Curve,
            graphs: Default::default(),
            ..monitor.clone()
        };
        let room = self.desk_live_preview(&usual, window, cx);
        let scroll = self.monitors.preview_scroll.clone();
        let half = |light: f32| {
            div()
                .h_full()
                .w(relative(0.5))
                .bg(hsla(220. / 360., 0.12, light, 1.))
        };
        let body = div()
            .relative()
            .w_full()
            .rounded(px(6.))
            .overflow_hidden()
            .when(whole, |body| body.bg(p.layer))
            .when(!whole, |body| {
                body.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .child(half(0.3))
                        .child(half(0.78)),
                )
            })
            .child(div().invisible().flex().p(px(16.)).child(room))
            .child(
                div()
                    .id("desktopPreview-scroll")
                    .absolute()
                    .inset_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(
                        div()
                            .min_h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .p(px(16.))
                            // One wider than the page is cut at its end on
                            // purpose.
                            .child(crate::frontend::crop::partly_shown(
                                shown,
                                point(true, false),
                            )),
                    )
                    .child(scrollbar::scrollbar(
                        "desktopPreview-scrollbar",
                        &scroll,
                        p.dark,
                    )),
            )
            .child(anchor_probe("desktopPreview", self.nav.anchors.clone()))
            .into_any_element();
        let title = label("components.desktop.preview.title");
        let element = self.setting_card(
            "desktopPreview",
            self.glyph("EyeIcon"),
            title.clone(),
            None,
            None,
            Vec::new(),
            Some(body),
        );
        SectionCard::new(element, [title])
    }

    /// A row for each device shown: its name and its readings', which a
    /// click changes; for a pair, which comes first; and for a tile, what it
    /// shows and whether it takes the room of two.
    fn desk_devices_card(
        &mut self,
        monitor: &DesktopMonitor,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let blocks = self.desk_blocks(monitor);
        // What each goes by without a name of its own.
        let usual = self.desk_blocks(&DesktopMonitor {
            titles: Default::default(),
            names: Default::default(),
            ..monitor.clone()
        });
        let tiles = monitor.style == DeskStyle::Tiles;
        let rows = blocks
            .iter()
            .zip(&usual)
            .enumerate()
            .map(|(index, (block, usual))| {
                let names = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .flex_1()
                    .min_w(px(200.))
                    .gap_x(px(2.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(3.))
                            .h(px(14.))
                            .mr(px(6.))
                            .rounded(px(1.5))
                            .bg(metric_color(block.metric, p)),
                    )
                    .child(self.desk_name(
                        Named::DeskDevice,
                        &block.key,
                        &block.title,
                        &usual.title,
                        true,
                        cx,
                    ))
                    .children(
                        named_values(block, usual)
                            .into_iter()
                            .map(|(value, usual)| {
                                self.desk_name(
                                    Named::DeskValue,
                                    &value.key,
                                    &value.name,
                                    &usual.name,
                                    false,
                                    cx,
                                )
                            }),
                    );
                let swap = (block.main.len() > 1 && block.main[0].metric.paired())
                    .then(|| self.desk_swap(monitor, block, cx));
                let graphs = tiles.then(|| {
                    self.desk_graphs(
                        format!("setting-desktopGraph-{}", block.key),
                        block.graph,
                        Some(&block.key),
                        cx,
                    )
                });
                let wide = (tiles && monitor.layout == DeskLayout::Panel)
                    .then(|| self.desk_wide(block, cx));
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .py(px(6.))
                    .when(index > 0, |row| row.border_t_1().border_color(p.stroke))
                    .child(names)
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(8.))
                            .children(swap)
                            .children(graphs)
                            .children(wide),
                    )
            })
            .collect::<Vec<_>>();
        let title = label("components.desktop.devices.title");
        let desc = label("components.desktop.devices.desc");
        let mut terms = vec![title.clone(), desc.clone()];
        terms.extend(blocks.into_iter().map(|block| block.title));
        let element = self.setting_card(
            "desktopDevices",
            self.glyph("ListIcon"),
            title,
            Some(desc.into_any_element()),
            None,
            Vec::new(),
            Some(div().flex().flex_col().children(rows).into_any_element()),
        );
        SectionCard::new(element, terms)
    }

    /// The name of a device or a value: a click opens the box that changes
    /// it (`names`).
    fn desk_name(
        &self,
        of: Named,
        key: &str,
        name: &str,
        usual: &str,
        device: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let anchor = format!("desktopName-{key}{}", if device { "-device" } else { "" });
        let tip = label("components.desktop.name.open");
        let open = self
            .monitors
            .naming
            .as_ref()
            .is_some_and(|naming| naming.of == of && naming.key == key);
        let naming = (key.to_owned(), usual.to_owned(), anchor.clone());
        let own = name != usual;
        self.btn_small(anchor.clone(), name.to_owned(), None, Tone::Ghost)
            .relative()
            .flex_none()
            .when(!device, |button| {
                button.text_color(if own { p.ink } else { p.muted })
            })
            .when(device, |button| button.font_weight(theme::LABEL_WEIGHT))
            .accessibility_label(format!("{tip}: {name}"))
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .when(open, |button| button.bg(p.press))
            // Where the box opens.
            .child(anchor_probe(anchor, self.nav.anchors.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                let (key, usual, anchor) = naming.clone();
                this.open_naming(
                    Naming {
                        of,
                        key,
                        title: usual.clone(),
                        usual: Some(usual),
                        anchor,
                    },
                    window,
                    cx,
                );
            }))
            .into_any_element()
    }

    /// ⇅ for a pair of rates: which of the two comes first.
    fn desk_swap(&self, monitor: &DesktopMonitor, block: &Block, cx: &Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let on = monitor.swapped.contains(&block.first);
        let key = block.first.clone();
        let tip = label("components.desktop.devices.swap");
        let id = SharedString::from(format!("desktopSwap-{key}"));
        self.btn_small(id.clone(), "", Some("SwapIcon"), Tone::Ghost)
            .relative()
            .flex_none()
            .accessibility_label(tip.clone())
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .when(on, |swap| {
                swap.text_color(p.accent).bg(p.accent.opacity(0.12))
            })
            .child(anchor_probe(id, self.nav.anchors.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.desk_look(
                    DesktopMonitorPatch {
                        swap: Some([(key.clone(), !on)].into()),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            }))
            .into_any_element()
    }

    /// Whether a device's tile takes the room of two.
    fn desk_wide(&self, block: &Block, cx: &Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let on = block.wide;
        let key = block.key.clone();
        let tip = label("components.desktop.devices.wide");
        let id = SharedString::from(format!("desktopWide-{key}"));
        self.btn_small(id.clone(), "", Some("FitWidthIcon"), Tone::Ghost)
            .relative()
            .flex_none()
            .accessibility_label(tip.clone())
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .when(on, |wide| {
                wide.text_color(p.accent).bg(p.accent.opacity(0.12))
            })
            .child(anchor_probe(id, self.nav.anchors.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.desk_look(
                    DesktopMonitorPatch {
                        widen: Some([(key.clone(), !on)].into()),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            }))
            .into_any_element()
    }

    /// The slider of `slide`, made once and kept: moving it changes the
    /// monitor at once.
    fn desk_slider(
        &mut self,
        slide: DeskSlide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SliderState> {
        if let Some(slider) = self.monitors.desk_sliders.get(&slide) {
            return slider.clone();
        }
        let (least, most, step, _) = slide.range();
        let slider = cx.new(|_| {
            SliderState::new()
                .min(f32::from(least))
                .max(f32::from(most))
                .step(f32::from(step))
        });
        self.subscriptions.push(cx.subscribe_in(
            &slider,
            window,
            move |this, _, event: &SliderEvent, window, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let value = value.end().round() as u16;
                this.set_desk_slide(slide, value, window, cx);
            },
        ));
        self.monitors.desk_sliders.insert(slide, slider.clone());
        slider
    }

    fn set_desk_slide(
        &mut self,
        slide: DeskSlide,
        value: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if slide.of(&self.held.settings.desktop_monitor) != value {
            self.change_monitor(MonitorPatch::Desktop(slide.patch(value)), window, cx);
        }
    }

    /// The card of `slide`: a slider, its value, and what puts it back.
    pub(super) fn desk_slide_card(
        &mut self,
        slide: DeskSlide,
        glyph: &str,
        monitor: &DesktopMonitor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let (id, texts) = slide.key();
        let (.., usual) = slide.range();
        let value = slide.of(monitor);
        // A window that cannot let anything through has all its background.
        let fixed =
            slide == DeskSlide::Background && gpui_kit::gpui::windows_opaque_window_requested();
        let slider = self.desk_slider(slide, window, cx);
        slider.update(cx, |state, cx| {
            if (state.value().end() - f32::from(value)).abs() >= 0.5 {
                state.set_value(f32::from(value), window, cx);
            }
        });
        let title = label(&format!("components.desktop.{texts}.title"));
        let desc = if fixed { "fixed" } else { "desc" };
        let desc = label(&format!("components.desktop.{texts}.{desc}"));
        let reset = SharedString::from(format!("{id}-reset"));
        let tip = label("components.taskbar.offset.reset");
        let control = div()
            .flex()
            .items_center()
            .gap(px(8.))
            // The slider reads the pointer and the arrow keys left to right
            // in any interface (`offset`).
            .child(physical(
                div().flex_none().px(px(KNOB)).child(
                    div()
                        .relative()
                        .w(px(SLIDER))
                        .child(
                            Slider::new(&slider)
                                .disabled(fixed)
                                .bg(p.accent)
                                .text_color(p.accent)
                                .accessibility_label(title.clone()),
                        )
                        .child(anchor_probe(id, self.nav.anchors.clone())),
                ),
            ))
            .child(
                div()
                    .w(px(SLID))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .text_size(theme::font(13.))
                    .text_color(p.muted)
                    .font_features(theme::tabular())
                    .child(slide.written(value)),
            )
            .child(
                self.btn_small(reset.clone(), "", Some("ResetIcon"), Tone::Ghost)
                    .relative()
                    .flex_none()
                    .inert_dimmed(value == usual)
                    .accessibility_label(format!("{title}: {tip}"))
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .child(anchor_probe(reset, self.nav.anchors.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_desk_slide(slide, usual, window, cx);
                        cx.notify();
                    })),
            )
            .into_any_element();
        let element = self.setting(
            id,
            self.glyph(glyph),
            title.clone(),
            Some(desc.clone().into_any_element()),
            None,
            vec![control],
        );
        SectionCard::new(element, [title, desc])
    }
}

/// The values of `block` a name can be given to, each with `usual`'s: all
/// but one that the device's own name stands for.
fn named_values<'a>(block: &'a Block, usual: &'a Block) -> Vec<(&'a Value, &'a Value)> {
    let single = block.main.len() == 1;
    let skipped = usize::from(single);
    block
        .main
        .iter()
        .zip(&usual.main)
        .skip(skipped)
        .chain(block.rest.iter().zip(&usual.rest))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::DeskSlide;
    use crate::settings::DesktopMonitor;

    #[test]
    fn a_slider_sets_what_it_shows_and_nothing_else() {
        for slide in [DeskSlide::Background, DeskSlide::Zoom, DeskSlide::Width] {
            let (least, most, step, usual) = slide.range();
            assert_eq!(slide.of(&DesktopMonitor::default()), usual);
            assert_eq!((usual - least) % step, 0);
            for value in [least, most, usual] {
                let mut monitor = DesktopMonitor::default();
                let patch = slide.patch(value);
                assert!(patch.valid());
                patch.apply(&mut monitor);
                assert_eq!(slide.of(&monitor), value);
                for other in [DeskSlide::Background, DeskSlide::Zoom, DeskSlide::Width] {
                    if other != slide {
                        assert_eq!(other.of(&monitor), other.range().3);
                    }
                }
            }
        }
    }
}
