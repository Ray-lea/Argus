//! Windows integration stays outside the GPUI view model.
use crate::{
    Options,
    native_runtime::{Host, HostEvent},
    sampler::Control,
};
use gpui_kit::{App, Bounds, Pixels, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[path = "file_drop.rs"]
mod file_drop;
#[path = "file_picker.rs"]
pub(crate) mod file_picker;

fn attach_indicators(host: &Host, test: bool) {
    if !test || crate::shell::test_tray_delay().is_some() {
        let _ = crate::shell::build_tray(host);
    }
    crate::shell::apply_taskbar_monitor(host, &host.settings().get().taskbar_monitor);
}

/// Only an authenticated activation (or an ordinary second launch) turns
/// the temporary, hidden owner into a normal desktop instance.
pub(crate) fn promote_probe(host: &Host, test: bool) {
    if crate::task_manager_start::promote(true) {
        attach_indicators(host, test);
    }
}

pub(crate) fn attach_window(host: &Host, options: &Options, window: &mut Window, cx: &mut App) {
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        host.bind_window(windows::Win32::Foundation::HWND(handle.hwnd.get() as _));
    }
    if let Some(native) = host.get_window("main") {
        if options.hidden
            && let Err(error) = native.prepare_hidden_size(options.width, options.height)
        {
            log::warn!(
                "initial native size failed: {}",
                argus_core::diagnostics::failure(&error.to_string())
            );
        }
        if options.hidden {
            // SetWindowPos dispatches WM_SIZE synchronously while this window is
            // already borrowed. Refresh GPUI's viewport after that callback returns.
            window.bounds_changed(cx);
        }
        if !options.test
            && let (Ok(hwnd), Ok(dir)) = (native.hwnd(), host.path().app_config_dir())
        {
            crate::window_state::install(hwnd, dir.join("preferences.json"));
        }
        crate::shell::follow_visibility(&native);
        if let Ok(hwnd) = native.hwnd() {
            crate::hotkey::install_key_context(hwnd);
            file_drop::install(host, hwnd);
            {
                let _stage = gpui_windows::ui_activity::enter(
                    gpui_windows::ui_activity::Stage::WindowRelaunch,
                );
                argus_service::admin::window_relaunch(&host.config().identifier, hwnd);
            }
            crate::window_motion::install(hwnd, crate::shell::resync_visibility);
            crate::activation::install(hwnd);
            if !options.test {
                crate::window_picker::install(host, hwnd);
            }
        }
        crate::shell::apply_theme(host, host.settings().get().theme);

        let hwnd = native.hwnd().expect("native window").0 as isize;
        host.app()
            .sampler
            .send(Control::SetWindowProbe(Box::new(move || {
                crate::shell::sampling_state(windows::Win32::Foundation::HWND(hwnd as _))
            })));
        if !options.test {
            crate::shell::hotkey::init(host, &native);
        }
        if !crate::task_manager_start::is_probe() {
            attach_indicators(host, options.test);
        }
        if options.hidden {
            crate::shell::started_hidden(host.app().task_manager_start);
        }
    }
    let test = options.test;
    if let Err(error) = crate::instance::install(host, move |app, args| {
        let _work = gpui_windows::ui_activity::enter(gpui_windows::ui_activity::Stage::Dispatch);
        // An administrator start's verified handoff replaces this process.
        if !argus_core::privilege::is_elevated()
            && argus_service::admin::trusted_handoff(&app.config().identifier, &args)
        {
            log::info!("exiting: handed over to an administrator start");
            app.exit(0);
            return;
        }
        argus_service::admin::acknowledge(&args);
        if argus_service::taskmgr::ready::queue(&args) {
            app.emit(HostEvent::TaskManagerReady);
        } else {
            // A sign-in launch also needs a persistent owner and indicators.
            if crate::task_manager_start::promote(false) {
                attach_indicators(app, test);
            }
            if !args.iter().any(|arg| arg == "--hidden") {
                crate::shell::show_main(app);
                if crate::task_manager_start::is_probe() {
                    crate::startup_timeline::mark(crate::startup_timeline::Step::Shown);
                }
            }
        }
    }) {
        log::error!("instance receiver failed: code={}", error.code().0);
    }
}
/// Keeps the main window above other windows (`on`), or returns it to the
/// normal level.
pub(crate) fn keep_on_top(host: &Host, on: bool) {
    if let Some(hwnd) = host
        .get_window("main")
        .and_then(|native| native.hwnd().ok())
        && let Err(error) = crate::activation::keep_on_top(hwnd, on)
    {
        argus_core::diagnostics::warn(
            "keep window on top",
            format!("on={on} code={:#010x}", error.code().0),
        );
    }
}
fn native(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => {
            Some(windows::Win32::Foundation::HWND(handle.hwnd.get() as _))
        }
        _ => None,
    }
}
/// Draws the frame and the backdrop of a window beside the main one in the
/// theme's light, as `shell::apply_theme` does the main one's.
pub(crate) fn dark_frame(window: &Window, dark: bool) {
    if let Some(hwnd) = native(window) {
        crate::shell::dark_frame(hwnd, dark);
    }
}
/// Shows a test instance's window beneath the others on the desktop, without
/// activating it, at the `bounds` it was opened with and has not taken while
/// hidden. Windows does not hand it the foreground either when whoever uses
/// the desktop closes or minimizes the window in front.
pub(crate) fn show_beneath(window: &Window, bounds: Bounds<Pixels>) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, HWND_BOTTOM, SWP_NOACTIVATE, SWP_SHOWWINDOW,
        SetWindowLongPtrW, SetWindowPos, WS_EX_NOACTIVATE,
    };
    if let Some(hwnd) = native(window) {
        let bounds = bounds.to_device_pixels(window.scale_factor());
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
        }
        // Failing, it stays hidden, and the captures of it tell.
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_BOTTOM),
                bounds.origin.x.into(),
                bounds.origin.y.into(),
                bounds.size.width.into(),
                bounds.size.height.into(),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
    }
}
pub(crate) fn supports_backdrop() -> bool {
    crate::shell::supports_mica()
}
pub(crate) fn is_dark(theme: crate::settings::Theme) -> bool {
    crate::shell::dark(theme)
}
pub(crate) fn system_motion() -> bool {
    crate::shell::animations_enabled()
}
/// `pid`'s front-most taskbar window, its handle and placement, or `None`
/// when none is available.
pub(crate) fn process_window(pid: u32) -> Option<argus_core::app_windows::ProcessWindow> {
    argus_core::app_windows::window(pid)
}
/// Placement of the taskbar window `handle`, or `None` once it has closed.
pub(crate) fn window_state(handle: isize) -> Option<argus_core::app_windows::WindowState> {
    argus_core::app_windows::window_state(handle)
}
/// Starts the crosshair window picker session on the main window.
pub(crate) fn start_window_picker(host: &Host) {
    crate::window_picker::start(host);
}
/// Cancels an active crosshair window picker session.
pub(crate) fn cancel_window_picker(host: &Host) {
    crate::window_picker::cancel(host);
}
/// The longest time between the two clicks of a double-click.
pub(crate) fn double_click_time() -> std::time::Duration {
    let ms = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
    std::time::Duration::from_millis(u64::from(ms))
}
/// Device pixels on each side of the first press, as in GPUI's click counter.
pub(crate) fn double_click_distance() -> (i32, i32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXDOUBLECLK, SM_CYDOUBLECLK,
    };
    unsafe {
        (
            GetSystemMetrics(SM_CXDOUBLECLK),
            GetSystemMetrics(SM_CYDOUBLECLK),
        )
    }
}
pub(crate) const KERNEL_SENSORS_SUPPORTED: bool = argus_service::driver::SENSORS_SUPPORTED;
/// Whether kernel sensors go through PawnIO modules (x86_64 only).
pub(crate) const PAWNIO_SENSOR_DRIVER_SUPPORTED: bool = argus_service::driver::SUPPORTED;
pub(crate) const INSTALLER_ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x64"
};

pub(crate) fn update_targets() -> [String; 2] {
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    [platform.clone(), format!("{platform}-nsis")]
}

/// Describes why the current process's window station cannot display windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NonInteractiveSession {
    pub session_id: Option<u32>,
    pub station_flags: Option<u32>,
}

impl NonInteractiveSession {
    pub(crate) fn session_label(&self) -> String {
        self.session_id
            .map_or_else(|| "unknown".into(), |id| id.to_string())
    }

    pub(crate) fn station_flags_label(&self) -> String {
        self.station_flags
            .map_or_else(|| "unavailable".into(), |flags| format!("{flags:#010x}"))
    }
}

impl std::fmt::Display for NonInteractiveSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.session_id {
            Some(id) => write!(
                f,
                "cannot start Argus in a non-interactive Windows session (session {id}); launch it from an interactive desktop session"
            ),
            None => write!(
                f,
                "cannot start Argus in a non-interactive Windows session; launch it from an interactive desktop session"
            ),
        }
    }
}

fn window_station_check(
    session_id: Option<u32>,
    station_flags: Option<u32>,
) -> Result<(), NonInteractiveSession> {
    use windows::Win32::UI::WindowsAndMessaging::WSF_VISIBLE;
    if station_flags.is_some_and(|flags| flags & (WSF_VISIBLE as u32) != 0) {
        Ok(())
    } else {
        Err(NonInteractiveSession {
            session_id,
            station_flags,
        })
    }
}

/// The logon session this process runs in; none when Windows does not say.
pub(crate) fn logon_session() -> Option<u32> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
    }

    let mut session = 0u32;
    (unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } != 0).then_some(session)
}

/// Checks whether this process's window station can display desktop windows
/// (`WSF_VISIBLE`). Services, OpenSSH logins and non-interactive scheduled
/// tasks run in Session 0 without a visible window station.
pub(crate) fn require_interactive_desktop() -> Result<(), NonInteractiveSession> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::StationsAndDesktops::{
        GetProcessWindowStation, GetUserObjectInformationW, UOI_FLAGS, USEROBJECTFLAGS,
    };

    let session_id = logon_session();
    let station_flags = unsafe { GetProcessWindowStation() }
        .ok()
        .and_then(|station| {
            let mut flags = USEROBJECTFLAGS::default();
            unsafe {
                GetUserObjectInformationW(
                    HANDLE(station.0),
                    UOI_FLAGS,
                    Some((&raw mut flags).cast()),
                    std::mem::size_of::<USEROBJECTFLAGS>() as u32,
                    None,
                )
            }
            .is_ok()
            .then_some(flags.dwFlags)
        });
    window_station_check(session_id, station_flags)
}

#[cfg(test)]
mod tests {
    use super::{NonInteractiveSession, require_interactive_desktop, window_station_check};
    use windows::Win32::UI::WindowsAndMessaging::WSF_VISIBLE;

    #[test]
    fn visible_window_station_is_accepted_and_non_interactive_is_rejected() {
        assert_eq!(
            window_station_check(Some(1), Some(WSF_VISIBLE as u32)),
            Ok(())
        );
        assert_eq!(
            window_station_check(Some(2), Some((WSF_VISIBLE as u32) | 0x2)),
            Ok(())
        );

        let session0 = window_station_check(Some(0), Some(0)).unwrap_err();
        assert_eq!(
            session0,
            NonInteractiveSession {
                session_id: Some(0),
                station_flags: Some(0),
            }
        );
        assert_eq!(session0.session_label(), "0");
        assert_eq!(session0.station_flags_label(), "0x00000000");
        assert!(session0.to_string().contains("session 0"));

        let missing = window_station_check(None, None).unwrap_err();
        assert_eq!(missing.session_label(), "unknown");
        assert_eq!(missing.station_flags_label(), "unavailable");
        assert!(missing.to_string().contains("non-interactive"));

        // Must never panic regardless of whether tests run on a desktop or over SSH.
        let _ = require_interactive_desktop();
    }
}
