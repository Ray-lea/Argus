//! Lifetime of the request that acquired the instance lock. Forwarded
//! probes must never close an existing window or satisfy its watchdog.
use argus_service::taskmgr::ready::Entry;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Inactive,
    Probe { acknowledged: bool, keep: bool },
    Exiting,
    Show,
    TimedOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterProbe {
    Exit,
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Timeout {
    Probe { keep: bool },
    Show,
}

static STATE: Mutex<State> = Mutex::new(State::Inactive);

impl State {
    fn start(entry: Option<Entry>) -> Self {
        match entry {
            None => Self::Inactive,
            Some(Entry::Probe) => Self::Probe {
                acknowledged: false,
                keep: false,
            },
            Some(Entry::Show | Entry::Invalid) => Self::Show,
        }
    }

    fn probe_done(&mut self) {
        if let Self::Probe { acknowledged, .. } = self {
            *acknowledged = true;
        }
    }

    /// Return whether the caller must attach the deferred shell indicators.
    /// A plain second launch has no launcher handshake of its own.
    fn promote(&mut self, task_manager: bool) -> bool {
        let Self::Probe { keep, .. } = self else {
            return false;
        };
        let attach = !*keep;
        if task_manager {
            *self = Self::Show;
        } else {
            *keep = true;
        }
        attach
    }

    fn finish_probe(&mut self, pending: bool) -> Option<AfterProbe> {
        if let Self::Probe {
            acknowledged: true,
            keep,
        } = *self
            && !pending
        {
            *self = if keep { Self::Inactive } else { Self::Exiting };
            Some(if keep {
                AfterProbe::Keep
            } else {
                AfterProbe::Exit
            })
        } else {
            None
        }
    }

    fn finish_show(&mut self) -> bool {
        if *self != Self::Show {
            return false;
        }
        *self = Self::Inactive;
        true
    }

    fn timeout(&mut self) -> Option<Timeout> {
        let failure = match *self {
            Self::Probe {
                acknowledged: false,
                keep,
            } => Timeout::Probe { keep },
            Self::Show => Timeout::Show,
            _ => return None,
        };
        *self = match failure {
            Timeout::Probe { keep: true } => Self::Inactive,
            _ => Self::TimedOut,
        };
        Some(failure)
    }
}

pub(crate) fn start(entry: Option<Entry>) {
    *STATE.lock().unwrap() = State::start(entry);
}

pub(crate) fn is_probe() -> bool {
    matches!(*STATE.lock().unwrap(), State::Probe { .. })
}

pub(crate) fn exiting() -> bool {
    *STATE.lock().unwrap() == State::Exiting
}

pub(crate) fn promote(task_manager: bool) -> bool {
    STATE.lock().unwrap().promote(task_manager)
}

pub(crate) fn finish_probe(pending: bool) -> Option<AfterProbe> {
    STATE.lock().unwrap().finish_probe(pending)
}

// The watchdog must see SetEvent and its successful state transition as
// one operation. A failed signal must leave the request outstanding.
pub(crate) fn acknowledge_probe(signal: impl FnOnce() -> bool) {
    let mut state = STATE.lock().unwrap();
    if signal() {
        state.probe_done();
    }
}

pub(crate) fn acknowledge_show(signal: impl FnOnce() -> bool) -> bool {
    let mut state = STATE.lock().unwrap();
    signal() && state.finish_show()
}

pub(crate) fn timeout() -> Option<Timeout> {
    STATE.lock().unwrap().timeout()
}

#[cfg(test)]
mod tests {
    use super::{AfterProbe, Entry, State, Timeout};

    #[test]
    fn signalling_done_is_serialized_with_the_watchdog() {
        // Never modify the shared start state in a parallel test.
        let failed_signal = || {
            assert!(matches!(
                super::STATE.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ));
            false
        };
        super::acknowledge_probe(failed_signal);
        assert!(!super::acknowledge_show(failed_signal));
    }

    #[test]
    fn only_the_acknowledged_starting_probe_exits() {
        let mut probe = State::start(Some(Entry::Probe));
        assert_eq!(probe.finish_probe(false), None);
        probe.probe_done();
        assert_eq!(probe.finish_probe(false), Some(AfterProbe::Exit));
        assert_eq!(probe, State::Exiting);
        assert!(!probe.promote(false));
        assert_eq!(probe.timeout(), None);
        for entry in [None, Some(Entry::Show)] {
            let mut existing = State::start(entry);
            existing.probe_done();
            assert_eq!(existing.finish_probe(false), None);
        }
    }

    #[test]
    fn an_ordinary_second_launch_keeps_the_owner_without_faking_an_ack() {
        let mut start = State::start(Some(Entry::Probe));
        assert!(start.promote(false));
        assert!(!start.promote(false));
        assert_eq!(start.finish_probe(false), None);
        start.probe_done();
        assert_eq!(start.finish_probe(false), Some(AfterProbe::Keep));
    }

    #[test]
    fn a_failed_probe_logs_once_and_keeps_an_ordinary_or_sign_in_launch() {
        let mut start = State::start(Some(Entry::Probe));
        assert!(start.promote(false));
        assert_eq!(start.timeout(), Some(Timeout::Probe { keep: true }));
        assert_eq!(start, State::Inactive);
        assert_eq!(start.timeout(), None);
        start.probe_done();
        assert_eq!(start.finish_probe(false), None);
    }

    #[test]
    fn show_in_this_or_the_next_batch_needs_a_repaint() {
        for already_showing in [false, true] {
            let mut start = State::start(Some(Entry::Probe));
            if already_showing {
                assert!(start.promote(true));
            }
            start.probe_done();
            assert_eq!(start.finish_probe(true), None);
            assert_eq!(start.promote(true), !already_showing);
            assert_eq!(start.finish_probe(false), None);
            let mut stalled = start;
            assert_eq!(stalled.timeout(), Some(Timeout::Show));
            assert!(start.finish_show());
            assert_eq!(start.timeout(), None);
        }
    }

    #[test]
    fn watchdog_distinguishes_a_missing_probe_from_a_missing_frame() {
        for (entry, expected) in [
            (Entry::Probe, Timeout::Probe { keep: false }),
            (Entry::Show, Timeout::Show),
        ] {
            let mut start = State::start(Some(entry));
            assert_eq!(start.timeout(), Some(expected));
            assert_eq!(start.timeout(), None);
            assert!(!start.finish_show());
        }
        let mut start = State::start(Some(Entry::Probe));
        start.probe_done();
        assert_eq!(start.timeout(), None);
        assert_eq!(start.finish_probe(false), Some(AfterProbe::Exit));
        let mut start = State::start(Some(Entry::Show));
        assert!(start.finish_show());
        assert_eq!(start.timeout(), None);
        assert_eq!(State::start(None).timeout(), None);
    }
}
