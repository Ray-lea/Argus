//! Non-system scheduled tasks with logon, boot, or time triggers, enumerated
//! through the Task Scheduler COM API (`ITaskService`) so the Startup page
//! covers persistence entries like a streamlined Autoruns.

use std::collections::HashSet;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, VARIANT_BOOL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    GetTokenInformation, LookupAccountNameW, PSID, SID_NAME_USE, SidTypeDomain, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::TaskScheduler::{
    IActionCollection, IExecAction, ILogonTrigger, IPrincipal, IRegisteredTask, ITaskDefinition,
    ITaskService, ITriggerCollection, TASK_ACTION_EXEC, TASK_ACTION_TYPE, TASK_ENUM_HIDDEN,
    TASK_RUNLEVEL_HIGHEST, TASK_RUNLEVEL_TYPE, TASK_TRIGGER_BOOT, TASK_TRIGGER_DAILY,
    TASK_TRIGGER_LOGON, TASK_TRIGGER_MONTHLY, TASK_TRIGGER_MONTHLYDOW, TASK_TRIGGER_TIME,
    TASK_TRIGGER_TYPE2, TASK_TRIGGER_WEEKLY, TaskScheduler,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface, PCWSTR, PWSTR};

use super::StartupItem;
use crate::actions::ActionError;
use crate::meta::{self, MetaStore, version_info};
use crate::util::wide;

const MAX_FOLDER_DEPTH: usize = 16;
const MAX_FOLDERS_VISITED: usize = 512;

const SCRIPT_HOSTS: &[&str] = &[
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "wscript.exe",
    "cscript.exe",
    "mshta.exe",
    "rundll32.exe",
    "regsvr32.exe",
    "conhost.exe",
    "schtasks.exe",
];

pub(super) struct Apartment(bool);

impl Apartment {
    pub(super) fn new() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Subject {
    CurrentUser,
    /// `SYSTEM`, `LOCAL SERVICE`, or `NETWORK SERVICE`.
    SystemService,
    /// `Everyone`, `Interactive`, `Authenticated Users`, `Users`, or `Administrators`.
    BroadGroup,
    /// Another specific user account.
    OtherUser,
}

#[derive(Debug, Default, Clone, Copy)]
struct TriggerSummary {
    kinds: u8,
    any_user_logon: bool,
    current_user_logon: bool,
    other_user_logon: bool,
}

impl TriggerSummary {
    const BOOT: u8 = 1;
    const LOGON: u8 = 2;
    const TIME: u8 = 4;
    const DAILY: u8 = 8;
    const WEEKLY: u8 = 16;
    const MONTHLY: u8 = 32;

    fn matches_startup(self) -> bool {
        self.kinds != 0
    }

    fn has_boot(self) -> bool {
        self.kinds & Self::BOOT != 0
    }

    /// The kinds in display order.
    fn kinds(self) -> Vec<&'static str> {
        [
            (Self::BOOT, "boot"),
            (Self::LOGON, "logon"),
            (Self::TIME, "time"),
            (Self::DAILY, "daily"),
            (Self::WEEKLY, "weekly"),
            (Self::MONTHLY, "monthly"),
        ]
        .into_iter()
        .filter(|&(bit, _)| self.kinds & bit != 0)
        .map(|(_, name)| name)
        .collect()
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct PrincipalSummary {
    subject: Option<Subject>,
    highest_run_level: bool,
}

pub(super) fn is_task_location(loc_id: &str) -> bool {
    super::TASK_LOCATIONS.contains(&loc_id)
}

fn connect() -> Result<(Apartment, ITaskService), windows::core::Error> {
    let apartment = Apartment::new();
    let service: ITaskService =
        unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }?;
    let empty = VARIANT::default();
    unsafe { service.Connect(&empty, &empty, &empty, &empty) }?;
    Ok((apartment, service))
}

pub(super) fn list(meta: &MetaStore) -> Vec<StartupItem> {
    let (_apartment, service) = match connect() {
        Ok(pair) => pair,
        Err(error) => {
            crate::diagnostics::windows_failure("startup TaskScheduler connect", &error);
            return Vec::new();
        }
    };
    let Ok(root) = (unsafe { service.GetFolder(&BSTR::from("\\")) }).inspect_err(|error| {
        crate::diagnostics::windows_failure("startup TaskScheduler root folder", error);
    }) else {
        return Vec::new();
    };

    let current_sid = current_user_sid();
    let system_root = meta::windows_directory();
    let mut visited = HashSet::new();
    let mut stack = vec![(root, 0usize)];
    let mut out = Vec::new();

    while let Some((folder, depth)) = stack.pop() {
        if visited.len() >= MAX_FOLDERS_VISITED {
            break;
        }
        let folder_path = unsafe { folder.Path() }
            .map(|p| normalize_folder_path(&p.display().to_string()))
            .unwrap_or_else(|_| "\\".into());
        if is_system_folder(&folder_path) || !visited.insert(folder_path.to_ascii_lowercase()) {
            continue;
        }

        if let Ok(tasks) = unsafe { folder.GetTasks(TASK_ENUM_HIDDEN.0) }
            && let Ok(count) = unsafe { tasks.Count() }
        {
            for index in 1..=count {
                let Ok(task) = (unsafe { tasks.get_Item(&VARIANT::from(index)) }) else {
                    continue;
                };
                if let Some(item) = inspect_task(
                    &folder_path,
                    &task,
                    current_sid.as_deref(),
                    &system_root,
                    meta,
                ) {
                    out.push(item);
                }
            }
        }

        if depth >= MAX_FOLDER_DEPTH {
            continue;
        }
        if let Ok(subfolders) = unsafe { folder.GetFolders(0) }
            && let Ok(count) = unsafe { subfolders.Count() }
        {
            for index in (1..=count).rev() {
                if let Ok(sub) = unsafe { subfolders.get_Item(&VARIANT::from(index)) } {
                    stack.push((sub, depth + 1));
                }
            }
        }
    }

    distinguish_tasks(&mut out);
    out
}

// A file description identifies the program, not the schedule that launches it.
fn distinguish_tasks(items: &mut [StartupItem]) {
    let repeated = {
        let mut seen = HashSet::new();
        items
            .iter()
            .filter(|item| !seen.insert(item.name.as_str()))
            .map(|item| item.name.clone())
            .collect::<HashSet<_>>()
    };
    for item in items.iter_mut() {
        if repeated.contains(&item.name)
            && let Ok((_, task)) = split_task_path(&item.entry)
        {
            item.name = task.to_owned();
        }
    }

    // Different folders may contain identical leaves. Keep full task paths
    // private and use them only to assign stable, collision-free ordinals.
    let mut names = HashSet::new();
    let mut duplicates = HashSet::new();
    for item in items.iter() {
        if !names.insert(item.name.clone()) {
            duplicates.insert(item.name.clone());
        }
    }
    if duplicates.is_empty() {
        return;
    }
    let mut ordered: Vec<_> = items
        .iter_mut()
        .filter(|t| duplicates.contains(&t.name))
        .collect();
    ordered.sort_unstable_by(|a, b| (&a.name, &a.entry).cmp(&(&b.name, &b.entry)));
    let mut last = String::new();
    let mut suffix = 0;
    for task in ordered {
        if last != task.name {
            last.clone_from(&task.name);
            suffix = 0;
        }
        loop {
            suffix += 1;
            let candidate = format!("{} ({suffix})", task.name);
            if names.insert(candidate.clone()) {
                task.name = candidate;
                break;
            }
        }
    }
}

pub(super) fn set_enabled(entry: &str, enabled: bool) -> Result<(), ActionError> {
    let (folder_path, task_name) = split_task_path(entry)?;
    let (_apartment, service) = connect().map_err(|e| task_error("startup task connect", e))?;
    let folder = unsafe { service.GetFolder(&BSTR::from(folder_path)) }
        .map_err(|e| task_error("startup task GetFolder", e))?;
    let task = unsafe { folder.GetTask(&BSTR::from(task_name)) }
        .map_err(|e| task_error("startup task GetTask", e))?;
    unsafe { task.SetEnabled(VARIANT_BOOL::from(enabled)) }
        .map_err(|e| task_error("startup task SetEnabled", e))
}

pub(super) fn delete(entry: &str) -> Result<(), ActionError> {
    let (folder_path, task_name) = split_task_path(entry)?;
    let (_apartment, service) =
        connect().map_err(|e| task_error("startup task delete connect", e))?;
    let folder = unsafe { service.GetFolder(&BSTR::from(folder_path)) }
        .map_err(|e| task_error("startup task delete GetFolder", e))?;
    unsafe { folder.DeleteTask(&BSTR::from(task_name), 0) }
        .map_err(|e| task_error("startup task DeleteTask", e))
}

fn task_error(event: &'static str, error: windows::core::Error) -> ActionError {
    match error.code().0 as u32 {
        0x80070002 | 0x80070003 => ActionError::NotFound,
        0x80070005 => {
            crate::diagnostics::windows_failure(event, &error);
            ActionError::AccessDenied
        }
        _ => {
            crate::diagnostics::windows_failure(event, &error);
            error.into()
        }
    }
}

fn normalize_folder_path(raw: &str) -> String {
    let replaced = raw.trim().replace('/', "\\");
    if replaced.is_empty() || replaced == "\\" {
        "\\".into()
    } else {
        let trimmed = replaced.trim_end_matches('\\');
        if trimmed.starts_with('\\') {
            trimmed.to_owned()
        } else {
            format!("\\{trimmed}")
        }
    }
}

fn is_system_folder(folder_path: &str) -> bool {
    let normalized = normalize_folder_path(folder_path).to_ascii_lowercase();
    normalized == "\\microsoft\\windows" || normalized.starts_with("\\microsoft\\windows\\")
}

fn is_microsoft_folder(folder_path: &str) -> bool {
    let normalized = normalize_folder_path(folder_path).to_ascii_lowercase();
    normalized == "\\microsoft" || normalized.starts_with("\\microsoft\\")
}

fn split_task_path(entry: &str) -> Result<(&str, &str), ActionError> {
    if entry.len() < 2
        || !entry.starts_with('\\')
        || entry.ends_with('\\')
        || entry.contains('/')
        || entry.chars().any(char::is_control)
    {
        return Err(ActionError::NotFound);
    }
    if entry[1..]
        .split('\\')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(ActionError::Refused);
    }
    let (parent, name) = entry.rsplit_once('\\').ok_or(ActionError::NotFound)?;
    let folder = if parent.is_empty() { "\\" } else { parent };
    if is_system_folder(folder) {
        return Err(ActionError::Refused);
    }
    Ok((folder, name))
}

fn inspect_task(
    folder_path: &str,
    task: &IRegisteredTask,
    current_sid: Option<&str>,
    system_root: &str,
    meta: &MetaStore,
) -> Option<StartupItem> {
    let task_name = unsafe { task.Name() }.ok()?.display().to_string();
    if task_name.is_empty() {
        return None;
    }
    let full_path = unsafe { task.Path() }
        .ok()
        .map(|p| p.display().to_string())
        .filter(|p| p.starts_with('\\'))
        .unwrap_or_else(|| {
            if folder_path == "\\" {
                format!("\\{task_name}")
            } else {
                format!("{folder_path}\\{task_name}")
            }
        });
    if split_task_path(&full_path).is_err() {
        return None;
    }

    let definition: ITaskDefinition = unsafe { task.Definition() }.ok()?;
    let triggers = read_triggers(&definition, current_sid)?;
    if !triggers.matches_startup() {
        return None;
    }

    let (command, path) = read_first_exec_action(&definition)?;
    let exists = path.as_deref().is_some_and(|p| Path::new(p).is_file());
    let (publisher, description, icon, is_os_binary) = match path.as_deref().filter(|_| exists) {
        Some(exe) => {
            let v = version_info(exe);
            let os_bin = meta::windows_component(exe, &v, system_root);
            let icon = meta.get_or_request(exe).and_then(|m| m.icon);
            (v.company, v.description, icon, os_bin)
        }
        None => (None, None, None, false),
    };

    // Tasks under `\Microsoft\*` that run a built-in Windows OS component
    // (such as Xbox or Defender tasks outside `\Microsoft\Windows`) are OS
    // tasks; third-party or Microsoft app tasks (Edge Update, Office, OneDrive)
    // and user script tasks outside `\Microsoft\*` are kept.
    if is_microsoft_folder(folder_path) && is_os_binary {
        return None;
    }

    let principal = read_principal(&definition, current_sid);
    let (location, machine) = classify_scope(triggers, principal);
    let (enabled, blocked) = match unsafe { task.Enabled() } {
        Ok(flag) => (flag.as_bool(), None),
        Err(_) => (false, Some("unavailable")),
    };

    Some(StartupItem {
        id: format!("{location}|{full_path}"),
        name: task_display_name(&task_name, description.as_deref(), path.as_deref()),
        entry: full_path,
        command,
        path,
        location,
        triggers: triggers.kinds(),
        machine,
        enabled,
        blocked,
        exists,
        publisher,
        description,
        icon,
    })
}

fn read_triggers(
    definition: &ITaskDefinition,
    current_sid: Option<&str>,
) -> Option<TriggerSummary> {
    let collection: ITriggerCollection = unsafe { definition.Triggers() }.ok()?;
    let mut count = 0i32;
    unsafe { collection.Count(&mut count) }.ok()?;
    let mut summary = TriggerSummary::default();
    for index in 1..=count {
        let Ok(trigger) = (unsafe { collection.get_Item(index) }) else {
            continue;
        };
        let mut enabled = VARIANT_BOOL::from(true);
        let _ = unsafe { trigger.Enabled(&mut enabled) };
        if !enabled.as_bool() {
            continue;
        }
        let mut kind = TASK_TRIGGER_TYPE2::default();
        if unsafe { trigger.Type(&mut kind) }.is_err() {
            continue;
        }
        let bit = if kind == TASK_TRIGGER_BOOT {
            TriggerSummary::BOOT
        } else if kind == TASK_TRIGGER_LOGON {
            TriggerSummary::LOGON
        } else if kind == TASK_TRIGGER_TIME {
            TriggerSummary::TIME
        } else if kind == TASK_TRIGGER_DAILY {
            TriggerSummary::DAILY
        } else if kind == TASK_TRIGGER_WEEKLY {
            TriggerSummary::WEEKLY
        } else if kind == TASK_TRIGGER_MONTHLY || kind == TASK_TRIGGER_MONTHLYDOW {
            TriggerSummary::MONTHLY
        } else {
            0
        };
        summary.kinds |= bit;
        if kind == TASK_TRIGGER_LOGON {
            let mut user_id = BSTR::new();
            if let Ok(logon) = trigger.cast::<ILogonTrigger>() {
                let _ = unsafe { logon.UserId(&mut user_id) };
            }
            let raw_user = user_id.display().to_string();
            match classify_account(raw_user.trim(), current_sid) {
                None | Some(Subject::BroadGroup) | Some(Subject::SystemService) => {
                    summary.any_user_logon = true;
                }
                Some(Subject::CurrentUser) => summary.current_user_logon = true,
                Some(Subject::OtherUser) => summary.other_user_logon = true,
            }
        }
    }
    Some(summary)
}

fn read_principal(definition: &ITaskDefinition, current_sid: Option<&str>) -> PrincipalSummary {
    let Ok(principal): Result<IPrincipal, _> = (unsafe { definition.Principal() }) else {
        return PrincipalSummary::default();
    };
    let mut run_level = TASK_RUNLEVEL_TYPE::default();
    let _ = unsafe { principal.RunLevel(&mut run_level) };

    let mut user_id = BSTR::new();
    let _ = unsafe { principal.UserId(&mut user_id) };
    let mut group_id = BSTR::new();
    let _ = unsafe { principal.GroupId(&mut group_id) };

    let account = {
        let u = user_id.display().to_string();
        if !u.trim().is_empty() {
            u
        } else {
            group_id.display().to_string()
        }
    };
    PrincipalSummary {
        subject: classify_account(account.trim(), current_sid),
        highest_run_level: run_level == TASK_RUNLEVEL_HIGHEST,
    }
}

fn classify_scope(triggers: TriggerSummary, principal: PrincipalSummary) -> (&'static str, bool) {
    if principal.subject == Some(Subject::SystemService) {
        ("systemTask", true)
    } else if triggers.has_boot()
        || triggers.any_user_logon
        || principal.subject == Some(Subject::BroadGroup)
    {
        ("commonTask", true)
    } else if principal.subject == Some(Subject::OtherUser)
        || (!triggers.current_user_logon && triggers.other_user_logon)
    {
        ("otherTask", true)
    } else {
        ("userTask", principal.highest_run_level)
    }
}

fn read_first_exec_action(definition: &ITaskDefinition) -> Option<(String, Option<String>)> {
    exec_actions(definition)?.find_map(|[path, args, dir]| resolve_exec_command(&path, &args, &dir))
}

/// The programs a task runs, each as its path, arguments and working directory.
fn exec_actions(definition: &ITaskDefinition) -> Option<impl Iterator<Item = [String; 3]>> {
    let actions: IActionCollection = unsafe { definition.Actions() }.ok()?;
    let mut count = 0i32;
    unsafe { actions.Count(&mut count) }.ok()?;
    Some((1..=count).filter_map(move |index| {
        let action = unsafe { actions.get_Item(index) }.ok()?;
        let mut kind = TASK_ACTION_TYPE::default();
        if unsafe { action.Type(&mut kind) }.is_err() || kind != TASK_ACTION_EXEC {
            return None;
        }
        let exec = action.cast::<IExecAction>().ok()?;
        let mut text = [const { BSTR::new() }; 3];
        unsafe { exec.Path(&mut text[0]) }.ok()?;
        let _ = unsafe { exec.Arguments(&mut text[1]) };
        let _ = unsafe { exec.WorkingDirectory(&mut text[2]) };
        Some(text.map(|text| text.display().to_string()))
    }))
}

fn resolve_exec_command(
    raw_path: &str,
    raw_args: &str,
    raw_dir: &str,
) -> Option<(String, Option<String>)> {
    let expanded_path = super::expand(raw_path.trim());
    // Task Scheduler accepts nested quotes around the entire program path.
    let mut unquoted = expanded_path.trim();
    for _ in 0..8 {
        let Some(inner) = unquoted.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
            break;
        };
        unquoted = inner.trim();
    }
    if unquoted.chars().all(|c| c == '"' || c.is_whitespace()) {
        return None;
    }
    let expanded_args = super::expand(raw_args.trim());

    if let Some(resolved) = task_program(unquoted, raw_dir) {
        let command = if expanded_args.is_empty() {
            format!("\"{resolved}\"")
        } else {
            format!("\"{resolved}\" {expanded_args}")
        };
        return Some((command, Some(resolved)));
    }

    // Some tasks put arguments in <Command> instead of <Arguments>.
    let exe = super::exe_from_command(&expanded_path);
    let combined = if expanded_args.is_empty() {
        expanded_path
    } else {
        format!("{expanded_path} {expanded_args}")
    };
    Some((combined, exe))
}

/// The program an Exec action runs, as Task Scheduler finds it (measured on
/// Windows 11 build 26300): a bare file name is looked for in the working
/// directory first, then in System32 and on PATH, with `.exe` added when it
/// has no extension. The working directory counts only as written: a quoted
/// one, or one with environment variables, finds nothing there. A relative
/// path with a folder is not looked up in the working directory.
fn task_program(program: &str, raw_dir: &str) -> Option<String> {
    let path = Path::new(program);
    if !program.contains(['\\', '/', ':']) {
        let directory = Some(Path::new(raw_dir.trim())).filter(|dir| dir.is_absolute());
        if let Some(found) =
            super::native::find_executable(program, directory, std::env::var_os("PATH").as_deref())
        {
            return Some(found);
        }
        // A blank may separate arguments put in the program instead: the
        // caller splits them.
        if program.contains([' ', '\t']) {
            return None;
        }
        // Missing: name it where the task would have found it. The caller
        // checks whether it exists.
        let file = directory.map_or_else(|| path.to_path_buf(), |dir| dir.join(path));
        return Some(file.to_string_lossy().into_owned());
    }
    if path.is_absolute() && path.extension().is_none() && !path.is_file() {
        let exe = path.with_extension("exe");
        if exe.is_file() {
            return Some(exe.to_string_lossy().into_owned());
        }
    }
    (!program.contains([' ', '\t']) || path.is_file()).then(|| program.to_owned())
}

fn task_display_name(task_name: &str, description: Option<&str>, exe_path: Option<&str>) -> String {
    let is_script_host = exe_path
        .and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            SCRIPT_HOSTS
                .iter()
                .any(|host| name.eq_ignore_ascii_case(host))
        });
    if is_script_host {
        return task_name.to_owned();
    }
    description
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| task_name.to_owned())
}

fn current_user_sid() -> Option<String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.ok()?;
    struct Guard(HANDLE);
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _guard = Guard(token);
    let mut needed = 0u32;
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    if needed == 0 {
        return None;
    }
    let mut buf = vec![0u8; needed as usize];
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
    }
    .ok()?;
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    sid_to_string(user.User.Sid)
}

fn sid_to_string(sid: PSID) -> Option<String> {
    let mut text = PWSTR::null();
    unsafe { ConvertSidToStringSidW(sid, &mut text) }.ok()?;
    struct LocalGuard(PWSTR);
    impl Drop for LocalGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = LocalFree(Some(HLOCAL(self.0.0.cast())));
                }
            }
        }
    }
    let _guard = LocalGuard(text);
    let s = unsafe { text.to_string() }.ok()?;
    (!s.is_empty()).then(|| s.to_ascii_uppercase())
}

fn resolve_account_sid(account: &str) -> Option<String> {
    let trimmed = account.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() > 4
        && trimmed
            .get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("S-1-"))
    {
        return Some(trimmed.to_ascii_uppercase());
    }
    match trimmed.to_ascii_uppercase().as_str() {
        "SYSTEM" | "LOCALSYSTEM" | "NT AUTHORITY\\SYSTEM" => return Some("S-1-5-18".into()),
        "LOCAL SERVICE" | "NT AUTHORITY\\LOCAL SERVICE" => return Some("S-1-5-19".into()),
        "NETWORK SERVICE" | "NT AUTHORITY\\NETWORK SERVICE" => return Some("S-1-5-20".into()),
        "ADMINISTRATORS" | "BUILTIN\\ADMINISTRATORS" => return Some("S-1-5-32-544".into()),
        "USERS" | "BUILTIN\\USERS" => return Some("S-1-5-32-545".into()),
        "INTERACTIVE" | "NT AUTHORITY\\INTERACTIVE" => return Some("S-1-5-4".into()),
        "AUTHENTICATED USERS" | "NT AUTHORITY\\AUTHENTICATED USERS" => {
            return Some("S-1-5-11".into());
        }
        "EVERYONE" => return Some("S-1-1-0".into()),
        _ => {}
    }

    let (sid, kind) = lookup_account(trimmed)?;
    // Task Scheduler gives a local account without its computer. Where both
    // have the same name, Windows takes it for the computer.
    if kind == SidTypeDomain && !trimmed.contains('\\') {
        let mut computer = [0u16; 256];
        let mut len = computer.len() as u32;
        unsafe {
            windows::Win32::System::WindowsProgramming::GetComputerNameW(
                Some(PWSTR(computer.as_mut_ptr())),
                &mut len,
            )
        }
        .ok()?;
        let computer = String::from_utf16(computer.get(..len as usize)?).ok()?;
        return local_user_sid(trimmed, &computer, &sid, lookup_account);
    }
    Some(sid)
}

fn local_user_sid(
    account: &str,
    computer: &str,
    domain_sid: &str,
    lookup: impl FnOnce(&str) -> Option<(String, SID_NAME_USE)>,
) -> Option<String> {
    if account.is_empty() || account.contains('\\') || !computer.eq_ignore_ascii_case(account) {
        return None;
    }
    let (sid, kind) = lookup(&format!("{computer}\\{account}"))?;
    let (domain, rid) = sid.rsplit_once('-')?;
    (kind == windows::Win32::Security::SidTypeUser
        && domain == domain_sid
        && rid.parse::<u32>().is_ok())
    .then_some(sid)
}

fn lookup_account(name: &str) -> Option<(String, SID_NAME_USE)> {
    let name_w = wide(name);
    let mut sid_len = 0u32;
    let mut domain_len = 0u32;
    let mut kind = SID_NAME_USE::default();
    let _ = unsafe {
        LookupAccountNameW(
            PCWSTR::null(),
            PCWSTR(name_w.as_ptr()),
            None,
            &mut sid_len,
            None,
            &mut domain_len,
            &mut kind,
        )
    };
    if sid_len == 0 || sid_len > 1024 || domain_len > 1024 {
        return None;
    }
    let mut sid_buf = vec![0u8; sid_len as usize];
    let mut domain_buf = vec![0u16; domain_len as usize];
    unsafe {
        LookupAccountNameW(
            PCWSTR::null(),
            PCWSTR(name_w.as_ptr()),
            Some(PSID(sid_buf.as_mut_ptr().cast())),
            &mut sid_len,
            Some(PWSTR(domain_buf.as_mut_ptr())),
            &mut domain_len,
            &mut kind,
        )
    }
    .ok()?;
    let _ = &domain_buf;
    sid_to_string(PSID(sid_buf.as_ptr() as *mut _)).map(|sid| (sid, kind))
}

fn classify_sid(sid: &str, current_sid: Option<&str>) -> Subject {
    if current_sid.is_some_and(|me| me.eq_ignore_ascii_case(sid)) {
        return Subject::CurrentUser;
    }
    match sid.to_ascii_uppercase().as_str() {
        "S-1-5-18" | "S-1-5-19" | "S-1-5-20" => Subject::SystemService,
        "S-1-1-0" | "S-1-5-4" | "S-1-5-11" | "S-1-5-32-544" | "S-1-5-32-545" => Subject::BroadGroup,
        _ => Subject::OtherUser,
    }
}

fn classify_account(account: &str, current_sid: Option<&str>) -> Option<Subject> {
    if account.trim().is_empty() {
        return None;
    }
    Some(match resolve_account_sid(account) {
        Some(sid) => classify_sid(&sid, current_sid),
        None => Subject::OtherUser,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_name_lookup_only_accepts_the_local_domain_and_a_user() {
        use windows::Win32::Security::{SidTypeGroup, SidTypeUser};
        let lookup = |name: &str| {
            assert_eq!(name, r"PC\pc");
            Some(("S-1-5-21-123-1001".to_owned(), SidTypeUser))
        };
        let domain = "S-1-5-21-123";
        assert_eq!(
            local_user_sid("pc", "PC", domain, lookup).as_deref(),
            Some("S-1-5-21-123-1001")
        );
        assert!(local_user_sid("pc", "PC", "S-1-5-21-456", lookup).is_none());
        assert!(
            local_user_sid("pc", "PC", domain, |_| Some((
                "S-1-5-21-123-1001".into(),
                SidTypeGroup
            )))
            .is_none()
        );
        for account in ["OTHER", r"PC\pc"] {
            assert!(local_user_sid(account, "PC", domain, |_| unreachable!()).is_none());
        }
    }

    #[test]
    fn system_folders_and_invalid_task_paths_are_rejected() {
        assert!(is_system_folder(r"\Microsoft\Windows"));
        assert!(is_system_folder(r"\Microsoft\Windows\Defrag"));
        assert!(is_system_folder(
            r"/microsoft/windows/Shell/CreateObjectTask"
        ));
        assert!(!is_system_folder(r"\Microsoft\Office"));
        assert!(!is_system_folder(r"\GoogleSystem\GoogleUpdater"));
        assert!(!is_system_folder(r"\"));

        assert_eq!(split_task_path(r"\MyTask").unwrap(), ("\\", "MyTask"));
        assert_eq!(
            split_task_path(r"\Vendor\Updater\LogonCheck").unwrap(),
            (r"\Vendor\Updater", "LogonCheck")
        );

        assert!(matches!(
            split_task_path(r"\Microsoft\Windows\Defrag\ScheduledDefrag"),
            Err(ActionError::Refused)
        ));
        for bad in [
            "",
            "\\",
            "MyTask",
            r"\Trailing\",
            r"\A\..\B",
            r"\A//B",
            "\\A\0B",
        ] {
            assert!(split_task_path(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn account_names_with_multibyte_prefixes_are_classified() {
        // An unresolved account also belongs to OtherUser.
        assert_eq!(classify_account("用户审计", None), Some(Subject::OtherUser));
        assert_eq!(resolve_account_sid("s-1-5-18").as_deref(), Some("S-1-5-18"));
    }

    #[test]
    fn scope_classification_separates_current_user_all_users_system_and_other_accounts() {
        let me = Some("S-1-5-21-1000-2000-3000-1001");
        assert_eq!(
            classify_sid("S-1-5-21-1000-2000-3000-1001", me),
            Subject::CurrentUser
        );
        assert_eq!(classify_sid("S-1-5-18", me), Subject::SystemService);
        assert_eq!(classify_sid("S-1-5-32-545", me), Subject::BroadGroup);
        assert_eq!(
            classify_sid("S-1-5-21-1000-2000-3000-1002", me),
            Subject::OtherUser
        );

        // Current user logon + standard run level -> userTask, standard rights suffice.
        assert_eq!(
            classify_scope(
                TriggerSummary {
                    kinds: TriggerSummary::LOGON,
                    current_user_logon: true,
                    ..Default::default()
                },
                PrincipalSummary {
                    subject: Some(Subject::CurrentUser),
                    highest_run_level: false,
                },
            ),
            ("userTask", false)
        );

        // Current user logon + highest privileges -> userTask, requires admin to modify.
        assert_eq!(
            classify_scope(
                TriggerSummary {
                    kinds: TriggerSummary::LOGON,
                    current_user_logon: true,
                    ..Default::default()
                },
                PrincipalSummary {
                    subject: Some(Subject::CurrentUser),
                    highest_run_level: true,
                },
            ),
            ("userTask", true)
        );

        // SYSTEM principal -> systemTask, requires admin.
        assert_eq!(
            classify_scope(
                TriggerSummary {
                    kinds: TriggerSummary::BOOT,
                    ..Default::default()
                },
                PrincipalSummary {
                    subject: Some(Subject::SystemService),
                    highest_run_level: true,
                },
            ),
            ("systemTask", true)
        );

        // Boot or unscoped logon -> commonTask, requires admin.
        assert_eq!(
            classify_scope(
                TriggerSummary {
                    kinds: TriggerSummary::LOGON,
                    any_user_logon: true,
                    ..Default::default()
                },
                PrincipalSummary {
                    subject: Some(Subject::CurrentUser),
                    highest_run_level: false,
                },
            ),
            ("commonTask", true)
        );

        // Another user's task -> otherTask, requires admin.
        assert_eq!(
            classify_scope(
                TriggerSummary {
                    kinds: TriggerSummary::LOGON,
                    other_user_logon: true,
                    ..Default::default()
                },
                PrincipalSummary {
                    subject: Some(Subject::OtherUser),
                    highest_run_level: false,
                },
            ),
            ("otherTask", true)
        );

        // A time-triggered current-user task -> userTask, standard rights suffice.
        assert_eq!(
            classify_scope(
                TriggerSummary {
                    kinds: TriggerSummary::TIME,
                    ..Default::default()
                },
                PrincipalSummary {
                    subject: Some(Subject::CurrentUser),
                    highest_run_level: false,
                },
            ),
            ("userTask", false)
        );
    }

    #[test]
    fn exec_action_strips_nested_quotes_from_the_program_only() {
        let dir = std::env::temp_dir().join(format!("Argus quoted task {}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("Contoso Agent.exe");
        std::fs::write(&file, []).unwrap();
        let path = file.to_str().unwrap();
        let args = r#"--name "Contoso Agent""#;
        let results = [1, 2, 3].map(|count| {
            let quotes = "\"".repeat(count);
            resolve_exec_command(&format!(" {quotes}{path}{quotes} "), args, "")
        });
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        for result in results {
            let (command, exe) = result.unwrap();
            assert_eq!(exe.as_deref(), Some(path));
            assert_eq!(command, format!(r#""{path}" {args}"#));
        }

        let (_, exe) =
            resolve_exec_command(r#"""%SystemRoot%\System32\cmd.exe"""#, "", "").unwrap();
        assert!(Path::new(&exe.unwrap()).is_file());
        let many_quotes = "\"".repeat(40);
        for empty in ["", " \t", "\"", "\"\"", "\" \" \"", &many_quotes] {
            assert!(resolve_exec_command(empty, args, "").is_none());
        }
    }

    #[test]
    fn exec_action_uses_its_working_directory_before_system32() {
        // Read a real Exec action without registering or running a task.
        let (_apartment, service) = connect().unwrap();
        let definition = unsafe { service.NewTask(0) }.unwrap();
        let actions = unsafe { definition.Actions() }.unwrap();
        let action = unsafe { actions.Create(TASK_ACTION_EXEC) }.unwrap();
        let exec = action.cast::<IExecAction>().unwrap();
        let name = format!("Argus task {}", std::process::id());
        let dir = std::path::PathBuf::from(std::env::var_os("TEMP").unwrap()).join(&name);
        let file = dir.join("cmd.exe");
        unsafe {
            exec.SetPath(&BSTR::from("cmd.exe")).unwrap();
            exec.SetArguments(&BSTR::from("/c exit")).unwrap();
            exec.SetWorkingDirectory(&BSTR::from(dir.to_str().unwrap()))
                .unwrap();
        }

        std::fs::create_dir(&dir).unwrap();
        std::fs::write(&file, []).unwrap();
        let task = read_first_exec_action(&definition);
        let wd = dir.to_str().unwrap();
        let without_extension = resolve_exec_command("cmd", "", wd);
        let quoted_name = resolve_exec_command(r#"""cmd.exe"""#, "", wd);
        let system_cmd = super::super::expand(r"%SystemRoot%\System32\cmd.exe");
        let absolute = resolve_exec_command(&system_cmd, "", wd);
        // Task Scheduler finds nothing in a quoted working directory, or in
        // one written with environment variables.
        let quoted_dir = resolve_exec_command("cmd.exe", "", &format!("\"{wd}\""));
        let variable_dir = resolve_exec_command("cmd.exe", "", &format!(r"%TEMP%\{name}"));
        let run = super::super::exe_from_command("cmd.exe /c exit");
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&dir).unwrap();

        let (command, exe) = task.unwrap();
        assert_eq!(exe.as_deref(), file.to_str());
        assert_eq!(command, format!(r#""{}" /c exit"#, file.display()));
        for result in [without_extension, quoted_name] {
            assert_eq!(result.unwrap().1.as_deref(), file.to_str());
        }
        let fallback = resolve_exec_command("cmd.exe", "", wd);
        for result in [absolute, quoted_dir, variable_dir, fallback] {
            assert_eq!(result.unwrap().1.as_deref(), Some(system_cmd.as_str()));
        }
        assert_eq!(run.as_deref(), Some(system_cmd.as_str()));
    }

    #[test]
    fn missing_task_program_does_not_pick_up_a_file_in_argus_current_directory() {
        let cwd = std::env::current_dir().unwrap();
        let dir = cwd.join("Contoso Missing");
        let (_, exe) = resolve_exec_command("Cargo.toml", "", dir.to_str().unwrap()).unwrap();
        assert_eq!(exe.as_deref(), dir.join("Cargo.toml").to_str());
    }

    #[test]
    fn exec_action_adds_exe_but_does_not_look_for_subfolders_in_the_working_directory() {
        let root = std::env::var("SystemRoot").unwrap();
        let cmd = format!(r"{root}\System32\cmd.exe");
        let (_, exe) = resolve_exec_command(&format!(r"{root}\System32\cmd"), "", "").unwrap();
        assert_eq!(exe.as_deref(), Some(cmd.as_str()));
        // Task Scheduler does not run `System32\cmd.exe` from the Windows
        // folder: the path stays as written, relative and not found.
        let (_, exe) = resolve_exec_command(r"System32\cmd.exe", "", &root).unwrap();
        assert_eq!(exe.as_deref(), Some(r"System32\cmd.exe"));
    }

    #[test]
    fn exec_action_with_arguments_in_a_bare_program_still_splits_them() {
        let system_cmd = super::super::expand(r"%SystemRoot%\System32\cmd.exe");
        let (command, exe) = resolve_exec_command("cmd.exe /c exit", "", "").unwrap();
        assert_eq!(exe.as_deref(), Some(system_cmd.as_str()));
        assert!(command.ends_with("/c exit"));
    }

    #[test]
    fn exec_action_with_tab_separates_the_program_from_arguments() {
        let (_, exe) = resolve_exec_command("C:\\Contoso\\Missing.exe\t/arg", "", "").unwrap();
        assert_eq!(exe.as_deref(), Some(r"C:\Contoso\Missing.exe"));
    }

    #[test]
    fn exec_action_keeps_the_whole_path_of_a_missing_unquoted_program() {
        for (path, args) in [
            (r"C:\Contoso Missing\tool.exe", "--minimized"),
            (r"C:\Contoso Missing\tool.exe --minimized", ""),
        ] {
            let (command, exe) = resolve_exec_command(path, args, "").unwrap();
            assert_eq!(command, r"C:\Contoso Missing\tool.exe --minimized");
            assert_eq!(exe.as_deref(), Some(r"C:\Contoso Missing\tool.exe"));
        }
    }

    #[test]
    fn repeated_program_descriptions_show_the_task_names() {
        let task = |entry: &str, name: &str| StartupItem {
            entry: entry.into(),
            name: name.into(),
            description: Some(name.into()),
            ..Default::default()
        };
        let mut items = [
            task(r"\Git\Hourly", "Git"),
            task(r"\Other", "Updater"),
            task(r"\Git\Daily", "Git"),
        ];
        distinguish_tasks(&mut items);
        assert_eq!(items[0].name, "Hourly");
        assert_eq!(items[1].name, "Updater");
        assert_eq!(items[2].name, "Daily");
        assert_eq!(items[2].description.as_deref(), Some("Git"));
        assert_eq!(items[2].entry, r"\Git\Daily");
        let mut aliases = [
            task(r"\B\Sync", "Agent"),
            task(r"\A\Sync", "Agent"),
            task(r"\Single", "Sync (1)"),
        ];
        distinguish_tasks(&mut aliases);
        assert_eq!(aliases[0].name, "Sync (3)");
        assert_eq!(aliases[1].name, "Sync (2)");
        assert_eq!(aliases[2].name, "Sync (1)");
        assert_eq!(aliases[0].entry, r"\B\Sync");
    }

    #[test]
    fn exec_actions_and_names_keep_script_task_titles_and_program_descriptions() {
        let (cmd, exe) =
            resolve_exec_command(r#""C:\Program Files\Contoso\agent.exe""#, "--minimized", "")
                .unwrap();
        assert_eq!(cmd, r#""C:\Program Files\Contoso\agent.exe" --minimized"#);
        assert_eq!(exe.as_deref(), Some(r"C:\Program Files\Contoso\agent.exe"));

        // Script hosts keep the scheduled task's own name instead of "Windows PowerShell".
        assert_eq!(
            task_display_name(
                "MountWorkDrive",
                Some("Windows PowerShell"),
                Some(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
            ),
            "MountWorkDrive"
        );
        assert_eq!(
            task_display_name(
                "ContosoUpdaterTaskMachine",
                Some("Contoso Updater"),
                Some(r"C:\Program Files\Contoso\Updater.exe"),
            ),
            "Contoso Updater"
        );
        assert_eq!(
            task_display_name("CustomRustTool", None, Some(r"D:\bin\tool.exe")),
            "CustomRustTool"
        );
    }

    #[test]
    fn current_user_logon_task_round_trips_through_list_toggle_and_delete() {
        use windows::Win32::System::TaskScheduler::{
            ITaskFolder, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN,
        };

        let sid = current_user_sid().expect("current user SID");
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let task_name = format!("ArgusStartupTest-{}-{nanos}", std::process::id());
        let full_path = format!("\\{task_name}");

        let (_apartment, service) = connect().expect("connect TaskScheduler");
        let root = unsafe { service.GetFolder(&BSTR::from("\\")) }.expect("root folder");

        struct TaskCleanup {
            folder: ITaskFolder,
            name: String,
        }
        impl Drop for TaskCleanup {
            fn drop(&mut self) {
                unsafe {
                    let _ = self.folder.DeleteTask(&BSTR::from(self.name.as_str()), 0);
                }
            }
        }
        let _cleanup = TaskCleanup {
            folder: root.clone(),
            name: task_name.clone(),
        };

        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{sid}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{sid}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <Enabled>false</Enabled>
    <Hidden>true</Hidden>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>C:\Windows\System32\cmd.exe</Command>
      <Arguments>/c exit</Arguments>
    </Exec>
  </Actions>
</Task>"#
        );

        unsafe {
            root.RegisterTask(
                &BSTR::from(task_name.as_str()),
                &BSTR::from(xml.as_str()),
                TASK_CREATE_OR_UPDATE.0,
                &VARIANT::default(),
                &VARIANT::default(),
                TASK_LOGON_INTERACTIVE_TOKEN,
                &VARIANT::default(),
            )
        }
        .expect("register temporary current-user task");

        let meta = MetaStore::new();
        let items = super::super::list(&meta);
        let found = items
            .iter()
            .find(|item| item.entry == full_path)
            .expect("temporary logon task listed in startup::list");
        assert_eq!(found.location, "userTask");
        assert_eq!(found.triggers, ["logon"]);
        assert!(!found.machine);
        assert!(!found.enabled);
        assert_eq!(found.name, task_name);
        assert!(found.exists);

        // No built-in `\Microsoft\Windows\*` task ever leaks into the list.
        assert!(items.iter().all(|item| {
            !item
                .entry
                .to_ascii_lowercase()
                .starts_with(r"\microsoft\windows\")
        }));

        // Standard privileges can enable, disable, and delete the current user's own task.
        super::super::set_enabled(&found.id, true).expect("enable own task");
        super::super::set_enabled(&found.id, false).expect("disable own task");
        super::super::delete(&found.id).expect("delete own task");
        assert!(matches!(
            super::super::delete(&found.id),
            Err(ActionError::NotFound)
        ));
    }

    #[test]
    fn current_user_time_triggered_task_is_listed() {
        use windows::Win32::System::TaskScheduler::{
            ITaskFolder, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN,
        };

        let sid = current_user_sid().expect("current user SID");
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let task_name = format!("ArgusStartupTimeTest-{}-{nanos}", std::process::id());
        let full_path = format!("\\{task_name}");

        let (_apartment, service) = connect().expect("connect TaskScheduler");
        let root = unsafe { service.GetFolder(&BSTR::from("\\")) }.expect("root folder");

        struct TaskCleanup {
            folder: ITaskFolder,
            name: String,
        }
        impl Drop for TaskCleanup {
            fn drop(&mut self) {
                unsafe {
                    let _ = self.folder.DeleteTask(&BSTR::from(self.name.as_str()), 0);
                }
            }
        }
        let _cleanup = TaskCleanup {
            folder: root.clone(),
            name: task_name.clone(),
        };

        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <TimeTrigger>
      <StartBoundary>2025-01-01T00:00:00</StartBoundary>
      <Enabled>true</Enabled>
    </TimeTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{sid}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <Enabled>false</Enabled>
    <Hidden>true</Hidden>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>C:\Windows\System32\cmd.exe</Command>
      <Arguments>/c exit</Arguments>
    </Exec>
  </Actions>
</Task>"#
        );

        unsafe {
            root.RegisterTask(
                &BSTR::from(task_name.as_str()),
                &BSTR::from(xml.as_str()),
                TASK_CREATE_OR_UPDATE.0,
                &VARIANT::default(),
                &VARIANT::default(),
                TASK_LOGON_INTERACTIVE_TOKEN,
                &VARIANT::default(),
            )
        }
        .expect("register temporary time-triggered task");

        let meta = MetaStore::new();
        let items = super::super::list(&meta);
        let found = items
            .iter()
            .find(|item| item.entry == full_path)
            .expect("time-triggered task listed in startup::list");
        assert_eq!(found.location, "userTask");
        assert_eq!(found.triggers, ["time"]);
        assert!(!found.machine);
        // The task is registered disabled, with a one-time trigger in the
        // past, so it never runs even if the test is killed before cleanup;
        // only the trigger's own Enabled decides whether it is listed.
        assert!(!found.enabled);
    }
}

#[cfg(test)]
mod fuzz {
    use super::*;

    /// The definition of a task, which any program may register for its user:
    /// read by Task Scheduler's own parser, never registered.
    #[test]
    fn fuzz_task_definitions() {
        let xml = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled><Delay>PT5M</Delay></LogonTrigger>
    <BootTrigger/>
    <TimeTrigger><StartBoundary>2026-12-04T14:32:05</StartBoundary><Repetition><Interval>PT1H</Interval></Repetition></TimeTrigger>
    <CalendarTrigger><StartBoundary>2026-12-04T14:32:05</StartBoundary><ScheduleByWeek><WeeksInterval>1</WeeksInterval><DaysOfWeek><Monday/></DaysOfWeek></ScheduleByWeek></CalendarTrigger>
  </Triggers>
  <Principals><Principal id="Author"><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings><Enabled>true</Enabled><Hidden>true</Hidden></Settings>
  <Actions Context="Author">
    <Exec><Command>"C:\Program Files\Contoso\agent.exe"</Command><Arguments>--name "a &amp; b" %TEMP%</Arguments><WorkingDirectory>C:\Contoso</WorkingDirectory></Exec>
    <ComHandler><ClassId>{00000000-0000-0000-0000-000000000000}</ClassId></ComHandler>
  </Actions>
</Task>"#;
        let (_apartment, service) = connect().unwrap();
        let read = |xml: &str| {
            let definition = unsafe { service.NewTask(0) }.ok()?;
            unsafe { definition.SetXmlText(&BSTR::from(xml)) }.ok()?;
            let triggers = read_triggers(&definition, None)?;
            // Their paths are not looked for: some would be on a network.
            Some((
                triggers.kinds(),
                exec_actions(&definition)?.collect::<Vec<_>>(),
            ))
        };
        let (kinds, actions) = read(xml).expect("the seed is a task");
        assert_eq!(kinds, ["boot", "logon", "time", "weekly"]);
        assert_eq!(actions.len(), 1);
        argus_fuzz::Fuzz::new("core-task-definitions", [xml])
            .words(&[
                "<Exec>",
                "</Exec>",
                "<Command>",
                "</Command>",
                "<Triggers/>",
                "<Actions/>",
                "<LogonTrigger/>",
                "<BootTrigger/>",
                "&amp;",
                "&#0;",
                "&#x10FFFF;",
                "<![CDATA[",
                "]]>",
            ])
            .run(|input| {
                std::hint::black_box(read(&String::from_utf8_lossy(input)));
            });
    }
}
