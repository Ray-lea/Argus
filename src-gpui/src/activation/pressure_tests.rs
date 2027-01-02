//! Foreground/z-order checks stay on an inactive desktop; no SwitchDesktop.
use crate::activation;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, StationsAndDesktops::*, Threading::*},
        UI::WindowsAndMessaging::*,
    },
    core::{PCWSTR, w},
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
struct Desktop {
    current: HDESK,
}
impl Desktop {
    fn new() -> Self {
        // Windows can retain GUI helper threads after the last window closes.
        // One desktop belongs to this short-lived test process and exits with it.
        static DESKTOP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let raw = *DESKTOP.get_or_init(|| {
            let name = wide(&format!(
                "ArgusPressure-{}-{}",
                std::process::id(),
                unsafe { GetCurrentThreadId() }
            ));
            unsafe {
                let current = CreateDesktopW(
                    PCWSTR(name.as_ptr()),
                    PCWSTR::null(),
                    None,
                    Default::default(),
                    DESKTOP_CREATEWINDOW.0
                        | DESKTOP_ENUMERATE.0
                        | DESKTOP_READOBJECTS.0
                        | DESKTOP_WRITEOBJECTS.0,
                    None,
                )
                .unwrap();
                current.0 as usize
            }
        });
        Self {
            current: HDESK(raw as _),
        }
    }
}

fn on_desktop(body: impl FnOnce(usize) + Send + 'static) {
    let desktop = Desktop::new();
    let raw = desktop.current.0 as usize;
    let (finish, stop) = mpsc::channel();
    let monitor = std::thread::spawn(move || {
        while stop.recv_timeout(Duration::from_millis(50)).is_err() {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
            }
            assert_ne!(
                pid,
                std::process::id(),
                "inactive desktop changed the user's foreground"
            );
        }
    });
    let result = std::thread::spawn(move || {
        unsafe {
            SetThreadDesktop(HDESK(raw as _)).unwrap();
        }
        body(raw);
    })
    .join();
    finish.send(()).unwrap();
    monitor.join().unwrap();
    result.unwrap();
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0).unwrap();
        }
    }
}
unsafe extern "system" fn procedure(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}
fn register_class(class: PCWSTR) -> HMODULE {
    unsafe {
        let module = GetModuleHandleW(None).unwrap();
        let definition = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&definition);
        module
    }
}

fn window_of_class(class: PCWSTR, ex_style: WINDOW_EX_STYLE, after: HWND) -> Window {
    unsafe {
        let module = register_class(class);
        let hwnd = CreateWindowExW(
            ex_style,
            class,
            w!("Owned pressure window"),
            WS_OVERLAPPEDWINDOW,
            80,
            80,
            1280,
            820,
            None,
            None,
            Some(module.into()),
            None,
        )
        .unwrap();
        SetWindowPos(
            hwnd,
            Some(after),
            0,
            0,
            0,
            0,
            SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
        .unwrap();
        Window(hwnd)
    }
}

fn child_of_class(class: PCWSTR, parent: HWND) -> Window {
    unsafe {
        let module = register_class(class);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Desktop view"),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            1280,
            820,
            Some(parent),
            None,
            Some(module.into()),
            None,
        )
        .unwrap();
        Window(hwnd)
    }
}

fn is_above(upper: HWND, lower: HWND) -> bool {
    let mut previous = unsafe { GetWindow(lower, GW_HWNDPREV) }.ok();
    while let Some(hwnd) = previous {
        if hwnd == upper {
            return true;
        }
        previous = unsafe { GetWindow(hwnd, GW_HWNDPREV) }.ok();
    }
    false
}

fn window(topmost: bool) -> Window {
    window_of_class(
        w!("ArgusPressureTestWindow"),
        if topmost {
            WS_EX_TOPMOST | WS_EX_NOACTIVATE
        } else {
            WINDOW_EX_STYLE(0)
        },
        if topmost { HWND_TOPMOST } else { HWND_BOTTOM },
    )
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn an_unresponsive_topmost_window_does_not_cover_an_explicitly_activated_window() {
    on_desktop(|raw| {
        let target = window(false);
        activation::install(target.0);
        let (ready, shown) = mpsc::channel();
        let (release, release_wait) = mpsc::channel();
        let blocker = std::thread::spawn(move || unsafe {
            SetThreadDesktop(HDESK(raw as _)).unwrap();
            let window = window(true);
            ready.send(window.0.0 as usize).unwrap();
            // No message pumping until the test releases this thread.
            let _ = release_wait.recv_timeout(Duration::from_secs(12));
            drop(window);
        });
        let blocker_hwnd = HWND(shown.recv_timeout(Duration::from_secs(2)).unwrap() as _);
        std::thread::sleep(Duration::from_millis(5100));
        let hung = unsafe { IsHungAppWindow(blocker_hwnd).as_bool() };
        let start = Instant::now();
        activation::focus(target.0);
        let elapsed = start.elapsed();
        let raised =
            unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 };
        let mut top = unsafe { GetTopWindow(None) }.ok();
        let mut ahead = false;
        while let Some(hwnd) = top {
            if hwnd == target.0 {
                ahead = true;
                break;
            }
            if hwnd == blocker_hwnd {
                break;
            }
            top = unsafe { GetWindow(hwnd, GW_HWNDNEXT) }.ok();
        }
        let mut gui = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            GetGUIThreadInfo(GetCurrentThreadId(), &mut gui).unwrap();
        }
        println!(
            "hung={hung} raised={raised} ahead={ahead} focus={} activation_us={}",
            gui.hwndFocus == target.0,
            elapsed.as_micros()
        );
        unsafe {
            SendMessageW(
                target.0,
                WM_ACTIVATE,
                Some(WPARAM(WA_INACTIVE as usize)),
                Some(LPARAM(0)),
            );
        }
        let restored =
            unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 };
        release.send(()).unwrap();
        blocker.join().unwrap();
        let focused = gui.hwndFocus == target.0;
        drop(target);
        assert!(hung, "the obstruction did not reach the unresponsive state");
        assert!(focused);
        assert!(raised, "activated window stayed below the topmost blocker");
        assert!(ahead);
        assert!(restored);
        assert!(elapsed < Duration::from_millis(200));
    });
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn normal_and_previously_pinned_windows_keep_their_placement_policy() {
    on_desktop(|_| {
        let target = window(false);
        activation::install(target.0);
        activation::focus(target.0);
        assert_eq!(
            unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0,
            0
        );
        unsafe {
            SetWindowPos(
                target.0,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )
            .unwrap();
        }
        activation::focus(target.0);
        unsafe {
            SendMessageW(
                target.0,
                WM_ACTIVATE,
                Some(WPARAM(WA_INACTIVE as usize)),
                Some(LPARAM(0)),
            );
        }
        assert_ne!(
            unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0,
            0
        );
        drop(target);
    });
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn deactivation_keeps_the_newly_active_normal_window_above_argus() {
    on_desktop(|_| {
        let target = window(false);
        activation::install(target.0);
        let blocker = window(true);
        let next = window(false);
        for _ in 0..4 {
            activation::focus(target.0);
            assert_ne!(
                unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0,
                0
            );
            unsafe {
                // A different input queue can finish activation before the old
                // window handles WM_ACTIVATE/WA_INACTIVE.
                SetWindowPos(
                    next.0,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                )
                .unwrap();
                SendMessageW(
                    target.0,
                    WM_ACTIVATE,
                    Some(WPARAM(WA_INACTIVE as usize)),
                    Some(LPARAM(next.0.0 as isize)),
                );
            }
            assert_eq!(
                unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0,
                0
            );
            assert!(
                is_above(next.0, target.0),
                "deactivation covered the newly active window"
            );
        }
        drop(blocker);
    });
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn deactivation_to_desktop_hosts_keeps_argus_above_the_desktop() {
    on_desktop(|_| {
        let target = window(false);
        activation::install(target.0);
        let overlay = window_of_class(
            w!("ArgusPressureTestWindow"),
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            HWND_TOPMOST,
        );
        let other = window(false);
        let progman = window_of_class(w!("Progman"), WINDOW_EX_STYLE(0), HWND_BOTTOM);
        let worker = window_of_class(w!("WorkerW"), WINDOW_EX_STYLE(0), HWND_BOTTOM);
        let def_view = child_of_class(w!("SHELLDLL_DefView"), worker.0);
        let topmost =
            || (unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) } as u32) & WS_EX_TOPMOST.0 != 0;

        for (candidate, host) in [
            (progman.0, progman.0),
            (worker.0, worker.0),
            (def_view.0, worker.0),
        ] {
            unsafe {
                SetWindowPos(
                    host,
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                )
                .unwrap();
            }
            activation::focus(target.0);
            assert!(
                topmost(),
                "click-through topmost overlay did not trigger temporary elevation"
            );
            unsafe {
                SendMessageW(
                    target.0,
                    WM_ACTIVATE,
                    Some(WPARAM(WA_INACTIVE as usize)),
                    Some(LPARAM(candidate.0 as isize)),
                );
            }
            assert!(!topmost(), "desktop deactivation kept temporary topmost");
            assert!(unsafe { IsWindowVisible(target.0).as_bool() });
            assert!(!unsafe { IsIconic(target.0).as_bool() });
            assert!(
                is_above(target.0, host),
                "deactivation placed Argus behind the desktop host"
            );
            assert!(
                is_above(target.0, other.0),
                "desktop deactivation dropped Argus below another normal window"
            );
        }

        // Switching to a real normal window still places that window above Argus (#35).
        activation::focus(target.0);
        assert!(topmost());
        unsafe {
            SetWindowPos(
                other.0,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )
            .unwrap();
            SendMessageW(
                target.0,
                WM_ACTIVATE,
                Some(WPARAM(WA_INACTIVE as usize)),
                Some(LPARAM(other.0.0 as isize)),
            );
        }
        assert!(!topmost());
        assert!(
            is_above(other.0, target.0),
            "deactivation to a normal window covered it"
        );
        drop(def_view);
        drop(worker);
        drop(progman);
        drop(other);
        drop(overlay);
    });
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn switching_to_a_topmost_window_and_hiding_both_end_temporary_elevation() {
    on_desktop(|_| {
        let target = window(false);
        activation::install(target.0);
        let blocker = window(true);
        for hide in [false, true] {
            activation::focus(target.0);
            assert_ne!(
                unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0,
                0
            );
            unsafe {
                if hide {
                    let _ = ShowWindow(target.0, SW_HIDE);
                } else {
                    SendMessageW(
                        target.0,
                        WM_ACTIVATE,
                        Some(WPARAM(WA_INACTIVE as usize)),
                        Some(LPARAM(blocker.0.0 as isize)),
                    );
                }
            }
            assert_eq!(
                unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0,
                0
            );
            assert_ne!(
                unsafe { GetWindowLongPtrW(blocker.0, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0,
                0
            );
        }
    });
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn keeping_on_top_outlasts_deactivation_and_ends_when_turned_off() {
    on_desktop(|_| {
        let target = window(false);
        activation::install(target.0);
        let blocker = window(true);
        let topmost =
            || (unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) } as u32) & WS_EX_TOPMOST.0 != 0;
        let deactivate = || unsafe {
            SendMessageW(
                target.0,
                WM_ACTIVATE,
                Some(WPARAM(WA_INACTIVE as usize)),
                Some(LPARAM(blocker.0.0 as isize)),
            );
        };
        // Raised over the blocker for an activation, then kept on top: the
        // end of the activation no longer lowers it, nor does hiding.
        activation::focus(target.0);
        assert!(topmost());
        activation::keep_on_top(target.0, true).unwrap();
        deactivate();
        assert!(topmost(), "losing activation ended keeping on top");
        unsafe {
            let _ = ShowWindow(target.0, SW_HIDE);
            let _ = ShowWindow(target.0, SW_SHOWNOACTIVATE);
        }
        assert!(topmost(), "hiding ended keeping on top");
        activation::focus(target.0);
        deactivate();
        assert!(topmost());
        // Turned off: the normal level, and activations raise it for their
        // own time again.
        activation::keep_on_top(target.0, false).unwrap();
        assert!(!topmost());
        activation::focus(target.0);
        assert!(topmost());
        deactivate();
        assert!(!topmost());
        // Kept on top from a normal level, as at a start.
        activation::keep_on_top(target.0, true).unwrap();
        deactivate();
        assert!(topmost());
        drop(blocker);
    });
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn only_an_ordinary_window_above_covers_argus() {
    on_desktop(|_| {
        let target = window(false);
        let other = window(false);
        let place = |hwnd: HWND, after: HWND, x: i32, flags: SET_WINDOW_POS_FLAGS| unsafe {
            SetWindowPos(
                hwnd,
                Some(after),
                x,
                80,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | flags,
            )
            .unwrap();
        };
        let restyle = |style: WINDOW_EX_STYLE| unsafe {
            SetWindowLongPtrW(other.0, GWL_EXSTYLE, style.0 as isize);
            place(other.0, HWND_TOP, 80, SWP_FRAMECHANGED);
        };
        assert!(!activation::cloaked(target.0));
        // A window opened over Argus, over its middle.
        place(other.0, HWND_TOP, 80, SET_WINDOW_POS_FLAGS(0));
        assert!(activation::covered(target.0));
        // Beside it, off its middle.
        place(other.0, HWND_TOP, 1400, SET_WINDOW_POS_FLAGS(0));
        assert!(!activation::covered(target.0));
        // Below it.
        place(other.0, HWND_BOTTOM, 80, SET_WINDOW_POS_FLAGS(0));
        assert!(!activation::covered(target.0));
        // Click-through overlays, tool windows and topmost windows float
        // over everything and do not count.
        restyle(WS_EX_LAYERED | WS_EX_TRANSPARENT);
        assert!(!activation::covered(target.0));
        restyle(WS_EX_TOOLWINDOW);
        assert!(!activation::covered(target.0));
        restyle(WINDOW_EX_STYLE(0));
        place(other.0, HWND_TOPMOST, 80, SET_WINDOW_POS_FLAGS(0));
        assert!(!activation::covered(target.0));
        // An ordinary one again, then minimized.
        unsafe {
            SetWindowPos(
                other.0,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )
            .unwrap();
        }
        place(other.0, HWND_TOP, 80, SET_WINDOW_POS_FLAGS(0));
        assert!(activation::covered(target.0));
        unsafe {
            let _ = ShowWindow(other.0, SW_SHOWMINNOACTIVE);
        }
        assert!(!activation::covered(target.0));
    });
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn a_topmost_window_parked_at_the_minimized_position_does_not_raise_a_restoring_window() {
    on_desktop(|_| {
        let target = window(false);
        activation::install(target.0);
        let blocker = window(true);
        // A taskbar restore delivers WM_ACTIVATE while the window is still
        // parked at the minimized position. A visible topmost window parked
        // there as well (a streaming client's overlay was seen doing this)
        // used to match that position and lift the restoring window into
        // the topmost level above the taskbar.
        let park = |hwnd: HWND, x: i32, y: i32, w: i32, h: i32| unsafe {
            SetWindowPos(hwnd, None, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
        };
        park(target.0, -32000, -32000, 160, 28);
        park(blocker.0, -32000, -32000, 160, 28);
        assert!(!unsafe { IsIconic(blocker.0) }.as_bool());
        activation::focus(target.0);
        let topmost =
            || (unsafe { GetWindowLongPtrW(target.0, GWL_EXSTYLE) } as u32) & WS_EX_TOPMOST.0 != 0;
        assert!(
            !topmost(),
            "an off-screen parked topmost window raised the restoring window"
        );
        // Once restored, a genuine on-screen obstruction still raises it.
        park(target.0, 80, 80, 1280, 820);
        park(blocker.0, 80, 80, 1280, 820);
        activation::focus(target.0);
        assert!(topmost(), "the parked position broke genuine obstruction");
        drop(blocker);
    });
}
