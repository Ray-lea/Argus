//! Check for updates from the About page. The page has no line telling how
//! a check went, so a check asked for there is followed through the
//! updater's state until it ends: a notice then says that this build is the
//! newest or that the check failed, and a release found opens the update
//! dialog.
use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::updater::UpdatePhase;

/// How long the notice of a failed check stays: long enough to read why.
const FAILED_MS: u64 = 8000;

/// Whether a check asked for on the About page waits for its outcome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::frontend) enum UpdateCheck {
    /// None asked for, or its outcome told.
    #[default]
    Idle,
    /// Asked for when the updater had ended `ended` checks: the first to end
    /// after that answers it, whether it began for this request or was
    /// running already. The updater's states are merged while the window
    /// has not taken them yet, so a check may end before the window hears
    /// that it checks.
    Asked { ended: u64 },
}

/// What a check asked for on the About page came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    UpToDate,
    Failed,
    Found,
}

/// Where a check `asked` for is once the updater says it is in `state`,
/// having ended `ended` checks, and the outcome to tell when that ends it.
fn follow(asked: UpdateCheck, state: UpdatePhase, ended: u64) -> (UpdateCheck, Option<Outcome>) {
    let UpdateCheck::Asked { ended: before } = asked else {
        return (UpdateCheck::Idle, None);
    };
    match state {
        // None was offered when it was asked for (`offers`): a check that
        // answers it found this one, which is told as soon as it is found,
        // not once it is downloaded.
        UpdatePhase::Available | UpdatePhase::Downloading | UpdatePhase::Ready => {
            (UpdateCheck::Idle, Some(Outcome::Found))
        }
        UpdatePhase::Checking => (asked, None),
        // No check has ended since it was asked for: what the updater says
        // is from before.
        _ if ended <= before => (asked, None),
        UpdatePhase::UpToDate => (UpdateCheck::Idle, Some(Outcome::UpToDate)),
        UpdatePhase::Error => (UpdateCheck::Idle, Some(Outcome::Failed)),
        // Cut short (the channel changed, or an install began): nothing to
        // tell.
        UpdatePhase::Disabled | UpdatePhase::Idle | UpdatePhase::Installing => {
            (UpdateCheck::Idle, None)
        }
    }
}

/// Whether the updater offers a release, which its dialog tells of: a
/// check would find nothing more.
pub(super) fn offers(state: UpdatePhase) -> bool {
    matches!(
        state,
        UpdatePhase::Ready
            | UpdatePhase::Available
            | UpdatePhase::Downloading
            | UpdatePhase::Installing
    )
}

impl Desktop {
    /// The About page's Check for updates: the dialog of a release offered
    /// already, otherwise a check, followed until it ends.
    pub(super) fn check_update_from_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .held
            .updates
            .get()
            .is_some_and(|status| offers(status.state))
        {
            self.open_dialog("update", json!({}), window, cx);
            return;
        }
        // The button waits until the updater's state is known.
        let ended = self
            .held
            .updates
            .get()
            .map_or(0, |status| status.checks_ended);
        self.nav.update_check = UpdateCheck::Asked { ended };
        self.request(
            AppCommand::CheckUpdate,
            None,
            RequestMeta::default(),
            window,
            cx,
        );
    }

    /// Follows a check asked for on the About page as the updater's state
    /// changes, and tells its outcome once it ends.
    pub(in crate::frontend) fn follow_update_check(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(status) = self.held.updates.get() else {
            return;
        };
        let error = status.error.clone().filter(|error| !error.is_empty());
        let (asked, outcome) = follow(self.nav.update_check, status.state, status.checks_ended);
        self.nav.update_check = asked;
        match outcome {
            Some(Outcome::UpToDate) => self.notify_toast(
                widgets::ToastKind::Success,
                label("settings.update.status.upToDate"),
            ),
            Some(Outcome::Failed) => match error {
                Some(error) => {
                    self.toast_titled(
                        widgets::ToastKind::Error,
                        Some(label("settings.update.status.error")),
                        error,
                        FAILED_MS,
                        vec![],
                    );
                }
                None => self.notify_toast(
                    widgets::ToastKind::Error,
                    label("settings.update.status.error"),
                ),
            },
            // Unless another dialog is open or the window is away: the
            // notice of an update tells of it then (`announce_update`).
            Some(Outcome::Found) => {
                let shown = self.host.get_window("main").is_some_and(|w| {
                    w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
                });
                if shown && self.overlay.modal.is_none() {
                    self.open_dialog("update", json!({}), window, cx);
                }
            }
            None => return,
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Outcome, UpdateCheck, follow};
    use crate::update_state::{Inner, UpdateStatus};
    use crate::updater::UpdatePhase;

    /// Asked for when the updater had ended three checks.
    const ASKED: UpdateCheck = UpdateCheck::Asked { ended: 3 };

    /// The states the window hears after the click, each with the checks
    /// ended by then.
    fn walk(states: &[(UpdatePhase, u64)]) -> (UpdateCheck, Vec<Outcome>) {
        let mut asked = ASKED;
        let mut told = Vec::new();
        for &(state, ended) in states {
            let (next, outcome) = follow(asked, state, ended);
            asked = next;
            told.extend(outcome);
        }
        (asked, told)
    }

    #[test]
    fn a_check_ends_in_one_outcome() {
        use UpdatePhase::*;
        // The outcome, then the check counted as ended.
        assert_eq!(
            walk(&[(Checking, 3), (UpToDate, 3), (UpToDate, 4)]),
            (UpdateCheck::Idle, vec![Outcome::UpToDate])
        );
        assert_eq!(
            walk(&[(Checking, 3), (Error, 3), (Error, 4)]),
            (UpdateCheck::Idle, vec![Outcome::Failed])
        );
        // Downloading and then ready: the dialog opens once, as soon as the
        // release is found.
        assert_eq!(
            walk(&[(Checking, 3), (Downloading, 3), (Ready, 3), (Ready, 4)]),
            (UpdateCheck::Idle, vec![Outcome::Found])
        );
        assert_eq!(
            walk(&[(Checking, 3), (Available, 4)]),
            (UpdateCheck::Idle, vec![Outcome::Found])
        );
        // Cut short by a channel change: nothing to tell, nor anything left
        // to wait for, so a later check is not taken for this one.
        assert_eq!(
            walk(&[(Checking, 3), (Idle, 4)]),
            (UpdateCheck::Idle, vec![])
        );
        assert_eq!(
            walk(&[(Idle, 4), (UpToDate, 5)]),
            (UpdateCheck::Idle, vec![])
        );
    }

    /// The updater's states merge while the window has not taken them, so
    /// the window may never hear that it checks.
    #[test]
    fn an_outcome_is_told_without_the_checking_state_before_it() {
        use UpdatePhase::*;
        assert_eq!(
            walk(&[(UpToDate, 4)]),
            (UpdateCheck::Idle, vec![Outcome::UpToDate])
        );
        assert_eq!(
            walk(&[(Error, 4)]),
            (UpdateCheck::Idle, vec![Outcome::Failed])
        );
        assert_eq!(
            walk(&[(Available, 3)]),
            (UpdateCheck::Idle, vec![Outcome::Found])
        );
    }

    #[test]
    fn what_comes_before_the_check_is_not_its_outcome() {
        use UpdatePhase::*;
        // States from before the click, heard late: no check has ended since.
        assert_eq!(
            walk(&[(UpToDate, 3), (Error, 3), (Idle, 3), (Error, 2)]),
            (ASKED, vec![])
        );
        // Then the check itself.
        assert_eq!(
            walk(&[(Error, 3), (Checking, 3), (UpToDate, 4)]),
            (UpdateCheck::Idle, vec![Outcome::UpToDate])
        );
        // Before any check: idle is no outcome either.
        assert_eq!(
            follow(UpdateCheck::Asked { ended: 0 }, Idle, 0),
            (UpdateCheck::Asked { ended: 0 }, None)
        );
    }

    /// A check of the channel before ended with what it found dropped, and
    /// looks again for the new one: that ends the request.
    #[test]
    fn a_check_looking_again_is_followed_to_its_end() {
        use UpdatePhase::*;
        assert_eq!(
            walk(&[(Checking, 4), (UpToDate, 4), (UpToDate, 5)]),
            (UpdateCheck::Idle, vec![Outcome::UpToDate])
        );
    }

    #[test]
    fn nothing_is_told_unless_asked() {
        for state in [
            UpdatePhase::Checking,
            UpdatePhase::UpToDate,
            UpdatePhase::Error,
            UpdatePhase::Ready,
        ] {
            assert_eq!(
                follow(UpdateCheck::Idle, state, 9),
                (UpdateCheck::Idle, None)
            );
        }
    }

    /// The updater and the window together: a check that fails or finds
    /// nothing before the window takes any of its states is told from the
    /// last state alone, the one the merged events leave.
    #[test]
    fn a_check_is_told_from_the_last_state_alone() {
        for (end, outcome) in [
            (UpdatePhase::UpToDate, Outcome::UpToDate),
            (UpdatePhase::Error, Outcome::Failed),
        ] {
            let mut inner = Inner::new(UpdateStatus::default());
            // An earlier check, ended the same way.
            let earlier = inner.begin_check().unwrap();
            inner.status.state = end;
            assert_eq!(inner.end_check(earlier), None);
            let held = inner.told();
            let asked = UpdateCheck::Asked {
                ended: held.checks_ended,
            };
            let generation = inner.begin_check().unwrap();
            inner.status.state = UpdatePhase::Checking;
            inner.status.state = end;
            // Its outcome, not yet counted: the same as the state before.
            let told = inner.told();
            assert_eq!(follow(asked, told.state, told.checks_ended), (asked, None));
            assert_eq!(inner.end_check(generation), None);
            let told = inner.told();
            assert_eq!(
                follow(asked, told.state, told.checks_ended),
                (UpdateCheck::Idle, Some(outcome))
            );
        }

        // The channel changed during the check, with nothing asked for
        // since: it ends with nothing to tell.
        let mut inner = Inner::new(UpdateStatus::default());
        let asked = UpdateCheck::Asked {
            ended: inner.told().checks_ended,
        };
        let generation = inner.begin_check().unwrap();
        inner.status.state = UpdatePhase::Checking;
        assert!(inner.reset());
        assert_eq!(inner.end_check(generation), None);
        let told = inner.told();
        assert_eq!(
            follow(asked, told.state, told.checks_ended),
            (UpdateCheck::Idle, None)
        );
    }
}
