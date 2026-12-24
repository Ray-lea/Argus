//! Updates: the state of the offered release and what can be done with it,
//! the check schedule, channel, route and proxy, and the version and kind of
//! this build, which the About page and the tray show as well.
use super::super::section_rail::SectionCard;
use super::*;
use crate::frontend::backend::settings_edit::{UpdateChange, typed_proxy, update_settings};
use crate::frontend::widgets::{ButtonExt, Tone};
use crate::settings::{UpdateChannel, UpdateRoute};
use crate::updater::UpdatePhase;

/// The channels on offer, each with the text that names it.
const CHANNELS: [(UpdateChannel, &str); 2] = [
    (UpdateChannel::Stable, "settings.update.channel.stable"),
    (UpdateChannel::Beta, "settings.update.channel.beta"),
];

/// The routes on offer, each with the text that names it.
const ROUTES: [(UpdateRoute, &str); 3] = [
    (UpdateRoute::Auto, "settings.update.route.auto"),
    (UpdateRoute::Direct, "settings.update.route.direct"),
    (UpdateRoute::Proxy, "settings.update.route.proxy"),
];

impl Desktop {
    // ---- Updates ----------------------------------------------------------------

    /// Saves the update settings with `change` made to them.
    fn save_update(&mut self, change: UpdateChange, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_settings(update_settings(change), window, cx);
    }

    fn save_proxy_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.overlay.inputs.get("proxyDraft").cloned() else {
            return;
        };
        // Whether it is the proxy saved is told as it is sent, after the
        // settings changes waiting before it.
        if let Some(edit) = typed_proxy(&input.read(cx).value()) {
            self.edit_settings(edit, window, cx);
        }
    }

    pub(super) fn update_cards(
        &mut self,
        cards: &mut Vec<SectionCard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let status = self.held.updates.get();
        let state = status.map(|status| status.state);
        // Empty while no release is offered.
        let version = status
            .and_then(|status| status.version.as_deref())
            .unwrap_or_default();
        let busy = matches!(
            state,
            Some(UpdatePhase::Checking | UpdatePhase::Downloading | UpdatePhase::Installing)
        );
        let installing = self.overlay.busy.contains("install");
        // The installer's size once it is known.
        let total = status
            .and_then(|status| status.total)
            .filter(|total| *total > 0)
            .map(|total| total as f64);
        let received = status.map_or(0., |status| status.received as f64);
        let title = match (state, total) {
            (None, _) => label("settings.update.status.loading"),
            (Some(UpdatePhase::Downloading), Some(total)) => tr!(
                "settings.update.status.downloadingPercent",
                version = version,
                percent = ((received / total) * 100.).floor() as u64
            ),
            (Some(state), _) => argus_core::i18n::format(
                match state {
                    UpdatePhase::Disabled => "settings.update.status.disabled",
                    UpdatePhase::Idle => "settings.update.status.idle",
                    UpdatePhase::Checking => "settings.update.status.checking",
                    UpdatePhase::UpToDate => "settings.update.status.upToDate",
                    UpdatePhase::Available => "settings.update.status.available",
                    UpdatePhase::Downloading => "settings.update.status.downloading",
                    UpdatePhase::Ready => "settings.update.status.ready",
                    UpdatePhase::Installing => "settings.update.status.installing",
                    UpdatePhase::Error => "settings.update.status.error",
                },
                &[("version", &version)],
            ),
        };
        let detail = status.map_or_else(String::new, |status| {
            let source = status.source.as_deref();
            let from = source.unwrap_or("GitHub");
            match status.state {
                UpdatePhase::Disabled => status.error.clone().unwrap_or_default(),
                UpdatePhase::Ready => label("settings.update.detail.ready"),
                UpdatePhase::Available => label("updates.dialog.portable"),
                UpdatePhase::Downloading => match total {
                    Some(total) => tr!(
                        "settings.update.detail.downloadedOf",
                        received = theme::bytes(received, false),
                        total = theme::bytes(total, false),
                        source = from
                    ),
                    None => tr!(
                        "settings.update.detail.downloaded",
                        received = theme::bytes(received, false),
                        source = from
                    ),
                },
                UpdatePhase::Idle
                | UpdatePhase::Checking
                | UpdatePhase::UpToDate
                | UpdatePhase::Installing
                | UpdatePhase::Error => match (status.checked_at, source) {
                    (Some(at), Some(source)) => tr!(
                        "settings.update.detail.checkedFrom",
                        time = short_time(at),
                        source = source
                    ),
                    (Some(at), None) => {
                        tr!("settings.update.detail.checked", time = short_time(at))
                    }
                    (None, _) => label("settings.update.detail.source"),
                },
            }
        });
        let current = tr!(
            "settings.update.current",
            version = self.shown_version(),
            build = self.build_label()
        );
        let offered = matches!(
            state,
            Some(
                UpdatePhase::Ready
                    | UpdatePhase::Available
                    | UpdatePhase::Downloading
                    | UpdatePhase::Installing
            )
        );
        let mut controls = vec![];
        // What the offered release brings opens in the update dialog.
        if offered && !version.is_empty() {
            controls.push(
                self.btn(
                    "update-notes",
                    label("updates.openDialog"),
                    Some("NotesIcon"),
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_dialog("update", json!({}), window, cx)
                }))
                .into_any_element(),
            );
        }
        if state == Some(UpdatePhase::Ready) {
            controls.push(
                self.btn(
                    "update-restart",
                    label("settings.update.restart"),
                    None,
                    Tone::Accent,
                )
                .inert(installing)
                .on_click(cx.listener(|this, _, window, cx| this.install_update(window, cx)))
                .into_any_element(),
            );
        }
        if state == Some(UpdatePhase::Available) && !version.is_empty() {
            let version = version.to_owned();
            controls.push(
                self.btn(
                    "update-download",
                    label("settings.update.download"),
                    Some("ExternalIcon"),
                    Tone::Accent,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.request(
                        crate::app_command::AppCommand::OpenReleasePage {
                            version: version.clone(),
                        },
                        None,
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                }))
                .into_any_element(),
            );
        }
        if !offered && state != Some(UpdatePhase::Disabled) {
            controls.push(
                self.btn(
                    "check-update",
                    label("settings.update.check"),
                    None,
                    Tone::Plain,
                )
                .inert(status.is_none() || busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.request(
                        crate::app_command::AppCommand::CheckUpdate,
                        None,
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                }))
                .into_any_element(),
            );
        }
        let progress = (state == Some(UpdatePhase::Downloading)).then(|| {
            div()
                .mt(px(8.))
                .max_w(px(320.))
                .child(self.progress_bar(total.map(|total| (received / total).min(1.) as f32), cx))
        });
        let error = status
            .filter(|status| matches!(status.state, UpdatePhase::Error | UpdatePhase::Ready))
            .and_then(|status| status.error.clone())
            .or_else(|| {
                self.overlay
                    .errors
                    .get("install")
                    .map(|error| error.text.clone())
            })
            .map(IntoElement::into_any_element);
        cards.push(SectionCard::new(
            self.setting(
                "update",
                self.glyph("UpdateIcon"),
                title.clone(),
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .child(current.clone())
                        .when(!detail.is_empty(), |d| d.child(detail.clone()))
                        .children(progress)
                        .into_any_element(),
                ),
                error,
                controls,
            ),
            [title, current, detail, label("settings.update.check")],
        ));
        if !self.held.settings.unread {
            self.update_preferences(cards, window, cx);
        }
        let star = self.toggle(
            "star-reminder",
            label("settings.update.star.title"),
            self.prefs.get(star::REMIND, true),
            false,
            |this, on, window, cx| this.preference(star::REMIND, json!(on), window, cx),
            window,
            cx,
        );
        cards.push(self.setting_text(
            "starReminder",
            "StarIcon",
            "settings.update.star.title",
            "settings.update.star.desc",
            vec![star],
        ));
    }

    /// The update preferences come from settings.json. The star reminder
    /// above is independent and is kept in preferences.json.
    fn update_preferences(
        &mut self,
        cards: &mut Vec<SectionCard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let auto = self.toggle(
            "update-auto",
            label("settings.update.auto.title"),
            self.held.settings.update_check,
            false,
            |this, on, window, cx| this.save_update(UpdateChange::Check(on), window, cx),
            window,
            cx,
        );
        cards.push(self.setting_text(
            "updateCheck",
            "TimerIcon",
            "settings.update.auto.title",
            "settings.update.auto.desc",
            vec![auto],
        ));
        let notify = self.setting_toggle(
            "updateNotify",
            "settings.update.notify.title",
            self.held.settings.update_notify,
            |enabled| crate::app_command::AppCommand::SetUpdateNotify { enabled },
            window,
            cx,
        );
        // The notification comes from the tray icon: while it is hidden the
        // window says it instead (`announce_update`). Without the automatic
        // check, only a click on Check for updates finds a release to tell.
        // The switch keeps its value either way.
        let tray_hidden = !self.held.settings.tray_visible;
        let manual = !self.held.settings.update_check;
        let notify = self.superseded("setting-updateNotify", notify, tray_hidden || manual);
        let notify_title = label("settings.update.notify.title");
        let notify_desc = label("settings.update.notify.desc");
        cards.push(SectionCard::new(
            self.setting(
                "updateNotify",
                self.glyph("BellIcon"),
                notify_title.clone(),
                Some(
                    div()
                        .child(notify_desc.clone())
                        .when(manual, |d| {
                            d.child(self.setting_note(
                                "InfoIcon",
                                self.nav.palette.accent,
                                label("settings.update.notify.manual"),
                            ))
                        })
                        .when(tray_hidden, |d| {
                            d.child(self.setting_note(
                                "InfoIcon",
                                self.nav.palette.accent,
                                label("settings.update.notify.trayHidden"),
                            ))
                        })
                        .into_any_element(),
                ),
                None,
                vec![notify],
            ),
            [notify_title, notify_desc],
        ));
        let view = self
            .btn(
                "whats-new-view",
                label("settings.update.whatsNew.view"),
                None,
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_dialog("whatsnew", json!({}), window, cx)
            }))
            .into_any_element();
        let whats_new = self.setting_toggle(
            "whatsNew",
            "settings.update.whatsNew.title",
            self.held.settings.whats_new,
            |enabled| crate::app_command::AppCommand::SetWhatsNew { enabled },
            window,
            cx,
        );
        cards.push(self.setting_text(
            "whatsNew",
            "NotesIcon",
            "settings.update.whatsNew.title",
            "settings.update.whatsNew.desc",
            vec![view, whats_new],
        ));
        let channel = self.held.settings.update_channel;
        let channel_select = self.select(
            "update-channel",
            label("settings.update.channel.label"),
            CHANNELS.iter().map(|(_, key)| label(key)).collect(),
            CHANNELS.iter().position(|(known, _)| *known == channel),
            false,
            |this, index, window, cx| {
                this.save_update(UpdateChange::Channel(CHANNELS[index].0), window, cx)
            },
            cx,
        );
        cards.push(self.setting_text(
            "updateChannel",
            "SparkleIcon",
            "settings.update.channel.label",
            "settings.update.channel.desc",
            vec![channel_select],
        ));
        let route = self.held.settings.update_route;
        let route_select = self.select(
            "update-route",
            label("settings.update.route.label"),
            ROUTES.iter().map(|(_, key)| label(key)).collect(),
            ROUTES.iter().position(|(known, _)| *known == route),
            false,
            |this, index, window, cx| {
                this.save_update(UpdateChange::Route(ROUTES[index].0), window, cx)
            },
            cx,
        );
        cards.push(self.setting_text(
            "updateRoute",
            "GlobeIcon",
            "settings.update.route.label",
            "settings.update.route.desc",
            vec![route_select],
        ));
        if route != UpdateRoute::Direct {
            let proxy = self.held.settings.update_proxy.clone();
            let presets = crate::updater::PROXY_PRESETS;
            let custom = self.overlay.proxy_draft.is_some() || !presets.contains(&proxy.as_str());
            let mut options = presets
                .iter()
                .map(|preset| {
                    url::Url::parse(preset)
                        .ok()
                        .and_then(|u| u.host_str().map(str::to_owned))
                        .unwrap_or_else(|| (*preset).to_owned())
                })
                .collect::<Vec<_>>();
            options.push(label("settings.update.proxy.custom"));
            let selected = if custom {
                presets.len()
            } else {
                presets.iter().position(|p| *p == proxy).unwrap_or(0)
            };
            let proxy_select = self.select(
                "update-proxy",
                label("settings.update.proxy.label"),
                options,
                Some(selected),
                false,
                move |this, index, window, cx| {
                    if index >= presets.len() {
                        let current = this.held.settings.update_proxy.clone();
                        let draft = if presets.contains(&current.as_str()) {
                            "https://".to_owned()
                        } else {
                            current
                        };
                        this.overlay.inputs.remove("proxyDraft");
                        this.overlay.proxy_draft = Some(draft);
                    } else {
                        this.overlay.proxy_draft = None;
                        this.overlay.inputs.remove("proxyDraft");
                        this.save_update(
                            UpdateChange::Proxy(presets[index].to_owned()),
                            window,
                            cx,
                        );
                    }
                    cx.notify();
                },
                cx,
            );
            cards.push(self.setting_text(
                "updateProxy",
                "TransferIcon",
                "settings.update.proxy.label",
                if route == UpdateRoute::Auto {
                    "settings.update.proxy.fallback"
                } else {
                    "settings.update.proxy.only"
                },
                vec![proxy_select],
            ));
            if custom {
                let initial = self
                    .overlay
                    .proxy_draft
                    .clone()
                    .unwrap_or_else(|| proxy.clone());
                let input = self.inline_input(
                    "proxyDraft",
                    &initial,
                    |this, window, cx| this.save_proxy_draft(window, cx),
                    window,
                    cx,
                );
                let draft = input.read(cx).value().trim().to_owned();
                // While a settings change is on its way, the proxy saved may
                // change before this one is sent: it is told then whether
                // the draft saves anything.
                let unchanged = draft == proxy && !self.awaits(&Answer::Settings);
                let form = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().w(px(220.)).child(self.text_field(
                        &input,
                        widgets::input(&input),
                        label("settings.update.custom.label").into(),
                        true,
                        window,
                        cx,
                    )))
                    .child(
                        self.btn(
                            "proxy-save",
                            label("settings.update.custom.save"),
                            None,
                            Tone::Plain,
                        )
                        .inert(draft.is_empty() || unchanged)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.save_proxy_draft(window, cx)),
                        ),
                    )
                    .into_any_element();
                cards.push(self.setting_text(
                    "customProxy",
                    "GlobeIcon",
                    "settings.update.custom.title",
                    "settings.update.custom.desc",
                    vec![form],
                ));
            }
        }
    }

    /// Starts the downloaded installer; a declined prompt is no failure.
    pub(in crate::frontend) fn install_update(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("install") || self.options.fixture.is_some() {
            return;
        }
        self.overlay.busy.insert("install".into());
        self.overlay.errors.remove("install");
        self.request(
            crate::app_command::AppCommand::InstallUpdate,
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    /// The version shown for this build: a test build's names its commit
    /// (`0.3.4+583.g4c638d7`); comparisons use `info.version`.
    pub(in crate::frontend) fn shown_version(&self) -> &str {
        &self.held.info.build
    }

    pub(in crate::frontend) fn build_label(&self) -> String {
        label(self.held.info.build_kind.label_key())
    }
}
