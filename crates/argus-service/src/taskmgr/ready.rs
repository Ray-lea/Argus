pub(crate) mod foreground;
mod resident;

use super::{errors::TaskmgrError, launch, state::Result};
use crate::{
    security,
    util::{Handle, wide},
};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, WAIT_FAILED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::*;
use windows::core::{PCWSTR, PWSTR};

pub const ARG: &str = "--argus-taskmgr-entry";
static PENDING: Mutex<Vec<Request>> = Mutex::new(Vec::new());

/// Early startup has no application logger yet. Keep failures beside the launcher's
/// diagnostic log, with no executable path, user name or activation payload.
pub fn handover_failed(
    operation: &'static str,
    hresult: i32,
    sender: Option<u32>,
    receiver: Option<u32>,
    waited_ms: u64,
) {
    let level = |rid: Option<u32>| {
        rid.map(|n| format!("{n:#x}"))
            .unwrap_or_else(|| "unknown".into())
    };
    super::log_fixed(
        "single-instance handover failed",
        &format!(
            "api={operation}; hresult={:#010x}; sender_integrity={}; receiver_integrity={}; waited_ms={waited_ms}",
            hresult as u32,
            level(sender),
            level(receiver)
        ),
    );
}

fn checked<T>(operation: &'static str, result: Result<T>) -> Result<T> {
    result.inspect_err(|error| {
        #[cfg(test)]
        eprintln!("{operation}: {}", error.diagnostic());
        super::log_line(operation, error)
    })
}

#[derive(Clone)]
struct Request {
    id: String,
    pid: u32,
    created: u64,
    probe: bool,
    initial: bool,
}
fn event_name(id: &str, suffix: &str) -> Vec<u16> {
    wide(&format!("Local\\Argus.Taskmgr.{id}.{suffix}"))
}
fn valid_id(id: &str) -> bool {
    id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Show,
    Probe,
    Invalid,
}

fn parse(args: &[String], initial: bool) -> Option<Request> {
    let at = args.iter().position(|s| s == ARG)?;
    if let [id, pid, created, mode] = &args[at + 1..]
        && valid_id(id)
        && let (Ok(pid), Ok(created)) = (pid.parse::<u32>(), created.parse::<u64>())
        && pid != 0
        && created != 0
        && matches!(mode.as_str(), "show" | "probe")
    {
        return Some(Request {
            id: id.clone(),
            pid,
            created,
            probe: mode == "probe",
            initial,
        });
    }
    None
}

/// A malformed entry still suppresses the ordinary show path.
fn enqueue(args: &[String], initial: bool) -> Option<Entry> {
    let Some(request) = parse(args, initial) else {
        return args.iter().any(|s| s == ARG).then_some(Entry::Invalid);
    };
    let mode = if request.probe {
        Entry::Probe
    } else {
        Entry::Show
    };
    let mut pending = PENDING.lock().unwrap();
    if pending.len() < 8 {
        pending.push(request);
    }
    Some(mode)
}

pub fn queue_start(args: &[String]) -> Option<Entry> {
    enqueue(args, true)
}

pub fn queue(args: &[String]) -> bool {
    enqueue(args, false).is_some()
}

/// A forwarded request can already be queued while its UI notification
/// is still waiting behind the result of an earlier handshake.
pub fn has_pending() -> bool {
    !PENDING.lock().unwrap().is_empty()
}

pub struct Completion {
    show: bool,
    initial_probe: bool,
    parent: Handle,
    done: Handle,
}
impl Completion {
    pub fn should_show(&self) -> bool {
        self.show && unsafe { WaitForSingleObject(self.parent.0, 0) } != WAIT_OBJECT_0
    }
    pub fn initial_probe(&self) -> bool {
        self.initial_probe
    }
    pub fn acknowledge(self) -> bool {
        checked("interface handshake: SetEvent done", unsafe {
            SetEvent(self.done.0).map_err(TaskmgrError::win)
        })
        .is_ok()
    }
}

#[derive(Clone, Copy)]
pub enum Progress {
    Ready,
    Commit,
}

/// Called by the UI once it is ready, and on each explicit activation
/// request. An expired parent cannot make a late UI steal focus.
pub fn complete(progress: fn(Progress)) -> Vec<Completion> {
    let requests = std::mem::take(&mut *PENDING.lock().unwrap());
    requests
        .into_iter()
        .filter_map(|r| complete_one(r, progress).ok())
        .collect()
}

fn complete_one(request: Request, progress: fn(Progress)) -> Result<Completion> {
    let expected = checked(
        "interface handshake: launcher directory",
        crate::layout::root().map_err(|code| TaskmgrError::service_code(code, None)),
    )?
    .join(super::LAUNCHER);
    complete_with(request, &expected, progress)
}

fn complete_with(
    request: Request,
    expected: &std::path::Path,
    progress: fn(Progress),
) -> Result<Completion> {
    let parent = Handle(checked(
        "interface handshake: OpenProcess",
        unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                request.pid,
            )
        }
        .map_err(TaskmgrError::win),
    )?);
    if checked(
        "interface handshake: GetProcessTimes",
        launch::identity(parent.0),
    )? != request.created
    {
        super::log_fixed(
            "interface handshake rejected",
            "reason=parent identity mismatch",
        );
        return Err(TaskmgrError::Text {
            message: "expired request".into(),
        });
    }
    let mut image = [0u16; 32768];
    let mut len = image.len() as u32;
    checked(
        "interface handshake: QueryFullProcessImageNameW",
        unsafe {
            QueryFullProcessImageNameW(
                parent.0,
                PROCESS_NAME_WIN32,
                PWSTR(image.as_mut_ptr()),
                &mut len,
            )
        }
        .map_err(TaskmgrError::win),
    )?;
    if !String::from_utf16_lossy(&image[..len as usize])
        .eq_ignore_ascii_case(&expected.to_string_lossy())
    {
        super::log_fixed(
            "interface handshake rejected",
            "reason=unexpected launcher image",
        );
        return Err(TaskmgrError::Text {
            message: "unexpected launcher".into(),
        });
    }
    let open = |suffix, operation| -> Result<Handle> {
        Ok(Handle(checked(
            operation,
            unsafe {
                OpenEventW(
                    EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE,
                    false,
                    PCWSTR(event_name(&request.id, suffix).as_ptr()),
                )
            }
            .map_err(TaskmgrError::win),
        )?))
    };
    let ready = open("ready", "interface handshake: OpenEventW ready")?;
    let commit = open("commit", "interface handshake: OpenEventW commit")?;
    let done = open("done", "interface handshake: OpenEventW done")?;
    // Hold the connection through commit. Older launchers have only the events.
    let _foreground = (!request.probe)
        .then(|| foreground::connect(&request.id))
        .flatten();
    exchange(&request, parent, &ready, &commit, done, progress)
}

fn exchange(
    request: &Request,
    parent: Handle,
    ready: &Handle,
    commit: &Handle,
    done: Handle,
    mut progress: impl FnMut(Progress),
) -> Result<Completion> {
    checked(
        "interface handshake: SetEvent ready",
        unsafe { SetEvent(ready.0) }.map_err(TaskmgrError::win),
    )?;
    if request.initial {
        progress(Progress::Ready);
    }
    if !launch::wait(commit.0, parent.0, Duration::from_secs(2)) {
        super::log_fixed(
            "interface handshake rejected",
            &format!(
                "reason=commit not received; parent_exited={}",
                unsafe { WaitForSingleObject(parent.0, 0) } == WAIT_OBJECT_0
            ),
        );
        return Err(TaskmgrError::Text {
            message: "expired request".into(),
        });
    }
    if request.initial {
        progress(Progress::Commit);
    }
    Ok(Completion {
        show: !request.probe,
        initial_probe: request.initial && request.probe,
        parent,
        done,
    })
}

#[derive(Debug, PartialEq, Eq)]
enum ReadyWait {
    Ready,
    TimedOut,
    ChildExited(u32),
}

fn wait_for_ready(
    ready: HANDLE,
    child: HANDLE,
    direct: Duration,
    handover: Duration,
) -> windows::core::Result<ReadyWait> {
    let started = Instant::now();
    let mut forwarded = false;
    loop {
        match unsafe { WaitForSingleObject(ready, 25) } {
            WAIT_OBJECT_0 => return Ok(ReadyWait::Ready),
            WAIT_FAILED => return Err(windows::core::Error::from_thread()),
            _ => {}
        }
        if !forwarded && unsafe { WaitForSingleObject(child, 0) } == WAIT_OBJECT_0 {
            let mut code = 0;
            unsafe { GetExitCodeProcess(child, &mut code) }?;
            // Zero is a successful handover, not proof that the UI is ready.
            if code != 0 {
                return Ok(ReadyWait::ChildExited(code));
            }
            forwarded = true;
        }
        if started.elapsed() >= if forwarded { handover } else { direct } {
            return Ok(ReadyWait::TimedOut);
        }
    }
}

fn slow_activation(ready: Duration, done: Duration, probe: bool) -> Option<String> {
    (done > Duration::from_secs(2)).then(|| {
        format!(
            "ready_ms={}; done_ms={}; probe={probe}",
            ready.as_millis(),
            done.as_millis()
        )
    })
}

pub(super) enum Activation<'a> {
    Probe,
    Show {
        identifier: &'a str,
        admin_enabled: fn(&str) -> bool,
    },
}

pub(super) fn activate(image: &std::path::Path, owner: &str, mode: Activation<'_>) -> Result<()> {
    let probe = matches!(mode, Activation::Probe);
    let started = Instant::now();
    let mut phase = "verify account";
    let mut child = None;
    let result = (|| -> Result<()> {
        let install_dir = crate::layout::root().ok();
        let map_code = |code| TaskmgrError::service_code(code, install_dir.as_deref());
        if security::current_sid().map_err(map_code)? != owner {
            return Err(TaskmgrError::WrongAccount);
        }
        let id = super::id()?;
        let sd = security::pipe_descriptor(owner).map_err(map_code)?;
        let event = |suffix| -> Result<Handle> {
            Ok(Handle(unsafe {
                CreateEventW(
                    Some(&sd.attributes()),
                    true,
                    false,
                    PCWSTR(event_name(&id, suffix).as_ptr()),
                )
            }?))
        };
        phase = "CreateEventW ready";
        let ready = event("ready")?;
        phase = "CreateEventW commit";
        let commit = event("commit")?;
        phase = "CreateEventW done";
        let done = event("done")?;
        let foreground = (!probe).then(|| foreground::listen(&id, &sd)).flatten();
        let parent = unsafe { GetCurrentProcess() };
        let args = [
            ARG.into(),
            id,
            std::process::id().to_string(),
            launch::identity(parent)?.to_string(),
            if probe { "probe" } else { "show" }.into(),
        ];
        phase = "contact resident interface";
        let full = Duration::from_secs(10);
        if let Some(process) = resident::forward(mode, owner, &args)? {
            // A WM_COPYDATA reply only acknowledges delivery. The resident
            // must authenticate us and finish the same handshake as a child.
            phase = "wait for resident ready";
            if !launch::wait(ready.0, process.0, full) {
                return Err(TaskmgrError::UiTimeout);
            }
        } else {
            phase = "create interface process";
            let process = child.insert(launch::standard_spawn(image, &args)?);
            phase = "wait for interface ready";
            let direct = if probe { full } else { Duration::from_secs(7) };
            match wait_for_ready(ready.0, process.0, direct, full)? {
                ReadyWait::Ready => {}
                ReadyWait::TimedOut => return Err(TaskmgrError::UiTimeout),
                ReadyWait::ChildExited(code) => {
                    return Err(TaskmgrError::UiExited { code });
                }
            }
        }
        let ready_at = started.elapsed();
        phase = "SetEvent commit";
        if let Some(pipe) = foreground.as_ref() {
            foreground::grant(pipe);
        }
        unsafe { SetEvent(commit.0) }?;
        phase = "wait for interface completion";
        if unsafe { WaitForSingleObject(done.0, 2000) } != WAIT_OBJECT_0 {
            return Err(TaskmgrError::UiNoResponse);
        }
        if let Some(fields) = slow_activation(ready_at, started.elapsed(), probe) {
            super::log_fixed("slow activation", &fields);
        }
        Ok(())
    })();
    if let Err(error) = &result {
        let child_state = child
            .as_ref()
            .map(|child| {
                let mut code = 0;
                match unsafe { GetExitCodeProcess(child.0, &mut code) } {
                    Ok(()) => format!(
                        "running={}, exit_code={code:#010x}",
                        unsafe { WaitForSingleObject(child.0, 0) } != WAIT_OBJECT_0
                    ),
                    Err(error) => format!("query failed {:#010x}", error.code().0 as u32),
                }
            })
            .unwrap_or_else(|| "not created".into());
        super::log_fixed(
            "interface activation failed",
            &format!(
                "stage={phase}; reason={}; probe={probe}; launcher_elevated={}; child=({child_state}); elapsed_ms={}",
                error.diagnostic(),
                argus_core::privilege::is_elevated(),
                started.elapsed().as_millis()
            ),
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::tests::PATIENCE;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;

    #[test]
    #[ignore = "subprocess fixture for interface_exit_is_distinct_from_readiness"]
    fn exit_fixture() {
        std::process::exit(
            std::env::var("ARGUS_READY_EXIT_CODE")
                .unwrap()
                .parse()
                .unwrap(),
        );
    }

    #[test]
    fn interface_exit_is_distinct_from_readiness() {
        for (code, signal, expected) in [
            (0, true, ReadyWait::Ready),
            (0, false, ReadyWait::TimedOut),
            (5, false, ReadyWait::ChildExited(5)),
        ] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "taskmgr::ready::tests::exit_fixture",
                    "--ignored",
                ])
                .env("ARGUS_READY_EXIT_CODE", code.to_string())
                .creation_flags(0x08000000)
                .spawn()
                .unwrap();
            child.wait().unwrap();
            let event = Handle(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.unwrap());
            // Only the case that waits in vain spends its time.
            let handover = if expected == ReadyWait::TimedOut {
                Duration::from_millis(150)
            } else {
                PATIENCE
            };
            let raw = event.0.0 as usize;
            let worker = signal.then(|| {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(50));
                    unsafe { SetEvent(HANDLE(raw as *mut _)) }.unwrap();
                })
            });
            let result = wait_for_ready(
                event.0,
                HANDLE(child.as_raw_handle()),
                Duration::ZERO,
                handover,
            );
            if let Some(worker) = worker {
                worker.join().unwrap();
            }
            assert_eq!(result.unwrap(), expected);
        }
    }
    #[test]
    fn unresponsive_direct_start_does_not_spend_the_handover_budget() {
        let event = Handle(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.unwrap());
        let start = Instant::now();
        let result = wait_for_ready(
            event.0,
            unsafe { GetCurrentProcess() },
            Duration::from_millis(50),
            PATIENCE,
        );
        assert_eq!(result.unwrap(), ReadyWait::TimedOut);
        assert!(start.elapsed() < PATIENCE);
    }
    #[test]
    fn slow_success_uses_the_same_clock_and_excludes_the_threshold() {
        let ready = Duration::from_millis(1700);
        assert!(slow_activation(ready, Duration::from_secs(2), false).is_none());
        for probe in [false, true] {
            let fields = slow_activation(ready, Duration::from_millis(2001), probe).unwrap();
            assert_eq!(
                fields,
                format!("ready_ms=1700; done_ms=2001; probe={probe}")
            );
        }
    }

    #[test]
    fn only_a_valid_starting_probe_can_own_the_self_test() {
        let mut args = [
            ARG.into(),
            super::super::id().unwrap(),
            "1".into(),
            "2".into(),
            "probe".into(),
        ];
        let own = parse(&args, true).unwrap();
        assert!(own.initial && own.probe);
        assert!(!parse(&args, false).unwrap().initial);
        args[4] = "show".into();
        assert!(!parse(&args, true).unwrap().probe);
        args[4] = "other".into();
        assert_eq!(queue_start(&args), Some(Entry::Invalid));
        assert_eq!(queue_start(&[]), None);
    }

    #[test]
    fn invalid_and_expired_requests_cannot_activate_a_window() {
        assert!(queue(&[ARG.into(), "bad".into()]));
        assert!(!queue(&["--hidden".into()]));
        assert!(complete(|_| unreachable!()).is_empty());
        assert!(!valid_id("../escaped"));
        let request = Request {
            id: super::super::id().unwrap(),
            pid: std::process::id(),
            created: 1,
            probe: true,
            initial: true,
        };
        assert!(
            complete_with(
                request,
                &std::env::current_exe().unwrap(),
                |_| unreachable!()
            )
            .is_err()
        );
    }

    #[test]
    #[ignore = "child fixture used by readiness_handshake_requires_commit"]
    fn ready_fixture() {
        let value = std::env::var("ARGUS_READY_FIXTURE").unwrap();
        let parts: Vec<_> = value.split('|').collect();
        let probe = parts[3] == "probe";
        let request = Request {
            id: parts[0].into(),
            pid: parts[1].parse().unwrap(),
            created: parts[2].parse().unwrap(),
            probe,
            initial: true,
        };
        let expected =
            std::path::PathBuf::from(std::env::var_os("ARGUS_READY_FIXTURE_LAUNCHER").unwrap());
        let completion = complete_with(request, &expected, |_| {}).unwrap();
        assert_eq!(completion.should_show(), !probe);
        assert_eq!(completion.initial_probe(), probe);
        assert!(completion.acknowledge());
    }

    #[test]
    fn progress_tracks_the_initial_request_and_done_requires_acknowledgement() {
        let event = || Handle(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.unwrap());
        for (initial, probe) in [(true, true), (true, false), (false, true), (false, false)] {
            let request = Request {
                id: super::super::id().unwrap(),
                pid: std::process::id(),
                created: 1,
                probe,
                initial,
            };
            let (ready, commit, done) = (event(), event(), event());
            let mut steps = Vec::new();
            unsafe { SetEvent(commit.0).unwrap() };
            let completion = exchange(&request, event(), &ready, &commit, done, |step| {
                assert_eq!(unsafe { WaitForSingleObject(ready.0, 0) }, WAIT_OBJECT_0);
                steps.push(step);
            })
            .unwrap();
            if initial {
                assert!(matches!(
                    steps.as_slice(),
                    [Progress::Ready, Progress::Commit]
                ));
            } else {
                assert!(steps.is_empty());
            }
            assert_eq!(completion.initial_probe(), initial && probe);
            assert_eq!(completion.should_show(), !probe);
            assert_ne!(
                unsafe { WaitForSingleObject(completion.done.0, 0) },
                WAIT_OBJECT_0
            );
            assert!(completion.acknowledge());
        }
    }

    #[test]
    fn readiness_handshake_requires_commit() {
        handshake("probe", true);
        handshake("show", true);
        // A launcher from before foreground handoff uses just the three events.
        handshake("show", false);
    }

    fn handshake(mode: &str, with_pipe: bool) {
        let id = super::super::id().unwrap();
        let sd = security::pipe_descriptor(&security::current_sid().unwrap()).unwrap();
        let create = |suffix| {
            Handle(
                unsafe {
                    CreateEventW(
                        Some(&sd.attributes()),
                        true,
                        false,
                        PCWSTR(event_name(&id, suffix).as_ptr()),
                    )
                }
                .unwrap(),
            )
        };
        let ready = create("ready");
        let commit = create("commit");
        let done = create("done");
        let foreground = with_pipe.then(|| foreground::listen(&id, &sd).unwrap());
        // A Cargo target directory may be a junction. Use the parent's reported
        // image name, not the child's launch spelling of the same executable.
        let mut image = [0u16; 32768];
        let mut image_len = image.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                GetCurrentProcess(),
                PROCESS_NAME_WIN32,
                PWSTR(image.as_mut_ptr()),
                &mut image_len,
            )
            .unwrap();
        }
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .env(
                "ARGUS_READY_FIXTURE_LAUNCHER",
                String::from_utf16_lossy(&image[..image_len as usize]),
            )
            .args([
                "--exact",
                "taskmgr::ready::tests::ready_fixture",
                "--ignored",
            ])
            .env(
                "ARGUS_READY_FIXTURE",
                format!(
                    "{id}|{}|{}|{mode}",
                    std::process::id(),
                    launch::identity(unsafe { GetCurrentProcess() }).unwrap()
                ),
            )
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        let patience = PATIENCE.as_millis() as u32;
        let arrived = unsafe { WaitForSingleObject(ready.0, patience) };
        let premature = unsafe { WaitForSingleObject(done.0, 0) };
        let recipient = foreground.as_ref().and_then(foreground::client);
        unsafe {
            SetEvent(commit.0).unwrap();
        }
        let completed = unsafe { WaitForSingleObject(done.0, patience) };
        if completed != WAIT_OBJECT_0 {
            let _ = child.kill();
        }
        let exit = child.wait().unwrap();
        assert_eq!(arrived, WAIT_OBJECT_0);
        assert_ne!(premature, WAIT_OBJECT_0);
        assert_eq!(completed, WAIT_OBJECT_0);
        assert!(exit.success());
        assert_eq!(
            recipient,
            (with_pipe && mode == "show").then_some(child.id())
        );
    }
}
