//! How the editor is used, in three hints at the things themselves: the
//! first time it opens and again from its title. Doing what a hint says
//! leads to the next.
use super::arrange::{Laid, Shelf};
use super::card::over_window;
use super::*;
use crate::frontend::mirror::PlacedAt as _;

/// Kept once the hints were seen or skipped.
const SEEN: &str = "monitorHints";
const WIDTH: f32 = 280.;
const APART: f32 = 12.;
const MARGIN: f32 = 10.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hint {
    /// A reading on the stage can be clicked.
    Reading,
    /// A group can be dragged, and so can a reading.
    Group,
    /// The gap between two devices can be dragged.
    Gap,
    /// The other pages.
    More,
}

impl Hint {
    const ALL: [Self; 4] = [Self::Reading, Self::Group, Self::Gap, Self::More];

    pub fn key(self) -> &'static str {
        match self {
            Self::Reading => "reading",
            Self::Group => "group",
            Self::Gap => "gap",
            Self::More => "more",
        }
    }

    fn step(self) -> usize {
        Self::ALL.iter().position(|hint| *hint == self).unwrap_or(0)
    }

    fn next(self) -> Option<Self> {
        Self::ALL.get(self.step() + 1).copied()
    }
}

impl Desktop {
    /// The hints on a window that opens for the first time. A test's opens
    /// without them.
    pub(super) fn show_first_hints(&mut self) {
        if !self.options.test && !self.prefs.get(SEEN, false) {
            self.editor.tour = Some(Hint::Reading);
        }
    }

    /// The hints from the first, on the page they are about.
    pub(super) fn show_hints(&mut self, cx: &mut Context<Self>) {
        self.show_sheet(Sheet::Home, cx);
        self.editor.tour = Some(Hint::Reading);
        self.notify_editor(cx);
    }

    pub(super) fn end_hints(&mut self) {
        if self.editor.tour.take().is_some() {
            self.prefs.set(SEEN, true);
        }
    }

    /// `hint` was followed, whether it shows or not.
    pub(super) fn follow_hint(&mut self, hint: Hint) {
        if self.editor.tour == Some(hint) {
            self.next_hint();
        }
    }

    fn next_hint(&mut self) {
        match self.editor.tour.and_then(Hint::next) {
            Some(next) => {
                self.editor.tour = Some(next);
                let anchors = self.nav.anchors.borrow();
                if let Some(at) = anchors.get("editor-more").filter(|_| next == Hint::More) {
                    self.editor.scroll_to(*at);
                }
            }
            None => {
                self.end_hints();
                self.editor.scroll.set_offset(Point::default());
            }
        }
    }

    /// Where on the stage `hint` points: none while there is nothing of the
    /// kind.
    fn hint_target(&self, hint: Hint) -> Option<String> {
        let monitor = self.editor.subject;
        let first = |of: fn(&Laid, &[Shelf]) -> Option<String>| {
            let shelves = self.shelves(monitor);
            let laid = self.laid(monitor, &shelves);
            laid.iter().find_map(|laid| of(laid, &shelves))
        };
        match hint {
            Hint::Reading => first(|laid, _| {
                let unit = laid.units.first()?;
                Some(format!("stage-{}", unit.reading.text()))
            }),
            Hint::Group => {
                first(|laid, shelves| Some(format!("stage-group-{}", shelves[laid.index].id)))
            }
            Hint::Gap => self.has_seams().then(|| "editor-seam-0".to_owned()),
            Hint::More => Some("editor-more".to_owned()),
        }
    }

    /// The hint shown, beside a ring around what it is about.
    pub(super) fn hint_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // Out of the way of what it told of.
        if self.editor.card.is_some()
            || self.editor.spreading.is_some()
            || self.editor.sheet != Sheet::Home
        {
            return None;
        }
        let mut hint = self.editor.tour?;
        let empty = self.monitor_readings(self.editor.subject).0.is_empty();
        let target = loop {
            match self.hint_target(hint) {
                Some(target) => break target,
                // The stage is not laid out yet.
                None if hint == Hint::Reading && !empty => return None,
                None => hint = hint.next()?,
            }
        };
        self.editor.tour = Some(hint);
        let at = self.nav.anchors.borrow().get(target.as_str()).copied();
        let Some(at) = at else {
            // Drawn for the first time in this frame.
            window.request_animation_frame();
            return None;
        };
        // Scrolled into view or changed, it goes elsewhere in this frame.
        let anchors = self.nav.anchors.clone();
        let editor = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            if anchors.borrow().get(target.as_str()) != Some(&at) {
                let _ = editor.update(cx, |this, cx| this.notify_editor(cx));
            }
        });
        let p = self.nav.palette;
        let view = window.viewport_size();
        let name = hint.key();
        let last = hint.next().is_none();
        let count = tr!(
            "components.editor.hints.step",
            at = hint.step() + 1,
            count = Hint::ALL.len()
        );
        let skip = (!last).then(|| {
            self.btn_small(
                "editor-hint-skip",
                label("components.editor.hints.skip"),
                None,
                Tone::Ghost,
            )
            .children(self.editor_anchor("editor-hint-skip"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.end_hints();
                this.notify_editor(cx);
            }))
        });
        let next = self
            .btn_small(
                "editor-hint-next",
                label(if last {
                    "components.editor.hints.done"
                } else {
                    "components.editor.hints.next"
                }),
                None,
                Tone::Accent,
            )
            .children(self.editor_anchor("editor-hint-next"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.next_hint();
                this.notify_editor(cx);
            }));
        let panel = div()
            .id("editor-hint")
            .flex_shrink_0()
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .border_1()
            .border_color(p.accent.opacity(0.7))
            .rounded(px(8.))
            .bg(widgets::solid(p.flyout))
            .text_color(p.ink)
            .occlude()
            .child(
                div()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(label(&format!("components.editor.hints.{name}.title"))),
            )
            .child(
                div()
                    .text_color(p.muted)
                    .child(label(&format!("components.editor.hints.{name}.text"))),
            )
            .child(
                div()
                    .mt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(count),
                    )
                    .children(skip)
                    .child(next),
            );
        let width = f32::from(view.width);
        let left = (f32::from(at.center().x) - WIDTH / 2.)
            .clamp(MARGIN, (width - WIDTH - MARGIN).max(MARGIN));
        let layer = if hint == Hint::More {
            // At the window's end, it goes over what it is about.
            let bottom = (view.height - at.top() + px(APART)).min(view.height - px(200.));
            div().w(view.width).h(view.height).child(
                div()
                    .absolute()
                    .left_at(px(left))
                    .bottom(bottom)
                    .w(px(WIDTH))
                    .child(panel),
            )
        } else {
            let top = f32::from(at.bottom()) + APART;
            over_window(panel, (left, top), WIDTH, window)
        };
        let ring = div()
            .absolute()
            .left_at(at.left() - px(4.))
            .top(at.top() - px(4.))
            .w(at.size.width + px(8.))
            .h(at.size.height + px(8.))
            .rounded(px(8.))
            .border_2()
            .border_color(p.accent);
        Some(
            deferred(
                anchored()
                    .position(point(px(0.), px(0.)))
                    .child(layer.child(ring)),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY - 3)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Hint;

    #[test]
    fn the_hints_follow_one_another_and_end() {
        let mut shown = vec![Hint::Reading];
        while let Some(next) = shown.last().copied().and_then(Hint::next) {
            shown.push(next);
        }
        assert_eq!(shown, Hint::ALL);
        assert_eq!(Hint::More.step(), 3);
    }
}
