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

/// How far a check asked for on the About page has come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::frontend) enum UpdateCheck {
    /// None asked for, or its outcome told.
    #[default]
    Idle,
    /// Asked for; the updater has not said yet that it checks.
    Sent,
    /// The updater checks.
    Checking,
}

/// What a check asked for on the About page came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    UpToDate,
    Failed,
    Found,
}

/// Where a check that had come to `asked` is once the updater says it is
/// in `state`, and the outcome to tell when that ends it.
fn follow(asked: UpdateCheck, state: UpdatePhase) -> (UpdateCheck, Option<Outcome>) {
    match (asked, state) {
        (UpdateCheck::Idle, _) => (UpdateCheck::Idle, None),
        (_, UpdatePhase::Checking) => (UpdateCheck::Checking, None),
        // Until the updater says it checks, what it says is from before.
        (UpdateCheck::Sent, _) => (UpdateCheck::Sent, None),
        (UpdateCheck::Checking, UpdatePhase::UpToDate) => {
            (UpdateCheck::Idle, Some(Outcome::UpToDate))
        }
        (UpdateCheck::Checking, UpdatePhase::Error) => (UpdateCheck::Idle, Some(Outcome::Failed)),
        (
            UpdateCheck::Checking,
            UpdatePhase::Available | UpdatePhase::Downloading | UpdatePhase::Ready,
        ) => (UpdateCheck::Idle, Some(Outcome::Found)),
        // Cut short (the settings changed, or an install began): nothing
        // to tell.
        (
            UpdateCheck::Checking,
            UpdatePhase::Disabled | UpdatePhase::Idle | UpdatePhase::Installing,
        ) => (UpdateCheck::Idle, None),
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
        self.nav.update_check = UpdateCheck::Sent;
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
        let (asked, outcome) = follow(self.nav.update_check, status.state);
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
    use crate::updater::UpdatePhase;

    /// The steps a check asked for goes through, from the click.
    fn walk(states: &[UpdatePhase]) -> (UpdateCheck, Vec<Outcome>) {
        let mut asked = UpdateCheck::Sent;
        let mut told = Vec::new();
        for &state in states {
            let (next, outcome) = follow(asked, state);
            asked = next;
            told.extend(outcome);
        }
        (asked, told)
    }

    #[test]
    fn a_check_ends_in_one_outcome() {
        use UpdatePhase::*;
        assert_eq!(
            walk(&[Checking, UpToDate]),
            (UpdateCheck::Idle, vec![Outcome::UpToDate])
        );
        assert_eq!(
            walk(&[Checking, Error]),
            (UpdateCheck::Idle, vec![Outcome::Failed])
        );
        // Downloading and then ready: the dialog opens once.
        assert_eq!(
            walk(&[Checking, Downloading, Ready]),
            (UpdateCheck::Idle, vec![Outcome::Found])
        );
        assert_eq!(
            walk(&[Checking, Available]),
            (UpdateCheck::Idle, vec![Outcome::Found])
        );
        assert_eq!(walk(&[Checking, Idle]), (UpdateCheck::Idle, vec![]));
    }

    #[test]
    fn what_comes_before_the_check_is_not_its_outcome() {
        use UpdatePhase::*;
        // A state from before the click, then the check itself.
        assert_eq!(walk(&[UpToDate, Error]), (UpdateCheck::Sent, vec![]));
        assert_eq!(
            walk(&[Error, Checking, UpToDate]),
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
            assert_eq!(follow(UpdateCheck::Idle, state), (UpdateCheck::Idle, None));
        }
    }
}
