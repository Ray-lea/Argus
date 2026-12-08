//! Non-system scheduled tasks with logon or boot triggers, enumerated through
//! the Task Scheduler COM API (`ITaskService`) so the Startup page covers
//! persistence entries like a streamlined Autoruns.

use std::collections::HashSet;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, VARIANT_BOOL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    GetTokenInformation, LookupAccountNameW, PSID, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::TaskScheduler::{
    IActionCollection, IExecAction, ILogonTrigger, IPrincipal, IRegisteredTask, ITaskDefinition,
    ITaskService, ITriggerCollection, TASK_ACTION_EXEC, TASK_ACTION_TYPE, TASK_ENUM_HIDDEN,
    TASK_RUNLEVEL_HIGHEST, TASK_RUNLEVEL_TYPE, TASK_TRIGGER_BOOT, TASK_TRIGGER_LOGON,
    TASK_TRIGGER_TYPE2, TaskScheduler,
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

struct Apartment(bool);

impl Apartment {
    fn new() -> Self {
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
    has_boot: bool,
    has_logon: bool,
    any_user_logon: bool,
    current_user_logon: bool,
    other_user_logon: bool,
}

impl TriggerSummary {
    fn matches_startup(self) -> bool {
        self.has_boot || self.has_logon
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

    out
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
        if kind == TASK_TRIGGER_BOOT {
            summary.has_boot = true;
        } else if kind == TASK_TRIGGER_LOGON {
            summary.has_logon = true;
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
    } else if triggers.has_boot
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
    let actions: IActionCollection = unsafe { definition.Actions() }.ok()?;
    let mut count = 0i32;
    unsafe { actions.Count(&mut count) }.ok()?;
    for index in 1..=count {
        let Ok(action) = (unsafe { actions.get_Item(index) }) else {
            continue;
        };
        let mut kind = TASK_ACTION_TYPE::default();
        if unsafe { action.Type(&mut kind) }.is_err() || kind != TASK_ACTION_EXEC {
            continue;
        }
        let Ok(exec) = action.cast::<IExecAction>() else {
            continue;
        };
        let mut raw_path = BSTR::new();
        let mut raw_args = BSTR::new();
        let mut raw_work = BSTR::new();
        if unsafe { exec.Path(&mut raw_path) }.is_err() {
            continue;
        }
        let _ = unsafe { exec.Arguments(&mut raw_args) };
        let _ = unsafe { exec.WorkingDirectory(&mut raw_work) };
        if let Some(resolved) = resolve_exec_command(
            &raw_path.display().to_string(),
            &raw_args.display().to_string(),
            &raw_work.display().to_string(),
        ) {
            return Some(resolved);
        }
    }
    None
}

fn resolve_exec_command(
    raw_path: &str,
    raw_args: &str,
    raw_working_dir: &str,
) -> Option<(String, Option<String>)> {
    let expanded_path = super::expand(raw_path.trim());
    if expanded_path.is_empty() {
        return None;
    }
    let expanded_args = super::expand(raw_args.trim());
    let expanded_work = super::expand(raw_working_dir.trim());
    let unquoted = expanded_path
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(&expanded_path)
        .trim();
    if unquoted.is_empty() {
        return None;
    }
    // A bare name that System32 and PATH do not resolve may live in the task's
    // working directory, which Task Scheduler documents as the directory that
    // contains the executable.
    let in_working_dir = |program: &str| {
        super::program_in_working_dir(program, Some(&expanded_work), |file| file.is_file())
    };

    // If the unquoted `<Command>` already names an existing file or contains no
    // separators, treat the whole `<Command>` as the executable; otherwise split
    // embedded arguments the way `CreateProcess` does.
    if !unquoted.contains([' ', '\t']) || Path::new(unquoted).is_file() {
        let resolved = if !unquoted.contains('\\') && !unquoted.contains('/') {
            let searched = super::exe_from_command(unquoted).unwrap_or_else(|| unquoted.to_owned());
            if Path::new(&searched).is_file() {
                searched
            } else {
                in_working_dir(unquoted).unwrap_or(searched)
            }
        } else {
            unquoted.to_owned()
        };
        let command = if expanded_args.is_empty() {
            format!("\"{resolved}\"")
        } else {
            format!("\"{resolved}\" {expanded_args}")
        };
        return Some((command, Some(resolved)));
    }

    let exe = super::exe_from_command(&expanded_path).map(|exe| {
        if Path::new(&exe).is_file() {
            exe
        } else {
            in_working_dir(&exe).unwrap_or(exe)
        }
    });
    let combined = if expanded_args.is_empty() {
        expanded_path
    } else {
        format!("{expanded_path} {expanded_args}")
    };
    Some((combined, exe))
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

    let name_w = wide(trimmed);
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
    sid_to_string(PSID(sid_buf.as_ptr() as *mut _))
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
                    has_logon: true,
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
                    has_logon: true,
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
                    has_boot: true,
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
                    has_logon: true,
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
                    has_logon: true,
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
    }

    #[test]
    fn exec_action_with_tab_separates_the_program_from_arguments() {
        let (_, exe) = resolve_exec_command("C:\\Contoso\\Missing.exe\t/arg", "", "").unwrap();
        assert_eq!(exe.as_deref(), Some(r"C:\Contoso\Missing.exe"));
    }

    #[test]
    fn exec_action_in_its_working_directory_is_not_missing() {
        let dir = std::env::temp_dir().join(format!("argus-startup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("ArgusStartupProbe.exe");
        std::fs::write(&exe, []).unwrap();
        let (command, path) =
            resolve_exec_command("ArgusStartupProbe", "", &dir.to_string_lossy()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(path.as_deref(), Some(exe.to_string_lossy().as_ref()));
        assert_eq!(command, format!("\"{}\"", exe.display()));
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
}
