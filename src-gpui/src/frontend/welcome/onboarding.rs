//! First-run onboarding wizard modal and permission-fallback announcement.
use super::super::*;
use super::configuration;
use crate::hotkey::HotkeyError;
use crate::settings::{
    DesktopMonitorPatch, TaskbarMonitorPatch, Theme, TrayIcon, TrayPatch, UpdateChannel,
    UpdateRoute,
};
use crate::updater::UpdatePhase;
use argus_service::ServiceState;
use argus_service::taskmgr::TaskmgrState;
use gpui_kit::component::dialog::Dialog;
use widgets::{ButtonExt, ToastKind, Tone};

impl Desktop {
    pub(super) fn onboarding_steps(&self) -> Vec<&'static str> {
        let sensors = self.kernel_sensors_supported();
        values(&configuration()["onboardingSteps"])
            .iter()
            .filter_map(Value::as_str)
            .filter(|step| sensors || *step != "sensors")
            .collect()
    }

    pub(in crate::frontend) fn onboarding_next(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let steps = self.onboarding_steps().len();
        let step = self
            .overlay
            .modal
            .as_ref()
            .and_then(|m| m.args["step"].as_u64())
            .unwrap_or(0) as usize;
        if step + 1 >= steps {
            self.finish_onboarding(window, cx);
        } else {
            self.onboarding_go(step + 1, window, cx);
        }
    }

    /// Skip, finish or Escape: records the onboarding
    /// as done, closes it once that is saved, then applies an administrator
    /// choice it deferred. Not while that choice is being made.
    pub(in crate::frontend) fn finish_onboarding(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("administrator") || self.overlay.busy.contains("onboarding") {
            return;
        }
        if self.options.fixture.is_some() {
            self.act(FrontendAction::CloseOverlay, window, cx);
            return;
        }
        self.overlay.busy.insert("onboarding".into());
        // Not keyed to the settings cache: a settings change still under way
        // must not swallow this request.
        self.request(
            crate::app_command::AppCommand::CompleteOnboarding {
                version: configuration()["onboardingVersion"].as_u64().unwrap_or(0) as u32,
            },
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    /// The onboarding was saved as done: it closes, then a deferred
    /// administrator choice restarts Argus with those permissions.
    pub(in crate::frontend) fn onboarding_saved(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlay.welcome_checked = false;
        if !self.overlay.busy.remove("onboarding") {
            return;
        }
        if self
            .overlay
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == super::super::dialogs::ModalKind::Onboarding)
        {
            self.act(FrontendAction::CloseOverlay, window, cx);
        }
        self.request(
            crate::app_command::AppCommand::ApplyAdministratorMode,
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    /// Once the window shows after a start whose administrator relaunch fell
    /// back to standard permissions, says so with the way to the setting; not
    /// over the onboarding, the update dialog or a question.
    pub(in crate::frontend) fn announce_administrator(&mut self) -> bool {
        if self.overlay.administrator_announced {
            return false;
        }
        if !self.held.administrator.came() {
            return false;
        }
        let Some(error) = self
            .held
            .administrator
            .get()
            .filter(|status| !status.elevated)
            .and_then(|status| status.error.as_ref())
            .map(crate::errors::format_admin_error)
        else {
            // Only the status at start counts.
            self.overlay.administrator_announced = true;
            return false;
        };
        // After the start decided whether the onboarding opens.
        let decided = self.overlay.welcome_checked || self.options.test;
        let visible = self
            .host
            .get_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false));
        let blocked = self
            .overlay
            .modal
            .iter()
            .chain(&self.overlay.below)
            .any(|m| {
                matches!(
                    m.kind,
                    super::super::dialogs::ModalKind::Onboarding
                        | super::super::dialogs::ModalKind::Update
                        | super::super::dialogs::ModalKind::WhatsNew
                        | super::super::dialogs::ModalKind::Confirm
                )
            });
        if !decided || !visible || blocked {
            return false;
        }
        self.overlay.administrator_announced = true;
        self.toast_with(
            ToastKind::Error,
            error,
            15000,
            vec![(
                label("settings.administrator.title"),
                Rc::new(
                    |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                        this.locate_setting("privilege", "administrator", window, cx)
                    },
                ),
            )],
        );
        true
    }

    fn onboarding_go(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(modal) = &mut self.overlay.modal
            && modal.kind == super::super::dialogs::ModalKind::Onboarding
        {
            let from = modal.args["step"].as_u64().unwrap_or(0) as i64;
            modal.args["dir"] = json!((step as i64 - from).signum());
            modal.args["step"] = json!(step);
            let id = modal.id;
            self.focus_for(&format!("modal-{id}-primary"), cx)
                .focus(window, cx);
        }
        window.refresh();
        cx.notify();
    }

    fn onboarding_row(
        &self,
        title: String,
        hint: Option<String>,
        control: impl IntoElement,
    ) -> AnyElement {
        let p = self.nav.palette;
        // The welcome step's selectors may need their own line at large UI scales.
        let wrap = hint.is_none();
        div()
            .flex()
            .items_center()
            .gap(px(16.))
            .when(wrap, |row| row.flex_wrap().gap_y(px(8.)))
            .min_h(px(56.))
            .px(px(14.))
            .py(px(10.))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .bg(p.layer)
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(wrap, |title| title.min_w(theme::font(76.)))
                    .flex()
                    .flex_col()
                    .child(title)
                    .when_some(hint, |d, hint| {
                        d.child(
                            div()
                                .mt(px(2.))
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(hint),
                        )
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .when(wrap, |d| d.max_w_full())
                    .child(control),
            )
            .into_any_element()
    }

    fn onboarding_heading(&self, glyph: &str, step: &str) -> AnyElement {
        self.onboarding_heading_text(
            glyph,
            label(&format!("onboarding.{step}.title")),
            label(&format!("onboarding.{step}.body")),
        )
    }

    /// A step's heading (Heading): icon, title and introduction.
    fn onboarding_heading_text(&self, glyph: &str, title: String, body: String) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(
                div()
                    .size(px(44.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .bg(p.accent.opacity(0.14))
                    .child(icon(glyph, p.accent).size(px(22.))),
            )
            .child(self.dialog_title(title).mt(px(12.)).mb(px(6.)))
            .child(div().text_color(p.muted).child(body))
            .into_any_element()
    }

    fn onboarding_note(&self, text: String, warning: bool) -> AnyElement {
        let p = self.nav.palette;
        if warning {
            // `.onboarding-note.warning`: the step's line height, the icon
            // centred on however many lines the text takes.
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .flex_shrink_0()
                .text_size(theme::font(12.))
                .text_color(p.ink)
                .child(icon("WarningIcon", p.io).size(px(14.)).flex_shrink_0())
                .child(div().flex_1().min_w_0().child(text))
                .into_any_element()
        } else {
            div()
                .flex_shrink_0()
                .text_size(theme::font(12.))
                .line_height(relative(1.9))
                .text_color(p.muted)
                .child(text)
                .into_any_element()
        }
    }

    /// A step's failure as a warning note, with the link to the guide's
    /// section on resolving it under the text (past the icon and its gap).
    fn onboarding_error(&self, id: &str, error: CardError, cx: &mut Context<Self>) -> AnyElement {
        let Some(help) = error.help else {
            return self.onboarding_note(error.text, true);
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .flex_shrink_0()
            .child(self.onboarding_note(error.text, true))
            .child(
                div()
                    .pl(px(20.))
                    .text_size(theme::font(12.))
                    .child(self.help_link(id, help, cx)),
            )
            .into_any_element()
    }

    fn onboarding_list(&self, items: Vec<AnyElement>) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pl(px(6.))
            .flex_shrink_0()
            .children(items.into_iter().map(|item| {
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .mt(px(7.))
                            .size(px(5.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(p.accent),
                    )
                    .child(div().flex_1().min_w_0().child(item))
            }))
            .into_any_element()
    }

    /// The first step's note on a portable copy: what it lacks beside the
    /// installed version, and the two places to download the installer from.
    fn onboarding_portable(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let mut downloads = div().flex().flex_wrap().gap(px(8.)).mt(px(4.));
        for (id, make) in [
            (
                "website",
                (|| crate::app_command::AppCommand::OpenDownloadPage)
                    as fn() -> crate::app_command::AppCommand,
            ),
            ("github", || {
                crate::app_command::AppCommand::OpenLatestRelease
            }),
        ] {
            downloads = downloads.child(
                self.btn(
                    format!("onboarding-portable-{id}"),
                    label(&format!("onboarding.portable.{id}")),
                    Some("ExternalIcon"),
                    Tone::Plain,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.request(
                        make(),
                        None,
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    )
                })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(14.))
            .py(px(12.))
            .border_1()
            .border_color(p.accent.opacity(0.4))
            .rounded(px(6.))
            .bg(p.accent.opacity(0.08))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon("InfoIcon", p.accent).size(px(16.)).flex_shrink_0())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(label("onboarding.portable.title")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .children(["update", "shortcuts", "service"].into_iter().map(|item| {
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .pl(px(4.))
                            .child(
                                div()
                                    .mt(px(7.))
                                    .size(px(4.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(p.accent),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(p.ink)
                                    .child(label(&format!("onboarding.portable.{item}"))),
                            )
                    }))
                    .child(label("onboarding.portable.advice")),
            )
            .child(downloads)
            .into_any_element()
    }

    /// A step's state line: a spinner while busy, a check when done.
    fn onboarding_state(&self, text: String, busy: bool, done: bool, hint: String) -> Div {
        let p = self.nav.palette;
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(busy, |d| d.child(self.spinner(14., p.accent)))
                    .when(done && !busy, |d| {
                        d.child(icon("CheckIcon", p.accent).size(px(14.)))
                    })
                    .child(div().flex_1().min_w_0().child(text)),
            )
            .child(
                div()
                    .mt(px(2.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(hint),
            )
    }

    fn state_row(&self, state: Div, control: Option<AnyElement>) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .items_center()
            .gap(px(16.))
            .min_h(px(56.))
            .px(px(14.))
            .py(px(10.))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .bg(p.layer)
            .flex_shrink_0()
            .child(state)
            .children(control)
            .into_any_element()
    }

    pub(in crate::frontend) fn onboarding_dialog(
        &self,
        dialog: Dialog,
        modal: &dialogs::Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let step = modal.args["step"].as_u64().unwrap_or(0) as usize;
        let dir = modal.args["dir"].as_i64().unwrap_or(0) as f32;
        let steps = self.onboarding_steps();
        let section = steps.get(step).copied().unwrap_or("tips");
        let last = step + 1 >= steps.len();
        let settings = &self.held.settings;
        let mut body = div().flex().flex_col().gap(px(12.));
        match section {
            "welcome" => {
                let portable = self.portable().then(|| self.onboarding_portable(cx));
                // The hundred dots form the A, then chart the recent CPU loads.
                // A portable copy's note takes its room from the mark, which
                // moves beside the title, so that the step still shows whole
                // in the languages with long texts.
                let mark = if portable.is_some() { 40. } else { 72. };
                let hundred = hundred::hundred("onboarding-hundred", mark, self, window, cx);
                let title = self
                    .dialog_title(label("onboarding.welcome.title"))
                    .text_size(theme::font(24.));
                let header = if portable.is_some() {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(12.))
                        .child(hundred)
                        .child(title)
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .justify_center()
                                .pt(px(8.))
                                .pb(px(4.))
                                .child(hundred),
                        )
                        .child(title.flex().justify_center())
                        .into_any_element()
                };
                let theme = settings.theme;
                let themes = self.padded_segments(
                    "onboarding-theme",
                    [
                        ("system", Theme::System),
                        ("light", Theme::Light),
                        ("dark", Theme::Dark),
                        ("shadcn", Theme::Shadcn),
                    ]
                    .into_iter()
                    .map(|(name, value)| {
                        (
                            label(&format!("settings.theme.{name}")),
                            None,
                            FrontendAction::Invoke(crate::app_command::UiCommand::SetTheme {
                                theme: value,
                            }),
                            theme == value,
                        )
                    })
                    .collect(),
                    if window.viewport_size().width < px(540.) {
                        5.
                    } else {
                        10.
                    },
                    cx,
                );
                body = body
                    .child(header)
                    .child(
                        div()
                            .text_color(p.muted)
                            .child(label("onboarding.welcome.body")),
                    )
                    .child(
                        self.onboarding_row(
                            label("onboarding.welcome.language"),
                            None,
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(icon("GlobeIcon", p.muted))
                                .child(self.language_select("onboarding-language", cx)),
                        ),
                    )
                    .child(
                        self.onboarding_row(
                            label("settings.theme.title"),
                            None,
                            div()
                                .id("onboarding-theme-scroll")
                                .max_w_full()
                                .overflow_x_scroll()
                                .flex()
                                .child(themes),
                        ),
                    )
                    .children(portable);
            }
            "display" => {
                let positions = [("side", "NavSideIcon"), ("top", "NavTopIcon")];
                let nav = self.segments(
                    "onboarding-nav",
                    positions
                        .into_iter()
                        .map(|(value, glyph)| {
                            (
                                label(&format!("settings.navigation.{value}")),
                                Some(glyph),
                                FrontendAction::Preference("navPosition".into(), json!(value)),
                                (value == "top") == self.nav.nav_top,
                            )
                        })
                        .collect(),
                    cx,
                );
                let intervals = [500u64, 1000, 2000, 5000];
                let current = self.interval;
                body = body
                    .child(self.onboarding_heading("ThemeIcon", "display"))
                    .child(self.onboarding_row(
                        label("onboarding.display.nav"),
                        Some(label("onboarding.display.navHint")),
                        nav,
                    ))
                    .child(self.onboarding_row(
                        label("onboarding.display.motion"),
                        Some(label("onboarding.display.motionHint")),
                        self.motion_toggle("onboarding-motion", window, cx),
                    ))
                    .child(self.onboarding_row(
                        label("onboarding.display.chart"),
                        Some(label("onboarding.display.chartHint")),
                        self.chart_select("onboarding-chart", window, cx),
                    ))
                    .child(
                        self.onboarding_row(
                            label("onboarding.display.interval"),
                            Some(label("onboarding.display.intervalHint")),
                            self.select(
                                "onboarding-interval",
                                label("onboarding.display.interval"),
                                intervals
                                    .iter()
                                    .map(|ms| {
                                        tr!(
                                            "shell.interval.option",
                                            seconds = crate::regional::seconds(*ms)
                                        )
                                    })
                                    .collect(),
                                intervals.iter().position(|ms| *ms == current),
                                false,
                                move |this, index, window, cx| {
                                    this.act(FrontendAction::Interval(intervals[index]), window, cx)
                                },
                                cx,
                            ),
                        ),
                    );
            }
            "background" => {
                let problem = settings.hotkey_error.as_ref().map(|error| match error {
                    HotkeyError::Taken { shortcut } => tr!(
                        "onboarding.background.hotkeyTaken",
                        shortcut = recorder::shortcut_text(shortcut)
                    ),
                    HotkeyError::SaveFailed => recorder::hotkey_error_text(error),
                    HotkeyError::Invalid { .. } | HotkeyError::Failed { .. } => tr!(
                        "onboarding.background.hotkeyProblem",
                        problem = recorder::hotkey_error_text(error)
                    ),
                });
                let keys = recorder::shortcut_keys(&settings.hotkey);
                body = body
                    .child(self.onboarding_heading("TrayIcon", "background"))
                    .child(self.onboarding_row(
                        label("onboarding.background.autostart"),
                        Some(label("onboarding.background.autostartHint")),
                        self.setting_toggle(
                            "onboarding-autostart",
                            "onboarding.background.autostart",
                            settings.autostart,
                            |enabled| crate::app_command::AppCommand::SetAutostart { enabled },
                            window,
                            cx,
                        ),
                    ))
                    .child(self.onboarding_row(
                        label("onboarding.background.closeToTray"),
                        Some(label("onboarding.background.closeToTrayHint")),
                        self.setting_toggle(
                            "onboarding-tray",
                            "onboarding.background.closeToTray",
                            settings.close_to_tray,
                            |enabled| crate::app_command::AppCommand::SetCloseToTray { enabled },
                            window,
                            cx,
                        ),
                    ))
                    .child(match problem {
                        Some(problem) => self.onboarding_note(problem, true),
                        None if settings.hotkey_enabled && !keys.is_empty() => div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(self.rich(
                                tr!("onboarding.background.hotkey", hotkey = "\u{1}"),
                                vec![('\u{1}', self.keycaps(&keys, false, 0.))],
                            ))
                            .into_any_element(),
                        None => {
                            self.onboarding_note(label("onboarding.background.hotkeyOff"), false)
                        }
                    });
            }
            "components" => {
                let looks = [
                    ("logo", TrayIcon::Logo),
                    ("load", TrayIcon::Load),
                    ("share", TrayIcon::Share),
                    ("number", TrayIcon::Number),
                    ("runner", TrayIcon::Runner),
                ];
                let tray = self.select(
                    "onboarding-trayIcon",
                    label("components.tray.icon.title"),
                    looks
                        .iter()
                        .map(|(name, _)| label(&format!("components.tray.icon.{name}")))
                        .collect(),
                    looks
                        .iter()
                        .position(|(_, look)| *look == settings.tray_icon),
                    false,
                    move |this, index, window, cx| {
                        this.request(
                            crate::app_command::AppCommand::SetTray(TrayPatch {
                                icon: Some(looks[index].1),
                                ..TrayPatch::default()
                            }),
                            Some(Answer::Settings),
                            crate::app_command::RequestMeta::default(),
                            window,
                            cx,
                        )
                    },
                    cx,
                );
                body = body
                    .child(self.onboarding_heading("ComponentsIcon", "components"))
                    .child(self.onboarding_row(
                        label("components.tray.icon.title"),
                        Some(label("onboarding.components.trayHint")),
                        tray,
                    ))
                    .child(self.onboarding_row(
                        label("components.taskbar.title"),
                        Some(label("onboarding.components.taskbarHint")),
                        self.setting_toggle(
                            "onboarding-taskbarMonitor",
                            "components.taskbar.title",
                            settings.taskbar_monitor.enabled,
                            |enabled| {
                                crate::app_command::AppCommand::SetTaskbarMonitor(
                                    TaskbarMonitorPatch {
                                        enabled: Some(enabled),
                                        ..Default::default()
                                    },
                                )
                            },
                            window,
                            cx,
                        ),
                    ))
                    .child(self.onboarding_row(
                        label("components.desktop.title"),
                        Some(label("onboarding.components.desktopHint")),
                        self.setting_toggle(
                            "onboarding-desktopMonitor",
                            "components.desktop.title",
                            settings.desktop_monitor.enabled,
                            |enabled| {
                                crate::app_command::AppCommand::SetDesktopMonitor(
                                    DesktopMonitorPatch {
                                        enabled: Some(enabled),
                                        ..Default::default()
                                    },
                                )
                            },
                            window,
                            cx,
                        ),
                    ))
                    .child(self.onboarding_note(label("onboarding.components.more"), false));
            }
            "update" => {
                let channel = settings.update_channel;
                let routes = [UpdateRoute::Auto, UpdateRoute::Direct, UpdateRoute::Proxy];
                let route = settings.update_route;
                let disabled = self
                    .held
                    .updates
                    .get()
                    .filter(|status| status.state == UpdatePhase::Disabled);
                body = body
                    .child(self.onboarding_heading("UpdateIcon", "update"))
                    .child(self.onboarding_row(
                        label("onboarding.update.check"),
                        Some(label("onboarding.update.checkHint")),
                        self.toggle(
                            "onboarding-check",
                            label("onboarding.update.check"),
                            settings.update_check,
                            false,
                            |this, on, window, cx| {
                                this.preference("updateCheck", json!(on), window, cx)
                            },
                            window,
                            cx,
                        ),
                    ))
                    .child(self.onboarding_row(
                        label("settings.update.notify.title"),
                        Some(label("onboarding.update.notifyHint")),
                        self.setting_toggle(
                            "onboarding-updateNotify",
                            "settings.update.notify.title",
                            settings.update_notify,
                            |enabled| crate::app_command::AppCommand::SetUpdateNotify { enabled },
                            window,
                            cx,
                        ),
                    ))
                    .child(
                        self.onboarding_row(
                            label("onboarding.update.channel"),
                            (channel == UpdateChannel::Beta)
                                .then(|| label("onboarding.update.betaHint")),
                            self.segments(
                                "onboarding-channel",
                                [UpdateChannel::Stable, UpdateChannel::Beta]
                                    .into_iter()
                                    .map(|value| {
                                        (
                                            label(match value {
                                                UpdateChannel::Stable => "onboarding.update.stable",
                                                UpdateChannel::Beta => "onboarding.update.beta",
                                            }),
                                            None,
                                            FrontendAction::Preference(
                                                "updateChannel".into(),
                                                json!(value),
                                            ),
                                            channel == value,
                                        )
                                    })
                                    .collect(),
                                cx,
                            ),
                        ),
                    )
                    .child(self.onboarding_row(
                        label("onboarding.update.route"),
                        None,
                        self.select(
                            "onboarding-route",
                            label("onboarding.update.route"),
                            vec![
                                label("onboarding.update.routeAuto"),
                                label("onboarding.update.routeDirect"),
                                label("onboarding.update.routeProxy"),
                            ],
                            routes.iter().position(|r| *r == route),
                            false,
                            move |this, index, window, cx| {
                                this.preference("updateRoute", json!(routes[index]), window, cx)
                            },
                            cx,
                        ),
                    ))
                    .child(self.onboarding_note(label("onboarding.update.proxyNotice"), false))
                    .when_some(disabled, |d, status| {
                        d.child(
                            self.onboarding_note(
                                status
                                    .error
                                    .clone()
                                    .unwrap_or_else(|| label("onboarding.update.unavailable")),
                                false,
                            ),
                        )
                    });
            }
            "administrator" => {
                body = body
                    .child(self.onboarding_heading_text(
                        "ShieldIcon",
                        label("settings.administrator.title"),
                        label("onboarding.administrator"),
                    ))
                    .child(
                        div()
                            .flex_shrink_0()
                            .child(self.administrator_card(true, window, cx).element),
                    );
            }
            "privilege" => {
                // Nothing once the status could not be read: the state is
                // then unknown, and nothing is offered.
                let status = self.held.privilege.get();
                let busy = self.overlay.busy.contains("privilege");
                let checking = !self.held.privilege.came();
                let connected = status.is_some_and(widgets::service_connected);
                let action = status.and_then(|status| match status.state {
                    ServiceState::NotInstalled => Some("install"),
                    ServiceState::Stopped if status.authorized => Some("start"),
                    ServiceState::Stopped
                    | ServiceState::Running
                    | ServiceState::StartPending
                    | ServiceState::StopPending
                    | ServiceState::Broken
                    | ServiceState::DeletePending
                    | ServiceState::Unavailable => None,
                });
                let state = if busy {
                    label("settings.privilege.state.busy")
                } else if checking {
                    label("settings.privilege.state.checking")
                } else {
                    widgets::service_state(status)
                };
                let sensors_supported = self.kernel_sensors_supported();
                let hint = if connected && sensors_supported {
                    label("onboarding.privilege.replace")
                } else if action.is_some() || busy {
                    label("onboarding.privilege.later")
                } else {
                    label("onboarding.privilege.manage")
                };
                let control = action.map(|action| {
                    let typed_action = if action == "install" {
                        argus_service::ManageServiceAction::Install
                    } else {
                        argus_service::ManageServiceAction::Start
                    };
                    self.btn(
                        format!("onboarding-service-{action}"),
                        label(if action == "install" {
                            "settings.privilege.install.action"
                        } else {
                            "settings.privilege.start"
                        }),
                        None,
                        Tone::Plain,
                    )
                    .inert(busy || checking)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.service_action(typed_action, window, cx)
                    }))
                    .into_any_element()
                });
                // Run as administrator, the introduction opens with what the
                // service still adds instead of the standard user's limits, so
                // the step needs no note of its own and still fits.
                let intro = if self.held.info.elevated {
                    "onboarding.privilege.bodyElevated"
                } else {
                    "onboarding.privilege.body"
                };
                body = body
                    .child(self.onboarding_heading_text(
                        "ShieldIcon",
                        label("onboarding.privilege.title"),
                        label(intro),
                    ))
                    .child(
                        self.onboarding_list(
                            ["end", "tune", "inspect", "control", "sensors"]
                                .into_iter()
                                .filter(|f| sensors_supported || *f != "sensors")
                                .map(|f| {
                                    label(&format!("onboarding.privilege.features.{f}"))
                                        .into_any_element()
                                })
                                .collect(),
                        ),
                    )
                    .child(self.onboarding_note(label("onboarding.privilege.risk"), true))
                    .child(
                        self.state_row(
                            self.onboarding_state(state, busy, connected, hint),
                            control,
                        ),
                    )
                    .when_some(self.overlay.errors.get("privilege").cloned(), |d, error| {
                        d.child(self.onboarding_error("onboarding-privilege", error, cx))
                    });
            }
            "sensors" => {
                let ready = self
                    .held
                    .privilege
                    .get()
                    .is_some_and(widgets::service_connected);
                let enabled = settings.kernel_sensors;
                let busy = self.overlay.busy.contains("sensors");
                let checking =
                    !self.held.privilege.came() || self.overlay.busy.contains("privilege");
                let state = if busy {
                    label("settings.sensors.preparing")
                } else if checking {
                    label("onboarding.sensors.checking")
                } else if enabled {
                    label("onboarding.sensors.enabled")
                } else {
                    label("onboarding.sensors.disabled")
                };
                let hint = if !ready {
                    label("onboarding.sensors.needsService")
                } else if enabled {
                    label("onboarding.sensors.manage")
                } else {
                    label("onboarding.sensors.later")
                };
                let privilege_step = steps.iter().position(|s| *s == "privilege").unwrap_or(0);
                let control = if !ready {
                    Some(
                        self.btn(
                            "onboarding-configure",
                            label("onboarding.sensors.configureService"),
                            None,
                            Tone::Plain,
                        )
                        .inert(busy || checking)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.onboarding_go(privilege_step, window, cx)
                        }))
                        .into_any_element(),
                    )
                } else if !enabled {
                    Some(
                        self.btn(
                            "onboarding-sensors",
                            label("onboarding.sensors.enable"),
                            None,
                            Tone::Plain,
                        )
                        .inert(busy || checking)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.set_sensors(true, window, cx)),
                        )
                        .into_any_element(),
                    )
                } else {
                    None
                };
                body = body
                    .child(self.onboarding_heading("BoltIcon", "sensors"))
                    .child(self.onboarding_note(label("onboarding.sensors.install"), false))
                    .child(
                        self.state_row(self.onboarding_state(state, busy, enabled, hint), control),
                    )
                    .when_some(self.overlay.errors.get("sensors").cloned(), |d, error| {
                        d.child(self.onboarding_error("onboarding-sensors", error, cx))
                    });
            }
            "taskManager" => {
                let ready = self
                    .held
                    .privilege
                    .get()
                    .is_some_and(widgets::service_connected);
                let status = self.held.taskmgr.get();
                let busy = self.overlay.busy.contains("taskmgr");
                let checking = !self.held.taskmgr.came() || !self.held.privilege.came();
                let enabled = status.is_some_and(|status| status.state == TaskmgrState::Enabled);
                let revoked = status.is_some_and(|status| status.state == TaskmgrState::Revoked);
                let can_enable = status.is_some_and(|status| status.can_enable);
                let state = if busy {
                    label("settings.taskManager.busy")
                } else if checking {
                    label("settings.taskManager.checking")
                } else if !ready {
                    label("settings.privilege.state.notInstalled")
                } else {
                    match status {
                        Some(status) => {
                            label(&format!("settings.taskManager.state.{}", status.state))
                        }
                        None => label("settings.taskManager.unknown"),
                    }
                };
                let detail =
                    status.map(|status| crate::errors::format_taskmgr_detail(&status.detail));
                let hint = if !ready {
                    label("onboarding.taskManager.needsService")
                } else if enabled || revoked {
                    detail.clone().unwrap_or_default()
                } else if can_enable || busy {
                    label("onboarding.taskManager.later")
                } else {
                    detail.unwrap_or_else(|| label("settings.taskManager.retry"))
                };
                let control = (ready && can_enable).then(|| {
                    self.btn(
                        "onboarding-taskmgr",
                        label("settings.taskManager.enable"),
                        None,
                        Tone::Plain,
                    )
                    .inert(busy || checking)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.task_manager_action(
                            argus_service::taskmgr::ManageTaskmgrAction::Enable,
                            window,
                            cx,
                        )
                    }))
                    .into_any_element()
                });
                body = body
                    .child(self.onboarding_heading("KeyboardIcon", "taskManager"))
                    .child(self.onboarding_note(label("onboarding.taskManager.scope"), false))
                    .child(self.onboarding_note(label("onboarding.taskManager.undo"), false))
                    .child(
                        self.state_row(self.onboarding_state(state, busy, enabled, hint), control),
                    )
                    .when_some(self.overlay.errors.get("taskmgr").cloned(), |d, error| {
                        d.child(self.onboarding_error("onboarding-taskManager", error, cx))
                    });
            }
            _ => {
                // Ctrl+1 to Ctrl+N, one digit per page.
                let ctrl_digits = physical(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(self.keycaps(&["Ctrl".into(), "1".into()], false, 0.))
                        .child("–")
                        .child(self.keycaps(&[Page::ALL.len().to_string()], false, 0.)),
                )
                .into_any_element();
                let keys = |keys: [&str; 2]| self.keycaps(&keys.map(String::from), false, 0.);
                body = body
                    .child(self.onboarding_heading("SparkleIcon", "tips"))
                    .child(self.onboarding_list(vec![
                        self.rich(
                            tr!(
                                "onboarding.tips.pages",
                                keys = "\u{1}",
                                cycle = "\u{2}",
                                search = "\u{3}"
                            ),
                            vec![
                                ('\u{1}', ctrl_digits),
                                ('\u{2}', keys(["Ctrl", "Tab"])),
                                ('\u{3}', keys(["Ctrl", "F"])),
                            ],
                        ),
                        label("onboarding.tips.menu").into_any_element(),
                        label("onboarding.tips.pick").into_any_element(),
                        label("onboarding.tips.drop").into_any_element(),
                        label("onboarding.tips.history").into_any_element(),
                        label("onboarding.tips.ai").into_any_element(),
                    ]))
                    .child(self.onboarding_note(label("onboarding.tips.reopen"), false));
            }
        }
        let height = px(540.)
            .min(window.viewport_size().height - px(140.))
            .max(px(200.));
        let reduce = cx.reduce_motion();
        let scroll = scrollbar::fresh_handle("onboarding-step", (id << 8) | step as u64);
        let content = div()
            .id(("onboarding-step", id))
            .track_scroll(&scroll)
            .h(height)
            .overflow_y_scroll()
            .pt(px(28.))
            .pl(px(32.))
            // The gutter is kept (`scrollbar-gutter: stable`).
            .pr(px(32. + scrollbar::SIZE))
            .pb(px(20.))
            .child(
                body.with_animation(
                    ("onboarding-slide", step),
                    Animation::new(Duration::from_millis(if reduce || dir == 0. {
                        1
                    } else {
                        250
                    }))
                    .with_easing(theme::ease_out),
                    move |body, delta| {
                        body.relative()
                            .left(px(dir * 24. * (1. - delta)))
                            .opacity(if dir == 0. { 1. } else { delta })
                    },
                ),
            )
            .child(scrollbar::scrollbar(
                "onboarding-scrollbar",
                &scroll,
                p.dark,
            ));
        let dots = div()
            .flex()
            .gap(px(6.))
            .mr_auto()
            .children((0..steps.len()).map(|index| {
                let width = gpui_kit::base::motion::transition(
                    format!("onboarding-dot-{index}"),
                    if index == step { 18f32 } else { 6. },
                    theme::fluent(167, theme::ease_move),
                    window,
                    cx,
                );
                div()
                    .w(px(width))
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(if index == step {
                        p.accent
                    } else {
                        p.stroke_strong
                    })
            }));
        // On one line with the dots where the dialog has room; in a narrower
        // window what does not fit goes on to the next line rather than past
        // the dialog's edge: buttons that fit side by side stay on one line,
        // and wrap again where even they have no room.
        dialog.child(self.dialog_body(id).child(content)).footer(
            self.measure(id, 1).child(
                self.dialog_footer()
                    .flex_wrap()
                    .child(dots)
                    .when(!last, |d| {
                        d.child(
                            self.btn(
                                format!("modal-{id}-skip"),
                                label("onboarding.skip"),
                                None,
                                Tone::Ghost,
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.finish_onboarding(window, cx)
                                }),
                            ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_end()
                            .gap(px(8.))
                            .when(step > 0, |d| {
                                d.child(
                                    self.btn(
                                        format!("modal-{id}-back"),
                                        label("onboarding.back"),
                                        None,
                                        Tone::Plain,
                                    )
                                    .min_w(px(96.))
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.onboarding_go(step - 1, window, cx)
                                        },
                                    )),
                                )
                            })
                            .child(
                                self.btn(
                                    format!("modal-{id}-next"),
                                    label(if last {
                                        "onboarding.finish"
                                    } else {
                                        "onboarding.next"
                                    }),
                                    None,
                                    Tone::Accent,
                                )
                                .min_w(px(96.))
                                .track_focus(&self.focus_for(&format!("modal-{id}-primary"), cx))
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.onboarding_next(window, cx),
                                )),
                            ),
                    ),
            ),
        )
    }
}
