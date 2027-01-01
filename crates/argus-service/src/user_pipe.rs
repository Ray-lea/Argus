//! The pipe the user's own programs ask a running Argus over: AI access,
//! where `argus --mcp` asks the instance. One request and one reply per
//! connection, each framed as the service's pipe frames them (a 32-bit
//! little-endian length, then the bytes). The listening end answers only the
//! owner's processes that are not sandboxed and run at medium integrity or
//! above; the asking end checks the listening process the same way.
//!
//! As many instances as clients are answered at once, all made on opening
//! and reused: the name stays claimed between connections, no further
//! instance of it can be made by anyone, and one client more waits until
//! another has been answered.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Security::TOKEN_QUERY;
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::IO::OVERLAPPED;
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, SetEvent,
    WaitForSingleObject,
};
use windows::core::PCWSTR;

use argus_core::{NtBirthTicks, ProcessBirthMs};

use crate::pipe::{connect_within, event, transfer, wait_io};
use crate::security;
use crate::util::{Handle, Result, wide, win};

/// How long the listening end waits for the request once a client is
/// connected, and for the client to read the reply.
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(5);
/// What the pipe buffers each way; longer messages wait for the reader.
const BUFFER: u32 = 64 * 1024;

/// The pipe's name for an identifier, in the current session for the current
/// user: the instance a bridge asks is the one on its own desktop.
pub fn name(identifier: &str) -> Result<String> {
    let sid = security::current_sid()?;
    let session = session(std::process::id())?;
    Ok(format!(
        r"\\.\pipe\Argus.Automation.{identifier}.{session}.{sid}"
    ))
}

fn session(pid: u32) -> Result<u32> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
    }
    let mut value = 0;
    if unsafe { ProcessIdToSessionId(pid, &mut value) } == 0 {
        return Err(win(windows::core::Error::from_thread()));
    }
    Ok(value)
}

/// The listening end.
pub struct Listener {
    pipes: Vec<Handle>,
    owner: String,
    stop: Arc<Handle>,
}

/// The process asking, as `Listener::serve` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Client {
    pub pid: u32,
    /// When it started, read while it was connected; None when it could not
    /// be. A process list sampled earlier may still show another process
    /// under the same PID.
    pub started: Option<ProcessBirthMs>,
}

/// When the process `pid` started, in the process list's terms.
fn started(pid: u32) -> Option<ProcessBirthMs> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let process = Handle(process);
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    unsafe { GetProcessTimes(process.0, &mut created, &mut exited, &mut kernel, &mut user) }
        .ok()?;
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    Some(NtBirthTicks(ticks as i64).to_birth_ms())
}

/// Ends `Listener::serve` from another thread.
#[derive(Clone)]
pub struct Stopper(Arc<Handle>);

impl Stopper {
    pub fn stop(&self) {
        unsafe {
            let _ = SetEvent(self.0.0);
        }
    }
}

impl Listener {
    /// Claims the name, to answer `clients` at once. Fails with the system's
    /// error code: 5 or 231 when another process holds it.
    pub fn open(name: &str, clients: u32) -> Result<Self> {
        let owner = security::current_sid()?;
        security::validate_sid(&owner)?;
        // The owner alone, to read, write and create instances
        // (FILE_GENERIC_READ | FILE_GENERIC_WRITE: Windows asks for both, by
        // this very list, when the instances after the first are made). With
        // all of them made here, there is none left for another process to
        // create. The label keeps out writers below medium integrity.
        let descriptor =
            security::Descriptor::new(&format!("D:P(A;;0x0012019F;;;{owner})S:(ML;;NW;;;ME)"))?;
        let create = |first: bool| {
            let mut mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
            if first {
                mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
            }
            let pipe = unsafe {
                CreateNamedPipeW(
                    PCWSTR(wide(name).as_ptr()),
                    mode,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    clients,
                    BUFFER,
                    BUFFER,
                    0,
                    Some(&descriptor.attributes()),
                )
            };
            if pipe.is_invalid() {
                Err(unsafe { GetLastError() }.0)
            } else {
                Ok(Handle(pipe))
            }
        };
        Ok(Self {
            pipes: (0..clients)
                .map(|n| create(n == 0))
                .collect::<Result<_>>()?,
            owner,
            stop: Arc::new(event()?),
        })
    }

    pub fn stopper(&self) -> Stopper {
        Stopper(self.stop.clone())
    }

    /// Answers clients until stopped, each instance of the pipe on a thread
    /// of its own: `answer` is given the request and the asking process. A
    /// client that is refused, sends too much or too slowly is disconnected
    /// unanswered. Fails only when an instance does, once the others have
    /// stopped as well.
    pub fn serve(
        &self,
        max_request: usize,
        answer: impl Fn(&[u8], Client) -> Vec<u8> + Sync,
    ) -> Result<()> {
        let failed = Mutex::new(None);
        std::thread::scope(|scope| {
            for pipe in &self.pipes {
                let (answer, failed) = (&answer, &failed);
                let serve = move || {
                    if let Err(code) = self.serve_instance(pipe, max_request, answer) {
                        failed
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .get_or_insert(code);
                        self.stopper().stop();
                    }
                };
                if std::thread::Builder::new()
                    .name("argus-user-pipe".into())
                    .spawn_scoped(scope, serve)
                    .is_err()
                {
                    // ERROR_NOT_ENOUGH_MEMORY
                    failed
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get_or_insert(8);
                    self.stopper().stop();
                }
            }
        });
        failed
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .map_or(Ok(()), Err)
    }

    fn serve_instance(
        &self,
        pipe: &Handle,
        max_request: usize,
        answer: &(impl Fn(&[u8], Client) -> Vec<u8> + Sync),
    ) -> Result<()> {
        let (pipe, stop) = (pipe.0, self.stop.0);
        loop {
            if unsafe { WaitForSingleObject(stop, 0) } == WAIT_OBJECT_0 {
                return Ok(());
            }
            let connected = event()?;
            let mut ov = OVERLAPPED {
                hEvent: connected.0,
                ..Default::default()
            };
            let r = unsafe { ConnectNamedPipe(pipe, Some(&mut ov)) };
            if !r
                .as_ref()
                .is_err_and(|e| e.code() == ERROR_PIPE_CONNECTED.to_hresult())
            {
                match wait_io(
                    pipe,
                    &mut ov,
                    r,
                    Some(stop),
                    Instant::now() + Duration::from_secs(86400),
                ) {
                    Err(995) => return Ok(()),
                    Err(1460) => continue,
                    // The client closed between connecting and being accepted.
                    Err(109 | 232 | 233) => {
                        disconnect(pipe)?;
                        continue;
                    }
                    Err(e) => return Err(e),
                    Ok(_) => {}
                }
            }
            let _ = self.exchange(pipe, max_request, answer);
            disconnect(pipe)?;
        }
    }

    fn exchange(
        &self,
        pipe: HANDLE,
        max_request: usize,
        answer: &impl Fn(&[u8], Client) -> Vec<u8>,
    ) -> Result<()> {
        let stop = Some(self.stop.0);
        let pid = security::authenticate(pipe, &self.owner)?;
        // Read while the client waits for its answer, before its PID can pass
        // on to another process.
        let client = Client {
            pid,
            started: started(pid),
        };
        let request = read_frame(pipe, max_request, stop, Instant::now() + EXCHANGE_TIMEOUT)?;
        let reply = answer(&request, client);
        write_frame(pipe, &reply, stop, Instant::now() + EXCHANGE_TIMEOUT)?;
        // The client closes its end once it has read the reply; disconnecting
        // before then would throw away what it has not read.
        let mut end = [0];
        let _ = transfer(
            pipe,
            &mut end,
            false,
            stop,
            Instant::now() + EXCHANGE_TIMEOUT,
        );
        Ok(())
    }
}

fn disconnect(pipe: HANDLE) -> Result<()> {
    match unsafe { DisconnectNamedPipe(pipe) }.map_err(win) {
        Ok(()) | Err(233) => Ok(()),
        Err(code) => Err(code),
    }
}

/// Asks the Argus listening on `name`, waiting up to `wait` while it answers
/// as many others as it can and up to `timeout` for the reply. Fails with the system's
/// error code: 2 when nothing listens, 1460 or 121 when it stays busy, 5 when
/// either end refuses the other, 109 when the instance hangs up unanswered.
pub fn ask(
    name: &str,
    request: &[u8],
    max_reply: usize,
    wait: Duration,
    timeout: Duration,
) -> Result<Vec<u8>> {
    let pipe = connect_within(name, wait)?;
    verify_server(pipe.0)?;
    let deadline = Instant::now() + timeout;
    write_frame(pipe.0, request, None, deadline)?;
    read_frame(pipe.0, max_reply, None, deadline)
}

/// Whether the listening process is the user's own Argus: the same user,
/// not sandboxed, at medium integrity or above. A process at medium
/// integrity reads the token of the user's elevated processes too; a token
/// it cannot read is refused, as nothing else tells who listens.
fn verify_server(pipe: HANDLE) -> Result<()> {
    let mut pid = 0;
    unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) }.map_err(win)?;
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .map(Handle)
        .map_err(win)?;
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) }.map_err(win)?;
    let token = Handle(token);
    if security::owners_peer(token.0, &security::current_sid()?)? {
        Ok(())
    } else {
        Err(5)
    }
}

fn read_frame(
    pipe: HANDLE,
    limit: usize,
    stop: Option<HANDLE>,
    deadline: Instant,
) -> Result<Vec<u8>> {
    let mut header = [0; 4];
    transfer(pipe, &mut header, false, stop, deadline)?;
    let len = u32::from_le_bytes(header) as usize;
    if len == 0 || len > limit {
        return Err(87);
    }
    let mut data = vec![0; len];
    transfer(pipe, &mut data, false, stop, deadline)?;
    Ok(data)
}

fn write_frame(pipe: HANDLE, data: &[u8], stop: Option<HANDLE>, deadline: Instant) -> Result<()> {
    let len = u32::try_from(data.len()).map_err(|_| 87u32)?;
    if len == 0 {
        return Err(87);
    }
    let mut frame = len.to_le_bytes().to_vec();
    frame.extend_from_slice(data);
    transfer(pipe, &mut frame, true, stop, deadline)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_name(tag: &str) -> String {
        format!(
            r"\\.\pipe\Argus.Automation.Test.{tag}.{}",
            std::process::id()
        )
    }

    #[test]
    fn the_owner_is_answered_one_request_per_connection() {
        let name = test_name("answer");
        let listener = Listener::open(&name, 1).unwrap();
        let stopper = listener.stopper();
        let server = std::thread::spawn(move || {
            listener.serve(1024, |request, client| {
                // This process, as it started.
                assert_eq!(client.pid, std::process::id());
                assert!(client.started.is_some());
                assert_eq!(client.started, started(std::process::id()));
                [b"re: ", request].concat()
            })
        });
        for request in [&b"one"[..], b"two"] {
            let reply = ask(
                &name,
                request,
                1024,
                Duration::from_secs(5),
                Duration::from_secs(5),
            )
            .unwrap();
            assert_eq!(reply, [b"re: ", request].concat());
        }
        // Too long: hung up unanswered, and the next is answered still.
        assert!(
            ask(
                &name,
                &[0; 2048],
                1024,
                Duration::from_secs(5),
                Duration::from_secs(5)
            )
            .is_err()
        );
        assert_eq!(
            ask(
                &name,
                b"three",
                1024,
                Duration::from_secs(5),
                Duration::from_secs(5)
            )
            .unwrap(),
            b"re: three"
        );
        stopper.stop();
        server.join().unwrap().unwrap();
    }

    #[test]
    fn clients_are_answered_side_by_side_up_to_the_number_opened_for() {
        let name = test_name("several");
        let listener = Listener::open(&name, 2).unwrap();
        let stopper = listener.stopper();
        // Each answer waits for the other: one at a time, neither would come.
        let both = Arc::new(std::sync::Barrier::new(2));
        let server = std::thread::spawn(move || {
            listener.serve(1024, |request, _| {
                if request != b"alone" {
                    both.wait();
                }
                request.to_vec()
            })
        });
        let question = |request: &'static [u8]| {
            let name = name.clone();
            std::thread::spawn(move || {
                ask(
                    &name,
                    request,
                    1024,
                    Duration::from_secs(20),
                    Duration::from_secs(20),
                )
            })
        };
        let asked = [question(b"one"), question(b"two")];
        for (asked, reply) in asked.into_iter().zip([&b"one"[..], b"two"]) {
            assert_eq!(asked.join().unwrap().unwrap(), reply);
        }
        // One more than there are instances waits its turn.
        let asked = [b"alone", b"alone", b"alone"].map(|request| question(request));
        for asked in asked {
            assert_eq!(asked.join().unwrap().unwrap(), b"alone");
        }
        stopper.stop();
        server.join().unwrap().unwrap();
    }

    #[test]
    fn the_name_is_claimed_once_and_nothing_answers_without_it() {
        let name = test_name("claim");
        let listener = Listener::open(&name, 2).unwrap();
        assert!(Listener::open(&name, 2).is_err());
        // Nor can another instance be added to those there are.
        let added = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide(&name).as_ptr()),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE,
                2,
                BUFFER,
                BUFFER,
                0,
                None,
            )
        };
        assert!(added.is_invalid());
        drop(listener);
        assert_eq!(
            ask(
                &name,
                b"x",
                16,
                Duration::from_millis(100),
                Duration::from_secs(1)
            ),
            Err(2)
        );
    }

    #[test]
    fn the_name_tells_session_and_user_apart() {
        let name = name("dev.argus.taskmanager.test").unwrap();
        assert!(name.starts_with(r"\\.\pipe\Argus.Automation.dev.argus.taskmanager.test."));
        assert!(name.ends_with(&security::current_sid().unwrap()));
    }
}
