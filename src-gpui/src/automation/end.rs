//! Ending a process an AI client proposed, on Windows. On the instance's
//! side: which proposals reach the user, and the user's answer
//! (`argus_app::automation::ending::Proposals`). On the bridge's side: the
//! process itself, held from the proposal to its end, which the bridge
//! carries out with its own rights (`argus_core::ending`). The instance never
//! ends a process here, elevated or not, and neither side asks the
//! privileged service.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use argus_app::automation::answers::LAUNCHERS;
use argus_app::automation::ending::{
    Asker, EXPIRY, EndStatus, Proposal, Proposals, REASON_MAX, Shown, clean, denied_message,
    failed_message, watch,
};
use argus_app::automation::protocol::{EndCall, Query, Target};
use argus_app::automation::tools::EndRequest;
use argus_app::automation::{Refusal, Reply};
use argus_core::ending::{
    EndDenied, EndTarget, Expected, Requester, Spared, not_elevated, requester,
};
use argus_core::{BirthTime, ProcessBirthMs};
use argus_service::user_pipe;
use serde_json::{Value, json};
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

use super::Link;
use crate::native_runtime::{Host, HostEvent};

const ELEVATED: &str = "This AI client runs as administrator, or User Account Control is off. Argus ends no processes for it.";
const OFF: &str = "Ending processes for AI clients is turned off in Argus. The user can turn it on in Argus under Settings > AI access.";
/// How often the bridge asks for the user's answer.
const ASK_EVERY: Duration = Duration::from_millis(500);
/// How many results the bridge remembers.
const RESULTS: usize = 8;
/// Argus's own programs, besides the running one.
const PROGRAMS: &[&str] = &[
    "argus.exe",
    "argus-admin.exe",
    "argus-launcher.exe",
    "argus-service.exe",
];

static PROPOSALS: Mutex<Proposals> = Mutex::new(Proposals::new());

/// Takes one step, and logs what came of it.
fn step<R>(take: impl FnOnce(&mut Proposals, Instant) -> R) -> R {
    let mut proposals = PROPOSALS.lock().unwrap_or_else(|e| e.into_inner());
    let result = take(&mut proposals, Instant::now());
    for event in proposals.events() {
        log::info!("AI end: {}; id={}; pid={}", event.what, event.id, event.pid);
    }
    result
}

/// Withdraws what is open: AI access or ending processes was turned off.
pub fn cancel() {
    step(Proposals::cancel);
}

/// The latest proposal as it stands, and the time left to answer it.
pub fn proposal() -> Option<(Proposal, Duration)> {
    step(|proposals, now| {
        proposals
            .view(now)
            .map(|proposal| (proposal.clone(), proposal.left(now)))
    })
}

/// The proposal `id` as `proposal` tells the latest, also right after another
/// has followed it.
pub fn proposal_of(id: u64) -> Option<(Proposal, Duration)> {
    step(|proposals, now| {
        proposals
            .view_of(now, id)
            .map(|proposal| (proposal.clone(), proposal.left(now)))
    })
}

/// The user's answer to the proposal `id`.
pub fn answer(id: u64, accept: bool) {
    step(|proposals, now| proposals.answer(now, id, accept));
}

fn allowed(host: &Host) -> bool {
    let settings = host.settings().get();
    settings.ai_access && settings.ai_end_process
}

/// Answers a bridge's call. `bridge` is the process at the other end.
pub(super) fn respond(host: &Host, call: &EndCall, bridge: user_pipe::Client) -> Reply {
    let Some(started) = bridge
        .started
        .filter(|at| matches!(at.birth(), BirthTime::Verified(_)))
    else {
        return Reply::refused(
            Refusal::Unavailable,
            "Argus could not tell which program asks.",
        );
    };
    let asker = Asker {
        pid: bridge.pid,
        started,
    };
    match call {
        EndCall::Propose {
            target,
            path,
            reason,
        } => match propose(host, asker, *target, path, reason) {
            Ok(id) => {
                host.emit(HostEvent::EndProposed);
                Reply::Answer(json!({"id": id, "expiresInSeconds": EXPIRY.as_secs()}))
            }
            Err(message) => Reply::refused(Refusal::Denied, message),
        },
        EndCall::Collect { id, target } => {
            if !allowed(host) {
                cancel();
            }
            Reply::Answer(json!(step(|proposals, now| {
                proposals.collect(now, asker, *id, *target)
            })))
        }
        EndCall::Report {
            id,
            target,
            outcome,
        } => {
            step(|proposals, now| proposals.report(now, asker, *id, *target, outcome.clone()));
            Reply::Answer(json!({}))
        }
    }
}

/// Checks the proposal without taking the bridge's word for any of it, and
/// opens it for the user.
fn propose(
    host: &Host,
    asker: Asker,
    target: Target,
    path: &str,
    reason: &str,
) -> Result<u64, String> {
    if !allowed(host) {
        return Err(OFF.to_owned());
    }
    let expected = Expected {
        birth: ProcessBirthMs(target.started),
        path: path.to_owned(),
    };
    let spared = spared(asker.pid, asker.started);
    let found = EndTarget::open(target.pid, false).map_err(|e| failed_message(&e).to_owned())?;
    if let Err(denied) = found.check(Some(&expected), &spared) {
        argus_core::diagnostics::warn(
            "AI end denied",
            format!("cause={denied:?}; pid={}", target.pid),
        );
        return Err(denied_message(denied).to_owned());
    }
    let shown = shown(host, target, path, spared.client.as_ref(), reason);
    step(|proposals, now| proposals.propose(now, asker, target, shown))
        .map_err(|limit| limit.message())
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// What the window tells of the process and of the client. The client is the
/// very process the checks spare.
fn shown(
    host: &Host,
    target: Target,
    path: &str,
    client: Option<&Requester>,
    reason: &str,
) -> Shown {
    let snapshot = host
        .latest()
        .0
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let row = |pid: u32, birth: ProcessBirthMs| {
        snapshot
            .as_ref()?
            .processes
            .iter()
            .find(|p| p.pid == pid && p.create_time == birth)
    };
    let line = |text: &str| Some(clean(text, 100)).filter(|text| !text.is_empty());
    let process = row(target.pid, ProcessBirthMs(target.started));
    let signer = process
        .and_then(|p| p.signature.as_deref())
        .filter(|s| s.state.verified())
        .and_then(|s| s.signer.as_deref());
    let company = process.and_then(|p| p.company.as_deref());
    let client = client.and_then(|client| {
        row(client.pid, client.birth)
            .and_then(|p| p.description.as_deref())
            .and_then(line)
            .or_else(|| {
                let process = EndTarget::open(client.pid, false).ok()?;
                if process.birth() != Some(client.birth) {
                    return None;
                }
                line(file_name(&process.path()?))
            })
    });
    Shown {
        name: clean(file_name(path), 100),
        path: clean(path, 1024),
        publisher: signer.or(company).and_then(line),
        verified: signer.is_some(),
        client,
        reason: clean(reason, REASON_MAX),
    }
}

/// What is never ended for the bridge `bridge`, as things stand now.
fn spared(bridge: u32, started: ProcessBirthMs) -> Spared {
    let mut shell = 0;
    unsafe {
        let window = GetShellWindow();
        if !window.is_invalid() {
            GetWindowThreadProcessId(window, Some(&mut shell));
        }
    }
    let shell = (shell != 0).then_some(shell);
    Spared {
        argus: vec![std::process::id(), bridge],
        argus_image: is_argus,
        shell,
        client: requester(bridge, started, shell, LAUNCHERS),
    }
}

/// Whether a path is Argus's: the running program, whatever its name, or one
/// called as Argus's programs are, wherever it lies.
fn is_argus(path: &str) -> bool {
    let name = file_name(path);
    PROGRAMS.iter().any(|p| p.eq_ignore_ascii_case(name))
        || argus_service::taskmgr::is_interface_name(name)
        || std::env::current_exe().is_ok_and(|own| own.to_string_lossy().eq_ignore_ascii_case(path))
}

/// Opens the process a client asks for with the right to end it, being the
/// one the client was told of. The tools tell its start to the second.
fn hold(asked: &EndRequest, spared: &Spared) -> Result<(EndTarget, Expected), String> {
    let denied = |denied| denied_message(denied).to_owned();
    let process = EndTarget::open(asked.pid, true).map_err(|e| failed_message(&e).to_owned())?;
    let second = |ms: i64| ms.div_euclid(1000);
    if process
        .birth()
        .is_some_and(|birth| second(birth.0) != second(asked.started))
    {
        return Err(denied(EndDenied::Changed));
    }
    let expected = process.check(None, spared).map_err(denied)?;
    Ok((process, expected))
}

type Results = Mutex<VecDeque<(String, EndStatus)>>;

fn lock(results: &Results) -> MutexGuard<'_, VecDeque<(String, EndStatus)>> {
    results.lock().unwrap_or_else(|e| e.into_inner())
}

/// The bridge's requests to end processes, and what became of them.
#[derive(Default)]
pub(super) struct Requests {
    count: u32,
    results: Arc<Results>,
}

impl Requests {
    /// Proposes ending a process. Accepted, a thread of the bridge ends it
    /// through the handle opened here; the client closing the bridge ends
    /// that thread too, and then nothing happens.
    pub(super) fn request(&mut self, link: &Link, asked: &EndRequest) -> Result<Value, String> {
        if !not_elevated() {
            return Err(ELEVATED.to_owned());
        }
        let bridge = std::process::id();
        let born = EndTarget::open(bridge, false)
            .ok()
            .and_then(|own| own.birth())
            .ok_or("Argus could not check this MCP server's own process.")?;
        let (process, expected) = hold(asked, &spared(bridge, born))?;
        let target = Target {
            pid: asked.pid,
            started: expected.birth.0,
        };
        let since = Instant::now();
        let answer = link.ask(&Query::End(EndCall::Propose {
            target,
            path: expected.path.clone(),
            reason: asked.reason.clone(),
        }))?;
        let id = answer["id"]
            .as_u64()
            .ok_or("Argus answered in a form this program cannot read. Restart Argus.")?;
        self.count += 1;
        let request = format!("end-{}", self.count);
        {
            let mut results = lock(&self.results);
            results.push_front((request.clone(), EndStatus::WaitingForUser));
            results.truncate(RESULTS);
        }
        let (link, results, named) = (link.clone(), self.results.clone(), request.clone());
        // All of it again once accepted, on the same handle.
        let end = move || process.end(&expected, &spared(bridge, born));
        std::thread::Builder::new()
            .name("argus-ai-end".into())
            .spawn(move || {
                watch(
                    id,
                    target,
                    &mut |call| link.ask(&Query::End(call)),
                    &|| std::thread::sleep(ASK_EVERY),
                    &|| since.elapsed(),
                    end,
                    &|status| {
                        let mut results = lock(&results);
                        if let Some(kept) = results.iter_mut().find(|(id, _)| *id == named) {
                            kept.1 = status;
                        }
                    },
                );
            })
            .map_err(|_| "Argus could not wait for the answer. Nothing will be ended.")?;
        Ok(json!({
            "requestId": request,
            "status": "waitingForUser",
            "expiresInSeconds": answer["expiresInSeconds"],
            "message": "Argus asks the user now. Tell the user to answer in the Argus window, then ask for the result.",
        }))
    }

    pub(super) fn result(&self, request: &str) -> Result<Value, String> {
        lock(&self.results)
            .iter()
            .find(|(id, _)| id == request)
            .map(|(id, status)| status.told(id))
            .ok_or_else(|| format!("No request {request:?} is known in this session."))
    }
}

#[cfg(test)]
mod tests {
    use super::{ELEVATED, Link, OFF, Requests, cancel, hold, is_argus, respond, spared, step};
    use crate::native_runtime::Host;
    use argus_app::automation::ending::denied_message;
    use argus_app::automation::ending::{Asker, EndStatus, Proposals, Shown, watch};
    use argus_app::automation::protocol::{EndCall, Target};
    use argus_app::automation::tools::EndRequest;
    use argus_app::automation::{Refusal, Reply};
    use argus_core::ending::{EndDenied, EndOutcome, EndTarget, not_elevated};
    use argus_service::user_pipe;
    use serde_json::{Value, json};
    use std::cell::{Cell, RefCell};
    use std::time::{Duration, Instant};

    #[test]
    fn argus_s_programs_are_known_wherever_they_lie() {
        let own = std::env::current_exe().unwrap();
        for path in [
            r"D:\Contoso\Argus\Argus.exe",
            r"C:\ProgramData\Contoso\argus-admin.exe",
            r"C:\Program Files\Argus Privileged\argus-service.exe",
            &own.to_string_lossy(),
        ] {
            assert!(is_argus(path), "{path}");
        }
        assert!(!is_argus(r"D:\Contoso\ArgusPanoptes.exe"));
        assert!(!is_argus(r"D:\argus.exe\app.exe"));
    }

    #[test]
    fn this_process_is_refused_as_argus_s() {
        let own = EndTarget::open(std::process::id(), false).unwrap();
        let spared = spared(std::process::id(), own.birth().unwrap());
        assert_eq!(own.check(None, &spared), Err(EndDenied::Argus));
    }

    /// This process as a bridge that asks, and as a target of its own.
    fn own() -> (user_pipe::Client, Target, String) {
        let own = EndTarget::open(std::process::id(), false).unwrap();
        let birth = own.birth().unwrap();
        (
            user_pipe::Client {
                pid: std::process::id(),
                started: Some(birth),
            },
            Target {
                pid: std::process::id(),
                started: birth.0,
            },
            own.path().unwrap(),
        )
    }

    /// The instance's side as the pipe calls it. One test, as the proposals
    /// are the whole program's.
    #[test]
    fn the_instance_asks_only_while_allowed_and_checks_for_itself() {
        let dir = std::env::temp_dir().join(format!("argus-ai-end-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let host = Host::for_test("dev.argus.taskmanager.test.ai-end", &dir);
        let allow = |access, ends| {
            host.settings()
                .update(|s| (s.ai_access, s.ai_end_process) = (access, ends))
                .unwrap();
        };
        let (bridge, target, path) = own();
        let propose = |target: Target, path: &str| {
            let call = EndCall::Propose {
                target,
                path: path.into(),
                reason: "It hangs.".into(),
            };
            match respond(&host, &call, bridge) {
                Reply::Refused {
                    reason: Refusal::Denied,
                    message,
                } => message,
                other => panic!("proposed: {other:?}"),
            }
        };
        for (access, ends) in [(false, false), (true, false), (false, true)] {
            allow(access, ends);
            assert_eq!(propose(target, &path), OFF);
        }
        allow(true, true);
        // It reads the process again, whatever the bridge says of it.
        let later = Target {
            started: target.started + 1,
            ..target
        };
        let changed = denied_message(EndDenied::Changed);
        assert_eq!(propose(later, &path), changed);
        assert_eq!(propose(target, r"D:\Contoso\app.exe"), changed);
        assert_eq!(propose(target, &path), denied_message(EndDenied::Argus));

        // An acceptance reaches the bridge only while it is still allowed.
        let asker = Asker {
            pid: bridge.pid,
            started: bridge.started.unwrap(),
        };
        for (ends, told) in [(false, "refused"), (true, "accepted")] {
            allow(true, true);
            let id = step(|p, now| p.propose(now, asker, target, Shown::default())).unwrap();
            step(|p, now| p.answer(now, id, true));
            allow(true, ends);
            let reply = respond(&host, &EndCall::Collect { id, target }, bridge);
            assert_eq!(reply, Reply::Answer(json!(told)));
        }
        cancel();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_process_is_held_only_as_the_client_was_told_of_it() {
        let (bridge, target, _) = own();
        let spared = spared(bridge.pid, bridge.started.unwrap());
        let held = |started| {
            let asked = EndRequest {
                pid: target.pid,
                started,
                reason: "It hangs.".into(),
            };
            hold(&asked, &spared).map(drop).unwrap_err()
        };
        // Told to the second, it is this process, which is never ended.
        let told = target.started.div_euclid(1000) * 1000;
        assert_eq!(held(told), denied_message(EndDenied::Argus));
        for other in [told - 1, told + 1000] {
            assert_eq!(held(other), denied_message(EndDenied::Changed));
        }
    }

    /// An elevated bridge, as on the build machines, ends nothing at all.
    #[test]
    fn an_elevated_bridge_refuses_before_anything_else() {
        let (_, target, _) = own();
        let link = Link {
            identifier: "dev.argus.taskmanager.test.ai-end".into(),
            name: r"\\.\pipe\Argus.Automation.Test.end.none".into(),
        };
        let asked = EndRequest {
            pid: target.pid,
            started: target.started,
            reason: "It hangs.".into(),
        };
        let refused = Requests::default().request(&link, &asked).unwrap_err();
        if not_elevated() {
            assert_eq!(refused, denied_message(EndDenied::Argus));
        } else {
            assert_eq!(refused, ELEVATED);
        }
    }

    /// The pipe between a bridge and an instance, both this process: what
    /// the pipe tells of the asking process is what the proposal is kept
    /// under, and the asking side carries out the end.
    #[test]
    fn an_acceptance_comes_over_the_pipe_to_the_bridge_that_asked() {
        let name = format!(r"\\.\pipe\Argus.Automation.Test.end.{}", std::process::id());
        let listener = user_pipe::Listener::open(&name).unwrap();
        let stopper = listener.stopper();
        let target = Target {
            pid: 100,
            started: 5,
        };
        let server = std::thread::spawn(move || {
            let mut proposals = Proposals::new();
            let served = listener.serve(4096, |request, client| {
                let asker = Asker {
                    pid: client.pid,
                    started: client.started.unwrap(),
                };
                let now = Instant::now();
                let call: EndCall = serde_json::from_slice(request).unwrap();
                let answer = match call {
                    EndCall::Propose { target, .. } => json!(
                        proposals
                            .propose(now, asker, target, Shown::default())
                            .unwrap()
                    ),
                    EndCall::Collect { id, target } => {
                        let told = proposals.collect(now, asker, id, target);
                        // The user accepts once it has been asked after.
                        proposals.answer(now, id, true);
                        json!(told)
                    }
                    EndCall::Report {
                        id,
                        target,
                        outcome,
                    } => {
                        proposals.report(now, asker, id, target, outcome);
                        json!({})
                    }
                };
                serde_json::to_vec(&answer).unwrap()
            });
            served.unwrap();
            proposals
                .events()
                .into_iter()
                .map(|event| event.what)
                .collect::<Vec<_>>()
        });
        let wait = Duration::from_secs(5);
        let mut ask = |call: EndCall| -> Result<Value, String> {
            let request = serde_json::to_vec(&call).unwrap();
            user_pipe::ask(&name, &request, 4096, wait, wait)
                .map(|reply| serde_json::from_slice(&reply).unwrap())
                .map_err(|code| code.to_string())
        };
        let id = ask(EndCall::Propose {
            target,
            path: r"D:\Contoso\app.exe".into(),
            reason: "It hangs.".into(),
        })
        .unwrap()
        .as_u64()
        .unwrap();
        let ended = Cell::new(0);
        let said = RefCell::new(Vec::new());
        watch(
            id,
            target,
            &mut ask,
            &|| (),
            &|| Duration::ZERO,
            || {
                ended.set(ended.get() + 1);
                EndOutcome::Ended
            },
            &|status| said.borrow_mut().push(status),
        );
        stopper.stop();
        assert_eq!(ended.get(), 1);
        assert_eq!(said.into_inner(), [EndStatus::Done(EndOutcome::Ended)]);
        assert_eq!(
            server.join().unwrap(),
            ["proposed", "answer=accepted", "collected", "result=Ended"]
        );
    }
}
