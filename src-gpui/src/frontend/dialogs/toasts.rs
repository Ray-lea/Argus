//! Toast notifications, UI background-rate restore notices, and quarter-second UI ticks.
use super::super::*;
use widgets::{Handler, Toast, ToastKind, Tone};

const GAP: f32 = 8.;
const ENTER_OFFSET: f32 = 16.;

/// Replaces the text of the live notice carrying `tag`; false when none is
/// showing and a new one is needed. A notice whose time is already up starts
/// leaving instead of being revived, so the caller gives a full new period
/// and two live notices never share the tag.
fn update_tagged_text(toasts: &mut [Toast], tag: &'static str, text: &str) -> bool {
    let now = Instant::now();
    let keep = toasts.iter().position(|toast| {
        toast.tag == Some(tag)
            && toast.leaving.is_none()
            && !toast.expires.is_some_and(|at| at <= now)
    });
    for (index, toast) in toasts.iter_mut().enumerate() {
        if Some(index) != keep && toast.tag == Some(tag) && toast.leaving.is_none() {
            toast.leaving = Some(now);
        }
    }
    if let Some(index) = keep {
        toasts[index].text = text.to_owned();
        true
    } else {
        false
    }
}

/// Fades out every live notice carrying `tag`.
fn dismiss_tag(toasts: &mut [Toast], tag: &'static str) {
    let now = Instant::now();
    for toast in toasts {
        if toast.tag == Some(tag) && toast.leaving.is_none() {
            toast.leaving = Some(now);
        }
    }
}

/// Leave a compact confirmation entirely visible if the space above it
/// holds a two-line notification with an action, including its entrance.
fn protected_area(mut footer: Bounds<Pixels>, body_top: Pixels) -> Bounds<Pixels> {
    if body_top >= px(112. + ENTER_OFFSET + 2. * GAP) && body_top < footer.top() {
        footer.size.height += footer.top() - body_top;
        footer.origin.y = body_top;
    }
    footer
}

impl Desktop {
    /// Apply tray navigation before the independent background-cadence notice.
    pub(in crate::frontend) fn restored(
        &mut self,
        info: &crate::native_runtime::RestoredInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A restore and hide between two visibility polls starts a new hidden period.
        self.hidden_since = None;
        // Leave unfinished dialog work in its original page context. Reopening
        // the current default also keeps its selection, scroll and filter.
        if self.overlay.modal.is_none()
            && let Some(page) = tray_page(
                &self.prefs.get::<String>("trayPage", "current".into()),
                &self.prefs.get("startPage", Value::Null),
                info,
            )
            && self.nav.page != page
        {
            // The window appears on that page: it is no page change to watch.
            self.act(FrontendAction::PageInPlace(page), window, cx);
        }
        self.resume_process_rows(cx);
        let tray = info.from == "tray";
        let quiet = if tray {
            "notice.trayRate"
        } else {
            "notice.minimizedRate"
        };
        if self.prefs.get::<bool>(quiet, false) || self.overlay.modal.is_some() {
            return;
        }
        let away = if tray { "tray" } else { "minimized" };
        let Some(hidden) = info.background_interval_ms else {
            return;
        };
        let field = if tray {
            "trayInterval"
        } else {
            "minimizedInterval"
        };
        let hidden = hidden as f64;
        let shown = self.interval as f64;
        if hidden <= shown || (info.away_ms as f64) <= shown {
            return;
        }
        let text = argus_core::i18n::format(
            &format!("shell.background.notice.{away}"),
            &[
                (
                    "from",
                    &crate::regional::numeric((shown / 1000.).to_string()),
                ),
                (
                    "to",
                    &crate::regional::numeric((hidden / 1000.).to_string()),
                ),
            ],
        );
        // A notice that is still showing takes the newer text instead of
        // stacking a second copy; the two quiet keys keep the sources apart.
        if update_tagged_text(&mut self.overlay.toasts, quiet, &text) {
            return;
        }
        self.push_toast(
            ToastKind::Info,
            None,
            text,
            10000,
            vec![
                (
                    label("shell.background.notice.adjust"),
                    Rc::new(
                        move |this: &mut Desktop,
                              window: &mut Window,
                              cx: &mut Context<Desktop>| {
                            let section = if tray { "components" } else { "data" };
                            this.locate_setting(section, field, window, cx)
                        },
                    ),
                ),
                (
                    label("shell.background.notice.quiet"),
                    Rc::new(
                        move |this: &mut Desktop, _: &mut Window, _: &mut Context<Desktop>| {
                            this.prefs.set(quiet, true);
                            dismiss_tag(&mut this.overlay.toasts, quiet);
                        },
                    ),
                ),
            ],
            Some(quiet),
        );
    }

    /// Shows a notice: one that something was done for three seconds, out of
    /// the way of the next action (issue #495); others for five.
    pub(in crate::frontend) fn notify_toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        let ms = match kind {
            ToastKind::Success => 3000,
            ToastKind::Info | ToastKind::Error => 5000,
        };
        self.toast_with(kind, text, ms, vec![]);
    }

    /// Shows a notice for `ms`.
    pub(in crate::frontend) fn notify_toast_for(
        &mut self,
        kind: ToastKind,
        text: impl Into<String>,
        ms: u64,
    ) {
        self.toast_with(kind, text, ms, vec![]);
    }

    /// Shows a notice for `ms` with buttons under its text; at most four at a
    /// time, the oldest giving way. Returns its id.
    pub(in crate::frontend) fn toast_with(
        &mut self,
        kind: ToastKind,
        text: impl Into<String>,
        ms: u64,
        actions: Vec<(String, Handler)>,
    ) -> u64 {
        self.toast_titled(kind, None, text, ms, actions)
    }

    /// `toast_with` under a heading: the text below it reads as its detail.
    pub(in crate::frontend) fn toast_titled(
        &mut self,
        kind: ToastKind,
        title: Option<String>,
        text: impl Into<String>,
        ms: u64,
        actions: Vec<(String, Handler)>,
    ) -> u64 {
        self.push_toast(kind, title, text, ms, actions, None)
    }

    fn push_toast(
        &mut self,
        kind: ToastKind,
        title: Option<String>,
        text: impl Into<String>,
        ms: u64,
        actions: Vec<(String, Handler)>,
        tag: Option<&'static str>,
    ) -> u64 {
        self.overlay.toast_seq += 1;
        let id = self.overlay.toast_seq;
        let now = Instant::now();
        let live = self
            .overlay
            .toasts
            .iter()
            .filter(|t| t.leaving.is_none())
            .count();
        if live >= 4 {
            let mut excess = live - 3;
            for toast in self
                .overlay
                .toasts
                .iter_mut()
                .filter(|t| t.leaving.is_none())
            {
                if excess == 0 {
                    break;
                }
                toast.leaving = Some(now);
                excess -= 1;
            }
        }
        self.overlay.toasts.push(Toast {
            id,
            kind,
            tag,
            title,
            text: text.into(),
            actions,
            born: now,
            expires: Some(now + Duration::from_millis(ms)),
            hovered: false,
            leaving: None,
        });
        id
    }

    pub(in crate::frontend) fn dismiss_toast(&mut self, id: u64) {
        if let Some(toast) = self
            .overlay
            .toasts
            .iter_mut()
            .find(|t| t.id == id && t.leaving.is_none())
        {
            toast.leaving = Some(Instant::now());
        }
    }

    /// The quarter-second clock: notices that are due leave, gone ones are
    /// dropped, and motion follows a system change when not set here.
    pub(in crate::frontend) fn tick_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut changed = false;
        for toast in &mut self.overlay.toasts {
            if toast.leaving.is_none() && toast.expires.is_some_and(|at| at <= now) {
                toast.leaving = Some(now);
                changed = true;
            }
        }
        let before = self.overlay.toasts.len();
        self.overlay.toasts.retain(|t| {
            t.leaving
                .is_none_or(|at| now.duration_since(at) < Duration::from_millis(170))
        });
        changed |= before != self.overlay.toasts.len();
        self.nav.ticks = self.nav.ticks.wrapping_add(1);
        if self.nav.ticks.is_multiple_of(4) {
            let system = crate::platform::system_motion();
            if self
                .nav
                .system_motion
                .is_some_and(|before| before != system)
            {
                self.apply_motion(cx);
                changed = true;
            }
            self.nav.system_motion = Some(system);
        }
        if self.nav.ticks.is_multiple_of(4) {
            self.announce_update(window, cx);
            changed |= self.announce_portable();
            changed |= self.announce_star();
        }
        changed |= self.tick_star();
        changed |= self.announce_administrator();
        changed |= self.announce_ai_scope(window, cx);
        changed |= self.tick_hotkey(window, cx);
        changed |= self.tick_settings();
        self.tick_rules(window, cx);
        self.tick_editor(cx);
        if changed {
            window.refresh();
            cx.notify();
        }
    }

    pub(super) fn toast_layer(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The star request keeps the corner; notices stack above it.
        let (star, star_moving) = self.star_card(window, cx).unzip();
        if self.overlay.toasts.is_empty() && star.is_none() {
            return None;
        }
        let p = self.nav.palette;
        let reduce = cx.reduce_motion();
        let viewport = window.viewport_size();
        let width = px(380.).min(viewport.width - px(40.));
        // Clear of the details pane where the list leaves room beside it: its
        // buttons at the bottom ("End all") stay in reach (issue #495).
        let pane = (self.nav.page == Page::Processes && self.details_shown())
            .then(|| px(self.details_display_width(window)) + px(28.))
            .filter(|&right| viewport.width - right >= width + px(20.));
        let mut animating = star_moving.unwrap_or(false);
        let right = pane.unwrap_or(px(20.));
        let bottom = px(40.);
        let stack = div()
            .w(width)
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(self.overlay.toasts.iter().map(|toast| {
                let id = toast.id;
                let enter = if reduce {
                    1.
                } else {
                    (toast.born.elapsed().as_secs_f32() / 0.25).min(1.)
                };
                let leave = toast.leaving.map(|at| {
                    if reduce {
                        1.
                    } else {
                        (at.elapsed().as_secs_f32() / 0.167).min(1.)
                    }
                });
                if enter < 1. || leave.is_some_and(|l| l < 1.) {
                    animating = true;
                }
                let entered = theme::ease_out(enter);
                let left = leave.map(theme::ease_in).unwrap_or(0.);
                let (glyph, color) = match toast.kind {
                    ToastKind::Error => ("WarningIcon", p.danger),
                    ToastKind::Info => ("InfoIcon", p.accent),
                    ToastKind::Success => ("CheckIcon", p.accent),
                };
                div()
                    .id(("toast", id))
                    // Above a dialog the stack handles scrolling and shields
                    // the dialog. A single card must let the wheel reach it.
                    .when(self.overlay.modal.is_none(), |card| card.occlude())
                    .relative()
                    .top(px((1. - entered) * ENTER_OFFSET))
                    .left(px(left * 24.))
                    .opacity(entered * (1. - left))
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .pl(px(12.))
                    .pr(px(8.))
                    .py(px(10.))
                    .border_1()
                    .border_color(p.stroke_strong)
                    .rounded(px(8.))
                    // Toasts omit drop shadows and separate via border + opaque surface.
                    .bg(widgets::solid(p.flyout))
                    .text_color(p.ink)
                    .text_size(theme::font(13.))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if let Some(toast) = this.overlay.toasts.iter_mut().find(|t| t.id == id) {
                            toast.hovered = *hovered;
                            // Held while the pointer is on it; it lingers 2.5 s after.
                            toast.expires = if *hovered {
                                None
                            } else {
                                Some(Instant::now() + Duration::from_millis(2500))
                            };
                        }
                        cx.notify();
                    }))
                    .child(div().mt(px(2.)).child(icon(glyph, color)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .map(|d| match &toast.title {
                                Some(title) => d
                                    .child(
                                        div().font_weight(theme::LABEL_WEIGHT).child(title.clone()),
                                    )
                                    .child(
                                        div()
                                            .mt(px(3.))
                                            .line_height(relative(1.5))
                                            .text_color(p.muted)
                                            .child(toast.text.clone()),
                                    ),
                                None => d.child(toast.text.clone()),
                            })
                            .when(!toast.actions.is_empty(), |d| {
                                d.child(
                                    div().flex().flex_wrap().gap(px(6.)).mt(px(8.)).children(
                                        toast.actions.iter().enumerate().map(
                                            |(index, (name, run))| {
                                                let run = run.clone();
                                                self.btn_small(
                                                    format!("toast-{id}-{index}"),
                                                    name.clone(),
                                                    None,
                                                    Tone::Plain,
                                                )
                                                .when(self.options.test, |button| {
                                                    let anchors = self.nav.anchors.clone();
                                                    button.child(
                                                        canvas(
                                                            move |bounds, _, _| {
                                                                anchors.borrow_mut().insert(
                                                                    format!(
                                                                        "toast-action-{id}-{index}"
                                                                    )
                                                                    .into(),
                                                                    bounds,
                                                                );
                                                            },
                                                            |_, _, _, _| {},
                                                        )
                                                        .absolute()
                                                        .inset_0(),
                                                    )
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        if this.overlay.toasts.iter().any(|t| {
                                                            t.id == id && t.leaving.is_some()
                                                        }) {
                                                            return;
                                                        }
                                                        this.dismiss_toast(id);
                                                        run(this, window, cx);
                                                        cx.notify();
                                                    },
                                                ))
                                            },
                                        ),
                                    ),
                                )
                            }),
                    )
                    .child(
                        self.btn_small(
                            format!("toast-{id}-close"),
                            "",
                            Some("DismissIcon"),
                            Tone::Ghost,
                        )
                        .when(self.options.test, |button| {
                            let anchors = self.nav.anchors.clone();
                            button.child(
                                canvas(
                                    move |bounds, _, _| {
                                        anchors
                                            .borrow_mut()
                                            .insert(format!("toast-close-{id}").into(), bounds);
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                        })
                        .accessibility_label(label("common.close"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dismiss_toast(id);
                            cx.notify();
                        })),
                    )
            }))
            .children(star);
        if animating {
            window.request_animation_frame();
        }
        // Measure the stack after the top dialog has placed its footer. Moving
        // it before prepaint keeps pointer hits and visible buttons together.
        let (stack, priority) = if let Some(modal) = &self.overlay.modal {
            let anchors = self.nav.anchors.clone();
            let key = SharedString::from(format!("modal-{}-footer", modal.id));
            let body = self
                .overlay
                .dialog_frames
                .borrow()
                .get(&modal.id)
                .map(|frame| frame.scroll.clone());
            let generation = self.overlay.toast_seq;
            let dark = p.dark;
            let layer = canvas(
                move |_, window, cx| {
                    let protected = anchors.borrow().get(&key).copied().map(|footer| {
                        protected_area(footer, body.as_ref().map_or(px(0.), |s| s.bounds().top()))
                    });
                    // Long or numerous notices can exceed the space above a
                    // compact dialog. Start at the newest and allow scrolling.
                    let mut stack = if let Some(area) = protected {
                        let scroll = scrollbar::fresh_handle("dialog-toasts", generation);
                        // A wheel notch starts a glide before it changes the
                        // offset. Pinning then would undo its first step.
                        if !scroll.gliding() && scroll.max_offset().y + scroll.offset().y <= px(0.5)
                        {
                            scroll.scroll_to_bottom();
                        }
                        div()
                            .id("dialog-toasts")
                            .occlude()
                            .w(width)
                            .max_h((area.top() - px(2. * GAP + ENTER_OFFSET)).max(px(1.)))
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .child(stack)
                            .child(scrollbar::scrollbar(
                                "dialog-toasts-scrollbar",
                                &scroll,
                                dark,
                            ))
                            .into_any_element()
                    } else {
                        stack.occlude().into_any_element()
                    };
                    let extent = stack.layout_as_root(
                        size(AvailableSpace::Definite(width), AvailableSpace::MaxContent),
                        window,
                        cx,
                    );
                    let corner = point(viewport.width - right - width, viewport.height - bottom);
                    let mut origin = point(corner.x, corner.y - extent.height);
                    if let Some(area) = protected
                        && Bounds::new(origin, extent).intersects(&area.dilate(px(GAP)))
                    {
                        origin.y = area.top() - px(GAP + ENTER_OFFSET) - extent.height;
                    }
                    stack.prepaint_at(origin, window, cx);
                    stack
                },
                |_, mut stack, window, cx| stack.paint(window, cx),
            )
            .size_full();
            (layer.into_any_element(), gpui_kit::base::TOP_PRIORITY - 1)
        } else {
            // On the page menus and drop-down lists stay above notifications.
            (
                stack
                    .absolute()
                    .right(right)
                    .bottom(bottom)
                    .into_any_element(),
                50,
            )
        };
        Some(
            deferred(
                anchored()
                    .position(point(px(0.), px(0.)))
                    .child(div().w(viewport.width).h(viewport.height).child(stack)),
            )
            .with_priority(priority)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Toast, ToastKind, dismiss_tag, update_tagged_text};
    use std::time::{Duration, Instant};

    fn toast(id: u64, tag: Option<&'static str>, text: &str) -> Toast {
        Toast {
            id,
            kind: ToastKind::Info,
            tag,
            title: None,
            text: text.to_owned(),
            actions: Vec::new(),
            born: Instant::now(),
            expires: None,
            hovered: false,
            leaving: None,
        }
    }

    #[test]
    fn a_live_notice_keeps_its_id_and_expiry_when_updated() {
        let mut toasts = vec![
            toast(1, Some("notice.minimizedRate"), "old"),
            toast(2, Some("notice.trayRate"), "tray"),
            toast(3, None, "other"),
        ];
        let expires = Instant::now() + Duration::from_secs(10);
        toasts[0].expires = Some(expires);
        assert!(update_tagged_text(
            &mut toasts,
            "notice.minimizedRate",
            "new"
        ));
        assert_eq!(toasts[0].id, 1);
        assert_eq!(toasts[0].text, "new");
        assert_eq!(toasts[0].expires, Some(expires));
        assert_eq!(toasts[1].text, "tray");
        assert_eq!(toasts[2].text, "other");
    }

    #[test]
    fn a_leaving_notice_is_not_updated_while_another_live_one_is() {
        let mut toasts = vec![
            toast(1, Some("notice.minimizedRate"), "fading"),
            toast(2, None, "other"),
            toast(3, Some("notice.minimizedRate"), "live"),
        ];
        toasts[0].leaving = Some(Instant::now());
        assert!(update_tagged_text(
            &mut toasts,
            "notice.minimizedRate",
            "new"
        ));
        assert_eq!(toasts[0].text, "fading");
        assert_eq!(toasts[1].text, "other");
        assert_eq!(toasts[2].text, "new");
    }

    #[test]
    fn no_live_notice_of_the_tag_needs_a_new_one() {
        let mut toasts = vec![toast(1, Some("notice.trayRate"), "fading")];
        toasts[0].leaving = Some(Instant::now());
        assert!(!update_tagged_text(
            &mut toasts,
            "notice.minimizedRate",
            "new"
        ));
        assert!(!update_tagged_text(&mut toasts, "notice.trayRate", "new"));
        assert_eq!(toasts[0].text, "fading");
    }

    #[test]
    fn dont_remind_me_dismisses_only_live_notices_of_that_source() {
        let mut toasts = vec![
            toast(1, Some("notice.minimizedRate"), "min"),
            toast(2, Some("notice.minimizedRate"), "min again"),
            toast(3, Some("notice.trayRate"), "tray"),
            toast(4, None, "other"),
            toast(5, Some("notice.minimizedRate"), "already leaving"),
        ];
        let earlier = Instant::now() - Duration::from_secs(1);
        toasts[4].leaving = Some(earlier);
        dismiss_tag(&mut toasts, "notice.minimizedRate");
        assert!(toasts[0].leaving.is_some());
        assert!(toasts[1].leaving.is_some());
        assert!(toasts[2].leaving.is_none());
        assert!(toasts[3].leaving.is_none());
        assert_eq!(toasts[4].leaving, Some(earlier));
    }

    #[test]
    fn an_expired_notice_is_not_reused() {
        let mut toasts = vec![
            toast(1, Some("notice.minimizedRate"), "expired"),
            toast(2, None, "other"),
        ];
        toasts[0].expires = Some(Instant::now() - Duration::from_millis(1));
        assert!(!update_tagged_text(
            &mut toasts,
            "notice.minimizedRate",
            "new"
        ));
        assert!(toasts[0].leaving.is_some());
        assert_eq!(toasts[0].text, "expired");
        assert!(toasts[1].leaving.is_none());
        assert_eq!(toasts[1].text, "other");
    }

    #[test]
    fn a_hovered_notice_without_expiry_keeps_none() {
        let mut toasts = vec![toast(1, Some("notice.minimizedRate"), "old")];
        toasts[0].hovered = true;
        assert!(update_tagged_text(
            &mut toasts,
            "notice.minimizedRate",
            "new"
        ));
        assert_eq!(toasts[0].text, "new");
        assert_eq!(toasts[0].expires, None);
        assert!(toasts[0].leaving.is_none());
    }

    #[test]
    fn an_expired_duplicate_leaves_while_another_live_one_updates() {
        let mut toasts = vec![
            toast(1, Some("notice.minimizedRate"), "expired"),
            toast(2, Some("notice.minimizedRate"), "current"),
        ];
        toasts[0].expires = Some(Instant::now() - Duration::from_millis(1));
        assert!(update_tagged_text(
            &mut toasts,
            "notice.minimizedRate",
            "new"
        ));
        assert!(toasts[0].leaving.is_some());
        assert_eq!(toasts[0].text, "expired");
        assert!(toasts[1].leaving.is_none());
        assert_eq!(toasts[1].text, "new");
    }
}
