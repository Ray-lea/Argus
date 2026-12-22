//! The strip over the taskbar monitor while it is moved along the taskbar
//! (`Kind::Adjust`, from its panel's "adjust" button): how far it lies from
//! where its offset counts from, buttons to reset, cancel and finish, and a
//! hint, or how many readings the place leaves out. Arrow keys move it a
//! pixel at a time (ten with Shift), Enter keeps the place and Escape goes
//! back. A drag on the taskbar moves it there (`shell::taskbar`). The strip
//! follows the monitor, and goes keeping the place when another window
//! takes the foreground: a click anywhere but on the monitor's taskbar. A
//! press on the monitor makes that taskbar the foreground window (Explorer
//! activates it), so the strip watches which window takes the foreground
//! rather than whether it lost it (`watch_adjust`), and takes the foreground
//! back once the pointer lets the monitor go.
use super::*;
use crate::settings::TaskbarPlace;
use crate::shell::{TaskbarAdjust, TaskbarAdjusted};

/// What the strip asks of the monitor being moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) enum AdjustAsk {
    Reset,
    /// This many pixels farther from where its offset counts from.
    By(i32),
    Cancel,
    Done,
}

/// The pixels an arrow key `key` moves a monitor on `side` farther from
/// where its offset counts from (fewer than none: nearer), ten with Shift;
/// none for another key, or an arrow across the taskbar.
pub(super) fn nudge_of(key: &str, shift: bool, side: TaskbarPlace, vertical: bool) -> Option<i32> {
    let step = if shift { 10 } else { 1 };
    // Toward the taskbar's end: right, or down a vertical taskbar.
    let toward_end = match (key, vertical) {
        ("right", false) | ("down", true) => true,
        ("left", false) | ("up", true) => false,
        _ => return None,
    };
    let farther = match side {
        TaskbarPlace::Tray | TaskbarPlace::StartButton => !toward_end,
        TaskbarPlace::Start => toward_end,
    };
    Some(if farther { step } else { -step })
}

/// What the strip says it counts from.
fn counted_from(side: TaskbarPlace, vertical: bool) -> &'static str {
    match (side, vertical) {
        (TaskbarPlace::Tray, _) => "components.taskbar.adjust.fromTray",
        (TaskbarPlace::Start, false) => "components.taskbar.adjust.fromStart",
        (TaskbarPlace::Start, true) => "components.taskbar.adjust.fromTop",
        (TaskbarPlace::StartButton, _) => "components.taskbar.adjust.fromStartButton",
    }
}

impl Flyout {
    pub(super) fn adjust_strip(&self, p: Palette, cx: &mut Context<Self>) -> Div {
        let Some(adjusted) = self.readings.adjust else {
            return div();
        };
        let reach = adjusted.reach;
        let hint = if adjusted.cut > 0 {
            theme::counted("components.taskbar.offset.cut", adjusted.cut as u64, &[])
        } else {
            label("components.taskbar.adjust.hint")
        };
        let button =
            |id: &'static str, text: String, ask: AdjustAsk, primary: bool| {
                let inert = ask == AdjustAsk::Reset && reach.offset == 0;
                let face = div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(text.clone())
                    .h(px(28.))
                    .px(px(if primary { 14. } else { 10. }))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .rounded(px(4.))
                    .whitespace_nowrap()
                    .text_size(theme::font(12.5));
                let face = if primary {
                    face.bg(p.accent).text_color(p.on_accent)
                } else {
                    face.border_1().border_color(p.stroke).bg(p.layer)
                };
                if inert {
                    return face.text_color(p.faint).child(text);
                }
                let hover = if primary {
                    p.accent.opacity(0.88)
                } else {
                    p.hover
                };
                face.hover(move |s| s.bg(hover))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.adjust(ask, window, cx)
                    }))
                    .child(text)
            };
        let reset = button(
            "taskbar-adjust-reset",
            label("components.taskbar.offset.reset"),
            AdjustAsk::Reset,
            false,
        );
        let cancel = button(
            "taskbar-adjust-cancel",
            label("common.cancel"),
            AdjustAsk::Cancel,
            false,
        );
        let done = button(
            "taskbar-adjust-done",
            label("components.taskbar.adjust.done"),
            AdjustAsk::Done,
            true,
        );
        div()
            .pl(px(14.))
            .pr(px(12.))
            .py(px(10.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(p.muted)
                            .child(label(counted_from(reach.side, reach.vertical))),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(theme::font(14.))
                            .font_features(theme::tabular())
                            .child(format!(
                                "{} {}",
                                reach.offset,
                                label("components.taskbar.offset.unit")
                            )),
                    )
                    .child(div().flex_1())
                    .child(reset)
                    .child(cancel)
                    .child(done),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(hint),
            )
    }

    /// Carries out what the strip asks: a reset or a nudge moves the
    /// monitor, a cancel or done closes the strip, going back or keeping
    /// the place (`leave_adjust`).
    pub(super) fn adjust(&mut self, ask: AdjustAsk, window: &mut Window, cx: &mut Context<Self>) {
        match ask {
            AdjustAsk::Reset => crate::shell::taskbar_adjust(TaskbarAdjust::To(0)),
            AdjustAsk::By(by) => crate::shell::taskbar_adjust(TaskbarAdjust::By(by)),
            AdjustAsk::Cancel | AdjustAsk::Done => {
                self.adjust_keep = Some(ask == AdjustAsk::Done);
                self.close(window, cx);
            }
        }
    }

    /// The strip goes, closed or with another flyout in its place: the
    /// monitor stops being moved, keeping its place unless asked to go back
    /// (`adjust_keep`).
    pub(super) fn leave_adjust(&mut self, cx: &mut Context<Self>) {
        if !self.showing(Some(Kind::Adjust)) {
            return;
        }
        // Foreground changes no longer concern it (`watch_adjust`).
        if self.adjust_watch.take().is_some() {
            crate::shell::flyout::dismiss_on_foreground(None);
        }
        let keep = self.adjust_keep.take().unwrap_or(true);
        let desktop = self.desktop.clone();
        let handle = self.desktop_window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = desktop.update(cx, |desktop, cx| {
                    desktop.finish_taskbar_adjust(keep, window, cx)
                });
            });
        });
    }

    /// Closes the strip when a window other than it and the taskbar the
    /// monitor sits on takes the foreground (`argus-tray-dismiss`). A press
    /// on the monitor makes that taskbar the foreground window, so losing
    /// the foreground does not tell a press there from a click elsewhere;
    /// and while the foreground moves, Windows names no foreground window.
    fn watch_adjust(&mut self, taskbar: isize) {
        if self.activate && self.adjust_watch != Some(taskbar) {
            crate::shell::flyout::dismiss_on_foreground(Some((self.hwnd, taskbar)));
            self.adjust_watch = Some(taskbar);
        }
    }

    /// The pointer let the monitor go: the strip takes the foreground back
    /// from the taskbar, for its keys.
    fn regain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.activate && self.showing(Some(Kind::Adjust)) && !window.is_window_active() {
            crate::shell::flyout::activate(self.hwnd);
            self.focus.focus(window, cx);
        }
    }

    /// A key pressed in the strip; true when it was one of the strip's.
    pub(super) fn adjust_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(adjusted) = self.readings.adjust else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        let ask = match key {
            "escape" => AdjustAsk::Cancel,
            "enter" => AdjustAsk::Done,
            _ => {
                let shift = event.keystroke.modifiers.shift;
                let reach = adjusted.reach;
                match nudge_of(key, shift, reach.side, reach.vertical) {
                    Some(by) => AdjustAsk::By(by),
                    None => return false,
                }
            }
        };
        self.adjust(ask, window, cx);
        true
    }
}

impl Desktop {
    /// The monitor being moved changed, or stopped being moved: the strip
    /// shows over it, follows it, or goes.
    pub(in crate::frontend) fn taskbar_adjusted(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let adjusted = crate::shell::taskbar_adjusted();
        let anchor = crate::shell::taskbar_monitor_anchor();
        let (Some(adjusted), Some(anchor)) = (adjusted, anchor) else {
            self.close_tray(Some(Kind::Adjust), cx);
            return;
        };
        let readings = Readings {
            adjust: Some(adjusted),
            ..Readings::default()
        };
        let showing = self
            .tray
            .open
            .as_ref()
            .is_some_and(|open| open.flyout.read(cx).showing(Some(Kind::Adjust)));
        let mut readings = Some(readings);
        if !showing && let Some(readings) = readings.take() {
            self.show_tray(Kind::Adjust, anchor, readings, window, cx);
        }
        if let Some(Open { window, flyout }) = self.tray.open.clone() {
            let _ = window.update(cx, |_, window, cx| {
                flyout.update(cx, |flyout, cx| {
                    if let Some(readings) = readings {
                        flyout.switch(Kind::Adjust, anchor, readings, window, cx);
                        if !adjusted.held {
                            flyout.regain(window, cx);
                        }
                    }
                    if flyout.showing(Some(Kind::Adjust)) {
                        flyout.watch_adjust(adjusted.taskbar);
                    }
                })
            });
        }
    }

    /// The strip went: the monitor stops being moved, and the place it was
    /// moved to is saved for its side when kept.
    pub(in crate::frontend) fn finish_taskbar_adjust(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if keep && let Some(adjusted) = crate::shell::taskbar_adjusted().filter(|a| a.moved) {
            let reach = adjusted.reach;
            self.change_monitor(
                crate::frontend::monitors::MonitorPatch::Taskbar(
                    crate::settings::TaskbarMonitorPatch::offset(reach.side, reach.offset),
                ),
                window,
                cx,
            );
        }
        crate::shell::taskbar_adjust(TaskbarAdjust::End { keep });
    }

    /// One of the strip's controls, as if used (`taskbarAdjust`); false
    /// while the strip does not show.
    pub(in crate::frontend) fn adjust_in_strip(&mut self, ask: AdjustAsk, cx: &mut App) -> bool {
        let Some(Open { window, flyout }) = self.tray.open.clone() else {
            return false;
        };
        if !flyout.read(cx).showing(Some(Kind::Adjust)) {
            return false;
        }
        let _ = window.update(cx, |_, window, cx| {
            flyout.update(cx, |flyout, cx| flyout.adjust(ask, window, cx))
        });
        true
    }
}

/// What the monitor being moved shows of itself, for tests.
pub(in crate::frontend) fn inspect_adjusted(adjusted: Option<TaskbarAdjusted>) -> Value {
    adjusted.map_or(Value::Null, |adjusted| {
        let reach = adjusted.reach;
        json!({
            "side": match reach.side {
                TaskbarPlace::Tray => "tray",
                TaskbarPlace::Start => "start",
                TaskbarPlace::StartButton => "startButton",
            },
            "offset": reach.offset,
            "whole": reach.whole,
            "most": reach.most,
            "cut": adjusted.cut,
            "moved": adjusted.moved,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::nudge_of;
    use crate::settings::TaskbarPlace;

    #[test]
    fn arrows_along_the_taskbar_move_the_monitor_and_shift_moves_it_ten() {
        // Beside the tray, the offset counts from the right: left is farther.
        assert_eq!(nudge_of("left", false, TaskbarPlace::Tray, false), Some(1));
        assert_eq!(
            nudge_of("right", true, TaskbarPlace::Tray, false),
            Some(-10)
        );
        // At the start it counts from the left.
        assert_eq!(
            nudge_of("right", false, TaskbarPlace::Start, false),
            Some(1)
        );
        assert_eq!(
            nudge_of("left", false, TaskbarPlace::Start, false),
            Some(-1)
        );
        // Beside the start button the gap counts from its left edge: right
        // brings the monitor nearer the button, left takes it away.
        assert_eq!(
            nudge_of("right", false, TaskbarPlace::StartButton, false),
            Some(-1)
        );
        assert_eq!(
            nudge_of("left", true, TaskbarPlace::StartButton, false),
            Some(10)
        );
        assert_eq!(
            nudge_of("up", false, TaskbarPlace::StartButton, true),
            Some(1)
        );
        assert_eq!(
            nudge_of("down", true, TaskbarPlace::StartButton, true),
            Some(-10)
        );
        // Down a vertical taskbar, up and down; left and right do nothing.
        assert_eq!(nudge_of("up", false, TaskbarPlace::Tray, true), Some(1));
        assert_eq!(nudge_of("down", false, TaskbarPlace::Start, true), Some(1));
        assert_eq!(nudge_of("left", false, TaskbarPlace::Tray, true), None);
        assert_eq!(nudge_of("up", false, TaskbarPlace::Tray, false), None);
        assert_eq!(nudge_of("a", false, TaskbarPlace::Tray, false), None);
    }
}
