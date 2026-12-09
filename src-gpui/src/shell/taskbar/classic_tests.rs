use super::*;
use argus_core::monitors::TaskbarStyle;
use argus_view_logic::taskbar_layout::Cell;

thread_local! {
    static RESIZES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

unsafe extern "system" fn button_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING {
        let position = unsafe { &mut *(l.0 as *mut WINDOWPOS) };
        if !position.flags.contains(SWP_NOSIZE) {
            RESIZES.set(RESIZES.get() + 1);
            let minimum = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as i32;
            position.cx = position.cx.max(minimum);
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

fn window(class: PCWSTR, parent: Option<HWND>, [x, y, width, height]: [i32; 4]) -> HWND {
    unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class,
            PCWSTR::null(),
            if parent.is_some() { WS_CHILD } else { WS_POPUP },
            x,
            y,
            width,
            height,
            parent,
            None,
            Some(instance()),
            None,
        )
    }
    .unwrap()
}

/// A hidden secondary taskbar owned by this test's thread. Refresh the worker
/// directly on it so no test window can attach to Explorer.
struct Fixture {
    host: HWND,
    buttons: HWND,
    worker: Worker,
    axis: usize,
}

impl Fixture {
    fn new(vertical: bool) -> Self {
        let root = w!("ArgusTestClassicTaskbar");
        let strip = w!("WorkerW");
        let buttons = w!("MSTaskListWClass");
        for class in [root, strip] {
            register(class, Some(stand_in_procedure), None);
        }
        register(buttons, Some(button_proc), None);
        register(WINDOW_CLASS, Some(window_procedure), None);
        let along = |start, length| {
            if vertical {
                [0, start, 48, length]
            } else {
                [start, 0, length, 48]
            }
        };
        let length = if vertical { 700 } else { 980 };
        let host = window(root, None, along(0, length));
        let scale = unsafe { GetDpiForWindow(host) }.max(96) as f32 / 96.;
        let clock = if vertical { 72. } else { 160. };
        let end = length - (clock * scale).round() as i32;
        let strip = window(strip, Some(host), along(0, end));
        let buttons = window(buttons, Some(strip), along(end - 196, 196));
        let groups = (0..6)
            .map(|i| Group {
                cells: vec![Cell {
                    label: format!("CPU{i}"),
                    key: format!("core{i}"),
                    value: "60%".into(),
                    widest: "100%".into(),
                    ..Default::default()
                }],
                ..Default::default()
            })
            .collect();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                place: TaskbarPlace::Tray,
                offsets: TaskbarOffsets::default(),
                look: Look {
                    style: TaskbarStyle::Curves,
                    ..Default::default()
                },
                display: String::new(),
                font: String::new(),
                groups,
                format: Default::default(),
                revision: 1,
                closed: false,
                seek: false,
            }),
            control: AtomicIsize::new(0),
            done: (Mutex::new(false), Condvar::new()),
            test_hover: Mutex::new(None),
            adjust: Mutex::new(Vec::new()),
        });
        let mut worker = Worker::new(shared, host, true);
        worker.host = Some(Host {
            window: host,
            stand_in: false,
            wanted: String::new(),
            fallback: false,
            primary: false,
            changes: 0,
        });
        Self {
            host,
            buttons,
            worker,
            axis: usize::from(vertical),
        }
    }

    fn refresh(&mut self) {
        let state = self.worker.shared.state.lock().unwrap().clone();
        self.worker.refresh_on(
            self.host,
            &state,
            Instant::now(),
            argus_core::i18n::locale().tag(),
        );
    }

    fn button_length(&self) -> i32 {
        let r = rect_of(self.buttons).unwrap();
        r[self.axis + 2] - r[self.axis]
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.worker.detach();
        unsafe {
            let _ = DestroyWindow(self.host);
        }
    }
}

#[test]
fn classic_bar_fits_whole_readings_and_restores_after_translation_on_either_axis() {
    for vertical in [false, true] {
        let mut bar = Fixture::new(vertical);
        bar.refresh();
        let monitor = rect_of(bar.worker.window.unwrap()).unwrap();
        let buttons = rect_of(bar.buttons).unwrap();
        assert!(buttons[bar.axis + 2] < monitor[bar.axis]);
        assert!((1..6).contains(&bar.worker.layout.tiles.len()));
        let narrowed = bar.button_length();
        assert!((1..196).contains(&narrowed));

        unsafe {
            SetWindowPos(
                bar.host,
                None,
                30,
                30,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .unwrap();
        }
        bar.refresh();
        assert_eq!(bar.button_length(), narrowed);
        bar.worker.detach();
        assert_eq!(bar.button_length(), 196);
    }
}

#[test]
fn classic_bar_remembers_the_minimum_and_refits_when_the_shell_changes_the_band() {
    let mut bar = Fixture::new(false);
    unsafe { SetWindowLongPtrW(bar.buttons, GWLP_USERDATA, 160) };
    bar.refresh();
    assert!(bar.worker.window.is_none());
    assert_eq!(bar.button_length(), 196);
    let attempts = RESIZES.get();
    for _ in 0..3 {
        bar.refresh();
    }
    assert_eq!(RESIZES.get(), attempts);

    let band = unsafe { GetParent(bar.buttons) }.unwrap();
    let end = rect_of(band).unwrap()[2] - rect_of(band).unwrap()[0];
    unsafe {
        SetWindowPos(
            bar.buttons,
            None,
            end - 420,
            0,
            420,
            48,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
    }
    bar.refresh();
    assert!(bar.worker.window.is_some());
    assert!((160..420).contains(&bar.button_length()));
    let attempts = RESIZES.get();
    bar.refresh();
    assert_eq!(RESIZES.get(), attempts);
    bar.worker.detach();
    assert_eq!(bar.button_length(), 420);

    // Explorer lays the narrowed buttons out anew, near a length of their
    // own: theirs to keep.
    bar.refresh();
    assert!(bar.button_length() < 300);
    unsafe {
        SetWindowPos(
            bar.buttons,
            None,
            0,
            0,
            400,
            48,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
    }
    bar.worker.detach();
    assert_eq!(bar.button_length(), 400);
}

#[test]
fn classic_bar_holds_its_place_while_the_shell_nudges_the_narrowed_buttons() {
    let mut bar = Fixture::new(false);
    bar.refresh();
    let monitor = rect_of(bar.worker.window.unwrap()).unwrap();
    let narrowed = rect_of(bar.buttons).unwrap();
    let strip = unsafe { GetParent(bar.buttons) }.unwrap();
    let origin = rect_of(strip).unwrap()[0];
    // Explorer lays the narrowed buttons out a few pixels shorter, longer or
    // further along: still the monitor's narrowing, not a new full length.
    for (shift, change) in [(0, -3), (0, 3), (2, -2), (0, -6), (-1, 1)] {
        unsafe {
            SetWindowPos(
                bar.buttons,
                None,
                narrowed[0] - origin + shift,
                0,
                narrowed[2] - narrowed[0] + change,
                48,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .unwrap();
        }
        for _ in 0..3 {
            bar.refresh();
            assert_eq!(rect_of(bar.worker.window.unwrap()).unwrap(), monitor);
            assert!(rect_of(bar.buttons).unwrap()[2] < monitor[0]);
        }
    }
    bar.worker.detach();
    assert_eq!(rect_of(bar.buttons).unwrap()[2], rect_of(strip).unwrap()[2]);
}

#[test]
fn classic_bar_takes_the_space_before_a_centred_start_button_without_narrowing() {
    let mut bar = Fixture::new(false);
    bar.worker.shared.state.lock().unwrap().place = TaskbarPlace::Start;
    register(START_CLASS, Some(stand_in_procedure), None);
    let start = window(START_CLASS, Some(bar.host), [400, 0, 45, 48]);
    let move_start = |x| unsafe {
        SetWindowPos(
            start,
            None,
            x,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
    };
    let before_start = |bar: &Fixture| {
        let monitor = rect_of(bar.worker.window.unwrap()).unwrap();
        monitor[0] > rect_of(bar.host).unwrap()[0] && monitor[2] < rect_of(start).unwrap()[0]
    };
    bar.refresh();
    assert!(before_start(&bar));
    assert_eq!(bar.button_length(), 196);

    // The start button at the taskbar's start: by the tray, in room the
    // buttons give up.
    move_start(0);
    bar.refresh();
    let monitor = rect_of(bar.worker.window.unwrap()).unwrap();
    assert!(rect_of(bar.buttons).unwrap()[2] < monitor[0]);
    assert!(bar.button_length() < 196);

    // Centred again: before it, the buttons given their length back.
    move_start(400);
    bar.refresh();
    assert!(before_start(&bar));
    assert_eq!(bar.button_length(), 196);
}

#[test]
fn classic_bar_follows_the_tray_and_restores_within_the_strip() {
    let mut bar = Fixture::new(false);
    let strip = unsafe { GetParent(bar.buttons) }.unwrap();
    let end = rect_of(strip).unwrap()[2] - rect_of(bar.host).unwrap()[0];
    register(TRAY_CLASS, Some(stand_in_procedure), None);
    let tray = window(TRAY_CLASS, Some(bar.host), [end - 36, 0, 84, 48]);
    bar.refresh();
    let right = rect_of(bar.worker.window.unwrap()).unwrap()[2];
    assert!(right < rect_of(tray).unwrap()[0]);

    unsafe {
        SetWindowPos(
            tray,
            None,
            end - 12,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
    }
    bar.refresh();
    assert_eq!(rect_of(bar.worker.window.unwrap()).unwrap()[2], right + 24);

    // Explorer gives the buttons a new width that extends past their strip.
    unsafe {
        SetWindowPos(
            bar.buttons,
            None,
            0,
            0,
            220,
            48,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
    }
    bar.refresh();
    bar.worker.detach();
    assert_eq!(rect_of(bar.buttons).unwrap()[2], rect_of(strip).unwrap()[2]);
}

#[test]
fn classic_bar_keeps_the_offset_from_the_tray_and_stops_where_the_room_ends() {
    let mut bar = Fixture::new(false);
    bar.refresh();
    let monitor = rect_of(bar.worker.window.unwrap()).unwrap();
    let scale = unsafe { GetDpiForWindow(bar.host) }.max(96) as f32 / 96.;
    bar.worker.shared.state.lock().unwrap().offsets = TaskbarOffsets { tray: 20, start: 0 };
    bar.refresh();
    let moved = rect_of(bar.worker.window.unwrap()).unwrap();
    assert_eq!(moved[2], monitor[2] - (20. * scale).round() as i32);
    assert!(rect_of(bar.buttons).unwrap()[2] < moved[0]);
    // Past the room, the monitor stops at its end with a reading.
    bar.worker.shared.state.lock().unwrap().offsets.tray = 4000;
    bar.refresh();
    let far = rect_of(bar.worker.window.unwrap()).unwrap();
    assert!(far[2] < moved[2]);
    assert_eq!(bar.worker.layout.tiles.len(), 1);
    assert!(!bar.worker.layout.cut.is_empty());
    assert!(rect_of(bar.buttons).unwrap()[2] < far[0]);
    bar.worker.detach();
    assert_eq!(bar.button_length(), 196);
}

#[test]
fn classic_bar_leaves_buttons_another_program_narrowed_beside_it() {
    let mut bar = Fixture::new(false);
    let scale = unsafe { GetDpiForWindow(bar.host) }.max(96) as f32 / 96.;
    {
        // One reading: the buttons keep most of their length.
        let mut state = bar.worker.shared.state.lock().unwrap();
        state.groups.truncate(1);
        state.offsets = TaskbarOffsets { tray: 20, start: 0 };
    }
    bar.refresh();
    let monitor = rect_of(bar.worker.window.unwrap()).unwrap();
    // TrafficMonitor narrows the buttons once more for its own window
    // whenever their length is not the one it set last.
    let other = bar.button_length() / 3;
    assert!(other > (8. * scale).round() as i32);
    let narrow_further = |bar: &Fixture| {
        let strip = unsafe { GetParent(bar.buttons) }.unwrap();
        let origin = rect_of(strip).unwrap()[0];
        let buttons = rect_of(bar.buttons).unwrap();
        unsafe {
            SetWindowPos(
                bar.buttons,
                None,
                buttons[0] - origin,
                0,
                buttons[2] - buttons[0] - other,
                48,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .unwrap();
        }
        bar.button_length()
    };
    let shared = narrow_further(&bar);
    let resizes = RESIZES.get();
    for _ in 0..3 {
        bar.refresh();
        assert_eq!(bar.button_length(), shared);
        assert_eq!(rect_of(bar.worker.window.unwrap()).unwrap(), monitor);
    }
    assert_eq!(RESIZES.get(), resizes);
    // Wanting more room, the monitor gives the buttons back what it took,
    // and leaves the other program's narrowing after that too.
    bar.worker.shared.state.lock().unwrap().offsets.tray = 0;
    bar.refresh();
    let given_back = bar.button_length();
    assert!(given_back > shared);
    let shared = narrow_further(&bar);
    let resizes = RESIZES.get();
    bar.refresh();
    assert_eq!(bar.button_length(), shared);
    assert_eq!(RESIZES.get(), resizes);
    bar.worker.detach();
    assert_eq!(bar.button_length(), 196);
}

/// How many times the monitor asked the main window (here: its taskbar) to
/// show or hide the window, since asked last.
fn toggles(host: HWND) -> usize {
    let mut message = MSG::default();
    let mut toggles = 0;
    while unsafe { PeekMessageW(&mut message, Some(host), MESSAGE, MESSAGE, PM_REMOVE) }.as_bool() {
        toggles += usize::from(message.wParam.0 == Action::Toggle as usize);
    }
    toggles
}

#[test]
fn a_click_begun_on_the_monitor_being_moved_lets_the_pointer_go_and_shows_nothing() {
    let mut bar = Fixture::new(false);
    bar.worker.adjusting = Some(adjust::Adjusting::default());
    bar.refresh();
    let window = bar.worker.window.unwrap();
    toggles(bar.host);
    // Pressed, as the window procedure does: it takes hold of the monitor.
    bar.worker.pressed_adjusting = true;
    assert!(bar.worker.grab(window, [4, 4]));
    unsafe { SetCapture(window) };
    assert_eq!(adjusted().map(|adjusted| adjusted.held), Some(true));
    // The moving ends before the button goes up (the strip lost the
    // foreground): the pointer goes free, and the release opens nothing.
    bar.worker.end_adjusting(true);
    assert_ne!(unsafe { GetCapture() }, window);
    bar.worker.released();
    assert_eq!(toggles(bar.host), 0);
    // A click on the monitor no longer moved shows or hides the window.
    bar.worker.released();
    assert_eq!(toggles(bar.host), 1);
}
