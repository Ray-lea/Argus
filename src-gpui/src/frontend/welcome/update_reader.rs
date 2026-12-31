//! Release notes reader, changelog fold transitions, and update dialog.
use super::super::*;
use super::{
    CARD_HOVER_MS, FOLD_MAX_MS, FOLD_MIN_MS, FOLD_MS_PER_PX, FOLD_UNMEASURED_MS, ITEM_HOVER_MS,
    RISE_DISTANCE, RISE_LENGTH, RISE_STEP, RISE_STEPS, ROW_HOVER_MS, between, changelog, ease,
    offered_releases, tabular, version,
};
use crate::updater::{UpdatePhase, UpdateStatus};
use gpui_kit::component::dialog::Dialog;
use release_notes::{Kind, Note};
use widgets::{ButtonExt, Tone};

impl Desktop {
    pub(in crate::frontend) fn update_head(&self, title: String, subtitle: String) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(widgets::logo(40.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(self.dialog_title(title))
                    .when(!subtitle.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(subtitle),
                        )
                    }),
            )
            .into_any_element()
    }

    /// The channel and release date of `version` ("Stable · Released Oct 22").
    pub(in crate::frontend) fn update_subtitle(
        &self,
        status: Option<&UpdateStatus>,
        target: &str,
        offer: bool,
    ) -> String {
        let releases = if offer {
            status.map(offered_releases).unwrap_or_default()
        } else {
            changelog()
        };
        let wanted = version(target);
        let date = releases
            .iter()
            .find(|r| wanted.is_some() && version(&r.version) == wanted)
            .map(|r| r.date.clone())
            .filter(|d| !d.is_empty());
        let beta = wanted.is_some_and(|v| !v.pre.is_empty());
        [
            offer.then(|| {
                label(if beta {
                    "updates.dialog.beta"
                } else {
                    "updates.dialog.stable"
                })
            }),
            date.map(|date| tr!("updates.dialog.released", date = date)),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }

    /// This version beside the next one.
    pub(in crate::frontend) fn update_versions(
        &self,
        from: Option<&str>,
        to: &str,
        installed: bool,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Some(from) = from.filter(|f| !f.is_empty() && !to.is_empty()) else {
            return div().into_any_element();
        };
        let tile = |caption: &str, number: String, next: bool| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(14.))
                .py(px(10.))
                .border_1()
                .border_color(if next {
                    p.accent.opacity(0.4)
                } else {
                    p.stroke
                })
                .rounded(px(6.))
                .bg(if next {
                    p.accent.opacity(0.08)
                } else {
                    p.layer
                })
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(label(caption)),
                )
                .child(
                    div()
                        .text_size(theme::font(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if next { p.accent } else { p.ink })
                        .child(number),
                )
        };
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(tile(
                if installed {
                    "updates.dialog.previous"
                } else {
                    "updates.dialog.current"
                },
                from.to_owned(),
                false,
            ))
            .child(icon("ArrowRightIcon", p.muted))
            .child(tile(
                if installed {
                    "updates.dialog.current"
                } else {
                    "updates.dialog.next"
                },
                to.to_owned(),
                true,
            ))
            .into_any_element()
    }

    /// The releases between two versions, read as the website's changelog:
    /// each release's notice, introduction and changes grouped by kind
    /// (`release_body`). A single release reads on its own (the title above
    /// names it); several come in one list under their versions and dates,
    /// after a count of their changes by kind, the newest open and the others
    /// folded (all open with `open_all`). A release folds and unfolds by
    /// easing its own height, the dialog following at once; the count's row
    /// opens or folds them all. The parts come into the dialog `dialog` one
    /// after another from step `first` (`rise`). The releases are those the
    /// update `status` offers, or without one those of the app's changelog.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::frontend) fn release_reader(
        &self,
        dialog: u64,
        first: usize,
        status: Option<&UpdateStatus>,
        from: Option<&str>,
        to: &str,
        open_all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let offer = status.is_some();
        let all = match status {
            Some(status) => offered_releases(status),
            None => changelog(),
        };
        let earlier = offer
            && !all.is_empty()
            && from.is_some_and(|from| all.iter().all(|r| version(&r.version) > version(from)));
        let entries = between(all, from, to);
        let reader = div().flex().flex_col().gap(px(12.));
        if entries.is_empty() {
            let content = div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label("updates.dialog.empty"))
                .into_any_element();
            return reader
                .child(self.rise("update-rise-notes", dialog, first, content, cx))
                .child(self.website_changelog(dialog, first + 1, cx))
                .into_any_element();
        }
        let notes = entries
            .iter()
            .map(|release| release_notes::parse(&release.notes))
            .collect::<Vec<_>>();
        let mut reader = reader;
        if let [note] = notes.as_slice() {
            reader = reader.child(div().pt(px(14.)).border_t_1().border_color(p.stroke).child(
                self.release_body(
                    &format!("release-notes-{}", entries[0].version),
                    note,
                    2,
                    Some((dialog, first)),
                    window,
                    cx,
                ),
            ));
        } else {
            let folded = &self.overlay.release_folds;
            // Folds are kept as the releases turned from how they open.
            let defaults = entries
                .iter()
                .enumerate()
                .map(|(index, release)| (release.version.clone(), open_all || index == 0))
                .collect::<Vec<_>>();
            let all_open = defaults
                .iter()
                .all(|(key, default)| *default != folded.contains(key));
            let fold_all = self
                .btn_small_glyph(
                    format!("release-fold-all-{dialog}"),
                    label(if all_open {
                        "updates.dialog.collapseAll"
                    } else {
                        "updates.dialog.expandAll"
                    }),
                    if all_open {
                        "CollapseAllIcon"
                    } else {
                        "ExpandAllIcon"
                    },
                    14.,
                    Tone::Ghost,
                )
                .text_color(p.muted)
                .on_click(cx.listener(move |this, _, window, cx| {
                    // Turned: those that open otherwise than every one should.
                    let folds = defaults
                        .iter()
                        .filter(|(_, default)| *default == all_open)
                        .map(|(key, _)| key.clone())
                        .collect::<Vec<_>>();
                    this.overlay.release_folds = folds;
                    this.follow_release_folds();
                    window.refresh();
                    cx.notify();
                }));
            let mut list = div()
                .flex()
                .flex_col()
                .border_1()
                .border_color(p.stroke)
                .rounded(px(8.))
                .bg(p.layer);
            for (index, (release, note)) in entries.iter().zip(&notes).enumerate() {
                let key = release.version.clone();
                let open = (open_all || index == 0) != folded.contains(&key);
                let heights = self.overlay.release_heights.clone();
                let measured = SharedString::from(release.version.clone());
                let natural = heights.borrow().get(&measured).copied();
                // A release's first height is taken at once; a fold eases,
                // longer for longer notes, as on the website.
                let fold_ms = natural.map_or(FOLD_UNMEASURED_MS, |height| {
                    (f32::from(height) * FOLD_MS_PER_PX).clamp(FOLD_MIN_MS, FOLD_MAX_MS) as u64
                });
                let shown = gpui_kit::base::motion::transition(
                    format!("release-fold-{dialog}-{}", release.version),
                    if open { 1f32 } else { 0. },
                    theme::fluent(fold_ms, ease),
                    window,
                    cx,
                );
                let control = SharedString::from(format!("release-{}", release.version));
                let row = SharedString::from(format!("release-row-{}", release.version));
                let row_lit = self.release_lit(&row, ROW_HOVER_MS, window, cx);
                let body = (open || shown > 0.).then(|| {
                    let body = div()
                        .relative()
                        .flex_shrink_0()
                        .px(px(16.))
                        .pt(px(2.))
                        .pb(px(16.))
                        .child(self.release_body(
                            &format!("release-notes-{}", release.version),
                            note,
                            2,
                            None,
                            window,
                            cx,
                        ))
                        // Its natural height, taken while it is clipped too.
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    heights.borrow_mut().insert(measured, bounds.size.height);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        );
                    if shown >= 1. {
                        // Laid out as it is: an open release is never measured first.
                        return body.into_any_element();
                    }
                    // Clipped to its share of the height. Opening, it fades in
                    // with the height from 6 px above; folding, it fades out
                    // in place.
                    let body = if open {
                        body.top(px(-6. * (1. - shown)))
                    } else {
                        body
                    };
                    div()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .h(natural.unwrap_or(px(0.)) * shown)
                        .child(body.opacity(shown))
                        .into_any_element()
                });
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .when(index > 0, |d| d.border_t_1().border_color(p.stroke))
                        .child(
                            gpui_kit::base::Button::new(control.clone())
                                .relative()
                                .w_full()
                                .h(px(44.))
                                .px(px(14.))
                                .gap(px(10.))
                                .justify_start()
                                .rounded(px(7.))
                                // The hover light eases in and out
                                // (`release_lit`); a press shows at once.
                                .bg(p.hover.opacity(row_lit))
                                .active(move |s| s.bg(p.press))
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("{row}-probe").into()))
                                        .absolute()
                                        .inset_0()
                                        .on_hover(self.release_hovered(row.clone(), cx)),
                                )
                                .child(self.moving_icon(
                                    &control,
                                    if open { "ChevronDown" } else { "ChevronRight" },
                                    Some(p.muted),
                                    Some(px(12.)),
                                ))
                                .child(
                                    div()
                                        .text_size(theme::font(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format!("v{}", release.version)),
                                )
                                .when(offer && index == 0, |b| {
                                    b.child(
                                        self.release_badge(label("updates.dialog.next"), p.accent),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(theme::font(12.))
                                        .text_color(p.muted)
                                        .child(release.date.clone()),
                                )
                                .child(
                                    div()
                                        .ml_auto()
                                        .text_size(theme::font(12.))
                                        .text_color(p.muted)
                                        .child(tr!(
                                            "updates.dialog.changes",
                                            count = note.changes()
                                        )),
                                )
                                .child(self.icon_probe(&control))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let folds = &mut this.overlay.release_folds;
                                    if let Some(pos) = folds.iter().position(|v| v == &key) {
                                        folds.remove(pos);
                                    } else {
                                        folds.push(key.clone());
                                    }
                                    this.follow_release_folds();
                                    window.refresh();
                                    cx.notify();
                                })),
                        )
                        .children(body),
                );
            }
            reader = reader
                .child(
                    self.rise(
                        "update-rise-summary",
                        dialog,
                        first,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().child(self.change_summary(&notes)))
                            .child(fold_all),
                        cx,
                    ),
                )
                .child(self.rise("update-rise-list", dialog, first + 1, list, cx));
        }
        if earlier {
            reader = reader.child(
                self.rise(
                    "update-rise-earlier",
                    dialog,
                    first + 2,
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(label("updates.dialog.earlier")),
                    cx,
                ),
            );
        }
        reader
            .child(self.website_changelog(dialog, first + 3, cx))
            .into_any_element()
    }

    /// The way to every release's notes, on the website, under those the
    /// dialog `dialog` shows; it comes in at step `order` (`rise`).
    fn website_changelog(&self, dialog: u64, order: usize, cx: &mut Context<Self>) -> AnyElement {
        let link = self
            .btn_small(
                "release-website",
                label("updates.dialog.website"),
                Some("ExternalIcon"),
                Tone::Ghost,
            )
            .role(Role::Link)
            // The icon in line with the notes' edge.
            .ml(px(-8.))
            .on_click(cx.listener(|this, _, window, cx| {
                this.request(
                    crate::app_command::AppCommand::OpenProjectPage {
                        page: "changelog".to_owned(),
                    },
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                )
            }));
        self.rise(
            "update-rise-website",
            dialog,
            order,
            div().flex().child(link),
            cx,
        )
    }

    /// While a release folds or unfolds, its dialog takes the height it
    /// passes through at once rather than easing after it.
    fn follow_release_folds(&mut self) {
        self.overlay.dialog_follow =
            Some(Instant::now() + Duration::from_millis(FOLD_MAX_MS as u64 + 50));
    }

    /// How lit (0 to 1) the reader's card, change or release row `key` is
    /// drawn: easing over `ms` toward lit while the pointer is on it, and as
    /// gently back once it leaves, on the website's curve. Under reduced
    /// motion it is either.
    fn release_lit(
        &self,
        key: &SharedString,
        ms: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> f32 {
        let hovered = self.overlay.release_hover.borrow().as_ref() == Some(key);
        gpui_kit::base::motion::transition(
            (ElementId::Name(key.clone()), "lit"),
            if hovered { 1f32 } else { 0. },
            theme::fluent(ms, ease),
            window,
            cx,
        )
    }

    /// Notes the pointer coming onto or leaving the reader's card, change or row
    /// `key`, and draws again at once: the light starts on that frame.
    fn release_hovered(
        &self,
        key: SharedString,
        cx: &mut Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        cx.listener(move |this, hovered: &bool, _, cx| {
            let mut current = this.overlay.release_hover.borrow_mut();
            let on = current.as_ref() == Some(&key);
            if *hovered && !on {
                *current = Some(key.clone());
            } else if !*hovered && on {
                *current = None;
            } else {
                return;
            }
            drop(current);
            cx.notify();
        })
    }

    /// `element` coming into the dialog `dialog` `order` steps after it
    /// opened: a one-shot fade and rise that ends where the element is laid
    /// out, so that at rest it is drawn on whole pixels as it is. Nothing
    /// moves under reduced motion. `key` names it among the dialog's parts.
    pub(in crate::frontend) fn rise(
        &self,
        key: impl Into<SharedString>,
        dialog: u64,
        order: usize,
        element: impl IntoElement,
        cx: &App,
    ) -> AnyElement {
        let element = div().child(element);
        if cx.reduce_motion() {
            return element.into_any_element();
        }
        // Later parts wait a little longer, up to a point: a long reader
        // must not keep its last changes waiting.
        let delay = RISE_STEP * order.min(RISE_STEPS) as f32;
        let total = delay + RISE_LENGTH;
        element
            .with_animation(
                ElementId::NamedInteger(key.into(), dialog),
                Animation::new(Duration::from_secs_f32(total)),
                move |element, delta| {
                    let t = ((delta * total - delay) / RISE_LENGTH).clamp(0., 1.);
                    if t >= 1. {
                        return element;
                    }
                    let t = ease(t);
                    element
                        .relative()
                        .top(px(RISE_DISTANCE * (1. - t)))
                        .opacity(t)
                },
            )
            .into_any_element()
    }

    /// How many changes of each kind several releases bring, in the
    /// website's order of kinds, under the changelog's own headings.
    fn change_summary(&self, notes: &[Note]) -> AnyElement {
        const ORDER: [Kind; 8] = [
            Kind::Feature,
            Kind::Device,
            Kind::Fix,
            Kind::Performance,
            Kind::Breaking,
            Kind::Upgrade,
            Kind::Known,
            Kind::Other,
        ];
        let groups = notes.iter().flat_map(|note| &note.groups);
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(ORDER.into_iter().filter_map(|kind| {
                let mut of_kind = groups.clone().filter(|group| group.kind == kind);
                let first = of_kind.next()?;
                let count = first.items.len() + of_kind.map(|g| g.items.len()).sum::<usize>();
                Some(self.kind_tag(kind, &first.title, count))
            }))
            .into_any_element()
    }

    /// The update dialog's main action: install a ready update, or open the
    /// release page for a portable copy.
    pub(in crate::frontend) fn update_primary(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(status) = self.held.updates.get() else {
            return;
        };
        match status.state {
            UpdatePhase::Ready => {
                self.prefs.set("update.from", &self.held.info.version);
                self.install_update(window, cx);
            }
            UpdatePhase::Available => {
                let version = status.version.clone().unwrap_or_default();
                self.request(
                    crate::app_command::AppCommand::OpenReleasePage {
                        version,
                        portable_download: true,
                    },
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
                self.close_overlay(window, cx);
            }
            UpdatePhase::Disabled
            | UpdatePhase::Idle
            | UpdatePhase::Checking
            | UpdatePhase::UpToDate
            | UpdatePhase::Downloading
            | UpdatePhase::Installing
            | UpdatePhase::Error => {}
        }
    }

    pub(in crate::frontend) fn update_dialog(
        &self,
        dialog: Dialog,
        modal: &dialogs::Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let offer = modal.kind == super::super::dialogs::ModalKind::Update;
        let status = self.held.updates.get();
        // The updater's state while the dialog offers an update; none before
        // the status came.
        let state = status.filter(|_| offer).map(|status| status.state);
        // The installed build: what the changelog inside it describes.
        let current = if offer {
            self.held.info.version.clone()
        } else {
            env!("CARGO_PKG_VERSION").to_owned()
        };
        let target = if offer {
            status
                .and_then(|status| status.version.clone())
                .unwrap_or_default()
        } else {
            current.clone()
        };
        let from = if offer {
            Some(current.clone())
        } else {
            modal.args["from"].as_str().map(str::to_owned)
        };
        let starting = self.overlay.busy.contains("install");
        let busy = starting || state == Some(UpdatePhase::Installing);
        let title = if !offer {
            tr!("updates.dialog.installed", version = target)
        } else {
            match state {
                Some(UpdatePhase::Available) => tr!("updates.dialog.available", version = target),
                Some(UpdatePhase::Checking | UpdatePhase::Downloading) if !target.is_empty() => {
                    tr!("updates.dialog.downloading", version = target)
                }
                Some(UpdatePhase::Checking | UpdatePhase::Downloading) => {
                    label("settings.update.status.checking")
                }
                Some(UpdatePhase::Installing) => label("updates.dialog.installing"),
                Some(UpdatePhase::Ready) => tr!("updates.dialog.ready", version = target),
                Some(
                    other @ (UpdatePhase::Disabled
                    | UpdatePhase::Idle
                    | UpdatePhase::UpToDate
                    | UpdatePhase::Error),
                ) => label(&format!("settings.update.status.{}", other.as_str())),
                // The updater has not told of itself yet.
                None => label("settings.update.status.idle"),
            }
        };
        let subtitle = self.update_subtitle(status, &target, offer);
        let can_install =
            offer && matches!(state, Some(UpdatePhase::Ready | UpdatePhase::Installing));
        let can_download = offer && state == Some(UpdatePhase::Available);
        // The installer's size, once known.
        let total = status
            .and_then(|status| status.total)
            .filter(|total| *total > 0)
            .map(|total| total as f64);
        let received = status.map_or(0., |status| status.received as f64);
        let fact = |glyph: &str, text: String, color: Hsla| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(theme::font(12.))
                .text_color(color)
                .child(icon(glyph, color).size(px(14.)))
                .child(text)
        };
        let mut facts = div().flex().flex_wrap().gap(px(16.));
        if offer {
            if let Some(total) = total {
                facts = facts.child(fact(
                    "UpdateIcon",
                    if state == Some(UpdatePhase::Downloading) {
                        tr!(
                            "updates.dialog.progress",
                            received = theme::bytes(received, false),
                            total = theme::bytes(total, false)
                        )
                    } else {
                        theme::bytes(total, false)
                    },
                    p.muted,
                ));
            }
            if can_install {
                facts = facts.child(fact(
                    "ShieldIcon",
                    label("updates.dialog.verified"),
                    p.network,
                ));
            }
            if let Some(source) = status.and_then(|status| status.source.as_deref()) {
                facts = facts.child(fact(
                    "GlobeIcon",
                    tr!("updates.dialog.source", source = source),
                    p.muted,
                ));
            }
        }
        let failure = self
            .overlay
            .errors
            .get("install")
            .map(|error| error.text.clone())
            .or_else(|| {
                status
                    .filter(|_| state == Some(UpdatePhase::Error))
                    .and_then(|status| status.error.clone())
            })
            .filter(|f| !f.is_empty());
        let target_open = target.clone();
        let mut footer = self.dialog_footer().child(
            self.btn(
                format!("modal-{id}-github"),
                label("updates.dialog.github"),
                Some("ExternalIcon"),
                Tone::Ghost,
            )
            .mr_auto()
            .inert(target.is_empty())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.request(
                    crate::app_command::AppCommand::OpenReleasePage {
                        version: target_open.clone(),
                        portable_download: false,
                    },
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            })),
        );
        let primary = self.focus_for(&format!("modal-{id}-primary"), cx);
        if can_install {
            footer = footer.child(
                self.btn(format!("modal-{id}-install"), "", None, Tone::Accent)
                    .min_w(px(96.))
                    .track_focus(&primary)
                    .when(busy, |b| {
                        b.child(self.spinner(14., p.on_accent))
                            .child(label("updates.dialog.starting"))
                    })
                    .when(!busy, |b| b.child(label("updates.dialog.install")))
                    .inert(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.update_primary(window, cx))),
            );
        }
        if can_download {
            footer = footer.child(
                self.btn(
                    format!("modal-{id}-download"),
                    label("updates.dialog.download"),
                    Some("ExternalIcon"),
                    Tone::Accent,
                )
                .min_w(px(96.))
                .track_focus(&primary)
                .on_click(cx.listener(|this, _, window, cx| this.update_primary(window, cx))),
            );
        }
        footer = if can_install || can_download {
            footer.child(
                self.btn(
                    format!("modal-{id}-later"),
                    label("updates.dialog.later"),
                    None,
                    Tone::Plain,
                )
                .min_w(px(96.))
                .inert(busy)
                .on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))),
            )
        } else {
            footer.child(
                self.btn(
                    format!("modal-{id}-close"),
                    label("updates.dialog.close"),
                    None,
                    Tone::Accent,
                )
                .min_w(px(96.))
                .track_focus(&primary)
                .on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))),
            )
        };
        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .child(self.rise(
                            "update-rise-head",
                            id,
                            0,
                            self.update_head(title, subtitle),
                            cx,
                        ))
                        .child(self.rise(
                            "update-rise-versions",
                            id,
                            1,
                            self.update_versions(from.as_deref(), &target, !offer),
                            cx,
                        ))
                        .when(offer, |d| {
                            let progress = matches!(
                                state,
                                Some(UpdatePhase::Downloading | UpdatePhase::Checking)
                            )
                            .then(|| {
                                self.progress_bar(
                                    total.map(|total| (received / total).min(1.) as f32),
                                    cx,
                                )
                            });
                            d.child(
                                self.rise(
                                    "update-rise-facts",
                                    id,
                                    2,
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(14.))
                                        .child(facts)
                                        .children(progress),
                                    cx,
                                ),
                            )
                        })
                        // An offer opens its newest release; the notes of an
                        // update installed open every release it brought.
                        .child(self.release_reader(
                            id,
                            3,
                            status.filter(|_| offer),
                            from.as_deref(),
                            &target,
                            !offer,
                            window,
                            cx,
                        ))
                        .when(can_install, |d| {
                            d.child(
                                self.rise(
                                    "update-rise-hint",
                                    id,
                                    6,
                                    div()
                                        .text_size(theme::font(12.))
                                        .text_color(p.muted)
                                        .child(label("updates.dialog.hint")),
                                    cx,
                                ),
                            )
                        })
                        .when(can_download, |d| {
                            d.child(
                                self.rise(
                                    "update-rise-portable",
                                    id,
                                    6,
                                    div()
                                        .text_size(theme::font(12.))
                                        .text_color(p.muted)
                                        .child(label("updates.dialog.portable")),
                                    cx,
                                ),
                            )
                        })
                        .when_some(failure, |d, failure| {
                            d.child(
                                div()
                                    .text_size(theme::font(12.))
                                    .text_color(p.danger)
                                    .child(failure),
                            )
                        }),
                ),
            )
            .footer(self.measure(id, 1).child(footer))
    }

    /// A small tag beside a release's version.
    fn release_badge(&self, text: String, color: Hsla) -> AnyElement {
        div()
            .flex_shrink_0()
            .h(px(20.))
            .px(px(7.))
            .flex()
            .items_center()
            .rounded(px(10.))
            .bg(color.opacity(0.14))
            .text_size(theme::font(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::mix(color, self.nav.palette.ink, 0.3))
            .child(text)
            .into_any_element()
    }

    /// A kind's tag: its colour's dot, the heading and the number of changes.
    fn kind_tag(&self, kind: Kind, title: &str, count: usize) -> AnyElement {
        let p = self.nav.palette;
        let color = self.kind_color(kind);
        div()
            .h(px(22.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(11.))
            .bg(color.opacity(0.13))
            .text_size(theme::font(12.))
            .child(div().size(px(6.)).rounded_full().bg(color))
            .when(!title.is_empty(), |d| {
                d.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::mix(color, p.ink, 0.3))
                        .child(title.to_owned()),
                )
            })
            .child(
                div()
                    .text_color(p.muted)
                    .font_features(tabular())
                    .child(count.to_string()),
            )
            .into_any_element()
    }

    /// The colour a kind of change is marked with, as on the website.
    fn kind_color(&self, kind: Kind) -> Hsla {
        let p = self.nav.palette;
        match kind {
            Kind::Feature => p.network,
            Kind::Device => p.accent,
            Kind::Fix => p.cpu,
            Kind::Performance => p.io,
            Kind::Breaking => p.gpu,
            Kind::Upgrade => p.memory,
            Kind::Known | Kind::Other => p.muted,
        }
    }

    /// A release's notice, introduction and groups of changes: each group
    /// under its kind's tag with the number of changes, new features as
    /// cards (in `columns`), other changes as a list. `id` keeps the text
    /// views of one place apart from another's. With `rise`, the parts come
    /// into that dialog one after another from that step (`Desktop::rise`).
    /// Under the pointer a feature card takes its kind's colour, the line on
    /// its top edge growing, and a change is highlighted, its bullet haloed
    /// and its text brought to full contrast, to keep one's place while
    /// reading; both ease in and out on the website's timing (`release_lit`).
    pub(in crate::frontend) fn release_body(
        &self,
        id: &str,
        note: &Note,
        columns: usize,
        rise: Option<(u64, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let markdown = |key: String, text: &str| {
            gpui_kit::component::text::TextView::markdown(
                SharedString::from(key),
                SharedString::from(text.to_owned()),
            )
        };
        let mut parts: Vec<AnyElement> = Vec::new();
        if let Some(notice) = &note.notice {
            parts.push(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.io.opacity(0.35))
                    .bg(p.io.opacity(0.08))
                    .child(
                        div()
                            .mt(px(3.))
                            .child(icon("WarningIcon", p.io).size(px(14.))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(notice.clone()),
                    )
                    .into_any_element(),
            );
        }
        for (index, intro) in note.intro.iter().enumerate() {
            parts.push(
                div()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(markdown(format!("{id}-intro-{index}"), intro))
                    .into_any_element(),
            );
        }
        for (g, group) in note.groups.iter().enumerate() {
            let color = self.kind_color(group.kind);
            let tag =
                div()
                    .flex()
                    .child(self.kind_tag(group.kind, &group.title, group.items.len()));
            let cards =
                group.kind == Kind::Feature && group.items.iter().all(|item| item.label.is_some());
            let mut cells = Vec::with_capacity(group.items.len());
            for (i, item) in group.items.iter().enumerate() {
                let key = SharedString::from(format!("{id}-{g}-{i}"));
                let hover = self.release_hovered(key.clone(), cx);
                cells.push(if cards {
                    let lit = self.release_lit(&key, CARD_HOVER_MS, window, cx);
                    div()
                        .id(ElementId::Name(format!("{key}-card").into()))
                        .on_hover(hover)
                        .relative()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(theme::mix(p.stroke, color, 0.5 * lit))
                        .bg(theme::mix(p.layer_strong, color, 0.07 * lit))
                        // A line of the kind's colour along the top edge,
                        // growing out of its corner under the pointer.
                        .when(lit > 0., |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(-1.))
                                    .left(px(12.))
                                    .w(px(12. + 28. * lit))
                                    .h(px(2.))
                                    .rounded(px(1.))
                                    .bg(color.opacity(lit)),
                            )
                        })
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .when(lit > 0., |d| {
                                    d.text_color(theme::mix(
                                        p.ink,
                                        theme::mix(color, p.ink, 0.35),
                                        lit,
                                    ))
                                })
                                .child(item.label.clone().unwrap_or_default()),
                        )
                        .child(
                            div()
                                .text_size(theme::font(12.5))
                                .line_height(relative(1.55))
                                .text_color(theme::mix(p.muted, p.ink, 0.45 * lit))
                                .child(markdown(key.to_string(), &item.body)),
                        )
                        .into_any_element()
                } else {
                    let lit = self.release_lit(&key, ITEM_HOVER_MS, window, cx);
                    let text = match &item.label {
                        Some(label) => format!("**{label}** {}", item.body),
                        None => item.body.clone(),
                    };
                    // The row reaches past the text into the gutter, so the
                    // highlight under the pointer leaves the text in place.
                    let halo = 6. * lit;
                    div()
                        .id(ElementId::Name(format!("{key}-row").into()))
                        .on_hover(hover)
                        .flex()
                        .gap(px(10.))
                        .mx(px(-8.))
                        .px(px(8.))
                        .rounded(px(5.))
                        .when(lit > 0., |d| d.bg(p.hover.opacity(lit)))
                        .child(
                            div()
                                .relative()
                                .mt(px(8.))
                                .size(px(5.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(color)
                                // A halo spreading from the bullet.
                                .when(lit > 0., |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .top(px(-halo / 2.))
                                            .left(px(-halo / 2.))
                                            .size(px(5. + halo))
                                            .rounded_full()
                                            .bg(color.opacity(0.3 * lit)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                // Softer than the headings: the labels stand
                                // out by weight.
                                .text_color(theme::mix(
                                    theme::mix(p.ink, p.muted, 0.35),
                                    p.ink,
                                    lit,
                                ))
                                .child(markdown(key.to_string(), &text)),
                        )
                        .into_any_element()
                });
            }
            let items = if cards {
                div()
                    .grid()
                    .grid_cols(columns.max(1) as u16)
                    .gap(px(8.))
                    .children(cells)
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(cells)
                    .into_any_element()
            };
            parts.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(tag)
                    .child(items)
                    .into_any_element(),
            );
        }
        let parts = parts
            .into_iter()
            .enumerate()
            .map(|(index, part)| match rise {
                Some((dialog, first)) => self.rise(
                    format!("{id}-rise-{index}"),
                    dialog,
                    first + index,
                    part,
                    cx,
                ),
                None => part,
            });
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_size(theme::font(13.))
            .line_height(relative(1.6))
            .children(parts)
            .into_any_element()
    }
}
