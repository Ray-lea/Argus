//! Asks before closing the window exits Argus while a monitor is on screen
//! (`HostEvent::CloseQuits`, `ModalKind::CloseQuit`): keep Argus running in
//! the background, which turns that setting on, or exit all the same.
use super::super::*;
use super::{Modal, ModalKind};
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::layout::anchor_probe;
use crate::settings::ShownMonitors;
use gpui_kit::component::dialog::Dialog;
use widgets::Tone;

/// Set when "Don't ask again" went with exiting: closing the window exits
/// at once from then on, as it did before it asked.
const QUIET: &str = "notice.closeQuit";

/// The dialog's text for the monitors its arguments name (`taskbar`,
/// `desktop`); both when it names neither, as a test opening it may.
pub(super) fn body_key(args: &Value) -> &'static str {
    match (
        args["taskbar"].as_bool() == Some(true),
        args["desktop"].as_bool() == Some(true),
    ) {
        (true, false) => "components.tray.closeQuit.body.taskbar",
        (false, true) => "components.tray.closeQuit.body.desktop",
        _ => "components.tray.closeQuit.body.both",
    }
}

impl Desktop {
    /// The window was closed while that exits Argus and takes `monitors`
    /// with it: asks first, over whatever dialog is open, in the window
    /// brought back if it was minimized or hidden. Asked already, closing
    /// again changes nothing; told not to ask, Argus exits. On its way out
    /// already (`quit_when_settled`), it asks nothing: the window hidden for
    /// the exit would come back in front.
    pub(in crate::frontend) fn close_quits(
        &mut self,
        monitors: ShownMonitors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.host.exit_code().is_some() {
            return;
        }
        if self.prefs.get::<bool>(QUIET, false) {
            self.request(AppCommand::Quit, None, RequestMeta::default(), window, cx);
            return;
        }
        let shown = self.host.get_window("main").is_some_and(|main| {
            main.is_visible().unwrap_or(false) && !main.is_minimized().unwrap_or(false)
        });
        if !shown {
            crate::shell::show_main(&self.host);
        }
        let asking = self
            .overlay
            .modal
            .iter()
            .chain(&self.overlay.below)
            .any(|modal| modal.kind == ModalKind::CloseQuit);
        if !asking {
            self.open_dialog(
                "closeQuit",
                json!({"taskbar": monitors.taskbar, "desktop": monitors.desktop, "quiet": false}),
                window,
                cx,
            );
        }
    }

    /// Turns on running in the background after the window closes; the
    /// window closes once it is on (`RequestMeta::keep_running`).
    pub(super) fn keep_running(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request(
            AppCommand::SetCloseToTray { enabled: true },
            Some(Answer::Settings),
            RequestMeta {
                keep_running: true,
                ..Default::default()
            },
            window,
            cx,
        );
    }

    /// Exits, not to be asked again if the box says so.
    fn exit_anyway(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.overlay.modal.as_ref().filter(|modal| modal.id == id) else {
            return;
        };
        if modal.args["quiet"].as_bool() == Some(true) {
            self.prefs.set(QUIET, true);
        }
        self.close_overlay(window, cx);
        self.request(AppCommand::Quit, None, RequestMeta::default(), window, cx);
    }

    /// The window was closed while that exits Argus with a monitor on
    /// screen: keep it running, exit, or go back.
    pub(super) fn close_quit_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let quiet = modal.args["quiet"].as_bool() == Some(true);
        let anchored = |element: AnyElement, name: &str| {
            if self.options.test {
                div()
                    .relative()
                    .child(element)
                    .child(anchor_probe(name.to_owned(), self.nav.anchors.clone()))
                    .into_any_element()
            } else {
                element
            }
        };
        let tinted =
            |color: Hsla, light: f32, dark: f32| color.opacity(if p.dark { dark } else { light });
        // A choice, not a danger: the accent, where hiding the tray icon
        // warns in amber.
        let badge = div()
            .size(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .border_1()
            .border_color(tinted(p.accent, 0.34, 0.44))
            .bg(tinted(p.accent, 0.12, 0.18))
            .child(icon("TrayIcon", p.accent).size(px(20.)));
        let ask_again = Button::new(SharedString::from(format!("modal-{id}-quiet")))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .text_color(p.ink)
            .role(Role::CheckBox)
            .aria_toggled(if quiet { Toggled::True } else { Toggled::False })
            .child(self.check_box(quiet, false))
            .child(label("components.tray.closeQuit.dontAsk"))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(modal) = this.overlay.modal.as_mut().filter(|modal| modal.id == id) {
                    modal.args["quiet"] = json!(!quiet);
                    window.refresh();
                    cx.notify();
                }
            }));
        let header = div().flex().items_start().gap(px(14.)).child(badge).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(self.dialog_title(modal.title.clone()))
                .child(
                    div()
                        .text_size(theme::font(13.))
                        .line_height(relative(1.5))
                        .text_color(p.muted)
                        .child(modal.body.clone()),
                )
                .child(
                    div()
                        .mt(px(8.))
                        .flex()
                        .child(anchored(ask_again.into_any_element(), "close-quit-ask")),
                ),
        );
        let exit = self
            .btn(
                format!("modal-{id}-exit"),
                label("components.tray.closeQuit.quit"),
                None,
                Tone::Plain,
            )
            .min_w(px(96.))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.exit_anyway(id, window, cx);
            }));
        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .child(header),
                ),
            )
            .footer(
                self.measure(id, 1).child(
                    self.dialog_footer()
                        .child(
                            self.btn(
                                format!("modal-{id}-confirm"),
                                label("components.tray.closeQuit.keep"),
                                None,
                                Tone::Accent,
                            )
                            .min_w(px(96.))
                            .track_focus(&self.primary_focus(id, cx))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.answer(id, true, window, cx);
                                },
                            )),
                        )
                        .child(anchored(exit.into_any_element(), "close-quit-exit"))
                        .child(
                            self.btn(
                                format!("modal-{id}-cancel"),
                                label("common.cancel"),
                                None,
                                Tone::Plain,
                            )
                            .min_w(px(96.))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.answer(id, false, window, cx);
                                },
                            )),
                        ),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::body_key;
    use serde_json::json;

    #[test]
    fn the_text_names_the_monitors_that_would_close() {
        let key = |taskbar, desktop| body_key(&json!({"taskbar": taskbar, "desktop": desktop}));
        assert!(key(true, false).ends_with(".taskbar"));
        assert!(key(false, true).ends_with(".desktop"));
        assert!(key(true, true).ends_with(".both"));
        // Opened without them, as a test may: both.
        assert!(body_key(&json!({})).ends_with(".both"));
    }
}
