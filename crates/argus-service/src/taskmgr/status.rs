use std::path::Path;
#[cfg(test)]
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::errors::{
    ConflictDebugger, ConflictFound, ConflictKind, TaskmgrDetail, TaskmgrError, TaskmgrState,
    deserialize_taskmgr_detail,
};
use super::probe;
use super::registry;
use super::state::{Journal, Observation, Phase, Result, Store, Value};
use super::{LAUNCHER, RECOVER, machine, replacement, valid_image};
use crate::security;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    pub state: TaskmgrState,
    pub can_enable: bool,
    pub can_restore: bool,
    pub recovery_path: String,
    #[serde(deserialize_with = "deserialize_taskmgr_detail")]
    pub detail: TaskmgrDetail,
    /// What a conflict consists of, in fixed words for the log.
    #[serde(skip)]
    found: Option<String>,
    /// A self-test left its entry or files behind.
    #[serde(skip)]
    leftovers: bool,
    /// The version of the interface copy an enabled replacement starts, when
    /// it is older than this build.
    #[serde(skip)]
    older: Option<String>,
}

impl Status {
    /// For the diagnostic log: never the detail, which can hold paths.
    pub fn summary(&self) -> String {
        let mut text = self.state.to_string();
        if let Some(found) = &self.found {
            text += &format!(" ({found})");
        }
        if let Some(version) = &self.older {
            text += &format!("; the interface copy is version {version}");
        }
        if self.leftovers {
            text += "; self-test leftovers present";
        }
        text
    }

    /// The entry holds what Argus will not overwrite: say what it is.
    fn conflict(&mut self, kind: ConflictKind, ours: &Value) {
        self.state = TaskmgrState::Conflict;
        let found = registry::describe(registry::KEY).ok();
        let structured = found.as_ref().and_then(|found| conflict_found(found, ours));
        self.detail = TaskmgrDetail::Conflict {
            reason: kind,
            found: structured,
        };
        if let Some(found) = &found {
            self.found = Some(found_log(found, ours)).filter(|log| !log.is_empty());
        }
    }
}

/// The text of a string value, without its terminating NULs.
fn value_text(value: &Value) -> Option<String> {
    let (pairs, []) = value.bytes.as_chunks::<2>() else {
        return None;
    };
    if !matches!(value.kind, 1 | 2) {
        return None;
    }
    let units: Vec<u16> = pairs.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
    Some(
        String::from_utf16_lossy(&units)
            .trim_end_matches('\0')
            .to_owned(),
    )
}

/// Structured conflict description for the window. Argus's own value is no
/// news there; what was added beside it is.
pub(super) fn conflict_found(found: &registry::Found, ours: &Value) -> Option<ConflictFound> {
    let debugger = found
        .debugger
        .as_ref()
        .filter(|value| *value != ours)
        .map(|value| match value_text(value) {
            Some(text) if text.is_empty() => ConflictDebugger::Empty,
            Some(text) => {
                let value = if text.chars().count() > 200 {
                    text.chars().take(200).chain(Some('…')).collect()
                } else {
                    text
                };
                ConflictDebugger::Value { value }
            }
            None => ConflictDebugger::NonText,
        });
    if debugger.is_none() && !found.use_filter && found.subkey_count == 0 {
        return None;
    }
    Some(ConflictFound {
        debugger,
        use_filter: found.use_filter,
        subkey_count: found.subkey_count,
        subkeys: found.subkeys.clone(),
    })
}

/// What a conflicting entry holds, for the log: fixed words, never a value.
pub(super) fn found_log(found: &registry::Found, ours: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(value) = &found.debugger {
        let debugger = if value == ours {
            "Debugger names the Argus launcher"
        } else {
            match value_text(value) {
                Some(text) if text.is_empty() => "Debugger is empty",
                Some(_) => "Debugger differs from the current Argus configuration",
                None => "Debugger is not text",
            }
        };
        parts.push(debugger.to_string());
    }
    if found.use_filter {
        parts.push("UseFilter value".to_string());
    }
    if found.subkey_count > 0 {
        let perf = found
            .subkeys
            .iter()
            .any(|name| name.eq_ignore_ascii_case("PerfOptions"));
        parts.push(format!(
            "{} subkey{}{}",
            found.subkey_count,
            if found.subkey_count == 1 { "" } else { "s" },
            if perf { ", PerfOptions among them" } else { "" }
        ));
    }
    parts.join("; ")
}

/// Where an enable or restore stopped; fixed names for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    /// Rights, account, lock, an earlier record or another configuration.
    Check,
    /// The launcher, recovery program and interface copy.
    Prepare,
    /// Removing what an earlier self-test left.
    ProbeLeftover,
    /// The self-test's record and test program.
    ProbeFiles,
    /// Loading and running the standalone test program.
    ProbeStart,
    /// The debug start that bypasses IFEO.
    ProbeBypass,
    /// Removing the self-test's entry and files afterwards.
    ProbeCleanup,
    /// The interface readiness check as the account that asked.
    Interface,
    /// The recovery record and taskmgr.exe's Debugger value.
    Commit,
    Restore,
    /// Starting the maintenance helper and waiting for it.
    Helper,
}

impl Step {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Prepare => "file preparation",
            Self::ProbeLeftover => "earlier self-test cleanup",
            Self::ProbeFiles => "self-test files",
            Self::ProbeStart => "self-test normal start",
            Self::ProbeBypass => "self-test debug start",
            Self::ProbeCleanup => "self-test cleanup",
            Self::Interface => "interface check",
            Self::Commit => "taskmgr.exe entry",
            Self::Restore => "restore",
            Self::Helper => "maintenance helper",
        }
    }
}

/// What the DACL check establishes after an administrator's IFEO call fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cause {
    /// The DACL permits the checked access; the reason for refusal is unknown.
    Blocked,
    /// The DACL does not permit the access required by the failed call.
    Permissions,
}

impl Cause {
    pub(super) fn log(self) -> &'static str {
        match self {
            Self::Blocked => {
                "; the key DACL permits the checked access; refusal reason undetermined"
            }
            Self::Permissions => "; the key DACL does not permit the checked access",
        }
    }
}

/// Adds why an administrator's IFEO change was refused to its error.
pub(super) fn explain(error: TaskmgrError, cause: Option<Cause>) -> TaskmgrError {
    match cause {
        Some(cause) => TaskmgrError::RefusedWithCause {
            error: Box::new(error),
            cause,
        },
        None => error,
    }
}

/// A failed enable or restore. The maintenance helper hands it to the window
/// in `ERROR_FILE`; the window renders `error`, and only the fixed step,
/// cause and classifications reach the log (`log`). Functions return it boxed:
/// it is too large to be the error of a `Result`. The file is the same either
/// way, as serde writes a box as its contents.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Failure {
    pub step: Step,
    pub error: TaskmgrError,
    pub(super) cause: Option<Cause>,
    pub(super) registry: Option<registry::OsError>,
    /// Files stayed: the cleanup error.
    pub(super) kept: Option<Box<TaskmgrError>>,
    pub(super) kept_registry: Option<registry::OsError>,
    pub(super) kept_cause: Option<Cause>,
    /// The replacement's state, when the action is not allowed in it.
    #[serde(skip)]
    pub(super) state: Option<TaskmgrState>,
    /// Observed by the caller after the helper exits, never read from its report.
    #[serde(skip)]
    pub(super) exit_code: Option<u32>,
}

impl Failure {
    pub(super) fn new(step: Step, error: TaskmgrError) -> Self {
        Self {
            step,
            error,
            cause: None,
            registry: None,
            kept: None,
            kept_registry: None,
            kept_cause: None,
            state: None,
            exit_code: None,
        }
    }

    pub(super) fn refused(step: Step, error: TaskmgrError, cause: Option<Cause>) -> Self {
        Self {
            cause,
            ..Self::new(step, explain(error, cause))
        }
    }

    pub(super) fn exited(code: u32, reported: Option<Self>) -> Self {
        let mut failure = reported
            .unwrap_or_else(|| Self::new(Step::Helper, TaskmgrError::HelperExited { code }));
        failure.exit_code = Some(code);
        failure
    }

    /// The self-test failed, and so did its cleanup: artifacts stay.
    pub(super) fn kept(self, cleanup: Failure) -> Self {
        let cleanup_error = cleanup.error.clone();
        Self {
            error: TaskmgrError::ProbeKept {
                error: Box::new(self.error),
                cleanup: Box::new(cleanup.error),
            },
            kept: Some(Box::new(cleanup_error)),
            kept_registry: cleanup.registry,
            kept_cause: cleanup.cause,
            ..self
        }
    }

    /// For the diagnostic log: fixed words and Windows error codes, never
    /// arbitrary text or paths.
    pub fn log(&self) -> String {
        let mut line = match self.state {
            Some(state) => format!("at {}: not allowed while {state}", self.step.name()),
            None => format!("at {}: {}", self.step.name(), self.error.diagnostic()),
        };
        if let Some(error) = self.registry {
            line += &format!("; {}", error.log());
        }
        if let Some(cause) = self.cause {
            line += cause.log();
        }
        if let Some(code) = self.exit_code {
            line += &format!("; helper_exit=0x{code:08X}");
        }
        if let Some(kept) = &self.kept {
            line += &format!("; self-test artifacts kept ({}", kept.diagnostic());
            if let Some(error) = self.kept_registry {
                line += &format!("; {}", error.log());
            }
            if let Some(cause) = self.kept_cause {
                line += cause.log();
            }
            line += ")";
        }
        line
    }
}

pub fn status() -> Result<Status> {
    let mut machine = machine()?;
    let live = machine.observe()?;
    let mut status = Status {
        state: TaskmgrState::Disabled,
        can_enable: false,
        can_restore: false,
        recovery_path: machine.dir.join(RECOVER).to_string_lossy().into_owned(),
        detail: TaskmgrDetail::Native,
        found: None,
        leftovers: false,
        older: None,
    };
    let ours = replacement(&machine.dir);
    status.can_restore = live.debugger.as_ref() == Some(&ours);
    let protected = (|| {
        let parent_dir = machine.dir.parent().ok_or(87u32)?;
        let parent = security::protect_directory(parent_dir, &machine.dir)?;
        let dir = pin_folder(&machine.dir, &live, crate::registration::is_registered)?;
        Ok::<_, u32>((parent, dir))
    })();
    let _pins = match protected {
        Ok(pins) => pins,
        Err(error) => {
            if live.debugger.as_ref() == Some(&ours) {
                status.state = TaskmgrState::RecoveryNeeded;
                status.can_restore = true;
                status.detail = if matches!(error, 2 | 3) {
                    TaskmgrDetail::RecordMissing
                } else {
                    TaskmgrDetail::UnsafeRecovery
                };
            } else if live.debugger.is_some() || live.filtered {
                status.conflict(ConflictKind::Conflict, &ours);
            } else {
                status.detail = if !matches!(error, 2 | 3) {
                    TaskmgrDetail::Service {
                        issue: crate::util::issue(error, Some(&machine.dir)),
                    }
                } else if crate::registration::is_registered() {
                    // Registered, its folder gone: not a service to install.
                    TaskmgrDetail::ServiceDamaged
                } else {
                    TaskmgrDetail::NeedsService
                };
            }
            return Ok(status);
        }
    };
    status.leftovers = machine.dir.join(probe::RECORD).exists();
    let installed = machine.dir.join("owner.sid").exists();
    let authorized = if installed {
        match crate::owner::owner(&machine.dir) {
            Ok(owner) => {
                owner
                    == security::current_sid()
                        .map_err(|code| TaskmgrError::service_code(code, Some(&machine.dir)))?
            }
            Err(_) if status.can_restore => {
                status.state = TaskmgrState::RecoveryNeeded;
                status.detail = TaskmgrDetail::UnsafeRecovery;
                return Ok(status);
            }
            Err(error) => return Err(TaskmgrError::service_code(error, Some(&machine.dir))),
        }
    } else {
        false
    };
    let journal = match machine.load() {
        Ok(journal) => journal,
        Err(_) if live.debugger.as_ref() == Some(&ours) => {
            status.state = TaskmgrState::RecoveryNeeded;
            status.can_restore = true;
            status.detail = TaskmgrDetail::UnsafeRecovery;
            return Ok(status);
        }
        // As if there were none: the next maintenance deletes it
        // (`follow::settle_record`).
        Err(error) if nothing_to_restore(&error, &live) => None,
        Err(error) => return Err(error),
    };
    if let Some(journal) = &journal {
        status.state = journal_state(journal, &live);
        if matches!(
            status.state,
            TaskmgrState::Enabled | TaskmgrState::RecoveryNeeded
        ) {
            status.detail = if status.state == TaskmgrState::Enabled {
                status.older = older_interface(&machine.dir, &journal.image);
                match &status.older {
                    Some(version) => TaskmgrDetail::EnabledOlder {
                        version: version.clone(),
                    },
                    None => TaskmgrDetail::Enabled,
                }
            } else {
                TaskmgrDetail::Interrupted
            };
            return Ok(status);
        }
        if status.state == TaskmgrState::Conflict {
            status.conflict(ConflictKind::Modified, &ours);
            return Ok(status);
        }
        if status.state == TaskmgrState::Revoked {
            status.detail = TaskmgrDetail::Revoked;
        }
    } else if live.debugger.as_ref() == Some(&ours) {
        status.state = TaskmgrState::RecoveryNeeded;
        status.can_restore = true;
        status.detail = TaskmgrDetail::RecordMissing;
        return Ok(status);
    }
    if live.debugger.is_some() || live.filtered {
        status.conflict(ConflictKind::Conflict, &ours);
    } else if !installed {
        // Without the authorization record: removed, or registered still
        // and damaged, which the service's own state says. The folder may
        // also be there for administrator startup or the sensor driver's
        // setup alone, holding nothing of a replacement.
        status.detail = if crate::registration::is_registered() {
            TaskmgrDetail::ServiceDamaged
        } else if journal.is_some() || machine.dir.join(LAUNCHER).exists() {
            TaskmgrDetail::ServiceRemoved
        } else {
            TaskmgrDetail::NeedsService
        };
    } else if cfg!(debug_assertions) {
        status.detail = TaskmgrDetail::DevBuild;
    } else if !authorized {
        status.detail = TaskmgrDetail::OtherAccount;
    } else {
        status.can_enable = true;
    }
    Ok(status)
}

/// The version of the interface copy an enabled replacement starts, when it
/// is older than this build: an update did not reach it (a portable Argus
/// replaced by hand, or an installer that could not refresh the replacement).
pub(super) fn older_interface(dir: &Path, image: &str) -> Option<String> {
    if !valid_image(image) {
        return None;
    }
    let copy = image_version(&dir.join(image))?;
    older(copy, crate::VERSION).then(|| format!("{}.{}.{}", copy.0, copy.1, copy.2))
}

/// Whether `copy` comes before `current` (a version string such as 0.2.0 or
/// 0.2.0-beta.1); the pre-release part does not count.
pub(crate) fn older(copy: (u32, u32, u32), current: &str) -> bool {
    let mut parts = current
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|part| part.parse::<u32>().ok());
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(Some(major)), Some(Some(minor)), Some(Some(patch)), None) => {
            copy < (major, minor, patch)
        }
        _ => false,
    }
}

/// Major, minor and patch from an executable's version resource.
pub(crate) fn image_version(path: &Path) -> Option<(u32, u32, u32)> {
    crate::pe_version::major_minor_patch(path)
}

/// Whether the replacement is on and whole: a finished enable whose value
/// taskmgr.exe's entry still holds, unfiltered. `status` calls it enabled.
pub(super) fn whole(journal: &Journal, live: &Observation) -> bool {
    journal_state(journal, live) == TaskmgrState::Enabled
}

/// Compare the durable record with the current entry without changing either.
/// An active record whose entry returned to its original value preserves the
/// evidence of an external restore until an explicit maintenance action.
pub(super) fn journal_state(journal: &Journal, live: &Observation) -> TaskmgrState {
    if !live.filtered && live.debugger.as_ref() == Some(&journal.replacement) {
        if journal.phase == Phase::Active {
            TaskmgrState::Enabled
        } else {
            TaskmgrState::RecoveryNeeded
        }
    } else if *live != journal.before {
        TaskmgrState::Conflict
    } else if journal.phase == Phase::Active {
        TaskmgrState::Revoked
    } else {
        TaskmgrState::Disabled
    }
}

/// Pins the service folder. Without a registered service or a changed
/// taskmgr.exe entry no folder is expected, so its absence is not logged.
pub(super) fn pin_folder(
    dir: &Path,
    live: &Observation,
    registered: impl Fn() -> bool,
) -> crate::util::Result<crate::util::Handle> {
    match security::protect_present(dir, dir) {
        // Unlike `protect_present`, this logs the absence.
        Err(2 | 3) if *live != Observation::default() || registered() => {
            security::protect_directory(dir, dir)
        }
        pinned => pinned,
    }
}

/// Whether the record `load` refused with `error` can be passed over: what it
/// says is not usable, as opposed to the file not being safe or possible to
/// read, and taskmgr.exe's entry is empty. Argus enables only over an empty
/// entry, so there is nothing a usable record could restore either.
pub(super) fn nothing_to_restore(error: &TaskmgrError, live: &Observation) -> bool {
    matches!(
        error,
        TaskmgrError::RecordTooLong | TaskmgrError::RecordCorrupt | TaskmgrError::RecordMismatch
    ) && *live == Observation::default()
}

/// Whether the entry holds a configuration that is not Argus's.
pub(super) fn held_by_other(live: &Observation, ours: &Value) -> bool {
    live.filtered || live.debugger.as_ref().is_some_and(|value| value != ours)
}

#[cfg(test)]
pub(super) fn make_status(
    state: TaskmgrState,
    detail: TaskmgrDetail,
    found: Option<String>,
    leftovers: bool,
    older: Option<String>,
) -> Status {
    Status {
        state,
        can_enable: false,
        can_restore: false,
        recovery_path: r"C:\Program Files\Argus Privileged".into(),
        detail,
        found,
        leftovers,
        older,
    }
}

#[cfg(test)]
pub(super) fn make_failure(
    step: Step,
    error: TaskmgrError,
    cause: Option<Cause>,
    registry: Option<registry::OsError>,
) -> Failure {
    Failure {
        registry,
        ..Failure::refused(step, error, cause)
    }
}

#[cfg(test)]
pub(super) fn read_failure_at(path: &Path, since: SystemTime) -> Option<Failure> {
    super::entrypoints::read_failure(path, since)
}
