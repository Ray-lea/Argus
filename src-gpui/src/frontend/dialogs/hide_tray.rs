//! Asks before the tray icon is hidden (`ModalKind::HideTray`): what goes
//! with the icon while it is hidden, and what still opens the window.
use super::super::*;
use super::Modal;
use crate::settings::{SettingsView, TrayMenu};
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

/// What the hidden icon takes with it, as the settings say: its glyph and
/// the key of its texts (`components.tray.hide.<key>.title` and `.desc`).
pub(in crate::frontend) fn lost(view: &SettingsView) -> Vec<(&'static str, &'static str)> {
    let settings = &view.settings;
    let mut lost = vec![("TrayIcon", "icon")];
    if settings.tray_card {
        lost.push(("PointerIcon", "card"));
    }
    lost.push(match settings.tray_menu {
        TrayMenu::Panel => ("DashboardIcon", "panel"),
        TrayMenu::Menu => ("MenuIcon", "menu"),
    });
    if settings.update_notify {
        lost.push(("BellIcon", "notify"));
    }
    lost
}

impl Desktop {
    /// The tray's settings page note while the icon is hidden: a warning
    /// when only starting Argus again opens the window, otherwise that the
    /// tray settings wait for the icon.
    pub(in crate::frontend) fn tray_hidden_note(&self) -> AnyElement {
        let p = self.nav.palette;
        if Reopen::of(&self.held.settings).only_relaunch() {
            self.setting_note(
                "WarningIcon",
                p.heat,
                label("components.tray.show.onlyRelaunch"),
            )
        } else {
            self.setting_note("InfoIcon", p.accent, label("components.tray.show.hidden"))
        }
    }

    /// The question before the tray icon is hidden: a badge and the title,
    /// that Argus keeps running, what is unavailable while it is hidden, and
    /// what still opens the window, a warning first when only starting Argus
    /// again does; then Hide and Cancel.
    pub(super) fn hide_tray_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let view = &self.held.settings;
        let reopen = Reopen::of(view);
        let confirm = modal
            .ask
            .as_ref()
            .map(|ask| ask.label.clone())
            .unwrap_or_else(|| label("components.tray.hide.confirm"));
        let tinted =
            |color: Hsla, light: f32, dark: f32| color.opacity(if p.dark { dark } else { light });
        let heading = |key: &str| {
            div()
                .mt(px(18.))
                .mb(px(8.))
                .text_size(theme::font(12.))
                .font_weight(theme::LABEL_WEIGHT)
                .text_color(p.muted)
                .child(label(key))
        };
        let badge = div()
            .size(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .border_1()
            .border_color(tinted(p.accent, 0.28, 0.38))
            .bg(tinted(p.accent, 0.10, 0.18))
            .child(icon("EyeOffIcon", p.accent).size(px(20.)));
        let header = div().flex().items_center().gap(px(14.)).child(badge).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(self.dialog_title(modal.title.clone()))
                .child(
                    div()
                        .text_size(theme::font(13.))
                        .text_color(p.muted)
                        .child(label("components.tray.hide.intro")),
                ),
        );
        // A list on the layer colour, one row per thing lost, divided as
        // the settings' grouped cards are.
        let lost = div()
            .flex()
            .flex_col()
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .children(
                lost(view)
                    .into_iter()
                    .enumerate()
                    .map(|(index, (glyph, key))| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .px(px(12.))
                            .py(px(9.))
                            .when(index > 0, |row| row.border_t_1().border_color(p.stroke))
                            .child(
                                div()
                                    .size(px(28.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(p.stroke)
                                    .bg(p.control_face)
                                    .child(icon(glyph, p.muted)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div().text_size(theme::font(13.)).text_color(p.ink).child(
                                            label(&format!("components.tray.hide.{key}.title")),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::font(12.))
                                            .text_color(p.muted)
                                            .child(label(&format!(
                                                "components.tray.hide.{key}.desc"
                                            ))),
                                    ),
                            )
                    }),
            );
        let chip = |content: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_h(px(30.))
                .px(px(10.))
                .py(px(4.))
                .rounded(px(15.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .text_size(theme::font(12.))
                .text_color(p.ink)
                .child(content)
        };
        let way = |glyph: &str, text: String| {
            chip(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(icon(glyph, p.muted))
                    .child(text)
                    .into_any_element(),
            )
        };
        let mut ways = Vec::new();
        if let Some(hotkey) = &reopen.hotkey {
            ways.push(chip(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("KeyboardIcon", p.muted))
                    .child(self.keycaps(&recorder::shortcut_keys(hotkey), false, 0.))
                    .into_any_element(),
            ));
        }
        if reopen.taskbar {
            ways.push(way("GaugeIcon", label("components.tray.hide.way.taskbar")));
        }
        if reopen.desktop {
            ways.push(way(
                "ComputerIcon",
                label("components.tray.hide.way.desktop"),
            ));
        }
        ways.push(way("PlayIcon", label("components.tray.hide.way.relaunch")));
        let warning = reopen.only_relaunch().then(|| {
            div()
                .mt(px(10.))
                .flex()
                .gap(px(8.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(6.))
                .border_1()
                .border_color(tinted(p.heat, 0.40, 0.45))
                .bg(tinted(p.heat, 0.10, 0.14))
                .text_size(theme::font(12.))
                .text_color(p.ink)
                .child(
                    div()
                        .flex_shrink_0()
                        .mt(px(1.))
                        .child(icon("WarningIcon", p.heat)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(label("components.tray.show.onlyRelaunch")),
                )
        });
        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .child(header)
                        .child(heading("components.tray.hide.lost"))
                        .child(lost)
                        .child(heading("components.tray.hide.ways"))
                        .child(div().flex().flex_wrap().gap(px(6.)).children(ways))
                        .children(warning)
                        .child(
                            div()
                                .mt(px(14.))
                                .text_size(theme::font(12.))
                                .text_color(p.faint)
                                .child(label("components.tray.hide.later")),
                        ),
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
    use super::{Reopen, lost};
    use crate::hotkey::HotkeyError;
    use crate::settings::{SettingsView, TrayMenu};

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

    #[test]
    fn what_is_lost_follows_the_tray_settings() {
        let keys = |view: &SettingsView| {
            lost(view)
                .into_iter()
                .map(|(_, key)| key)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keys(&SettingsView::default()),
            ["icon", "card", "panel", "notify"]
        );
        assert_eq!(
            keys(&view(|v| {
                v.settings.tray_card = false;
                v.settings.tray_menu = TrayMenu::Menu;
                v.settings.update_notify = false;
            })),
            ["icon", "menu"]
        );
    }
}
