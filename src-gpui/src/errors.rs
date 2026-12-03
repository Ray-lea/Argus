//! Translates structured core and service errors into localized UI strings at
//! the host/frontend boundary.

use argus_core::actions::ActionError;
use argus_core::filelock::RestartManagerError;
use argus_core::handles::{HandleFailure, HandleScanIssue};
use argus_core::tr;
use argus_service::taskmgr::{self, Cause, ConflictDebugger, ConflictKind, TaskmgrDetail};
use argus_service::{AdminError, DriverError, ServiceIssue, UnsafeReason};
use serde_json::Value;

pub(crate) fn win32_message(code: u32) -> String {
    let raw = windows::core::Error::from_hresult(
        windows::Win32::Foundation::WIN32_ERROR(code).to_hresult(),
    )
    .message();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        format!("0x{code:08x}")
    } else {
        tr!("service.osError", error = trimmed, code = code)
    }
}

pub(crate) fn format_handle_scan_issue(issue: &HandleScanIssue) -> String {
    match issue {
        HandleScanIssue::TooManyPaths => tr!("core.handles.tooMany"),
        HandleScanIssue::LocalPathsOnly => tr!("core.handles.localPathsOnly"),
        HandleScanIssue::ReparsePoint => tr!("core.handles.reparsePoint"),
        HandleScanIssue::NtStatus(status) => {
            tr!("core.handles.ntStatus", status = format!("0x{status:08X}"))
        }
        HandleScanIssue::LocalDisksOnly => tr!("core.handles.localDisksOnly"),
        HandleScanIssue::UnresolvedName => tr!("core.handles.unresolvedName"),
        HandleScanIssue::UnknownTable => tr!("core.handles.unknownTable"),
        HandleScanIssue::UnknownFileType => tr!("core.handles.unknownFileType"),
    }
}

pub(crate) fn format_action_error(error: &ActionError) -> Option<String> {
    match error {
        ActionError::Ipv4Only => Some(tr!("core.connections.ipv4Only")),
        ActionError::DebuggerUnregistered => Some(tr!("core.debugger.unregistered")),
        ActionError::ServiceStopTimeout => Some(tr!("core.services.stopTimeout")),
        ActionError::StartupManaged => Some(tr!("startup.managed")),
        ActionError::StartupUnavailable => Some(tr!("startup.unavailable")),
        ActionError::StartupChanged => Some(tr!("startup.changed")),
        ActionError::HandleScan(issue) => Some(format_handle_scan_issue(issue)),
        ActionError::Os { code } => Some(hresult_message(*code)),
        ActionError::Shell { code } => Some(shell_message(*code)),
        ActionError::DesktopShell => Some(tr!("host.desktopShellTerminate")),
        ActionError::UnexpectedReply => Some(tr!("host.serviceReply")),
        ActionError::AccessDenied
        | ActionError::NotFound
        | ActionError::Critical
        | ActionError::CriticalityUnknown
        | ActionError::Refused
        | ActionError::StillSuspended
        | ActionError::UnsupportedPlatform
        | ActionError::WindowRejected
        | ActionError::Failed => None,
    }
}

/// Windows's own words for an HRESULT with the code after them, as
/// `windows::core::Error` prints itself; the code alone where the system has
/// no message for it. Looked up here, so in the language of whoever reads it
/// and not that of the service's account.
pub(crate) fn hresult_message(code: u32) -> String {
    windows::core::Error::from_hresult(windows::core::HRESULT(code as i32)).to_string()
}

/// A code of `SHFileOperationW`'s own, for which the system has no message.
fn shell_message(code: u32) -> String {
    format!("SHFileOperation 0x{code:X}")
}

pub(crate) fn format_handle_failure(failure: &HandleFailure) -> String {
    match failure {
        HandleFailure::AccessDenied => tr!("service.handles.accessDenied"),
        HandleFailure::TargetGone => tr!("service.handles.targetGone"),
        HandleFailure::Failed => tr!("service.handles.failed"),
        HandleFailure::Busy => tr!("service.handles.busy"),
        HandleFailure::NoHelper => tr!("service.handles.noHelper"),
        HandleFailure::StartFailed { code, path } => {
            let error = format_service_issue(&argus_service::issue_for_path(*code, path.clone()));
            tr!("service.handles.startFailed", error = error)
        }
        HandleFailure::TimeLimit => tr!("service.handles.timeLimit"),
        HandleFailure::HelperExited => tr!("service.handles.helperExited"),
        HandleFailure::Unavailable => tr!("service.handles.unavailable"),
        HandleFailure::Action { error } => match error {
            ActionError::AccessDenied => tr!("service.handles.accessDenied"),
            ActionError::NotFound => tr!("service.handles.targetGone"),
            ActionError::HandleScan(issue) => format_handle_scan_issue(issue),
            ActionError::Os { code } => hresult_message(*code),
            _ => tr!("service.handles.failed"),
        },
        HandleFailure::ServiceIncomplete { service, local } => {
            let note = tr!(
                "service.handles.serviceIncomplete",
                error = format_handle_failure(service)
            );
            join_local(note, local.as_deref())
        }
        HandleFailure::ServiceIncompleteLocal { local } => join_local(
            tr!("service.handles.serviceIncompleteLocal"),
            local.as_deref(),
        ),
        HandleFailure::BothIncomplete { error } => {
            tr!(
                "service.handles.bothIncomplete",
                error = format_handle_failure(error)
            )
        }
        HandleFailure::ServiceOutdated { local } => {
            join_local(tr!("service.handles.serviceOutdated"), local.as_deref())
        }
        HandleFailure::ServiceUnavailable { code, path, local } => {
            let error = format_service_issue(&argus_service::issue_for_path(*code, path.clone()));
            join_local(
                tr!("service.handles.serviceUnavailable", error = error),
                local.as_deref(),
            )
        }
        HandleFailure::Text { message } => message.clone(),
    }
}

fn join_local(note: String, local: Option<&HandleFailure>) -> String {
    match local {
        Some(local) => tr!(
            "app.join",
            first = note,
            second = format_handle_failure(local)
        ),
        None => note,
    }
}

pub(crate) fn format_handle_failure_value(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        return Some(text.to_owned());
    }
    serde_json::from_value::<Option<HandleFailure>>(value.clone())
        .ok()
        .flatten()
        .map(|failure| format_handle_failure(&failure))
}

pub(crate) fn format_restart_manager_error(error: &RestartManagerError) -> String {
    match error {
        RestartManagerError::Failed => tr!("core.fileLock.restartManagerFailed"),
    }
}

/// The error is told by its name, a text: one that is no error's name is
/// not shown as if it were words for the reader.
pub(crate) fn format_restart_manager_error_value(value: &Value) -> Option<String> {
    serde_json::from_value::<Option<RestartManagerError>>(value.clone())
        .ok()
        .flatten()
        .map(|error| format_restart_manager_error(&error))
}

pub(crate) fn format_service_issue(issue: &ServiceIssue) -> String {
    match issue {
        ServiceIssue::Busy => tr!("service.busy"),
        ServiceIssue::UnsafePath {
            reason,
            item,
            path: Some(path),
            ..
        } if reason.is_some() && item.is_some() => {
            let reason = reason.unwrap();
            let item = item.unwrap();
            match (item, reason) {
                (true, UnsafeReason::Writable) => {
                    tr!("service.unsafePathItemWritable", path = path)
                }
                (true, UnsafeReason::Owner) => tr!("service.unsafePathItemOwner", path = path),
                (true, UnsafeReason::ReparsePoint) => {
                    tr!("service.unsafePathItemLink", path = path)
                }
                (true, UnsafeReason::Permissions) => {
                    tr!("service.unsafePathItemPermissions", path = path)
                }
                (false, UnsafeReason::Writable) => tr!("service.unsafePathWritable", path = path),
                (false, UnsafeReason::Owner) => tr!("service.unsafePathOwner", path = path),
                (false, UnsafeReason::ReparsePoint) => tr!("service.unsafePathLink", path = path),
                (false, UnsafeReason::Permissions) => {
                    tr!("service.unsafePathPermissions", path = path)
                }
            }
        }
        ServiceIssue::UnsafePath { .. } => tr!("service.unsafePath"),
        ServiceIssue::OtherOwner => tr!("service.otherOwner"),
        ServiceIssue::Incompatible => tr!("service.incompatible"),
        ServiceIssue::ForeignService => tr!("service.foreignService"),
        ServiceIssue::TaskManagerActive => tr!("service.taskManagerActive"),
        ServiceIssue::TaskManagerConflict => tr!("service.taskManagerConflict"),
        ServiceIssue::TaskManagerFollow => tr!("service.taskManagerFollow"),
        ServiceIssue::AdminOutdated => tr!("admin.outdated"),
        ServiceIssue::DamagedOwner => tr!("service.damaged.owner"),
        ServiceIssue::TaskRejected => tr!("admin.taskRejected"),
        ServiceIssue::Canceled => tr!("service.canceled"),
        ServiceIssue::Timeout => tr!("service.timeout"),
        ServiceIssue::StartDenied { path } => tr!("service.startDenied", path = path),
        ServiceIssue::Damaged {
            damage,
            other_owner: false,
            ..
        } => match damage {
            argus_service::Damage::Directory => tr!("service.damaged.directory"),
            argus_service::Damage::Owner => tr!("service.damaged.owner"),
            argus_service::Damage::Image => tr!("service.damaged.image"),
            argus_service::Damage::OwnerAndImage => tr!("service.damaged.ownerAndImage"),
        },
        ServiceIssue::Damaged {
            other_owner: true,
            code: Some(code),
            ..
        } => win32_message(*code),
        ServiceIssue::Damaged {
            other_owner: true,
            code: None,
            ..
        } => tr!("service.otherOwner"),
        ServiceIssue::Os { code } => win32_message(*code),
        ServiceIssue::Text { message } => message.clone(),
    }
}

pub(crate) fn format_service_issue_value(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        return Some(text.to_owned());
    }
    serde_json::from_value::<Option<ServiceIssue>>(value.clone())
        .ok()
        .flatten()
        .map(|issue| format_service_issue(&issue))
}

pub(crate) fn format_driver_error(error: &DriverError) -> String {
    match error {
        DriverError::Unsupported => {
            argus_core::i18n::text("performance.cpu.sensorState.unsupported")
        }
        DriverError::ServiceRequired => tr!("sensorSetup.serviceRequired"),
        DriverError::Download => tr!("sensorSetup.download"),
        DriverError::PackageInvalid => tr!("sensorSetup.packageInvalid"),
        DriverError::SignatureInvalid => tr!("sensorSetup.signatureInvalid"),
        DriverError::ForeignDriver => tr!("sensorSetup.foreignDriver"),
        DriverError::NotReady => tr!("sensorSetup.notReady"),
        DriverError::UnsafeDriverPath => tr!("sensorSetup.unsafeDriverPath"),
        DriverError::WritableDriverStore => tr!("sensorSetup.writableDriverStore"),
        DriverError::UnsafeSetupPath => tr!("sensorSetup.unsafeSetupPath"),
        DriverError::LegacyLayout => tr!("sensorSetup.legacyLayout"),
        DriverError::DeviceDisabled => tr!("sensorSetup.deviceDisabled"),
        DriverError::Cancelled => tr!("sensorSetup.cancelled"),
        DriverError::StartTimeout => tr!("sensorSetup.startTimeout"),
        DriverError::DriverInUse { code } => {
            format!(
                "{} {}",
                tr!("sensorSetup.driverInUse"),
                win32_message(*code)
            )
        }
        DriverError::Reboot { code: Some(code) } => {
            format!("{} {}", tr!("sensorSetup.reboot"), win32_message(*code))
        }
        DriverError::Reboot { code: None } => tr!("sensorSetup.reboot"),
        DriverError::Service { issue } => format_service_issue(issue),
        DriverError::Text { message } => message.clone(),
    }
}

pub(crate) fn format_admin_error(error: &AdminError) -> String {
    match error {
        AdminError::Development => tr!("admin.development"),
        AdminError::Busy => tr!("service.busy"),
        AdminError::Outdated => tr!("admin.outdated"),
        AdminError::StandardAccount => tr!("admin.standardAccount"),
        AdminError::Fallback => tr!("admin.fallback"),
        AdminError::RevokedRestartFailed => tr!("admin.revokedRestartFailed"),
        AdminError::Service { issue } => format_service_issue(issue),
        AdminError::Text { message } => message.clone(),
    }
}

pub(crate) fn format_admin_error_value(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        return Some(text.to_owned());
    }
    serde_json::from_value::<Option<AdminError>>(value.clone())
        .ok()
        .flatten()
        .map(|error| format_admin_error(&error))
}

pub(crate) fn format_taskmgr_error(error: &taskmgr::Error) -> String {
    use taskmgr::Error;
    match error {
        Error::InvalidDirectory => tr!("taskManager.invalidDirectory"),
        Error::LauncherKept => tr!("taskManager.launcherKept"),
        Error::RestoreNeedsAdmin => tr!("taskManager.restoreNeedsAdmin"),
        Error::DevBuild => tr!("taskManager.devBuild"),
        Error::EnableNeedsAdmin => tr!("taskManager.enableNeedsAdmin"),
        Error::OwnerMismatch => tr!("taskManager.ownerMismatch"),
        Error::Conflict => tr!("taskManager.conflict"),
        Error::PrepareFailed { error } => {
            tr!(
                "taskManager.prepareFailed",
                error = format_taskmgr_error(error)
            )
        }
        Error::UiStartFailed { error } => {
            tr!(
                "taskManager.uiStartFailed",
                error = format_taskmgr_error(error)
            )
        }
        Error::UiNotReady => tr!("taskManager.uiNotReady"),
        Error::UiExited { code } => {
            tr!("taskManager.uiExited", code = format!("{code:#010x}"))
        }
        Error::UiTimeout => tr!("taskManager.uiTimeout"),
        Error::UiNoResponse => tr!("taskManager.uiNoResponse"),
        Error::WrongAccount => tr!("taskManager.wrongAccount"),
        Error::NotAllowed => tr!("taskManager.notAllowed"),
        Error::HelperNotStarted => tr!("taskManager.helperNotStarted"),
        Error::HelperBusy => tr!("taskManager.helperBusy"),
        Error::HelperExited { code } => {
            tr!("taskManager.helperExited", code = format!("0x{code:08X}"))
        }
        Error::InvalidCaller => tr!("taskManager.invalidCaller"),
        Error::InvalidInstance => tr!("taskManager.invalidInstance"),
        Error::NoLauncher => tr!("taskManager.noLauncher"),
        Error::RecordMissing => tr!("taskManager.recordMissing"),
        Error::NotActive => tr!("taskManager.notActive"),
        Error::NoSystemDirectory => tr!("taskManager.noSystemDirectory"),
        Error::CallerExited => tr!("taskManager.callerExited"),
        Error::CallerAccount => tr!("taskManager.callerAccount"),
        Error::CallerSession => tr!("taskManager.callerSession"),
        Error::NoStandardToken => tr!("taskManager.noStandardToken"),
        Error::NoShell => tr!("taskManager.noShell"),
        Error::ProgramBusy { error } => {
            tr!(
                "taskManager.programBusy",
                error = format_taskmgr_error(error)
            )
        }
        Error::DetachFailed { error } => {
            tr!(
                "taskManager.detachFailed",
                error = format_taskmgr_error(error)
            )
        }
        Error::ProbeTimeout => tr!("taskManager.probeTimeout"),
        Error::SelfTestFailed { error } => {
            tr!(
                "taskManager.selfTestFailed",
                error = format_taskmgr_error(error)
            )
        }
        Error::ProbeNameTaken => tr!("taskManager.probeNameTaken"),
        Error::ProbeFilesFailed { error } => {
            tr!(
                "taskManager.probeFilesFailed",
                error = format_taskmgr_error(error)
            )
        }
        Error::ProbeUnexpectedExit => tr!("taskManager.probeUnexpectedExit"),
        Error::ProbeFallbackFailed => tr!("taskManager.probeFallbackFailed"),
        Error::ProbeStartFailed { error } => {
            tr!(
                "taskManager.probeStartFailed",
                error = format_taskmgr_error(error)
            )
        }
        Error::ProbeLeftoverFailed { error } => {
            tr!(
                "taskManager.probeLeftoverFailed",
                error = format_taskmgr_error(error)
            )
        }
        Error::ProbeCleanupFailed { error } => {
            tr!(
                "taskManager.probeCleanupFailed",
                error = format_taskmgr_error(error)
            )
        }
        Error::ProbeRecordInvalid => tr!("taskManager.probeRecordInvalid"),
        Error::ProbeKept { error, cleanup } => tr!(
            "taskManager.probeKept",
            error = format_taskmgr_error(error),
            cleanup = format_taskmgr_error(cleanup)
        ),
        Error::ValueTooLong => tr!("taskManager.valueTooLong"),
        Error::Modified => tr!("taskManager.modified"),
        Error::RecordTooLong => tr!("taskManager.recordTooLong"),
        Error::RecordCorrupt => tr!("taskManager.recordCorrupt"),
        Error::RecordMismatch => tr!("taskManager.recordMismatch"),
        Error::EntryChangeFailed { error } => {
            tr!(
                "taskManager.entryChangeFailed",
                error = format_taskmgr_error(error)
            )
        }
        Error::RegistryCallFailed { api, code } => tr!(
            "taskManager.registryCallFailed",
            api = api.name(),
            error = win32_message(*code)
        ),
        Error::RefusedWithCause { error, cause } => tr!(
            "taskManager.refused.withCause",
            error = format_taskmgr_error(error),
            cause = match cause {
                Cause::Blocked => tr!("taskManager.refused.blocked"),
                Cause::Permissions => tr!("taskManager.refused.permissions"),
            }
        ),
        Error::AlreadyReplaced => tr!("taskManager.alreadyReplaced"),
        Error::ChangedBeforeEnable => tr!("taskManager.changedBeforeEnable"),
        Error::RestoreIncomplete { error, recovery } => tr!(
            "taskManager.restoreIncomplete",
            error = format_taskmgr_error(error),
            recovery = format_taskmgr_error(recovery)
        ),
        Error::ChangedAfterWrite => tr!("taskManager.changedAfterWrite"),
        Error::CommitFailed { error, recovery } => {
            let recovery = recovery
                .as_deref()
                .map(format_taskmgr_error)
                .unwrap_or_else(|| tr!("taskManager.restoredOriginal"));
            tr!(
                "taskManager.commitFailed",
                error = format_taskmgr_error(error),
                recovery = recovery
            )
        }
        Error::ChangedBeforeRestore => tr!("taskManager.changedBeforeRestore"),
        Error::VerifyFailed => tr!("taskManager.verifyFailed"),
        Error::Service { issue } => format_service_issue(issue),
        Error::Io { message, .. } | Error::Hresult { message, .. } | Error::Text { message } => {
            message.clone()
        }
    }
}

pub(crate) fn format_taskmgr_detail(detail: &TaskmgrDetail) -> String {
    match detail {
        TaskmgrDetail::Native => tr!("taskManager.status.native"),
        TaskmgrDetail::Revoked => tr!("taskManager.status.revoked"),
        TaskmgrDetail::NeedsService => tr!("taskManager.status.needsService"),
        TaskmgrDetail::ServiceDamaged => tr!("taskManager.status.serviceDamaged"),
        TaskmgrDetail::ServiceRemoved => tr!("taskManager.status.serviceRemoved"),
        TaskmgrDetail::Enabled => tr!("taskManager.status.enabled"),
        TaskmgrDetail::EnabledOlder { version } => {
            tr!("taskManager.status.enabledOlder", version = version)
        }
        TaskmgrDetail::Interrupted => tr!("taskManager.status.interrupted"),
        TaskmgrDetail::RecordMissing => tr!("taskManager.status.recordMissing"),
        TaskmgrDetail::UnsafeRecovery => tr!("taskManager.status.unsafeRecovery"),
        TaskmgrDetail::DevBuild => tr!("taskManager.status.devBuild"),
        TaskmgrDetail::OtherAccount => tr!("taskManager.status.otherAccount"),
        TaskmgrDetail::Conflict { reason, found } => {
            let base = match reason {
                ConflictKind::Conflict => tr!("taskManager.status.conflict"),
                ConflictKind::Modified => tr!("taskManager.status.modified"),
            };
            let Some(found) = found else {
                return base;
            };
            let mut items = Vec::new();
            if let Some(debugger) = &found.debugger {
                items.push(match debugger {
                    ConflictDebugger::Empty => tr!("taskManager.found.emptyDebugger"),
                    ConflictDebugger::Value { value } => {
                        tr!("taskManager.found.debugger", value = value)
                    }
                    ConflictDebugger::NonText => tr!("taskManager.found.otherDebugger"),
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
            match items.into_iter().reduce(|first, second| {
                tr!("taskManager.found.join", first = first, second = second)
            }) {
                Some(items) => tr!("taskManager.found.detail", status = base, found = items),
                None => base,
            }
        }
        TaskmgrDetail::Service { issue } => format_service_issue(issue),
        TaskmgrDetail::Text { message } => message.clone(),
    }
}

pub(crate) fn format_taskmgr_detail_value(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        return Some(text.to_owned());
    }
    serde_json::from_value::<TaskmgrDetail>(value.clone())
        .ok()
        .map(|detail| format_taskmgr_detail(&detail))
}
