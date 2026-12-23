//! The overview cards docked at the process list's bottom-right corner: a
//! compact panel over the list, without taking any of its height. The cards
//! draw the same figures, readings and curves as the band above the list and
//! open the same devices; the floating panel's menu switches position, adds
//! or removes cards and hides the overview.
use super::vitals::{
    BASELINE, BandMode, CHART_IDS, CORNER, Card, FILL, Face, Placement, Readings, chart_name,
};
use super::*;
use crate::frontend::layout::{Side, anchor_probe};
use crate::frontend::units::{ByteUnit, GIGA};
use crate::frontend::widgets::Tone;
use charts::{Line, Look, Overlay, Scale};

/// Panel width, padding between its border and cards, and gap between cards.
pub(super) const PANEL_WIDTH: f32 = 348.;
const PANEL_PAD: f32 = 8.;
const GAP: f32 = 6.;
/// A compact card's height.
const CARD_HEIGHT: f32 = 78.;
/// Distance from the card edge around the panel.
const EDGE: f32 = 12.;
/// Room the automatic mode leaves beside the panel for the list.
const LIST_BESIDE: f32 = 48.;
/// Room the automatic mode keeps for the list's rows beside a visible panel.
const ROWS_RESERVED: f32 = 96.;
/// The compact cards fade their curve sooner under the text, leaving more of
/// the narrow plot visible past it.
const CORNER_CURVE_FADE: (f32, f32) = (0.08, 0.55);

/// The panel's height holding `cards` compact cards: one column for a single
/// card, two columns otherwise, with an odd last card across both.
pub(super) fn corner_panel_height(cards: usize) -> Pixels {
    if cards == 0 {
        return px(0.);
    }
    let rows = if cards == 1 { 1 } else { cards.div_ceil(2) };
    px(PANEL_PAD * 2.) + px(CARD_HEIGHT * rows as f32) + px(GAP * rows.saturating_sub(1) as f32)
}

impl Desktop {
    pub(super) fn vitals_corner_minimum(&self, _window: &Window) -> Pixels {
        let cards = self.vitals_cards(theme::font(11.)).map_or(0, |c| c.len());
        corner_panel_height(cards) + px(2. * EDGE + ROWS_RESERVED)
    }

    /// The list's width beside the details pane, inside the page's margins.
    fn corner_list_width(&self, window: &Window) -> Pixels {
        let navigation = if self.navigation_at_top(window) {
            px(0.)
        } else {
            px(self.visible_side_nav_width(window))
        };
        let details = if self.details_shown() {
            px(self.details_display_width(window))
        } else {
            px(0.)
        };
        window.viewport_size().width - navigation - px(2. * EDGE) - details
    }

    /// Whether the corner panel shows on the process page: hidden, never;
    /// always shown while a card is there; automatic while the page leaves
    /// room for the panel and the list beside it (or enough of the panel).
    pub(in crate::frontend) fn vitals_corner_visible(&self, window: &Window) -> bool {
        if self.vitals_placement() != Placement::Corner {
            return false;
        }
        let mode = self.vitals_mode();
        if mode == BandMode::Hide {
            return false;
        }
        let Some(cards) = self.vitals_cards(theme::font(11.)) else {
            return false;
        };
        if cards.is_empty() {
            return false;
        }
        if mode == BandMode::Show {
            return true;
        }
        let height_ok = self
            .process
            .page_height
            .get()
            .is_none_or(|height| height >= self.vitals_corner_minimum(window));
        let width_ok = self.corner_list_width(window) >= px(PANEL_WIDTH + 2. * EDGE + LIST_BESIDE);
        height_ok && width_ok
    }

    /// The floating overview panel, or nothing when it does not show.
    pub(in crate::frontend) fn vitals_corner(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.vitals_corner_visible(window) {
            return div().into_any_element();
        }
        let Some(cards) = self.vitals_cards(theme::font(11.)) else {
            return div().into_any_element();
        };
        if cards.is_empty() {
            return div().into_any_element();
        }
        let p = self.nav.palette;
        let gb_symbol = ByteUnit::current().symbol(GIGA);
        // The panel stays beside the list while the details pane opens and
        // closes, moving along its width.
        let details = if self.details_shown() {
            px(self.details_display_width(window))
        } else {
            px(0.)
        };
        let offset = gpui_kit::base::motion::transition(
            "vitals-corner-offset",
            details,
            theme::transition(),
            window,
            cx,
        );
        let count = cards.len();
        let single = count == 1;
        // The panel's box includes its 1 px border and padding.
        let inner = PANEL_WIDTH - 2. * PANEL_PAD - 2.;
        let half = (inner - GAP) / 2.;
        let card_width = |index: usize| -> f32 {
            if single || (count % 2 == 1 && index + 1 == count) {
                inner
            } else {
                half
            }
        };
        let family = cx.theme().font_family.clone();
        let display = theme::display_font();
        let hover = p.chart_surface.blend(p.hover);
        let press = p.chart_surface.blend(p.press);
        let card_height = px(CARD_HEIGHT);
        let plot_height = card_height - px(2. + BASELINE);
        let headroom = px(2.) + theme::font(10.) * 1.4 + px(2.);
        let stroke = theme::dimension("chartStrokeWidth");
        let stretch = f64::from(f32::from(plot_height - stroke / 2.))
            / f64::from(f32::from(plot_height - headroom).max(1.));
        let mut panel = div()
            .id("vitals-corner-panel")
            .group("vitals-corner")
            .absolute()
            .right(offset + px(2. * EDGE))
            .bottom(px(EDGE))
            .w(px(PANEL_WIDTH))
            .p(px(PANEL_PAD))
            .flex()
            .flex_wrap()
            .gap(px(GAP))
            .border_1()
            .border_color(p.stroke_strong)
            .rounded(px(10.))
            .bg(p.raised)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_vitals_corner_menu(window, cx);
                }),
            )
            .on_scroll(|_, _, cx| cx.stop_propagation());
        for (index, card) in cards.into_iter().enumerate() {
            let Card {
                id,
                device,
                key,
                color,
                top,
                scale,
                figure,
                unit,
                readings,
                figure_tip,
            } = card;
            let device = self.device_target(id, device);
            let width = card_width(index);
            let pad_x = 10.;
            let content = (width - 2. * pad_x).max(0.);
            let figure_size = (content * 0.16).clamp(14., 22.);
            let unit_size = (content * 0.11).clamp(8., 12.);
            let unit = if id == "memory"
                && self.vital_figure_width(
                    &figure,
                    px(figure_size),
                    &unit,
                    px(unit_size),
                    window,
                    cx,
                ) > px(content)
            {
                gb_symbol.to_string()
            } else {
                unit
            };
            let readings = match readings {
                Readings::Metrics(metrics, small) => {
                    let needed = metrics
                        .iter()
                        .map(|(_, (value, _))| self.vital_text_width(value, small, window, cx))
                        .sum::<Pixels>()
                        + small * 0.75 * metrics.len().saturating_sub(1) as f32;
                    let ratio = (content / f32::from(needed).max(1.)).min(1.);
                    Readings::Metrics(metrics, (small * ratio).max(px(8.)).min(small))
                }
                detail => detail,
            };
            let name = chart_name(id);
            let face = Rc::new(Face {
                index,
                name: name.clone(),
                color,
                figure,
                unit,
                figure_size: px(figure_size),
                unit_size: px(unit_size),
                figure_tip,
                readings,
                top: headroom,
                label_top: px(2.),
                scale,
                body_size: theme::font(11.),
                scale_size: theme::font(10.),
                pad_top: px(8.),
                pad_x: px(pad_x),
                gap: px(3.),
                curve_fade: CORNER_CURVE_FADE,
                family: family.clone(),
                display: display.clone(),
                palette: p,
            });
            let overlay = Rc::new(Overlay {
                inset: Edges {
                    bottom: px(BASELINE),
                    ..Edges::default()
                },
                curve_fade: CORNER_CURVE_FADE,
                build: Box::new({
                    let face = face.clone();
                    move || physical(face.body(None)).into_any_element()
                }),
            });
            // Distinct from the band's ids: the two regions never share a chart,
            // and the band's charts retiring must not take the corner's along.
            let plot = self.chart_view(
                &format!("vital-corner-{id}"),
                &[Line::new(key, color).fill(FILL)],
                Some(Scale::Fixed(top * stretch)),
                plot_height,
                Look {
                    overlay: Some(overlay),
                    ..Look::default()
                },
                cx,
            );
            let open = tr!("processes.vitals.open", device = name);
            let mut button = Button::new(format!("vitals-corner-{id}"))
                .relative()
                .flex_none()
                .w(px(width))
                .h(card_height)
                .rounded(px(CORNER))
                .overflow_hidden()
                .bg(p.chart_surface)
                .hover(move |s| s.bg(hover))
                .active(move |s| s.bg(press))
                .accessibility_label(open.clone())
                .tooltip(move |window, cx| widgets::tooltip(open.clone(), window, cx))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom(px(BASELINE))
                        .child(plot),
                )
                .child(face.scale())
                .child(face.body(Some(self)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(FrontendAction::Device(device.clone()), window, cx)
                }));
            if self.options.test {
                button = button.child(anchor_probe(
                    format!("vitals-corner-{id}"),
                    self.nav.anchors.clone(),
                ));
            }
            panel = panel.child(physical(button));
        }
        let tip = label("processes.vitals.menu");
        let menu = div()
            .absolute()
            .top(px(4.))
            .right(px(4.))
            .opacity(0.)
            .group_hover("vitals-corner", |style| style.opacity(1.))
            .child(
                self.btn_small("vitals-corner-menu", "", Some("MoreIcon"), Tone::Ghost)
                    .accessibility_label(tip.clone())
                    .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                    .child(anchor_probe("vitals-corner-menu", self.nav.anchors.clone()))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_vitals_corner_menu(window, cx);
                    })),
            );
        panel = panel.child(menu);
        if self.options.test {
            panel = panel.child(anchor_probe("vitals-corner", self.nav.anchors.clone()));
        }
        panel.into_any_element()
    }

    /// The panel's menu: move the overview between the band and the corner,
    /// add or remove cards, and hide the overview.
    fn open_vitals_corner_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut items = Vec::new();
        match self.vitals_placement() {
            Placement::Top => items.push(MenuItem::new(
                label("processes.vitals.moveCorner"),
                FrontendAction::Preference("vitalsPlacement".into(), json!("corner")),
            )),
            Placement::Corner => items.push(MenuItem::new(
                label("processes.vitals.moveTop"),
                FrontendAction::Preference("vitalsPlacement".into(), json!("top")),
            )),
        }
        let selected = self.vitals_chart_selection();
        let children = CHART_IDS
            .iter()
            .map(|id| {
                let on = selected.contains(id);
                let toggled = self.toggled_vital_charts(id);
                let enabled = toggled.is_some();
                let item = MenuItem::new(
                    chart_name(id),
                    match toggled {
                        Some(list) => {
                            FrontendAction::Preference("vitalsCharts".into(), json!(list))
                        }
                        None => FrontendAction::CloseOverlay,
                    },
                )
                .checked(on);
                if enabled {
                    item.stay()
                } else {
                    item.disabled(true)
                }
            })
            .collect();
        items.push(
            MenuItem::new(
                label("processes.vitals.charts"),
                FrontendAction::CloseOverlay,
            )
            .icon("GaugeIcon")
            .detail(format!("{}/{}", selected.len(), CHART_IDS.len()))
            .submenu(children),
        );
        items.push(MenuItem::separator());
        items.push(MenuItem::new(
            label("processes.vitals.hide"),
            FrontendAction::Preference("vitalsMode".into(), json!("hide")),
        ));
        self.open_anchored(items, "vitals-corner-menu", Side::Above, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{CARD_HEIGHT, GAP, PANEL_PAD, corner_panel_height};
    use gpui_kit::px;

    #[test]
    fn the_panel_rows_follow_the_cards_shown() {
        assert_eq!(corner_panel_height(0), px(0.));
        assert_eq!(corner_panel_height(1), px(PANEL_PAD * 2. + CARD_HEIGHT));
        assert_eq!(corner_panel_height(2), px(PANEL_PAD * 2. + CARD_HEIGHT));
        assert_eq!(
            corner_panel_height(3),
            px(PANEL_PAD * 2. + CARD_HEIGHT * 2. + GAP)
        );
        assert_eq!(
            corner_panel_height(5),
            px(PANEL_PAD * 2. + CARD_HEIGHT * 3. + GAP * 2.)
        );
    }
}
