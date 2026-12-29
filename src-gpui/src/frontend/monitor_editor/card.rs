//! The card beside what was clicked on the stage: what can be changed of
//! that device, or on the taskbar of that reading, without leaving the page
//! under it. It stays where it opened while the monitor changes; a press
//! anywhere else closes it.
use super::content::Names;
use super::*;
use crate::frontend::mirror::PlacedAt as _;
use crate::frontend::monitors::metric_color;
use crate::frontend::widgets::ButtonExt;

const WIDTH: f32 = 330.;
/// How far it stays from what was clicked, and from the window's edges.
const APART: f32 = 10.;
const MARGIN: f32 = 10.;

/// What is open in the card.
pub(super) struct Card {
    /// What was clicked, as the monitor saves it.
    pub reading: String,
    /// Where that was in the window.
    at: Bounds<Pixels>,
}

impl Card {
    pub fn test_state(&self) -> Value {
        json!(self.reading)
    }
}

/// Where a card as wide as `width` goes for what is at `at` (left, top,
/// right and bottom) in a window of `view`: its left edge and its top. Under
/// it, or `beside` it on the side the interface runs to (`mirrored`: the
/// left) where that has room.
fn placed(at: [f32; 4], view: (f32, f32), width: f32, beside: bool, mirrored: bool) -> (f32, f32) {
    let [left, top, right, bottom] = at;
    let most = (view.0 - width - MARGIN).max(MARGIN);
    if !beside {
        let middle = (left + right - width) / 2.;
        return (middle.clamp(MARGIN, most), bottom + APART);
    }
    let after = right + APART;
    let before = left - APART - width;
    let fits = |x: f32| (MARGIN..=most).contains(&x);
    let ways = if mirrored {
        [before, after]
    } else {
        [after, before]
    };
    let x = ways.into_iter().find(|x| fits(*x)).unwrap_or(ways[0]);
    (x.clamp(MARGIN, most), (top - MARGIN).max(MARGIN))
}

/// `panel` over the window at `left`, its top at `top` or, where it is too
/// high for that, as much further up as it needs. The rest of the window
/// takes the pointer as ever.
pub(super) fn over_window(
    panel: impl IntoElement,
    (left, top): (f32, f32),
    width: f32,
    window: &Window,
) -> Div {
    let view = window.viewport_size();
    div().w(view.width).h(view.height).child(
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_at(px(left))
            .w(px(width))
            .pb(px(MARGIN))
            .flex()
            .flex_col()
            // It gives way to the panel, which does not.
            .child(div().flex_basis(px(top)).min_h(px(MARGIN)))
            .child(panel),
    )
}

impl Desktop {
    /// Opens the card of what the stage shows as `reading`; where the list
    /// of devices shows, it opens there instead. From the `keyboard` the
    /// card takes the focus.
    pub(super) fn open_card(
        &mut self,
        reading: &str,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.sheet == Sheet::Order {
            self.open_device_of(self.editor.subject, reading, cx);
            return;
        }
        let anchor = format!("stage-{reading}");
        let at = self.nav.anchors.borrow().get(anchor.as_str()).copied();
        self.editor.card = Some(Card {
            reading: reading.to_owned(),
            at: at.unwrap_or_default(),
        });
        self.editor.said = None;
        self.follow_hint(tour::Hint::Reading);
        if keyboard {
            let close = self.focus_for("editor-card-close", cx);
            close.focus(window, cx);
        }
        self.notify_editor(cx);
    }

    /// Closes the card and puts the focus back on what it was of.
    pub(super) fn close_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.editor.card.take() {
            let spot = self.focus_for(&format!("stage-{}", card.reading), cx);
            spot.focus(window, cx);
        }
        self.notify_editor(cx);
    }

    /// The names that can be given in the card of `reading`: a device's on
    /// the desktop, and that reading's alone on the taskbar.
    fn card_names(&self, monitor: Monitor, device: &content::Device, reading: &str) -> Names {
        let mut names = self.device_names(monitor, device);
        if monitor == Monitor::Taskbar {
            names.fields.retain(|name| name.key == reading);
            names.pair.take_if(|(key, _)| key != reading);
        }
        names
    }

    /// The card, while one is open, and the text boxes of its names.
    pub(super) fn card_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let monitor = self.editor.subject;
        let open = self
            .editor
            .card
            .as_ref()
            .map(|card| (card.reading.clone(), card.at));
        let found = open.and_then(|(reading, at)| {
            let parsed = Reading::parse(&reading)?;
            let (device, choice) = self.device_of(monitor, &parsed)?;
            Some((reading, parsed, at, device, choice))
        });
        let Some((reading, parsed, at, device, choice)) = found else {
            // Unplugged, the device takes its card along.
            self.editor.card = None;
            if self.editor.sheet != Sheet::Order {
                self.sync_names(&[], window, cx);
            }
            return None;
        };
        let names = self.card_names(monitor, &device, &reading);
        self.sync_names(&names.fields, window, cx);
        let p = self.nav.palette;
        let part = |title: &str, content: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(label(title)),
                )
                .child(content)
        };
        let fields = self.name_fields(&names.fields, window, cx);
        let swap = names
            .pair
            .map(|(key, on)| self.swap_button(monitor, key, on, cx).into_any_element());
        let named = (!fields.is_empty() || swap.is_some()).then(|| {
            let fields = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(8.))
                .gap_y(px(6.))
                .children(fields)
                .children(swap);
            part("components.editor.device.names", fields.into_any_element())
        });
        let readings = part(
            "components.editor.device.readings",
            self.reading_chips(monitor, &device, cx),
        );
        let graph = (monitor == Monitor::Desktop)
            .then(|| self.device_graph(&device, cx))
            .flatten()
            .map(|graph| part("components.editor.device.graph", graph));
        let said = match monitor {
            Monitor::Desktop => device.detail.clone(),
            Monitor::Taskbar => device.choices[choice].text.clone(),
        };
        let close = label("common.close");
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_none()
                    .w(px(3.))
                    .h(px(16.))
                    .rounded(px(1.5))
                    .bg(metric_color(device.metric, p)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(relative(0.6))
                    .truncate()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(device.title.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(p.muted)
                    .child(said),
            )
            .child(
                self.btn_small("editor-card-close", "", Some("DismissIcon"), Tone::Ghost)
                    .accessibility_label(close.clone())
                    .tooltip(move |window, cx| widgets::tooltip(close.clone(), window, cx))
                    .track_focus(&self.focus_for("editor-card-close", cx))
                    .children(self.editor_anchor("editor-card-close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_card(window, cx))),
            );
        let foot = self.card_foot(monitor, &reading, &parsed, device.choices[choice].on, cx);
        let view = window.viewport_size();
        let panel = div()
            .id("editor-card")
            .flex_shrink_0()
            .max_h(view.height - px(2. * MARGIN))
            .overflow_y_scroll()
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .border_1()
            .border_color(p.stroke_strong)
            .rounded(px(8.))
            .bg(widgets::solid(p.flyout))
            .text_color(p.ink)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.editor.card = None;
                this.notify_editor(cx);
            }))
            .child(head)
            .children(named)
            .child(readings)
            .children(graph)
            .child(foot);
        let beside = monitor == Monitor::Desktop
            && self.held.settings.desktop_monitor.layout == DeskLayout::Panel;
        let place = placed(
            [at.left(), at.top(), at.right(), at.bottom()].map(f32::from),
            (f32::from(view.width), f32::from(view.height)),
            WIDTH,
            beside,
            gpui_kit::gpui::is_right_to_left_interface(),
        );
        Some(
            deferred(
                anchored()
                    .position(point(px(0.), px(0.)))
                    .child(over_window(panel, place, WIDTH, window)),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY - 2)
            .into_any_element(),
        )
    }

    /// The end of the card of `reading`: what moves the device, takes it off
    /// and leads to the rest of its settings.
    fn card_foot(
        &self,
        monitor: Monitor,
        reading: &str,
        parsed: &Reading,
        shown: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.nav.palette;
        let ways = self.ways_to_move(monitor, parsed);
        let moves = [
            ("earlier", "ArrowLeftIcon", true, ways[0]),
            ("later", "ArrowRightIcon", false, ways[1]),
        ]
        .map(|(name, glyph, before, there)| {
            let id = SharedString::from(format!("editor-card-{name}"));
            let tip = label(&format!("components.editor.card.{name}"));
            let moved = reading.to_owned();
            self.btn_small(id.clone(), "", Some(glyph), Tone::Plain)
                .inert_dimmed(!there)
                .accessibility_label(tip.clone())
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                .children(self.editor_anchor(id))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.move_device(&moved, before, window, cx);
                }))
        });
        let (removed, opened) = (reading.to_owned(), reading.to_owned());
        div()
            .mx(px(-14.))
            .px(px(14.))
            .pt(px(12.))
            .border_t_1()
            .border_color(p.stroke)
            .flex()
            .items_center()
            .gap(px(6.))
            .children(moves)
            .child(
                self.btn_small(
                    "editor-card-remove",
                    label("components.editor.remove"),
                    None,
                    Tone::Plain,
                )
                .inert_dimmed(!shown && monitor == Monitor::Taskbar)
                .children(self.editor_anchor("editor-card-remove"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.take_off(&removed, window, cx);
                })),
            )
            .child(div().flex_1())
            .child(
                self.btn_small(
                    "editor-card-more",
                    label("components.editor.more.title"),
                    None,
                    Tone::Ghost,
                )
                .text_color(p.accent)
                .children(self.editor_anchor("editor-card-more"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_device_of(monitor, &opened, cx);
                })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{APART, MARGIN, placed};

    const VIEW: (f32, f32) = (1000., 700.);

    #[test]
    fn a_card_opens_under_what_was_clicked_within_the_window() {
        let under = |left, right| placed([left, 100., right, 140.], VIEW, 300., false, false);
        assert_eq!(under(400., 500.), (300., 140. + APART));
        assert_eq!(under(0., 40.).0, MARGIN);
        assert_eq!(under(950., 1000.).0, 1000. - 300. - MARGIN);
    }

    #[test]
    fn beside_the_panel_it_opens_where_the_interface_runs_to() {
        let at = [350., 200., 450., 260.];
        let beside = |mirrored| placed(at, VIEW, 300., true, mirrored);
        assert_eq!(beside(false), (450. + APART, 200. - MARGIN));
        assert_eq!(beside(true).0, 350. - APART - 300.);
        // The other side has room where that one does not.
        let right = placed([700., 0., 900., 50.], VIEW, 300., true, false);
        assert_eq!(right, (700. - APART - 300., MARGIN));
        // Neither: as near as the window lets it.
        let wide = placed([100., 0., 900., 50.], VIEW, 300., true, false);
        assert_eq!(wide.0, 1000. - 300. - MARGIN);
    }
}
