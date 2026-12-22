//! Main-window notifications. Report power transitions even without diagnostics.
use super::{Event, notify};
use argus_app::sampler::WindowState;
use argus_view_logic::page::Page;
use std::{
    cell::Cell,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering::Relaxed},
    },
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, WPARAM},
        System::{
            Diagnostics::Debug::ReadProcessMemory,
            Power::{
                HPOWERNOTIFY, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
            },
            RemoteDesktop::{
                NOTIFY_FOR_THIS_SESSION, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK,
                WTS_SESSIONSTATE_UNLOCK, WTSActive, WTSDisconnected, WTSFreeMemory, WTSINFOEXW,
                WTSQuerySessionInformationW, WTSRegisterSessionNotification, WTSSessionInfoEx,
                WTSUnRegisterSessionNotification,
            },
            SystemServices::GUID_CONSOLE_DISPLAY_STATE,
            Threading::GetCurrentProcess,
        },
        UI::WindowsAndMessaging::*,
    },
    core::{GUID, PWSTR},
};

static SESSION_EVENTS: AtomicBool = AtomicBool::new(false);
static PAGE: AtomicUsize = AtomicUsize::new(usize::MAX);
static VISIBILITY: AtomicU8 = AtomicU8::new(0);
static LOCK: AtomicU8 = AtomicU8::new(0);
static SESSION: AtomicU8 = AtomicU8::new(0);
static DISPLAY: AtomicU8 = AtomicU8::new(0);
static POWER: AtomicU8 = AtomicU8::new(0);
static MONITORS: AtomicU8 = AtomicU8::new(0);

/// Whether the machine supports Modern Standby.
static MODERN: OnceLock<bool> = OnceLock::new();

const DISPLAY_OFF: u8 = 1;
const REMOTE: u8 = 2;

fn pause_sampling(suspended: bool, display: u8, modern_standby: bool, session: u8) -> bool {
    suspended || (modern_standby && display == DISPLAY_OFF && session != REMOTE)
}

// Use the same power broadcasts even when diagnostic reporting is inactive.
// Display off precedes low power on Modern Standby machines. Conventional
// desktops can continue recording power with the monitor off.
//
// The console display belongs to the machine itself. It is usually off while
// someone works over Remote Desktop, so it does not pause a connected remote
// session. A disconnected one follows the console display again.
fn sync_sampling() -> Option<bool> {
    use windows::Win32::System::Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES};
    let modern = *MODERN.get_or_init(|| {
        let mut caps = SYSTEM_POWER_CAPABILITIES::default();
        unsafe { GetPwrCapabilities(&mut caps) != 0 && caps.AoAc != 0 }
    });
    let display = DISPLAY.load(Relaxed);
    let session = match SESSION.load(Relaxed) {
        // No event has come since Argus started in this session. Ask Windows
        // only when it matters, which spares most starts the query.
        0 if modern && display == DISPLAY_OFF => query_session().1,
        known => known,
    };
    let paused = pause_sampling(POWER.load(Relaxed) != 0, display, modern, session);
    argus_core::standby::set_paused(paused).then_some(paused)
}

thread_local! {
    static REGISTRATION: Cell<(bool, Option<HPOWERNOTIFY>)> = const { Cell::new((false, None)) };
}

pub(crate) fn page(page: Page) {
    PAGE.store(page.index(), Relaxed);
}

pub(crate) fn monitors(desktop: bool, open: bool, taskbar: bool) {
    MONITORS.store(
        desktop as u8 | (open as u8) << 1 | (taskbar as u8) << 2,
        Relaxed,
    );
}

fn visibility(state: WindowState) -> u8 {
    match state {
        WindowState::Shown => 1,
        WindowState::Hidden => 2,
        WindowState::Minimized => 3,
    }
}

pub(crate) fn window(state: WindowState) {
    let before = VISIBILITY.swap(visibility(state), Relaxed);
    if before != visibility(state) {
        notify(match state {
            WindowState::Shown if before == 3 => Event::Restore,
            WindowState::Shown => Event::Show,
            WindowState::Hidden => Event::Hide,
            WindowState::Minimized => Event::Minimize,
        });
    }
}

fn register_display(hwnd: HWND) -> windows::core::Result<HPOWERNOTIFY> {
    unsafe {
        RegisterPowerSettingNotification(
            HANDLE(hwnd.0),
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
    }
}

fn registration_failure(event: &'static str, error: &windows::core::Error) {
    use windows::Win32::Foundation::WIN32_ERROR;
    let code = WIN32_ERROR::from_error(error).map_or(error.code().0 as u32, |code| code.0);
    argus_core::diagnostics::warn(event, argus_core::diagnostics::code(code));
}

/// Registers while the window may still be hidden: Argus often starts in the
/// tray, and the screen can be locked long before the window is first shown.
/// Both registrations together cost about 0.4 ms once, at window setup.
pub(crate) fn follow(hwnd: HWND, state: WindowState) {
    if state == WindowState::Shown {
        window(state);
    } else {
        VISIBILITY.store(visibility(state), Relaxed);
    }
    let session = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }
        .inspect_err(|e| registration_failure("WTSRegisterSessionNotification", e))
        .is_ok();
    SESSION_EVENTS.store(session, Relaxed);
    let display = register_display(hwnd)
        .inspect_err(|e| registration_failure("RegisterPowerSettingNotification", e))
        .ok();
    REGISTRATION.set((session, display));
}

#[repr(C)]
#[derive(Default)]
struct DisplayChange {
    setting: GUID,
    length: u32,
    state: u32,
}

fn screen(l: LPARAM) -> Option<u8> {
    // Copy the fixed header and DWORD together. Even an invalid message
    // pointer should just leave the previous display state alone.
    let mut data = DisplayChange::default();
    unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            l.0 as *const _,
            (&raw mut data).cast(),
            size_of::<DisplayChange>(),
            None,
        )
    }
    .ok()?;
    (data.setting == GUID_CONSOLE_DISPLAY_STATE && data.length == 4 && data.state <= 2)
        .then(|| data.state as u8 + 1)
}

/// Returns whether sampling is now paused when the message changed that.
pub(crate) fn message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<bool> {
    let event = match (msg, w.0 as u32) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => {
            LOCK.store(1, Relaxed);
            Event::Lock
        }
        (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK) => {
            LOCK.store(2, Relaxed);
            Event::Unlock
        }
        (WM_WTSSESSION_CHANGE, WTS_CONSOLE_CONNECT) => {
            SESSION.store(1, Relaxed);
            Event::ConsoleConnect
        }
        (WM_WTSSESSION_CHANGE, WTS_REMOTE_CONNECT) => {
            SESSION.store(REMOTE, Relaxed);
            Event::RemoteConnect
        }
        (WM_WTSSESSION_CHANGE, WTS_CONSOLE_DISCONNECT) => {
            SESSION.store(3, Relaxed);
            Event::ConsoleDisconnect
        }
        (WM_WTSSESSION_CHANGE, WTS_REMOTE_DISCONNECT) => {
            SESSION.store(3, Relaxed);
            Event::RemoteDisconnect
        }
        (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE) => {
            let value = screen(l)?;
            let old = DISPLAY.swap(value, Relaxed);
            // The registration itself sends the initial state.
            if old == 0 || old == value {
                return sync_sampling();
            }
            match value {
                DISPLAY_OFF => Event::ScreenOff,
                2 => Event::ScreenOn,
                _ => Event::Dim,
            }
        }
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => {
            POWER.store(1, Relaxed);
            Event::Sleep
        }
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) => {
            POWER.store(0, Relaxed);
            Event::Resume
        }
        (WM_DISPLAYCHANGE, _) => Event::Displays,
        (WM_NCDESTROY, _) => {
            let (session, display) = REGISTRATION.replace((false, None));
            unsafe {
                if session {
                    SESSION_EVENTS.store(false, Relaxed);
                    let _ = WTSUnRegisterSessionNotification(hwnd);
                }
                if let Some(handle) = display {
                    let _ = UnregisterPowerSettingNotification(handle);
                }
            }
            VISIBILITY.store(0, Relaxed);
            SESSION.store(0, Relaxed);
            LOCK.store(0, Relaxed);
            DISPLAY.store(0, Relaxed);
            POWER.store(0, Relaxed);
            return argus_core::standby::set_paused(false).then_some(false);
        }
        _ => return None,
    };
    notify(event);
    // Both power and session changes can pause or resume. Connecting to a
    // machine whose display stays off brings no power message at all.
    sync_sampling()
}

#[derive(Clone, Copy)]
pub(super) struct State {
    pub page: &'static str,
    pub window: &'static str,
    pub locked: &'static str,
    pub session: &'static str,
    pub screen: &'static str,
    pub power: &'static str,
    pub desktop: u8,
    pub desk_windows: u8,
    pub taskbar: u8,
}

const LOCK_STATES: [&str; 3] = ["n/a", "1", "0"];
const SESSION_STATES: [&str; 4] = ["n/a", "console", "remote", "disconnected"];

pub(super) fn session_info() -> (&'static str, &'static str) {
    let (locked, session) = query_session();
    (
        LOCK_STATES[locked as usize],
        SESSION_STATES[session as usize],
    )
}

/// A process launched into an already locked, remote or disconnected session
/// gets no initial notification. Returns indexes into `LOCK_STATES` and
/// `SESSION_STATES`. Only full reports and `sync_sampling` query them.
fn query_session() -> (u8, u8) {
    let mut data = PWSTR::null();
    let mut bytes = 0;
    let result = unsafe {
        WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut data,
            &mut bytes,
        )
    };
    if result.is_err() || data.is_null() {
        return (0, 0);
    }
    let (locked, session) = unsafe {
        let info = data.0.cast::<WTSINFOEXW>();
        let state = if bytes as usize >= size_of::<WTSINFOEXW>() && (*info).Level == 1 {
            let level = &(*info).Data.WTSInfoExLevel1;
            let locked = match level.SessionFlags as u32 {
                WTS_SESSIONSTATE_LOCK => 1,
                WTS_SESSIONSTATE_UNLOCK => 2,
                _ => 0,
            };
            let session = if level.SessionState == WTSDisconnected {
                3
            } else if level.SessionState == WTSActive {
                1 + u8::from(GetSystemMetrics(SM_REMOTESESSION) != 0)
            } else {
                0
            };
            (locked, session)
        } else {
            (0, 0)
        };
        WTSFreeMemory(data.0.cast());
        state
    };
    if SESSION_EVENTS.load(Relaxed) {
        // A notification may have won the race with the query.
        let _ = LOCK.compare_exchange(0, locked, Relaxed, Relaxed);
        let _ = SESSION.compare_exchange(0, session, Relaxed, Relaxed);
        return (LOCK.load(Relaxed), SESSION.load(Relaxed));
    }
    (locked, session)
}

pub(super) fn current() -> State {
    let monitors = MONITORS.load(Relaxed);
    State {
        page: Page::ALL
            .get(PAGE.load(Relaxed))
            .map_or("n/a", |p| p.as_str()),
        window: ["n/a", "shown", "tray", "minimized"][VISIBILITY.load(Relaxed) as usize],
        locked: LOCK_STATES[LOCK.load(Relaxed) as usize],
        session: SESSION_STATES[SESSION.load(Relaxed) as usize],
        screen: ["n/a", "off", "on", "dim"][DISPLAY.load(Relaxed) as usize],
        power: ["awake", "suspend"][POWER.load(Relaxed) as usize],
        desktop: monitors & 1,
        desk_windows: (monitors >> 1) & 1,
        taskbar: monitors >> 2,
    }
}

#[cfg(test)]
mod tests {
    use super::{DisplayChange, GUID_CONSOLE_DISPLAY_STATE, LPARAM, screen};

    #[test]
    fn sampling_waits_for_resume_and_on_modern_standby_for_display_return() {
        for display in 0..=3 {
            // Unknown, console and disconnected sessions follow the display.
            for session in [0, 1, 3] {
                assert!(super::pause_sampling(true, display, false, session));
                assert!(super::pause_sampling(true, display, true, session));
                assert!(!super::pause_sampling(false, display, false, session));
                assert_eq!(
                    super::pause_sampling(false, display, true, session),
                    display == 1
                );
            }
            // A connected remote session waits only for a real suspend.
            for modern in [false, true] {
                assert!(super::pause_sampling(true, display, modern, super::REMOTE));
                assert!(!super::pause_sampling(
                    false,
                    display,
                    modern,
                    super::REMOTE
                ));
            }
        }
    }

    /// Replays the notifications of a Modern Standby laptop used over Remote
    /// Desktop. The pause is shared by the whole process, so a child runs it.
    #[test]
    fn remote_connections_resume_and_pause_sampling_while_the_display_stays_off() {
        use super::{HWND, WPARAM, message};
        use std::os::windows::process::CommandExt;
        use windows::Win32::{System::Threading::CREATE_NO_WINDOW, UI::WindowsAndMessaging::*};

        const CHILD: &str = "ARGUS_TEST_REMOTE_STANDBY_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "memory_report::state::tests::remote_connections_resume_and_pause_sampling_while_the_display_stays_off",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .creation_flags(CREATE_NO_WINDOW.0)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && text.contains("1 passed"),
                "{text}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        super::MODERN.set(true).unwrap();
        let session = |code: u32| {
            message(
                HWND::default(),
                WM_WTSSESSION_CHANGE,
                WPARAM(code as usize),
                LPARAM(0),
            )
        };
        let power =
            |code: u32, l| message(HWND::default(), WM_POWERBROADCAST, WPARAM(code as usize), l);
        let display = |state: u32| {
            let change = DisplayChange {
                setting: GUID_CONSOLE_DISPLAY_STATE,
                length: 4,
                state,
            };
            power(
                PBT_POWERSETTINGCHANGE,
                LPARAM(std::ptr::from_ref(&change) as isize),
            )
        };

        // Before any session event, Windows says where Argus started.
        let started = super::query_session().1;
        assert_eq!(display(0), (started != super::REMOTE).then_some(true));
        display(1);
        // At the machine itself, the display decides.
        assert_eq!(session(WTS_CONSOLE_CONNECT), None);
        assert_eq!(display(0), Some(true));
        // Connecting sends no power message while the display stays off.
        assert_eq!(session(WTS_CONSOLE_DISCONNECT), None);
        assert_eq!(session(WTS_REMOTE_CONNECT), Some(false));
        assert_eq!(session(WTS_SESSION_UNLOCK), None);
        // The display coming on and timing out again changes nothing.
        assert_eq!(display(1), None);
        assert_eq!(display(0), None);
        // A real suspend still pauses a remote session.
        assert_eq!(power(PBT_APMSUSPEND, LPARAM(0)), Some(true));
        assert_eq!(power(PBT_APMRESUMEAUTOMATIC, LPARAM(0)), Some(false));
        // Nobody is looking any more once the client disconnects.
        assert_eq!(session(WTS_REMOTE_DISCONNECT), Some(true));
        assert_eq!(session(WTS_REMOTE_CONNECT), Some(false));
        assert_eq!(session(WTS_REMOTE_DISCONNECT), Some(true));
        assert_eq!(display(1), Some(false));
        assert!(argus_core::standby::active().is_some());
    }

    #[test]
    #[ignore = "measure notification registration on a message-only window"]
    fn registration_costs() {
        use super::{
            NOTIFY_FOR_THIS_SESSION, UnregisterPowerSettingNotification,
            WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, register_display,
        };
        use std::time::Instant;
        use windows::{
            Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
            core::w,
        };

        let mut samples = [[0.0; 3]; 101];
        for sample in &mut samples {
            unsafe {
                let hwnd = CreateWindowExW(
                    Default::default(),
                    w!("STATIC"),
                    None,
                    Default::default(),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
                .unwrap();
                let start = Instant::now();
                let session = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
                let middle = Instant::now();
                let display = register_display(hwnd);
                let end = Instant::now();
                *sample =
                    [middle - start, end - middle, end - start].map(|d| d.as_secs_f64() * 1e6);
                if session.is_ok() {
                    WTSUnRegisterSessionNotification(hwnd).unwrap();
                }
                if let Ok(handle) = &display {
                    UnregisterPowerSettingNotification(*handle).unwrap();
                }
                DestroyWindow(hwnd).unwrap();
                session.unwrap();
                display.unwrap();
            }
        }
        for (i, name) in ["WTS", "power", "combined"].into_iter().enumerate() {
            let mut us = samples.map(|s| s[i]);
            let first = us[0];
            us.sort_by(f64::total_cmp);
            println!(
                "{name}: first={first:.2}us median={:.2}us p95={:.2}us",
                us[50], us[95]
            );
        }
    }

    #[test]
    fn accepts_only_known_display_states_and_lengths() {
        let mut value = DisplayChange {
            setting: GUID_CONSOLE_DISPLAY_STATE,
            length: 4,
            state: 0,
        };
        let read = |v: &DisplayChange| screen(LPARAM(std::ptr::from_ref(v) as isize));
        assert_eq!(read(&value), Some(1));
        value.state = 2;
        assert_eq!(read(&value), Some(3));
        value.state = 3;
        assert!(read(&value).is_none());
        value.state = 0;
        value.length = 1;
        assert!(read(&value).is_none());
        assert!(screen(LPARAM(0)).is_none());
    }
}
