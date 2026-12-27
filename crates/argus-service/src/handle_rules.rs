//! Local ordinary-user automation. No service RPC or privilege fallback.
use argus_core::{
    handle_close::{Report as CloseReport, Status},
    handle_rules::{Candidate, Edit, Execution, Report, Rule, State},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const MAX: usize = 128;
#[cfg(test)]
mod tests;
const BYTES: usize = 8 * 1024 * 1024;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Block {
    scope: Rule,
    pid: u32,
    birth: argus_core::ProcessBirthMs,
}

fn missing_fence(entry: &Execution, rule: &Rule, blocks: &[Block]) -> bool {
    let unknown = entry.outcome == Some(Status::Unknown);
    (unknown || entry.state == State::Unknown)
        && !blocks.iter().any(|b| {
            b.scope.same_scope(rule) && (!unknown || entry.last_pid.is_none_or(|pid| b.pid == pid))
        })
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    version: u32,
    revision: u64,
    rules: Vec<Rule>,
    blocks: Vec<Block>,
    executions: BTreeMap<String, Execution>,
}
impl Default for Data {
    fn default() -> Self {
        Self {
            version: 1,
            revision: 0,
            rules: Vec::new(),
            blocks: Vec::new(),
            executions: BTreeMap::new(),
        }
    }
}
struct Engine {
    data: Data,
    file: Option<crate::handle_store::Store>,
    directory: PathBuf,
    failure: Option<State>,
    next: usize,
}
impl Engine {
    fn save(&mut self) -> bool {
        if self.failure.is_some() {
            return false;
        }
        let result = (|| -> std::io::Result<crate::handle_store::Published> {
            let bytes = serde_json::to_vec(&self.data)?;
            if bytes.len() > BYTES {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            let file = self
                .file
                .as_mut()
                .ok_or(std::io::ErrorKind::PermissionDenied)?;
            file.publish(&bytes)
        })();
        self.failure = match result {
            Ok(crate::handle_store::Published::Locked) => None,
            Ok(crate::handle_store::Published::LostLock(_)) => Some(State::PublishedUnavailable),
            Err(_) => Some(State::Unavailable),
        };
        self.failure.is_none()
    }
    fn report(&self) -> Report {
        let mut executions = self.data.executions.clone();
        for rule in &self.data.rules {
            let entry = executions.entry(rule.id.clone()).or_default();
            if !rule.enabled {
                entry.state = State::Disabled;
            }
        }
        Report {
            revision: self.data.revision,
            rules: self.data.rules.clone(),
            executions,
            error: self.failure.clone(),
            blocked: self
                .data
                .blocks
                .iter()
                .map(|b| argus_core::handle_rules::BlockedScope {
                    scope: b.scope.clone(),
                    pid: b.pid,
                    create_time: b.birth,
                })
                .collect(),
        }
    }
}
pub struct Runner {
    state: Arc<Mutex<Engine>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::Thread>,
}
impl Runner {
    pub fn inactive() -> Self {
        Self {
            state: Arc::new(Mutex::new(Engine {
                data: Data::default(),
                file: None,
                directory: PathBuf::new(),
                failure: Some(State::Unavailable),
                next: 0,
            })),
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        }
    }
    /// Opening this store never starts a worker or changes target processes.
    pub fn open(directory: &Path) -> Self {
        Self::open_checked(directory, crate::handle_store::ended())
    }
    fn open_checked(
        directory: &Path,
        mut ended: impl FnMut(u32, argus_core::ProcessBirthMs) -> bool,
    ) -> Self {
        let mut runner = Self::inactive();
        let result = (|| -> std::io::Result<Engine> {
            std::fs::create_dir_all(directory)?;
            let (mut file, bytes) = crate::handle_store::Store::open(
                directory.join("handle-close-rules.json"),
                BYTES,
                &serde_json::to_vec(&Data::default())?,
            )?;
            let mut data: Data = serde_json::from_slice(&bytes)?;
            for execution in data.executions.values_mut() {
                if execution.state == State::Pending {
                    execution.state = State::Unknown;
                    execution.outcome = Some(Status::Unknown);
                }
            }
            let mut ids = std::collections::HashSet::new();
            if data.version != 1
                || data.revision == u64::MAX
                || data.rules.len() > MAX
                || data.blocks.len() > MAX
                || data.executions.len() > MAX
                || data.rules.iter().any(|r| !r.valid() || !ids.insert(&r.id))
                || data.executions.iter().any(|(id, entry)| {
                    let Some(rule) = data.rules.iter().find(|rule| rule.id == *id) else {
                        return true;
                    };
                    missing_fence(entry, rule, &data.blocks)
                })
                || data
                    .blocks
                    .iter()
                    .any(|b| !b.scope.valid() || !b.birth.is_known() || b.pid <= 4)
            {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            if data.blocks.len() == MAX {
                let (retired, active): (Vec<_>, Vec<_>) =
                    data.blocks.into_iter().partition(|b| ended(b.pid, b.birth));
                data.blocks = active;
                if !retired.is_empty() {
                    // Keep the count but not a stale tuple or an Unknown
                    // summary whose matching fence has just been archived.
                    for rule in &data.rules {
                        let Some(entry) = data.executions.get_mut(&rule.id) else {
                            continue;
                        };
                        if missing_fence(entry, rule, &data.blocks) {
                            *entry = Execution {
                                closed: entry.closed,
                                ..Default::default()
                            };
                        }
                    }
                    file.archive(&serde_json::to_vec(&retired)?)?;
                    file.publish(&serde_json::to_vec(&data)?)?.require_lock()?;
                }
            }
            Ok(Engine {
                data,
                file: Some(file),
                directory: directory.into(),
                failure: None,
                next: 0,
            })
        })();
        if let Ok(engine) = result {
            runner.state = Arc::new(Mutex::new(engine));
        }
        runner
    }
    pub fn spawn(
        directory: &Path,
        candidates: impl Fn() -> Vec<Candidate> + Send + 'static,
    ) -> Self {
        let mut runner = Self::open(directory);
        let state = runner.state.clone();
        let stop = runner.stop.clone();
        let worker = std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let active = state
                    .lock()
                    .is_ok_and(|s| s.failure.is_none() && s.data.rules.iter().any(|r| r.enabled));
                if active {
                    Self::poll_state(&state, &stop, candidates());
                }
                std::thread::park_timeout(Duration::from_secs(5));
            }
        });
        runner.worker = Some(worker.thread().clone());
        runner
    }
    pub fn report(&self) -> Report {
        self.state
            .lock()
            .map(|s| s.report())
            .unwrap_or_else(|_| Report {
                error: Some(State::Unavailable),
                ..Default::default()
            })
    }
    pub fn edit(&self, revision: u64, edit: Edit) -> Report {
        let Ok(mut state) = self.state.lock() else {
            return Report {
                error: Some(State::Unavailable),
                ..Default::default()
            };
        };
        if state.failure.is_some() {
            return state.report();
        }
        let error = if state.data.revision >= u64::MAX - 1 {
            Some(State::Unavailable)
        } else if state.data.revision != revision {
            Some(State::Conflict)
        } else {
            None
        };
        if let Some(error) = error {
            let mut report = state.report();
            report.error = Some(error);
            return report;
        }
        let old = state.data.clone();
        match edit {
            Edit::Put(rule) if rule.valid() => {
                if let Some(at) = state.data.rules.iter().position(|r| r.id == rule.id) {
                    if !state.data.rules[at].same_scope(&rule) {
                        state.data.executions.remove(&rule.id);
                    }
                    state.data.rules[at] = rule;
                } else if state.data.rules.len() < MAX {
                    state.data.rules.push(rule);
                } else {
                    let mut report = state.report();
                    report.error = Some(State::Invalid);
                    return report;
                }
            }
            Edit::Delete(id) => {
                state.data.rules.retain(|r| r.id != id);
                state.data.executions.remove(&id);
            }
            _ => {
                let mut report = state.report();
                report.error = Some(State::Invalid);
                return report;
            }
        }
        state.data.revision += 1;
        if !state.save() && state.failure != Some(State::PublishedUnavailable) {
            state.data = old;
        }
        let result = state.report();
        drop(state);
        if let Some(worker) = &self.worker {
            worker.unpark();
        }
        result
    }
    /// Deterministic integration-fixture entry point; production uses spawn.
    pub fn poll(&self, candidates: Vec<Candidate>) {
        Self::poll_state(&self.state, &self.stop, candidates);
    }
    fn poll_state(shared: &Mutex<Engine>, stop: &AtomicBool, candidates: Vec<Candidate>) {
        let (revision, jobs, directory, start, total) = {
            let Ok(mut state) = shared.lock() else { return };
            if state.failure.is_some() {
                return;
            }
            let rules = state
                .data
                .rules
                .iter()
                .filter(|r| r.enabled)
                .cloned()
                .collect::<Vec<_>>();
            let matching = |rule: &Rule, c: &Candidate| {
                c.image == rule.image
                    || (c.image.is_empty()
                        && rule
                            .image
                            .rsplit('\\')
                            .next()
                            .is_some_and(|name| name.eq_ignore_ascii_case(&c.name)))
            };
            let mut total = 0;
            for rule in &rules {
                let count = candidates.iter().filter(|c| matching(rule, c)).count();
                total += count;
                if count == 0 {
                    state
                        .data
                        .executions
                        .entry(rule.id.clone())
                        .or_default()
                        .state = State::Waiting;
                }
            }
            if total == 0 {
                return;
            }
            let start = state.next % total;
            // Only clone the selected bounded batch, not rules x all processes.
            let mut jobs = Vec::new();
            for offset in 0..total.min(4) {
                let at = (start + offset) % total;
                let pair = rules
                    .iter()
                    .flat_map(|r| {
                        candidates
                            .iter()
                            .filter(move |c| matching(r, c))
                            .map(move |c| (r, c))
                    })
                    .nth(at)
                    .expect("counted pair");
                jobs.push((pair.0.clone(), pair.1.clone()));
            }
            (
                state.data.revision,
                jobs,
                state.directory.clone(),
                start,
                total,
            )
        };
        if !crate::handle_close::configure(&directory) {
            if let Ok(mut state) = shared.lock() {
                if state.data.revision != revision {
                    return;
                }
                for (rule, _) in &jobs {
                    state
                        .data
                        .executions
                        .entry(rule.id.clone())
                        .or_default()
                        .state = State::Unavailable;
                }
            }
            return;
        }
        let began = Instant::now();
        for (index, (rule, candidate)) in jobs.into_iter().enumerate() {
            if stop.load(Ordering::Acquire) || began.elapsed() > Duration::from_secs(8) {
                break;
            }
            {
                let Ok(mut state) = shared.lock() else { return };
                if state.data.revision != revision || state.failure.is_some() {
                    return;
                }
                // Advance only a job actually reached, so timeouts cannot starve
                // the rules after the first slow selector in a short batch.
                state.next = (start + index + 1) % total;
                if state.data.blocks.iter().any(|b| {
                    b.scope.same_scope(&rule)
                        && b.pid == candidate.pid
                        && b.birth == candidate.create_time
                }) {
                    state
                        .data
                        .executions
                        .entry(rule.id.clone())
                        .or_default()
                        .state = State::Unknown;
                    continue;
                }
                if state.data.blocks.len() >= MAX {
                    state
                        .data
                        .executions
                        .entry(rule.id.clone())
                        .or_default()
                        .state = State::Unavailable;
                    continue;
                }
            }
            let process = argus_core::inspector::Request {
                pid: candidate.pid,
                create_time: candidate.create_time,
                kind: argus_core::inspector::Kind::Handles,
            };
            let prepared = crate::handle_close::prepare_rule(process, rule.clone());
            let Ok(mut state) = shared.lock() else {
                if let CloseReport::Prepared { ticket, .. } = prepared {
                    crate::handle_close::cancel(ticket);
                }
                return;
            };
            if state.data.revision != revision
                || state.failure.is_some()
                || stop.load(Ordering::Acquire)
                || state.data.blocks.len() >= MAX
                || state.data.blocks.iter().any(|b| {
                    b.scope.same_scope(&rule)
                        && b.pid == candidate.pid
                        && b.birth == candidate.create_time
                })
            {
                if let CloseReport::Prepared { ticket, .. } = prepared {
                    crate::handle_close::cancel(ticket);
                }
                return;
            }
            let mut value = None;
            let outcome = match prepared {
                CloseReport::Finished { outcome } => outcome,
                CloseReport::Prepared { ticket, details } => {
                    value = Some(details.request.value);
                    let entry = state.data.executions.entry(rule.id.clone()).or_default();
                    entry.state = State::Pending;
                    entry.last_pid = Some(candidate.pid);
                    entry.last_value = value;
                    entry.outcome = Some(Status::Unknown);
                    entry.last_time = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .ok()
                        .map(|t| t.as_secs());
                    state.data.blocks.push(Block {
                        scope: rule.clone(),
                        pid: candidate.pid,
                        birth: candidate.create_time,
                    });
                    if !state.save() {
                        crate::handle_close::cancel(ticket);
                        return;
                    }
                    // Revision + enabled definition is locked through submission.
                    // Disable acknowledgement can never precede a later old action.
                    let report = crate::handle_close::commit(ticket);
                    let CloseReport::Finished { outcome } = report else {
                        unreachable!("commit is terminal")
                    };
                    if outcome.status != Status::Unknown {
                        state.data.blocks.retain(|b| {
                            !(b.scope.same_scope(&rule)
                                && b.pid == candidate.pid
                                && b.birth == candidate.create_time)
                        });
                    }
                    outcome
                }
            };
            // A previous manual Unknown also fences this automatic selector.
            if outcome.status == Status::Unknown
                && !state.data.blocks.iter().any(|b| {
                    b.scope.same_scope(&rule)
                        && b.pid == candidate.pid
                        && b.birth == candidate.create_time
                })
            {
                state.data.blocks.push(Block {
                    scope: rule.clone(),
                    pid: candidate.pid,
                    birth: candidate.create_time,
                });
            }
            let entry = state.data.executions.entry(rule.id).or_default();
            entry.last_attempt = Some(outcome.clone());
            entry.last_attempt_pid = Some(candidate.pid);
            entry.state = match outcome.status {
                Status::Closed => State::Closed,
                Status::Gone => State::ObjectMissing,
                Status::Ambiguous => State::Ambiguous,
                Status::Unknown => State::Unknown,
                Status::Busy | Status::Unavailable => State::Unavailable,
                _ => State::Refused,
            };
            if outcome.status == Status::Closed {
                entry.closed = entry.closed.saturating_add(1);
            }
            if value.is_some() || outcome.status == Status::Unknown {
                entry.last_pid = Some(candidate.pid);
                entry.last_value = value;
                entry.last_time = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .map(|t| t.as_secs());
                entry.outcome = Some(outcome.status);
            }
            // Do not write every missing-object poll. Actions/uncertainty are durable.
            if value.is_some() || outcome.status == Status::Unknown {
                state.save();
            }
        }
    }
}
impl Drop for Runner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = &self.worker {
            worker.unpark();
        }
    }
}
