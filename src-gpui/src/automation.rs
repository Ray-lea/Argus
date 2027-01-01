//! AI access on Windows: the pipe this instance answers AI clients on while
//! the setting is on, what it answers from, the state the settings page
//! shows, and the bridge an AI client starts (`argus --mcp`). The questions,
//! answers and MCP itself are `argus_app::automation`'s; the pipe is
//! `argus_service::user_pipe`.
//!
//! The pipe exists only while AI access is on, and answers nothing until the
//! user has agreed to the current scope (`argus_app::automation::SCOPE`).
//! Answering never samples again or wakes the interface: it reads the latest
//! sample, the history files and, when asked for them, what the interface's
//! own pages read on demand.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use argus_app::automation::answers::{self, NotRead, Sources};
use argus_app::automation::format::{local_offset, now_ms};
use argus_app::automation::protocol::{self, PROTOCOL, Query, Request};
use argus_app::automation::{AccessStatus, LastAccess, Refusal, Reply, mcp};
use argus_app::commands as app_commands;
use argus_core::actions::ActionError;
use argus_core::connections::Connection;
use argus_core::details::ProcessDetails;
use argus_core::filelock::LockReport;
use argus_core::hardware::BoardIdentity;
use argus_core::hardware::disk_details::DiskDetails;
use argus_core::inspector;
use argus_core::process::{ProcessRow, find_by, users};
use argus_core::rules::{ProcessRule, RuleStats};
use argus_core::services::ServiceInfo;
use argus_core::startup::StartupItem;
use argus_core::{BirthTime, ProcessBirthMs, Snapshot};
use argus_service::user_pipe;
use serde_json::Value;

use crate::native_runtime::Host;
use crate::privilege_router::ServicePrivilegeRouter;

/// How long a client waits for a disk's driver; a sound one takes
/// milliseconds, or seconds where a drive has to spin up.
const DISK_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a bridge waits while the instance answers as many others as it
/// can.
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

/// What an AI client is to start: `program` for the running image, with
/// `--mcp`, and the identifier where it is not the program's own.
fn command(identifier: &str) -> (PathBuf, Vec<String>) {
    let exe = std::env::current_exe().unwrap_or_default();
    let running = if argus_service::admin::is_copy(&exe, identifier) {
        Running::AdminCopy
    } else if argus_service::taskmgr::is_interface_copy(&exe) {
        Running::InterfaceCopy
    } else {
        Running::Program
    };
    let program = program(
        exe,
        running,
        || argus_service::admin::source(identifier),
        || crate::autostart::installed(argus_app::config::product_name()),
    );
    let mut args = vec!["--mcp".to_owned()];
    if identifier != crate::default_identifier() {
        args.extend(["--identifier".to_owned(), identifier.to_owned()]);
    }
    (program, args)
}

/// What the running image is.
#[derive(Clone, Copy)]
enum Running {
    Program,
    /// An administrator copy, which updates replace.
    AdminCopy,
    /// The Task Manager replacement's interface copy, which is removed once
    /// the replacement is restored.
    InterfaceCopy,
}

/// The program an AI client is to start for the running image `exe`: a
/// copy's original, which lasts (an administrator copy's `source`, the
/// `installed` argus.exe for an interface copy), or `exe` itself, as well
/// where the original is not known.
fn program(
    exe: PathBuf,
    running: Running,
    source: impl FnOnce() -> Option<PathBuf>,
    installed: impl FnOnce() -> Option<PathBuf>,
) -> PathBuf {
    match running {
        Running::Program => None,
        Running::AdminCopy => source(),
        Running::InterfaceCopy => installed(),
    }
    .unwrap_or(exe)
}

fn start(host: &Host) -> Result<Server, u32> {
    let name = user_pipe::name(&host.config().identifier)?;
    let listener = user_pipe::Listener::open(&name, protocol::CLIENTS)?;
    let stopper = listener.stopper();
    let sources = HostSources {
        host: host.clone(),
        client: Mutex::new(None),
    };
    let thread = std::thread::Builder::new()
        .name("argus-ai-access".into())
        .spawn(move || {
            let served = listener.serve(protocol::MAX_REQUEST, |request, bridge| {
                respond(&sources, request, bridge)
            });
            if let Err(code) = served {
                log::warn!("AI access: the pipe stopped answering; error={code}");
                state().failure = Some(code);
            }
        })
        .map_err(|_| 8u32)?;
    Ok(Server { stopper, thread })
}

fn respond(sources: &HostSources, request: &[u8], bridge: user_pipe::Client) -> Vec<u8> {
    let reply = match protocol::read_request(request) {
        Err(reply) => reply,
        Ok(_) if !sources.agreed() => Reply::refused(
            Refusal::Scope,
            "Argus now tells AI clients more than the user agreed to when turning AI access on, and answers nothing until they have confirmed it. Ask the user to open Argus and confirm under Settings > AI access, then try again.",
        ),
        Ok(request) => {
            let reply = match answers::answer(&request.query, sources) {
                Ok(answer) => Reply::Answer(answer),
                Err((reason, message)) => Reply::refused(reason, message),
            };
            let client = sources.client(bridge);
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

struct HostSources {
    host: Host,
    /// The bridge last asking and the client that started it.
    client: Mutex<Option<(u32, ProcessBirthMs, String)>>,
}

impl HostSources {
    /// Whether the user has agreed to what the answers hold now.
    fn agreed(&self) -> bool {
        !self.host.settings().get().ai_access_unconfirmed()
    }

    fn client(&self, bridge: user_pipe::Client) -> Option<String> {
        let snapshot = self.snapshot()?;
        let mut known = self.client.lock().unwrap_or_else(|e| e.into_inner());
        cached_client(&mut known, &snapshot, bridge.pid, bridge.started)
    }
}

/// The client that started the bridge `bridge`, which started at `started`
/// as it connected. None, for the settings page's general name, unless the
/// cache or the sample holds that very process: either may still hold an
/// earlier one of the same PID.
fn cached_client(
    known: &mut Option<(u32, ProcessBirthMs, String)>,
    snapshot: &Snapshot,
    bridge: u32,
    started: Option<ProcessBirthMs>,
) -> Option<String> {
    let started = started.filter(|at| matches!(at.birth(), BirthTime::Verified(_)))?;
    if let Some((pid, birth, name)) = known.as_ref()
        && (*pid, *birth) == (bridge, started)
    {
        return Some(name.clone());
    }
    let listed = snapshot.processes.iter().find(|p| p.pid == bridge)?;
    if listed.create_time != started {
        return None;
    }
    let name = answers::client_of(snapshot, bridge)?;
    *known = Some((bridge, started, name.clone()));
    Some(name)
}

/// The accounts of `processes` by process ID: what this account may read,
/// the rest by the privileged service where there is one, as the user name
/// column reads them.
fn accounts(processes: &[&ProcessRow]) -> HashMap<u32, String> {
    let mut keys: Vec<users::Key> = processes.iter().map(|p| (p.pid, p.session_id)).collect();
    keys.sort_unstable();
    keys.dedup();
    let mut entries = users::query(&keys).unwrap_or_default();
    let known: HashSet<users::Key> = entries.iter().map(|(key, _)| *key).collect();
    keys.retain(|key| !known.contains(key));
    if !keys.is_empty() {
        entries.extend(argus_service::process_user_names(&keys));
    }
    // Those still running now have not passed their ID on before the read.
    let running: HashSet<(u32, ProcessBirthMs)> = find_by(|_| true)
        .into_iter()
        .map(|found| (found.pid, found.create_time))
        .collect();
    let same: HashSet<users::Key> = processes
        .iter()
        .filter(|p| running.contains(&(p.pid, p.create_time)))
        .map(|p| (p.pid, p.session_id))
        .collect();
    entries
        .into_iter()
        .filter(|(key, _)| same.contains(key))
        .map(|((pid, _), account)| {
            let name = if account.domain.is_empty() {
                account.name.clone()
            } else {
                format!(r"{}\{}", account.domain, account.name)
            };
            (pid, name)
        })
        .collect()
}

/// Reads a disk's details on a thread of its own, which a driver that never
/// answers keeps: the client is told so in time, and asking again waits for
/// no second one.
fn read_disk(index: u32) -> Result<DiskDetails, NotRead> {
    static READING: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    let reading = || READING.lock().unwrap_or_else(|e| e.into_inner());
    if crate::disk_reads::held() {
        return Err(NotRead::Held);
    }
    {
        let mut reading = reading();
        if reading.contains(&index) {
            return Err(NotRead::Unanswered);
        }
        reading.push(index);
    }
    let (tell, told) = mpsc::channel();
    let read = move || {
        let details = crate::disk_reads::read(index, || argus_service::disk_details(index));
        reading().retain(|disk| *disk != index);
        let _ = tell.send(details);
    };
    if std::thread::Builder::new()
        .name("argus-ai-disk".into())
        .spawn(read)
        .is_err()
    {
        reading().retain(|disk| *disk != index);
        return Err(NotRead::Unanswered);
    }
    told.recv_timeout(DISK_TIMEOUT)
        .map_err(|_| NotRead::Unanswered)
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
        app_commands::list_services(&self.host.app().services)
            .map_err(|_| "The list of Windows services could not be read.".to_owned())
    }

    fn startup(&self) -> Vec<StartupItem> {
        app_commands::list_startup(&self.host.app().meta)
    }

    fn details(&self, process: &ProcessRow) -> ProcessDetails {
        // Without the path: its version information is in the sample.
        app_commands::process_details_instance(process.pid, process.create_time, None)
    }

    fn accounts(&self, processes: &[&ProcessRow]) -> HashMap<u32, String> {
        accounts(processes)
    }

    fn connections(&self) -> Vec<Connection> {
        app_commands::list_connections()
    }

    fn inspect(&self, request: inspector::Request) -> inspector::Report {
        argus_service::inspector::query(request)
    }

    fn lockers(&self, paths: Vec<String>) -> Result<LockReport, Option<ActionError>> {
        app_commands::find_lockers(&ServicePrivilegeRouter, paths).map_err(|error| match error {
            app_commands::AppActionError::Action(error) => Some(error),
            _ => None,
        })
    }

    fn board(&self) -> BoardIdentity {
        argus_core::hardware::board_identity()
    }

    fn disk(&self, index: u32) -> Result<DiskDetails, NotRead> {
        read_disk(index)
    }

    fn rules(&self) -> (Vec<ProcessRule>, HashMap<String, RuleStats>) {
        (
            self.host.settings().get().rules.clone(),
            self.host.app().rules.stats(),
        )
    }

    fn now(&self) -> i64 {
        now_ms()
    }

    fn offset_at(&self, ms: i64) -> i32 {
        local_offset(ms)
    }
}

/// `argus --mcp`: the bridge an AI client starts, speaking MCP on standard
/// input and output and asking the running Argus. It neither elevates nor
/// becomes an instance, and writes nothing but MCP to standard output.
pub fn run_mode(identifier: &str) -> Option<i32> {
    if !std::env::args().skip(1).any(|arg| arg == "--mcp") {
        return None;
    }
    // A client that starts the bridge again as soon as the installer ends it
    // would keep the installer from replacing this file (GitHub issue 699).
    if std::env::current_exe().is_ok_and(|exe| argus_app::installing::underway(&exe)) {
        eprintln!("argus --mcp: Argus is being updated; connect again once the update is done");
        return Some(1);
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
    };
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
            BUSY_WAIT,
            ANSWER_TIMEOUT,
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
        121 | 231 | 1460 => "Argus is busy answering other requests. Try again.".to_owned(),
        5 | 109 | 232 | 233 => "Argus did not answer: it answers only programs of the same Windows user that are not sandboxed. Start the AI client as that user, outside any sandbox.".to_owned(),
        code => format!("Argus could not be reached (system error {code})."),
    }
}

#[cfg(test)]
mod tests {
    use super::{Running, bridge_failure, cached_client, program};
    use argus_core::process::ProcessRow;
    use argus_core::{ProcessBirthMs, Snapshot};
    use std::path::PathBuf;

    #[test]
    fn a_copy_names_the_program_it_was_made_from() {
        let installed = PathBuf::from(r"C:\Program Files\Argus\argus.exe");
        let portable = PathBuf::from(r"D:\Contoso\Argus\argus.exe");
        let interface = PathBuf::from(r"C:\Program Files\Argus Privileged\argus-taskmgr-ui.exe");
        let admin = PathBuf::from(r"D:\Contoso\Copies\argus-admin.exe");
        let found = |path: &PathBuf| {
            let path = path.clone();
            move || Some(path)
        };
        // The copy the Task Manager replacement starts is removed once the
        // replacement is restored; an administrator copy is replaced on updates.
        assert_eq!(
            program(
                interface.clone(),
                Running::InterfaceCopy,
                || None,
                found(&installed)
            ),
            installed
        );
        assert_eq!(
            program(admin.clone(), Running::AdminCopy, found(&portable), || None),
            portable
        );
        // Where the original is not known, the copy itself.
        assert_eq!(
            program(interface.clone(), Running::InterfaceCopy, || None, || None),
            interface
        );
        assert_eq!(
            program(
                admin.clone(),
                Running::AdminCopy,
                || None,
                found(&installed)
            ),
            admin
        );
        // A program, installed or portable, names itself.
        assert_eq!(
            program(
                portable.clone(),
                Running::Program,
                found(&installed),
                found(&installed)
            ),
            portable
        );
    }

    #[test]
    fn a_client_is_named_only_for_the_bridge_that_asks() {
        let row = |pid, ppid, started, name: &str| ProcessRow {
            pid,
            ppid,
            create_time: ProcessBirthMs(started),
            name: name.into(),
            ..Default::default()
        };
        let sample = |processes| Snapshot {
            processes,
            ..Default::default()
        };
        let at = |ms| Some(ProcessBirthMs(ms));
        let earlier = sample(vec![
            row(10, 0, 1, "Contoso.exe"),
            row(20, 10, 2, "argus.exe"),
        ]);
        let mut cache = None;
        assert_eq!(
            cached_client(&mut cache, &earlier, 20, at(2)).as_deref(),
            Some("Contoso.exe")
        );
        // Another bridge of the PID, before a sample shows it: neither the
        // cache nor the earlier sample names its client.
        assert_eq!(cached_client(&mut cache, &earlier, 20, at(4)), None);
        // Nor any bridge whose start could not be read.
        assert_eq!(cached_client(&mut cache, &earlier, 20, None), None);
        let later = sample(vec![
            row(11, 0, 3, "Contoso2.exe"),
            row(20, 11, 4, "argus.exe"),
        ]);
        assert_eq!(
            cached_client(&mut cache, &later, 20, at(4)).as_deref(),
            Some("Contoso2.exe")
        );
        // The bridge the cache holds is named whatever the sample shows.
        assert_eq!(
            cached_client(&mut cache, &sample(Vec::new()), 20, at(4)).as_deref(),
            Some("Contoso2.exe")
        );
    }

    #[test]
    fn bridge_failure_omits_io_payloads() {
        let error = std::io::Error::new(std::io::ErrorKind::BrokenPipe, "ContosoPrivate");
        let detail = bridge_failure(&error);
        assert!(!detail.contains("ContosoPrivate"));
        assert!(detail.contains(&argus_core::diagnostics::io(&error)));
    }
}
