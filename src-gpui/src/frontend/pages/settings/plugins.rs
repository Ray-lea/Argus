//! The language plugins' card: the plugins kept on this computer, adding,
//! using and removing them, and what those who write one need (a template,
//! following a file while it is edited).
//!
//! Every text here is one a plugin may not replace (`settings.plugins.` in
//! resources/plugin-policy.json): what is said about a plugin is Argus's own
//! word, and its card is readable whatever language it brings.
use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::file_picker::file_name_part;
use crate::frontend::widgets::{ButtonExt, ToastKind};
use crate::language_plugins::{self, Problem};
use crate::platform::file_picker::Pick;
use argus_app::plugins::{self, Candidate, EXTENSION, Installed, Plugin, PluginFailure, Summary};
use argus_view_logic::plugins::BuiltIn;
use std::path::PathBuf;
use std::sync::Arc;

/// How long a language stays that nobody says to keep, as a changed screen
/// resolution does: its texts may be unreadable.
const TRIAL: Duration = Duration::from_secs(15);
/// How often a file being followed is looked at.
const FOLLOW: Duration = Duration::from_secs(1);

/// The card's state.
#[derive(Default)]
pub(in crate::frontend) struct PluginPanel {
    /// The plugins kept, as last read.
    listed: Option<Rc<Vec<Installed>>>,
    /// Keep the failure visible on the card without repeating a toast on
    /// every visit to settings. A successful scan starts a new episode.
    list_failure: Option<PluginFailure>,
    /// A read of them has begun that no later one has overtaken.
    reads: u64,
    trial: Option<Trial>,
    follow: Option<Follow>,
}

/// A plugin shown until it is kept or its time is up.
struct Trial {
    /// The dialog that asks.
    modal: u64,
    previous: Option<Arc<Plugin>>,
    _clock: Task<()>,
}

/// A plugin file shown as it is being edited; never kept.
struct Follow {
    previous: Option<Arc<Plugin>>,
    /// What the file was last found to be, None before it has been read.
    found: Option<Result<Arc<Plugin>, String>>,
    _watch: Task<()>,
}

fn digits(number: impl ToString) -> String {
    crate::regional::digits(&number.to_string())
}

fn keep_body(left: Duration) -> String {
    let seconds = left.as_millis().div_ceil(1000);
    tr!("settings.plugins.keepBody", seconds = digits(seconds))
}

fn failed(failure: &PluginFailure) -> String {
    crate::errors::plugin_failure(failure)
}

/// Whose it is, for which language and how much of it there is.
fn details(summary: &Summary) -> String {
    let manifest = &summary.manifest;
    tr!(
        "settings.plugins.details",
        authors = manifest.authors.join(", "),
        version = manifest.version,
        tag = manifest.tag.as_str(),
        percent = digits(summary.coverage.percent())
    )
}

impl PluginPanel {
    /// For the state file of a test instance.
    pub(in crate::frontend) fn test_state(&self) -> Value {
        json!({
            "shown": language_plugins::shown().map(|plugin| json!({
                "id": plugin.manifest.id,
                "tag": plugin.manifest.tag.as_str(),
                "used": plugin.report.used,
            })),
            "problem": language_plugins::problem().map(|problem| match problem.as_ref() {
                Problem::Interrupted => "interrupted".to_owned(),
                Problem::Unusable(failure) => failure.code(),
            }),
            "listed": self.listed.as_ref().map(|listed| {
                listed
                    .iter()
                    .map(|installed| match &installed.plugin {
                        Ok(summary) => json!({
                            "id": summary.manifest.id,
                            "translated": summary.coverage.translated,
                            "total": summary.coverage.total,
                            "refused": summary.refused,
                            "stale": summary.stale,
                        }),
                        Err(failure) => json!({ "error": failure.code() }),
                    })
                    .collect::<Vec<_>>()
            }),
            "trial": self.trial.is_some(),
            "following": self.follow.as_ref().map(|follow| match &follow.found {
                None => "reading".to_owned(),
                Some(Ok(_)) => "shown".to_owned(),
                Some(Err(error)) => error.clone(),
            }),
        })
    }
}

impl Desktop {
    /// Reads the plugins kept, off the interface's thread; the last list
    /// stays meanwhile.
    pub(super) fn read_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = language_plugins::store() else {
            return;
        };
        self.overlay.plugins.reads += 1;
        let read = self.overlay.plugins.reads;
        cx.spawn_in(window, async move |this, cx| {
            let listed = smol::unblock(move || store.list(BuiltIn::get())).await;
            let _ = this.update(cx, |this, cx| {
                if this.overlay.plugins.reads != read {
                    return;
                }
                match listed {
                    Ok(list) => {
                        this.overlay.plugins.list_failure = None;
                        this.overlay.plugins.listed = Some(Rc::new(list));
                    }
                    Err(failure) => {
                        let code = failure.code();
                        if this
                            .overlay
                            .plugins
                            .list_failure
                            .as_ref()
                            .is_none_or(|old| old.code() != code)
                        {
                            log::warn!("language plugins: not listed; {code}");
                            this.notify_toast(ToastKind::Error, failed(&failure));
                        }
                        this.overlay.plugins.list_failure = Some(failure);
                        this.overlay.plugins.listed = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The plugins the language choice offers, as (id, name).
    pub(super) fn plugin_choices(&self) -> Vec<(String, String)> {
        let mut choices: Vec<_> = self
            .overlay
            .plugins
            .listed
            .iter()
            .flat_map(|listed| listed.iter())
            .filter_map(|installed| installed.plugin.as_ref().ok())
            .map(|summary| (summary.manifest.id.clone(), summary.manifest.name.clone()))
            .collect();
        // The one in use before the list has been read.
        if let Some(plugin) = language_plugins::shown()
            && self.held.settings.language_plugin.as_deref() == Some(plugin.manifest.id.as_str())
            && !choices.iter().any(|(id, _)| *id == plugin.manifest.id)
        {
            choices.push((plugin.manifest.id.clone(), plugin.manifest.name.clone()));
        }
        choices
    }

    /// The same protected links appear in Settings and at first run. Let
    /// both the links and their labels wrap beside the language selector.
    pub(in crate::frontend) fn title_with_plugin_links(
        &self,
        id: &str,
        title: String,
        cx: &mut Context<Self>,
    ) -> Div {
        let link = |name: &'static str, glyph: &str, page: &'static str| {
            let text = label(&format!("settings.plugins.{name}"));
            self.btn_small_glyph(format!("{id}-{name}"), "", glyph, 13., Tone::Ghost)
                .role(Role::Link)
                .accessibility_label(text.clone())
                .text_color(self.nav.palette.accent)
                .text_size(theme::font(12.))
                .px(px(4.))
                .gap(px(4.))
                .max_w_full()
                .h_auto()
                .min_h(px(24.))
                .child(div().min_w_0().whitespace_normal().child(text))
                .tooltip(move |window, cx| {
                    let hint = label(&format!("settings.plugins.{name}Hint"));
                    widgets::wrapping_tooltip(hint.into(), px(320.), window, cx)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.request(
                        AppCommand::OpenProjectPage { page: page.into() },
                        None,
                        RequestMeta::default(),
                        window,
                        cx,
                    );
                }))
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(4.))
            .child(div().child(title))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .max_w_full()
                    .gap_x(px(4.))
                    .child(link("browse", "GithubIcon", "languagePluginDiscussions"))
                    .child(link("guide", "ExternalIcon", "communityLanguagePlugins")),
            )
    }

    pub(super) fn plugins_setting(&self, cx: &mut Context<Self>) -> SectionCard {
        let p = self.nav.palette;
        let panel = &self.overlay.plugins;
        let title = label("settings.plugins.title");
        let desc = label("settings.plugins.desc");
        let mut terms = vec![
            title.clone(),
            desc.clone(),
            label("settings.plugins.browse"),
            label("settings.plugins.guide"),
        ];
        let shown = language_plugins::shown();
        let current = shown
            .as_ref()
            .map(|plugin| plugin.manifest.id.as_str())
            .filter(|_| panel.follow.is_none());

        let mut body = div().flex().flex_col().gap(px(10.));
        let mut any = false;
        if let Some(failure) = &panel.list_failure {
            any = true;
            body = body.child(self.setting_note("WarningIcon", p.heat, failed(failure)));
        }
        for (index, installed) in panel.listed.iter().flat_map(|l| l.iter()).enumerate() {
            any = true;
            let (row, name) = self.plugin_row(index, installed, current, cx);
            terms.push(name);
            body = body.child(row);
        }
        if let Some(problem) = language_plugins::problem() {
            any = true;
            let text = match problem.as_ref() {
                Problem::Interrupted => label("settings.plugins.interrupted"),
                Problem::Unusable(failure) => {
                    tr!("settings.plugins.unusable", error = failed(failure))
                }
            };
            // The language choice already stands at the built-in language, so
            // this is where the plugin is given up.
            let stop = self
                .btn_small(
                    "plugin-give-up",
                    label("settings.plugins.stop"),
                    None,
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.save_plugin_choice(None, window, cx);
                }));
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(div().flex_1().min_w_0().child(self.setting_note(
                        "WarningIcon",
                        p.heat,
                        text,
                    )))
                    .child(self.anchored("plugin-give-up", stop)),
            );
        }
        if let Some(follow) = &panel.follow {
            any = true;
            body = body.child(self.followed_file(follow, cx));
        }

        let add = self
            .btn(
                "plugin-add",
                label("settings.plugins.add"),
                Some("PlusIcon"),
                Tone::Plain,
            )
            .on_click(cx.listener(|this, _, window, cx| this.pick_plugin(window, cx)))
            .into_any_element();
        let template = self
            .btn(
                "plugin-template",
                label("settings.plugins.template"),
                None,
                Tone::Plain,
            )
            .tooltip(|window, cx| {
                let hint = label("settings.plugins.templateHint");
                widgets::wrapping_tooltip(hint.into(), px(320.), window, cx)
            })
            .on_click(cx.listener(|this, _, window, cx| this.pick_template(window, cx)))
            .into_any_element();
        let follow = self
            .btn(
                "plugin-follow",
                label("settings.plugins.follow"),
                None,
                Tone::Plain,
            )
            .inert(panel.follow.is_some())
            .tooltip(|window, cx| {
                let hint = label("settings.plugins.followHint");
                widgets::wrapping_tooltip(hint.into(), px(320.), window, cx)
            })
            .on_click(cx.listener(|this, _, window, cx| this.pick_followed(window, cx)))
            .into_any_element();
        let element = self.setting_card(
            "plugins",
            self.glyph("GlobeIcon"),
            self.title_with_plugin_links("plugin", title, cx),
            Some(desc.into_any_element()),
            None,
            vec![add, template, follow],
            any.then(|| body.into_any_element()),
        );
        SectionCard::new(element, terms)
    }

    /// A plugin of the list and what it is found by.
    fn plugin_row(
        &self,
        index: usize,
        installed: &Installed,
        current: Option<&str>,
        cx: &mut Context<Self>,
    ) -> (AnyElement, String) {
        let p = self.nav.palette;
        let file = installed.file.clone();
        let (name, text, id) =
            match &installed.plugin {
                Ok(summary) => (
                    summary.manifest.name.clone(),
                    div()
                        .child(details(summary))
                        .when(summary.refused > 0, |d| {
                            d.child(div().child(tr!(
                                "settings.plugins.refused",
                                texts = digits(summary.refused)
                            )))
                        })
                        .when(summary.stale > 0, |d| {
                            d.child(div().child(tr!(
                                "settings.plugins.stale",
                                texts = digits(summary.stale)
                            )))
                        }),
                    Some(summary.manifest.id.clone()),
                ),
                Err(failure) => (
                    label("settings.plugins.unreadable"),
                    div().text_color(p.danger).child(failed(failure)),
                    None,
                ),
            };
        let in_use = id.is_some() && id.as_deref() == current;
        // In use or not: one that could not be read is still the choice.
        let chosen =
            (self.held.settings.language_plugin.as_deref()).is_some_and(|id| installed.is(id));
        let button = |action: &str, text: String| {
            self.btn_small(format!("plugin-{index}-{action}"), text, None, Tone::Plain)
        };
        let mut buttons: Vec<AnyElement> = Vec::new();
        if let Some(id) = id {
            let use_id = id.clone();
            buttons.push(if in_use {
                self.anchored(
                    format!("plugin-{index}-stop"),
                    button("stop", label("settings.plugins.stop")).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.save_plugin_choice(None, window, cx);
                        },
                    )),
                )
            } else {
                self.anchored(
                    format!("plugin-{index}-use"),
                    button("use", label("settings.plugins.use")).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.use_plugin(&use_id, window, cx);
                        },
                    )),
                )
            });
            let (copy_id, export_id) = (id.clone(), id);
            buttons.push(self.anchored(
                format!("plugin-{index}-export"),
                button("export", label("settings.plugins.export")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.export_plugin(&export_id, window, cx);
                    },
                )),
            ));
            buttons.push(self.anchored(
                format!("plugin-{index}-report"),
                button("report", label("settings.plugins.copyReport")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.copy_plugin_report(&copy_id, window, cx);
                    },
                )),
            ));
        }
        let shown_name = name.clone();
        buttons.push(self.anchored(
            format!("plugin-{index}-delete"),
            button("delete", label("common.delete")).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.ask_remove_plugin(file.clone(), shown_name.clone(), chosen, window, cx);
                },
            )),
        ));
        let row = div()
            .id(SharedString::from(format!("plugin-{index}")))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(6.))
            .child(
                div()
                    .flex_grow(1.)
                    .flex_basis(px(200.))
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().min_w_0().child(name.clone()))
                            .when(in_use, |d| {
                                d.child(self.state_pill(label("settings.plugins.inUse"), "ok"))
                            }),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(text),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .children(buttons),
            )
            .into_any_element();
        (row, name)
    }

    fn followed_file(&self, follow: &Follow, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let (text, error) = match &follow.found {
            Some(Ok(plugin)) => (details(&plugin.summary()), None),
            Some(Err(error)) => (label("settings.plugins.following"), Some(error.clone())),
            None => (label("settings.plugins.following"), None),
        };
        let copy = match &follow.found {
            Some(Ok(plugin)) => Some(plugin.clone()),
            _ => None,
        };
        div()
            .id("plugin-followed")
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(6.))
            .child(
                div()
                    .flex_grow(1.)
                    .flex_basis(px(200.))
                    .min_w_0()
                    .child(label("settings.plugins.followTitle"))
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(text),
                    )
                    .when_some(error, |d, error| {
                        d.child(
                            div()
                                .mt(px(2.))
                                .text_size(theme::font(12.))
                                .text_color(p.danger)
                                .child(error),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .when_some(copy, |d, plugin| {
                        d.child(
                            self.btn_small(
                                "plugin-followed-report",
                                label("settings.plugins.copyReport"),
                                None,
                                Tone::Plain,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.put_plugin_report(&plugin, cx);
                                },
                            )),
                        )
                    })
                    .child(
                        self.anchored(
                            "plugin-unfollow",
                            self.btn_small(
                                "plugin-unfollow",
                                label("settings.plugins.unfollow"),
                                None,
                                Tone::Plain,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.unfollow_plugin(cx))),
                        ),
                    ),
            )
            .into_any_element()
    }

    // ---- Choosing files --------------------------------------------------------

    fn plugin_dialog(&self) -> rfd::FileDialog {
        rfd::FileDialog::new().add_filter(label("settings.plugins.filter"), &[EXTENSION])
    }

    /// Runs `then` with the file the user chooses, if they do.
    fn pick_plugin_file(
        &mut self,
        kind: &'static str,
        dialog: rfd::FileDialog,
        pick: Pick,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.start_picker(window, cx, kind, dialog, pick) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            if let Some(path) = picker.choose().await {
                let _ = this.update_in(cx, |this, window, cx| then(this, path, window, cx));
            }
        })
        .detach();
    }

    fn pick_plugin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = self.plugin_dialog();
        self.pick_plugin_file(
            "plugin-add",
            dialog,
            Pick::File,
            Self::add_plugin,
            window,
            cx,
        );
    }

    fn pick_followed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = self.plugin_dialog();
        let then = Self::follow_plugin;
        self.pick_plugin_file("plugin-follow", dialog, Pick::File, then, window, cx);
    }

    fn pick_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = self
            .plugin_dialog()
            .set_file_name(format!("xx-XX.{EXTENSION}"));
        let then = Self::write_template;
        self.pick_plugin_file("plugin-template", dialog, Pick::Save, then, window, cx);
    }

    /// Runs `work` off the interface's thread, then `then` with what it
    /// gave; a failure is told in a notice.
    fn plugin_work<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> Result<T, PluginFailure> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let done = smol::unblock(work).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match done {
                    Ok(done) => then(this, done, window, cx),
                    Err(failure) => {
                        log::warn!("language plugin: {}", failure.code());
                        this.notify_toast(ToastKind::Error, failed(&failure));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---- Using a plugin --------------------------------------------------------

    pub(in crate::frontend) fn add_plugin(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.plugin_work(
            move || plugins::read_file(&path, BuiltIn::get()),
            |this, candidate: Candidate, window, cx| {
                let plugin = candidate.plugin.clone();
                let candidate = Arc::new(candidate);
                this.ask_plugin(
                    &plugin,
                    move |this, window, cx| this.keep_candidate(candidate.clone(), window, cx),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn keep_candidate(
        &mut self,
        candidate: Arc<Candidate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = language_plugins::store() else {
            return;
        };
        let plugin = candidate.plugin.clone();
        self.plugin_work(
            move || store.add(&candidate),
            move |this, (), window, cx| {
                this.read_plugins(window, cx);
                this.try_plugin(plugin, window, cx);
            },
            window,
            cx,
        );
    }

    /// Asks whether to use the plugin with this id, checked again as it is now.
    pub(super) fn use_plugin(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = language_plugins::store() else {
            return;
        };
        let id = id.to_owned();
        self.plugin_work(
            move || store.load(&id, BuiltIn::get()).map(Arc::new),
            |this, plugin: Arc<Plugin>, window, cx| {
                let used = plugin.clone();
                this.ask_plugin(
                    &plugin,
                    move |this, window, cx| this.try_plugin(used.clone(), window, cx),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    /// Says whose plugin it is and what it can do before it is used.
    fn ask_plugin(
        &mut self,
        plugin: &Plugin,
        then: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = &plugin.manifest.name;
        self.ask(
            tr!("settings.plugins.askTitle", name = name),
            format!(
                "{}\n\n{}",
                details(&plugin.summary()),
                label("settings.plugins.askBody")
            ),
            label("settings.plugins.use"),
            false,
            then,
            window,
            cx,
        );
    }

    /// Shows the plugin's texts and asks whether to keep them. Without an
    /// answer, the language before comes back; so it does when Argus ends.
    fn try_plugin(&mut self, plugin: Arc<Plugin>, window: &mut Window, cx: &mut Context<Self>) {
        self.unfollow_plugin(cx);
        let previous = language_plugins::shown();
        let id = plugin.manifest.id.clone();
        language_plugins::show(&self.host, Some(plugin));
        let began = cx.background_executor().now();
        self.ask(
            label("settings.plugins.keepTitle"),
            keep_body(TRIAL),
            label("settings.plugins.keep"),
            false,
            move |this, window, cx| {
                this.overlay.plugins.trial = None;
                this.save_plugin_choice(Some(id.clone()), window, cx);
            },
            window,
            cx,
        );
        let Some(modal) = self.overlay.modal.as_ref().map(|modal| modal.id) else {
            language_plugins::show(&self.host, previous);
            return;
        };
        let clock = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let spent = cx.background_executor().now() - began;
                let left = TRIAL.saturating_sub(spent);
                let waits = this.update_in(cx, |this, window, cx| {
                    this.trial_waits(modal, left, window, cx)
                });
                if !matches!(waits, Ok(true)) {
                    break;
                }
            }
        });
        self.overlay.plugins.trial = Some(Trial {
            modal,
            previous,
            _clock: clock,
        });
        cx.notify();
    }

    /// Whether the trial still waits for an answer; without one in time, or
    /// with a no, the language before comes back.
    fn trial_waits(
        &mut self,
        modal: u64,
        left: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if (self.overlay.plugins.trial.as_ref()).is_none_or(|trial| trial.modal != modal) {
            return false;
        }
        let leaving = matches!(self.overlay.dialog_leaving, Some((id, ..)) if id == modal);
        let overlay = &mut self.overlay;
        let mut open = overlay.modal.iter_mut().chain(overlay.below.iter_mut());
        let asked = open.find(|open| open.id == modal && !leaving);
        if let Some(asked) = asked {
            if !left.is_zero() {
                let body = keep_body(left);
                if asked.body != body {
                    asked.body = body;
                    cx.notify();
                }
                return true;
            }
            self.close_overlay(window, cx);
        }
        if let Some(trial) = self.overlay.plugins.trial.take() {
            self.show_again(trial.previous);
        }
        cx.notify();
        false
    }

    fn save_plugin_choice(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drop_followed_plugin();
        self.request(
            AppCommand::SetLanguagePlugin { id },
            Some(Answer::Settings),
            RequestMeta::default(),
            window,
            cx,
        );
    }

    fn ask_remove_plugin(
        &mut self,
        file: String,
        name: String,
        chosen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask(
            tr!("settings.plugins.removeTitle", name = name),
            label("settings.plugins.removeBody"),
            label("common.delete"),
            true,
            move |this, window, cx| {
                if chosen {
                    this.save_plugin_choice(None, window, cx);
                }
                let Some(store) = language_plugins::store() else {
                    return;
                };
                let file = file.clone();
                this.plugin_work(
                    move || store.remove(&file),
                    |this, (), window, cx| this.read_plugins(window, cx),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    // ---- Writing a plugin ------------------------------------------------------

    /// Shows a plugin file as it is now and whenever it changes, until told
    /// to stop or Argus ends. The settings do not change.
    pub(in crate::frontend) fn follow_plugin(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unfollow_plugin(cx);
        let previous = language_plugins::shown();
        let watch = cx.spawn_in(window, async move |this, cx| {
            let mut last = None;
            loop {
                let path = path.clone();
                let read = smol::unblock(move || {
                    // Its time and size: an editor that saves changes one.
                    let stamp = std::fs::metadata(&path)
                        .ok()
                        .map(|meta| (meta.modified().ok(), meta.len()));
                    (stamp != last || stamp.is_none()).then(|| {
                        let read = plugins::read_file(&path, BuiltIn::get());
                        (stamp, read.map(|candidate| candidate.plugin))
                    })
                })
                .await;
                if let Some((stamp, read)) = read {
                    last = stamp;
                    let told = this.update(cx, |this, cx| this.followed(read, cx));
                    if told.is_err() {
                        break;
                    }
                }
                cx.background_executor().timer(FOLLOW).await;
            }
        });
        self.overlay.plugins.follow = Some(Follow {
            previous,
            found: None,
            _watch: watch,
        });
        cx.notify();
    }

    /// The file being followed was read: a broken one leaves its last texts.
    fn followed(&mut self, read: Result<Arc<Plugin>, PluginFailure>, cx: &mut Context<Self>) {
        let Some(follow) = &mut self.overlay.plugins.follow else {
            return;
        };
        let found = read.map_err(|failure| failed(&failure));
        if let (Some(Err(old)), Err(new)) = (&follow.found, &found)
            && old == new
        {
            return;
        }
        follow.found = Some(found.clone());
        if let Ok(plugin) = found {
            language_plugins::show(&self.host, Some(plugin));
        }
        cx.notify();
    }

    /// Shows what showed before a trial or a followed file: the plugin the
    /// settings name if that was it, the built-in language otherwise.
    fn show_again(&self, previous: Option<Arc<Plugin>>) {
        let chosen = self.host.settings().get().language_plugin;
        let previous = previous.filter(|plugin| chosen.as_ref() == Some(&plugin.manifest.id));
        language_plugins::show(&self.host, previous);
    }

    /// Another language was chosen: the file no longer shows, and does not
    /// come back when it changes.
    pub(super) fn drop_followed_plugin(&mut self) {
        self.overlay.plugins.follow = None;
    }

    fn unfollow_plugin(&mut self, cx: &mut Context<Self>) {
        if let Some(follow) = self.overlay.plugins.follow.take() {
            self.show_again(follow.previous);
            cx.notify();
        }
    }

    /// An empty plugin for the language the file is named after.
    pub(in crate::frontend) fn write_template(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stem = path.file_stem().and_then(|stem| stem.to_str());
        let Some(tag) = stem.and_then(argus_plugin::LanguageTag::parse) else {
            self.notify_toast(ToastKind::Error, label("settings.plugins.templateName"));
            cx.notify();
            return;
        };
        let version = self.held.info.version.clone();
        self.plugin_work(
            move || {
                let text = plugins::template(&tag, &version, BuiltIn::get());
                plugins::write_file(&path, &text)
            },
            |this, (), _, _| {
                this.notify_toast(ToastKind::Success, label("settings.plugins.exported"));
            },
            window,
            cx,
        );
    }

    /// A copy of a plugin kept here with the texts Argus has gained since.
    fn export_plugin(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = language_plugins::store() else {
            return;
        };
        let version = self.held.info.version.clone();
        let id = id.to_owned();
        let dialog = self
            .plugin_dialog()
            .set_file_name(format!("{}.{EXTENSION}", file_name_part(&id)));
        self.pick_plugin_file(
            "plugin-export",
            dialog,
            Pick::Save,
            move |this, path, window, cx| {
                this.plugin_work(
                    move || {
                        let text = store.updated(&id, &version, BuiltIn::get())?;
                        plugins::write_file(&path, &text)
                    },
                    |this, (), _, _| {
                        let text = label("settings.plugins.exported");
                        this.notify_toast(ToastKind::Success, text);
                    },
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn copy_plugin_report(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = language_plugins::store() else {
            return;
        };
        let id = id.to_owned();
        self.plugin_work(
            move || store.load(&id, BuiltIn::get()),
            |this, plugin, _, cx| this.put_plugin_report(&plugin, cx),
            window,
            cx,
        );
    }

    /// Puts on the clipboard what was found of a plugin's texts, by key: for
    /// whoever writes it, in the words the command line tool uses.
    fn put_plugin_report(&mut self, plugin: &Plugin, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(plugin.report.to_string()));
        self.notify_toast(ToastKind::Success, label("settings.plugins.reportCopied"));
        cx.notify();
    }
}
