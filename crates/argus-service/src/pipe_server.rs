//! The service's end of the pipe: its listening instances, the check of who
//! connects, and the handling of each request. The client's end and the
//! framing both ends share are in `pipe`.

use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::IO::OVERLAPPED;
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
#[cfg(test)]
use windows::Win32::System::Threading::OpenProcess;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::core::PCWSTR;

#[cfg(test)]
use argus_core::{NtBirthTicks, ProcessBirthMs};

use crate::operations::{Context, execute};
use crate::pipe::{READ_TIMEOUT, event, receive, send, wait_io};
#[cfg(test)]
use crate::pipe::{connect, request, request_with_timeout, transfer};
use crate::protocol::{MAX_FRAME, Operation, Reply, Request};
use crate::security;
use crate::util::{Handle, INCOMPATIBLE, Result, wide, win};

const CLIENTS: usize = 8;
/// Upper bound to wait for in-flight IPC workers during service stop so a
/// stuck kernel IOCTL cannot exceed SCM's 30 s stop timeout.
const STOP_WORKER_WAIT: Duration = Duration::from_secs(8);

fn create(name: &str, sd: &security::Descriptor, first: bool) -> Result<Handle> {
    let mut mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide(name).as_ptr()),
            mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            CLIENTS as u32 + 1,
            MAX_FRAME as u32 + 4,
            MAX_FRAME as u32 + 4,
            1000,
            Some(&sd.attributes()),
        )
    };
    if handle.is_invalid() {
        return Err(unsafe { GetLastError() }.0);
    }
    Ok(Handle(handle))
}

fn disconnect(pipe: HANDLE) -> Result<()> {
    match unsafe { DisconnectNamedPipe(pipe) }.map_err(win) {
        // A peer may already have closed an aborted or refused connection.
        Ok(()) | Err(233) => Ok(()),
        Err(code) => Err(code),
    }
}

pub fn serve(name: &str, owner: String, stop: Arc<Handle>, ready: impl FnOnce()) -> Result<()> {
    let descriptor = security::pipe_descriptor(&owner)?;
    serve_with_descriptor(
        name,
        owner,
        stop,
        &descriptor,
        Arc::new(Context::new()),
        ready,
    )
}

fn serve_with_descriptor(
    name: &str,
    owner: String,
    stop: Arc<Handle>,
    descriptor: &security::Descriptor,
    context: Arc<Context>,
    ready: impl FnOnce(),
) -> Result<()> {
    let mut listener = create(name, descriptor, true)?;
    let active = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::sync_channel::<ActiveClient>(CLIENTS);
    let worker_stop = stop.clone();
    let remaining = Arc::new((Mutex::new(CLIENTS), Condvar::new()));
    let shutdown_context = context.clone();
    let workers = spawn_workers(
        CLIENTS,
        rx,
        remaining.clone(),
        move |client: ActiveClient| {
            let _ = handle_client(
                client.pipe.as_ref().unwrap().0,
                &owner,
                worker_stop.0,
                &context,
            );
        },
    )?;
    ready();
    let result = (|| loop {
        if unsafe { WaitForSingleObject(stop.0, 0) } == WAIT_OBJECT_0 {
            return Ok(());
        }
        let connected = event()?;
        let mut ov = OVERLAPPED {
            hEvent: connected.0,
            ..Default::default()
        };
        let r = unsafe { ConnectNamedPipe(listener.0, Some(&mut ov)) };
        if !r
            .as_ref()
            .is_err_and(|e| e.code() == ERROR_PIPE_CONNECTED.to_hresult())
        {
            match wait_io(
                listener.0,
                &mut ov,
                r,
                Some(stop.0),
                Instant::now() + Duration::from_secs(86400),
            ) {
                Err(995) => return Ok(()),
                Err(1460) => continue,
                Err(109 | 232 | 233) => {
                    // A client can close between CreateNamedPipe and accept.
                    // Reuse this instance to keep the pipe name claimed and
                    // avoid consuming another slot in the bounded instance pool.
                    disconnect(listener.0)?;
                    continue;
                }
                Err(e) => return Err(e),
                Ok(_) => {}
            }
        }
        // Past the limit none is taken, and the client is not asked about;
        // nor is one from a sandboxed or low-integrity process
        // (`security::may_connect`).
        if active.load(Ordering::Acquire) >= CLIENTS || !security::may_connect(listener.0) {
            disconnect(listener.0)?;
            continue;
        }
        // Create the next listener before handing off the connected instance;
        // there is never a gap in which another process can claim the pipe name.
        let next = create(name, descriptor, false)?;
        let client = std::mem::replace(&mut listener, next);
        active.fetch_add(1, Ordering::AcqRel);
        tx.try_send(ActiveClient {
            pipe: Some(client),
            active: active.clone(),
        })
        .map_err(|_| 31u32)?;
    })();
    drop(listener);
    drop(tx);
    // Signal periodic snapshot readers to exit even if a detached IPC worker
    // keeps `Arc<Context>` alive past `STOP_WORKER_WAIT`.
    shutdown_context.shutdown();
    let (lock, cv) = &*remaining;
    let deadline = Instant::now() + STOP_WORKER_WAIT;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    while *guard > 0 {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let (next, _) = cv
            .wait_timeout(guard, rem)
            .unwrap_or_else(|e| e.into_inner());
        guard = next;
    }
    let stuck = *guard;
    drop(guard);
    if stuck == 0 {
        for worker in workers {
            let _ = worker.join();
        }
    } else {
        // Recorded in the service's in-process diagnostic ring (and tests);
        // the listener is already closed on stop.
        argus_core::diagnostics::warn(
            "service stop",
            format!(
                "detaching {stuck} IPC worker(s) still blocked after {} ms",
                STOP_WORKER_WAIT.as_millis()
            ),
        );
        for worker in workers {
            if worker.is_finished() {
                let _ = worker.join();
            }
        }
    }
    result
}

struct ActiveClient {
    pipe: Option<Handle>,
    active: Arc<AtomicUsize>,
}

impl Drop for ActiveClient {
    fn drop(&mut self) {
        // Close the server endpoint before making its instance slot available.
        drop(self.pipe.take());
        self.active.fetch_sub(1, Ordering::Release);
    }
}

struct WorkerExit(Arc<(Mutex<usize>, Condvar)>);

impl Drop for WorkerExit {
    fn drop(&mut self) {
        let (lock, cv) = &*self.0;
        let mut count = lock.lock().unwrap_or_else(|e| e.into_inner());
        *count = count.saturating_sub(1);
        if *count == 0 {
            cv.notify_all();
        }
    }
}

fn spawn_workers<T: Send + 'static>(
    count: usize,
    rx: mpsc::Receiver<T>,
    remaining: Arc<(Mutex<usize>, Condvar)>,
    run: impl Fn(T) + Send + Sync + 'static,
) -> Result<Vec<std::thread::JoinHandle<()>>> {
    let rx = Arc::new(Mutex::new(rx));
    let run = Arc::new(run);
    (0..count)
        .map(|_| {
            let (rx, run, remaining) = (rx.clone(), run.clone(), remaining.clone());
            std::thread::Builder::new()
                .name("argus-service-ipc".into())
                .spawn(move || {
                    let _exit = WorkerExit(remaining);
                    loop {
                        let work = rx.lock().unwrap().recv();
                        let Ok(work) = work else {
                            break;
                        };
                        run(work);
                    }
                })
                .map_err(crate::util::io)
        })
        .collect()
}

fn handle_client(pipe: HANDLE, owner: &str, stop: HANDLE, context: &Context) -> Result<()> {
    let request: Request = receive(pipe, Some(stop), Instant::now() + READ_TIMEOUT)?;
    let pid = security::authenticate(pipe, owner)?;
    // Never run a request of another protocol. A v13+ client understands an
    // explicit ProtocolMismatch reply in a single RTT (including periodic
    // reads and rule calls); older (< 13) clients expect the pipe to close
    // without a reply so they fall back to Ping(v1) instead of hitting JSON
    // deserialization error 87 on an unknown Reply variant.
    if request.protocol != crate::PROTOCOL && !matches!(request.operation, Operation::Ping) {
        if request.protocol >= 13 {
            let _ = send(
                pipe,
                &Reply::ProtocolMismatch {
                    protocol: crate::PROTOCOL,
                },
                Some(stop),
                Instant::now() + READ_TIMEOUT,
            );
        }
        return Err(INCOMPATIBLE);
    }
    if unsafe { WaitForSingleObject(stop, 0) } == WAIT_OBJECT_0 {
        return Err(995);
    }
    let reply = execute(request.operation, context, pid);
    send(pipe, &reply, Some(stop), Instant::now() + READ_TIMEOUT)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::System::Threading::SetEvent;

    use crate::snapshot::tests::PATIENCE;

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// Asks for something read-only, again while the server refuses for want of
    /// a free worker: one that has answered gives its place back only when it
    /// gets its next turn. A worker a slow read keeps busy never does.
    fn answer(name: &str, operation: Operation) -> Reply {
        let deadline = Instant::now() + PATIENCE;
        loop {
            match request_with_timeout(name, std::process::id(), operation.clone(), PATIENCE) {
                Ok(reply) => return reply,
                Err(code) => {
                    assert!(
                        matches!(code, 109 | 121 | 231..=233 | 1460) && Instant::now() < deadline,
                        "{operation:?} failed: {code}"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }

    #[test]
    fn persistent_workers_defer_thread_local_cleanup_until_shutdown() {
        use std::cell::RefCell;
        struct DelayedExit(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);
        impl Drop for DelayedExit {
            fn drop(&mut self) {
                let _ = self.0.send(());
                let _ = self.1.recv_timeout(PATIENCE);
            }
        }
        thread_local! { static EXIT: RefCell<Option<DelayedExit>> = const { RefCell::new(None) }; }
        let (entered, waiting) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel();
        let teardown = Mutex::new(Some(DelayedExit(entered, gate)));
        let (tx, rx) = mpsc::sync_channel(8);
        let (answered, replies) = mpsc::channel();
        let remaining = Arc::new((Mutex::new(1), Condvar::new()));
        let workers = spawn_workers(1, rx, remaining, move |()| {
            EXIT.with(|exit| {
                if exit.borrow().is_none() {
                    *exit.borrow_mut() = teardown.lock().unwrap().take();
                }
            });
            let _ = answered.send(std::thread::current().id());
        })
        .unwrap();
        tx.send(()).unwrap();
        let first = replies.recv_timeout(PATIENCE).unwrap();
        tx.send(()).unwrap();
        let second = replies.recv_timeout(PATIENCE);
        let idle = waiting.try_recv().is_err();
        drop(tx);
        let stopping = waiting.recv_timeout(PATIENCE).is_ok();
        release.send(()).unwrap();
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(second.unwrap(), first);
        assert!(idle, "thread cleanup ran between requests");
        assert!(stopping, "thread cleanup was not joined at shutdown");
    }

    pub(crate) fn name() -> String {
        format!(
            r"\\.\pipe\Argus.Test.{}.{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )
    }

    struct TestServer {
        name: String,
        stop: Arc<Handle>,
        thread: Option<std::thread::JoinHandle<Result<()>>>,
    }

    impl TestServer {
        fn new(owner: String) -> Self {
            Self::with_context(owner, Context::testing())
        }

        fn with_context(owner: String, context: Context) -> Self {
            Self::labelled(owner, context, "")
        }

        /// `label` ends the pipe's descriptor: a SACL, or nothing.
        fn labelled(owner: String, context: Context, label: &'static str) -> Self {
            let name = name();
            let stop = Arc::new(event().unwrap());
            let (tx, rx) = std::sync::mpsc::channel();
            let thread = {
                let name = name.clone();
                let stop = stop.clone();
                std::thread::spawn(move || {
                    // The test server is not System. Give its own account the
                    // right to create instances, independently of the owner
                    // token the production authenticator is asked to verify.
                    let sid = security::current_sid().unwrap();
                    let sd =
                        security::Descriptor::new(&format!("D:P(A;;GA;;;{sid}){label}")).unwrap();
                    serve_with_descriptor(&name, owner, stop, &sd, Arc::new(context), || {
                        tx.send(()).unwrap()
                    })
                })
            };
            rx.recv_timeout(PATIENCE).unwrap();
            Self {
                name,
                stop,
                thread: Some(thread),
            }
        }

        fn call(&self, op: Operation) -> Result<Reply> {
            request(&self.name, std::process::id(), op)
        }

        fn connect(&self) -> Handle {
            connect(&self.name).unwrap()
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            unsafe {
                SetEvent(self.stop.0).unwrap();
            }
            self.thread.take().unwrap().join().unwrap().unwrap();
        }
    }

    #[test]
    fn client_closed_before_accept_keeps_the_service_available() {
        let name = name();
        let stop = Arc::new(event().unwrap());
        let (ready, waiting) = std::sync::mpsc::channel();
        let (resume, gate) = std::sync::mpsc::channel();
        let thread = {
            let name = name.clone();
            let stop = stop.clone();
            std::thread::spawn(move || {
                let owner = security::current_sid().unwrap();
                let sd = security::Descriptor::new(&format!("D:P(A;;GA;;;{owner})")).unwrap();
                serve_with_descriptor(
                    &name,
                    owner,
                    stop,
                    &sd,
                    Arc::new(Context::testing()),
                    || {
                        ready.send(()).unwrap();
                        gate.recv_timeout(PATIENCE).unwrap();
                    },
                )
            })
        };
        waiting.recv_timeout(PATIENCE).unwrap();
        // Connect and close while the server is deliberately still before accept.
        drop(connect(&name).unwrap());
        resume.send(()).unwrap();
        let reply = request_with_timeout(&name, std::process::id(), Operation::Ping, PATIENCE);
        unsafe {
            SetEvent(stop.0).unwrap();
        }
        let result = thread.join().unwrap();
        assert_eq!(result, Ok(()), "client disconnect terminated the listener");
        assert!(matches!(reply, Ok(Reply::Pong { .. })));
    }

    #[test]
    fn production_acl_allows_client_but_not_another_server() {
        let name = name();
        let owner = security::current_sid().unwrap();
        let sd = security::pipe_descriptor(&owner).unwrap();
        let server = create(&name, &sd, true).unwrap();
        if !argus_core::privilege::is_elevated() {
            assert!(matches!(create(&name, &sd, false), Err(5)));
        }
        let client =
            std::thread::spawn(move || request(&name, std::process::id(), Operation::Ping));
        let done = event().unwrap();
        let mut ov = OVERLAPPED {
            hEvent: done.0,
            ..Default::default()
        };
        let result = unsafe { ConnectNamedPipe(server.0, Some(&mut ov)) };
        if !result
            .as_ref()
            .is_err_and(|e| e.code() == ERROR_PIPE_CONNECTED.to_hresult())
        {
            wait_io(
                server.0,
                &mut ov,
                result,
                None,
                Instant::now() + READ_TIMEOUT,
            )
            .unwrap();
        }
        let stop = event().unwrap();
        handle_client(server.0, &owner, stop.0, &Context::testing()).unwrap();
        assert!(matches!(
            client.join().unwrap().unwrap(),
            Reply::Pong { .. }
        ));
    }

    #[test]
    fn rejects_wrong_account_malformed_frames_and_protocol() {
        let wrong = TestServer::new("S-1-5-18".into());
        assert!(wrong.call(Operation::Ping).is_err());
        let server = TestServer::new(security::current_sid().unwrap());
        assert!(matches!(
            server
                .call(Operation::FindHandles {
                    paths: vec![r"\\server\share\file".into()]
                })
                .unwrap(),
            Reply::Error(_)
        ));
        assert!(matches!(
            server.call(Operation::NetworkSnapshot).unwrap(),
            Reply::Network(None)
        ));
        let raw = server.connect();
        let deadline = Instant::now() + READ_TIMEOUT;
        transfer(
            raw.0,
            &mut (MAX_FRAME as u32 + 1).to_le_bytes(),
            true,
            None,
            deadline,
        )
        .unwrap();
        assert!(receive::<Reply>(raw.0, None, deadline).is_err());
        let raw = server.connect();
        send(
            raw.0,
            &Request {
                protocol: 12,
                operation: Operation::NetworkSnapshot,
            },
            None,
            deadline,
        )
        .unwrap();
        assert!(receive::<Reply>(raw.0, None, deadline).is_err());
        let raw = server.connect();
        send(
            raw.0,
            &Request {
                protocol: 99,
                operation: Operation::NetworkSnapshot,
            },
            None,
            deadline,
        )
        .unwrap();
        assert!(matches!(
            receive::<Reply>(raw.0, None, deadline).unwrap(),
            Reply::ProtocolMismatch {
                protocol: crate::PROTOCOL
            }
        ));
        assert!(matches!(
            server.call(Operation::Ping).unwrap(),
            Reply::Pong { .. }
        ));
    }

    /// Waits for a client on a listening instance.
    fn accept(pipe: &Handle) {
        let connected = event().unwrap();
        let mut ov = OVERLAPPED {
            hEvent: connected.0,
            ..Default::default()
        };
        let result = unsafe { ConnectNamedPipe(pipe.0, Some(&mut ov)) };
        if !result
            .as_ref()
            .is_err_and(|e| e.code() == ERROR_PIPE_CONNECTED.to_hresult())
        {
            wait_io(pipe.0, &mut ov, result, None, Instant::now() + READ_TIMEOUT).unwrap();
        }
    }

    /// Serves `clients` connections as a service of `protocol` that runs
    /// nothing: Ping gets its Pong, any other request is dropped unanswered,
    /// as handle_client drops one of another protocol (or one whose
    /// execution failed). Returns the operations received, in order.
    pub(crate) fn dropping_server(
        name: &str,
        protocol: u32,
        clients: usize,
    ) -> std::thread::JoinHandle<Vec<String>> {
        losing_server(name, protocol, clients, 0)
    }

    /// Like `dropping_server`, but the first `lost` Pings go unanswered too,
    /// as one whose answer is lost to a broken pipe or a timeout.
    pub(crate) fn losing_server(
        name: &str,
        protocol: u32,
        clients: usize,
        mut lost: usize,
    ) -> std::thread::JoinHandle<Vec<String>> {
        let name = name.to_string();
        let (ready, listening) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let owner = security::current_sid().unwrap();
            let sd = security::Descriptor::new(&format!("D:P(A;;GA;;;{owner})")).unwrap();
            let mut listener = create(&name, &sd, true).unwrap();
            ready.send(()).unwrap();
            let mut seen = Vec::new();
            for _ in 0..clients {
                accept(&listener);
                // The next instance listens before this one closes, as in serve.
                let next = create(&name, &sd, false).unwrap();
                let client = std::mem::replace(&mut listener, next);
                let request: Request =
                    receive(client.0, None, Instant::now() + READ_TIMEOUT).unwrap();
                let op = format!("{:?}", request.operation);
                seen.push(op.split([' ', '{']).next().unwrap().to_string());
                if matches!(request.operation, Operation::Ping) {
                    if lost > 0 {
                        lost -= 1;
                        continue;
                    }
                    let pong = Reply::Pong {
                        version: "0.0.0".into(),
                        protocol,
                        diagnostics: None,
                        sensor_driver_version: None,
                    };
                    send(client.0, &pong, None, Instant::now() + READ_TIMEOUT).unwrap();
                }
            }
            seen
        });
        listening.recv_timeout(PATIENCE).unwrap();
        server
    }

    #[test]
    fn an_old_service_that_drops_a_request_is_told_from_a_failure() {
        let terminate = || Operation::Terminate {
            pid: 5,
            create_time: ProcessBirthMs::from_raw(1),
        };
        // An old service: the Ping after the dropped request reports its
        // protocol, so the request is known not to have run.
        for (operation, expected) in [
            (terminate(), "Terminate"),
            (
                Operation::IoPriority {
                    pid: 5,
                    create_time: ProcessBirthMs::from_raw(1),
                    priority: argus_core::actions::IoPriority::Low,
                },
                "IoPriority",
            ),
            (
                Operation::MemoryPriority {
                    pid: 5,
                    create_time: ProcessBirthMs::from_raw(1),
                    priority: argus_core::actions::MemoryPriority::Low,
                },
                "MemoryPriority",
            ),
            (
                Operation::Cores {
                    pid: 5,
                    create_time: ProcessBirthMs::from_raw(1),
                    change: argus_core::actions::CoreChange {
                        sets: Some(Default::default()),
                        affinity: None,
                    },
                },
                "Cores",
            ),
        ] {
            let name = name();
            let server = dropping_server(&name, crate::PROTOCOL - 1, 2);
            assert_eq!(
                request(&name, std::process::id(), operation).unwrap_err(),
                INCOMPATIBLE
            );
            assert_eq!(server.join().unwrap(), [expected, "Ping"]);
        }
        // A current service that dropped it may have run it: the error stays.
        let name = self::name();
        let server = dropping_server(&name, crate::PROTOCOL, 2);
        assert_eq!(
            request(&name, std::process::id(), terminate()).unwrap_err(),
            109
        );
        assert_eq!(server.join().unwrap(), ["Terminate", "Ping"]);
        // Periodic reads are not probed.
        let name = self::name();
        let server = dropping_server(&name, crate::PROTOCOL - 1, 1);
        assert_eq!(
            request(&name, std::process::id(), Operation::NetworkSnapshot).unwrap_err(),
            109
        );
        assert_eq!(server.join().unwrap(), ["NetworkSnapshot"]);
    }

    #[test]
    fn protocol_mismatch_handshake_handles_v12_and_v14_peers() {
        // 1. v13 client -> simulated v12 server (Ping(v1) returns protocol 12,
        //    non-Ping disconnects without a reply) -> INCOMPATIBLE.
        let name = self::name();
        let server = dropping_server(&name, 12, 2);
        assert_eq!(
            request(
                &name,
                std::process::id(),
                Operation::Terminate {
                    pid: 5,
                    create_time: ProcessBirthMs::from_raw(1),
                },
            )
            .unwrap_err(),
            INCOMPATIBLE
        );
        assert_eq!(server.join().unwrap(), ["Terminate", "Ping"]);

        // 2. Simulated v12 client (protocol 12) -> v13 server: server closes
        //    without Reply::ProtocolMismatch so client gets pipe disconnect
        //    (109/232/233), then Ping(v1) reports protocol 13 -> INCOMPATIBLE.
        let v13 = TestServer::new(security::current_sid().unwrap());
        let raw = v13.connect();
        let deadline = Instant::now() + READ_TIMEOUT;
        send(
            raw.0,
            &Request {
                protocol: 12,
                operation: Operation::Terminate {
                    pid: 5,
                    create_time: ProcessBirthMs::from_raw(1),
                },
            },
            None,
            deadline,
        )
        .unwrap();
        assert!(matches!(
            receive::<Reply>(raw.0, None, deadline),
            Err(109 | 232 | 233)
        ));
        assert!(matches!(
            v13.call(Operation::Ping).unwrap(),
            Reply::Pong {
                protocol: crate::PROTOCOL,
                ..
            }
        ));

        // 3. A newer client -> this server returns Reply::ProtocolMismatch with
        //    its own protocol directly without Ping(v1), and a v13+ client maps
        //    ProtocolMismatch directly to INCOMPATIBLE in a single RTT (even for
        //    periodic snapshots & ApplyRule).
        for op in [
            Operation::NetworkSnapshot,
            Operation::DiskSnapshot {},
            Operation::SensorSnapshot {},
            Operation::ApplyRule {
                pid: 5,
                create_time: ProcessBirthMs::from_raw(1),
                priority: None,
                efficiency: None,
                io_priority: None,
                memory_priority: None,
                cores: None,
            },
        ] {
            let raw = v13.connect();
            send(
                raw.0,
                &Request {
                    protocol: crate::PROTOCOL + 1,
                    operation: op,
                },
                None,
                deadline,
            )
            .unwrap();
            assert!(matches!(
                receive::<Reply>(raw.0, None, deadline).unwrap(),
                Reply::ProtocolMismatch {
                    protocol: crate::PROTOCOL
                }
            ));
        }

        // Verify v13 client handles Reply::ProtocolMismatch from a peer in 1 RTT
        // without issuing a follow-up Ping(v1).
        let mismatch_name = self::name();
        let (ready, listening) = std::sync::mpsc::channel();
        let mismatch_server = {
            let mismatch_name = mismatch_name.clone();
            std::thread::spawn(move || {
                let owner = security::current_sid().unwrap();
                let sd = security::Descriptor::new(&format!("D:P(A;;GA;;;{owner})")).unwrap();
                let mut listener = create(&mismatch_name, &sd, true).unwrap();
                ready.send(()).unwrap();
                let mut seen = Vec::new();
                for _ in 0..4 {
                    accept(&listener);
                    let next = create(&mismatch_name, &sd, false).unwrap();
                    let client = std::mem::replace(&mut listener, next);
                    let req: Request =
                        receive(client.0, None, Instant::now() + READ_TIMEOUT).unwrap();
                    seen.push(format!("{:?}", req.operation));
                    send(
                        client.0,
                        &Reply::ProtocolMismatch {
                            protocol: crate::PROTOCOL + 1,
                        },
                        None,
                        Instant::now() + READ_TIMEOUT,
                    )
                    .unwrap();
                }
                seen
            })
        };
        listening.recv_timeout(PATIENCE).unwrap();
        for op in [
            Operation::NetworkSnapshot,
            Operation::DiskSnapshot {},
            Operation::SensorSnapshot {},
            Operation::ApplyRule {
                pid: 5,
                create_time: ProcessBirthMs::from_raw(1),
                priority: None,
                efficiency: None,
                io_priority: None,
                memory_priority: None,
                cores: None,
            },
        ] {
            assert_eq!(
                request(&mismatch_name, std::process::id(), op).unwrap_err(),
                INCOMPATIBLE
            );
        }
        let seen = mismatch_server.join().unwrap();
        assert_eq!(seen.len(), 4);
        assert!(seen.iter().all(|s| !s.starts_with("Ping")));
    }

    #[test]
    fn stalled_client_does_not_block_other_clients_or_stop() {
        let server = TestServer::new(security::current_sid().unwrap());
        let _stalled = server.connect();
        assert!(matches!(
            server.call(Operation::Ping).unwrap(),
            Reply::Pong { .. }
        ));
        let start = Instant::now();
        drop(server);
        // A stop that waited for the stalled request would take what is left
        // of its `READ_TIMEOUT`.
        assert!(start.elapsed() < READ_TIMEOUT * 4 / 5);
    }

    #[test]
    fn client_limit_does_not_take_down_listener() {
        let server = TestServer::new(security::current_sid().unwrap());
        let stalled: Vec<_> = (0..CLIENTS).map(|_| server.connect()).collect();
        assert!(server.call(Operation::Ping).is_err());
        drop(stalled);
        // Workers observe broken pipes asynchronously. All retries here are
        // read-only probes; the production client never replays mutations.
        let start = Instant::now();
        loop {
            if matches!(server.call(Operation::Ping), Ok(Reply::Pong { .. })) {
                break;
            }
            assert!(start.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// How the names of two events begin: the one `low_integrity_reader` sets
    /// once it holds its connections, and the one it waits on before letting
    /// them go.
    const HOLDING: &str = r"Local\Argus.Test.Holding.";
    const RELEASE: &str = r"Local\Argus.Test.Release.";

    /// Run at low integrity by `low_integrity_connections_take_no_worker`:
    /// opens as many connections as the service has workers, for reading
    /// only, sets the event that says so, holds them until the other event is
    /// set, and expects each to have been let go.
    #[test]
    #[ignore = "child fixture used by low_integrity_connections_take_no_worker"]
    fn low_integrity_reader() {
        use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_PIPE_BUSY};
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_READ_DATA, FILE_WRITE_DATA, OPEN_EXISTING, ReadFile,
        };
        use windows::Win32::System::Pipes::WaitNamedPipeW;
        use windows::Win32::System::Threading::{
            EVENT_MODIFY_STATE, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE,
        };
        // The names come as more test filters, which name no test.
        let given = |prefix: &str| {
            let name = std::env::args().find(|arg| arg.starts_with(prefix));
            wide(&name.unwrap())
        };
        let name = given(r"\\.\pipe\");
        let holding = given(HOLDING);
        let release = given(RELEASE);
        let open = |access: u32| loop {
            let opened = unsafe {
                CreateFileW(
                    PCWSTR(name.as_ptr()),
                    access,
                    Default::default(),
                    None,
                    OPEN_EXISTING,
                    Default::default(),
                    None,
                )
            };
            match opened {
                Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() => {
                    unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), 5000) }
                        .ok()
                        .unwrap();
                }
                opened => break opened,
            }
        };
        // Below the pipe's integrity a process may read it, but never write a
        // request to it.
        let denied = open(FILE_READ_DATA.0 | FILE_WRITE_DATA.0 | 0x100080).unwrap_err();
        assert_eq!(denied.code(), E_ACCESSDENIED);
        let pipes: Vec<_> = (0..CLIENTS)
            .map(|_| Handle(open(FILE_READ_DATA.0 | 0x100080).unwrap()))
            .collect();
        let holding = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(holding.as_ptr())) };
        let holding = Handle(holding.unwrap());
        let release =
            unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(release.as_ptr())) };
        let release = Handle(release.unwrap());
        unsafe { SetEvent(holding.0) }.unwrap();
        // All held until the owner's request has its answer.
        assert_eq!(
            unsafe { WaitForSingleObject(release.0, 30_000) },
            WAIT_OBJECT_0
        );
        for pipe in pipes {
            let mut byte = [0u8; 1];
            let mut read = 0;
            let error = unsafe { ReadFile(pipe.0, Some(&mut byte), Some(&mut read), None) }
                .map_err(win)
                .unwrap_err();
            assert!(matches!(error, 109 | 233), "{error}");
        }
    }

    /// A process of the account that reads the pipe from below its integrity,
    /// as a sandboxed browser tab could, killed when dropped.
    struct LowIntegrityReader(Handle);

    impl LowIntegrityReader {
        /// Starts `low_integrity_reader` on `pipe`, which sets the event
        /// named `holding` once it holds its connections, and lets them go
        /// once the one named `release` is set.
        fn spawn(pipe: &str, holding: &str, release: &str) -> Self {
            use windows::Win32::System::Threading::{
                CREATE_NO_WINDOW, CreateProcessAsUserW, PROCESS_INFORMATION, STARTUPINFOW,
            };
            let token = security::tests::low_integrity_token();
            let exe = std::env::current_exe().unwrap();
            let mut command = wide(&format!(
                "\"{}\" --exact pipe_server::tests::low_integrity_reader --ignored {pipe} \
                 {holding} {release}",
                exe.display()
            ));
            let startup = STARTUPINFOW {
                cb: size_of::<STARTUPINFOW>() as u32,
                ..Default::default()
            };
            let mut info = PROCESS_INFORMATION::default();
            unsafe {
                CreateProcessAsUserW(
                    Some(token.0),
                    PCWSTR(wide(&exe.to_string_lossy()).as_ptr()),
                    Some(windows::core::PWSTR(command.as_mut_ptr())),
                    None,
                    None,
                    false,
                    CREATE_NO_WINDOW,
                    None,
                    PCWSTR::null(),
                    &startup,
                    &mut info,
                )
            }
            .unwrap();
            drop(Handle(info.hThread));
            Self(Handle(info.hProcess))
        }

        fn exit_code(&self, wait: Duration) -> Option<u32> {
            use windows::Win32::System::Threading::GetExitCodeProcess;
            if unsafe { WaitForSingleObject(self.0.0, wait.as_millis() as u32) } != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0;
            unsafe { GetExitCodeProcess(self.0.0, &mut code) }.unwrap();
            Some(code)
        }
    }

    impl Drop for LowIntegrityReader {
        fn drop(&mut self) {
            unsafe {
                let _ = windows::Win32::System::Threading::TerminateProcess(self.0.0, 1);
                WaitForSingleObject(self.0.0, 5000);
            }
        }
    }

    /// A low-integrity process of the account opens as many connections as
    /// there are workers, none able to send a request. None of them holds a
    /// worker: while the process still holds them all, the owner's request
    /// is answered.
    #[test]
    fn low_integrity_connections_take_no_worker() {
        use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects};
        let deadline = Instant::now() + Duration::from_secs(30);
        let left = || deadline.saturating_duration_since(Instant::now());
        // As the production descriptor labels the pipe. Stopped and joined
        // when dropped, a failing step on the way included.
        let server = TestServer::labelled(
            security::current_sid().unwrap(),
            Context::testing(),
            "S:(ML;;NW;;;ME)",
        );
        // Events the reader may set and wait on from its integrity.
        let owner = security::current_sid().unwrap();
        let low =
            security::Descriptor::new(&format!("D:P(A;;GA;;;{owner})S:(ML;;NW;;;LW)")).unwrap();
        let named_event = |prefix: &str| {
            let name = format!(
                "{prefix}{}.{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let event = unsafe {
                CreateEventW(
                    Some(&low.attributes()),
                    true,
                    false,
                    PCWSTR(wide(&name).as_ptr()),
                )
            };
            (Handle(event.unwrap()), name)
        };
        let (holding, holding_name) = named_event(HOLDING);
        let (release, release_name) = named_event(RELEASE);
        let reader = LowIntegrityReader::spawn(&server.name, &holding_name, &release_name);
        let waited = unsafe {
            WaitForMultipleObjects(&[holding.0, reader.0.0], false, left().as_millis() as u32)
        };
        let reply = (waited == WAIT_OBJECT_0).then(|| {
            request_with_timeout(
                &server.name,
                std::process::id(),
                Operation::Ping,
                left().min(Duration::from_secs(2)),
            )
        });
        // Only now may the reader let its connections go.
        unsafe { SetEvent(release.0) }.unwrap();
        let code = reader.exit_code(left());
        drop(server);
        assert_eq!(waited, WAIT_OBJECT_0, "the reader held no connections");
        assert!(matches!(reply, Some(Ok(Reply::Pong { .. }))), "{reply:?}");
        assert_eq!(code, Some(0));
    }

    #[test]
    fn reply_survives_a_delayed_reader() {
        let server = TestServer::new(security::current_sid().unwrap());
        let raw = server.connect();
        let deadline = Instant::now() + READ_TIMEOUT;
        send(
            raw.0,
            &Request {
                protocol: crate::PROTOCOL,
                operation: Operation::Ping,
            },
            None,
            deadline,
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(matches!(
            receive::<Reply>(raw.0, None, deadline).unwrap(),
            Reply::Pong { .. }
        ));
    }

    #[test]
    fn network_reply_crosses_pipe_buffers_without_expanding_request_limit() {
        let name = name();
        let owner = security::current_sid().unwrap();
        let sd = security::pipe_descriptor(&owner).unwrap();
        let server = create(&name, &sd, true).unwrap();
        let client = std::thread::spawn(move || {
            request(&name, std::process::id(), Operation::NetworkSnapshot)
        });
        let connected = event().unwrap();
        let mut ov = OVERLAPPED {
            hEvent: connected.0,
            ..Default::default()
        };
        let result = unsafe { ConnectNamedPipe(server.0, Some(&mut ov)) };
        if !result
            .as_ref()
            .is_err_and(|e| e.code() == ERROR_PIPE_CONNECTED.to_hresult())
        {
            wait_io(
                server.0,
                &mut ov,
                result,
                None,
                Instant::now() + READ_TIMEOUT,
            )
            .unwrap();
        }
        let request: Request = receive(server.0, None, Instant::now() + READ_TIMEOUT).unwrap();
        assert!(matches!(request.operation, Operation::NetworkSnapshot));
        security::authenticate(server.0, &owner).unwrap();
        let frame = crate::NetworkFrame {
            epoch: "large".into(),
            elapsed_us: 1_000_000,
            counters: (0..8192)
                .map(|pid| (pid, 1, 0, 1_000_000, 2_000_000))
                .collect(),
            loopback: vec![(3_000_000, 4_000_000); 8192],
        };
        let reply = Reply::Network(Some(frame));
        assert!(serde_json::to_vec(&reply).unwrap().len() > MAX_FRAME);
        send(server.0, &reply, None, Instant::now() + READ_TIMEOUT).unwrap();
        let Reply::Network(Some(frame)) = client.join().unwrap().unwrap() else {
            panic!("unexpected reply")
        };
        assert_eq!(frame.counters.len(), 8192);
    }

    /// A waiting process of this test's own, killed when dropped.
    struct Child(std::process::Child);

    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    impl Child {
        fn spawn() -> Self {
            Self(
                std::process::Command::new("cmd.exe")
                    .args(["/d", "/c", "pause"])
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .creation_flags(0x08000000)
                    .spawn()
                    .unwrap(),
            )
        }

        fn handle(&self) -> HANDLE {
            HANDLE(self.0.as_raw_handle())
        }

        /// The creation time as requests carry it (Unix ms).
        fn created(&self) -> ProcessBirthMs {
            use windows::Win32::System::Threading::GetProcessTimes;
            let (mut created, mut exited, mut kernel, mut user) = Default::default();
            unsafe {
                GetProcessTimes(
                    self.handle(),
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user,
                )
                .unwrap();
            }
            let ticks = ((u64::from(created.dwHighDateTime) << 32)
                | u64::from(created.dwLowDateTime)) as i64;
            NtBirthTicks(ticks).to_birth_ms()
        }
    }

    #[test]
    fn requests_of_another_protocol_are_never_run() {
        use windows::Win32::System::Threading::{GetPriorityClass, IDLE_PRIORITY_CLASS};
        let server = TestServer::new(security::current_sid().unwrap());
        let mut child = Child::spawn();
        let (pid, time) = (child.0.id(), child.created());
        let normal = unsafe { GetPriorityClass(child.handle()) };
        assert_ne!(normal, IDLE_PRIORITY_CLASS.0);
        let idle = || Operation::Priority {
            pid,
            create_time: time,
            priority: argus_core::actions::Priority::Idle,
        };
        for protocol in [crate::PROTOCOL - 1, crate::PROTOCOL + 1, 1] {
            for operation in [
                idle(),
                Operation::Terminate {
                    pid,
                    create_time: time,
                },
            ] {
                let raw = server.connect();
                let deadline = Instant::now() + READ_TIMEOUT;
                send(
                    raw.0,
                    &Request {
                        protocol,
                        operation,
                    },
                    None,
                    deadline,
                )
                .unwrap();
                // v13+ receives an explicit ProtocolMismatch reply; older
                // clients (< 13) see the pipe close without a reply so they
                // fall back to Ping(v1) without a JSON error.
                let reply = receive::<Reply>(raw.0, None, deadline);
                if protocol >= 13 {
                    assert!(matches!(
                        reply.unwrap(),
                        Reply::ProtocolMismatch {
                            protocol: crate::PROTOCOL
                        }
                    ));
                } else {
                    assert!(reply.is_err());
                }
            }
        }
        assert_eq!(unsafe { GetPriorityClass(child.handle()) }, normal);
        assert!(child.0.try_wait().unwrap().is_none());
        // In this protocol the same request runs.
        assert!(matches!(server.call(idle()).unwrap(), Reply::Priority(_)));
        assert_eq!(
            unsafe { GetPriorityClass(child.handle()) },
            IDLE_PRIORITY_CLASS.0
        );
    }

    /// Deleting a service goes through the pipe and says why it could not:
    /// one not there, or Argus's own service, refused before anything runs.
    #[test]
    fn routes_service_deletion_with_its_reason() {
        let server = TestServer::new(security::current_sid().unwrap());
        assert!(matches!(
            server
                .call(Operation::DeleteService {
                    name: format!("ArgusMissing{}", std::process::id())
                })
                .unwrap(),
            Reply::Error(argus_core::actions::ActionError::NotFound)
        ));
        assert!(matches!(
            server
                .call(Operation::DeleteService {
                    name: crate::SERVICE_NAME.into()
                })
                .unwrap(),
            Reply::Error(argus_core::actions::ActionError::Refused)
        ));
    }

    #[test]
    fn routes_process_operations_and_rejects_stale_creation_time() {
        use windows::Win32::System::Threading::{GetPriorityClass, IDLE_PRIORITY_CLASS};
        let server = TestServer::new(security::current_sid().unwrap());
        let mut child = Child::spawn();
        let handle = child.handle();
        let time = child.created();
        let pid = child.0.id();
        assert!(matches!(
            server
                .call(Operation::Terminate {
                    pid,
                    create_time: ProcessBirthMs::from_raw(time.raw() + 1)
                })
                .unwrap(),
            Reply::Error(argus_core::actions::ActionError::NotFound)
        ));
        assert!(child.0.try_wait().unwrap().is_none());
        assert!(matches!(
            server
                .call(Operation::Priority {
                    pid,
                    create_time: time,
                    priority: argus_core::actions::Priority::Idle
                })
                .unwrap(),
            Reply::Priority(_)
        ));
        assert_eq!(unsafe { GetPriorityClass(handle) }, IDLE_PRIORITY_CLASS.0);
        assert!(matches!(
            server
                .call(Operation::ApplyRule {
                    pid,
                    create_time: ProcessBirthMs::from_raw(time.raw() + 1),
                    priority: Some(argus_core::actions::Priority::AboveNormal),
                    efficiency: Some(true),
                    io_priority: None,
                    memory_priority: None,
                    cores: None
                })
                .unwrap(),
            Reply::Error(argus_core::actions::ActionError::NotFound)
        ));
        assert_eq!(unsafe { GetPriorityClass(handle) }, IDLE_PRIORITY_CLASS.0);
        assert!(matches!(
            server
                .call(Operation::ApplyRule {
                    pid,
                    create_time: time,
                    priority: Some(argus_core::actions::Priority::AboveNormal),
                    efficiency: Some(true),
                    io_priority: Some(argus_core::actions::IoPriority::Low),
                    memory_priority: None,
                    cores: None
                })
                .unwrap(),
            Reply::Done
        ));
        let first = argus_core::actions::Processors::of_group(0, 1);
        let Reply::Cores(limits) = server
            .call(Operation::ApplyRule {
                pid,
                create_time: time,
                priority: None,
                efficiency: None,
                io_priority: None,
                memory_priority: Some(argus_core::actions::MemoryPriority::Low),
                cores: Some(argus_core::actions::CoreChange {
                    sets: Some(first.clone()),
                    affinity: None,
                }),
            })
            .unwrap()
        else {
            panic!("a rule that sets the cores tells them");
        };
        assert_eq!(limits.sets, first);
        assert_eq!(
            unsafe { GetPriorityClass(handle) },
            windows::Win32::System::Threading::ABOVE_NORMAL_PRIORITY_CLASS.0
        );
        assert!(matches!(
            server
                .call(Operation::Terminate {
                    pid,
                    create_time: time
                })
                .unwrap(),
            Reply::Done
        ));
        assert!(!child.0.wait().unwrap().success());
    }

    #[test]
    fn local_pipe_authentication_protocol_and_stop() {
        let name = format!(r"\\.\pipe\Argus.Test.{}", std::process::id());
        let stop = Arc::new(event().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = {
            let name = name.clone();
            let stop = stop.clone();
            std::thread::spawn(move || {
                let owner = security::current_sid().unwrap();
                // The test server runs as this account, not LocalSystem. It
                // needs server-instance access; production grants that only
                // to System and elevated administrators.
                let descriptor =
                    security::Descriptor::new(&format!("D:P(A;;GA;;;{owner})")).unwrap();
                serve_with_descriptor(
                    &name,
                    owner,
                    stop,
                    &descriptor,
                    Arc::new(Context::testing()),
                    || tx.send(()).unwrap(),
                )
            })
        };
        rx.recv_timeout(PATIENCE).unwrap();
        assert!(matches!(
            request(&name, std::process::id(), Operation::Ping).unwrap(),
            Reply::Pong {
                protocol: crate::PROTOCOL,
                ..
            }
        ));
        assert!(request(&name, 4, Operation::Ping).is_err());
        assert!(matches!(
            request(
                &name,
                std::process::id(),
                Operation::Terminate {
                    pid: 5,
                    create_time: ProcessBirthMs::KERNEL_BOOT
                }
            )
            .unwrap(),
            Reply::Error(_)
        ));
        unsafe {
            SetEvent(stop.0).unwrap();
        }
        thread.join().unwrap().unwrap();
    }

    #[test]
    #[ignore = "local broker resource soak; run alone with --test-threads=1"]
    fn resource_soak_requests_disconnects_and_shutdown() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        let handles = || unsafe {
            let mut value = 0;
            GetProcessHandleCount(GetCurrentProcess(), &mut value).unwrap();
            value
        };
        let before = handles();
        println!("broker cold handles={before}");
        let mut settled = None;
        for cycle in 0..6 {
            {
                let server = TestServer::new(security::current_sid().unwrap());
                for _ in 0..50 {
                    assert!(matches!(
                        server.call(Operation::Ping),
                        Ok(Reply::Pong { .. })
                    ));
                }
                let baseline = handles();
                for batch in 0..8 {
                    for _ in 0..500 {
                        drop(server.connect());
                        assert!(matches!(
                            server.call(Operation::Ping),
                            Ok(Reply::Pong { .. })
                        ));
                    }
                    let current = handles();
                    println!(
                        "broker batch={} handles={} baseline={}",
                        batch + 1,
                        current,
                        baseline
                    );
                    assert!(current <= baseline + CLIENTS as u32 * 4);
                }
            }
            let after = handles();
            println!("broker shutdown handles={after} initial={before}");
            println!("broker lifecycle={cycle}");
            if let Some(settled) = settled {
                assert!(after <= settled + 2);
            } else {
                settled = Some(after);
            }
        }
    }

    #[test]
    #[ignore = "read-only load of the already-running authorized broker"]
    fn resource_soak_running_service_reads() {
        use windows::Win32::System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{GetProcessHandleCount, PROCESS_QUERY_LIMITED_INFORMATION},
        };
        let pid = crate::install::running_pid()
            .unwrap()
            .expect("existing authorized service required");
        let process =
            Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.unwrap());
        let counts = || unsafe {
            let mut handles = 0;
            GetProcessHandleCount(process.0, &mut handles).unwrap();
            let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
            GetProcessMemoryInfo(
                process.0,
                (&mut memory as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            )
            .unwrap();
            (handles, memory.PrivateUsage)
        };
        let mut sensor_states = std::collections::BTreeMap::<String, u32>::new();
        let mut available_network = 0;
        let mut available_disk = 0;
        let mut request_errors = std::collections::BTreeMap::<u32, u32>::new();
        let mut latencies = std::collections::BTreeMap::<String, Vec<u128>>::new();
        let mut no_data_ms = Vec::new();
        let mut settled = None;
        for (name, operation) in [
            ("ping", Operation::Ping),
            ("network", Operation::NetworkSnapshot),
            ("sensors", Operation::SensorSnapshot {}),
            ("disk", Operation::DiskSnapshot {}),
        ] {
            let started = Instant::now();
            let reply =
                request_with_timeout(crate::PIPE_NAME, pid, operation, Duration::from_secs(2));
            println!(
                "{}",
                serde_json::json!({"probe":name,"ms":started.elapsed().as_millis(),"error":reply.as_ref().err(),"ok":reply.is_ok()})
            );
        }
        for batch in 0..8 {
            for _ in 0..200 {
                for operation in [
                    Operation::NetworkSnapshot,
                    Operation::SensorSnapshot {},
                    Operation::DiskSnapshot {},
                ] {
                    let kind = match operation {
                        Operation::NetworkSnapshot => "network",
                        Operation::SensorSnapshot {} => "sensors",
                        _ => "disk",
                    };
                    let started = Instant::now();
                    let reply = match request_with_timeout(
                        crate::PIPE_NAME,
                        pid,
                        operation,
                        Duration::from_secs(2),
                    ) {
                        Ok(reply) => reply,
                        Err(code) => {
                            println!(
                                "{}",
                                serde_json::json!({"request":kind,"elapsedMs":started.elapsed().as_millis(),"error":code})
                            );
                            *request_errors.entry(code).or_default() += 1;
                            assert!(
                                request_errors.values().sum::<u32>() <= 8,
                                "broker read failures: {request_errors:?}"
                            );
                            continue;
                        }
                    };
                    let elapsed = started.elapsed().as_millis();
                    latencies.entry(kind.into()).or_default().push(elapsed);
                    match reply {
                        Reply::Network(frame) => available_network += u32::from(frame.is_some()),
                        Reply::Sensors(frame) => {
                            if frame.state == argus_core::hardware::SensorState::NoData {
                                no_data_ms.push(elapsed);
                            }
                            *sensor_states
                                .entry(format!("{:?}", frame.state))
                                .or_default() += 1
                        }
                        Reply::Disk(frame) => available_disk += u32::from(frame.is_some()),
                        Reply::DiskFailed(_) => {}
                        _ => panic!("unexpected read-only broker reply"),
                    }
                }
            }
            let current = counts();
            println!(
                "{}",
                serde_json::json!({"batch":batch+1,"pid":pid,"handles":current.0,"privateBytes":current.1,"networkReplies":available_network,"diskReplies":available_disk,"sensorStates":sensor_states,"requestErrors":request_errors})
            );
            if let Some((handles, bytes)) = settled {
                assert!(current.0 <= handles + CLIENTS as u32 * 4);
                assert!(current.1 <= bytes + 8 * 1024 * 1024);
            } else {
                settled = Some(current);
            }
        }
        for (kind, mut values) in latencies {
            values.sort_unstable();
            println!(
                "{}",
                serde_json::json!({"latency":kind,"count":values.len(),"medianMs":values[values.len()/2],"p95Ms":values[values.len()*95/100],"maxMs":values.last()})
            );
        }
        println!("{}", serde_json::json!({"sensorNoDataMs":no_data_ms}));
    }

    #[test]
    fn memory_snapshot_roundtrip_is_coalesced_across_clients() {
        use argus_core::hardware::{MemorySensors, MemoryTemperature, MemoryTiming, SensorState};
        let reads = Arc::new(AtomicU32::new(0));
        let count = reads.clone();
        let sensors = crate::sensors::SensorMonitor::with_memory_reader(move || {
            count.fetch_add(1, Ordering::Relaxed);
            MemorySensors {
                timings: vec![MemoryTiming {
                    controller: 1,
                    cl: 40,
                    rcd: 38,
                    rp: 38,
                    ras: 76,
                    ..Default::default()
                }],
                temperatures: vec![MemoryTemperature {
                    address: 0x52,
                    celsius: 45.75,
                }],
                timing_state: SensorState::Ready,
                temperature_state: SensorState::Ready,
            }
        });
        let server = TestServer::with_context(
            security::current_sid().unwrap(),
            Context::with_readers(
                crate::network::NetworkMonitor::disabled(),
                sensors,
                crate::disk::DiskMonitor::disabled(),
            ),
        );
        for _ in 0..3 {
            let Reply::Memory(Some(frame)) = server.call(Operation::MemorySnapshot {}).unwrap()
            else {
                panic!("missing memory snapshot")
            };
            assert_eq!(frame.timings[0].cl, 40);
            assert_eq!(frame.temperatures[0].celsius, 45.75);
        }
        assert_eq!(reads.load(Ordering::Relaxed), 1);
    }

    #[test]
    #[ignore = "runs the memory sensor worker on a disposable Windows machine without PawnIO"]
    fn memory_snapshot_without_driver() {
        assert!(crate::driver::device_version().is_none());
        let server = TestServer::with_context(
            security::current_sid().unwrap(),
            Context::with_readers(
                crate::network::NetworkMonitor::disabled(),
                crate::sensors::SensorMonitor::spawn(),
                crate::disk::DiskMonitor::disabled(),
            ),
        );
        let Reply::Memory(Some(frame)) = server.call(Operation::MemorySnapshot {}).unwrap() else {
            panic!("no reply")
        };
        assert!(frame.timings.is_empty() && frame.temperatures.is_empty());
        assert_ne!(frame.timing_state, argus_core::hardware::SensorState::Ready);
        assert_ne!(
            frame.temperature_state,
            argus_core::hardware::SensorState::Ready
        );
    }

    #[test]
    fn slow_native_reads_leave_the_pipe_responsive_and_keep_recent_snapshots() {
        use argus_core::{
            disk_process::DiskSnapshot,
            hardware::{CpuSensors, SensorState},
        };
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        fn resources() -> (u32, usize) {
            use windows::Win32::System::{
                ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
                Threading::{GetCurrentProcess, GetProcessHandleCount},
            };
            unsafe {
                let mut handles = 0;
                let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
                GetProcessHandleCount(GetCurrentProcess(), &mut handles).unwrap();
                GetProcessMemoryInfo(
                    GetCurrentProcess(),
                    (&mut memory as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                    std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                )
                .unwrap();
                (handles, memory.PrivateUsage)
            }
        }
        // The long run measures latency and resources with reads as long as a
        // stalling driver's. An ordinary run goes by order instead: its slow
        // reads last until the test ends them, so whatever is answered
        // meanwhile was answered without them.
        let soak = std::env::var("ARGUS_SERVICE_SOAK_SECONDS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|s| (5..=300).contains(s))
            .map(Duration::from_secs);
        let slow = Arc::new(AtomicBool::new(false));
        // How many slow reads each reader has begun, and how many of any kind
        // it has finished.
        let counters = || Arc::new([const { AtomicUsize::new(0) }; 3]);
        let (stalled, reads) = (counters(), counters());
        let stall = |reader: usize, time: Duration| {
            let (slow, stalled) = (slow.clone(), stalled.clone());
            move || {
                if !slow.load(Ordering::SeqCst) {
                    return;
                }
                stalled[reader].fetch_add(1, Ordering::SeqCst);
                if soak.is_some() {
                    std::thread::sleep(time);
                    return;
                }
                let until = Instant::now() + PATIENCE;
                while slow.load(Ordering::SeqCst) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        };
        let network = {
            let reads = reads.clone();
            let stall = stall(0, Duration::from_millis(1200));
            crate::network::NetworkMonitor::with_reader(move || {
                stall();
                let serial = reads[0].fetch_add(1, Ordering::Relaxed) as u64;
                Some(crate::NetworkFrame {
                    epoch: "isolated-test".into(),
                    elapsed_us: serial * 1_200_000,
                    counters: (0..512)
                        .map(|pid| (pid + 42, 1, 0, serial * 100, serial * 200))
                        .collect(),
                    loopback: vec![(0, 0); 512],
                })
            })
        };
        let sensors = {
            let reads = reads.clone();
            let stall = stall(1, Duration::from_millis(1100));
            crate::sensors::SensorMonitor::with_reader(move || {
                stall();
                reads[1].fetch_add(1, Ordering::Relaxed);
                CpuSensors {
                    state: SensorState::Ready,
                    package_celsius: Some(62.0),
                    cores: (0..32)
                        .map(|core| argus_core::hardware::CpuCoreSensors {
                            core,
                            celsius: Some(62.0),
                            clock_mhz: Some(4200.0),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                }
            })
        };
        let disk = {
            let reads = reads.clone();
            let stall = stall(2, Duration::from_millis(900));
            crate::disk::DiskMonitor::with_reader(move || {
                stall();
                let serial = reads[2].fetch_add(1, Ordering::Relaxed) as u64;
                Ok(DiskSnapshot {
                    sampled_at_ms: serial * 900,
                    counters: (0..512)
                        .map(|pid| {
                            (
                                pid + 42,
                                argus_core::ProcessBirthMs::from_raw(1),
                                serial * 100,
                                serial * 200,
                            )
                        })
                        .collect(),
                    operations: vec![(serial, serial); 512],
                })
            })
        };
        let server = TestServer::with_context(
            security::current_sid().unwrap(),
            Context::with_readers(network, sensors, disk),
        );
        let name = &server.name;
        // Asks each reader once and checks that a recent frame came back.
        let warm = |reply: Reply| match reply {
            Reply::Network(Some(_)) | Reply::Disk(Some(_)) => {}
            Reply::Sensors(frame) => assert_eq!(frame.state, SensorState::Ready),
            _ => panic!("recent snapshot lost during a bounded slow read"),
        };
        let operation = |reader| match reader {
            0 => Operation::NetworkSnapshot,
            1 => Operation::SensorSnapshot {},
            _ => Operation::DiskSnapshot {},
        };
        for reader in 0..3 {
            warm(answer(name, operation(reader)));
        }
        slow.store(true, Ordering::SeqCst);
        // Ask on until every reader is in a slow read.
        let deadline = Instant::now() + PATIENCE;
        for reader in 0..3 {
            while stalled[reader].load(Ordering::SeqCst) == 0 {
                assert!(Instant::now() < deadline);
                warm(answer(name, operation(reader)));
            }
        }
        let counts = || reads.each_ref().map(|count| count.load(Ordering::SeqCst));
        let before = counts();
        const REQUESTS: usize = 30;
        let ask = |operation| match soak {
            Some(_) => request_with_timeout(
                name,
                std::process::id(),
                operation,
                Duration::from_millis(500),
            )
            .unwrap(),
            None => answer(name, operation),
        };
        let began = Instant::now();
        let more = |sent: usize| match soak {
            Some(time) => began.elapsed() < time,
            None => sent < REQUESTS,
        };
        let mut checkpoints = Vec::new();
        let mut next_checkpoint = began + Duration::from_secs(5);
        let samples = std::thread::scope(|scope| {
            let clients: Vec<_> = (0..6)
                .map(|client| {
                    scope.spawn(move || {
                        let mut elapsed = Vec::new();
                        let mut count = 0usize;
                        let mut max_us = 0u128;
                        while more(count) {
                            let started = Instant::now();
                            let reply = ask(operation(client % 3));
                            let micros = started.elapsed().as_micros();
                            count += 1;
                            max_us = max_us.max(micros);
                            if elapsed.len() < 4096 {
                                elapsed.push(micros);
                            }
                            warm(reply);
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        (count, max_us, elapsed)
                    })
                })
                .collect();
            let mut pings = 0;
            while more(pings) {
                assert!(matches!(ask(Operation::Ping), Reply::Pong { .. }));
                pings += 1;
                std::thread::sleep(Duration::from_millis(10));
                if Instant::now() >= next_checkpoint {
                    let (handles, private) = resources();
                    println!(
                        "{}",
                        serde_json::json!({"atMs":began.elapsed().as_millis(),"handles":handles,"privateBytes":private})
                    );
                    checkpoints.push((handles, private));
                    next_checkpoint += Duration::from_secs(5);
                }
            }
            clients
                .into_iter()
                .map(|client| client.join().unwrap())
                .collect::<Vec<_>>()
        });
        if soak.is_none() {
            assert_eq!(counts(), before, "the slow reads were still under way");
            slow.store(false, Ordering::SeqCst);
            // The reads end now, and their readers go on.
            let deadline = Instant::now() + PATIENCE;
            while counts()
                .iter()
                .zip(&before)
                .any(|(now, before)| now <= before)
            {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            return;
        }
        let requests: usize = samples.iter().map(|sample| sample.0).sum();
        let max_us = samples.iter().map(|sample| sample.1).max().unwrap();
        let mut samples = samples
            .into_iter()
            .flat_map(|sample| sample.2)
            .collect::<Vec<_>>();
        samples.sort_unstable();
        println!(
            "{}",
            serde_json::json!({"requests":requests,"latencySamples":samples.len(),"p95Us":samples[samples.len()*95/100],"maxUs":max_us,"readsBefore":before,"readsAfter":counts()})
        );
        for (now, before) in counts().into_iter().zip(before) {
            assert!(now > before);
        }
        assert!(samples.len() > 100);
        if let (Some(first), Some(last)) = (checkpoints.first(), checkpoints.last()) {
            assert!(last.0 <= first.0 + 32, "handle growth during cached reads");
            assert!(
                last.1 <= first.1 + 8 * 1024 * 1024,
                "commit growth during cached reads"
            );
        }
    }

    #[test]
    fn cold_readers_coalesce_waiters_and_keep_ping_available() {
        use argus_core::{
            disk_process::DiskSnapshot,
            hardware::{CpuSensors, SensorState},
        };
        use std::sync::atomic::AtomicBool;
        let released = Arc::new(AtomicBool::new(false));
        let (entered, started) = std::sync::mpsc::channel();
        let blocked = || {
            let released = released.clone();
            let entered = entered.clone();
            move || {
                let _ = entered.send(());
                let until = Instant::now() + PATIENCE;
                while !released.load(Ordering::Relaxed) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        };
        let wait_network = blocked();
        let wait_sensor = blocked();
        let wait_disk = blocked();
        let server = TestServer::with_context(
            security::current_sid().unwrap(),
            Context::with_readers(
                crate::network::NetworkMonitor::with_reader(move || {
                    wait_network();
                    Some(crate::NetworkFrame {
                        epoch: "cold-test".into(),
                        elapsed_us: 1,
                        counters: vec![],
                        loopback: vec![],
                    })
                }),
                crate::sensors::SensorMonitor::with_reader(move || {
                    wait_sensor();
                    CpuSensors {
                        state: SensorState::Ready,
                        ..Default::default()
                    }
                }),
                crate::disk::DiskMonitor::with_reader(move || {
                    wait_disk();
                    Ok(DiskSnapshot {
                        sampled_at_ms: 1,
                        ..Default::default()
                    })
                }),
            ),
        );
        let name = &server.name;
        std::thread::scope(|scope| {
            let waiting: Vec<_> = [
                Operation::NetworkSnapshot,
                Operation::SensorSnapshot {},
                Operation::DiskSnapshot {},
            ]
            .into_iter()
            .map(|op| {
                scope.spawn(move || request_with_timeout(name, std::process::id(), op, PATIENCE))
            })
            .collect();
            for _ in 0..3 {
                started.recv_timeout(PATIENCE).unwrap();
            }
            // All three reads go on until released below, so none of these
            // requests waited for them.
            for _ in 0..20 {
                assert!(matches!(
                    answer(name, Operation::NetworkSnapshot),
                    Reply::Network(None)
                ));
                assert!(matches!(answer(name, Operation::Ping), Reply::Pong { .. }));
            }
            released.store(true, Ordering::Relaxed);
            for client in waiting {
                assert!(client.join().unwrap().is_ok());
            }
        });
    }
}
