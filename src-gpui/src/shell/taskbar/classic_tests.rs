use super::*;
use argus_core::monitors::TaskbarStyle;
use argus_view_logic::taskbar_layout::Cell;
use std::sync::MutexGuard;

thread_local! {
    static RESIZES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Explorer lays the buttons out anew while the monitor resizes them,
    /// once (along a horizontal taskbar): their strip shortened by so much,
    /// as the tray fills in, and the buttons from their start to its end.
    static RELAID: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

unsafe extern "system" fn button_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING {
        let position = unsafe { &mut *(l.0 as *mut WINDOWPOS) };
        if !position.flags.contains(SWP_NOSIZE) {
            RESIZES.set(RESIZES.get() + 1);
            if let Some(shorter) = RELAID.take() {
                let strip = unsafe { GetParent(hwnd) }.unwrap();
                let [left, top, right, bottom] = rect_of(strip).unwrap();
                let length = right - left - shorter;
                unsafe {
                    SetWindowPos(
                        strip,
                        None,
                        0,
                        0,
                        length,
                        bottom - top,
                        SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
                    )
                    .unwrap();
                }
                let start = rect_of(hwnd).unwrap()[0] - left;
                position.x = start;
                position.cx = length - start;
            }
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
    /// Held once the monitor is being moved (`begin_adjusting`). Let go
    /// after `drop` detached the worker, which writes `ADJUSTED` once more.
    adjusting: Option<MutexGuard<'static, ()>>,
}

impl Fixture {
    /// What a monitor shares with the interface, showing `groups`.
    fn shared(groups: Vec<Group>) -> Arc<Shared> {
        Arc::new(Shared {
            state: Mutex::new(State {
                place: Some(TaskbarPlace::Tray),
                offsets: TaskbarOffsets::default(),
                look: Look {
                    style: TaskbarStyle::Curves,
                    ..Default::default()
                },
                display: String::new(),
                font: String::new(),
                groups: Arc::new(groups),
                format: Default::default(),
                revision: 1,
                closed: false,
                seek: false,
            }),
            control: AtomicIsize::new(0),
            done: (Mutex::new(false), Condvar::new()),
            test_hover: Mutex::new(None),
            adjust: Mutex::new(Vec::new()),
            replaced: Mutex::new(false),
        })
    }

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
        // A classic taskbar shows the list that draws its buttons, as
        // Windows 11's own taskbar does not (`laid_out_classic`). The hidden
        // root keeps it off the screen.
        let _ = unsafe { ShowWindow(buttons, SW_SHOWNA) };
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
        let mut worker = Worker::new(Self::shared(groups), host, true);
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
            adjusting: None,
        }
    }

    /// The monitor begins being moved. What the interface hears of that
    /// (`ADJUSTED`) is the whole process's, and tests run side by side: one
    /// test at a time moves its monitor, until its fixture goes.
    fn begin_adjusting(&mut self) {
        static SERIAL: Mutex<()> = Mutex::new(());
        // A test that failed holding it leaves nothing to mend.
        self.adjusting
            .get_or_insert_with(|| SERIAL.lock().unwrap_or_else(|e| e.into_inner()));
        self.worker.adjusting = Some(adjust::Adjusting::default());
    }

    // Keep the simulated bar 48 DIPs thick so it draws curves even at
    // high DPI. Allow for a whole reading, overflow and a 20-DIP offset.
    fn with_readings(vertical: bool) -> Self {
        let bar = Self::new(vertical);
        let scale = unsafe { GetDpiForWindow(bar.host) }.max(96) as f32 / 96.;
        let thickness = (48. * scale).round() as i32;
        let host = rect_of(bar.host).unwrap();
        let length = host[bar.axis + 2] - host[bar.axis];
        let strip = unsafe { GetParent(bar.buttons) }.unwrap();
        let end = bar.span().1;
        let start = end - (196. * scale).round() as i32;
        for (window, first, last) in [
            (bar.host, 0, length),
            (strip, 0, end),
            (bar.buttons, start, end),
        ] {
            let [x, y, w, h] = if vertical {
                [0, first, thickness, last - first]
            } else {
                [first, 0, last - first, thickness]
            };
            unsafe {
                SetWindowPos(window, None, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
            }
        }
        bar
    }

    fn refresh(&mut self) {
        let state = self.worker.shared.state.lock().unwrap().clone();
        self.worker.refresh_on(
            self.host,
            &state,
            Instant::now(),
            argus_core::i18n::shown_tag(),
        );
    }

    fn button_length(&self) -> i32 {
        let r = rect_of(self.buttons).unwrap();
        r[self.axis + 2] - r[self.axis]
    }

    fn place_at_start(&self) {
        self.worker.shared.state.lock().unwrap().place = Some(TaskbarPlace::Start);
    }

    fn gap(&self) -> i32 {
        let scale = unsafe { GetDpiForWindow(self.host) }.max(96) as f32 / 96.;
        (4. * scale).round() as i32
    }

    /// Where the buttons' strip starts on screen, along the taskbar.
    fn origin(&self) -> i32 {
        let strip = unsafe { GetParent(self.buttons) }.unwrap();
        rect_of(strip).unwrap()[self.axis]
    }

    /// Where the buttons start and end along their strip, relative to it.
    fn span(&self) -> (i32, i32) {
        let r = rect_of(self.buttons).unwrap();
        let origin = self.origin();
        (r[self.axis] - origin, r[self.axis + 2] - origin)
    }

    /// Lays the buttons from `start` to `end` along their strip, as
    /// Explorer or another program would.
    fn lay(&self, (start, end): (i32, i32)) {
        let [x, y, width, height] = if self.axis == 1 {
            [0, start, 48, end - start]
        } else {
            [start, 0, end - start, 48]
        };
        unsafe {
            SetWindowPos(
                self.buttons,
                None,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .unwrap();
        }
    }

    /// The monitor's window along the taskbar, relative to the buttons'
    /// strip: where it starts and ends.
    fn monitor(&self) -> (i32, i32) {
        let r = rect_of(self.worker.window.unwrap()).unwrap();
        let origin = self.origin();
        (r[self.axis] - origin, r[self.axis + 2] - origin)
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
        let mut bar = Fixture::with_readings(vertical);
        let length = bar.button_length();
        bar.refresh();
        let monitor = rect_of(bar.worker.window.unwrap()).unwrap();
        let buttons = rect_of(bar.buttons).unwrap();
        assert!(buttons[bar.axis + 2] < monitor[bar.axis]);
        assert!((1..6).contains(&bar.worker.layout.tiles.len()));
        let narrowed = bar.button_length();
        assert!((1..length).contains(&narrowed));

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
        assert_eq!(bar.button_length(), length);
    }
}

/// The buttons' strip also covers the room the monitor lies in: raised, it
/// hides the monitor, which neither moves nor becomes invisible (#1194).
#[test]
fn classic_bar_comes_back_at_once_when_the_shells_strip_is_raised_over_it() {
    let mut bar = Fixture::new(false);
    bar.refresh();
    let monitor = bar.worker.window.unwrap();
    let strip = unsafe { GetParent(bar.buttons) }.unwrap();
    let _ = unsafe { ShowWindow(strip, SW_SHOWNA) };
    let raise = || unsafe {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        SetWindowPos(strip, Some(HWND_TOP), 0, 0, 0, 0, flags).unwrap();
    };
    assert!(order::covering(monitor).is_none());
    raise();
    assert_eq!(order::covering(monitor), Some(strip));
    bar.refresh();
    assert!(order::covering(monitor).is_none());
    // From here on without waiting for the check.
    let now = Instant::now();
    raise();
    bar.worker.children_reordered(strip, now);
    assert!(order::covering(monitor).is_some());
    bar.worker.children_reordered(bar.host, now);
    assert!(order::covering(monitor).is_none());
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
    bar.worker.shared.state.lock().unwrap().place = Some(TaskbarPlace::Start);
    register(START_CLASS, Some(stand_in_procedure), None);
    let start = window(START_CLASS, Some(bar.host), [400, 0, 45, 48]);
    // StartAllBack keeps the weather at the taskbar's start, shown (on a
    // taskbar that is not).
    let weather_class = w!("SIBTrayButton");
    register(weather_class, Some(stand_in_procedure), None);
    let weather = window(weather_class, Some(bar.host), [0, 0, 72, 48]);
    unsafe {
        let _ = ShowWindow(weather, SW_SHOWNOACTIVATE);
    }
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
        monitor[0] > rect_of(weather).unwrap()[2] && monitor[2] < rect_of(start).unwrap()[0]
    };
    bar.refresh();
    assert!(before_start(&bar));
    assert_eq!(bar.button_length(), 196);

    // The start button at the taskbar's start: at the buttons' start, in
    // room they give up there.
    move_start(0);
    bar.refresh();
    let natural = rect_of(bar.buttons).unwrap()[2] - 196;
    let monitor = rect_of(bar.worker.window.unwrap()).unwrap();
    assert!(monitor[0] > natural && monitor[2] < rect_of(bar.buttons).unwrap()[0]);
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
fn classic_bar_without_a_tray_ends_by_the_clock_while_it_shows() {
    use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNA, ShowWindow};
    // Another display's classic taskbar: no notification area, only the
    // clock's window after the buttons' strip, unless it is turned off.
    for shown in [false, true] {
        let mut bar = Fixture::new(false);
        let scale = unsafe { GetDpiForWindow(bar.host) }.max(96) as f32 / 96.;
        let length = {
            let host = rect_of(bar.host).unwrap();
            host[2] - host[0]
        };
        let reserve = (160. * scale).round() as i32;
        let clock_at = length - (75. * scale).round() as i32;
        register(w!("ClockButton"), Some(stand_in_procedure), None);
        let clock = window(
            w!("ClockButton"),
            Some(bar.host),
            [clock_at, 0, length - clock_at, 48],
        );
        if shown {
            unsafe {
                let _ = ShowWindow(clock, SW_SHOWNA);
            }
        }
        let strip = unsafe { GetParent(bar.buttons) }.unwrap();
        unsafe {
            SetWindowPos(
                strip,
                None,
                0,
                0,
                clock_at,
                48,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .unwrap();
        }
        let start = bar.span().0;
        bar.lay((start, clock_at));
        bar.refresh();
        let monitor = bar.monitor();
        if shown {
            assert_eq!(monitor.1, clock_at - bar.gap());
        } else {
            assert!(monitor.1 <= length - reserve);
        }
        assert!(bar.span().1 < monitor.0);
        bar.worker.detach();
        assert_eq!(bar.span(), (start, clock_at));
    }
}

#[test]
fn classic_bar_keeps_the_offset_from_the_tray_and_stops_where_the_room_ends() {
    let mut bar = Fixture::with_readings(false);
    let length = bar.button_length();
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
    assert_eq!(bar.button_length(), length);
}

#[test]
fn classic_bar_leaves_buttons_another_program_narrowed_beside_it() {
    let mut bar = Fixture::new(false);
    let scale = unsafe { GetDpiForWindow(bar.host) }.max(96) as f32 / 96.;
    {
        // One reading: the buttons keep most of their length.
        let mut state = bar.worker.shared.state.lock().unwrap();
        Arc::make_mut(&mut state.groups).truncate(1);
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

#[test]
fn classic_bar_at_the_start_narrows_the_buttons_from_theirs_and_restores_them_on_either_axis() {
    for vertical in [false, true] {
        let mut bar = Fixture::with_readings(vertical);
        bar.place_at_start();
        let natural = bar.span();
        bar.refresh();
        // A gap after where the buttons started, which now start a gap
        // after it and end where they did.
        let monitor = bar.monitor();
        let narrowed = bar.span();
        assert_eq!(monitor.0, natural.0 + bar.gap());
        assert_eq!(narrowed.0, monitor.1 + bar.gap());
        assert_eq!(narrowed.1, natural.1);
        assert!((1..6).contains(&bar.worker.layout.tiles.len()));
        let resizes = RESIZES.get();
        bar.refresh();
        assert_eq!(RESIZES.get(), resizes);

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
        assert_eq!(bar.span(), narrowed);
        assert_eq!(bar.monitor(), monitor);
        bar.worker.detach();
        assert_eq!(bar.span(), natural);
    }
}

#[test]
fn classic_bar_gives_the_buttons_one_edge_back_before_it_takes_the_other() {
    let mut bar = Fixture::new(false);
    let natural = bar.span();
    bar.place_at_start();
    bar.refresh();
    let at_start = bar.span();
    assert!(at_start.0 > natural.0);
    assert_eq!(at_start.1, natural.1);

    bar.worker.shared.state.lock().unwrap().place = Some(TaskbarPlace::Tray);
    bar.refresh();
    let by_tray = bar.span();
    assert_eq!(by_tray.0, natural.0);
    assert!(by_tray.1 < natural.1);
    assert_eq!(bar.monitor().0, by_tray.1 + bar.gap());

    bar.place_at_start();
    bar.refresh();
    assert_eq!(bar.span(), at_start);
    bar.worker.detach();
    assert_eq!(bar.span(), natural);
}

#[test]
fn classic_bar_at_the_start_holds_its_place_while_the_shell_nudges_or_lays_out_the_buttons() {
    let mut bar = Fixture::new(false);
    bar.place_at_start();
    let natural = bar.span();
    bar.refresh();
    let monitor = bar.monitor();
    let narrowed = bar.span();
    // Explorer lays the narrowed buttons out a few pixels sooner, later or
    // shorter: still the monitor's narrowing, not a new start of their own.
    for (shift, change) in [(-3, 0), (3, 0), (2, -2), (-6, 0), (-1, 1), (0, -6)] {
        bar.lay((narrowed.0 + shift, narrowed.1 + change));
        for _ in 0..3 {
            bar.refresh();
            assert_eq!(bar.monitor(), monitor);
            assert!(bar.span().0 > monitor.1);
        }
    }
    // Laid out anew from their own start: narrowed again, just so.
    bar.lay(natural);
    bar.refresh();
    assert_eq!(bar.span(), narrowed);
    assert_eq!(bar.monitor(), monitor);
    let resizes = RESIZES.get();
    bar.refresh();
    assert_eq!(RESIZES.get(), resizes);
    bar.worker.detach();
    assert_eq!(bar.span(), natural);
}

#[test]
fn classic_bar_at_the_start_remembers_the_minimum_explorer_keeps() {
    let mut bar = Fixture::new(false);
    bar.place_at_start();
    let natural = bar.span();
    unsafe { SetWindowLongPtrW(bar.buttons, GWLP_USERDATA, 160) };
    bar.refresh();
    assert!(bar.worker.window.is_none());
    assert_eq!(bar.span(), natural);
    let attempts = RESIZES.get();
    for _ in 0..3 {
        bar.refresh();
    }
    assert_eq!(RESIZES.get(), attempts);

    // Laid out longer: room for some readings, the buttons kept at least as
    // long as Explorer lets them be.
    let longer = (natural.1 - 420, natural.1);
    bar.lay(longer);
    bar.refresh();
    assert!(bar.worker.window.is_some());
    let (start, end) = bar.span();
    assert_eq!(end, longer.1);
    assert!((160..420).contains(&(end - start)));
    assert!(start > bar.monitor().1);
    let attempts = RESIZES.get();
    bar.refresh();
    assert_eq!(RESIZES.get(), attempts);
    bar.worker.detach();
    assert_eq!(bar.span(), longer);
}

#[test]
fn classic_bar_asks_again_when_explorer_lays_the_buttons_out_anew_meanwhile() {
    // Laid out anew as they were, or in a strip the tray shortened: not a
    // minimum of Explorer's, which would leave the monitor no room.
    for at_start in [false, true] {
        for shorter in [0, 48] {
            let mut bar = Fixture::new(false);
            if at_start {
                bar.place_at_start();
            }
            let natural = bar.span();
            let strip = natural.1 - shorter;
            RELAID.set(Some(shorter));
            bar.refresh();
            assert_eq!(RELAID.get(), None);
            assert!(bar.worker.window.is_some());
            let (start, end) = bar.span();
            if at_start {
                assert!(start > bar.monitor().1);
                assert_eq!(end, strip);
            } else {
                assert_eq!(start, natural.0);
                assert!(end < bar.monitor().0);
                assert!(bar.monitor().1 <= strip);
            }
            let resizes = RESIZES.get();
            bar.refresh();
            assert_eq!(RESIZES.get(), resizes);
            bar.worker.detach();
            assert_eq!(bar.span(), (natural.0, strip));
        }
    }
}

#[test]
fn classic_bar_at_the_start_brings_buttons_left_past_their_strip_back_within_it() {
    let mut bar = Fixture::new(false);
    bar.place_at_start();
    Arc::make_mut(&mut bar.worker.shared.state.lock().unwrap().groups).truncate(1);
    let natural = bar.span();
    bar.refresh();
    let monitor = bar.monitor();
    let narrowed = bar.span();
    assert_eq!(narrowed.1, natural.1);
    // Explorer shortens the strip under them, as the tray fills in while it
    // starts, and leaves them reaching past its end, their last buttons
    // hidden.
    let strip = unsafe { GetParent(bar.buttons) }.unwrap();
    let [left, top, right, bottom] = rect_of(strip).unwrap();
    unsafe {
        SetWindowPos(
            strip,
            None,
            0,
            0,
            right - left - 48,
            bottom - top,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
    }
    assert_eq!(bar.span(), narrowed);
    bar.refresh();
    assert_eq!(bar.monitor(), monitor);
    assert_eq!(bar.span(), (narrowed.0, natural.1 - 48));
    let resizes = RESIZES.get();
    bar.refresh();
    assert_eq!(RESIZES.get(), resizes);
    bar.worker.detach();
    assert_eq!(bar.span(), (natural.0, natural.1 - 48));
}

#[test]
fn classic_bar_keeps_the_offset_from_the_buttons_start_and_stops_where_the_room_ends() {
    let mut bar = Fixture::with_readings(false);
    bar.place_at_start();
    let natural = bar.span();
    bar.refresh();
    let monitor = bar.monitor();
    let scale = unsafe { GetDpiForWindow(bar.host) }.max(96) as f32 / 96.;
    bar.worker.shared.state.lock().unwrap().offsets = TaskbarOffsets { tray: 0, start: 20 };
    bar.refresh();
    let moved = bar.monitor();
    assert_eq!(moved.0, monitor.0 + (20. * scale).round() as i32);
    assert_eq!(bar.span().0, moved.1 + bar.gap());
    // Past the room, the monitor stops at its end with a reading.
    bar.worker.shared.state.lock().unwrap().offsets.start = 4000;
    bar.refresh();
    let far = bar.monitor();
    assert!(far.0 > moved.0);
    assert_eq!(bar.worker.layout.tiles.len(), 1);
    assert!(!bar.worker.layout.cut.is_empty());
    assert!(bar.span().0 > far.1);
    assert_eq!(bar.span().1, natural.1);
    bar.worker.detach();
    assert_eq!(bar.span(), natural);
}

/// Another program narrowing the buttons for a window of its own as
/// TrafficMonitor does: whenever their length is not the one it set last,
/// it takes them for whole and takes its window's length off their end (by
/// the tray) or their start (on its left side).
struct Other {
    at_end: bool,
    own: i32,
    set: Option<i32>,
}

impl Other {
    fn check(&mut self, bar: &Fixture) {
        let (start, end) = bar.span();
        if self.set == Some(end - start) {
            return;
        }
        let span = if self.at_end {
            (start, end - self.own)
        } else {
            (start + self.own, end)
        };
        bar.lay(span);
        self.set = Some(span.1 - span.0);
    }
}

#[test]
fn classic_bar_turned_off_and_on_beside_another_program_comes_back_where_it_was() {
    let mut bar = Fixture::new(false);
    Arc::make_mut(&mut bar.worker.shared.state.lock().unwrap().groups).truncate(1);
    let natural = bar.span();
    let mut other = Other {
        at_end: true,
        own: (natural.1 - natural.0) / 6,
        set: None,
    };
    assert!(other.own > 2 * bar.gap());
    // The other program there first, as when Argus starts after it.
    other.check(&bar);
    let alone = bar.span();
    assert_eq!(alone, (natural.0, natural.1 - other.own));
    let settle = |bar: &mut Fixture, other: &mut Other| {
        for _ in 0..3 {
            bar.refresh();
            other.check(bar);
        }
        bar.monitor()
    };
    let first = settle(&mut bar, &mut other);
    assert!(first.1 <= alone.1);
    // Each time it goes, the monitor gives back the other program's share
    // too: taking it again, the other program leaves the buttons as it did
    // alone, not its share shorter each time, nor the monitor further from
    // the tray each time it comes back (#708).
    for _ in 0..3 {
        bar.worker.detach();
        other.check(&bar);
        assert_eq!(bar.span(), alone);
        assert_eq!(settle(&mut bar, &mut other), first);
    }
}

/// Where the process standing in for another program reads the strip its
/// window goes in.
const STRIP_VARIABLE: &str = "ARGUS_TEST_TASKBAR_STRIP";
const PROGRAM_CLASS: PCWSTR = w!("ArgusTestOtherProgram");

#[test]
#[ignore = "subprocess of classic_bar_keeps_its_place_beside_another_programs_window_in_the_strip"]
fn another_program_with_a_window_in_the_strip() {
    unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if msg == WM_DESTROY {
            unsafe { PostQuitMessage(0) };
        }
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }
    let strip: isize = std::env::var(STRIP_VARIABLE).unwrap().parse().unwrap();
    register(PROGRAM_CLASS, Some(procedure), None);
    unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_NOPARENTNOTIFY,
            PROGRAM_CLASS,
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            0,
            0,
            Some(HWND(strip as _)),
            None,
            Some(instance()),
            None,
        )
        .unwrap();
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

/// Another program's window among the strip's own, in a process of its own.
struct Program {
    process: std::process::Child,
    window: HWND,
}

impl Program {
    fn start(strip: HWND) -> Self {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        let mut process = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "shell::taskbar::classic_tests::another_program_with_a_window_in_the_strip",
                "--ignored",
            ])
            .env(STRIP_VARIABLE, (strip.0 as isize).to_string())
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        loop {
            // The strip's thread answers what making a child of it sends.
            let mut message = MSG::default();
            let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
            if let Ok(window) =
                unsafe { FindWindowExW(Some(strip), None, PROGRAM_CLASS, PCWSTR::null()) }
            {
                return Self { process, window };
            }
            if let Some(status) = process.try_wait().unwrap() {
                panic!("the other program ended without a window: {status}");
            }
            if started.elapsed() > Duration::from_secs(30) {
                let _ = process.kill();
                let _ = process.wait();
                panic!("the other program made no window");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Lays its window right after the buttons, as TrafficMonitor does on a
    /// classic taskbar.
    fn follow(&self, bar: &Fixture, length: i32) {
        unsafe {
            SetWindowPos(
                self.window,
                None,
                bar.span().1 + 2,
                0,
                length,
                48,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .unwrap();
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// TrafficMonitor puts its window in the buttons' own strip, right after
/// them, and moves it along whenever their length changes. Taken for a band
/// of the shell's, it would end the monitor's room, the monitor would narrow
/// the buttons before it, and both would go on so until no room is left
/// (#784, #1177).
#[test]
fn classic_bar_keeps_its_place_beside_another_programs_window_in_the_strip() {
    let mut bar = Fixture::new(false);
    Arc::make_mut(&mut bar.worker.shared.state.lock().unwrap().groups).truncate(1);
    let strip = unsafe { GetParent(bar.buttons) }.unwrap();
    let natural = bar.span();
    // Only before a tray does a band end the room.
    register(TRAY_CLASS, Some(stand_in_procedure), None);
    window(TRAY_CLASS, Some(bar.host), [natural.1, 0, 84, 48]);
    let mut other = Other {
        at_end: true,
        own: (natural.1 - natural.0) / 6,
        set: None,
    };
    let program = Program::start(strip);
    other.check(&bar);
    program.follow(&bar, other.own);
    let alone = bar.span();
    for _ in 0..3 {
        bar.refresh();
        other.check(&bar);
        program.follow(&bar, other.own);
    }
    let (span, monitor) = (bar.span(), bar.monitor());
    assert!(monitor.1 <= alone.1 && monitor.1 > alone.1 - 2 * bar.gap());
    assert!(rect_of(program.window).unwrap()[2] - bar.origin() <= monitor.0);
    let resizes = RESIZES.get();
    for _ in 0..12 {
        bar.refresh();
        other.check(&bar);
        program.follow(&bar, other.own);
        assert_eq!((bar.span(), bar.monitor()), (span, monitor));
    }
    assert_eq!(RESIZES.get(), resizes);
    bar.worker.detach();
    other.check(&bar);
    assert_eq!(bar.span(), alone);
}

/// A band of the shell's own, such as the docked language bar, right after
/// the buttons: the monitor ends before it. While the shell lays the strip
/// out anew, the same band may still lie within the buttons (#784).
#[test]
fn classic_bar_ends_before_the_shells_own_band_but_not_before_one_within_the_buttons() {
    let mut bar = Fixture::new(false);
    Arc::make_mut(&mut bar.worker.shared.state.lock().unwrap().groups).truncate(1);
    let strip = unsafe { GetParent(bar.buttons) }.unwrap();
    let natural = bar.span();
    register(TRAY_CLASS, Some(stand_in_procedure), None);
    window(TRAY_CLASS, Some(bar.host), [natural.1, 0, 84, 48]);
    bar.refresh();
    let alone = bar.monitor();
    bar.worker.detach();
    assert_eq!(bar.span(), natural);

    let length = (natural.1 - natural.0) / 6;
    let end = natural.1 - length;
    let band = window(w!("WorkerW"), Some(strip), [end, 0, length, 48]);
    let _ = unsafe { ShowWindow(band, SW_SHOWNA) };
    bar.lay((natural.0, end));
    bar.refresh();
    let monitor = bar.monitor();
    assert_eq!(monitor.1, end - bar.gap());
    assert!(bar.span().1 < monitor.0);
    bar.worker.detach();
    assert_eq!(bar.span(), (natural.0, end));

    // The buttons already as long as without the band, which has yet to go.
    bar.lay(natural);
    unsafe {
        SetWindowPos(
            band,
            None,
            natural.0 + 1,
            0,
            length,
            48,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
    }
    bar.refresh();
    assert_eq!(bar.monitor(), alone);
}

#[test]
fn classic_bar_at_the_start_shares_the_buttons_with_another_program_narrowing_them() {
    for at_end in [true, false] {
        let mut bar = Fixture::new(false);
        bar.place_at_start();
        {
            // One reading: the buttons keep most of their length.
            let mut state = bar.worker.shared.state.lock().unwrap();
            Arc::make_mut(&mut state.groups).truncate(1);
            state.offsets = TaskbarOffsets { tray: 0, start: 20 };
        }
        let natural = bar.span();
        let mut other = Other {
            at_end,
            own: (natural.1 - natural.0) / 6,
            set: None,
        };
        assert!(other.own > 2 * bar.gap());
        // Both have their way once, then neither moves the buttons again.
        let settle = |bar: &mut Fixture, other: &mut Other| {
            for _ in 0..3 {
                bar.refresh();
                other.check(bar);
            }
            let resizes = RESIZES.get();
            let (span, monitor) = (bar.span(), bar.monitor());
            for _ in 0..3 {
                bar.refresh();
                other.check(bar);
                assert_eq!(bar.span(), span);
                assert_eq!(bar.monitor(), monitor);
            }
            assert_eq!(RESIZES.get(), resizes);
            assert!(span.0 > monitor.1);
            (span, monitor)
        };
        let (first, monitor) = settle(&mut bar, &mut other);
        let ours = monitor.1 + bar.gap();
        if at_end {
            assert_eq!(first, (ours, natural.1 - other.own));
        } else {
            assert_eq!(first, (ours + other.own, natural.1));
        }
        // Wanting less room, the monitor gives the buttons back their start;
        // the other program takes its share once more, not more each time.
        bar.worker.shared.state.lock().unwrap().offsets.start = 0;
        let (second, monitor) = settle(&mut bar, &mut other);
        let ours = monitor.1 + bar.gap();
        assert!(ours < first.0);
        if at_end {
            assert_eq!(second, (ours, natural.1 - other.own));
        } else {
            assert_eq!(second, (ours + other.own, natural.1));
        }
        bar.worker.detach();
        assert_eq!(bar.span().0, natural.0);
    }
}

#[test]
fn classic_bar_moved_by_hand_at_the_start_lies_where_it_was_moved_to() {
    let mut bar = Fixture::new(false);
    bar.place_at_start();
    // One reading, as long wherever it lies.
    Arc::make_mut(&mut bar.worker.shared.state.lock().unwrap().groups).truncate(1);
    let natural = bar.span();
    bar.begin_adjusting();
    bar.refresh();
    let adjusting = bar.worker.adjusting.as_ref().unwrap();
    assert_eq!(adjusting.side, Some(TaskbarPlace::Start));
    assert!(adjusting.reach.unwrap().most > 0);
    // The window covers the room, from a gap after the buttons' own start.
    assert_eq!(bar.monitor().0, natural.0 + bar.gap());
    let before = bar.span();
    let adjusting = bar.worker.adjusting.as_mut().unwrap();
    adjusting.offset = 10;
    adjusting.moved = true;
    bar.refresh();
    let scale = unsafe { GetDpiForWindow(bar.host) }.max(96) as f32 / 96.;
    assert_eq!(bar.span().0, before.0 + (10. * scale).round() as i32);
    bar.worker.end_adjusting(true);
    assert_eq!(
        bar.worker.shared.state.lock().unwrap().offsets,
        TaskbarOffsets { tray: 0, start: 10 }
    );
    bar.refresh();
    assert_eq!(bar.span().0, before.0 + (10. * scale).round() as i32);
    bar.worker.detach();
    assert_eq!(bar.span(), natural);
}

/// Turned off while the shell holds its thread up, a monitor may still run
/// when the next one is on the taskbar: it neither overwrites nor clears what
/// that one says of itself.
#[test]
fn a_monitor_that_goes_on_beside_the_next_one_leaves_its_state_alone() {
    let mut old = Fixture::new(false);
    old.begin_adjusting();
    old.refresh();
    let said = adjusted().unwrap();
    old.worker.shared.replace();
    assert_eq!(adjusted(), None, "what it said goes as the next one starts");

    let next = Fixture::shared(Vec::new());
    let said = Adjusted { cut: 7, ..said };
    assert_eq!(
        next.publish(|| ADJUSTED.lock().unwrap().replace(said)),
        Some(None)
    );
    // Its thread gets out of the shell, lays the monitor out, and ends.
    old.refresh();
    assert_eq!(adjusted(), Some(said));
    old.worker.detach();
    assert_eq!(old.worker.shared.publish(clear_published), None);
    assert_eq!(adjusted(), Some(said));
    next.publish(|| *ADJUSTED.lock().unwrap() = None);
}

/// The next monitor's thread may have registered the window classes, or found
/// them there, before the one before it ends.
#[test]
fn a_monitor_that_ends_leaves_the_window_classes_to_the_next_one() {
    let shared = Fixture::shared(Vec::new());
    shared.state.lock().unwrap().closed = true;
    std::thread::spawn(move || run(shared, HWND::default(), true))
        .join()
        .unwrap();
    for class in [CONTROL_CLASS, WINDOW_CLASS] {
        let mut found = WNDCLASSW::default();
        unsafe { GetClassInfoW(Some(instance()), class, &mut found) }.unwrap();
    }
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
    bar.begin_adjusting();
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
