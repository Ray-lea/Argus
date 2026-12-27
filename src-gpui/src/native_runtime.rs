//! Application services and local notifications, independent of a browser runtime.
use crate::{
    AppState, HistoryDir, Latest,
    hotkey::HotkeyState,
    settings::SettingsStore,
    update_state::{UpdateStatus, Updates},
};
use argus_app::settings::DeskStyle;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI32, AtomicIsize, Ordering},
    },
};
pub use url::Url;
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

pub type Result<T> = anyhow::Result<T>;
pub use argus_app::channel::Channel;
pub struct Config {
    pub identifier: String,
}
pub struct Package {
    pub name: String,
}
#[derive(Clone)]
pub struct Paths {
    id: String,
}
impl Paths {
    pub(crate) fn new(identifier: String) -> Self {
        Self { id: identifier }
    }
}
/// Test identities may keep their folders below a root of their own, so that a
/// sandbox without access to the real application-data folders can run them.
const TEST_DATA_ROOT: &str = "ARGUS_TEST_DATA_ROOT";
impl Paths {
    fn directory(&self, base: &str) -> Result<PathBuf> {
        self.directory_in(base, |name| std::env::var_os(name))
    }
    /// `<base>\<identifier>`, or `<ARGUS_TEST_DATA_ROOT>\<base>\<identifier>`
    /// for a test identity when that root is set; other identities never move.
    fn directory_in(
        &self,
        base: &str,
        variable: impl Fn(&str) -> Option<std::ffi::OsString>,
    ) -> Result<PathBuf> {
        if self.id.starts_with("dev.argus.taskmanager.test.")
            && let Some(root) = variable(TEST_DATA_ROOT).filter(|root| !root.is_empty())
        {
            return Ok(PathBuf::from(root).join(base).join(&self.id));
        }
        Ok(PathBuf::from(
            variable(base)
                .ok_or_else(|| anyhow::anyhow!("application data directory unavailable"))?,
        )
        .join(&self.id))
    }
    pub fn app_config_dir(&self) -> Result<PathBuf> {
        self.directory("APPDATA")
    }
    pub fn app_local_data_dir(&self) -> Result<PathBuf> {
        self.directory("LOCALAPPDATA")
    }
    pub fn app_log_dir(&self) -> Result<PathBuf> {
        Ok(self.app_local_data_dir()?.join("logs"))
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeskMenuAction {
    Topmost,
    Locked,
    Hide,
    Settings,
    LookStrip,
    LookPanel(DeskStyle),
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RestoredInfo {
    pub from: String,
    pub away_ms: u64,
    pub background_interval_ms: Option<u64>,
    pub first_show: Option<bool>,
    /// The window came back for a page the user asked for
    /// (`shell::show_main_at_page`), not for the one it opens on.
    pub page_asked: bool,
}

/// The edge that stays where it is, as a position on screen, while the one
/// across is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixed {
    Left(i32),
    Right(i32),
}

impl Fixed {
    /// Where the left edge of a window `width` wide is.
    pub fn left(self, width: i32) -> i32 {
        match self {
            Self::Left(left) => left,
            Self::Right(right) => right - width,
        }
    }
}

/// An edge of the desktop monitor dragged to where its content would be
/// `width` physical pixels wide; `done` once the button went up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub fixed: Fixed,
    pub width: i32,
    pub done: bool,
}

#[derive(Clone, Debug)]
pub enum DesktopMonitorEvent {
    Moved([i32; 2]),
    Stretch(Stretch),
    Menu(DeskMenuAction),
    /// The pointer rests on a group of readings (`shell::desk_hovered`), or
    /// moved on to another after resting: the card of its device opens
    /// beside the monitor, or takes the place of the one open.
    Rest,
    /// A button went down on the monitor: the card that resting there
    /// opened goes.
    Press,
}

#[derive(Clone, Debug)]
pub enum WindowPickOutcome {
    Clicked,
    Cancelled,
    Picked { pid: u64, create_time: Option<i64> },
}

#[derive(Clone, Debug)]
pub enum HostEvent {
    UpdateStatus(UpdateStatus),
    ThemeChanged {
        dark: bool,
    },
    LanguageChanged,
    Blur,
    Restored(RestoredInfo),
    HotkeyChanged,
    ShowUpdate,
    /// The main window was closed while that exits Argus and takes these
    /// monitors with it (`Settings::closing_takes`): the interface asks
    /// first.
    CloseQuits(crate::settings::ShownMonitors),
    TrayPanel(crate::tray_anchor::Anchor),
    TrayCard {
        open: bool,
        anchor: Option<crate::tray_anchor::Anchor>,
    },
    TrayDismiss,
    TrayWarm {
        soon: bool,
    },
    DesktopMonitor(DesktopMonitorEvent),
    TaskbarMonitor(crate::tray_anchor::Anchor),
    /// The pointer rests on a reading of the taskbar monitor or on the mark
    /// counting those it has no room for (true, `shell::taskbar_hovered`):
    /// that reading's card or the card listing them opens, or takes the
    /// place of the one open; or it clicked there, or the monitor went
    /// (false). A card the pointer leaves for elsewhere goes by itself.
    TaskbarCard(bool),
    /// The readings the taskbar monitor has no room for changed
    /// (`shell::taskbar_cut`).
    TaskbarCut,
    /// Where the taskbar monitor lies changed while the settings page
    /// asks (`shell::taskbar_reach`).
    TaskbarReach,
    /// The taskbar monitor being moved along the taskbar changed, or
    /// stopped being moved (`shell::taskbar_adjusted`).
    TaskbarAdjust,
    FilesDropped(Vec<String>),
    TaskManagerReady,
    WindowPicked(WindowPickOutcome),
    /// A change `command` made in effect at once was not saved (saved off
    /// the interface thread, after the command answered).
    SettingsNotSaved {
        command: &'static str,
        error: String,
    },
    /// The history recorder has started failing to write its folder
    /// (`history::write_failures_begun`): the records are not being saved.
    HistoryNotSaved(argus_core::history::WriteFailure),
    /// A failure to write the history ended or changed its cause
    /// (`history::write_failures_changed`): what the settings say of it is old.
    HistorySavingChanged,
    TestControl(serde_json::Value),
}

impl HostEvent {
    pub fn trace_name(&self) -> &'static str {
        match self {
            Self::UpdateStatus(_) => "update-status",
            Self::ThemeChanged { .. } => "argus-theme",
            Self::LanguageChanged => "argus-language",
            Self::Blur => "argus-blur",
            Self::Restored(_) => "argus-restored",
            Self::HotkeyChanged => "argus-hotkey-changed",
            Self::ShowUpdate => "argus-show-update",
            Self::CloseQuits(_) => "argus-close-quits",
            Self::TrayPanel(_) => "argus-tray-panel",
            Self::TrayCard { .. } => "argus-tray-card",
            Self::TrayDismiss => "argus-tray-dismiss",
            Self::TrayWarm { .. } => "argus-tray-warm",
            Self::DesktopMonitor(_) => "argus-desktop-monitor",
            Self::TaskbarMonitor(_) => "argus-taskbar-monitor",
            Self::TaskbarCard(_) => "argus-taskbar-card",
            Self::TaskbarCut => "argus-taskbar-cut",
            Self::TaskbarReach => "argus-taskbar-reach",
            Self::TaskbarAdjust => "argus-taskbar-adjust",
            Self::FilesDropped(_) => "argus-files-dropped",
            Self::TaskManagerReady => "argus-taskmgr-ready",
            Self::WindowPicked(_) => "argus-window-picked",
            Self::SettingsNotSaved { .. } => "argus-settings-not-saved",
            Self::HistoryNotSaved(_) => "argus-history-not-saved",
            Self::HistorySavingChanged => "argus-history-saving-changed",
            Self::TestControl(_) => "test-control",
        }
    }

    fn dedup_matches(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::UpdateStatus(_), Self::UpdateStatus(_))
                | (Self::ThemeChanged { .. }, Self::ThemeChanged { .. })
                | (Self::LanguageChanged, Self::LanguageChanged)
                | (Self::CloseQuits(_), Self::CloseQuits(_))
                | (Self::TaskbarCut, Self::TaskbarCut)
                | (Self::TaskbarReach, Self::TaskbarReach)
                | (Self::TaskbarAdjust, Self::TaskbarAdjust)
                | (Self::HistoryNotSaved(_), Self::HistoryNotSaved(_))
                | (Self::HistorySavingChanged, Self::HistorySavingChanged)
        )
    }
}

type MainTask = Box<dyn FnOnce() + Send>;
struct Shared {
    handle_rules: std::sync::OnceLock<argus_service::handle_rules::Runner>,
    config: Config,
    package: Package,
    app: AppState,
    settings: SettingsStore,
    hotkey: HotkeyState,
    latest: Latest,
    history_dir: HistoryDir,
    updates: Updates,
    instance_hwnd: AtomicIsize,
    hwnd: AtomicIsize,
    events: Mutex<VecDeque<HostEvent>>,
    main: Mutex<VecDeque<MainTask>>,
    wake: smol::channel::Sender<()>,
    receiver: smol::channel::Receiver<()>,
    exit: AtomicI32,
}

pub type Host = HostServices;

#[derive(Clone)]
pub struct HostServices(Arc<Shared>);

impl HostServices {
    pub fn new(
        identifier: String,
        app: AppState,
        settings: SettingsStore,
        hotkey: HotkeyState,
        latest: Latest,
        history_dir: HistoryDir,
        updates: Updates,
    ) -> Self {
        let (wake, receiver) = smol::channel::bounded(1);
        let name = if identifier == argus_app::config::identifier() {
            argus_app::config::product_name().to_owned()
        } else {
            format!("{} {identifier}", argus_app::config::product_name())
        };
        Self(Arc::new(Shared {
            handle_rules: std::sync::OnceLock::new(),
            config: Config { identifier },
            package: Package { name },
            app,
            settings,
            hotkey,
            latest,
            history_dir,
            updates,
            instance_hwnd: AtomicIsize::new(0),
            hwnd: AtomicIsize::new(0),
            events: Mutex::default(),
            main: Mutex::default(),
            wake,
            receiver,
            exit: AtomicI32::new(i32::MIN),
        }))
    }

    #[cfg(test)]
    pub fn for_test(identifier: impl Into<String>, root: &std::path::Path) -> Self {
        let app = AppState {
            sampler: crate::sampler::Sampler::inactive(),
            elevated: false,
            task_manager_start: false,
            meta: argus_core::meta::MetaStore::inactive(),
            signatures: argus_core::SignatureStore::inactive(),
            signature_checks: false,
            services: argus_core::services::ServiceCatalog::default(),
            rules: Arc::new(argus_service::RuleRunner::inactive()),
        };
        Self::for_test_with(identifier, &root.join("settings.json"), root, true, app)
    }

    #[cfg(test)]
    pub fn for_test_with(
        identifier: impl Into<String>,
        settings_path: &std::path::Path,
        history_path: &std::path::Path,
        recording_allowed: bool,
        app: AppState,
    ) -> Self {
        let identifier = identifier.into();
        let settings = SettingsStore::load(settings_path.to_path_buf());
        let default = history_path.to_path_buf();
        let history_dir = HistoryDir {
            path: std::sync::RwLock::new(default.clone()),
            default,
            recording_allowed,
        };
        let (updates, _) = crate::updater::init_updates(&identifier, settings.unread());
        Self::new(
            identifier,
            app,
            settings,
            HotkeyState::default(),
            Latest::default(),
            history_dir,
            updates,
        )
    }

    pub fn config(&self) -> &Config {
        &self.0.config
    }
    pub fn package_info(&self) -> &Package {
        &self.0.package
    }
    pub fn path(&self) -> Paths {
        Paths::new(self.0.config.identifier.clone())
    }
    pub fn app(&self) -> &AppState {
        &self.0.app
    }
    pub fn settings(&self) -> &SettingsStore {
        &self.0.settings
    }
    pub fn hotkey(&self) -> &HotkeyState {
        &self.0.hotkey
    }
    pub fn latest(&self) -> &Latest {
        &self.0.latest
    }
    pub fn handle_rules(&self) -> &argus_service::handle_rules::Runner {
        self.0
            .handle_rules
            .get_or_init(argus_service::handle_rules::Runner::inactive)
    }
    pub fn start_handle_rules(&self, directory: &std::path::Path) {
        let weak = Arc::downgrade(&self.0);
        self.0.handle_rules.get_or_init(|| {
            argus_service::handle_rules::Runner::spawn(directory, move || {
                let Some(shared) = weak.upgrade() else {
                    return Vec::new();
                };
                let Ok(latest) = shared.latest.0.read() else {
                    return Vec::new();
                };
                latest
                    .as_ref()
                    .map(|s| {
                        s.processes
                            .iter()
                            .filter(|p| !p.stale && p.pid > 4)
                            .map(|p| argus_core::handle_rules::Candidate {
                                pid: p.pid,
                                create_time: p.create_time,
                                image: p.path.as_ref().map(|p| p.to_string()).unwrap_or_default(),
                                name: p.name.to_string(),
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            })
        });
    }
    pub fn history_dir(&self) -> &HistoryDir {
        &self.0.history_dir
    }
    pub fn updates(&self) -> &Updates {
        &self.0.updates
    }
    pub fn set_instance_hwnd(&self, hwnd: isize) {
        self.0.instance_hwnd.store(hwnd, Ordering::Release);
    }
    pub fn take_instance_hwnd(&self) -> Option<HWND> {
        let value = self.0.instance_hwnd.swap(0, Ordering::AcqRel);
        (value != 0).then_some(HWND(value as _))
    }
    pub fn bind_window(&self, hwnd: HWND) {
        self.0.hwnd.store(hwnd.0 as isize, Ordering::Release);
    }
    pub fn hwnd(&self) -> Option<HWND> {
        let value = self.0.hwnd.load(Ordering::Acquire);
        (value != 0).then_some(HWND(value as _))
    }
    pub fn get_window(&self, label: &str) -> Option<NativeWindow> {
        (label == "main" && self.0.hwnd.load(Ordering::Acquire) != 0)
            .then(|| NativeWindow { host: self.clone() })
    }
    pub fn emit(&self, event: HostEvent) {
        let mut queue = self.0.events.lock().unwrap();
        queue.retain(|queued| !event.dedup_matches(queued));
        queue.push_back(event);
        drop(queue);
        self.wake();
    }
    pub fn wake(&self) {
        let _ = self.0.wake.try_send(());
    }
    pub fn notifications(&self) -> smol::channel::Receiver<()> {
        self.0.receiver.clone()
    }
    pub fn drain(&self) -> Vec<HostEvent> {
        let tasks: Vec<_> = self.0.main.lock().unwrap().drain(..).collect();
        for task in tasks {
            task();
        }
        self.0.events.lock().unwrap().drain(..).collect()
    }
    pub fn run_on_main_thread(&self, task: impl FnOnce() + Send + 'static) -> Result<()> {
        self.0.main.lock().unwrap().push_back(Box::new(task));
        self.wake();
        Ok(())
    }
    pub fn exit(&self, code: i32) {
        self.0.exit.store(code, Ordering::Release);
        self.wake();
    }
    pub fn exit_code(&self) -> Option<i32> {
        let code = self.0.exit.load(Ordering::Acquire);
        (code != i32::MIN).then_some(code)
    }
}
#[derive(Clone)]
pub struct NativeWindow {
    host: Host,
}
impl NativeWindow {
    /// GPUI defers hidden-window placement until activation. Size it without showing or activating it.
    pub fn prepare_hidden_size(&self, width: f32, height: f32) -> Result<()> {
        use windows::Win32::{Foundation::RECT, UI::HiDpi::GetDpiForWindow};
        unsafe {
            let hwnd = self.hwnd()?;
            let mut client = RECT::default();
            let mut frame = RECT::default();
            GetClientRect(hwnd, &mut client)?;
            GetWindowRect(hwnd, &mut frame)?;
            let scale = GetDpiForWindow(hwnd) as f32 / 96.;
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                (width * scale).round() as i32 + frame.right - frame.left - client.right,
                (height * scale).round() as i32 + frame.bottom - frame.top - client.bottom,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE,
            )?;
        }
        Ok(())
    }
    pub fn hwnd(&self) -> Result<HWND> {
        let value = self.host.0.hwnd.load(Ordering::Acquire);
        anyhow::ensure!(value != 0, "window unavailable");
        Ok(HWND(value as _))
    }
    pub fn app_handle(&self) -> &Host {
        &self.host
    }

    pub fn is_visible(&self) -> Result<bool> {
        Ok(unsafe { IsWindowVisible(self.hwnd()?).as_bool() })
    }
    pub fn is_minimized(&self) -> Result<bool> {
        Ok(unsafe { IsIconic(self.hwnd()?).as_bool() })
    }

    pub fn set_title(&self, title: &str) -> Result<()> {
        let text: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        unsafe {
            SetWindowTextW(self.hwnd()?, windows::core::PCWSTR(text.as_ptr()))?;
        }
        Ok(())
    }
    pub fn set_focus(&self) -> Result<()> {
        crate::activation::focus(self.hwnd()?);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::Paths;
    use std::{ffi::OsString, path::PathBuf};

    fn lookup(root: Option<&str>) -> impl Fn(&str) -> Option<OsString> {
        let root = root.map(OsString::from);
        move |name| match name {
            "APPDATA" => Some(r"C:\Users\a\AppData\Roaming".into()),
            "ARGUS_TEST_DATA_ROOT" => root.clone(),
            _ => None,
        }
    }

    #[test]
    fn only_test_identities_follow_the_test_data_root() {
        let test = Paths {
            id: "dev.argus.taskmanager.test.shots".into(),
        };
        let real = Paths {
            id: "dev.argus.taskmanager".into(),
        };
        assert_eq!(
            test.directory_in("APPDATA", lookup(Some(r"D:\work\target\test-profiles")))
                .unwrap(),
            PathBuf::from(r"D:\work\target\test-profiles\APPDATA\dev.argus.taskmanager.test.shots")
        );
        assert_eq!(
            real.directory_in("APPDATA", lookup(Some(r"D:\work\target\test-profiles")))
                .unwrap(),
            PathBuf::from(r"C:\Users\a\AppData\Roaming\dev.argus.taskmanager")
        );
        for root in [None, Some("")] {
            assert_eq!(
                test.directory_in("APPDATA", lookup(root)).unwrap(),
                PathBuf::from(r"C:\Users\a\AppData\Roaming\dev.argus.taskmanager.test.shots")
            );
        }
        assert!(test.directory_in("LOCALAPPDATA", lookup(None)).is_err());
    }
}
