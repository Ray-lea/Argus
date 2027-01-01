//! Native onboarding, release notes and the update dialog.
mod onboarding;
mod sources;
mod update_reader;

use super::*;
use crate::updater::{ReleaseEntry, UpdatePhase, UpdateStatus};
use widgets::{Handler, ToastKind};

/// Figures that keep their width (`tnum`).
fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

// The update reader keeps its own look but moves with the website's
// changelog timing (`--ease`, `Disclosure.tsx` and the transitions of the
// `.cl-*` rules in `website/src/styles/pages.css`).

/// The website's curve: it leaves at once and settles gently, softer than
/// Fluent's decelerate.
fn ease(t: f32) -> f32 {
    theme::bezier(0.2, 0.8, 0.2, 1., t)
}
/// A release folds or unfolds in 1.6 ms for each pixel of its notes, within
/// these bounds (ms); notes not yet measured take `FOLD_UNMEASURED_MS`.
const FOLD_MIN_MS: f32 = 240.;
const FOLD_MAX_MS: f32 = 420.;
const FOLD_MS_PER_PX: f32 = 1.6;
const FOLD_UNMEASURED_MS: u64 = 360;
/// How long the pointer's light takes to come and to go (ms), as long as
/// the website's card and list transitions: a feature card takes its kind's
/// colour, a change its highlight, a release row the hover fill.
const CARD_HOVER_MS: u64 = 320;
const ITEM_HOVER_MS: u64 = 220;
const ROW_HOVER_MS: u64 = 200;
/// The update dialog's parts come in one after another (`Desktop::rise`):
/// each `RISE_STEP` seconds after the one before (the first `RISE_STEPS`
/// only), over `RISE_LENGTH` seconds, from `RISE_DISTANCE` px below.
const RISE_STEP: f32 = 0.06;
const RISE_STEPS: usize = 8;
const RISE_LENGTH: f32 = 0.56;
const RISE_DISTANCE: f32 = 16.;
/// How long the notice that the saved settings could not be read stays
/// (ms), as long as the portable copy's: it asks for a restart.
const UNREAD_NOTICE_MS: u64 = 30_000;

pub(super) fn configuration() -> &'static Value {
    static CONFIG: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    CONFIG.get_or_init(|| {
        serde_json::from_str(include_str!("../../../resources/desktop.json"))
            .expect("desktop configuration")
    })
}

/// One release of the changelog: version, date and its notes.
#[derive(Clone)]
pub(super) struct Release {
    pub version: String,
    pub date: String,
    pub notes: String,
}

/// The releases written into the app's changelog, newest first, in the
/// interface language.
pub(super) fn changelog() -> Vec<Release> {
    let source = release_notes::source(argus_core::i18n::locale());
    let mut releases: Vec<Release> = vec![];
    for line in source.lines() {
        if let Some(rest) = line.strip_prefix("## [") {
            let version = rest.split(']').next().unwrap_or_default().to_owned();
            let date = rest
                .rsplit(" - ")
                .next()
                .filter(|d| d.len() == 10)
                .unwrap_or_default()
                .to_owned();
            releases.push(Release {
                version,
                date,
                notes: String::new(),
            });
        } else if let Some(release) = releases.last_mut() {
            release.notes.push_str(line);
            release.notes.push('\n');
        }
    }
    for release in &mut releases {
        release.notes = release.notes.trim().to_owned();
    }
    releases
}

fn version(text: &str) -> Option<semver::Version> {
    semver::Version::parse(text.trim_start_matches('v')).ok()
}

/// Releases after `from` up to and including `to`, newest first.
fn between(releases: Vec<Release>, from: Option<&str>, to: &str) -> Vec<Release> {
    let to = version(to);
    let from = from.and_then(version);
    let mut list = releases
        .into_iter()
        .filter(|r| {
            let Some(v) = version(&r.version) else {
                return false;
            };
            to.as_ref().is_none_or(|to| v <= *to) && from.as_ref().is_none_or(|from| v > *from)
        })
        .collect::<Vec<_>>();
    if from.is_none() {
        list.truncate(1);
    }
    list
}

/// The releases the update status carries, in the reader's language.
fn offered_releases(status: &UpdateStatus) -> Vec<Release> {
    let locale = argus_core::i18n::locale().tag();
    status
        .releases
        .iter()
        .flatten()
        .map(|release| Release {
            version: release.version.clone(),
            date: release.date.clone(),
            notes: notes_in(locale, release).to_owned(),
        })
        .collect()
}

fn notes_in<'a>(locale: &str, release: &'a ReleaseEntry) -> &'a str {
    let translated = |locale: &str| {
        release
            .translations
            .get(locale)
            .map(String::as_str)
            .filter(|notes| !notes.trim().is_empty())
    };
    translated(locale)
        .or_else(|| {
            (!matches!(locale, "zh-CN" | "zh-TW"))
                .then(|| translated("en-US"))
                .flatten()
        })
        .unwrap_or(&release.notes)
}

impl Desktop {
    /// Started by the task manager replacement (Ctrl+Shift+Esc): the system
    /// may be struggling, so this run shows nothing that can wait. What it
    /// holds back (the welcome, the star card, the portable copy's notice)
    /// comes at a later start of its own.
    pub(in crate::frontend) fn holds_back(&self) -> bool {
        self.held.info.task_manager
    }

    pub(in crate::frontend) fn kernel_sensors_supported(&self) -> bool {
        self.held.info.kernel_sensors_supported
    }

    pub(in crate::frontend) fn check_welcome(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Settings that could not be read at start leave the defaults for
        // this run, which tell of no first start nor a new version: no
        // welcome and no release notes, only the notice, in a test instance
        // too.
        if self.held.settings.unread {
            self.notice_unread_settings();
            return;
        }
        if (self.overlay.welcome_checked || self.options.test) && self.overlay.recovery_checked
            || self.snapshot.is_none()
            || self.overlay.modal.is_some()
        {
            return;
        }
        if !self
            .host
            .get_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
        {
            return;
        }
        let welcome = !self.options.test && !self.overlay.welcome_checked;
        if welcome {
            self.overlay.welcome_checked = true;
        }
        if self.holds_back() {
            self.overlay.recovery_checked = true;
            return;
        }
        if welcome {
            self.show_welcome(window, cx);
        }
        if self.overlay.recovery_checked || self.overlay.modal.is_some() {
            return;
        }
        self.overlay.recovery_checked = true;
        if crate::graphics_startup::recovering() {
            self.toast_with(
                ToastKind::Error,
                label("settings.motion.acceleration.recovery"),
                20000,
                vec![(
                    label("shell.star.settings"),
                    Rc::new(
                        |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                            this.locate_setting("motion", "hardwareAcceleration", window, cx)
                        },
                    ),
                )],
            );
        }
        if self.held.settings.sensor_setup_pending
            && !self.held.settings.kernel_sensors
            && self.kernel_sensors_supported()
        {
            let (resume, card) = if crate::platform::PAWNIO_SENSOR_DRIVER_SUPPORTED {
                ("settings.sensors.resume", "kernelSensors")
            } else {
                // ARM64 sensors only need the privileged service.
                ("settings.sensors.resumeAcpi", "privilegedService")
            };
            self.toast_with(
                ToastKind::Error,
                label(resume),
                20000,
                vec![
                    (
                        label("settings.privilege.broken.view"),
                        Rc::new(
                            move |this: &mut Desktop,
                                  window: &mut Window,
                                  cx: &mut Context<Desktop>| {
                                this.locate_setting("privilege", card, window, cx)
                            },
                        ),
                    ),
                    (
                        label("shell.background.notice.quiet"),
                        Rc::new(
                            |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                                if !this.held.settings.kernel_sensors
                                    && this.held.settings.sensor_setup_pending
                                {
                                    this.set_sensors(false, window, cx);
                                }
                            },
                        ),
                    ),
                ],
            );
        }
    }

    fn show_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if f64::from(self.held.settings.onboarding) < number(configuration(), "onboardingVersion") {
            self.open_dialog("onboarding", json!({"step":0}), window, cx);
            self.skip_star_this_run();
            return;
        }
        if self.held.info.updated && self.held.settings.seen_version != env!("CARGO_PKG_VERSION") {
            let from = self.prefs.get::<Option<String>>("update.from", None);
            self.prefs.set("update.from", Value::Null);
            if self.held.settings.whats_new {
                self.open_dialog("whatsnew", json!({"from":from}), window, cx);
            } else {
                let args = json!({"from":from});
                self.toast_with(
                    ToastKind::Success,
                    tr!("updates.updated", version = env!("CARGO_PKG_VERSION")),
                    10000,
                    vec![(
                        label("updates.whatsNew"),
                        Rc::new(
                            move |this: &mut Desktop,
                                  window: &mut Window,
                                  cx: &mut Context<Desktop>| {
                                this.open_dialog("whatsnew", args.clone(), window, cx)
                            },
                        ),
                    )],
                );
            }
            self.request(
                crate::app_command::AppCommand::NoteVersionSeen,
                Some(Answer::Settings),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
            self.overlay.offer_service = true;
            self.request(
                crate::app_command::AppCommand::PrivilegedServiceStatus,
                Some(Answer::Privilege),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
    }

    /// Says once, when the window is first in view, that the saved settings
    /// could not be read: this run uses the defaults and saves no change.
    fn notice_unread_settings(&mut self) {
        if self.overlay.unread_noticed
            || self.snapshot.is_none()
            || !self.host.get_window("main").is_some_and(|w| {
                w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
            })
        {
            return;
        }
        self.overlay.unread_noticed = true;
        self.toast_titled(
            ToastKind::Error,
            Some(label("settings.unread.title")),
            label("settings.unread.notice"),
            UNREAD_NOTICE_MS,
            vec![],
        );
    }

    /// Says once per version that an update waits, with a way to its dialog:
    /// in the window while it is in use, otherwise in a Windows notification
    /// (`update_notice`). After an update, offers to update an older
    /// privileged service.
    pub(in crate::frontend) fn announce_update(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use argus_view_logic::update_notice::{self, Notice, Offer, Shown};
        let onboarding = self
            .overlay
            .modal
            .iter()
            .chain(&self.overlay.below)
            .any(|m| m.kind == dialogs::ModalKind::Onboarding);
        if onboarding || self.options.test {
            return;
        }
        let visible = self
            .host
            .get_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false));
        if visible
            && self.overlay.modal.is_none()
            && self.overlay.offer_service
            && self.held.privilege.came()
        {
            self.overlay.offer_service = false;
            let app = env!("CARGO_PKG_VERSION");
            if let Some(service) = self.held.privilege.get()
                && service.state == argus_service::ServiceState::Running
                && service.authorized
                && service.version.as_deref() != Some(app)
            {
                let body = match &service.version {
                    Some(old) => tr!("updates.service.body", serviceVersion = old, version = app),
                    None => tr!("updates.service.bodyOlder", version = app),
                };
                self.ask(
                    label("updates.service.title"),
                    body,
                    label("updates.service.confirm"),
                    false,
                    |this, window, cx| {
                        this.service_action(argus_service::ManageServiceAction::Update, window, cx)
                    },
                    window,
                    cx,
                );
                return;
            }
        }
        let Some(status) = self.held.updates.get() else {
            return;
        };
        let state = status.state;
        let version = status.version.clone().unwrap_or_default();
        let announced = self.prefs.get::<Option<String>>("update.announced", None);
        let dismissed = self.prefs.get::<String>("updateDismissed", String::new());
        let offer = Offer {
            state: state.as_str(),
            version: &version,
            announced: announced.as_deref(),
            dismissed: &dismissed,
        };
        let shown = Shown {
            visible,
            active: visible && window.is_window_active(),
        };
        // The Windows notification comes from the tray icon: with the icon
        // hidden, the window says it once shown.
        let notify = self.held.settings.update_notify && self.held.settings.tray_visible;
        let Some(notice) = update_notice::notice(offer, shown, notify) else {
            return;
        };
        self.prefs.set("update.announced", &version);
        // The open dialog says it already.
        if self
            .overlay
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == dialogs::ModalKind::Update)
        {
            return;
        }
        match notice {
            Notice::System => self.notify_update(state, &version),
            Notice::Window => {
                self.show_update_notice(state, &version);
                cx.notify();
            }
        }
    }

    /// The Windows notification that an update waits, from the tray icon; a
    /// click on it opens the update dialog (`shell::notify_update`).
    fn notify_update(&self, state: UpdatePhase, version: &str) {
        let (title, body) = if state == UpdatePhase::Available {
            ("updates.availableToast", "updates.notification.available")
        } else {
            ("updates.readyToast", "updates.notification.ready")
        };
        crate::shell::notify_update(
            &argus_core::i18n::format(title, &[("version", &version)]),
            &label(body),
        );
    }

    /// The notice in the window that the update `version` waits, with the
    /// way to its dialog: to be downloaded when `state` is available (a
    /// portable copy), otherwise ready to install.
    pub(in crate::frontend) fn show_update_notice(&mut self, state: UpdatePhase, version: &str) {
        let open: Handler =
            Rc::new(|this, window, cx| this.open_dialog("update", json!({}), window, cx));
        self.toast_with(
            ToastKind::Info,
            argus_core::i18n::format(
                if state == UpdatePhase::Available {
                    "updates.availableToast"
                } else {
                    "updates.readyToast"
                },
                &[("version", &version)],
            ),
            10000,
            vec![(label("updates.view"), open)],
        );
    }

    /// Places `parts` where the catalog text names them (`{name}`): a
    /// formatted text whose placeholders were filled with marker characters,
    /// each part set in the text's lines where its marker is, as the
    /// interface's inline keycaps.
    pub(in crate::frontend) fn rich(
        &self,
        text: String,
        parts: Vec<(char, AnyElement)>,
    ) -> AnyElement {
        inline::inline_text(
            text,
            parts
                .into_iter()
                .map(|(marker, element)| {
                    inline::part(marker, element, px(0.), inline::Align::Middle)
                })
                .collect(),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::notes_in;
    use crate::updater::ReleaseEntry;

    /// A release whose notes are `source`, with `translations` by locale.
    fn release(translations: &[(&str, &str)]) -> ReleaseEntry {
        ReleaseEntry {
            version: String::new(),
            date: String::new(),
            notes: "source".into(),
            translations: translations
                .iter()
                .map(|(locale, notes)| ((*locale).to_owned(), (*notes).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn missing_and_blank_release_translations_follow_the_same_fallback() {
        let translated = release(&[
            ("en-US", "english"),
            ("fr-FR", " \n"),
            ("ja-JP", "japanese"),
        ]);
        assert_eq!(notes_in("ja-JP", &translated), "japanese");
        for locale in ["fr-FR", "de-DE", "ru-RU", "es-ES", "ko-KR"] {
            assert_eq!(notes_in(locale, &translated), "english");
        }
        assert_eq!(notes_in("zh-CN", &translated), "source");
        assert_eq!(notes_in("zh-TW", &translated), "source");
        assert_eq!(
            notes_in("zh-TW", &release(&[("zh-TW", "traditional")])),
            "traditional"
        );
        assert_eq!(notes_in("fr-FR", &release(&[("en-US", "")])), "source");
    }
}
