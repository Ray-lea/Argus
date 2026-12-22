//! The host's answers the interface holds, each as the type the host answers
//! in.
//!
//! `Answer` names an answer and `Held` keeps it. Not kept here are the lists
//! the tables show (`NetworkLists`) and what the history page asks about the
//! window it shows: the page keeps those with what it asked (`HistoryState`).
//! A fixture gives them unasked, and they wait here for the page
//! (`GivenHistory`).

use std::collections::HashMap;
use std::rc::Rc;

use argus_app::commands::{AppInfo, HistoryUsageView};
use argus_core::Signature;
use argus_core::details::ProcessDetails;
use argus_core::filelock::LockReport;
use argus_core::hardware::disk_details::DiskDetails;
use argus_core::hardware_test::HardwareTestResult;
use argus_core::history::{
    HistoryChannel, HistoryEvents, HistoryFrame, HistorySeries, HistoryTable,
};
use argus_core::rules::RuleStats;
use argus_core::watch::WatchView;
use argus_service::ServiceStatus;

use super::answers::Answer;
use crate::app_command::AppReply;
use crate::explorer::Identity;
use crate::settings::SettingsView;
use crate::updater::UpdateStatus;

/// What the interface has of an answer it asks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::frontend) enum Heard<T> {
    /// Not answered yet.
    #[default]
    NotYet,
    /// Answered, and there is nothing: the command said so, or the answer
    /// could not be read and is waited for no longer.
    Nothing,
    Told(T),
}

impl<T> Heard<T> {
    /// What was told, if anything was.
    pub(in crate::frontend) fn get(&self) -> Option<&T> {
        match self {
            Self::Told(told) => Some(told),
            Self::NotYet | Self::Nothing => None,
        }
    }

    /// Whether the answer came, whatever it said.
    pub(in crate::frontend) fn came(&self) -> bool {
        !matches!(self, Self::NotYet)
    }

    /// Whether the answer came and said `told`.
    fn said(&self, told: Option<&T>) -> bool
    where
        T: PartialEq,
    {
        match self {
            Self::NotYet => false,
            Self::Nothing => told.is_none(),
            Self::Told(held) => told == Some(held),
        }
    }
}

impl<T> From<Option<T>> for Heard<T> {
    fn from(told: Option<T>) -> Self {
        told.map_or(Self::Nothing, Self::Told)
    }
}

/// A fixture's points: the series the host would have answered with, and
/// the window and the buckets' origin it would have been asked for.
pub(in crate::frontend) struct GivenPoints {
    pub(in crate::frontend) from: i64,
    pub(in crate::frontend) to: i64,
    pub(in crate::frontend) origin: i64,
    pub(in crate::frontend) series: HistorySeries,
}

/// A fixture's range table, and the window it would have been asked for.
pub(in crate::frontend) struct GivenTable {
    pub(in crate::frontend) from: i64,
    pub(in crate::frontend) to: i64,
    pub(in crate::frontend) table: Rc<HistoryTable>,
}

/// What a fixture gives in place of the history page's queries about the
/// window it shows. Each is shared as given, so that the page tells a newer
/// one by its being another.
#[derive(Default)]
pub(in crate::frontend) struct GivenHistory {
    pub(in crate::frontend) points: Option<Rc<GivenPoints>>,
    pub(in crate::frontend) channels: Option<Vec<HistoryChannel>>,
    /// The frame of every moment; nothing when none is recorded.
    pub(in crate::frontend) frame: Heard<Rc<HistoryFrame>>,
    /// The table of every range.
    pub(in crate::frontend) table: Option<GivenTable>,
    /// The first and the last record; nothing while nothing is recorded.
    pub(in crate::frontend) range: Heard<(i64, i64)>,
}

/// The answers held.
pub(in crate::frontend) struct Held {
    /// The settings and what goes with them, read at start and told again by
    /// every command that changes them.
    pub(in crate::frontend) settings: SettingsView,
    /// What the application is, told once at start.
    pub(in crate::frontend) info: AppInfo,
    pub(in crate::frontend) privilege: Heard<ServiceStatus>,
    pub(in crate::frontend) updates: Heard<UpdateStatus>,
    pub(in crate::frontend) taskmgr: Heard<argus_service::taskmgr::Status>,
    pub(in crate::frontend) administrator: Heard<argus_service::admin::Status>,
    /// The administrator mode's status as first told, at start: whether an
    /// administrator start fell back to standard permissions
    /// (`announce_administrator`). Later answers leave it: one that a change
    /// made since brings, before the window first shows, is not the start's.
    pub(in crate::frontend) administrator_at_start: Option<argus_service::admin::Status>,
    pub(in crate::frontend) ai_access: Heard<argus_app::automation::AccessStatus>,
    /// The process watch; nothing while no process is watched.
    pub(in crate::frontend) process_watch: Heard<WatchView>,
    pub(in crate::frontend) task_overview: Heard<argus_app::tasks_timeline::TaskOverview>,
    pub(in crate::frontend) task_series: Heard<argus_app::tasks_timeline::TaskSeriesView>,
    pub(in crate::frontend) lockers: Heard<LockReport>,
    pub(in crate::frontend) desktop_shell: Heard<Identity>,
    /// The registered debugger; nothing when none is.
    pub(in crate::frontend) debugger: Heard<String>,
    pub(in crate::frontend) rule_stats: Heard<HashMap<String, RuleStats>>,
    /// The plug-and-play device tree read for the hardware page.
    pub(in crate::frontend) devices: Heard<argus_core::devices::DeviceTree>,
    /// Each device's details, by its instance id.
    pub(in crate::frontend) device_details: HashMap<String, argus_core::devices::DeviceDetails>,
    /// The fixed local volumes and their space.
    pub(in crate::frontend) volumes: Heard<Vec<argus_core::volumes::VolumeSpace>>,
    /// The cleanup scan of the whitelisted categories.
    pub(in crate::frontend) cleanup_scan: Heard<Vec<argus_core::cleanup::CleanupCategory>>,
    /// The result of the last cleanup.
    pub(in crate::frontend) cleanup_result: Heard<argus_core::cleanup::CleanupResult>,
    /// The installed programs and their uninstallers.
    pub(in crate::frontend) installed_apps: Heard<Vec<argus_core::apps::InstalledApp>>,
    /// The outcome of the last device write operation.
    pub(in crate::frontend) device_op: Heard<argus_service::DeviceOpOutcome>,
    /// The third-party driver packages read for the driver manager.
    pub(in crate::frontend) driver_packages: Heard<Vec<argus_core::device_drivers::DriverPackage>>,
    /// The result of the last online driver search.
    pub(in crate::frontend) driver_updates: Heard<argus_core::device_drivers::DriverUpdateSearch>,
    pub(in crate::frontend) history_usage: Heard<HistoryUsageView>,
    /// The range picker's hours: the days recorded, in buckets of an hour.
    pub(in crate::frontend) history_days: Heard<HistorySeries>,
    /// The range picker's events.
    pub(in crate::frontend) history_events: Heard<HistoryEvents>,
    /// A fixture's answers to the history page's own queries.
    pub(in crate::frontend) history_given: GivenHistory,
    /// Each process's details, by the key of its row: those asked for
    /// lately, as the details pane drops the rest (`details_track`).
    pub(in crate::frontend) details: HashMap<String, ProcessDetails>,
    /// The signatures asked for beside them, kept as long.
    pub(in crate::frontend) signatures: HashMap<String, Signature>,
    pub(in crate::frontend) inspector: Option<std::sync::Arc<argus_core::inspector::Report>>,
    /// Each disk's details, by its index.
    pub(in crate::frontend) disk_details: HashMap<u64, DiskDetails>,
    /// Each hardware test's last result, by its item and test kind key.
    pub(in crate::frontend) hardware_tests: HashMap<String, HardwareTestResult>,
}

impl Held {
    pub(in crate::frontend) fn new(settings: SettingsView, info: AppInfo) -> Self {
        Self {
            inspector: None,
            settings,
            info,
            privilege: Heard::NotYet,
            updates: Heard::NotYet,
            taskmgr: Heard::NotYet,
            administrator: Heard::NotYet,
            administrator_at_start: None,
            ai_access: Heard::NotYet,
            process_watch: Heard::NotYet,
            task_overview: Heard::NotYet,
            task_series: Heard::NotYet,
            lockers: Heard::NotYet,
            desktop_shell: Heard::NotYet,
            debugger: Heard::NotYet,
            rule_stats: Heard::NotYet,
            devices: Heard::NotYet,
            device_details: HashMap::new(),
            volumes: Heard::NotYet,
            cleanup_scan: Heard::NotYet,
            cleanup_result: Heard::NotYet,
            installed_apps: Heard::NotYet,
            device_op: Heard::NotYet,
            driver_packages: Heard::NotYet,
            driver_updates: Heard::NotYet,
            history_usage: Heard::NotYet,
            history_days: Heard::NotYet,
            history_events: Heard::NotYet,
            history_given: GivenHistory::default(),
            details: HashMap::new(),
            signatures: HashMap::new(),
            disk_details: HashMap::new(),
            hardware_tests: HashMap::new(),
        }
    }

    /// Whether `reply`, asked for as `answer`, says what is held already: a
    /// repeated read that changed nothing. Only the answers the pages read
    /// again and again are compared (`backend::polled`).
    pub(in crate::frontend) fn says_the_same(&self, answer: &Answer, reply: &AppReply) -> bool {
        match (answer, reply) {
            (Answer::Privilege, AppReply::PrivilegedServiceStatus(told)) => {
                self.privilege.said(Some(told))
            }
            (Answer::Updates, AppReply::UpdateStatus(told)) => self.updates.said(Some(told)),
            (Answer::Taskmgr, AppReply::TaskManagerStatus(told)) => self.taskmgr.said(Some(told)),
            (Answer::AiAccess, AppReply::AiAccessStatus(told)) => self.ai_access.said(Some(told)),
            (Answer::DesktopShell, AppReply::DesktopShell(told)) => {
                self.desktop_shell.said(told.as_ref())
            }
            (Answer::Debugger, AppReply::OptionalText(told)) => self.debugger.said(told.as_ref()),
            (Answer::RuleStats, AppReply::RuleStats(told)) => self.rule_stats.said(Some(told)),
            (Answer::Devices, AppReply::Devices(told)) => self.devices.said(Some(told)),
            (Answer::Volumes, AppReply::Volumes(told)) => self.volumes.said(Some(told)),
            (Answer::CleanupScan, AppReply::CleanupScan(told)) => {
                self.cleanup_scan.said(Some(told))
            }
            (Answer::CleanupResult, AppReply::CleanupResult(told)) => {
                self.cleanup_result.said(Some(told))
            }
            (Answer::InstalledApps, AppReply::InstalledApps(told)) => {
                self.installed_apps.said(Some(told))
            }
            (Answer::DeviceOp, AppReply::DeviceOp(told)) => self.device_op.said(Some(told)),
            (Answer::HistoryUsage, AppReply::HistoryUsage(told)) => {
                self.history_usage.said(Some(told))
            }
            _ => false,
        }
    }

    /// Keeps `reply` as `answer`. False when the reply is not what that
    /// answer is told in, or the answer is not kept here: nothing changed.
    pub(in crate::frontend) fn keep(&mut self, answer: &Answer, reply: &AppReply) -> bool {
        match (answer, reply) {
            (Answer::Settings, AppReply::Settings(told)) => self.settings = told.clone(),
            (Answer::Privilege, AppReply::PrivilegedServiceStatus(told)) => {
                self.privilege = Heard::Told(told.clone());
            }
            (Answer::Updates, AppReply::UpdateStatus(told)) => {
                self.updates = Heard::Told(told.clone());
            }
            (Answer::Taskmgr, AppReply::TaskManagerStatus(told)) => {
                self.taskmgr = Heard::Told(told.clone());
            }
            (Answer::Administrator, AppReply::AdministratorStatus(told)) => {
                self.administrator_at_start
                    .get_or_insert_with(|| told.clone());
                self.administrator = Heard::Told(told.clone());
            }
            (Answer::AiAccess, AppReply::AiAccessStatus(told)) => {
                self.ai_access = Heard::Told(told.clone());
            }
            (Answer::ProcessWatch, AppReply::WatchProcess(told)) => {
                self.process_watch = told.clone().into();
            }
            (Answer::TaskOverview, AppReply::TaskOverview(told)) => {
                self.task_overview = Heard::Told(told.clone());
            }
            (Answer::TaskSeries, AppReply::TaskSeries(told)) => {
                self.task_series = Heard::Told(told.clone());
            }
            (Answer::Lockers, AppReply::LockReport(told)) => {
                self.lockers = Heard::Told(told.clone());
            }
            (Answer::DesktopShell, AppReply::DesktopShell(told)) => {
                self.desktop_shell = (*told).into();
            }
            (Answer::Debugger, AppReply::OptionalText(told)) => {
                self.debugger = told.clone().into();
            }
            (Answer::RuleStats, AppReply::RuleStats(told)) => {
                self.rule_stats = Heard::Told(told.clone());
            }
            (Answer::Devices, AppReply::Devices(told)) => {
                self.devices = Heard::Told(told.clone());
            }
            (Answer::DeviceDetails(id), AppReply::DeviceDetails(told)) => match told {
                Some(details) => {
                    self.device_details.insert(id.clone(), details.clone());
                }
                None => {
                    self.device_details.remove(id);
                }
            },
            (Answer::Volumes, AppReply::Volumes(told)) => {
                self.volumes = Heard::Told(told.clone());
            }
            (Answer::CleanupScan, AppReply::CleanupScan(told)) => {
                self.cleanup_scan = Heard::Told(told.clone());
            }
            (Answer::CleanupResult, AppReply::CleanupResult(told)) => {
                self.cleanup_result = Heard::Told(told.clone());
            }
            (Answer::InstalledApps, AppReply::InstalledApps(told)) => {
                self.installed_apps = Heard::Told(told.clone());
            }
            (Answer::DeviceOp, AppReply::DeviceOp(told)) => {
                self.device_op = Heard::Told(told.clone());
            }
            (Answer::DriverPackages, AppReply::DriverPackages(told)) => {
                self.driver_packages = Heard::Told(told.clone());
            }
            (Answer::DriverUpdates, AppReply::DriverUpdates(told)) => {
                self.driver_updates = Heard::Told(told.clone());
            }
            (Answer::HistoryUsage, AppReply::HistoryUsage(told)) => {
                self.history_usage = Heard::Told(told.clone());
            }
            (Answer::HistoryDays, AppReply::Series(told)) => {
                self.history_days = Heard::Told(told.clone());
            }
            (Answer::HistoryEvents, AppReply::HistoryEvents(told)) => {
                self.history_events = Heard::Told(told.clone());
            }
            (Answer::Details(key), AppReply::ProcessDetails(told)) => {
                self.details.insert(key.clone(), told.clone());
            }
            (Answer::Signature(key), AppReply::Signature(told)) => {
                self.signatures.insert(key.clone(), told.clone());
            }
            (Answer::Inspector, AppReply::Inspection(told)) => {
                self.inspector = Some(std::sync::Arc::new(told.clone()));
            }
            (Answer::DiskDetails(index), AppReply::DiskDetails(told)) => {
                self.disk_details.insert(*index, (**told).clone());
            }
            (Answer::HardwareTest(key), AppReply::HardwareTest(told)) => {
                self.hardware_tests.insert(key.clone(), (**told).clone());
            }
            _ => return false,
        }
        true
    }

    /// Drops what is held of `answer`, which is then awaited again. The
    /// settings and what the application is are never dropped.
    pub(in crate::frontend) fn forget(&mut self, answer: &Answer) {
        match answer {
            Answer::Privilege => self.privilege = Heard::NotYet,
            Answer::Updates => self.updates = Heard::NotYet,
            Answer::Taskmgr => self.taskmgr = Heard::NotYet,
            Answer::Administrator => self.administrator = Heard::NotYet,
            Answer::AiAccess => self.ai_access = Heard::NotYet,
            Answer::ProcessWatch => self.process_watch = Heard::NotYet,
            Answer::TaskOverview => self.task_overview = Heard::NotYet,
            Answer::TaskSeries => self.task_series = Heard::NotYet,
            Answer::Lockers => self.lockers = Heard::NotYet,
            Answer::DesktopShell => self.desktop_shell = Heard::NotYet,
            Answer::Debugger => self.debugger = Heard::NotYet,
            Answer::RuleStats => self.rule_stats = Heard::NotYet,
            Answer::Devices => self.devices = Heard::NotYet,
            Answer::DeviceDetails(id) => {
                self.device_details.remove(id);
            }
            Answer::Volumes => self.volumes = Heard::NotYet,
            Answer::CleanupScan => self.cleanup_scan = Heard::NotYet,
            Answer::CleanupResult => self.cleanup_result = Heard::NotYet,
            Answer::InstalledApps => self.installed_apps = Heard::NotYet,
            Answer::DeviceOp => self.device_op = Heard::NotYet,
            Answer::DriverPackages => self.driver_packages = Heard::NotYet,
            Answer::DriverUpdates => self.driver_updates = Heard::NotYet,
            Answer::HistoryUsage => self.history_usage = Heard::NotYet,
            Answer::HistoryDays => self.history_days = Heard::NotYet,
            Answer::HistoryEvents => self.history_events = Heard::NotYet,
            Answer::Details(key) => {
                self.details.remove(key);
            }
            Answer::Signature(key) => {
                self.signatures.remove(key);
            }
            Answer::Inspector => {
                self.inspector = None;
            }
            Answer::DiskDetails(index) => {
                self.disk_details.remove(index);
            }
            Answer::HardwareTest(key) => {
                self.hardware_tests.remove(key);
            }
            _ => {}
        }
    }

    /// Whether `answer` has come, whatever it said: for one of the history
    /// page's own queries, whether a fixture gave it. False for an answer
    /// that is not kept here.
    pub(in crate::frontend) fn has(&self, answer: &Answer) -> bool {
        let given = &self.history_given;
        match answer {
            Answer::Settings | Answer::Info => true,
            Answer::Privilege => self.privilege.came(),
            Answer::Updates => self.updates.came(),
            Answer::Taskmgr => self.taskmgr.came(),
            Answer::Administrator => self.administrator.came(),
            Answer::AiAccess => self.ai_access.came(),
            Answer::ProcessWatch => self.process_watch.came(),
            Answer::TaskOverview => self.task_overview.came(),
            Answer::TaskSeries => self.task_series.came(),
            Answer::Lockers => self.lockers.came(),
            Answer::DesktopShell => self.desktop_shell.came(),
            Answer::Debugger => self.debugger.came(),
            Answer::RuleStats => self.rule_stats.came(),
            Answer::Devices => self.devices.came(),
            Answer::DeviceDetails(id) => self.device_details.contains_key(id),
            Answer::Volumes => self.volumes.came(),
            Answer::CleanupScan => self.cleanup_scan.came(),
            Answer::CleanupResult => self.cleanup_result.came(),
            Answer::InstalledApps => self.installed_apps.came(),
            Answer::DeviceOp => self.device_op.came(),
            Answer::DriverPackages => self.driver_packages.came(),
            Answer::DriverUpdates => self.driver_updates.came(),
            Answer::HistoryUsage => self.history_usage.came(),
            Answer::HistoryDays => self.history_days.came(),
            Answer::HistoryEvents => self.history_events.came(),
            Answer::HistoryPoints => given.points.is_some(),
            Answer::HistoryChannels => given.channels.is_some(),
            Answer::HistoryFrame => given.frame.came(),
            Answer::HistoryTable => given.table.is_some(),
            Answer::HistoryRange => given.range.came(),
            Answer::Details(key) => self.details.contains_key(key),
            Answer::Signature(key) => self.signatures.contains_key(key),
            Answer::Inspector => self.inspector.is_some(),
            Answer::DiskDetails(index) => self.disk_details.contains_key(index),
            Answer::HardwareTest(key) => self.hardware_tests.contains_key(key),
            _ => false,
        }
    }

    /// What a fresh installation holds before anything is answered.
    #[cfg(test)]
    pub(in crate::frontend) fn fresh() -> Self {
        Self::new(
            SettingsView::default(),
            AppInfo {
                version: "1.0.0".into(),
                build: "1.0.0".into(),
                build_kind: argus_app::config::BuildKind::Stable,
                windows: None,
                elevated: false,
                updated: false,
                task_manager: false,
                portable: false,
                kernel_sensors_supported: false,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    // Named imports keep the glob-imported GPUI `test` macro out of scope.
    use super::{Heard, Held};
    use crate::app_command::AppReply;
    use crate::frontend::answers::Answer;

    fn debugger(name: Option<&str>) -> AppReply {
        AppReply::OptionalText(name.map(str::to_owned))
    }

    #[test]
    fn an_answer_is_awaited_until_it_comes_and_again_once_forgotten() {
        let mut held = Held::fresh();
        assert!(!held.has(&Answer::Debugger));
        // That no debugger is registered is an answer too.
        assert!(held.keep(&Answer::Debugger, &debugger(None)));
        assert!(held.has(&Answer::Debugger));
        assert_eq!(held.debugger, Heard::Nothing);
        assert_eq!(held.debugger.get(), None);
        assert!(held.keep(&Answer::Debugger, &debugger(Some("windbg.exe"))));
        assert_eq!(held.debugger.get().map(String::as_str), Some("windbg.exe"));
        held.forget(&Answer::Debugger);
        assert!(!held.has(&Answer::Debugger));
        assert_eq!(held.debugger, Heard::NotYet);
    }

    #[test]
    fn a_reply_of_another_kind_changes_nothing() {
        let mut held = Held::fresh();
        assert!(!held.keep(&Answer::Privilege, &debugger(None)));
        assert!(!held.has(&Answer::Privilege));
        assert!(!held.keep(&Answer::HistoryDays, &debugger(None)));
        assert!(!held.has(&Answer::HistoryDays));
        // The lists are kept elsewhere, and so is what the history page
        // asks about its window: its reply is the page's to take.
        assert!(!held.has(&Answer::Services));
        let table = AppReply::HistoryTable(Default::default());
        for answer in [Answer::HistoryTable, Answer::HistoryTrends] {
            assert!(!held.keep(&answer, &table));
            assert!(!held.has(&answer));
        }
    }

    #[test]
    fn the_range_pickers_hours_and_events_are_held() {
        let mut held = Held::fresh();
        let hours = AppReply::Series(argus_core::history::HistorySeries {
            ts: vec![3_600_000],
            ..Default::default()
        });
        assert!(held.keep(&Answer::HistoryDays, &hours));
        assert_eq!(
            held.history_days.get().map(|hours| hours.ts.as_slice()),
            Some(&[3_600_000][..])
        );
        // No event in the days asked for is an answer too.
        assert!(held.keep(
            &Answer::HistoryEvents,
            &AppReply::HistoryEvents(Default::default())
        ));
        assert!(held.has(&Answer::HistoryDays) && held.has(&Answer::HistoryEvents));
        held.forget(&Answer::HistoryEvents);
        assert!(!held.has(&Answer::HistoryEvents));
    }

    #[test]
    fn the_administrator_status_at_start_is_the_first_told() {
        use argus_service::admin::{AdminError, Status};
        let status = |error| {
            AppReply::AdministratorStatus(Status {
                error,
                ..Default::default()
            })
        };
        let mut held = Held::fresh();
        assert!(held.administrator_at_start.is_none());
        assert!(held.keep(&Answer::Administrator, &status(None)));
        // A change made since, even before the start's is announced, and
        // one asked for again, are not the start's.
        assert!(held.keep(&Answer::Administrator, &status(Some(AdminError::Busy))));
        held.forget(&Answer::Administrator);
        assert!(held.keep(&Answer::Administrator, &status(Some(AdminError::Fallback))));
        assert_eq!(
            held.administrator.get().and_then(|s| s.error.clone()),
            Some(AdminError::Fallback)
        );
        assert_eq!(
            held.administrator_at_start
                .as_ref()
                .map(|s| s.error.clone()),
            Some(None)
        );
    }

    #[test]
    fn what_a_fixture_gives_the_history_page_counts_as_answered() {
        use std::rc::Rc;
        let mut held = Held::fresh();
        let queries = [
            Answer::HistoryPoints,
            Answer::HistoryChannels,
            Answer::HistoryFrame,
            Answer::HistoryTable,
            Answer::HistoryRange,
        ];
        for answer in &queries {
            assert!(!held.has(answer), "{answer:?}");
        }
        let given = &mut held.history_given;
        given.points = Some(Rc::new(super::GivenPoints {
            from: 0,
            to: 1,
            origin: 0,
            series: Default::default(),
        }));
        given.channels = Some(Vec::new());
        // That no frame is recorded, and that nothing is, are answers.
        given.frame = Heard::Nothing;
        given.table = Some(super::GivenTable {
            from: 0,
            to: 1,
            table: Rc::default(),
        });
        given.range = Heard::Nothing;
        for answer in &queries {
            assert!(held.has(answer), "{answer:?}");
        }
    }

    #[test]
    fn a_repeated_read_says_the_same_only_once_the_answer_came() {
        let mut held = Held::fresh();
        let (none, some) = (debugger(None), debugger(Some("windbg.exe")));
        // The first answer is news, even when it says nothing.
        assert!(!held.says_the_same(&Answer::Debugger, &none));
        held.keep(&Answer::Debugger, &none);
        assert!(held.says_the_same(&Answer::Debugger, &none));
        assert!(!held.says_the_same(&Answer::Debugger, &some));
        held.keep(&Answer::Debugger, &some);
        assert!(held.says_the_same(&Answer::Debugger, &some));
        assert!(!held.says_the_same(&Answer::Debugger, &none));
    }

    #[test]
    fn an_unchanged_ai_access_status_says_the_same() {
        // The settings page reads it every poll: an identical answer must
        // not redraw the page.
        use argus_app::automation::AccessStatus;
        let mut held = Held::fresh();
        let closed = AppReply::AiAccessStatus(AccessStatus::default());
        let open = AppReply::AiAccessStatus(AccessStatus {
            listening: true,
            ..AccessStatus::default()
        });
        assert!(!held.says_the_same(&Answer::AiAccess, &closed));
        held.keep(&Answer::AiAccess, &closed);
        assert!(held.says_the_same(&Answer::AiAccess, &closed));
        assert!(!held.says_the_same(&Answer::AiAccess, &open));
    }

    #[test]
    fn the_settings_and_the_application_are_never_awaited() {
        let mut held = Held::fresh();
        assert!(held.has(&Answer::Settings) && held.has(&Answer::Info));
        held.forget(&Answer::Settings);
        held.forget(&Answer::Info);
        assert!(held.has(&Answer::Settings) && held.has(&Answer::Info));
    }

    #[test]
    fn details_are_held_for_each_row() {
        let mut held = Held::fresh();
        let (row, other) = (Answer::Details("4:1".into()), Answer::Details("8:1".into()));
        assert!(held.keep(&row, &AppReply::ProcessDetails(Default::default())));
        assert!(held.has(&row));
        assert!(!held.has(&other));
        held.forget(&row);
        assert!(!held.has(&row));
    }
}
