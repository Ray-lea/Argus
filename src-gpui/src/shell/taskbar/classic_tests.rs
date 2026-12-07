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

    fn button_start(&self) -> i32 {
        let strip = unsafe { GetParent(self.buttons) }.unwrap();
        rect_of(self.buttons).unwrap()[self.axis] - rect_of(strip).unwrap()[self.axis]
    }

    fn set_place(&mut self, place: TaskbarPlace) {
        self.worker.shared.state.lock().unwrap().place = place;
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

    bar.refresh();
    unsafe {
        SetWindowPos(
            bar.buttons,
            None,
            0,
            0,
            300,
            48,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
    }
    bar.worker.detach();
    assert_eq!(bar.button_length(), 300);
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
fn classic_bar_places_at_start_and_restores_on_either_axis() {
    for vertical in [false, true] {
        let mut bar = Fixture::new(vertical);
        let original_start = bar.button_start();
        bar.set_place(TaskbarPlace::Start);
        bar.refresh();
        let monitor = rect_of(bar.worker.window.unwrap()).unwrap();
        let buttons = rect_of(bar.buttons).unwrap();
        assert!(monitor[bar.axis + 2] < buttons[bar.axis]);
        assert!((1..6).contains(&bar.worker.layout.tiles.len()));
        let shifted_start = bar.button_start();
        let narrowed = bar.button_length();
        assert!(shifted_start > original_start);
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
        assert_eq!(bar.button_start(), shifted_start);
        assert_eq!(bar.button_length(), narrowed);

        // Switching live between Start and Tray keeps the original span.
        bar.set_place(TaskbarPlace::Tray);
        bar.refresh();
        let monitor = rect_of(bar.worker.window.unwrap()).unwrap();
        let buttons = rect_of(bar.buttons).unwrap();
        assert!(buttons[bar.axis + 2] < monitor[bar.axis]);
        assert_eq!(bar.button_start(), original_start);

        bar.worker.detach();
        assert_eq!(bar.button_start(), original_start);
        assert_eq!(bar.button_length(), 196);
    }
}

#[test]
fn classic_bar_start_remembers_minimum_and_restores_when_hidden() {
    let mut bar = Fixture::new(false);
    let original_start = bar.button_start();
    bar.set_place(TaskbarPlace::Start);
    unsafe { SetWindowLongPtrW(bar.buttons, GWLP_USERDATA, 160) };
    bar.refresh();
    assert!(bar.worker.window.is_none());
    assert_eq!(bar.button_start(), original_start);
    assert_eq!(bar.button_length(), 196);
    let attempts = RESIZES.get();
    for _ in 0..3 {
        bar.refresh();
    }
    assert_eq!(RESIZES.get(), attempts);
}
