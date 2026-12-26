//! Asks whether an AI client may end a process (`HostEvent::EndProposed`,
//! `ModalKind::AiEnd`). The program that asks ends it once the user accepts
//! (`crate::automation`); this window only answers, and tells the outcome.
//!
//! It comes up on its own, perhaps under someone's typing: Refuse has the
//! focus, and only the other button itself accepts, once the dialog has been
//! in front for a moment (`Settling`). Every other way out refuses.
use super::super::*;
use super::{Modal, ModalKind};
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::layout::anchor_probe;
use argus_app::automation::ending::{EXPIRY, Shown, State};
use argus_core::ending::EndOutcome;
use gpui_kit::component::dialog::Dialog;
use widgets::{ButtonExt, ToastKind, Tone};

/// How often the window follows the proposal.
const FOLLOW: std::time::Duration = std::time::Duration::from_millis(500);
/// How long the dialog is in front before it can be accepted.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(1);

/// Since when the user has been able to answer the dialog: the window is the
/// active one and no other dialog lies over this. Starts over whenever that
/// ends, so that the click or key that brings the dialog to the front, or is
/// already under way as it comes there, accepts nothing.
#[derive(Debug, Default)]
struct Settling(Option<Instant>);

impl Settling {
    /// Whether the dialog can be accepted at `now`.
    fn ready(&mut self, now: Instant, active: bool, on_top: bool) -> bool {
        if !(active && on_top) {
            self.0 = None;
            return false;
        }
        let since = *self.0.get_or_insert(now);
        now.saturating_duration_since(since) >= SETTLE
    }
}

/// The proposal the window follows until its outcome is told.
pub(in crate::frontend) struct Asking {
    id: u64,
    /// The user answered, and the host may not have heard it yet.
    answered: bool,
    settling: Settling,
    /// Hears of the window losing and gaining activation between two looks.
    _activation: Subscription,
}

/// What is told once a proposal is over: nothing where the user refused.
fn outcome(state: &State) -> Option<(ToastKind, &'static str)> {
    match state {
        State::Done(EndOutcome::Ended) => Some((ToastKind::Success, "actions.end.done")),
        State::Done(EndOutcome::Ending) | State::Unknown => {
            Some((ToastKind::Info, "actions.end.ai.unknown"))
        }
        State::Done(EndOutcome::Denied(_) | EndOutcome::Failed(_)) | State::NotCarriedOut => {
            Some((ToastKind::Error, "actions.end.ai.notCarriedOut"))
        }
        State::Expired => Some((ToastKind::Info, "actions.end.ai.expired")),
        State::Pending
        | State::Accepted(_)
        | State::Collected(_)
        | State::Refused
        | State::Cancelled => None,
    }
}

/// The dialog's arguments: a test opens it with them alone.
fn arguments(id: u64, pid: u32, started: i64, shown: &Shown) -> Value {
    json!({
        "id": id,
        "pid": pid,
        "createTime": started,
        "name": shown.name,
        "path": shown.path,
        "publisher": shown.publisher,
        "verified": shown.verified,
        "client": shown.client,
        "reason": shown.reason,
        "left": EXPIRY.as_secs(),
        "ready": false,
    })
}

impl Desktop {
    /// An AI client proposed ending a process: asks over whatever dialog is
    /// open. The window is brought up even where it shows already, as it may
    /// lie behind the client's.
    pub(in crate::frontend) fn end_proposed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((proposal, _)) = crate::automation::proposal() else {
            return;
        };
        if proposal.state != State::Pending {
            return;
        }
        let id = proposal.id;
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            this.unsettle_ai_end(window, cx);
        });
        self.overlay.ai_end = Some(Asking {
            id,
            answered: false,
            settling: Settling::default(),
            _activation: activation,
        });
        crate::shell::show_main(&self.host);
        let target = proposal.target;
        let args = arguments(id, target.pid, target.started, &proposal.shown);
        self.open_dialog("aiEnd", args, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(FOLLOW).await;
                let more = this
                    .update_in(cx, |this, window, cx| this.follow_ai_end(id, window, cx))
                    .unwrap_or(false);
                if !more {
                    return;
                }
            }
        })
        .detach();
    }

    /// The window was activated or left, or another dialog came over the one
    /// that asks: it has to be in front for a moment again.
    pub(super) fn unsettle_ai_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asking) = self.overlay.ai_end.as_mut() else {
            return;
        };
        asking.settling = Settling::default();
        for modal in self
            .overlay
            .modal
            .iter_mut()
            .chain(self.overlay.below.iter_mut())
            .filter(|modal| modal.kind == ModalKind::AiEnd)
        {
            modal.args["ready"] = json!(false);
        }
        window.refresh();
        cx.notify();
    }

    /// Whether the dialog that asks can be accepted now. A test instance is
    /// never activated.
    fn ai_end_ready(&mut self, id: u64, window: &Window) -> bool {
        let on_top = self.overlay.dialog_leaving.is_none()
            && self.overlay.modal.as_ref().is_some_and(|modal| {
                modal.kind == ModalKind::AiEnd && modal.args["id"].as_u64() == Some(id)
            });
        let active = self.options.test || window.is_window_active();
        self.overlay
            .ai_end
            .as_mut()
            .filter(|asking| asking.id == id)
            .is_some_and(|asking| asking.settling.ready(Instant::now(), active, on_top))
    }

    /// Brings the window up to date with its proposal; false once that is
    /// over and its outcome told.
    fn follow_ai_end(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let asks =
            |modal: &Modal| modal.kind == ModalKind::AiEnd && modal.args["id"].as_u64() == Some(id);
        let answered = self
            .overlay
            .ai_end
            .as_ref()
            .filter(|asking| asking.id == id)
            .map(|asking| asking.answered);
        let Some((proposal, left)) = crate::automation::proposal_of(id) else {
            // Two later proposals took its place: only its dialog is left.
            if self.overlay.modal.as_ref().is_some_and(asks) {
                self.begin_leaving(false, window, cx);
            }
            return self
                .overlay
                .modal
                .iter()
                .chain(&self.overlay.below)
                .any(asks);
        };
        match proposal.state {
            State::Pending if answered == Some(true) => {}
            State::Pending => {
                let ready = self.ai_end_ready(id, window);
                let modal = self
                    .overlay
                    .modal
                    .iter_mut()
                    .chain(self.overlay.below.iter_mut())
                    .find(|modal| asks(modal));
                match modal {
                    Some(modal) => {
                        modal.args["left"] = json!(left.as_millis().div_ceil(1000) as u64);
                        modal.args["ready"] = json!(ready);
                        window.refresh();
                        cx.notify();
                    }
                    // Another dialog took the place of all that were open.
                    None => self.answer_ai_end(id, false, window, cx),
                }
            }
            State::Accepted(_) | State::Collected(_) => {}
            _ => {
                if self.overlay.below.iter().any(asks) {
                    // It closes once the dialog over it has.
                    return true;
                }
                if self.overlay.modal.as_ref().is_some_and(asks) {
                    self.begin_leaving(false, window, cx);
                }
                // Another proposal may be asked by now.
                if answered.is_some() {
                    self.overlay.ai_end = None;
                }
                if let Some((kind, key)) = outcome(&proposal.state) {
                    self.notify_toast(
                        kind,
                        argus_core::i18n::format(key, &[("name", &proposal.shown.name)]),
                    );
                    cx.notify();
                }
                return false;
            }
        }
        true
    }

    fn answer_ai_end(
        &mut self,
        id: u64,
        accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(asking) = self
            .overlay
            .ai_end
            .as_mut()
            .filter(|asking| asking.id == id)
        {
            asking.answered = true;
        }
        self.request(
            AppCommand::AnswerAiEnd { id, accept },
            None,
            RequestMeta::default(),
            window,
            cx,
        );
    }

    /// The user's answer in the dialog `dialog`, which closes.
    pub(super) fn decide_ai_end(
        &mut self,
        dialog: u64,
        accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, ready)) = self
            .overlay
            .modal
            .as_ref()
            .filter(|modal| modal.id == dialog && modal.kind == ModalKind::AiEnd)
            .filter(|modal| !boolean(&modal.args, "answered"))
            .map(|modal| {
                (
                    modal.args["id"].as_u64().unwrap_or(0),
                    boolean(&modal.args, "ready"),
                )
            })
        else {
            return;
        };
        // Leaving already, it was refused. One that a test opened follows no
        // proposal: its arguments alone say whether it is ready.
        let ready = ready
            && self.overlay.dialog_leaving.is_none()
            && (self.options.fixture.is_some() || self.ai_end_ready(id, window));
        if accept && !ready {
            return;
        }
        if let Some(modal) = self.overlay.modal.as_mut() {
            modal.args["answered"] = json!(true);
        }
        self.answer_ai_end(id, accept, window, cx);
        self.begin_leaving(false, window, cx);
    }

    /// The dialog closed; however it did, no answer is a refusal.
    pub(super) fn ai_end_closed(
        &mut self,
        closed: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !boolean(&closed.args, "answered") {
            let id = closed.args["id"].as_u64().unwrap_or(0);
            self.answer_ai_end(id, false, window, cx);
        }
    }

    pub(super) fn ai_end_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let args = &modal.args;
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
        let some = |key: &str| Some(text(args, key).to_owned()).filter(|text| !text.is_empty());
        let process = self.snapshot.as_ref().and_then(|snapshot| {
            snapshot.processes.iter().find(|process| {
                Some(u64::from(process.pid)) == args["pid"].as_u64()
                    && Some(process.create_time.0) == args["createTime"].as_i64()
            })
        });
        let badge = div()
            .size(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .child(self.process_icon(process, 24., cx));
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
                        .child(match some("client") {
                            Some(client) => tr!("actions.end.ai.asks", client = client),
                            None => label("actions.end.ai.asksUnnamed"),
                        }),
                ),
        );
        let publisher = some("publisher").map(|publisher| {
            if boolean(args, "verified") {
                publisher
            } else {
                tr!("actions.end.ai.unverified", publisher = publisher)
            }
        });
        // What Argus found, apart from what the client says below it.
        let facts = [
            ("startup.column.publisher", publisher),
            ("details.inspector.path", some("path")),
            ("processes.column.pid.label", Some(args["pid"].to_string())),
        ];
        let facts = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .text_size(theme::font(12.))
            .children(facts.into_iter().map(|(name, value)| {
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .w(theme::font(88.))
                            .flex_shrink_0()
                            .text_color(p.muted)
                            .child(label(name)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(p.ink)
                            .child(value.unwrap_or_else(|| label("format.missing"))),
                    )
            }));
        let reason = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(icon("BotIcon", p.muted).size(px(14.)).flex_shrink_0())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(label("actions.end.ai.reason")),
                    ),
            )
            .child(
                div()
                    .pl(px(12.))
                    .border_l_2()
                    .border_color(p.stroke_strong)
                    .text_size(theme::font(13.))
                    .line_height(relative(1.5))
                    .text_color(p.ink)
                    .child(some("reason").unwrap_or_else(|| label("format.missing"))),
            );
        let warning = div()
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(tinted(p.heat, 0.34, 0.44))
            .bg(tinted(p.heat, 0.08, 0.12))
            .child(
                icon("WarningIcon", p.heat)
                    .size(px(14.))
                    .mt(px(2.))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(theme::font(12.))
                    .text_color(p.ink)
                    .child(label("actions.end.ai.unsaved")),
            );
        let accept = self
            .btn(
                format!("modal-{id}-accept"),
                label("common.endProcess"),
                None,
                Tone::Danger,
            )
            .min_w(px(96.))
            .inert_dimmed(!boolean(args, "ready"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.decide_ai_end(id, true, window, cx);
            }));
        let refuse = self
            .btn(
                format!("modal-{id}-refuse"),
                label("actions.end.ai.refuse"),
                None,
                Tone::Plain,
            )
            .min_w(px(96.))
            .track_focus(&self.primary_focus(id, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.decide_ai_end(id, false, window, cx);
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
                        .gap(px(14.))
                        .child(header)
                        .child(facts)
                        .child(reason)
                        .child(warning),
                ),
            )
            .footer(
                self.measure(id, 1).child(
                    self.dialog_footer()
                        .flex_wrap()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(160.))
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(theme::counted(
                                    "actions.end.ai.expires",
                                    args["left"].as_u64().unwrap_or(0),
                                    &[],
                                )),
                        )
                        .child(anchored(accept.into_any_element(), "ai-end-accept"))
                        .child(anchored(refuse.into_any_element(), "ai-end-refuse")),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{SETTLE, Settling, arguments, outcome};
    use crate::frontend::widgets::ToastKind;
    use argus_app::automation::ending::{Shown, State};
    use argus_core::ending::{EndDenied, EndOutcome};
    use std::time::{Duration, Instant};

    #[test]
    fn the_dialog_is_accepted_only_after_a_moment_in_front() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let settle = SETTLE.as_millis() as u64;
        let mut settling = Settling::default();
        // Behind the client's window for as long as it likes.
        assert!(!settling.ready(at(0), false, true));
        assert!(!settling.ready(at(20_000), false, true));
        // Activated: not by the click that did it, nor right after.
        assert!(!settling.ready(at(20_100), true, true));
        assert!(!settling.ready(at(20_100 + settle - 1), true, true));
        assert!(settling.ready(at(20_100 + settle), true, true));
        // Another dialog over it, and gone again.
        assert!(!settling.ready(at(22_000), true, false));
        assert!(!settling.ready(at(25_000), true, true));
        assert!(settling.ready(at(25_000 + settle), true, true));
        // The window left and activated again.
        assert!(!settling.ready(at(27_000), false, true));
        assert!(!settling.ready(at(28_500), true, true));
        assert!(settling.ready(at(28_500 + settle), true, true));
        // Left and back between two looks, which the window's own word tells.
        settling = Settling::default();
        assert!(!settling.ready(at(30_000), true, true));
    }

    #[test]
    fn only_an_ended_process_is_told_as_ended() {
        let told = |state: State| outcome(&state).map(|(kind, _)| kind);
        assert!(told(State::Done(EndOutcome::Ended)) == Some(ToastKind::Success));
        for state in [
            State::Done(EndOutcome::Ending),
            State::Done(EndOutcome::Denied(EndDenied::Changed)),
            State::NotCarriedOut,
            State::Unknown,
            State::Expired,
        ] {
            assert!(told(state).is_some_and(|kind| kind != ToastKind::Success));
        }
        // The user knows of these.
        assert!(told(State::Refused).is_none());
        assert!(told(State::Cancelled).is_none());
    }

    #[test]
    fn the_dialog_opens_before_it_can_be_accepted() {
        let args = arguments(3, 100, 5, &Shown::default());
        assert_eq!(args["ready"], false);
        assert_eq!(args["id"], 3);
        assert!(args.get("answered").is_none());
    }
}
