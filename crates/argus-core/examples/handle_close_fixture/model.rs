//! A deliberately isolated prototype of scope checks, witnesses and uncertain results.

use super::{Result, ensure, native, owned};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Closed,
    PidMismatch,
    BirthMismatch,
    ImageMismatch,
    OwnerMismatch,
    SessionMismatch,
    Elevated,
    ScopeUnavailable,
    ObjectUnavailable,
    ObjectMismatch,
    IdentityChanged,
    Expired,
    ReplayBlocked,
    UnknownTargetBlocked,
    Unknown,
    NativeResultUnknown(i32),
}

pub type ProbeResult<T> = std::result::Result<T, Outcome>;

pub fn scope(actual: &native::Identity, expected: &native::Identity) -> ProbeResult<()> {
    if actual.elevated {
        return Err(Outcome::Elevated);
    }
    if actual.pid != expected.pid {
        return Err(Outcome::PidMismatch);
    }
    if actual.birth_ticks != expected.birth_ticks {
        return Err(Outcome::BirthMismatch);
    }
    // This fixture creates canonical, distinct paths and requires exact equality.
    // It does not pretend to implement the production Windows path matcher.
    if actual.image != expected.image {
        return Err(Outcome::ImageMismatch);
    }
    if actual.owner != expected.owner {
        return Err(Outcome::OwnerMismatch);
    }
    if actual.session != expected.session {
        return Err(Outcome::SessionMismatch);
    }
    Ok(())
}

pub struct Ticket {
    process: native::Owned,
    pub witness: native::Owned,
    expected: native::Identity,
    selected: native::Object,
    source: u64,
    prepared: Instant,
    consumed: bool,
    pub close_calls: u32,
}

impl Ticket {
    pub fn prepare(
        process: native::Owned,
        expected: native::Identity,
        source: u64,
        selected: native::Object,
    ) -> ProbeResult<Self> {
        scope(
            &native::identity(process.0).map_err(|_| Outcome::ScopeUnavailable)?,
            &expected,
        )?;
        let witness =
            native::duplicate(process.0, source).map_err(|_| Outcome::ObjectUnavailable)?;
        let actual = native::object(witness.0).map_err(|_| Outcome::ObjectUnavailable)?;
        if actual != selected {
            return Err(Outcome::ObjectMismatch);
        }
        Ok(Self {
            process,
            witness,
            expected,
            selected,
            source,
            prepared: Instant::now(),
            consumed: false,
            close_calls: 0,
        })
    }

    pub fn check(&self) -> ProbeResult<native::Owned> {
        if self.prepared.elapsed() > Duration::from_secs(30) {
            return Err(Outcome::Expired);
        }
        scope(
            &native::identity(self.process.0).map_err(|_| Outcome::ScopeUnavailable)?,
            &self.expected,
        )?;
        let current = native::duplicate(self.process.0, self.source)
            .map_err(|_| Outcome::ObjectUnavailable)?;
        if !native::same(self.witness.0, current.0) {
            return Err(Outcome::IdentityChanged);
        }
        if native::object(current.0).map_err(|_| Outcome::ObjectUnavailable)? != self.selected {
            return Err(Outcome::ObjectMismatch);
        }
        Ok(current)
    }

    pub fn expire(&mut self) {
        self.prepared = Instant::now() - Duration::from_secs(31);
    }

    pub fn commit(&mut self) -> Outcome {
        if self.consumed {
            return Outcome::ReplayBlocked;
        }
        self.consumed = true;
        let _current = match self.check() {
            Ok(current) => current,
            Err(outcome) => return outcome,
        };
        self.close_calls += 1;
        native_outcome(native::close_source(self.process.0, self.source))
    }
}

fn native_outcome(result: std::result::Result<(), i32>) -> Outcome {
    match result {
        Ok(()) => Outcome::Closed,
        Err(code) => Outcome::NativeResultUnknown(code),
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Started,
    Closed,
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Completion {
    request_id: String,
    outcome: Outcome,
    close_calls: u32,
}

pub fn completion(request_id: &str, value: Value) -> State {
    match serde_json::from_value::<Completion>(value) {
        Ok(reply)
            if reply.request_id == request_id
                && reply.outcome == Outcome::Closed
                && reply.close_calls == 1 =>
        {
            State::Closed
        }
        _ => State::Unknown,
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    pid: u32,
    birth: String,
    state: State,
}

pub struct Journal {
    path: PathBuf,
    entries: BTreeMap<String, Entry>,
    pub submissions: usize,
}

impl Journal {
    pub fn load(path: &Path) -> Result<Self> {
        let mut entries = BTreeMap::new();
        if path.exists() {
            ensure(
                std::fs::metadata(path)?.len() <= 65536,
                "fixture journal exceeded its bound",
            )?;
            for line in BufReader::new(std::fs::File::open(path)?).lines() {
                let mut entry: Entry = serde_json::from_str(&line?)?;
                // An interrupted Started record is never interpreted as not run.
                if entry.state == State::Started {
                    entry.state = State::Unknown;
                }
                entries.insert(entry.id.clone(), entry);
            }
        }
        Ok(Self {
            path: path.to_owned(),
            entries,
            submissions: 0,
        })
    }

    pub fn begin(&mut self, id: &str, target: &native::Identity) -> Result<ProbeResult<()>> {
        if self.entries.contains_key(id) {
            return Ok(Err(Outcome::ReplayBlocked));
        }
        if self.entries.values().any(|entry| {
            entry.pid == target.pid
                && entry.birth == target.birth_ticks
                && matches!(entry.state, State::Started | State::Unknown)
        }) {
            return Ok(Err(Outcome::UnknownTargetBlocked));
        }
        self.append(Entry {
            id: id.into(),
            pid: target.pid,
            birth: target.birth_ticks.clone(),
            state: State::Started,
        })?;
        self.submissions += 1;
        Ok(Ok(()))
    }

    pub fn finish(&mut self, id: &str, state: State) -> Result<()> {
        let mut entry = self
            .entries
            .get(id)
            .ok_or("unstarted fixture operation")?
            .clone();
        ensure(
            entry.state == State::Started,
            "fixture terminal result cannot be overwritten",
        )?;
        entry.state = state;
        self.append(entry)
    }

    pub fn state(&self, id: &str) -> Option<State> {
        self.entries.get(id).map(|entry| entry.state)
    }

    fn append(&mut self, entry: Entry) -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        serde_json::to_writer(&mut file, &entry)?;
        file.write_all(b"\n")?;
        file.sync_data()?;
        self.entries.insert(entry.id.clone(), entry);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    None,
    ExitBeforeClose,
    ExitAfterClose,
    DelayAfterClose,
}

#[derive(Serialize, Deserialize)]
pub struct ActorInit {
    pub request_id: String,
    pub process: u64,
    pub expected: native::Identity,
    pub source: u64,
    pub selected: native::Object,
    pub fault: Fault,
}

pub fn actor() -> Result<()> {
    let mut input = BufReader::new(std::io::stdin().lock());
    let init: ActorInit =
        serde_json::from_value(owned::read_line(&mut input)?.ok_or("missing actor gate")?)?;
    // A process capability is transferred into this owned actor by its parent.
    // No OpenProcess, external PID argument, enumeration or service is available.
    ensure(
        init.expected.image.contains("\\argus-handle-fixture-")
            && init.expected.image.ends_with("\\Contoso.HandleFixture.exe"),
        "actor accepts only the temporary fixture image",
    )?;
    let process = native::Owned(native::handle(init.process));
    let mut ticket = Ticket::prepare(process, init.expected, init.source, init.selected)
        .map_err(|outcome| format!("actor preparation: {outcome:?}"))?;
    owned::reply(json!({"ready":true,"requestId":init.request_id}))?;
    let Some(command) = owned::read_line(&mut input)? else {
        return Ok(());
    };
    ensure(command["commit"] == true, "invalid actor commit")?;
    if matches!(init.fault, Fault::ExitBeforeClose) {
        return Ok(());
    }
    let outcome = ticket.commit();
    match init.fault {
        Fault::ExitAfterClose => return Ok(()),
        Fault::DelayAfterClose => std::thread::sleep(Duration::from_secs(2)),
        _ => {}
    }
    owned::reply(serde_json::to_value(Completion {
        request_id: init.request_id,
        outcome,
        close_calls: ticket.close_calls,
    })?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_failure_is_not_a_definite_no_effect_result() {
        assert_eq!(native_outcome(Err(-1)), Outcome::NativeResultUnknown(-1));
        assert_eq!(native_outcome(Ok(())), Outcome::Closed);
    }

    #[test]
    fn only_matching_single_close_acknowledgements_are_successful() {
        let ack = json!({"requestId":"one","outcome":"closed","closeCalls":1});
        assert_eq!(completion("one", ack.clone()), State::Closed);
        assert_eq!(completion("another", ack), State::Unknown);
        assert_eq!(
            completion(
                "one",
                json!({"requestId":"one","outcome":"closed","closeCalls":0})
            ),
            State::Unknown
        );
        assert_eq!(
            completion(
                "one",
                json!({"requestId":"one","outcome":"unknown","closeCalls":1})
            ),
            State::Unknown
        );
        assert_eq!(completion("one", json!({"ready":true})), State::Unknown);
    }

    fn example_identity() -> native::Identity {
        native::Identity {
            pid: 123,
            birth_ticks: "134112345678901234".into(),
            image: "C:\\Contoso\\a\\Fixture.exe".into(),
            owner: vec![1, 2, 3],
            session: 1,
            elevated: false,
        }
    }

    #[test]
    fn scope_does_not_fold_paths_or_round_birth_timestamps() {
        let actual = example_identity();
        assert_eq!(scope(&actual, &actual), Ok(()));
        let mut expected = actual.clone();
        expected.birth_ticks = "134112345678901235".into();
        assert_eq!(scope(&actual, &expected), Err(Outcome::BirthMismatch));
        expected = actual.clone();
        expected.image = "C:\\Contoso\\b\\Fixture.exe".into();
        assert_eq!(scope(&actual, &expected), Err(Outcome::ImageMismatch));
        expected.image = "Fixture.exe".into();
        assert_eq!(scope(&actual, &expected), Err(Outcome::ImageMismatch));
    }

    #[test]
    fn full_filetime_survives_json_without_a_float() {
        let actual = example_identity();
        let value = serde_json::to_value(&actual).unwrap();
        assert!(value["birth_ticks"].is_string());
        assert_eq!(
            serde_json::from_value::<native::Identity>(value).unwrap(),
            actual
        );
    }
}
