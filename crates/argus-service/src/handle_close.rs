//! Ordinary-user local helper broker, NOT a privileged-service operation.
//! No RPC operation, service fallback, elevation, or automatic replay exists.
use argus_core::handle_close::{Outcome, Prepared, Report, Request, Snapshot, Status};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Read, Write};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
mod journal;
mod transport;
pub use transport::{PIPE_WORKER_ARG, set_standard_launcher};

pub(crate) const WORKER_ARG: &str = "--argus-handle-close";
const TTL: Duration = Duration::from_secs(30);
const WAIT: Duration = Duration::from_secs(3);
const MAX_LINE: usize = 512 * 1024;

#[derive(Serialize, Deserialize)]
enum Input {
    Prepare(Request),
    PrepareRule {
        process: argus_core::inspector::Request,
        rule: argus_core::handle_rules::Rule,
    },
    Commit(u64),
}
#[derive(Serialize, Deserialize)]
enum Output {
    Prepared(Snapshot),
    Finished(Outcome),
}
struct Lease {
    id: u64,
    worker: transport::Worker,
    details: Snapshot,
    started: Instant,
}
#[derive(Default)]
struct Broker {
    next: u64,
    lease: Option<Lease>,
    running: bool,
    journal: Option<journal::Journal>,
}

/// Binds uncertainty to the application's own local-data identity. Call before
/// prepare; never use a shared service directory or a temporary fallback.
pub fn configure(directory: &std::path::Path) -> bool {
    let Ok(mut broker) = broker().lock() else {
        return false;
    };
    if let Some(journal) = &broker.journal {
        return journal.directory(directory);
    }
    match journal::Journal::open(directory) {
        Ok(journal) => {
            broker.journal = Some(journal);
            true
        }
        Err(_) => false,
    }
}

/// Releases local capabilities at host shutdown; uncertainty stays on disk.
/// Ticket numbers are never reset, even if a later host rebinds the directory.
pub fn shutdown() -> bool {
    let Ok(mut broker) = broker().lock() else {
        return false;
    };
    if broker.running {
        return false;
    }
    broker.lease = None;
    broker.journal = None;
    true
}
fn broker() -> &'static Mutex<Broker> {
    static BROKER: OnceLock<Mutex<Broker>> = OnceLock::new();
    BROKER.get_or_init(|| {
        // One reaper, not one sleeping thread per cancelled confirmation.
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(Duration::from_millis(250));
                if let Ok(mut state) = broker().lock()
                    && state
                        .lease
                        .as_ref()
                        .is_some_and(|lease| lease.started.elapsed() >= TTL)
                {
                    state.lease = None;
                }
            }
        });
        Mutex::default()
    })
}

pub fn prepare(request: Request) -> Report {
    let input = Input::Prepare(request.clone());
    prepare_input(input, |details| details.request == request)
}

pub fn prepare_rule(
    process: argus_core::inspector::Request,
    rule: argus_core::handle_rules::Rule,
) -> Report {
    let input = Input::PrepareRule {
        process,
        rule: rule.clone(),
    };
    prepare_input(input, |details| {
        details.request.process == process
            && details.image == rule.image
            && details.request.object_type == rule.object_type
            && details.request.name == rule.name
    })
}

fn prepare_input(input: Input, matches: impl Fn(&Snapshot) -> bool) -> Report {
    if !argus_core::handle_close::standard_user() && !transport::available() {
        return Report::finished(Status::StandardOnly);
    }
    let (pid, valid) = match &input {
        Input::Prepare(request) => (request.process.pid, request.valid()),
        Input::PrepareRule { process, rule } => (process.pid, rule.valid()),
        Input::Commit(_) => return Report::finished(Status::Unavailable),
    };
    if pid == std::process::id() || !valid {
        return Report::finished(Status::Protected);
    }
    let Ok(mut broker) = broker().lock() else {
        return Report::finished(Status::Unavailable);
    };
    if broker.running || broker.lease.is_some() {
        return Report::finished(Status::Busy);
    }
    let Some(journal) = &broker.journal else {
        return Report::finished(Status::Unavailable);
    };
    if matches!(&input, Input::Prepare(request) if journal.blocked(request))
        || matches!(&input, Input::PrepareRule { process, rule } if journal.blocked_rule(process, rule))
    {
        return Report::finished(Status::Unknown);
    }
    if journal.unavailable() {
        return Report::finished(Status::Unavailable);
    }
    let Some(id) = broker.next.checked_add(1) else {
        return Report::finished(Status::Unavailable);
    };
    broker.next = id;
    let result = (|| {
        let mut worker = transport::Worker::spawn().map_err(|_| ())?;
        worker.send(&input).map_err(|_| ())?;
        match receive(&mut worker).map_err(|_| ())? {
            Output::Prepared(details) if matches(&details) => {
                if broker
                    .journal
                    .as_ref()
                    .is_some_and(|j| j.blocked(&details.request))
                {
                    return Ok(LeaseOrOutcome::Outcome(Outcome::new(Status::Unknown)));
                }
                Ok(LeaseOrOutcome::Lease(Box::new(Lease {
                    id,
                    worker,
                    details,
                    started: Instant::now(),
                })))
            }
            Output::Finished(outcome) => Ok(LeaseOrOutcome::Outcome(outcome)),
            _ => Err(()),
        }
    })();
    match result {
        Ok(LeaseOrOutcome::Lease(lease)) => {
            let details = lease.details.clone();
            broker.lease = Some(*lease);
            Report::Prepared {
                ticket: id,
                details,
            }
        }
        Ok(LeaseOrOutcome::Outcome(outcome)) => Report::Finished { outcome },
        Err(()) => Report::finished(Status::Unavailable),
    }
}
enum LeaseOrOutcome {
    Lease(Box<Lease>),
    Outcome(Outcome),
}

pub fn cancel(ticket: u64) {
    if let Ok(mut broker) = broker().lock()
        && broker
            .lease
            .as_ref()
            .is_some_and(|lease| lease.id == ticket)
    {
        broker.lease = None;
    }
}

pub fn commit(ticket: u64) -> Report {
    let lease = {
        let Ok(mut broker) = broker().lock() else {
            return Report::finished(Status::Unknown);
        };
        if broker.lease.as_ref().is_none_or(|lease| lease.id != ticket) {
            return Report::finished(Status::Expired);
        }
        let lease = broker.lease.take().expect("checked lease");
        if lease.started.elapsed() >= TTL {
            return Report::finished(Status::Expired);
        }
        // Flush intent before sending anything that could cause source closure.
        // Missing/torn storage is not permission to submit without a journal.
        if !broker
            .journal
            .as_mut()
            .is_some_and(|journal| journal.begin(&lease.details))
        {
            return Report::finished(Status::Unavailable);
        }
        broker.running = true;
        lease
    };
    let Lease {
        mut worker,
        details,
        ..
    } = lease;
    // Once sending starts, transport errors cannot prove non-execution.
    let outcome = if worker.send(&Input::Commit(ticket)).is_ok() {
        match receive(&mut worker) {
            Ok(Output::Finished(outcome)) => outcome,
            _ => Outcome::new(Status::Unknown),
        }
    } else {
        Outcome::new(Status::Unknown)
    };
    drop(worker);
    if let Ok(mut broker) = broker().lock() {
        broker.running = false;
        if outcome.status != Status::Unknown
            && let Some(journal) = &mut broker.journal
        {
            journal.completed(&details);
        }
    }
    Report::Finished { outcome }
}

fn receive(worker: &mut transport::Worker) -> Result<Output, ()> {
    let start = Instant::now();
    while start.elapsed() < WAIT {
        let mut messages = worker.read_bounded::<Output>(MAX_LINE).map_err(|_| ())?;
        if messages.len() > 1 {
            return Err(());
        }
        if let Some(message) = messages.pop() {
            return Ok(message);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(())
}

fn input(reader: &mut impl BufRead) -> Option<Input> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', &mut bytes)
        .ok()?;
    if bytes.len() > MAX_LINE || bytes.last() != Some(&b'\n') {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}
fn emit(stdout: &mut impl Write, output: Output) -> bool {
    serde_json::to_vec(&output).ok().is_some_and(|bytes| {
        stdout
            .write_all(crate::handles::PREFIX.as_bytes())
            .and_then(|_| stdout.write_all(&bytes))
            .and_then(|_| stdout.write_all(b"\n"))
            .and_then(|_| stdout.flush())
            .is_ok()
    })
}

pub(crate) fn worker() -> i32 {
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    worker_io(&mut stdin, &mut stdout)
}

pub(crate) fn pipe_worker(pipe: &str, parent: u32) -> i32 {
    let Ok(stream) = transport::connect(pipe, parent) else {
        return 87;
    };
    let Ok(reader) = stream.try_clone() else {
        return 87;
    };
    worker_io(&mut std::io::BufReader::new(reader), &mut &stream)
}

fn worker_io(stdin: &mut impl BufRead, stdout: &mut impl Write) -> i32 {
    let mut gate = [0];
    if stdin.read_exact(&mut gate).is_err()
        || gate != [1]
        || !argus_core::handle_close::standard_user()
    {
        return 87;
    }
    let result = match input(stdin) {
        Some(Input::Prepare(request)) => Prepared::prepare(request),
        Some(Input::PrepareRule { process, rule }) => Prepared::prepare_rule(process, rule),
        _ => return 87,
    };
    let prepared = match result {
        Ok(prepared) => prepared,
        Err(outcome) => {
            emit(stdout, Output::Finished(outcome));
            return 0;
        }
    };
    if !emit(stdout, Output::Prepared(prepared.details.clone())) {
        return 109;
    }
    if !matches!(input(stdin), Some(Input::Commit(ticket)) if ticket != 0) {
        return 87;
    }
    let outcome = prepared.commit();
    // Emit before exiting; parent owns cleanup deadlines. Never retry.
    if emit(stdout, Output::Finished(outcome)) {
        0
    } else {
        109
    }
}
