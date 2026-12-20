//! Asks before hiding the tray icon when only relaunching Argus can reopen
//! the window (`ModalKind::HideTray`).
use super::super::*;
use super::Modal;
use crate::settings::SettingsView;
use gpui_kit::component::dialog::Dialog;
use widgets::Tone;

/// What opens the window while the tray icon is hidden, besides starting
/// Argus again, as the settings say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::frontend) struct Reopen {
    /// The global shortcut, while it is registered.
    pub hotkey: Option<String>,
    /// A click on the taskbar monitor.
    pub taskbar: bool,
    /// A double click on the desktop monitor.
    pub desktop: bool,
}

impl Reopen {
    pub(in crate::frontend) fn of(view: &SettingsView) -> Self {
        let settings = &view.settings;
        Self {
            // As the shortcuts dialog counts it working.
            hotkey: (settings.hotkey_enabled
                && !settings.hotkey.is_empty()
                && view.hotkey_error.is_none())
            .then(|| settings.hotkey.clone()),
            taskbar: settings.taskbar_monitor.enabled,
            // As `sync_monitors` shows it: not with nothing to show.
            desktop: settings.desktop_monitor.enabled
                && !settings.desktop_monitor.metrics.is_empty(),
        }
    }

    /// Only starting Argus again shows the window once it is closed.
    pub(in crate::frontend) fn only_relaunch(&self) -> bool {
        self.hotkey.is_none() && !self.taskbar && !self.desktop
    }
}

impl Desktop {
    /// The tray's settings page note while the icon is hidden: a warning
    /// when only starting Argus again opens the window.
    pub(in crate::frontend) fn tray_hidden_note(&self) -> Option<AnyElement> {
        Reopen::of(&self.held.settings).only_relaunch().then(|| {
            self.setting_note(
                "WarningIcon",
                self.nav.palette.heat,
                label("components.tray.show.onlyRelaunch"),
            )
        })
    }

    /// Concise confirmation shown only when no shortcut or monitor is active
    /// to reopen the window (`Reopen::only_relaunch`).
    pub(super) fn hide_tray_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let confirm = modal
            .ask
            .as_ref()
            .map(|ask| ask.label.clone())
            .unwrap_or_else(|| label("components.tray.hide.confirm"));
        let tinted =
            |color: Hsla, light: f32, dark: f32| color.opacity(if p.dark { dark } else { light });
        let badge = div()
            .size(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .border_1()
            .border_color(tinted(p.heat, 0.34, 0.44))
            .bg(tinted(p.heat, 0.12, 0.18))
            .child(icon("EyeOffIcon", p.heat).size(px(20.)));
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
                ),
        );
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
                            self.btn(format!("modal-{id}-confirm"), confirm, None, Tone::Accent)
                                .min_w(px(96.))
                                .track_focus(&self.primary_focus(id, cx))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.answer(id, true, window, cx);
                                })),
                        )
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
    use super::Reopen;
    use crate::hotkey::HotkeyError;
    use crate::settings::SettingsView;

    fn view(edit: impl FnOnce(&mut SettingsView)) -> SettingsView {
        let mut view = SettingsView::default();
        edit(&mut view);
        view
    }

    #[test]
    fn the_window_still_opens_by_the_working_shortcut_and_the_monitors_shown() {
        let reopen = Reopen::of(&view(|v| {
            v.settings.taskbar_monitor.enabled = true;
            v.settings.desktop_monitor.enabled = true;
        }));
        assert!(reopen.hotkey.is_some() && reopen.taskbar);
        // A desktop monitor with nothing to show is not on the desktop.
        assert_eq!(
            reopen.desktop,
            !SettingsView::default()
                .settings
                .desktop_monitor
                .metrics
                .is_empty()
        );
        assert!(!reopen.only_relaunch());
        // A shortcut turned off, cleared or taken by another program does not count.
        for edit in [
            (|v: &mut SettingsView| v.settings.hotkey_enabled = false) as fn(&mut SettingsView),
            |v| v.settings.hotkey.clear(),
            |v| {
                v.hotkey_error = Some(HotkeyError::Taken {
                    shortcut: v.settings.hotkey.clone(),
                })
            },
        ] {
            let reopen = Reopen::of(&view(edit));
            assert!(reopen.hotkey.is_none());
            assert!(reopen.only_relaunch(), "monitors are off by default");
        }
    }
}
