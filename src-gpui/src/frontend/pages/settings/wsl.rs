//! WSL integration settings: default display/probe choices, daemon
//! installation status, and per-distribution overrides.

use argus_core::wsl::{DAEMON_INSTALL_PATH, WslDaemonState, WslDistroInfo};

use super::super::section_rail::SectionCard;
use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::backend::settings_edit::{Held, SettingsEdit};
use crate::frontend::widgets::{ButtonExt, Tone};
use crate::settings::{
    WslDistroSettings, WslProcessDisplay, WslServiceDisplay, WslServiceProbe, WslSettings,
};

const PROCESS_MODES: [WslProcessDisplay; 3] = [
    WslProcessDisplay::VmmemOnly,
    WslProcessDisplay::UnderVmmem,
    WslProcessDisplay::Standalone,
];

const SERVICE_MODES: [WslServiceDisplay; 2] =
    [WslServiceDisplay::Hidden, WslServiceDisplay::Listed];

const SERVICE_PROBES: [WslServiceProbe; 4] = [
    WslServiceProbe::Systemd,
    WslServiceProbe::SysV,
    WslServiceProbe::OpenRc,
    WslServiceProbe::Disabled,
];

fn process_mode_label(mode: WslProcessDisplay) -> String {
    match mode {
        WslProcessDisplay::VmmemOnly => label("settings.wsl.processDisplay.vmmemOnly"),
        WslProcessDisplay::UnderVmmem => label("settings.wsl.processDisplay.underVmmem"),
        WslProcessDisplay::Standalone => label("settings.wsl.processDisplay.standalone"),
    }
}

fn service_mode_label(mode: WslServiceDisplay) -> String {
    match mode {
        WslServiceDisplay::Hidden => label("settings.wsl.serviceDisplay.hidden"),
        WslServiceDisplay::Listed => label("settings.wsl.serviceDisplay.listed"),
    }
}

fn service_probe_label(probe: WslServiceProbe) -> String {
    match probe {
        WslServiceProbe::Systemd => label("settings.wsl.serviceProbe.systemd"),
        WslServiceProbe::SysV => label("settings.wsl.serviceProbe.sysv"),
        WslServiceProbe::OpenRc => label("settings.wsl.serviceProbe.openrc"),
        WslServiceProbe::Disabled => label("settings.wsl.serviceProbe.disabled"),
    }
}

fn daemon_state_pill(distro: &WslDistroInfo, busy: bool) -> (String, &'static str) {
    if busy {
        return (label("settings.wsl.daemon.busy"), "busy");
    }
    match distro.daemon {
        WslDaemonState::NotInstalled => (label("settings.wsl.daemon.notInstalled"), "off"),
        WslDaemonState::Installed => (
            match distro.daemon_version.as_deref() {
                Some(version) if !version.is_empty() => {
                    tr!("settings.wsl.daemon.installedVersion", version = version)
                }
                _ => label("settings.wsl.daemon.installed"),
            },
            "ok",
        ),
        WslDaemonState::Outdated => (label("settings.wsl.daemon.outdated"), "warn"),
        WslDaemonState::Unavailable => (label("settings.wsl.daemon.unavailable"), "off"),
    }
}

/// The busy marker a daemon install or removal sets on its distribution's row.
fn daemon_busy_key(distro: &str) -> String {
    format!("wslDaemon:{distro}")
}

impl Desktop {
    /// Clears the busy marker of the distribution a finished daemon install or
    /// removal named, leaving other distributions' operations marked.
    pub(in crate::frontend) fn end_wsl_daemon_busy(&mut self, command: &str, meta: &RequestMeta) {
        if matches!(command, "install_wsl_daemon" | "uninstall_wsl_daemon")
            && let Some(distro) = meta.target_name.as_deref()
        {
            self.overlay.busy.remove(&daemon_busy_key(distro));
        }
    }

    /// Saves the WSL settings with `mutate` applied. The command carries the
    /// whole group, so it is made as it is sent, from the settings the
    /// commands before it answered with: a choice made while another still
    /// waits does not put that one back.
    fn save_wsl_settings(
        &mut self,
        mutate: impl FnOnce(&mut WslSettings) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit: SettingsEdit = Box::new(move |held| {
            let mut next = held.wsl.clone();
            mutate(&mut next);
            next.prune();
            if next == held.wsl {
                return Err(Held::Same);
            }
            Ok(AppCommand::SetWslSettings { wsl: next })
        });
        self.edit_settings(edit, window, cx);
    }

    /// Starts a daemon install or removal and marks its distribution busy.
    /// Not while the status is being asked for: the request would be dropped
    /// for the answer on its way, and the mark would never be cleared.
    fn manage_wsl_daemon(
        &mut self,
        distro: &str,
        install: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.awaits(&Answer::Wsl) {
            return;
        }
        self.overlay.busy.insert(daemon_busy_key(distro));
        let distro = distro.to_owned();
        let meta = RequestMeta {
            target_name: Some(distro.clone()),
            ..RequestMeta::default()
        };
        let command = if install {
            AppCommand::InstallWslDaemon { distro }
        } else {
            AppCommand::UninstallWslDaemon { distro }
        };
        self.request(command, Some(Answer::Wsl), meta, window, cx);
    }

    pub(super) fn wsl_cards(&self, cards: &mut Vec<SectionCard>, cx: &mut Context<Self>) {
        let wsl = &self.held.settings.wsl;

        let process_labels: Vec<String> =
            PROCESS_MODES.into_iter().map(process_mode_label).collect();
        let process_selected = PROCESS_MODES
            .iter()
            .position(|mode| *mode == wsl.process_display);
        let process_select = self.select(
            "wsl-process-display",
            label("settings.wsl.processDisplay.title"),
            process_labels.clone(),
            process_selected,
            false,
            move |this, index, window, cx| {
                let mode = PROCESS_MODES[index];
                this.save_wsl_settings(move |s| s.process_display = mode, window, cx);
            },
            cx,
        );
        let process_title = label("settings.wsl.processDisplay.title");
        let process_desc = label("settings.wsl.processDisplay.desc");
        let mut process_terms = vec![
            process_title.clone(),
            process_desc.clone(),
            "WSL".to_owned(),
            "vmmemWSL".to_owned(),
        ];
        process_terms.extend(process_labels);
        cards.push(SectionCard::new(
            self.setting(
                "wslProcessDisplay",
                self.glyph("ProcessesIcon"),
                process_title,
                Some(process_desc.into_any_element()),
                None,
                vec![process_select],
            ),
            process_terms,
        ));

        let service_labels: Vec<String> =
            SERVICE_MODES.into_iter().map(service_mode_label).collect();
        let service_selected = SERVICE_MODES
            .iter()
            .position(|mode| *mode == wsl.service_display);
        let service_select = self.select(
            "wsl-service-display",
            label("settings.wsl.serviceDisplay.title"),
            service_labels.clone(),
            service_selected,
            false,
            move |this, index, window, cx| {
                let mode = SERVICE_MODES[index];
                this.save_wsl_settings(move |s| s.service_display = mode, window, cx);
            },
            cx,
        );
        let service_title = label("settings.wsl.serviceDisplay.title");
        let service_desc = label("settings.wsl.serviceDisplay.desc");
        let mut service_terms = vec![
            service_title.clone(),
            service_desc.clone(),
            "WSL".to_owned(),
        ];
        service_terms.extend(service_labels);
        cards.push(SectionCard::new(
            self.setting(
                "wslServiceDisplay",
                self.glyph("ServicesIcon"),
                service_title,
                Some(service_desc.into_any_element()),
                None,
                vec![service_select],
            ),
            service_terms,
        ));

        let probe_labels: Vec<String> = SERVICE_PROBES
            .into_iter()
            .map(service_probe_label)
            .collect();
        let probe_selected = SERVICE_PROBES
            .iter()
            .position(|probe| *probe == wsl.service_probe);
        let probe_select = self.select(
            "wsl-service-probe",
            label("settings.wsl.serviceProbe.title"),
            probe_labels.clone(),
            probe_selected,
            false,
            move |this, index, window, cx| {
                let probe = SERVICE_PROBES[index];
                this.save_wsl_settings(move |s| s.service_probe = probe, window, cx);
            },
            cx,
        );
        let probe_title = label("settings.wsl.serviceProbe.title");
        let probe_desc = label("settings.wsl.serviceProbe.desc");
        let mut probe_terms = vec![
            probe_title.clone(),
            probe_desc.clone(),
            "WSL".to_owned(),
            "systemd".to_owned(),
            "sysv".to_owned(),
            "openrc".to_owned(),
        ];
        probe_terms.extend(probe_labels);
        cards.push(SectionCard::new(
            self.setting(
                "wslServiceProbe",
                self.glyph("SearchIcon"),
                probe_title,
                Some(probe_desc.into_any_element()),
                None,
                vec![probe_select],
            ),
            probe_terms,
        ));

        cards.push(self.wsl_distros_card(cx));
    }

    fn wsl_distros_card(&self, cx: &mut Context<Self>) -> SectionCard {
        let p = self.nav.palette;
        let refresh = self
            .btn(
                "wsl-refresh",
                label("settings.refreshStatus"),
                Some("RefreshIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.held.forget(&Answer::Wsl);
                this.request(
                    AppCommand::WslStatus,
                    Some(Answer::Wsl),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }));

        let mut terms = vec![
            label("settings.wsl.distros.title"),
            label("settings.wsl.distros.desc"),
            label("settings.wsl.daemon.install"),
            "WSL".to_owned(),
        ];

        let body = if !self.held.wsl.came() {
            div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label("settings.wsl.distros.checking"))
                .into_any_element()
        } else {
            let status = self.held.wsl.get();
            let distros = status.map(|s| s.distros.as_slice()).unwrap_or(&[]);
            if distros.is_empty() {
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("settings.wsl.distros.empty"))
                    .into_any_element()
            } else {
                let mut rows = Vec::with_capacity(distros.len());
                for distro in distros {
                    terms.push(distro.name.clone());
                    rows.push(self.wsl_distro_row(distro, cx));
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .when(status.is_some_and(|s| s.elevated), |d| {
                        d.child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(label("settings.wsl.error.elevated")),
                        )
                    })
                    .children(rows)
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.faint)
                            .child(tr!(
                                "settings.wsl.daemon.installPath",
                                path = DAEMON_INSTALL_PATH
                            )),
                    )
                    .into_any_element()
            }
        };

        SectionCard::new(
            self.setting_card(
                "wslDistros",
                self.glyph("RunTaskIcon"),
                label("settings.wsl.distros.title"),
                Some(label("settings.wsl.distros.desc").into_any_element()),
                None,
                vec![refresh.into_any_element()],
                Some(body),
            ),
            terms,
        )
    }

    fn wsl_distro_row(&self, distro: &WslDistroInfo, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let busy = self.overlay.busy.contains(&daemon_busy_key(&distro.name));
        // A status request or another distribution's operation is in flight,
        // or an elevated Argus has no standard rights to start anything
        // inside a distribution with.
        let held_back =
            self.awaits(&Answer::Wsl) || self.held.wsl.get().is_some_and(|status| status.elevated);
        let (state_text, tone) = daemon_state_pill(distro, busy);
        let is_wsl2 = distro.version >= 2;

        let install_label = match distro.daemon {
            WslDaemonState::Outdated => label("settings.wsl.daemon.update"),
            WslDaemonState::Installed => label("settings.wsl.daemon.reinstall"),
            WslDaemonState::NotInstalled | WslDaemonState::Unavailable => {
                label("settings.wsl.daemon.install")
            }
        };
        let distro_for_install = distro.name.clone();
        let install_btn = self
            .btn(
                format!("wsl-install-{}", distro.name),
                install_label,
                Some("DownloadIcon"),
                if distro.daemon == WslDaemonState::NotInstalled && is_wsl2 {
                    Tone::Accent
                } else {
                    Tone::Plain
                },
            )
            .inert(!is_wsl2 || busy || held_back)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.manage_wsl_daemon(&distro_for_install, true, window, cx);
            }));

        let can_uninstall = is_wsl2
            && matches!(
                distro.daemon,
                WslDaemonState::Installed | WslDaemonState::Outdated
            );
        let distro_for_uninstall = distro.name.clone();
        let uninstall_btn = self
            .btn(
                format!("wsl-uninstall-{}", distro.name),
                label("settings.wsl.daemon.uninstall"),
                Some("TrashIcon"),
                Tone::Plain,
            )
            .inert(!can_uninstall || busy || held_back)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.manage_wsl_daemon(&distro_for_uninstall, false, window, cx);
            }));

        let version_badge = div()
            .px(px(6.))
            .py(px(1.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .text_size(theme::font(11.))
            .text_color(p.muted)
            .child(format!("WSL {}", distro.version));

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(theme::font(13.))
                            .text_color(p.ink)
                            .child(distro.name.clone()),
                    )
                    .child(version_badge)
                    .when(distro.default, |d| {
                        d.child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(p.accent.opacity(0.14))
                                .text_size(theme::font(11.))
                                .text_color(p.accent)
                                .child(label("settings.wsl.distros.default")),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(self.state_pill(state_text, tone))
                    .when(is_wsl2, |d| d.child(install_btn))
                    .when(can_uninstall, |d| d.child(uninstall_btn)),
            );

        let overrides = self
            .held
            .settings
            .wsl
            .distros
            .get(&distro.name)
            .cloned()
            .unwrap_or_default();

        let controls = if !is_wsl2 {
            div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label("settings.wsl.distros.wsl1Note"))
                .into_any_element()
        } else {
            let inherit = label("settings.wsl.inherit");

            let mut proc_options = vec![inherit.clone()];
            proc_options.extend(PROCESS_MODES.into_iter().map(process_mode_label));
            let proc_selected = Some(match overrides.process_display {
                None => 0,
                Some(mode) => PROCESS_MODES
                    .iter()
                    .position(|m| *m == mode)
                    .map_or(0, |i| i + 1),
            });
            let name_proc = distro.name.clone();
            let proc_select = self.select(
                format!("wsl-distro-proc-{}", distro.name),
                label("settings.wsl.processDisplay.title"),
                proc_options,
                proc_selected,
                false,
                move |this, index, window, cx| {
                    let chosen = (index > 0).then(|| PROCESS_MODES[index - 1]);
                    let name = name_proc.clone();
                    this.save_wsl_settings(
                        move |s| {
                            s.distros
                                .entry(name)
                                .or_insert_with(WslDistroSettings::default)
                                .process_display = chosen;
                        },
                        window,
                        cx,
                    );
                },
                cx,
            );

            let mut svc_options = vec![inherit.clone()];
            svc_options.extend(SERVICE_MODES.into_iter().map(service_mode_label));
            let svc_selected = Some(match overrides.service_display {
                None => 0,
                Some(mode) => SERVICE_MODES
                    .iter()
                    .position(|m| *m == mode)
                    .map_or(0, |i| i + 1),
            });
            let name_svc = distro.name.clone();
            let svc_select = self.select(
                format!("wsl-distro-svc-{}", distro.name),
                label("settings.wsl.serviceDisplay.title"),
                svc_options,
                svc_selected,
                false,
                move |this, index, window, cx| {
                    let chosen = (index > 0).then(|| SERVICE_MODES[index - 1]);
                    let name = name_svc.clone();
                    this.save_wsl_settings(
                        move |s| {
                            s.distros
                                .entry(name)
                                .or_insert_with(WslDistroSettings::default)
                                .service_display = chosen;
                        },
                        window,
                        cx,
                    );
                },
                cx,
            );

            let mut probe_options = vec![inherit];
            probe_options.extend(SERVICE_PROBES.into_iter().map(service_probe_label));
            let probe_selected = Some(match overrides.service_probe {
                None => 0,
                Some(probe) => SERVICE_PROBES
                    .iter()
                    .position(|pr| *pr == probe)
                    .map_or(0, |i| i + 1),
            });
            let name_probe = distro.name.clone();
            let probe_select = self.select(
                format!("wsl-distro-probe-{}", distro.name),
                label("settings.wsl.serviceProbe.title"),
                probe_options,
                probe_selected,
                false,
                move |this, index, window, cx| {
                    let chosen = (index > 0).then(|| SERVICE_PROBES[index - 1]);
                    let name = name_probe.clone();
                    this.save_wsl_settings(
                        move |s| {
                            s.distros
                                .entry(name)
                                .or_insert_with(WslDistroSettings::default)
                                .service_probe = chosen;
                        },
                        window,
                        cx,
                    );
                },
                cx,
            );

            let row = |title: String, control: AnyElement| {
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(title),
                    )
                    .child(control)
            };

            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .pt(px(8.))
                .border_t_1()
                .border_color(p.stroke)
                .child(row(label("settings.wsl.processDisplay.title"), proc_select))
                .child(row(label("settings.wsl.serviceDisplay.title"), svc_select))
                .child(row(label("settings.wsl.serviceProbe.title"), probe_select))
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(12.))
            .py(px(10.))
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .bg(p.layer_strong)
            .child(header)
            .child(controls)
            .into_any_element()
    }
}
