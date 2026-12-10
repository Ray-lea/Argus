//! Pairs of rates the other way up on the taskbar. Before the "⋯" of a pair
//! the taskbar monitor shows (a disk's rates, an adapter's), the components
//! page offers ⇅: a click shows the pair sent above received, written above
//! read (first where they stand side by side), another puts it back. While
//! the pair is the other way up ⇅ stays, in the accent; else it shows while
//! the pointer is on the option, as "⋯" does.
use super::*;
use crate::frontend::monitors::MonitorPatch;
use crate::settings::TaskbarMonitorPatch;

/// ⇅, a small button's height square.
pub(super) const SWAP: f32 = 24.;

impl Desktop {
    /// ⇅ for the pair `key` (as saved), named `anchor`, showing while the
    /// pointer is on its option (`group`) or the pair is the other way up.
    pub(super) fn swap_control(
        &self,
        key: String,
        anchor: String,
        group: SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let on = self.held.settings.taskbar_monitor.swapped.contains(&key);
        let tip = label(if on {
            "components.taskbar.swap.undo"
        } else {
            "components.taskbar.swap.label"
        });
        let id = SharedString::from(anchor);
        Button::new(id.clone())
            .relative()
            .flex_none()
            .size(px(SWAP))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .hover(move |style| style.bg(p.hover))
            .active(move |style| style.bg(p.press))
            .accessibility_label(label("components.taskbar.swap.label"))
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            // Clear rather than hidden, as "⋯" is: a hidden box takes no
            // presses and leaves assistive technology nothing to find.
            .when(!on, |swap| {
                swap.opacity(0.)
                    .group_hover(group, |style| style.opacity(1.))
            })
            // The other way up, it is filled with the accent, as the pin
            // of a window kept on top is.
            .child(self.moving_icon(
                &id,
                "SwapIcon",
                Some(if on { p.accent } else { p.ink }),
                None,
            ))
            .child(self.icon_probe(&id))
            // Not a press on the option: it neither checks nor drags it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.swap_pair(&key, window, cx);
            }))
            .into_any_element()
    }

    /// Turns the pair `key` (as saved) the other way up, or back.
    fn swap_pair(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let on = !self.held.settings.taskbar_monitor.swapped.contains(key);
        // This pair alone: another turned just before and not saved (its
        // save failed) is not saved with it.
        self.change_monitor(
            MonitorPatch::Taskbar(TaskbarMonitorPatch {
                swap: Some([(key.to_owned(), on)].into()),
                ..Default::default()
            }),
            window,
            cx,
        );
    }
}
