//! Translates structured core and service errors into localized UI strings at
//! the host/frontend boundary.

use argus_app::plugins::PluginFailure;
use argus_app::settings::transfer::{TransferError, TransferOp};
use argus_core::actions::ActionError;
use argus_core::filelock::RestartManagerError;
use argus_core::handles::{HandleFailure, HandleScanIssue};
use argus_core::{os_message, tr};
use argus_plugin::PluginError;
use argus_service::taskmgr::{self, Cause, ConflictDebugger, ConflictKind, TaskmgrDetail};
use argus_service::{AdminError, DriverError, ForeignDriverReason, ServiceIssue, UnsafeReason};

use crate::help::{Guided, Help};

/// See [`os_message::win32_text`].
pub(crate) fn win32_message(code: u32) -> String {
    os_message::win32_text(code)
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

/// Why a language plugin cannot be used, added or removed. Nothing of the
/// plugin's own text is in it.
pub(crate) fn plugin_failure(failure: &PluginFailure) -> String {
    let invalid = |error: &PluginError| match error {
        PluginError::TooLarge => tr!("settings.plugins.error.tooLarge"),
        PluginError::NotUtf8 | PluginError::ByteOrderMark => {
            tr!("settings.plugins.error.encoding")
        }
        PluginError::Malformed { line, column } => {
            tr!(
                "settings.plugins.error.malformed",
                line = line,
                column = column
            )
        }
        PluginError::UnknownFormat => tr!("settings.plugins.error.newer"),
        PluginError::UnknownKind => tr!("settings.plugins.error.kind"),
        PluginError::Field(field) => {
            tr!("settings.plugins.error.field", field = field.name())
        }
        PluginError::TooManyTexts => tr!("settings.plugins.error.tooMany"),
        PluginError::DuplicateKey => tr!("settings.plugins.error.duplicate"),
    };
    match failure {
        PluginFailure::Invalid(error) => invalid(error),
        PluginFailure::Missing => tr!("settings.plugins.error.missing"),
        PluginFailure::Full => tr!(
            "settings.plugins.error.full",
            most = argus_app::plugins::MAX_PLUGINS
        ),
        PluginFailure::Linked => tr!("settings.plugins.error.linked"),
        PluginFailure::Io(error) => os_message::io_error(error),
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

/// Resolved in the host's UI language rather than the service's account.
/// See [`os_message::hresult_text`].
pub(crate) fn hresult_message(code: u32) -> String {
    os_message::hresult_text(code)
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

pub(crate) fn format_restart_manager_error(error: &RestartManagerError) -> String {
    match error {
        RestartManagerError::Failed => tr!("core.fileLock.restartManagerFailed"),
    }
}

pub(crate) fn format_transfer_error(op: TransferOp, error: &TransferError) -> String {
    let io_text = || {
        error
            .to_io_error()
            .map(|err| os_message::io_error(&err))
            .unwrap_or_else(|| tr!("app.failed"))
    };
    match (op, error) {
        (TransferOp::Export, _) => tr!("settings.transfer.error.export", error = io_text()),
        (_, TransferError::TooLarge) => tr!("settings.transfer.error.tooLarge"),
        (_, TransferError::NotArgusConfig) => tr!("settings.transfer.error.notConfig"),
        (_, TransferError::NewerVersion { .. }) => tr!("settings.transfer.error.newerVersion"),
        (_, TransferError::Corrupt) => tr!("settings.transfer.error.corrupt"),
        (TransferOp::ImportRead, TransferError::Io { .. }) => {
            tr!("settings.transfer.error.read", error = io_text())
        }
        (TransferOp::ImportApply, TransferError::Io { .. }) => {
            tr!("settings.transfer.error.apply", error = io_text())
        }
        (TransferOp::Restart, _) => tr!("settings.transfer.error.restart", error = io_text()),
    }
}

fn format_unsafe_path(
    target: String,
    reason: Option<UnsafeReason>,
    item: Option<bool>,
    path: Option<&str>,
) -> String {
    match (reason, item, path) {
        (Some(UnsafeReason::Writable), Some(true), Some(path)) => {
            tr!(
                "security.unsafePath.itemWritable",
                target = target,
                path = path
            )
        }
        (Some(UnsafeReason::Owner), Some(true), Some(path)) => {
            tr!(
                "security.unsafePath.itemOwner",
                target = target,
                path = path
            )
        }
        (Some(UnsafeReason::ReparsePoint), Some(true), Some(path)) => {
            tr!("security.unsafePath.itemLink", target = target, path = path)
        }
        (Some(UnsafeReason::Permissions), Some(true), Some(path)) => {
            tr!(
                "security.unsafePath.itemPermissions",
                target = target,
                path = path
            )
        }
        (Some(UnsafeReason::Writable), Some(false), Some(path)) => {
            tr!("security.unsafePath.writable", target = target, path = path)
        }
        (Some(UnsafeReason::Owner), Some(false), Some(path)) => {
            tr!("security.unsafePath.owner", target = target, path = path)
        }
        (Some(UnsafeReason::ReparsePoint), Some(false), Some(path)) => {
            tr!("security.unsafePath.link", target = target, path = path)
        }
        (Some(UnsafeReason::Permissions), Some(false), Some(path)) => {
            tr!(
                "security.unsafePath.permissions",
                target = target,
                path = path
            )
        }
        _ => tr!("security.unsafePath.general", target = target),
    }
}

pub(crate) fn format_service_issue(issue: &ServiceIssue) -> String {
    match issue {
        ServiceIssue::Busy => tr!("service.busy"),
        ServiceIssue::UnsafePath {
            reason, item, path, ..
        } => format_unsafe_path(
            tr!("security.target.service"),
            *reason,
            *item,
            path.as_deref(),
        ),
        ServiceIssue::OtherOwner => tr!("service.otherOwner"),
        ServiceIssue::Incompatible => tr!("service.incompatible"),
        ServiceIssue::ClientMismatch => tr!("service.clientMismatch"),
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

pub(crate) fn format_driver_error(error: &DriverError) -> String {
    match error {
        DriverError::Unsupported => {
            argus_core::i18n::text("performance.cpu.sensorState.unsupported")
        }
        DriverError::ServiceRequired => tr!("sensorSetup.serviceRequired"),
        DriverError::Download => tr!("sensorSetup.download"),
        DriverError::PackageInvalid => tr!("sensorSetup.packageInvalid"),
        DriverError::SignatureInvalid => tr!("sensorSetup.signatureInvalid"),
        DriverError::ForeignDriver { reason } => match reason {
            Some(ForeignDriverReason::ServiceType) => tr!("sensorSetup.foreignDriverServiceType"),
            Some(ForeignDriverReason::DriverPath) => tr!("sensorSetup.foreignDriverPath"),
            Some(ForeignDriverReason::ThirdPartyLocation) => {
                tr!("sensorSetup.foreignDriverThirdParty")
            }
            Some(ForeignDriverReason::VersionIdentity) => {
                tr!("sensorSetup.foreignDriverIdentity")
            }
            None => tr!("sensorSetup.foreignDriver"),
        },
        DriverError::NotReady => tr!("sensorSetup.notReady"),
        DriverError::UnsafeDriverPath {
            reason, item, path, ..
        } => format_unsafe_path(
            tr!("security.target.driver"),
            *reason,
            *item,
            path.as_deref(),
        ),
        DriverError::WritableDriverStore => tr!("sensorSetup.writableDriverStore"),
        DriverError::UnsafeSetupPath => tr!("sensorSetup.unsafeSetupPath"),
        DriverError::LegacyLayout => tr!("sensorSetup.legacyLayout"),
        DriverError::DeviceDisabled => tr!("sensorSetup.deviceDisabled"),
        DriverError::StoreImageMissing => tr!("sensorSetup.storeImageMissing"),
        DriverError::DriverLoadFailed => tr!("sensorSetup.driverLoadFailed"),
        DriverError::InstallConflict => tr!("sensorSetup.installConflict"),
        DriverError::NewerInstalled => tr!("sensorSetup.newerInstalled"),
        DriverError::MissingDriverImage { path: Some(path) } => {
            tr!("sensorSetup.missingDriverImagePath", path = path)
        }
        DriverError::MissingDriverImage { path: None } => tr!("sensorSetup.missingDriverImage"),
        DriverError::Cancelled => tr!("sensorSetup.cancelled"),
        DriverError::StartTimeout => tr!("sensorSetup.startTimeout"),
        DriverError::DriverInUse { code } => tr!(
            "app.sentences",
            first = tr!("sensorSetup.driverInUse"),
            second = win32_message(*code)
        ),
        DriverError::Reboot { code: Some(code) } => tr!(
            "app.sentences",
            first = tr!("sensorSetup.reboot"),
            second = win32_message(*code)
        ),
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
        // The text beside a code was formatted where the error arose, perhaps
        // in an elevated helper; the code is looked up again here.
        Error::Io {
            code: Some(code), ..
        } => win32_message(*code),
        Error::Hresult { code, .. } => hresult_message(*code as u32),
        Error::Io {
            code: None,
            message,
        }
        | Error::Text { message } => message.clone(),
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

// ---- The guide's section for an error ----------------------------------------
//
// Beside each text above, the section of the guide that tells how to resolve
// the error, for the cards that link to it. Only errors the user can act on
// have one.

pub(crate) fn service_failure(issue: &ServiceIssue) -> Guided {
    Guided::new(format_service_issue(issue), service_issue_help(issue))
}

pub(crate) fn admin_failure(error: &AdminError) -> Guided {
    Guided::new(format_admin_error(error), admin_error_help(error))
}

pub(crate) fn taskmgr_failure(error: &taskmgr::Error) -> Guided {
    Guided::new(format_taskmgr_error(error), taskmgr_error_help(error))
}

/// A protected folder or something in it that failed the check, and why.
fn folder_help(reason: Option<UnsafeReason>, item: Option<bool>) -> Help {
    match (item, reason) {
        (Some(true), Some(_)) => Help::FolderItems,
        (Some(false), Some(UnsafeReason::Writable)) => Help::FolderWritable,
        (Some(false), Some(UnsafeReason::Owner)) => Help::FolderOwner,
        (Some(false), Some(UnsafeReason::ReparsePoint)) => Help::FolderLink,
        (Some(false), Some(UnsafeReason::Permissions)) => Help::FolderPermissions,
        _ => Help::Folders,
    }
}

pub(crate) fn service_issue_help(issue: &ServiceIssue) -> Option<Help> {
    match issue {
        ServiceIssue::UnsafePath { reason, item, .. } => Some(folder_help(*reason, *item)),
        ServiceIssue::OtherOwner
        | ServiceIssue::Damaged {
            other_owner: true, ..
        } => Some(Help::OtherOwner),
        ServiceIssue::Damaged {
            other_owner: false, ..
        }
        | ServiceIssue::DamagedOwner => Some(Help::ServiceDamaged),
        ServiceIssue::Incompatible | ServiceIssue::ClientMismatch => Some(Help::ServiceUpdate),
        ServiceIssue::ForeignService => Some(Help::ForeignService),
        ServiceIssue::TaskManagerConflict => Some(Help::TaskmgrConflict),
        ServiceIssue::AdminOutdated => Some(Help::AdminRepair),
        ServiceIssue::TaskRejected => Some(Help::TaskRejected),
        ServiceIssue::StartDenied { .. } => Some(Help::ServiceStart),
        ServiceIssue::Os { code: 5 } => Some(Help::AccessDenied),
        ServiceIssue::Busy
        | ServiceIssue::TaskManagerActive
        | ServiceIssue::TaskManagerFollow
        | ServiceIssue::Canceled
        | ServiceIssue::Timeout
        | ServiceIssue::Os { .. }
        | ServiceIssue::Text { .. } => None,
    }
}

pub(crate) fn admin_error_help(error: &AdminError) -> Option<Help> {
    match error {
        AdminError::StandardAccount => Some(Help::StandardAccount),
        AdminError::Outdated | AdminError::Fallback => Some(Help::AdminRepair),
        AdminError::Service { issue } => service_issue_help(issue),
        AdminError::Development
        | AdminError::Busy
        | AdminError::RevokedRestartFailed
        | AdminError::Text { .. } => None,
    }
}

pub(crate) fn driver_error_help(error: &DriverError) -> Option<Help> {
    match error {
        DriverError::UnsafeDriverPath { reason, item, .. } => Some(folder_help(*reason, *item)),
        DriverError::UnsafeSetupPath => Some(Help::Folders),
        DriverError::WritableDriverStore => Some(Help::FolderWritable),
        DriverError::DeviceDisabled
        | DriverError::StoreImageMissing
        | DriverError::DriverLoadFailed
        | DriverError::InstallConflict
        | DriverError::NewerInstalled
        | DriverError::MissingDriverImage { .. }
        | DriverError::NotReady => Some(Help::SensorDevice),
        DriverError::Service { issue } => service_issue_help(issue),
        _ => None,
    }
}

pub(crate) fn taskmgr_error_help(error: &taskmgr::Error) -> Option<Help> {
    use taskmgr::Error;
    match error {
        Error::Conflict | Error::AlreadyReplaced => Some(Help::TaskmgrConflict),
        Error::ProgramBusy { .. } => Some(Help::TaskmgrBusy),
        Error::RefusedWithCause {
            cause: Cause::Blocked,
            ..
        } => Some(Help::TaskmgrRegistry),
        Error::Service { issue } => service_issue_help(issue),
        // A step that failed because of another error: that error's section.
        Error::PrepareFailed { error }
        | Error::UiStartFailed { error }
        | Error::DetachFailed { error }
        | Error::SelfTestFailed { error }
        | Error::ProbeFilesFailed { error }
        | Error::ProbeStartFailed { error }
        | Error::EntryChangeFailed { error }
        | Error::RefusedWithCause { error, .. }
        | Error::RestoreIncomplete { error, .. }
        | Error::CommitFailed { error, .. } => taskmgr_error_help(error),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use argus_service::{AdminError, DriverError, ServiceIssue, UnsafeReason};

    use super::{admin_error_help, driver_error_help, format_driver_error, service_issue_help};
    use crate::help::Help;

    #[test]
    fn folder_errors_lead_to_the_section_for_their_reason() {
        let issue = |reason, item| ServiceIssue::UnsafePath {
            reason: Some(reason),
            item: Some(item),
            path: Some(r"C:\Program Files".into()),
            code: None,
        };
        let mut seen = HashSet::new();
        for reason in [
            UnsafeReason::Writable,
            UnsafeReason::Owner,
            UnsafeReason::ReparsePoint,
            UnsafeReason::Permissions,
        ] {
            let help = service_issue_help(&issue(reason, false)).unwrap();
            assert!(seen.insert(help), "{reason:?}");
            assert_eq!(
                service_issue_help(&issue(reason, true)),
                Some(Help::FolderItems)
            );
            // The driver's folders are checked the same way and told the same.
            assert_eq!(
                driver_error_help(&DriverError::UnsafeDriverPath {
                    reason: Some(reason),
                    item: Some(false),
                    path: None,
                    code: None,
                }),
                Some(help)
            );
        }
        assert_eq!(
            service_issue_help(&ServiceIssue::UnsafePath {
                reason: None,
                item: None,
                path: None,
                code: None,
            }),
            Some(Help::Folders)
        );
        // The administrator card shows the service's issue as its own.
        assert_eq!(
            admin_error_help(&AdminError::Service {
                issue: issue(UnsafeReason::Writable, false)
            }),
            Some(Help::FolderWritable)
        );
        assert_eq!(
            service_issue_help(&ServiceIssue::Os { code: 5 }),
            Some(Help::AccessDenied)
        );
        assert_eq!(service_issue_help(&ServiceIssue::Os { code: 2 }), None);
        assert_eq!(service_issue_help(&ServiceIssue::Canceled), None);
    }

    #[test]
    fn pawnio_repair_errors_are_distinct_and_link_to_device_help() {
        let mut seen = std::collections::HashSet::new();
        for error in [
            DriverError::StoreImageMissing,
            DriverError::DriverLoadFailed,
            DriverError::InstallConflict,
            DriverError::NewerInstalled,
        ] {
            let message = format_driver_error(&error);
            assert!(!message.is_empty() && !message.contains("sensorSetup."));
            assert!(seen.insert(message));
            assert_eq!(driver_error_help(&error), Some(Help::SensorDevice));
        }
    }

    #[test]
    fn driver_path_errors_include_the_rejected_directory_and_distinct_reasons() {
        crate::catalog::register();
        let target = r"C:\Windows\System32\DriverStore";
        let mut seen = HashSet::new();
        for item in [false, true] {
            for reason in [
                UnsafeReason::Writable,
                UnsafeReason::Owner,
                UnsafeReason::ReparsePoint,
                UnsafeReason::Permissions,
            ] {
                let text = format_driver_error(&DriverError::UnsafeDriverPath {
                    reason: Some(reason),
                    item: Some(item),
                    path: Some(target.into()),
                    code: Some(0x2000_0130),
                });
                assert!(text.contains(target), "missing path in: {text}");
                assert!(
                    !text.contains("sensorSetup.") && !text.contains("security."),
                    "unresolved locale key: {text}"
                );
                assert!(
                    seen.insert(text),
                    "duplicate message for item={item} {reason:?}"
                );
            }
        }
        let fallback = format_driver_error(&DriverError::UnsafeDriverPath {
            reason: None,
            item: None,
            path: None,
            code: Some(0x2000_0106),
        });
        assert!(!fallback.contains("sensorSetup.") && !fallback.contains("security."));
        assert!(seen.insert(fallback));

        let missing_file = r"C:\Windows\System32\drivers\PawnIO.sys";
        let missing_with_path = format_driver_error(&DriverError::MissingDriverImage {
            path: Some(missing_file.into()),
        });
        assert!(
            missing_with_path.contains(missing_file),
            "missing path in: {missing_with_path}"
        );
        assert!(
            !missing_with_path.contains("sensorSetup."),
            "unresolved locale key: {missing_with_path}"
        );
        let missing_without_path =
            format_driver_error(&DriverError::MissingDriverImage { path: None });
        assert!(
            !missing_without_path.contains("sensorSetup."),
            "unresolved locale key: {missing_without_path}"
        );
        assert_ne!(missing_with_path, missing_without_path);
    }
}
