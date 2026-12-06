//! AI access on Windows: the pipe this instance answers AI clients on while
//! the setting is on, what it answers from, the state the settings page
//! shows, and the bridge an AI client starts (`argus --mcp`). The questions,
//! answers and MCP itself are `argus_app::automation`'s; the pipe is
//! `argus_service::user_pipe`.
//!
//! The pipe exists only while AI access is on. Answering reads the latest
//! sample and the history files: it never samples again, wakes the interface
//! or touches a disk's details.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use argus_app::automation::answers::{self, Sources};
use argus_app::automation::format::{local_offset, now_ms};
use argus_app::automation::protocol::{self, PROTOCOL, Query, Request};
use argus_app::automation::{AccessStatus, LastAccess, Refusal, Reply, mcp};
use argus_core::services::ServiceInfo;
use argus_core::startup::StartupItem;
use argus_core::{BirthTime, ProcessBirthMs, Snapshot};
use argus_service::user_pipe;
use serde_json::Value;

use crate::native_runtime::Host;

mod http;

/// How long a bridge waits while the instance answers another client.
const BUSY_WAIT: Duration = Duration::from_secs(10);
/// How long a bridge waits for an answer: a year of history takes seconds.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);

struct Server {
    stopper: user_pipe::Stopper,
    thread: JoinHandle<()>,
}

struct State {
    server: Option<Server>,
    /// Why the pipe could not be opened or stopped answering.
    failure: Option<u32>,
    last: Option<LastAccess>,
}

static STATE: Mutex<State> = Mutex::new(State {
    server: None,
    failure: None,
    last: None,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Opens the pipe or closes it, as the setting says. Opening again after a
/// failure tries again.
pub fn apply(host: &Host, on: bool) {
    let mut state = state();
    if on {
        if state
            .server
            .as_ref()
            .is_some_and(|server| !server.thread.is_finished())
        {
            return;
        }
        match start(host) {
            Ok(server) => {
                state.server = Some(server);
                state.failure = None;
                log::info!("AI access: listening");
            }
            Err(code) => {
                state.server = None;
                state.failure = Some(code);
                log::warn!("AI access: the pipe could not be opened; error={code}");
            }
        }
    } else {
        state.failure = None;
        let Some(server) = state.server.take() else {
            return;
        };
        server.stopper.stop();
        // The thread notes its last answer under the same lock.
        drop(state);
        let _ = server.thread.join();
        log::info!("AI access: stopped");
    }
}

/// Stops answering at exit, without waiting for an answer in progress.
pub fn shutdown() {
    if let Some(server) = state().server.as_ref() {
        server.stopper.stop();
    }
}

/// What the settings page shows.
pub fn status(host: &Host) -> AccessStatus {
    let state = state();
    let (program, args) = command(&host.config().identifier);
    AccessStatus {
        listening: state
            .server
            .as_ref()
            .is_some_and(|server| !server.thread.is_finished()),
        failure: state.failure,
        program: program.to_string_lossy().into_owned(),
        args,
        last: state.last.clone(),
    }
}

/// What an AI client is to start: this program, or the one an administrator
/// copy was made from (the copy is replaced on updates), with `--mcp`, and
/// the identifier where it is not the program's own.
fn command(identifier: &str) -> (PathBuf, Vec<String>) {
    let exe = std::env::current_exe().unwrap_or_default();
    let program = if argus_service::admin::is_copy(&exe, identifier) {
        argus_service::admin::source(identifier).unwrap_or(exe)
    } else {
        exe
    };
    let mut args = vec!["--mcp".to_owned()];
    if identifier != crate::default_identifier() {
        args.extend(["--identifier".to_owned(), identifier.to_owned()]);
    }
    (program, args)
}

fn start(host: &Host) -> Result<Server, u32> {
    let name = user_pipe::name(&host.config().identifier)?;
    let listener = user_pipe::Listener::open(&name)?;
    let stopper = listener.stopper();
    let sources = HostSources {
        host: host.clone(),
        folders: user_folders(),
        client: Mutex::new(None),
    };
    let thread = std::thread::Builder::new()
        .name("argus-ai-access".into())
        .spawn(move || {
            let served = listener.serve(protocol::MAX_REQUEST, |request, pid| {
                respond(&sources, request, pid)
            });
            if let Err(code) = served {
                log::warn!("AI access: the pipe stopped answering; error={code}");
                state().failure = Some(code);
            }
        })
        .map_err(|_| 8u32)?;
    Ok(Server { stopper, thread })
}

fn respond(sources: &HostSources, request: &[u8], pid: u32) -> Vec<u8> {
    let reply = match protocol::read_request(request) {
        Err(reply) => reply,
        Ok(request) => {
            let reply = match answers::answer(&request.query, sources) {
                Ok(answer) => Reply::Answer(answer),
                Err((reason, message)) => Reply::refused(reason, message),
            };
            let client = sources.client(pid);
            state().last = Some(LastAccess {
                at: now_ms(),
                client,
            });
            reply
        }
    };
    match serde_json::to_vec(&reply) {
        Ok(bytes) if bytes.len() <= protocol::MAX_REPLY => bytes,
        _ => serde_json::to_vec(&Reply::refused(
            Refusal::Invalid,
            "The answer is too long. Ask for fewer rows or a shorter range.",
        ))
        .unwrap_or_default(),
    }
}

/// The folders whose names give the user's account away, longest first.
fn user_folders() -> Vec<(String, &'static str)> {
    let mut folders: Vec<(String, &'static str)> = ["LOCALAPPDATA", "APPDATA", "USERPROFILE"]
        .into_iter()
        .filter_map(|variable| {
            let folder = std::env::var(variable).ok()?;
            (!folder.trim().is_empty()).then_some((folder, variable))
        })
        .collect();
    folders.sort_by_key(|(folder, _)| std::cmp::Reverse(folder.len()));
    folders
}

struct HostSources {
    host: Host,
    folders: Vec<(String, &'static str)>,
    /// The bridge last asking and the client that started it.
    client: Mutex<Option<(u32, ProcessBirthMs, String)>>,
}

impl HostSources {
    fn client(&self, bridge: u32) -> Option<String> {
        let snapshot = self.snapshot()?;
        let mut known = self.client.lock().unwrap_or_else(|e| e.into_inner());
        cached_client(&mut known, &snapshot, bridge)
    }
}

fn cached_client(
    known: &mut Option<(u32, ProcessBirthMs, String)>,
    snapshot: &Snapshot,
    bridge: u32,
) -> Option<String> {
    let created = snapshot
        .processes
        .iter()
        .find(|p| p.pid == bridge)?
        .create_time;
    if let Some((pid, birth, name)) = known.as_ref()
        && (*pid, *birth) == (bridge, created)
    {
        return Some(name.clone());
    }
    let name = answers::client_of(snapshot, bridge)?;
    // A pending birth time cannot distinguish successive bridges with the same PID.
    *known =
        matches!(created.birth(), BirthTime::Verified(_)).then(|| (bridge, created, name.clone()));
    Some(name)
}

impl Sources for HostSources {
    fn snapshot(&self) -> Option<Arc<Snapshot>> {
        self.host
            .latest()
            .0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn history(&self, read: &mut dyn FnMut(&Path)) {
        // Held while reading: the folder is not moved meanwhile.
        let dir = self.host.history_dir().read();
        if dir.is_dir() {
            read(&dir);
        }
    }

    fn recording(&self) -> bool {
        self.host.history_dir().recording_allowed && self.host.settings().get().history
    }

    fn services(&self) -> Result<Vec<ServiceInfo>, String> {
        argus_app::commands::list_services(&self.host.app().services)
            .map_err(|_| "The list of Windows services could not be read.".to_owned())
    }

    fn startup(&self) -> Vec<StartupItem> {
        argus_app::commands::list_startup(&self.host.app().meta)
    }

    fn now(&self) -> i64 {
        now_ms()
    }

    fn offset_at(&self, ms: i64) -> i32 {
        local_offset(ms)
    }

    fn folders(&self) -> &[(String, &'static str)] {
        &self.folders
    }
}

/// `argus --mcp`: the bridge an AI client starts, speaking MCP on standard
/// input and output, or serves the opt-in HTTP metrics endpoint. Neither
/// bridge elevates or becomes an instance; both query the running Argus.
pub fn run_mode(identifier: &str) -> Option<i32> {
    let http_mode = std::env::args().skip(1).any(|arg| arg == "--metrics-http");
    if !http_mode && !std::env::args().skip(1).any(|arg| arg == "--mcp") {
        return None;
    }
    let name = match user_pipe::name(identifier) {
        Ok(name) => name,
        Err(code) => {
            eprintln!("argus --mcp: the pipe could not be named (error {code})");
            return Some(1);
        }
    };
    let mut bridge = Bridge {
        identifier: identifier.to_owned(),
        name,
        http_mode,
    };
    if http_mode {
        return Some(match http::serve(&mut bridge) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("argus --metrics-http: {error}");
                1
            }
        });
    }
    let input = std::io::stdin().lock();
    let output = std::io::stdout().lock();
    Some(match mcp::serve(input, output, &mut bridge) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{}", bridge_failure(&error));
            1
        }
    })
}

fn bridge_failure(error: &std::io::Error) -> String {
    format!("argus --mcp: stdio: {}", argus_core::diagnostics::io(error))
}

struct Bridge {
    identifier: String,
    name: String,
    http_mode: bool,
}

impl mcp::Backend for Bridge {
    fn ask(&mut self, query: &Query) -> Result<Value, String> {
        let request = serde_json::to_vec(&Request {
            protocol: PROTOCOL,
            query: query.clone(),
        })
        .map_err(|e| e.to_string())?;
        let reply = user_pipe::ask(
            &self.name,
            &request,
            protocol::MAX_REPLY,
            if self.http_mode {
                Duration::from_secs(1)
            } else {
                BUSY_WAIT
            },
            if self.http_mode {
                Duration::from_secs(3)
            } else {
                ANSWER_TIMEOUT
            },
        )
        .map_err(|code| unreachable_reason(&self.identifier, code))?;
        match serde_json::from_slice(&reply) {
            Ok(Reply::Answer(answer)) => Ok(answer),
            Ok(Reply::Refused { message, .. }) => Err(message),
            Err(_) => Err(
                "Argus answered in a form this program cannot read: the two are different versions. Restart Argus."
                    .to_owned(),
            ),
        }
    }

    fn now(&self) -> i64 {
        now_ms()
    }

    fn offset_at(&self, ms: i64) -> i32 {
        local_offset(ms)
    }
}

/// Why the instance could not be asked, for the model to tell the user.
fn unreachable_reason(identifier: &str, code: u32) -> String {
    match code {
        2 if crate::instance::running(identifier) => {
            "AI access is turned off in Argus. Turn it on in Argus under Settings > AI access, then try again.".to_owned()
        }
        2 => "Argus is not running. Start Argus, then try again.".to_owned(),
        121 | 231 | 1460 => "Argus is busy answering another request. Try again.".to_owned(),
        5 | 109 | 232 | 233 => "Argus did not answer: it answers only programs of the same Windows user that are not sandboxed. Start the AI client as that user, outside any sandbox.".to_owned(),
        code => format!("Argus could not be reached (system error {code})."),
    }
}

#[cfg(test)]
mod tests {
    use super::{bridge_failure, cached_client};
    use argus_core::process::ProcessRow;
    use argus_core::{ProcessBirthMs, Snapshot};

    #[test]
    fn client_cache_distinguishes_bridge_instances() {
        let row = |pid, ppid, started, name: &str| ProcessRow {
            pid,
            ppid,
            create_time: ProcessBirthMs(started),
            name: name.into(),
            ..Default::default()
        };
        let mut snapshot = Snapshot {
            processes: vec![row(10, 0, 1, "Contoso.exe"), row(20, 10, 2, "argus.exe")],
            ..Default::default()
        };
        let mut cache = None;
        assert_eq!(
            cached_client(&mut cache, &snapshot, 20).as_deref(),
            Some("Contoso.exe")
        );
        snapshot.processes[0] = row(11, 0, 3, "Contoso2.exe");
        snapshot.processes[1] = row(20, 11, 4, "argus.exe");
        assert_eq!(
            cached_client(&mut cache, &snapshot, 20).as_deref(),
            Some("Contoso2.exe")
        );
        snapshot.processes.clear();
        assert_eq!(cached_client(&mut cache, &snapshot, 20), None);
    }

    #[test]
    fn bridge_failure_omits_io_payloads() {
        let error = std::io::Error::new(std::io::ErrorKind::BrokenPipe, "ContosoPrivate");
        let detail = bridge_failure(&error);
        assert!(!detail.contains("ContosoPrivate"));
        assert!(detail.contains(&argus_core::diagnostics::io(&error)));
    }
}
