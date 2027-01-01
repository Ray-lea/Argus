//! Native visibility tests run on an inactive desktop, without SwitchDesktop.
use super::{GUARD, Motion, Op, SUBCLASS, Target, install, perform, procedure};
use std::{
    cell::Cell,
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, StationsAndDesktops::*},
        UI::WindowsAndMessaging::*,
    },
    core::{PCWSTR, w},
};

thread_local! { static COMMANDS: Cell<(u32,u32)> = const { Cell::new((0,0)) }; }
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_SYSCOMMAND {
        let (minimize, restore) = COMMANDS.get();
        COMMANDS.set((
            minimize + u32::from(w.0 as u32 & 0xfff0 == SC_MINIMIZE),
            restore + u32::from(w.0 as u32 & 0xfff0 == SC_RESTORE),
        ));
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// Whether a change of visibility is under way, and the placement to save,
/// are the process's, as is the name of the desktop: one window at a time.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn with_window(test: impl FnOnce(HWND) + Send + 'static) {
    let _alone = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let name: Vec<u16> = format!("ArgusWindowMotion-{}", std::process::id())
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let desktop = unsafe {
        CreateDesktopW(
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
    }
    .unwrap();
    let desktop_raw = desktop.0 as usize;
    let (stop, wait) = mpsc::channel();
    let monitor = std::thread::spawn(move || {
        while wait.recv_timeout(Duration::from_millis(50)).is_err() {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
            }
            assert_ne!(pid, std::process::id(), "test took the user's foreground");
        }
    });
    let result = std::thread::spawn(move || unsafe {
        SetThreadDesktop(HDESK(desktop_raw as _)).unwrap();
        let module = GetModuleHandleW(None).unwrap();
        let class = w!("ArgusWindowMotionTest");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Argus window motion test"),
            WS_OVERLAPPEDWINDOW,
            80,
            80,
            800,
            600,
            None,
            None,
            Some(module.into()),
            None,
        )
        .unwrap();
        struct Owned(HWND);
        impl Drop for Owned {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        let _window = Owned(hwnd);
        test(hwnd);
    })
    .join();
    stop.send(()).unwrap();
    monitor.join().unwrap();
    // Windows may retain helper threads until this short-lived test process exits.
    let _ = unsafe { CloseDesktop(desktop) };
    result.unwrap();
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn task_manager_opens_opaque_even_with_a_stalled_fade() {
    with_window(|hwnd| unsafe {
        install(hwnd, crate::shell::resync_visibility);
        perform(hwnd, Op::Enable(true));
        perform(hwnd, Op::Go(Target::Shown));
        let raw = crate::subclass::data(hwnd, Some(procedure), SUBCLASS).unwrap();
        let state = &*(raw as *const Motion);
        // Do not pump any clock messages between these requests.
        for target in [Target::Shown, Target::Hidden, Target::Minimized] {
            perform(hwnd, Op::Go(target));
            super::show_immediately(hwnd);
            assert!(super::shown(hwnd));
            assert!(state.fade.get().is_none());
            assert!(state.ticker.borrow().is_none());
            assert!(!state.layered.get());
            assert!(state.enabled.get());
        }
    });
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn a_guarded_fade_in_ends_opaque_when_its_clock_stalls() {
    with_window(|hwnd| unsafe {
        install(hwnd, crate::shell::resync_visibility);
        perform(hwnd, Op::Enable(true));
        let raw = crate::subclass::data(hwnd, Some(procedure), SUBCLASS).unwrap();
        let state = &*(raw as *const Motion);
        super::show_guarded(hwnd);
        let started = Instant::now();
        assert!(super::shown(hwnd));
        assert!(
            state
                .fade
                .get()
                .is_some_and(|fade| fade.target == Target::Shown)
        );
        assert!(state.layered.get());
        // A starved clock: no more frames reach the window, its timer still does.
        state.stop_clock();
        let mut message = MSG::default();
        while state.fade.get().is_some() && started.elapsed() < Duration::from_secs(3) {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(state.fade.get().is_none());
        assert!(started.elapsed() >= Duration::from_millis(450));
        assert!(!state.layered.get());
        assert!(super::shown(hwnd));
        // Shown already: nothing to fade, nothing to guard.
        super::show_guarded(hwnd);
        assert!(state.fade.get().is_none());
        // A fade out begun before the timer fires is left to run.
        perform(hwnd, Op::Go(Target::Hidden));
        SendMessageW(hwnd, WM_TIMER, Some(WPARAM(GUARD)), Some(LPARAM(0)));
        assert!(
            state
                .fade
                .get()
                .is_some_and(|fade| fade.target == Target::Hidden)
        );
        // With the fades off, a guarded show is an immediate one.
        perform(hwnd, Op::Enable(false));
        assert!(!IsWindowVisible(hwnd).as_bool());
        super::show_guarded(hwnd);
        assert!(super::shown(hwnd));
        assert!(state.fade.get().is_none());
        assert!(!state.layered.get());
    });
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn disabling_window_motion_releases_native_commands_and_cleans_an_active_fade() {
    with_window(|hwnd| unsafe {
        install(hwnd, crate::shell::resync_visibility);
        perform(hwnd, Op::Enable(false));
        SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            0,
            0,
            0,
            0,
            SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
        .unwrap();
        let raw = crate::subclass::data(hwnd, Some(procedure), SUBCLASS).unwrap();
        let state = &*(raw as *const Motion);
        for command in [SC_MINIMIZE, SC_RESTORE] {
            SendMessageW(
                hwnd,
                WM_SYSCOMMAND,
                Some(WPARAM(command as usize)),
                Some(LPARAM(0)),
            );
            assert!(state.fade.get().is_none());
            assert!(state.ticker.borrow().is_none());
        }
        assert_eq!(COMMANDS.get(), (1, 1));
        assert!(!IsIconic(hwnd).as_bool());
        SendMessageW(
            hwnd,
            WM_SYSCOMMAND,
            Some(WPARAM(SC_MAXIMIZE as usize)),
            Some(LPARAM(0)),
        );
        assert!(IsZoomed(hwnd).as_bool());
        SendMessageW(
            hwnd,
            WM_SYSCOMMAND,
            Some(WPARAM(SC_RESTORE as usize)),
            Some(LPARAM(0)),
        );
        assert!(!IsZoomed(hwnd).as_bool());
        assert!(!state.suppressed.get());
        perform(hwnd, Op::Enable(true));
        // A shown window keeps the system's maximize and restore animation.
        assert!(!state.suppressed.get());
        for command in [SC_MAXIMIZE, SC_RESTORE] {
            SendMessageW(
                hwnd,
                WM_SYSCOMMAND,
                Some(WPARAM(command as usize)),
                Some(LPARAM(0)),
            );
            assert_eq!(IsZoomed(hwnd).as_bool(), command == SC_MAXIMIZE);
            assert!(state.fade.get().is_none());
            assert!(!state.suppressed.get());
        }
        // Restoring from maximized stays a native command.
        assert_eq!(COMMANDS.get(), (1, 3));
        SendMessageW(
            hwnd,
            WM_SYSCOMMAND,
            Some(WPARAM(SC_MINIMIZE as usize)),
            Some(LPARAM(0)),
        );
        assert_eq!(COMMANDS.get(), (1, 3));
        assert!(state.fade.get().is_some());
        // The fade suppresses DWM transitions before the window minimizes.
        assert!(state.suppressed.get());
        assert!(state.ticker.borrow().is_some());
        assert_ne!(
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0,
            0
        );
        perform(hwnd, Op::Enable(false));
        assert!(IsIconic(hwnd).as_bool());
        assert!(state.fade.get().is_none());
        assert!(state.ticker.borrow().is_none());
        assert!(!state.suppressed.get());
        assert!(!super::is_leaving());
        assert_eq!(
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0,
            0
        );
        SendMessageW(
            hwnd,
            WM_SYSCOMMAND,
            Some(WPARAM(SC_RESTORE as usize)),
            Some(LPARAM(0)),
        );
        assert_eq!(COMMANDS.get(), (1, 4));
        perform(hwnd, Op::Go(Target::Hidden));
        assert!(!IsWindowVisible(hwnd).as_bool());
        perform(hwnd, Op::Go(Target::Shown));
        assert!(IsWindowVisible(hwnd).as_bool());
        assert!(state.fade.get().is_none());
        // An animation tool's layered style and opacity remain its own.
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 180, LWA_ALPHA).unwrap();
        perform(hwnd, Op::Enable(true));
        assert!(!state.suppressed.get());
        perform(hwnd, Op::Go(Target::Hidden));
        // Without a fade, the hidden window still returns without the system's zoom.
        assert!(!IsWindowVisible(hwnd).as_bool());
        assert!(state.suppressed.get());
        perform(hwnd, Op::Enable(false));
        assert!(!state.suppressed.get());
        let mut alpha = 0;
        GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), None).unwrap();
        assert_eq!(alpha, 180);
        assert_ne!(
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0,
            0
        );
    });
}

#[test]
#[ignore = "creates windows on an inactive desktop"]
fn window_placement_survives_hiding_and_reopening() {
    use crate::window_state;
    use argus_app::preferences::{WindowPlacement, save_window, window};

    // A save renames the file into place, which other programs' use of the
    // shared %TEMP% can refuse: the file has a folder of its own.
    let folder =
        std::env::temp_dir().join(format!("argus-window-placement-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("preferences.json");
    let rect = [90, 80, 890, 680];
    save_window(
        &file,
        WindowPlacement {
            rect,
            maximized: true,
        },
    )
    .unwrap();
    for (maximized, visible_start) in [(true, false), (false, true), (true, true)] {
        let file = file.clone();
        let saved = WindowPlacement { rect, maximized };
        with_window(move |hwnd| unsafe {
            if visible_start {
                SetWindowPos(
                    hwnd,
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                )
                .unwrap();
            }
            window_state::install(hwnd, file.clone());
            install(hwnd, crate::shell::resync_visibility);
            perform(hwnd, Op::Enable(false));
            assert_eq!(IsWindowVisible(hwnd).as_bool(), visible_start);
            window_state::prepare_show(hwnd);
            super::show(hwnd);
            assert!(IsWindowVisible(hwnd).as_bool());
            assert_eq!(IsZoomed(hwnd).as_bool(), maximized, "first show");

            for animate in [false, true] {
                super::hide(hwnd);
                assert!(!IsWindowVisible(hwnd).as_bool());
                perform(hwnd, Op::Enable(animate));
                super::show(hwnd);
                assert_eq!(IsZoomed(hwnd).as_bool(), maximized, "show from tray");
                perform(hwnd, Op::Enable(false));
            }
            let _ = ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
            assert!(IsIconic(hwnd).as_bool());
            window_state::flush();
            assert_eq!(window(&file), Some(saved), "save while minimized");
            super::show(hwnd);
            assert_eq!(IsZoomed(hwnd).as_bool(), maximized, "restore from taskbar");

            // The next window reads the placement left by this one.
            let _ = ShowWindow(hwnd, if maximized { SW_RESTORE } else { SW_MAXIMIZE });
            super::hide(hwnd);
            window_state::flush();
            assert_eq!(
                window(&file),
                Some(WindowPlacement {
                    rect,
                    maximized: !maximized
                })
            );

            // A frame Windows clips while the window is hidden is not the
            // user's: it is not saved, and does not stay (issue 644).
            let mut clipped = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            GetWindowPlacement(hwnd, &mut clipped).unwrap();
            clipped.showCmd = SW_HIDE.0 as u32;
            clipped.rcNormalPosition.right -= 300;
            clipped.rcNormalPosition.bottom -= 200;
            SetWindowPlacement(hwnd, &clipped).unwrap();
            window_state::flush();
            assert_eq!(window(&file).unwrap().rect, rect, "clipped while hidden");
            window_state::prepare_show(hwnd);
            GetWindowPlacement(hwnd, &mut clipped).unwrap();
            let shown = clipped.rcNormalPosition;
            assert_eq!([shown.left, shown.top, shown.right, shown.bottom], rect);
            assert!(!IsWindowVisible(hwnd).as_bool());
        });
    }
    std::fs::remove_dir_all(folder).unwrap();
}
