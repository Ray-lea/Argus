use std::path::Path;
#[cfg(test)]
use std::time::SystemTime;

use argus_core::tr;
use serde::{Deserialize, Serialize};

use super::probe;
use super::registry;
use super::state::{Journal, Observation, Phase, Result, Store, Value};
use super::{LAUNCHER, RECOVER, machine, replacement, valid_image};
use crate::{security, util};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: &'static str,
    pub can_enable: bool,
    pub can_restore: bool,
    pub recovery_path: String,
    pub detail: String,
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
    fn conflict(&mut self, detail: String, ours: &Value) {
        self.state = "conflict";
        self.detail = detail;
        let Ok(found) = registry::describe(registry::KEY) else {
            return;
        };
        if let Some(items) = found_items(&found, ours)
            .into_iter()
            .reduce(|first, second| tr!("taskManager.found.join", first = first, second = second))
        {
            self.detail = tr!(
                "taskManager.found.detail",
                status = self.detail,
                found = items
            );
        }
        self.found = Some(found_log(&found, ours)).filter(|log| !log.is_empty());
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

/// One sentence for each thing a conflicting entry holds, for the window.
/// Argus's own value is no news there; what was added beside it is.
pub(super) fn found_items(found: &registry::Found, ours: &Value) -> Vec<String> {
    let mut items = Vec::new();
    if let Some(value) = found.debugger.as_ref().filter(|value| *value != ours) {
        items.push(match value_text(value) {
            Some(text) if text.is_empty() => tr!("taskManager.found.emptyDebugger"),
            Some(text) => {
                let shown = if text.chars().count() > 200 {
                    text.chars().take(200).chain(Some('…')).collect()
                } else {
                    text
                };
                tr!("taskManager.found.debugger", value = shown)
            }
            None => tr!("taskManager.found.otherDebugger"),
        });
    }
    if found.use_filter {
        items.push(tr!("taskManager.found.useFilter"));
    }
    if found.subkey_count > 0 {
        let names = found.subkeys.join(&tr!("taskManager.found.separator"));
        items.push(if found.subkey_count as usize > found.subkeys.len() {
            tr!(
                "taskManager.found.moreSubkeys",
                count = found.subkey_count,
                names = names
            )
        } else {
            tr!("taskManager.found.subkeys", names = names)
        });
    }
    items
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
    fn text(self) -> String {
        match self {
            Self::Blocked => tr!("taskManager.refused.blocked"),
            Self::Permissions => tr!("taskManager.refused.permissions"),
        }
    }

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
pub(super) fn explain(error: String, cause: Option<Cause>) -> String {
    match cause {
        Some(cause) => tr!(
            "taskManager.refused.withCause",
            error = error,
            cause = cause.text()
        ),
        None => error,
    }
}

/// A failed enable or restore. The maintenance helper hands it to the window
/// in `ERROR_FILE`; the window shows `message`, and only the fixed step,
/// cause and classifications reach the log (`log`). Functions return it boxed:
/// it is too large to be the error of a `Result`. The file is the same either
/// way, as serde writes a box as its contents.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Failure {
    pub step: Step,
    pub message: String,
    /// `diagnostics::failure` of the step's own error.
    pub(super) reason: String,
    pub(super) cause: Option<Cause>,
    pub(super) registry: Option<registry::OsError>,
    /// Files stayed: the classified cleanup error.
    pub(super) kept: Option<String>,
    pub(super) kept_registry: Option<registry::OsError>,
    pub(super) kept_cause: Option<Cause>,
    /// The replacement's state, when the action is not allowed in it.
    #[serde(skip)]
    pub(super) state: Option<&'static str>,
    /// Observed by the caller after the helper exits, never read from its report.
    #[serde(skip)]
    pub(super) exit_code: Option<u32>,
}

impl Failure {
    pub(super) fn new(step: Step, message: String) -> Self {
        Self {
            step,
            reason: argus_core::diagnostics::failure(&message).into_owned(),
            message,
            cause: None,
            registry: None,
            kept: None,
            kept_registry: None,
            kept_cause: None,
            state: None,
            exit_code: None,
        }
    }

    pub(super) fn refused(step: Step, error: String, cause: Option<Cause>) -> Self {
        Self {
            cause,
            ..Self::new(step, explain(error, cause))
        }
    }

    pub(super) fn exited(code: u32, reported: Option<Self>) -> Self {
        let mut failure = reported.unwrap_or_else(|| {
            Self::new(
                Step::Helper,
                tr!("taskManager.helperExited", code = format!("0x{code:08X}")),
            )
        });
        failure.exit_code = Some(code);
        failure
    }

    /// The self-test failed, and so did its cleanup: artifacts stay.
    pub(super) fn kept(self, cleanup: Failure) -> Self {
        Self {
            message: tr!(
                "taskManager.probeKept",
                error = self.message,
                cleanup = cleanup.message
            ),
            kept: Some(cleanup.reason),
            kept_registry: cleanup.registry,
            kept_cause: cleanup.cause,
            ..self
        }
    }

    /// For the diagnostic log: fixed words and Windows error codes, never
    /// the text, which can hold paths.
    pub fn log(&self) -> String {
        use argus_core::diagnostics::failure;
        let mut line = match self.state {
            Some(state) => format!("at {}: not allowed while {state}", self.step.name()),
            None => format!("at {}: {}", self.step.name(), failure(&self.reason)),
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
            line += &format!("; self-test artifacts kept ({}", failure(kept));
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
        state: "disabled",
        can_enable: false,
        can_restore: false,
        recovery_path: machine.dir.join(RECOVER).to_string_lossy().into_owned(),
        detail: tr!("taskManager.status.native"),
        found: None,
        leftovers: false,
        older: None,
    };
    let ours = replacement(&machine.dir);
    status.can_restore = live.debugger.as_ref() == Some(&ours);
    let protected = (|| {
        let parent = security::protect_directory(machine.dir.parent().ok_or(87u32)?)?;
        let dir = security::protect_directory(&machine.dir)?;
        Ok::<_, u32>((parent, dir))
    })();
    let _pins = match protected {
        Ok(pins) => pins,
        Err(error) => {
            if live.debugger.as_ref() == Some(&ours) {
                status.state = "recoveryNeeded";
                status.can_restore = true;
                status.detail = if matches!(error, 2 | 3) {
                    tr!("taskManager.status.recordMissing")
                } else {
                    tr!("taskManager.status.unsafeRecovery")
                };
            } else if live.debugger.is_some() || live.filtered {
                status.conflict(tr!("taskManager.status.conflict"), &ours);
            } else {
                status.detail = if !matches!(error, 2 | 3) {
                    util::message(error)
                } else if crate::install::is_registered() {
                    // Registered, its folder gone: not a service to install.
                    tr!("taskManager.status.serviceDamaged")
                } else {
                    tr!("taskManager.status.needsService")
                };
            }
            return Ok(status);
        }
    };
    status.leftovers = machine.dir.join(probe::RECORD).exists();
    let installed = machine.dir.join("owner.sid").exists();
    let authorized = if installed {
        match crate::install::owner(&machine.dir) {
            Ok(owner) => owner == security::current_sid().map_err(util::message)?,
            Err(_) if status.can_restore => {
                status.state = "recoveryNeeded";
                status.detail = tr!("taskManager.status.unsafeRecovery");
                return Ok(status);
            }
            Err(error) => return Err(util::message(error)),
        }
    } else {
        false
    };
    let journal = match machine.load() {
        Ok(journal) => journal,
        Err(_) if live.debugger.as_ref() == Some(&ours) => {
            status.state = "recoveryNeeded";
            status.can_restore = true;
            status.detail = tr!("taskManager.status.unsafeRecovery");
            return Ok(status);
        }
        Err(error) => return Err(error),
    };
    if let Some(journal) = &journal {
        status.state = journal_state(journal, &live);
        if matches!(status.state, "enabled" | "recoveryNeeded") {
            status.detail = if status.state == "enabled" {
                status.older = older_interface(&machine.dir, &journal.image);
                match &status.older {
                    Some(version) => tr!("taskManager.status.enabledOlder", version = version),
                    None => tr!("taskManager.status.enabled"),
                }
            } else {
                tr!("taskManager.status.interrupted")
            };
            return Ok(status);
        }
        if status.state == "conflict" {
            status.conflict(tr!("taskManager.status.modified"), &ours);
            return Ok(status);
        }
        if status.state == "revoked" {
            status.detail = tr!("taskManager.status.revoked");
        }
    } else if live.debugger.as_ref() == Some(&ours) {
        status.state = "recoveryNeeded";
        status.can_restore = true;
        status.detail = tr!("taskManager.status.recordMissing");
        return Ok(status);
    }
    if live.debugger.is_some() || live.filtered {
        status.conflict(tr!("taskManager.status.conflict"), &ours);
    } else if !installed {
        // Without the authorization record: removed, or registered still
        // and damaged, which the service's own state says. The folder may
        // also be there for administrator startup or the sensor driver's
        // setup alone, holding nothing of a replacement.
        status.detail = if crate::install::is_registered() {
            tr!("taskManager.status.serviceDamaged")
        } else if journal.is_some() || machine.dir.join(LAUNCHER).exists() {
            tr!("taskManager.status.serviceRemoved")
        } else {
            tr!("taskManager.status.needsService")
        };
    } else if cfg!(debug_assertions) {
        status.detail = tr!("taskManager.status.devBuild");
    } else if !authorized {
        status.detail = tr!("taskManager.status.otherAccount");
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
    journal_state(journal, live) == "enabled"
}

/// Compare the durable record with the current entry without changing either.
/// An active record whose entry returned to its original value preserves the
/// evidence of an external restore until an explicit maintenance action.
pub(super) fn journal_state(journal: &Journal, live: &Observation) -> &'static str {
    if !live.filtered && live.debugger.as_ref() == Some(&journal.replacement) {
        if journal.phase == Phase::Active {
            "enabled"
        } else {
            "recoveryNeeded"
        }
    } else if *live != journal.before {
        "conflict"
    } else if journal.phase == Phase::Active {
        "revoked"
    } else {
        "disabled"
    }
}

/// Whether the entry holds a configuration that is not Argus's.
pub(super) fn held_by_other(live: &Observation, ours: &Value) -> bool {
    live.filtered || live.debugger.as_ref().is_some_and(|value| value != ours)
}

#[cfg(test)]
pub(super) fn make_status(
    state: &'static str,
    detail: String,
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
    message: String,
    cause: Option<Cause>,
    registry: Option<registry::OsError>,
) -> Failure {
    Failure {
        registry,
        ..Failure::refused(step, message, cause)
    }
}

#[cfg(test)]
pub(super) fn read_failure_at(path: &Path, since: SystemTime) -> Option<Failure> {
    super::entrypoints::read_failure(path, since)
}
