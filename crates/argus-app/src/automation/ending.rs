//! A client's proposal to end one process, from the window that asks the
//! user to its outcome. The running Argus keeps the `Proposals`: one open at
//! a time, how long an answer may take, and how often clients may ask. The
//! bridge that proposed `watch`es for the answer and ends the process itself
//! (`argus_core::ending`); Argus never does.
//!
//! The limits hold for all clients together and live in the instance: a
//! client can start its bridge anew, and with it everything the bridge knows.

use std::collections::VecDeque;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::{Duration, Instant};

use argus_core::ProcessBirthMs;
use argus_core::ending::{EndDenied, EndOutcome};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::protocol::{EndCall, Target};

/// How long the user has to answer; no answer is a refusal.
pub const EXPIRY: Duration = Duration::from_secs(30);
/// How long an acceptance waits for the bridge, which a long answer to
/// another client may hold up. An older one no longer counts.
const COLLECT_WITHIN: Duration = Duration::from_secs(10);
/// How long the bridge may take to tell what came of it.
const REPORT_WITHIN: Duration = Duration::from_secs(15);
/// When a bridge gives up on an answer, whatever Argus says later.
const GIVE_UP: Duration = Duration::from_secs(45);
/// How often the user may be asked: so many times in this long.
const WINDOWS: usize = 5;
const WINDOWS_IN: Duration = Duration::from_secs(600);
/// After so many refusals in a row nothing is asked for this long.
const REFUSALS: u32 = 3;
const PAUSE: Duration = Duration::from_secs(600);
/// The longest reason a client may give, in characters.
pub const REASON_MAX: usize = 300;

/// `text` as one line that shows as what it holds: breaks, blank letters and
/// runs of space become one space; other controls, and the characters that
/// reorder text or are invisible, go, as do more than `MARKS` marks stacked
/// on one letter. Cut to `max` characters, the last an ellipsis.
pub fn clean(text: &str, max: usize) -> String {
    const MARKS: u32 = 3;
    let mut marks = 0;
    let visible: String = text
        .chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' | '\u{115f}' | '\u{1160}' | '\u{2800}'
            | '\u{3164}' | '\u{ffa0}' => ' ',
            c => c,
        })
        .filter(|c| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{ad}'
                        | '\u{34f}'
                        | '\u{61c}'
                        | '\u{180b}'..='\u{180f}'
                        | '\u{200b}'..='\u{200f}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2060}'..='\u{206f}'
                        | '\u{fe00}'..='\u{fe0f}'
                        | '\u{feff}'
                        | '\u{fff9}'..='\u{fffb}'
                        | '\u{1d173}'..='\u{1d17a}'
                        | '\u{e0000}'..='\u{e01ef}'
                )
        })
        .filter(|c| {
            let mark = matches!(
                c,
                '\u{300}'..='\u{36f}'
                    | '\u{1ab0}'..='\u{1aff}'
                    | '\u{1dc0}'..='\u{1dff}'
                    | '\u{20d0}'..='\u{20ff}'
                    | '\u{fe20}'..='\u{fe2f}'
            );
            marks = if mark { marks + 1 } else { 0 };
            marks <= MARKS
        })
        .collect();
    let line = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = line.chars();
    let mut cut: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        cut.pop();
        cut.push('…');
    }
    cut
}

/// The bridge that asks. Its PID may be another process's later on; both
/// together are its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asker {
    pub pid: u32,
    pub started: ProcessBirthMs,
}

/// What the window tells, all `clean`: Argus's own findings, and the reason,
/// which is the client's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub name: String,
    pub path: String,
    /// Whom the signature names, or the company the file claims.
    pub publisher: Option<String>,
    /// The publisher is the signature's, and that verifies.
    pub verified: bool,
    pub client: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// The window asks.
    Pending,
    /// Accepted then, and not collected yet.
    Accepted(Instant),
    /// The bridge took the acceptance then: it ends the process now.
    Collected(Instant),
    Refused,
    Expired,
    /// AI access or ending processes was turned off.
    Cancelled,
    /// Accepted, and the bridge never took it: nothing was ended.
    NotCarriedOut,
    /// The bridge took the acceptance and went silent: the process may have
    /// ended or not.
    Unknown,
    Done(EndOutcome),
}

#[derive(Debug, Clone)]
pub struct Proposal {
    pub id: u64,
    pub target: Target,
    pub shown: Shown,
    pub state: State,
    asker: Asker,
    since: Instant,
}

impl Proposal {
    /// What is left of the time to answer.
    pub fn left(&self, now: Instant) -> Duration {
        EXPIRY.saturating_sub(now.saturating_duration_since(self.since))
    }
}

/// Why the user is not asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// Another proposal is open.
    Open,
    /// Asked too often, or refused too often in a row: how long to wait.
    Rate(Duration),
    Paused(Duration),
}

impl Limit {
    /// For the model.
    pub fn message(self) -> String {
        let minutes = |wait: Duration| wait.as_secs().div_ceil(60).max(1);
        match self {
            Self::Open => {
                "Another request to end a process is still open. Wait for its result.".into()
            }
            Self::Rate(wait) => format!(
                "Too many requests to end a process. Argus takes the next in about {} min.",
                minutes(wait)
            ),
            Self::Paused(wait) => format!(
                "The user refused several requests or left them unanswered. Argus takes none for about {} min. Do not ask again unless the user wants it.",
                minutes(wait)
            ),
        }
    }
}

/// The answer to a bridge that asks after its proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Collected {
    Waiting,
    /// Told once: end the process now.
    Accepted,
    Refused,
    Expired,
    /// The user accepted, and the bridge asked too late to be told so.
    TooLate,
    /// No such proposal of this bridge's for this process.
    Unknown,
}

/// A line for the log: which proposal, and what became of it. No name, path,
/// client or reason: the log goes into public reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: u64,
    pub pid: u32,
    pub what: String,
}

#[derive(Debug, Default)]
pub struct Proposals {
    /// The latest, open or not.
    last: Option<Proposal>,
    /// The one before it, over by then: the window may not have told its
    /// outcome yet, nor its bridge reported it.
    displaced: Option<Proposal>,
    /// The latest ID; 0 before the first.
    count: u64,
    /// When the user was asked lately.
    asked: VecDeque<Instant>,
    /// Refusals and expiries since the last acceptance.
    refusals: u32,
    paused: Option<Instant>,
    events: Vec<Event>,
}

impl Proposals {
    pub const fn new() -> Self {
        Self {
            last: None,
            displaced: None,
            count: 0,
            asked: VecDeque::new(),
            refusals: 0,
            paused: None,
            events: Vec::new(),
        }
    }

    /// What happened since the last call, for the log.
    pub fn events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn become_state(&mut self, state: State) {
        if let Some(last) = &mut self.last {
            Self::become_of(last, &mut self.events, state);
        }
    }

    fn become_of(proposal: &mut Proposal, events: &mut Vec<Event>, state: State) {
        let what = match &state {
            State::Pending => "proposed".to_owned(),
            State::Accepted(_) => "answer=accepted".to_owned(),
            State::Collected(_) => "collected".to_owned(),
            State::Refused => "answer=refused".to_owned(),
            State::Expired => "answer=expired".to_owned(),
            State::Cancelled => "answer=cancelled".to_owned(),
            State::NotCarriedOut => "result=not carried out".to_owned(),
            State::Unknown => "result=unknown".to_owned(),
            // Kinds and codes alone: neither type carries text.
            State::Done(outcome) => format!("result={outcome:?}"),
        };
        proposal.state = state;
        events.push(Event {
            id: proposal.id,
            pid: proposal.target.pid,
            what,
        });
    }

    fn refused(&mut self, now: Instant) {
        self.refusals += 1;
        if self.refusals >= REFUSALS {
            self.refusals = 0;
            self.paused = Some(now);
        }
    }

    /// Takes the time that passed into account: every other step does first.
    fn settle(&mut self, now: Instant) {
        let Some(last) = &self.last else {
            return;
        };
        let late = |since: Instant, limit| now.saturating_duration_since(since) >= limit;
        match last.state {
            State::Pending if late(last.since, EXPIRY) => {
                self.refused(now);
                self.become_state(State::Expired);
            }
            State::Accepted(at) if late(at, COLLECT_WITHIN) => {
                self.become_state(State::NotCarriedOut);
            }
            State::Collected(at) if late(at, REPORT_WITHIN) => self.become_state(State::Unknown),
            _ => {}
        }
    }

    /// Opens a proposal; its ID.
    pub fn propose(
        &mut self,
        now: Instant,
        asker: Asker,
        target: Target,
        shown: Shown,
    ) -> Result<u64, Limit> {
        self.settle(now);
        if self.last.as_ref().is_some_and(|last| {
            matches!(
                last.state,
                State::Pending | State::Accepted(_) | State::Collected(_)
            )
        }) {
            return Err(Limit::Open);
        }
        if let Some(paused) = self.paused {
            let left = PAUSE.saturating_sub(now.saturating_duration_since(paused));
            if !left.is_zero() {
                return Err(Limit::Paused(left));
            }
            self.paused = None;
        }
        let left = |at: Instant| WINDOWS_IN.saturating_sub(now.saturating_duration_since(at));
        self.asked.retain(|&at| !left(at).is_zero());
        if self.asked.len() >= WINDOWS {
            return Err(Limit::Rate(left(self.asked[0])));
        }
        self.asked.push_back(now);
        if self.count == 0 {
            // Anywhere: a bridge that outlives this Argus still asks after
            // its earlier proposal, which is none of the next one's.
            self.count = RandomState::new().build_hasher().finish() >> 32;
        }
        self.count += 1;
        self.displaced = self.last.take();
        self.last = Some(Proposal {
            id: self.count,
            target,
            shown,
            state: State::Pending,
            asker,
            since: now,
        });
        self.become_state(State::Pending);
        Ok(self.count)
    }

    /// The latest proposal as it stands, for the window.
    pub fn view(&mut self, now: Instant) -> Option<&Proposal> {
        self.settle(now);
        self.last.as_ref()
    }

    /// The proposal `id` as it stands, while it is the latest or the one
    /// before.
    pub fn view_of(&mut self, now: Instant, id: u64) -> Option<&Proposal> {
        self.settle(now);
        [&self.last, &self.displaced]
            .into_iter()
            .flatten()
            .find(|proposal| proposal.id == id)
    }

    /// The user's answer to the proposal `id`; without effect on one that is
    /// no longer asked.
    pub fn answer(&mut self, now: Instant, id: u64, accept: bool) {
        self.settle(now);
        if !self
            .last
            .as_ref()
            .is_some_and(|last| last.id == id && last.state == State::Pending)
        {
            return;
        }
        if accept {
            self.refusals = 0;
            self.become_state(State::Accepted(now));
        } else {
            self.refused(now);
            self.become_state(State::Refused);
        }
    }

    /// The proposal `id` if this bridge made it for this process.
    fn own(&self, asker: Asker, id: u64, target: Target) -> Option<&Proposal> {
        self.last
            .as_ref()
            .filter(|last| last.id == id && last.asker == asker && last.target == target)
    }

    /// What the bridge is told of its proposal; an acceptance only once.
    pub fn collect(&mut self, now: Instant, asker: Asker, id: u64, target: Target) -> Collected {
        self.settle(now);
        match self.own(asker, id, target).map(|own| &own.state) {
            None => Collected::Unknown,
            Some(State::Pending) => Collected::Waiting,
            Some(State::Accepted(_)) => {
                self.become_state(State::Collected(now));
                Collected::Accepted
            }
            Some(State::Refused | State::Cancelled) => Collected::Refused,
            Some(State::Expired) => Collected::Expired,
            Some(State::NotCarriedOut) => Collected::TooLate,
            Some(State::Collected(_) | State::Unknown | State::Done(_)) => Collected::Unknown,
        }
    }

    /// What came of the end the bridge collected, late or not; also once
    /// another proposal has followed.
    pub fn report(
        &mut self,
        now: Instant,
        asker: Asker,
        id: u64,
        target: Target,
        outcome: EndOutcome,
    ) {
        self.settle(now);
        let collected = [&mut self.last, &mut self.displaced]
            .into_iter()
            .flatten()
            .find(|own| {
                own.id == id
                    && own.asker == asker
                    && own.target == target
                    && matches!(own.state, State::Collected(_) | State::Unknown)
            });
        if let Some(own) = collected {
            Self::become_of(own, &mut self.events, State::Done(outcome));
        }
    }

    /// AI access or ending processes was turned off: what is open goes
    /// unless the bridge has taken it, and the limits start over.
    pub fn cancel(&mut self, now: Instant) {
        self.settle(now);
        if self
            .last
            .as_ref()
            .is_some_and(|last| matches!(last.state, State::Pending | State::Accepted(_)))
        {
            self.become_state(State::Cancelled);
        }
        self.asked.clear();
        self.refusals = 0;
        self.paused = None;
    }
}

/// What the bridge tells the model of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndStatus {
    WaitingForUser,
    Refused,
    Expired,
    Done(EndOutcome),
    /// Nothing was ended, and why.
    Failed(&'static str),
}

impl EndStatus {
    /// The answer to the tool that asks for a request's result.
    pub fn told(&self, request: &str) -> Value {
        let (status, message) = match self {
            Self::WaitingForUser => (
                "waitingForUser",
                Some(
                    "The user has not answered in Argus yet. Ask for the result again in a few seconds.",
                ),
            ),
            Self::Refused => (
                "refused",
                Some(
                    "The user refused. Nothing was ended. Do not ask again unless the user wants it.",
                ),
            ),
            Self::Expired => (
                "expired",
                Some(
                    "The user did not answer in time, which counts as a refusal. Nothing was ended.",
                ),
            ),
            Self::Done(EndOutcome::Ended) => ("ended", None),
            Self::Done(EndOutcome::Ending) => (
                "ending",
                Some("The process was told to end and is still exiting."),
            ),
            Self::Done(EndOutcome::Denied(denied)) => ("failed", Some(denied_message(*denied))),
            Self::Done(EndOutcome::Failed(error)) => ("failed", Some(failed_message(error))),
            Self::Failed(why) => ("failed", Some(*why)),
        };
        json!({"requestId": request, "status": status, "message": message})
    }
}

/// Why a process is not ended, for the model.
pub fn denied_message(denied: EndDenied) -> &'static str {
    match denied {
        EndDenied::Exited => "The process has already ended.",
        EndDenied::Changed => {
            "It is not the process that was proposed: its start time or path is another. List the processes again."
        }
        EndDenied::Unreadable => "Argus could not check the process, so it was not ended.",
        EndDenied::Critical => "Windows needs this process to run. It was not ended.",
        EndDenied::CriticalityUnknown => {
            "Argus could not tell whether Windows needs this process, so it was not ended."
        }
        EndDenied::Elevated => {
            "The process runs as administrator. AI clients cannot end such processes."
        }
        EndDenied::OtherUser => "The process belongs to another user or session.",
        EndDenied::WindowsProcess => {
            "The process is part of Windows. AI clients cannot end it; the user can, in Argus."
        }
        EndDenied::Argus => "The process is part of Argus.",
        EndDenied::Client => "The process is this AI client, or was started by it or started it.",
        EndDenied::ClientUnknown => {
            "Argus could not tell which program started this MCP server, so it ends nothing for it."
        }
    }
}

/// Why Windows did not let a process be opened or ended, for the model.
pub fn failed_message(error: &argus_core::actions::ActionError) -> &'static str {
    use argus_core::actions::ActionError;
    match error {
        ActionError::NotFound => "No such process is running.",
        ActionError::AccessDenied => {
            "Windows denied access: the process is protected, runs as administrator or belongs to another user. It was not ended."
        }
        _ => "Windows could not end the process.",
    }
}

/// The bridge's part once it has proposed: asks Argus every `pause` for the
/// user's answer and, accepted, ends the process by `end`, once. `said` is
/// given what became of it. `elapsed` counts from the proposal.
///
/// It stops for good where Argus does not know the proposal, as after Argus
/// started anew: an answer it has then is to something else.
pub fn watch(
    id: u64,
    target: Target,
    ask: &mut dyn FnMut(EndCall) -> Result<Value, String>,
    pause: &dyn Fn(),
    elapsed: &dyn Fn() -> Duration,
    end: impl FnOnce() -> EndOutcome,
    said: &dyn Fn(EndStatus),
) {
    const TOO_LATE: EndStatus =
        EndStatus::Failed("Argus did not answer in time. Nothing was ended.");
    loop {
        pause();
        if elapsed() >= GIVE_UP {
            return said(TOO_LATE);
        }
        // Busy with another client, for one.
        let Ok(answer) = ask(EndCall::Collect { id, target }) else {
            continue;
        };
        match serde_json::from_value(answer) {
            Ok(Collected::Waiting) => {}
            Ok(Collected::Accepted) => break,
            Ok(Collected::Refused) => return said(EndStatus::Refused),
            Ok(Collected::Expired) => return said(EndStatus::Expired),
            Ok(Collected::TooLate) => {
                return said(EndStatus::Failed(
                    "The user accepted, but this MCP server asked for the answer too late. Nothing was ended. This was no refusal: you may request it again.",
                ));
            }
            Ok(Collected::Unknown) | Err(_) => {
                return said(EndStatus::Failed(
                    "Argus no longer knows this request. Nothing was ended.",
                ));
            }
        }
    }
    // The answer itself may have been long under way.
    if elapsed() >= GIVE_UP {
        return said(TOO_LATE);
    }
    let outcome = end();
    said(EndStatus::Done(outcome.clone()));
    for _ in 0..3 {
        let report = EndCall::Report {
            id,
            target,
            outcome: outcome.clone(),
        };
        if ask(report).is_ok() {
            return;
        }
        pause();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const BRIDGE: Asker = Asker {
        pid: 20,
        started: ProcessBirthMs(2),
    };
    const APP: Target = Target {
        pid: 100,
        started: 5,
    };
    const OTHER: Target = Target {
        pid: 101,
        started: 6,
    };

    fn secs(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    fn open(proposals: &mut Proposals, now: Instant) -> u64 {
        proposals
            .propose(now, BRIDGE, APP, Shown::default())
            .unwrap()
    }

    fn state(proposals: &mut Proposals, now: Instant) -> State {
        proposals.view(now).unwrap().state.clone()
    }

    #[test]
    fn an_acceptance_is_told_once_and_its_outcome_kept() {
        let start = Instant::now();
        let mut proposals = Proposals::new();
        let id = open(&mut proposals, start);
        assert_eq!(
            proposals.collect(start, BRIDGE, id, APP),
            Collected::Waiting
        );
        assert_eq!(proposals.view(start).unwrap().left(start), EXPIRY);
        // Nothing is ended before the user accepts.
        proposals.report(start, BRIDGE, id, APP, EndOutcome::Ended);
        assert_eq!(state(&mut proposals, start), State::Pending);
        proposals.answer(start + secs(3), id, true);
        assert_eq!(
            proposals.collect(start + secs(4), BRIDGE, id, APP),
            Collected::Accepted
        );
        assert_eq!(
            proposals.collect(start + secs(4), BRIDGE, id, APP),
            Collected::Unknown
        );
        proposals.report(start + secs(5), BRIDGE, id, APP, EndOutcome::Ended);
        assert_eq!(
            state(&mut proposals, start + secs(500)),
            State::Done(EndOutcome::Ended)
        );
        let told: Vec<String> = proposals.events().into_iter().map(|e| e.what).collect();
        assert_eq!(
            told,
            ["proposed", "answer=accepted", "collected", "result=Ended"]
        );
        assert!(proposals.events().is_empty());
    }

    #[test]
    fn no_answer_is_a_refusal() {
        let start = Instant::now();
        let mut proposals = Proposals::new();
        let id = open(&mut proposals, start);
        let last = start + EXPIRY - Duration::from_millis(1);
        assert_eq!(proposals.collect(last, BRIDGE, id, APP), Collected::Waiting);
        // Too late to accept, though nothing looked in between.
        proposals.answer(start + EXPIRY, id, true);
        assert_eq!(state(&mut proposals, start + EXPIRY), State::Expired);
        assert_eq!(
            proposals.collect(start + EXPIRY, BRIDGE, id, APP),
            Collected::Expired
        );
        let id = open(&mut proposals, start + EXPIRY);
        proposals.answer(start + EXPIRY, id, false);
        proposals.answer(start + EXPIRY, id, true);
        assert_eq!(
            proposals.collect(start + EXPIRY, BRIDGE, id, APP),
            Collected::Refused
        );
    }

    #[test]
    fn an_acceptance_nobody_takes_ends_nothing_and_a_silent_bridge_leaves_it_unknown() {
        let start = Instant::now();
        let mut proposals = Proposals::new();
        let id = open(&mut proposals, start);
        proposals.answer(start, id, true);
        let late = start + COLLECT_WITHIN;
        assert_eq!(proposals.collect(late, BRIDGE, id, APP), Collected::TooLate);
        assert_eq!(state(&mut proposals, late), State::NotCarriedOut);

        let id = open(&mut proposals, late);
        proposals.answer(late, id, true);
        assert_eq!(
            proposals.collect(late, BRIDGE, id, APP),
            Collected::Accepted
        );
        let silent = late + REPORT_WITHIN;
        assert_eq!(state(&mut proposals, silent), State::Unknown);
        // Told late, it is known after all.
        proposals.report(silent, BRIDGE, id, APP, EndOutcome::Ending);
        assert_eq!(
            state(&mut proposals, silent),
            State::Done(EndOutcome::Ending)
        );
    }

    #[test]
    fn only_the_bridge_that_asked_is_told() {
        let start = Instant::now();
        let mut proposals = Proposals::new();
        let id = open(&mut proposals, start);
        proposals.answer(start, id, true);
        for stranger in [
            Asker { pid: 21, ..BRIDGE },
            // The same PID, another process.
            Asker {
                started: ProcessBirthMs(3),
                ..BRIDGE
            },
        ] {
            assert_eq!(
                proposals.collect(start, stranger, id, APP),
                Collected::Unknown
            );
        }
        assert_eq!(
            proposals.collect(start, BRIDGE, id + 1, APP),
            Collected::Unknown
        );
        assert_eq!(
            proposals.collect(start, BRIDGE, id, APP),
            Collected::Accepted
        );
    }

    /// Argus started anew while a bridge still asks after its proposal, and
    /// the same bridge proposed the same process again: the acceptance is the
    /// later request's alone.
    #[test]
    fn an_acceptance_after_a_restart_is_for_the_later_request() {
        let start = Instant::now();
        let stale = open(&mut Proposals::new(), start);
        let mut proposals = Proposals::new();
        let id = open(&mut proposals, start);
        assert_ne!(stale, id);
        proposals.answer(start, id, true);
        assert_eq!(
            proposals.collect(start, BRIDGE, stale, APP),
            Collected::Unknown
        );
        assert_eq!(
            proposals.collect(start, BRIDGE, id, APP),
            Collected::Accepted
        );
    }

    /// The window looks every half second: a proposal that follows at once
    /// does not take the outcome before it away, nor a late report of it.
    #[test]
    fn an_outcome_outlasts_the_next_proposal() {
        let start = Instant::now();
        let mut proposals = Proposals::new();
        let id = open(&mut proposals, start);
        proposals.answer(start, id, true);
        proposals.collect(start, BRIDGE, id, APP);
        let late = start + REPORT_WITHIN;
        let next = open(&mut proposals, late);
        assert_eq!(proposals.view_of(late, id).unwrap().state, State::Unknown);
        proposals.events();
        proposals.report(late, BRIDGE, id, APP, EndOutcome::Ended);
        assert_eq!(
            proposals.view_of(late, id).unwrap().state,
            State::Done(EndOutcome::Ended)
        );
        assert_eq!(proposals.events()[0].id, id);
        // The next one is as it was.
        assert_eq!(state(&mut proposals, late), State::Pending);
        proposals.answer(late, next, false);
        open(&mut proposals, late);
        assert!(proposals.view_of(late, id).is_none());
    }

    /// Should two proposals ever share an ID, the acceptance is for the
    /// process the user saw, and the earlier process stays.
    #[test]
    fn an_acceptance_never_reaches_a_request_for_another_process() {
        let start = Instant::now();
        let mut earlier = Proposals::new();
        let stale = open(&mut earlier, start);
        let mut proposals = Proposals {
            count: stale - 1,
            ..Proposals::new()
        };
        let id = proposals
            .propose(start, BRIDGE, OTHER, Shown::default())
            .unwrap();
        assert_eq!(stale, id);
        proposals.answer(start, id, true);

        let proposals = RefCell::new(proposals);
        let asked = Cell::new(0);
        let said = RefCell::new(Vec::new());
        watch(
            stale,
            APP,
            &mut |call| {
                asked.set(asked.get() + 1);
                let EndCall::Collect { id, target } = call else {
                    panic!("reported");
                };
                Ok(json!(
                    proposals.borrow_mut().collect(start, BRIDGE, id, target)
                ))
            },
            &|| (),
            &|| secs(1),
            || panic!("ended the earlier process"),
            &|status| said.borrow_mut().push(status),
        );
        // It asked once, and the acceptance is still there for the other.
        assert_eq!(asked.get(), 1);
        assert!(matches!(said.borrow()[..], [EndStatus::Failed(_)]));
        let mut proposals = proposals.into_inner();
        proposals.report(start, BRIDGE, id, APP, EndOutcome::Ended);
        assert_eq!(
            proposals.collect(start, BRIDGE, id, OTHER),
            Collected::Accepted
        );
        // Nor does its report count for the other.
        proposals.report(start, BRIDGE, id, APP, EndOutcome::Ended);
        assert_eq!(state(&mut proposals, start), State::Collected(start));
    }

    #[test]
    fn one_is_open_at_a_time_and_only_so_many_are_asked() {
        let start = Instant::now();
        let mut proposals = Proposals::new();
        for turn in 0..WINDOWS as u64 {
            let now = start + secs(turn);
            let id = open(&mut proposals, now);
            assert_eq!(
                proposals.propose(now, BRIDGE, OTHER, Shown::default()),
                Err(Limit::Open)
            );
            proposals.answer(now, id, true);
            // Accepted and collected are open still.
            for _ in 0..2 {
                assert_eq!(
                    proposals.propose(now, BRIDGE, OTHER, Shown::default()),
                    Err(Limit::Open)
                );
                proposals.collect(now, BRIDGE, id, APP);
            }
            proposals.report(now, BRIDGE, id, APP, EndOutcome::Ended);
        }
        let now = start + secs(10);
        assert_eq!(
            proposals.propose(now, BRIDGE, APP, Shown::default()),
            Err(Limit::Rate(WINDOWS_IN - secs(10)))
        );
        open(&mut proposals, start + WINDOWS_IN);
    }

    #[test]
    fn refusals_in_a_row_pause_and_an_acceptance_starts_over() {
        let start = Instant::now();
        let refuse = |proposals: &mut Proposals, now| {
            let id = open(proposals, now);
            proposals.answer(now, id, false);
        };
        let mut proposals = Proposals::new();
        refuse(&mut proposals, start);
        refuse(&mut proposals, start);
        let id = open(&mut proposals, start);
        proposals.answer(start, id, true);
        proposals.collect(start, BRIDGE, id, APP);
        proposals.report(start, BRIDGE, id, APP, EndOutcome::Ended);
        refuse(&mut proposals, start);
        // The third in a row is one left unanswered.
        proposals.cancel(start);
        refuse(&mut proposals, start);
        refuse(&mut proposals, start);
        open(&mut proposals, start);
        let paused = start + EXPIRY;
        assert_eq!(state(&mut proposals, paused), State::Expired);
        assert_eq!(
            proposals.propose(paused + secs(1), BRIDGE, APP, Shown::default()),
            Err(Limit::Paused(PAUSE - secs(1)))
        );
        open(&mut proposals, paused + PAUSE);
    }

    #[test]
    fn turning_it_off_withdraws_what_is_not_collected() {
        let start = Instant::now();
        let mut proposals = Proposals::new();
        let id = open(&mut proposals, start);
        proposals.answer(start, id, true);
        proposals.cancel(start);
        assert_eq!(
            proposals.collect(start, BRIDGE, id, APP),
            Collected::Refused
        );
        let id = open(&mut proposals, start);
        proposals.answer(start, id, true);
        proposals.collect(start, BRIDGE, id, APP);
        proposals.cancel(start);
        assert_eq!(state(&mut proposals, start), State::Collected(start));
    }

    /// Watches over `answers`, one for each question; what was told, the
    /// questions and how often the process was ended.
    fn watched(
        answers: Vec<Result<Value, String>>,
        elapsed: Duration,
    ) -> (Vec<EndStatus>, Vec<EndCall>, u32) {
        let mut answers = answers.into_iter();
        let mut calls = Vec::new();
        let ended = Cell::new(0);
        let said = RefCell::new(Vec::new());
        let clock = Cell::new(Duration::ZERO);
        watch(
            1,
            APP,
            &mut |call| {
                calls.push(call);
                answers.next().unwrap_or(Err("busy".into()))
            },
            &|| clock.set(clock.get() + elapsed),
            &|| clock.get(),
            || {
                ended.set(ended.get() + 1);
                EndOutcome::Ended
            },
            &|status| said.borrow_mut().push(status),
        );
        (said.into_inner(), calls, ended.get())
    }

    #[test]
    fn the_process_is_ended_once_accepted_and_only_then() {
        let told = |answer: Collected| Ok(json!(answer));
        let (said, calls, ended) = watched(
            vec![
                told(Collected::Waiting),
                Err("busy".into()),
                told(Collected::Accepted),
                Err("busy".into()),
                Ok(json!({})),
            ],
            secs(1),
        );
        assert_eq!(said, [EndStatus::Done(EndOutcome::Ended)]);
        assert_eq!(ended, 1);
        assert_eq!(calls.len(), 5);
        assert_eq!(
            calls[4],
            EndCall::Report {
                id: 1,
                target: APP,
                outcome: EndOutcome::Ended
            }
        );
        for (answer, status) in [
            (told(Collected::Refused), Some(EndStatus::Refused)),
            (told(Collected::Expired), Some(EndStatus::Expired)),
            (told(Collected::TooLate), None),
            (told(Collected::Unknown), None),
            (Ok(json!("else")), None),
        ] {
            let (said, calls, ended) = watched(vec![answer], secs(1));
            assert_eq!((calls.len(), ended), (1, 0));
            match status {
                Some(status) => assert_eq!(said, [status]),
                None => assert!(matches!(said[..], [EndStatus::Failed(_)])),
            }
        }
    }

    #[test]
    fn a_bridge_without_an_answer_gives_up() {
        let (said, _, ended) = watched(Vec::new(), secs(5));
        assert!(matches!(said[..], [EndStatus::Failed(_)]));
        assert_eq!(ended, 0);
        // Accepted, but the answer came too late.
        let (said, calls, ended) = watched(vec![Ok(json!(Collected::Accepted))], GIVE_UP);
        assert!(matches!(said[..], [EndStatus::Failed(_)]));
        assert_eq!((calls.len(), ended), (0, 0));
    }

    #[test]
    fn text_shows_as_what_it_holds() {
        assert_eq!(
            clean("  one\r\n\u{2028}two\t\u{1b}[31m three\u{0} ", 100),
            "one two [31m three"
        );
        assert_eq!(
            clean(
                "a\u{202e}b\u{2066}c\u{200b}d\u{feff}e\u{e0041}f\u{ad}g",
                100
            ),
            "abcdefg"
        );
        assert_eq!(clean("\u{202e}\n\u{200f}", 100), "");
        // Letters that show as nothing push no words apart.
        assert_eq!(
            clean(
                "a\u{2800}\u{3164}\u{115f}\u{ffa0}b\u{fe0f}\u{34f}\u{e0100}\u{1d173}c",
                100
            ),
            "a bc"
        );
        assert_eq!(
            clean(&format!("e{}x\u{301}", "\u{301}".repeat(50)), 100),
            "e\u{301}\u{301}\u{301}x\u{301}"
        );
        assert_eq!(clean("12345", 5), "12345");
        assert_eq!(clean("123456", 5), "1234…");
    }

    #[test]
    fn a_result_tells_its_status() {
        for (status, name) in [
            (EndStatus::WaitingForUser, "waitingForUser"),
            (EndStatus::Refused, "refused"),
            (EndStatus::Expired, "expired"),
            (EndStatus::Done(EndOutcome::Ended), "ended"),
            (EndStatus::Done(EndOutcome::Ending), "ending"),
            (
                EndStatus::Done(EndOutcome::Denied(EndDenied::Changed)),
                "failed",
            ),
            (EndStatus::Failed("why"), "failed"),
        ] {
            let told = status.told("end-1");
            assert_eq!(told["requestId"], "end-1");
            assert_eq!(told["status"], name);
        }
    }
}
