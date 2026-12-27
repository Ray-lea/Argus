//! Opt-in, per-account authorization for a fixed set of local administrative
//! operations. Driver access is restricted to fixed, read-only sensor snapshots.

pub mod admin;
mod background;
mod cleanup;
mod diagnostics;
mod disk;
pub mod driver;
pub mod folder;
pub mod handle_close;
pub mod handle_rules;
mod handle_store;
mod handles;
mod holders;
pub mod inspector;
mod install;
mod layout;
mod network;
mod operations;
mod owner;
mod pe_version;
mod pipe;
mod pipe_server;
pub mod platform;
mod poller;
pub mod portable_cleanup;
mod protocol;
mod registration;
mod security;
mod sensors;
mod server;
mod snapshot;
pub mod taskmgr;
mod uac;
pub mod user_pipe;
mod util;
mod verified;

pub use admin::AdminError;
pub use background::{NetworkClient, RuleRunner};
pub use diagnostics::ServiceDiagnostics;
pub use disk::DiskClient;
pub use driver::{DriverError, ForeignDriverReason};
pub use install::{ManageServiceAction, RepairAction, ServiceState, ServiceStatus, manage, status};
pub use network::NetworkFrame;
pub use protocol::{Operation, Reply, RpcOperation};
pub use sensors::{MAX_SENSOR_POLL, SensorClient};
pub use util::{Damage, ServiceIssue, UnsafeReason, issue_for_path};

pub const SERVICE_NAME: &str = if cfg!(debug_assertions) {
    "ArgusPrivilegedDev"
} else {
    "ArgusPrivileged"
};

/// Whether `name` is the privileged service of either build, which only
/// its own install and uninstall change.
pub fn is_own_service(name: &str) -> bool {
    name.eq_ignore_ascii_case("ArgusPrivileged") || name.eq_ignore_ascii_case("ArgusPrivilegedDev")
}
const PIPE_NAME: &str = if cfg!(debug_assertions) {
    r"\\.\pipe\Argus.Privileged.Dev.v1"
} else {
    r"\\.\pipe\Argus.Privileged.v1"
};
const SERVICE_ARG: &str = "--argus-service";
const INSTALL_ARG: &str = "--argus-service-manage";
/// Run by the NSIS uninstaller once the user agreed to remove the service too.
const REMOVE_ARG: &str = "--argus-service-remove";
/// Run by the NSIS installer after it replaced argus.exe: updates an
/// installed service in the same elevation.
const REFRESH_ARG: &str = "--argus-service-refresh";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const PROTOCOL: u32 = 15;

/// Handle service/helper modes before starting the native UI, its singleton or sampler.
pub fn run_mode() -> Option<i32> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some(driver::MANAGE_ARG) if args.len() == 1 => {
            Some(diagnostics::helper("sensor driver helper", || {
                driver::run_helper(false)
            }))
        }
        Some(driver::REPLACE_ARG) if args.len() == 1 => {
            Some(diagnostics::helper("sensor driver helper", || {
                driver::run_helper(true)
            }))
        }
        Some(handles::WORKER_ARG) if args.len() == 2 => Some(handles::worker(&args[1]) as i32),
        Some(inspector::WORKER_ARG) if args.len() == 2 => Some(inspector::worker(&args[1]) as i32),
        Some(handle_close::WORKER_ARG) if args.len() == 1 => Some(handle_close::worker()),
        Some(handle_close::PIPE_WORKER_ARG) if args.len() == 3 => Some(
            args[2]
                .parse()
                .map_or(87, |pid| handle_close::pipe_worker(&args[1], pid)),
        ),
        Some(SERVICE_ARG) if args.len() == 1 => {
            argus_core::diagnostics::capture_helper_failures();
            Some(server::dispatch().map_or_else(|e| e as i32, |_| 0))
        }
        Some(INSTALL_ARG) if args.len() == 3 => {
            Some(diagnostics::helper("privileged service helper", || {
                install::run_helper(&args[1], &args[2])
            }))
        }
        Some(REMOVE_ARG) if args.len() == 1 => Some(remove_for_uninstall()),
        // Not a diagnostics::helper: a report it saved would recreate the folder.
        Some(driver::CLEANUP_ARG) if args.len() == 1 => {
            Some(driver::remove_setup_folder().map_or_else(|e| e as i32, |_| 0))
        }
        Some(REFRESH_ARG) if args.len() == 1 => Some(diagnostics::helper(
            "installer service refresh",
            install::refresh,
        )),
        Some(
            SERVICE_ARG
            | INSTALL_ARG
            | REMOVE_ARG
            | REFRESH_ARG
            | handles::WORKER_ARG
            | inspector::WORKER_ARG
            | handle_close::WORKER_ARG
            | handle_close::PIPE_WORKER_ARG
            | driver::MANAGE_ARG
            | driver::REPLACE_ARG
            | driver::CLEANUP_ARG,
        ) => Some(87),
        _ => None,
    }
}

/// Uninstalls the service through the same UAC helper as the settings page,
/// which restores the system task manager first. 0 when nothing is left
/// installed; the uninstaller asks the user what to do otherwise.
fn remove_for_uninstall() -> i32 {
    match status() {
        // Nothing registered, though files may be left: another program (a
        // security product, say) deleted the registration. They go without a
        // question, and never hold up the uninstall: the uninstaller already
        // runs elevated, and a removal deletes only by name.
        Ok(s) if s.state == ServiceState::NotInstalled => {
            let _ = crate::util::stage(
                "privileged service leftover removal",
                install::run_helper("uninstall", ""),
            );
            0
        }
        _ => match manage(ManageServiceAction::Uninstall) {
            // Deleted, with its files: a registration that another program's
            // handle still keeps goes when that closes.
            Ok(s)
                if matches!(
                    s.state,
                    ServiceState::NotInstalled | ServiceState::DeletePending
                ) =>
            {
                0
            }
            // The uninstaller reads the exit code alone; a script that runs
            // this command gets the reason too.
            Ok(s) => {
                eprintln!("the privileged service is still installed: {:?}", s.state);
                1
            }
            Err(issue) => {
                eprintln!("the privileged service was not removed: {issue:?}");
                1
            }
        },
    }
}

/// The running service this host talks to, verified and pinned for as long
/// as the cache keeps it (`verified`). Wired here, so that the cache does
/// not name the installation whose check it runs.
pub(crate) fn service() -> &'static verified::VerifiedService {
    static SERVICE: std::sync::OnceLock<verified::VerifiedService> = std::sync::OnceLock::new();
    SERVICE.get_or_init(|| verified::VerifiedService::new(verified::TTL, install::running_pid))
}

/// Handle queries are read-only, so a failed service query can safely fall
/// back to the current account. Keep its failure visible with partial results.
pub fn find_handle_lockers(paths: Vec<String>) -> argus_core::handles::HandleReport {
    use argus_core::actions::ActionError;
    use argus_core::handles::HandleFailure;
    let service = service().request(
        PIPE_NAME,
        Operation::FindHandles {
            paths: paths.clone(),
        },
        std::time::Duration::from_secs(20),
    );
    let fallback = match service {
        Ok(Some(Reply::Handles(mut report))) if report.summary.available => {
            report.summary.via_service = true;
            return report;
        }
        Ok(Some(Reply::Handles(report))) => Fallback::ServiceFailed(Box::new(
            report.summary.error.unwrap_or(HandleFailure::Unavailable),
        )),
        Ok(None) => Fallback::NoService,
        Ok(Some(Reply::Error(error @ ActionError::Os { .. }))) => {
            Fallback::ServiceFailed(Box::new(HandleFailure::from_action_error(error)))
        }
        Ok(Some(Reply::Error(_))) => Fallback::IncompleteLocal,
        Ok(_) => Fallback::Outdated,
        Err(code) => Fallback::Unavailable {
            code,
            path: util::error_path(code, install::directory().ok().as_deref()),
        },
    };
    let mut report = handles::scan_local(paths);
    report.summary.error = fallback.error(report.summary.error.take());
    report
}

/// Why handles were scanned locally rather than by the service.
enum Fallback {
    NoService,
    IncompleteLocal,
    Outdated,
    Unavailable {
        code: u32,
        path: Option<String>,
    },
    /// The service's scan failed with this error.
    ServiceFailed(Box<argus_core::handles::HandleFailure>),
}

impl Fallback {
    /// The structured failure for a local scan that ended with `local`.
    fn error(
        self,
        local: Option<argus_core::handles::HandleFailure>,
    ) -> Option<argus_core::handles::HandleFailure> {
        use argus_core::handles::HandleFailure;
        match self {
            Self::NoService => local,
            Self::IncompleteLocal => Some(HandleFailure::ServiceIncompleteLocal {
                local: local.map(Box::new),
            }),
            Self::Outdated => Some(HandleFailure::ServiceOutdated {
                local: local.map(Box::new),
            }),
            Self::Unavailable { code, path } => Some(HandleFailure::ServiceUnavailable {
                code,
                path,
                local: local.map(Box::new),
            }),
            Self::ServiceFailed(error) if local.as_ref() == Some(error.as_ref()) => {
                Some(HandleFailure::BothIncomplete { error })
            }
            Self::ServiceFailed(service) => Some(HandleFailure::ServiceIncomplete {
                service,
                local: local.map(Box::new),
            }),
        }
    }
}

/// On-demand disk reads reuse only an already-running, authenticated service.
/// Basic identity and NVMe data remain available without it.
pub fn disk_details(index: u32) -> argus_core::hardware::disk_details::DiskDetails {
    use argus_core::hardware::SupportLog;
    use std::sync::{LazyLock, Mutex, PoisonError};
    static SUPPORT: LazyLock<Mutex<SupportLog>> = LazyLock::new(Default::default);
    let details = read_disk_details(index);
    SUPPORT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .note_disk(&details);
    details
}

fn read_disk_details(index: u32) -> argus_core::hardware::disk_details::DiskDetails {
    use argus_core::hardware::disk_details::{self, DiskQuery, DiskQueryState, DiskQueryStatus};
    let mut local = disk_details::query(index);
    if !local.needs_smart_supplement() {
        return local;
    }
    let state = match route(Operation::DiskDetails { index }) {
        Ok(Routed::Replied(reply)) => match *reply {
            Reply::DiskDetails(mut details) if details.index == index => {
                details.via_service = true;
                details.refresh_ata_health();
                return *details;
            }
            _ => DiskQueryState::Unavailable,
        },
        Ok(Routed::Absent) => DiskQueryState::ServiceUnavailable,
        Ok(Routed::Outdated) => DiskQueryState::ServiceOutdated,
        Err(_) => DiskQueryState::Unavailable,
    };
    local.queries.push(DiskQueryStatus {
        query: DiskQuery::Service,
        state,
        win32_error: None,
    });
    local
}

/// Frames of a power table that is not decoded, for a support report. Asked
/// for by the user only; it takes a second or two.
pub fn smu_table_sample() -> argus_core::hardware::SmuTableSample {
    use argus_core::hardware::{SmuSampleState, SmuTableSample};
    let state = match route(Operation::SmuTableSample {}) {
        Ok(Routed::Replied(reply)) => match *reply {
            Reply::SmuTable(sample) => return sensors::with_candidates(*sample),
            _ => SmuSampleState::Unavailable,
        },
        Ok(Routed::Absent) => SmuSampleState::ServiceUnavailable,
        Ok(Routed::Outdated) => SmuSampleState::ServiceOutdated,
        Err(_) => SmuSampleState::Unavailable,
    };
    SmuTableSample {
        state,
        ..Default::default()
    }
}

/// None means no service is installed. Once connected, never retry a mutation
/// locally: a lost reply does not tell us whether the operation already ran.
pub fn request(operation: Operation) -> Result<Option<Reply>, ServiceIssue> {
    let install_dir = install::directory().ok();
    util::stage(
        "privileged operation service request",
        service().request(PIPE_NAME, operation, pipe::REQUEST_TIMEOUT),
    )
    .map_err(|code| util::issue(code, install_dir.as_deref()))
}

/// How the privileged service took an operation of the host.
pub enum Routed {
    /// No service runs for this account: the host acts with its own rights.
    Absent,
    /// The service rejected the protocol or client image without
    /// running it: the host may act with its own rights; where those fall
    /// short, the service needs an update.
    Outdated,
    Replied(Box<Reply>),
}

/// Like `request`, telling an outdated service from a failed one. The only
/// error after which the host may still act itself is `Outdated`.
pub fn route(operation: Operation) -> Result<Routed, ServiceIssue> {
    let install_dir = install::directory().ok();
    match service().request(PIPE_NAME, operation, pipe::REQUEST_TIMEOUT) {
        Ok(None) => Ok(Routed::Absent),
        Ok(Some(reply)) => Ok(Routed::Replied(Box::new(reply))),
        Err(util::INCOMPATIBLE | util::CLIENT_MISMATCH) => Ok(Routed::Outdated),
        Err(code) => Err(util::issue(code, install_dir.as_deref())),
    }
}

/// What went wrong according to `status`, in fixed words for the diagnostic
/// log. None without an error, and when the only one is that another account
/// owns the service, which the log says anyway.
pub fn status_issue(status: &ServiceStatus) -> Option<std::borrow::Cow<'static, str>> {
    match status.error.as_ref()? {
        ServiceIssue::OtherOwner => None,
        issue => Some(issue.diagnostic()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::handles::HandleFailure;

    #[test]
    fn status_issue_names_the_cause_in_fixed_words() {
        let issue = |error: Option<ServiceIssue>| {
            status_issue(&ServiceStatus {
                authorized: true,
                error,
                ..ServiceStatus::new(ServiceState::Running)
            })
            .map(|s| s.into_owned())
        };
        assert_eq!(issue(None), None);
        assert_eq!(issue(Some(ServiceIssue::OtherOwner)), None);
        assert_eq!(
            issue(Some(ServiceIssue::Incompatible)).as_deref(),
            Some("incompatible protocol")
        );
        assert_eq!(
            issue(Some(ServiceIssue::Timeout)).as_deref(),
            Some("timeout")
        );
        assert_eq!(
            issue(Some(ServiceIssue::Os { code: 109 })),
            Some(argus_core::diagnostics::code(109))
        );
        assert_eq!(
            issue(Some(ServiceIssue::Os { code: 5 })),
            Some(argus_core::diagnostics::code(5))
        );
    }

    #[test]
    fn a_failure_shared_by_the_service_and_the_local_scan_is_shown_once() {
        let error = HandleFailure::Action {
            error: argus_core::actions::ActionError::Os { code: 0xC000_0004 },
        };
        let once = Fallback::ServiceFailed(Box::new(error.clone()))
            .error(Some(error.clone()))
            .unwrap();
        assert_eq!(
            once,
            HandleFailure::BothIncomplete {
                error: Box::new(error.clone())
            }
        );
        let local = HandleFailure::Action {
            error: argus_core::actions::ActionError::Os { code: 0xC000_0022 },
        };
        let both = Fallback::ServiceFailed(Box::new(error.clone()))
            .error(Some(local.clone()))
            .unwrap();
        assert_eq!(
            both,
            HandleFailure::ServiceIncomplete {
                service: Box::new(error.clone()),
                local: Some(Box::new(local)),
            }
        );
        let only_service = Fallback::ServiceFailed(Box::new(error.clone()))
            .error(None)
            .unwrap();
        assert_eq!(
            only_service,
            HandleFailure::ServiceIncomplete {
                service: Box::new(error.clone()),
                local: None,
            }
        );
        assert_eq!(Fallback::NoService.error(None), None);
        assert_eq!(Fallback::NoService.error(Some(error.clone())), Some(error));
    }
}
