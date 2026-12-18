//! The client's end of the service's pipe, and the framing both ends share:
//! one request and one reply per connection, each a length and that many
//! bytes of JSON. The service's end is in `pipe_server`.

use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use windows::Win32::Foundation::{ERROR_IO_PENDING, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_READ_DATA, FILE_WRITE_DATA, OPEN_EXISTING, ReadFile,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::PCWSTR;

use crate::protocol::{MAX_FRAME, MAX_REPLY, Operation, Reply, Request, RpcOperation};
use crate::util::{Handle, INCOMPATIBLE, Result, wide, win};

pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// For the Ping that asks a service which dropped a request for its protocol.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) trait Frame: Serialize + DeserializeOwned {
    const LIMIT: usize;
}
impl Frame for Request {
    const LIMIT: usize = MAX_FRAME;
}
impl Frame for Reply {
    const LIMIT: usize = MAX_REPLY;
}

pub fn event() -> Result<Handle> {
    unsafe { CreateEventW(None, true, false, None) }
        .map(Handle)
        .map_err(win)
}

pub(crate) fn wait_io(
    pipe: HANDLE,
    ov: &mut OVERLAPPED,
    result: windows::core::Result<()>,
    stop: Option<HANDLE>,
    deadline: Instant,
) -> Result<u32> {
    if let Err(e) = result {
        if e.code() != ERROR_IO_PENDING.to_hresult() {
            return Err(win(e));
        }
        let mut events = vec![ov.hEvent];
        if let Some(stop) = stop {
            events.insert(0, stop);
        }
        let timeout = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(u32::MAX as u128 - 1) as u32;
        let r = unsafe { WaitForMultipleObjects(&events, false, timeout) };
        if r.0 != WAIT_OBJECT_0.0 + events.len() as u32 - 1 {
            // Cancel and drain before dropping OVERLAPPED or its buffer.
            unsafe {
                let _ = CancelIoEx(pipe, Some(ov));
                let mut transferred = 0;
                let _ = GetOverlappedResult(pipe, ov, &mut transferred, true);
            }
            return Err(if stop.is_some() && r == WAIT_OBJECT_0 {
                995
            } else {
                1460
            });
        }
    }
    let mut transferred = 0;
    unsafe { GetOverlappedResult(pipe, ov, &mut transferred, false) }.map_err(win)?;
    Ok(transferred)
}

pub(crate) fn transfer(
    pipe: HANDLE,
    data: &mut [u8],
    writing: bool,
    stop: Option<HANDLE>,
    deadline: Instant,
) -> Result<()> {
    let mut offset = 0;
    while offset < data.len() {
        if Instant::now() >= deadline {
            return Err(1460);
        }
        let done = event()?;
        let mut ov = OVERLAPPED {
            hEvent: done.0,
            ..Default::default()
        };
        let result = unsafe {
            if writing {
                WriteFile(pipe, Some(&data[offset..]), None, Some(&mut ov))
            } else {
                ReadFile(pipe, Some(&mut data[offset..]), None, Some(&mut ov))
            }
        };
        let n = wait_io(pipe, &mut ov, result, stop, deadline)? as usize;
        if n == 0 {
            return Err(109);
        }
        offset += n;
    }
    Ok(())
}

pub(crate) fn receive<T: Frame>(
    pipe: HANDLE,
    stop: Option<HANDLE>,
    deadline: Instant,
) -> Result<T> {
    let mut header = [0; 4];
    transfer(pipe, &mut header, false, stop, deadline)?;
    let len = u32::from_le_bytes(header) as usize;
    if len == 0 || len > T::LIMIT {
        argus_core::diagnostics::warn(
            "service IPC frame rejected",
            format!("length={len}; limit={}", T::LIMIT),
        );
        return Err(87);
    }
    let mut data = vec![0; len];
    transfer(pipe, &mut data, false, stop, deadline)?;
    serde_json::from_slice(&data).map_err(|error| {
        argus_core::diagnostics::warn(
            "service IPC JSON rejected",
            format!(
                "category={:?}; line={}; column={}; bytes={len}",
                error.classify(),
                error.line(),
                error.column()
            ),
        );
        87
    })
}

pub(crate) fn send<T: Frame>(
    pipe: HANDLE,
    value: &T,
    stop: Option<HANDLE>,
    deadline: Instant,
) -> Result<()> {
    let data = serde_json::to_vec(value).map_err(|_| 87u32)?;
    if data.is_empty() || data.len() > T::LIMIT {
        return Err(87);
    }
    let mut frame = (data.len() as u32).to_le_bytes().to_vec();
    frame.extend(data);
    transfer(pipe, &mut frame, true, stop, deadline)
}

pub fn request(name: &str, expected_pid: u32, operation: Operation) -> Result<Reply> {
    request_with_timeout(name, expected_pid, operation, REQUEST_TIMEOUT)
}

/// `Err(INCOMPATIBLE)` for anything but Ping means the service speaks another
/// protocol and did not run `operation`: services never run a request of
/// another protocol (handle_client), so the caller may run it itself.
pub(crate) fn request_with_timeout(
    name: &str,
    expected_pid: u32,
    operation: Operation,
    timeout: Duration,
) -> Result<Reply> {
    // Keep the SCM-reported process alive as an object while authenticating the
    // pipe endpoint, so a recycled numeric PID cannot authenticate a fake server.
    // Held across the probe below, it also makes both exchanges reach the same
    // process.
    let process =
        Handle(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, expected_pid) }.map_err(win)?);
    request_with_timeout_pinned(name, &process, expected_pid, operation, timeout)
}

/// Sends `operation` using a caller-held `PROCESS_SYNCHRONIZE` handle so
/// verified service connections avoid reopening and re-verifying the process
/// object on every request.
pub(crate) fn request_with_timeout_pinned(
    name: &str,
    process: &Handle,
    expected_pid: u32,
    operation: Operation,
    timeout: Duration,
) -> Result<Reply> {
    let probe = probed(&operation);
    match exchange(name, process, expected_pid, operation, timeout) {
        // A service of another protocol closes the pipe without a reply, and
        // so may one that failed after running the request. Since the first
        // protocol a service rejects every request but Ping of a protocol not
        // its own before running it (handle_client), so a Ping in the
        // version-one envelope tells the two apart.
        Err(e @ (109 | 232 | 233)) if probe => {
            match exchange(name, process, expected_pid, Operation::Ping, PROBE_TIMEOUT) {
                Err(INCOMPATIBLE) => Err(INCOMPATIBLE),
                _ => Err(e),
            }
        }
        result => result,
    }
}

/// Whether a request left without a reply is followed here by the Ping that
/// tells an old service from a failed one. The periodic reads are not:
/// probing each would double their traffic for as long as an old service
/// runs. `VerifiedService` asks once for them and remembers the answer.
pub(crate) fn probed(operation: &Operation) -> bool {
    !matches!(
        operation,
        Operation::Ping
            | Operation::NetworkSnapshot
            | Operation::SensorSnapshot {}
            | Operation::MemorySnapshot {}
            | Operation::MemoryBandwidthSnapshot {}
            | Operation::DiskSnapshot {}
    )
}

/// Whether the service behind `process` answers a Ping in the version-one
/// envelope with another protocol than this build's: such a service runs
/// nothing but Ping for it. None when the Ping brings no answer, as when it
/// times out or the pipe breaks.
pub(crate) fn speaks_another_protocol(
    name: &str,
    process: &Handle,
    expected_pid: u32,
) -> Option<bool> {
    match exchange(name, process, expected_pid, Operation::Ping, PROBE_TIMEOUT) {
        Ok(Reply::Pong { .. }) => Some(false),
        Err(INCOMPATIBLE) => Some(true),
        _ => None,
    }
}

pub(crate) fn call_pinned<O: RpcOperation>(
    name: &str,
    process: &Handle,
    expected_pid: u32,
    operation: O,
    timeout: Duration,
) -> Result<O::Output> {
    let reply = request_with_timeout_pinned(
        name,
        process,
        expected_pid,
        operation.into_operation(),
        timeout,
    )?;
    O::parse_reply(reply)
}

fn exchange(
    name: &str,
    process: &Handle,
    expected_pid: u32,
    operation: Operation,
    timeout: Duration,
) -> Result<Reply> {
    let pipe = crate::util::stage("service pipe connect", connect(name))?;
    let mut actual_pid = 0;
    unsafe { GetNamedPipeServerProcessId(pipe.0, &mut actual_pid) }.map_err(win)?;
    if actual_pid != expected_pid || unsafe { WaitForSingleObject(process.0, 0) } == WAIT_OBJECT_0 {
        argus_core::diagnostics::warn(
            "service pipe identity rejected",
            format!("expected_pid={expected_pid}; actual_pid={actual_pid}"),
        );
        return Err(5);
    }
    let deadline = Instant::now() + timeout;
    // Keep the version-one discovery envelope so an older service can report
    // its protocol version and the settings page can ask for an update.
    let protocol = if matches!(operation, Operation::Ping) {
        1
    } else {
        crate::PROTOCOL
    };
    send(
        pipe.0,
        &Request {
            protocol,
            operation,
        },
        None,
        deadline,
    )?;
    let reply = crate::util::stage(
        "service pipe receive reply",
        receive(pipe.0, None, deadline),
    )?;
    match &reply {
        Reply::Pong { protocol, .. } if *protocol != crate::PROTOCOL => {
            argus_core::diagnostics::warn(
                "service protocol mismatch",
                format!("expected={}; actual={protocol}", crate::PROTOCOL),
            );
            return Err(INCOMPATIBLE);
        }
        Reply::ProtocolMismatch { protocol } => {
            argus_core::diagnostics::warn(
                "service protocol mismatch",
                format!("expected={}; actual={protocol}", crate::PROTOCOL),
            );
            return Err(INCOMPATIBLE);
        }
        _ => {}
    }
    if let Reply::Pong {
        diagnostics: Some(report),
        ..
    } = &reply
    {
        crate::diagnostics::import(report, expected_pid);
    }
    Ok(reply)
}

pub(crate) fn connect(name: &str) -> Result<Handle> {
    connect_within(name, Duration::from_secs(1))
}

/// Connects, waiting up to `wait` while every instance is busy.
pub(crate) fn connect_within(name: &str, wait: Duration) -> Result<Handle> {
    let name = wide(name);
    let deadline = Instant::now() + wait;
    loop {
        let result = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                FILE_READ_DATA.0 | FILE_WRITE_DATA.0 | 0x100080,
                Default::default(),
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        };
        match result {
            Ok(h) => return Ok(Handle(h)),
            Err(e) if e.code() == windows::Win32::Foundation::ERROR_PIPE_BUSY.to_hresult() => {
                let remaining = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis() as u32;
                if remaining == 0 {
                    return Err(1460);
                }
                // Nothing has been sent yet, so waiting for a listener cannot
                // repeat an operation. Never reconnect after sending a request.
                unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), remaining) }
                    .ok()
                    .map_err(win)?;
            }
            Err(e) => return Err(win(e)),
        }
    }
}

/// Asks the service for what it failed at, which comes with the Pong to a
/// Ping (`diagnostics::import`). Only failing background reads ask, at most
/// once per minute. Normal sampling never makes an extra round trip.
#[derive(Default)]
pub(crate) struct Probe {
    last: Option<(u32, Instant)>,
}

impl Probe {
    pub fn collect(&mut self, pid: u32) {
        if self
            .last
            .is_some_and(|(previous, at)| previous == pid && at.elapsed() < Duration::from_secs(60))
        {
            return;
        }
        self.last = Some((pid, Instant::now()));
        let _ = request_with_timeout(
            crate::PIPE_NAME,
            pid,
            Operation::Ping,
            Duration::from_secs(2),
        );
    }
}
