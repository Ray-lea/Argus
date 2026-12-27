//! Read-only inspection in a job-contained child using the caller's token. This does not
//! install or contact the privileged service and never requests elevation.
use crate::handles::Worker;
use argus_core::{
    actions::ActionError,
    inspector::{self, Entry, Event, MAX_ENTRIES, Report, Request},
};
use std::{
    io::{Read, Write},
    process::Command,
    sync::{Mutex, MutexGuard, TryLockError},
    time::{Duration, Instant},
};

pub(crate) const WORKER_ARG: &str = "--argus-process-inspect";
// Two maximum-length UTF-16 strings can expand to six JSON bytes per code
// unit. Leave room for the event envelope without making the pipe unbounded.
pub(crate) const MAX_EVENT_BYTES: usize = 512 * 1024;
static READING: Mutex<()> = Mutex::new(());

#[derive(serde::Serialize, serde::Deserialize)]
struct WorkerRequest {
    request: Request,
    after: Option<u64>,
}

pub fn query(request: Request) -> Report {
    query_inner(request, None)
}

/// Stop between worker reads, including when a queued search lost its window.
pub fn query_until_cancelled(request: Request, cancelled: impl Fn() -> bool) -> Report {
    query_inner(request, Some(&cancelled))
}

fn query_inner(request: Request, cancelled: Option<&dyn Fn() -> bool>) -> Report {
    let mut report = Report {
        request,
        ..Default::default()
    };
    let result = read(request, &mut report, cancelled);
    if let Err(error) = result {
        report.error = Some(error);
        report.incomplete = true;
    }
    report
}

fn acquire<'a>(
    reading: &'a Mutex<()>,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Result<Option<MutexGuard<'a, ()>>, ActionError> {
    let Some(cancelled) = cancelled else {
        return reading.lock().map(Some).map_err(|_| ActionError::Failed);
    };
    while !cancelled() {
        match reading.try_lock() {
            Ok(guard) => return Ok(Some(guard)),
            Err(TryLockError::Poisoned(_)) => return Err(ActionError::Failed),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    Ok(None)
}

fn read(
    request: Request,
    report: &mut Report,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Result<(), ActionError> {
    let Some(_guard) = acquire(&READING, cancelled)? else {
        report.incomplete = true;
        return Ok(());
    };
    let cancelled = cancelled.unwrap_or(&|| false);
    let exe = std::env::current_exe().map_err(|e| ActionError::io(&e))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut positions = std::collections::HashMap::new();
    let mut after = None;
    'restart: for _ in 0..8 {
        if cancelled() {
            break;
        }
        let mut command = Command::new(&exe);
        command.arg(WORKER_ARG).arg(
            serde_json::to_string(&WorkerRequest { request, after }).expect("inspection request"),
        );
        let mut worker = Worker::spawn(command).map_err(ActionError::win32)?;
        let mut progress = None;
        let mut activity = Instant::now();
        while Instant::now() < deadline {
            if cancelled() {
                break 'restart;
            }
            if progress.is_some() && activity.elapsed() > Duration::from_millis(500) {
                report.incomplete = true;
                after = progress;
                continue 'restart;
            }
            for event in worker
                .read_bounded::<Event>(MAX_EVENT_BYTES)
                .map_err(ActionError::win32)?
            {
                activity = Instant::now();
                match event {
                    Event::Progress(handle) => progress = Some(handle),
                    Event::Partial => report.incomplete = true,
                    Event::Resolved(entry) => {
                        if let Entry::Handle { value, .. } = &entry
                            && let Some(&index) = positions.get(value)
                        {
                            report.entries[index] = entry;
                        }
                    }
                    Event::Entry(entry) => {
                        if report.entries.len() == MAX_ENTRIES {
                            report.incomplete = true;
                            return Ok(());
                        }
                        if let Entry::Handle { value, .. } = &entry {
                            positions.insert(*value, report.entries.len());
                        }
                        report.entries.push(entry);
                    }
                    Event::Done => return Ok(()),
                    Event::Error(error) => return Err(error),
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        break;
    }
    report.incomplete = true;
    Ok(())
}

pub(crate) fn worker(argument: &str) -> u32 {
    if argument.len() > 1024 {
        return 87;
    }
    let Ok(request) = serde_json::from_str::<WorkerRequest>(argument) else {
        return 87;
    };
    let mut gate = [0];
    if std::io::stdin().read_exact(&mut gate).is_err() || gate != [1] {
        return 87;
    }
    let mut output = std::io::stdout().lock();
    let mut emit = |event: Event| {
        let Ok(data) = serde_json::to_vec(&event) else {
            return false;
        };
        output
            .write_all(b"@argus-handles ")
            .and_then(|_| output.write_all(&data))
            .and_then(|_| output.write_all(b"\n"))
            .and_then(|_| output.flush())
            .is_ok()
    };
    if let Err(error) = inspector::scan_after(request.request, request.after, &mut emit) {
        emit(Event::Error(error));
    }
    0
}

#[test]
fn queued_inspection_can_cancel_before_the_active_reader_finishes() {
    let lock = Mutex::new(());
    let active = lock.lock().unwrap();
    let checked = std::cell::Cell::new(false);
    assert!(
        acquire(&lock, Some(&|| checked.replace(true)))
            .unwrap()
            .is_none()
    );
    drop(active);
    assert!(acquire(&lock, None).unwrap().is_some());
}
