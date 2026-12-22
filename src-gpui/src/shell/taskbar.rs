//! The taskbar monitor: a layered child window of a display's taskbar
//! (`Shell_TrayWnd` on the primary display, `Shell_SecondaryTrayWnd` on
//! the others) that shows short readings beside the notification area (or
//! where a taskbar without one keeps its clock), or at the start of the
//! taskbar (Windows 11 with its buttons centred). On a vertical taskbar (on
//! the left or right of its display) the readings stack down its width
//! (`taskbar_layout::lay_out_column`), above the notification area or at the
//! taskbar's top. While the display chosen is away or shows no taskbar, it
//! sits on the primary display's and looks for the one chosen every two
//! seconds. The shell moves its primary taskbar to whichever display is
//! primary, so after the displays change the monitor also looks again when
//! the display chosen became primary or stopped being primary.
//!
//! The taskbar's thread belongs to the shell. The monitor's window lives on a
//! thread of its own with a message loop of its own: a busy interface never
//! holds up the taskbar, and a shell that stops answering holds up only this
//! thread. Making a child window of the taskbar ties this thread's input to
//! the shell's; the thread unties it at once (`input`), or an elevated Argus
//! would keep the taskbar from taking input that programs without elevation
//! send it. The window is made with
//! `WS_EX_NOPARENTNOTIFY`, so that making and closing it sends nothing to the
//! shell, and what a click asks for is posted to the main window, whose
//! thread acts on it: a click shows or hides Argus, as on the tray icon; a
//! right click opens the monitor's panel beside it.
//!
//! The native Windows 11 taskbar draws its buttons in content of its own; the
//! monitor lies over its free space beside the tray, or at its start, past the
//! widgets button. Where the buttons leave less room there than the
//! readings take, only the first readings that fit show, reckoned from the
//! start button's place (`rooms`). Classic taskbars, including StartAllBack,
//! give the space before the tray to the task buttons (`MSTaskSwWClass`).
//! The monitor shortens them by its own length and gives it back when it goes.
//! The shell may lengthen them again when a window opens; the next check
//! shortens them once more. Asked for the taskbar's start, the monitor takes
//! the free space before a classic start button centred with the buttons
//! (StartAllBack), where there is one, and leaves the buttons as they are.
//!
//! A test instance never touches the shell: its monitor attaches to a
//! stand-in taskbar of its own, shown at the bottom of the z-order without
//! activation (`--test`); for displays a test names (`displays::set_test`),
//! one stand-in each, stacked in from the edge of the primary display that
//! the test puts them on (`set_test_edge`, the bottom unless it says).
mod adjust;
mod classic;
#[cfg(test)]
mod classic_tests;
mod flags;
mod input;
mod offset;
mod parts;

pub(crate) use adjust::{Adjust, Adjusted};
pub(crate) use offset::{Reach, watch as watch_reach};

use super::taskbar_draw::{
    Glow, Group, Layout, Look, PaintScratch, Painter, Reserve, Spot, block_of, lay_out_column,
    lay_out_within, span_of,
};
// The drawing has a `Target` of its own: what it draws into.
use super::tray_anchor::Edge;
use crate::settings::{TaskbarOffsets, TaskbarPlace, ValueFormat};
use argus_view_logic::reading_card::Device;
use argus_view_logic::taskbar_layout::Target;
use classic::ClassicSpace;
use flags::ShellFlags;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{HOVER_DEFAULT, WM_MOUSEHOVER, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TME_HOVER, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// What the monitor's window posts to the main window, the action in
/// `wParam` (`Action`).
pub(crate) const MESSAGE: u32 = WM_APP + 83;
/// The state changed (`Monitor::update`).
const CHANGED: u32 = WM_APP + 1;
/// The monitor goes.
const CLOSE: u32 = WM_APP + 2;
/// A test's pointer moved on the monitor or off it (`Monitor::test_hover`).
const TEST_HOVER: u32 = WM_APP + 3;
/// The interface asked something of the monitor being moved
/// (`Monitor::adjust`).
const ADJUST: u32 = WM_APP + 4;
const POWER_CHANGED: u32 = WM_APP + 5;
/// How often the taskbar's geometry and the shell's window are checked.
const CHECK: Duration = Duration::from_millis(500);
const TIMER: usize = 1;

/// What a pointer on the monitor asks of the main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Action {
    /// A click: show or hide the window.
    Toggle = 1,
    /// A right click: the monitor's panel.
    Context = 2,
    /// The pointer reached the monitor: its panel may follow.
    Warm = 3,
    /// The right button went down on the monitor.
    Press = 4,
    /// The pointer rests on a reading of the monitor or on the mark after
    /// them, or, resting there already, moved to another (`hovered`): the
    /// reading's card, or the readings with no room, may show.
    Rest = 5,
    /// The monitor went from under the pointer: what resting there opened
    /// goes at once.
    Leave = 6,
    /// The readings the monitor has no room for changed (`cut`).
    Cut = 7,
    /// Where the monitor lies changed while the settings page asks
    /// (`watch_reach`).
    Reach = 8,
    /// The monitor being moved changed, or stopped being moved
    /// (`adjusted`).
    Adjust = 9,
}

impl Action {
    pub fn from(value: usize) -> Option<Self> {
        Some(match value {
            1 => Action::Toggle,
            2 => Action::Context,
            3 => Action::Warm,
            4 => Action::Press,
            5 => Action::Rest,
            6 => Action::Leave,
            7 => Action::Cut,
            8 => Action::Reach,
            9 => Action::Adjust,
            _ => return None,
        })
    }
}

/// The monitor's window on screen, physical pixels (left, top, right,
/// bottom); none while it is not shown.
static SHOWN: Mutex<Option<[i32; 4]>> = Mutex::new(None);
/// The monitor shows readings, so sampling keeps the shown window's pace.
static LIVE: AtomicBool = AtomicBool::new(false);
/// While it shows: the display chosen for it (empty for the primary one)
/// and whether the primary display's taskbar stands in for that display's.
static ON: Mutex<Option<(String, bool)>> = Mutex::new(None);
/// The readings the monitor has no room for, by their keys (`Cell::key`),
/// while it is on a taskbar: all of them when none fits.
static CUT: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// The edge of the primary display a test's stand-in taskbars are on.
static TEST_EDGE: Mutex<Edge> = Mutex::new(Edge::Bottom);
/// How long a test's stand-in taskbars are along their edge, logical
/// pixels; none for as long as the display, at most 1280.
static TEST_LENGTH: Mutex<Option<i32>> = Mutex::new(None);

/// Puts a test's stand-in taskbars on another edge of the primary display;
/// they are made again there at the monitor's next look.
pub(crate) fn set_test_edge(edge: Edge) {
    *TEST_EDGE.lock().unwrap() = edge;
}

/// Makes a test's stand-in taskbars `length` logical pixels long, or as
/// long as they were for none, at the monitor's next look.
pub(crate) fn set_test_length(length: Option<i32>) {
    *TEST_LENGTH.lock().unwrap() = length;
}

/// The readings the monitor has no room for (`CUT`).
pub(crate) fn cut() -> Vec<String> {
    CUT.lock().unwrap().clone()
}

/// The monitor being moved along the taskbar, as last laid out; none while
/// it is not being moved.
static ADJUSTED: Mutex<Option<Adjusted>> = Mutex::new(None);

/// The monitor being moved (`ADJUSTED`).
pub(crate) fn adjusted() -> Option<Adjusted> {
    *ADJUSTED.lock().unwrap()
}

/// What the pointer rests on: a block of readings (by its first) or the
/// mark after them, and the room it takes on screen, physical pixels
/// (left, top, right, bottom).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Hovered {
    pub target: Target,
    pub rect: [i32; 4],
}

/// What the pointer last rested on, while it stays on the monitor.
static HOVERED: Mutex<Option<Hovered>> = Mutex::new(None);
/// Where the readings shown and the mark lie in the monitor's window
/// (`Layout::spots`), while it shows.
static SPOTS: Mutex<Vec<Spot>> = Mutex::new(Vec::new());

/// What lit up under the pointer as the monitor was last drawn.
static LIT: Mutex<Option<Glow>> = Mutex::new(None);

/// What the pointer rests on (`Action::Rest`), while it stays there.
pub(crate) fn hovered() -> Option<Hovered> {
    HOVERED.lock().unwrap().clone()
}

/// What lit up under the pointer as the monitor was last drawn, and where
/// in its window (`Layout::lit`): for tests.
pub(crate) fn lit() -> Option<Glow> {
    LIT.lock().unwrap().clone()
}

/// The block `target` (a reading, or the mark) is in, and the room the
/// block takes on screen, physical pixels (left, top, right, bottom), while
/// the monitor shows it: what a test's card opens beside, as the pointer
/// resting there would open it.
pub(crate) fn spot(target: &Target) -> Option<(Target, [i32; 4])> {
    let [x, y, ..] = shown_rect()?;
    let spots = SPOTS.lock().unwrap();
    let block = block_of(&spots, target)?.clone();
    let [left, top, right, bottom] = span_of(&spots, &block)?;
    Some((block, [x + left, y + top, x + right, y + bottom]))
}

/// A point of a window's client area from a pointer message's `LPARAM`.
fn point(l: LPARAM) -> [i32; 2] {
    [
        i32::from((l.0 & 0xffff) as u16 as i16),
        i32::from(((l.0 >> 16) & 0xffff) as u16 as i16),
    ]
}

pub(crate) fn shown_rect() -> Option<[i32; 4]> {
    *SHOWN.lock().unwrap()
}

pub(crate) fn live() -> bool {
    LIVE.load(Ordering::Relaxed)
}

pub(crate) fn shown_on() -> Option<(String, bool)> {
    ON.lock().unwrap().clone()
}

#[derive(Clone)]
struct State {
    place: TaskbarPlace,
    offsets: TaskbarOffsets,
    look: Look,
    /// The display chosen, by its key (`displays::Display::key`); empty
    /// for the primary display.
    display: String,
    /// The family chosen for the text (`TaskbarMonitor::font`); empty for
    /// the default.
    font: String,
    groups: Arc<Vec<Group>>,
    format: ValueFormat,
    revision: u64,
    closed: bool,
    /// The taskbar is looked for at the next refresh, rather than at most
    /// every two seconds while it is missing (`Sought::woken`).
    seek: bool,
}

struct Shared {
    state: Mutex<State>,
    /// The worker's control window, `HWND` as a number; 0 until it exists.
    control: AtomicIsize,
    done: (Mutex<bool>, Condvar),
    /// What a test's pointer is on: test instances receive no pointer of
    /// the system's (`Monitor::test_hover`).
    test_hover: Mutex<Option<Target>>,
    /// What the interface asked of the monitor being moved, in order
    /// (`Monitor::adjust`).
    adjust: Mutex<Vec<Adjust>>,
}

impl Shared {
    fn post(&self, message: u32) {
        let control = self.control.load(Ordering::Acquire);
        if control != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(control as _)), message, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// The running monitor; dropping it does not stop it, `close` does.
pub(crate) struct Monitor {
    shared: Arc<Shared>,
}

impl Monitor {
    /// Starts the monitor's thread; clicks on it are posted to `main`.
    pub fn spawn(
        main: HWND,
        place: TaskbarPlace,
        offsets: TaskbarOffsets,
        look: Look,
        display: String,
        font: String,
        test: bool,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                place,
                offsets,
                look,
                display,
                font,
                groups: Arc::default(),
                format: ValueFormat::default(),
                revision: 1,
                closed: false,
                seek: false,
            }),
            control: AtomicIsize::new(0),
            done: (Mutex::new(false), Condvar::new()),
            test_hover: Mutex::new(None),
            adjust: Mutex::new(Vec::new()),
        });
        let worker = shared.clone();
        let main = main.0 as isize;
        std::thread::Builder::new()
            .name("argus-taskbar".into())
            .spawn(move || {
                run(worker.clone(), HWND(main as _), test);
                LIVE.store(false, Ordering::Relaxed);
                *SHOWN.lock().unwrap() = None;
                *ON.lock().unwrap() = None;
                CUT.lock().unwrap().clear();
                offset::note(None);
                *ADJUSTED.lock().unwrap() = None;
                *LIT.lock().unwrap() = None;
                *worker.done.0.lock().unwrap() = true;
                worker.done.1.notify_all();
            })?;
        Ok(Self { shared })
    }

    fn update(&self, change: impl FnOnce(&mut State)) {
        {
            let mut state = self.shared.state.lock().unwrap();
            change(&mut state);
            state.revision = state.revision.wrapping_add(1);
            state.seek = true;
        }
        self.shared.post(CHANGED);
    }

    pub fn place(
        &self,
        place: TaskbarPlace,
        offsets: TaskbarOffsets,
        look: Look,
        display: String,
        font: String,
    ) {
        self.update(|state| {
            state.place = place;
            state.offsets = offsets;
            state.look = look;
            state.display = display;
            state.font = font;
        });
    }

    /// Has the monitor look at its taskbar now rather than at its next
    /// check.
    pub fn look(&self) {
        self.update(|_| {});
    }

    /// Has the monitor lay itself out again now, as it is: it works out
    /// where it lies once the settings page began to ask (`watch_reach`).
    pub fn wake(&self) {
        self.shared.post(CHANGED);
    }

    pub fn power_changed(&self) {
        self.shared.post(POWER_CHANGED);
    }

    /// Asks something of the monitor being moved along the taskbar: to
    /// begin, move or end (`Adjust`).
    pub fn adjust(&self, ask: Adjust) {
        self.shared.adjust.lock().unwrap().push(ask);
        self.shared.post(ADJUST);
    }

    /// A test's pointer on `target` of the monitor, or off it for none: it
    /// lights up as under the system's pointer, and asks for nothing (tests
    /// open the cards themselves).
    pub fn test_hover(&self, target: Option<Target>) {
        *self.shared.test_hover.lock().unwrap() = target;
        self.shared.post(TEST_HOVER);
    }

    /// New readings, as the monitor's metrics show them.
    pub fn readings(&self, mut groups: Vec<Group>, format: ValueFormat) {
        for group in &mut groups {
            for value in &mut group.history {
                *value = (value.clamp(0., 1.) * 256.).round() / 256.;
            }
            for series in &mut group.pair {
                for value in series {
                    *value = (value.clamp(0., 1.) * 256.).round() / 256.;
                }
            }
        }
        let mut state = self.shared.state.lock().unwrap();
        if *state.groups == groups && state.format == format {
            return;
        }
        state.groups = Arc::new(groups);
        state.format = format;
        state.revision = state.revision.wrapping_add(1);
        drop(state);
        self.shared.post(CHANGED);
    }

    /// Takes the monitor off the taskbar, waiting at most `wait` for it.
    pub fn close(&self, wait: Duration) {
        self.update(|state| state.closed = true);
        self.shared.post(CLOSE);
        let (lock, done) = &self.shared.done;
        let finished = lock.lock().unwrap();
        let _ = done.wait_timeout_while(finished, wait, |finished| !*finished);
    }
}

/// The taskbar the monitor sits on and what it needs to know of it.
struct Host {
    window: HWND,
    /// The stand-in of a test instance, owned by this thread.
    stand_in: bool,
    /// The display chosen when it was found, by its key.
    wanted: String,
    /// The primary display's, standing in for the one chosen.
    fallback: bool,
    /// The primary display's taskbar, with the notification area and the
    /// widgets button.
    primary: bool,
    /// The displays' changes (`displays::changes`) when it was found, or
    /// last seen to be still the display chosen's.
    changes: u64,
}

/// A taskbar found for the display chosen: its window, whether the primary
/// display's stands in for it, and whether it is the primary display's.
struct Found {
    window: HWND,
    fallback: bool,
    primary: bool,
}

#[derive(Clone, PartialEq)]
struct ShownState {
    rect: Option<[i32; 4]>,
    on: Option<(String, bool)>,
}

#[derive(Default)]
struct WidthReserve {
    format: ValueFormat,
    widths: Reserve,
}

impl WidthReserve {
    fn for_format(&mut self, format: ValueFormat) -> &mut Reserve {
        if self.format != format {
            self.widths = Reserve::default();
            self.format = format;
        }
        &mut self.widths
    }
}

struct Worker {
    shared: Arc<Shared>,
    main: HWND,
    test: bool,
    host: Option<Host>,
    /// The test stand-ins, by the key of the display each is for, the
    /// primary display's first; made again when the displays or their edge
    /// change.
    stand_ins: Vec<(String, HWND)>,
    stand_in_edge: Edge,
    /// How long the stand-ins were made, logical pixels (`TEST_LENGTH`).
    stand_in_length: Option<i32>,
    window: Option<HWND>,
    painter: Option<Painter>,
    scratch: PaintScratch,
    candidate: Vec<u8>,
    surface: LayeredSurface,
    layout: Layout,
    /// The image last given to the window, and where (host client pixels).
    image: Vec<u8>,
    placed: Option<(i32, i32, i32, i32)>,
    light: bool,
    hover: bool,
    tracking: bool,
    /// The pointer rested on the monitor since it came: a card opened, and
    /// the next reading's opens at once as the pointer moves there.
    resting: bool,
    /// The reading, or the mark, under the pointer.
    under: Option<Target>,
    classic: ClassicSpace,
    /// How wide the capsules' values have been lately.
    reserve: WidthReserve,
    /// The shell's `(centred, widgets)` taskbar settings, read again when
    /// they change.
    shell_flags: ShellFlags,
    /// The shell's parts of the Windows 11 taskbar it sits on.
    parts: parts::Reader,
    /// Where the log last said the monitor lies (`note_place`).
    noted: Option<String>,
    /// The monitor being moved along the taskbar, and the room its window
    /// covers meanwhile, with the image drawn there.
    adjusting: Option<adjust::Adjusting>,
    band: Option<adjust::Band>,
    composed: Vec<u8>,
    /// Whether the left button went down while the monitor was being moved:
    /// going up, it shows or hides no window even when the moving ended
    /// meanwhile.
    pressed_adjusting: bool,
    /// State revision and geometry of the last full layout pass.
    applied_revision: Option<u64>,
    distinct_revisions: u64,
    reserve_dirty_until: Option<Instant>,
    last_layout_at: Option<Instant>,
    last_geometry: Option<Geometry>,
    last_shown: Option<ShownState>,
    sought: Sought,
    failed: bool,
}

/// What a refresh of the monitor answers (`Worker::refresh`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Wake {
    /// The check every half second (`CHECK`).
    Timer,
    /// A change `Monitor` posted: new readings, or new settings, which ask
    /// for the taskbar to be looked for at once (`State::seek`).
    Changed,
    /// The displays, the system's settings or the shell changed: the
    /// taskbar chosen may have too.
    Shell,
}

/// When the shell's taskbar was last looked for while missing, or while
/// the primary display's stood in for the one chosen (`Worker::find_host`):
/// it is looked for again two seconds later at the soonest, however often
/// the timer or new readings refresh the monitor, and at once after new
/// settings or a change of the displays or the shell (`woken`).
#[derive(Default)]
struct Sought {
    last: Option<Instant>,
}

impl Sought {
    /// Notes what woke a refresh, before the refresh looks for the taskbar.
    fn woken(&mut self, wake: Wake, shared: &Shared) {
        // Taken whatever woke the refresh: a change asks once.
        let asked = std::mem::take(&mut shared.state.lock().unwrap().seek);
        if asked || wake == Wake::Shell {
            self.last = None;
        }
    }

    /// Whether it was looked for less than two seconds before `now`.
    fn lately(&self, now: Instant) -> bool {
        self.last
            .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(2))
    }
}

thread_local! {
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
}

fn with_worker<R>(f: impl FnOnce(&mut Worker) -> R) -> Option<R> {
    WORKER.with(|worker| worker.try_borrow_mut().ok()?.as_mut().map(f))
}

fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None) }
        .map(|module| module.into())
        .unwrap_or_default()
}

fn register(class: PCWSTR, procedure: WNDPROC, background: Option<HBRUSH>) {
    unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: procedure,
            hInstance: instance(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: background.unwrap_or_default(),
            ..Default::default()
        });
    }
}

const CONTROL_CLASS: PCWSTR = w!("ArgusTaskbarMonitorControl");
const WINDOW_CLASS: PCWSTR = w!("ArgusTaskbarMonitor");
/// The test stand-in's classes: its tray and start button go by the shell's
/// class names, local to this process, so that finding them takes the same
/// path.
const STAND_IN_CLASS: PCWSTR = w!("ArgusTestTaskbar");
const TRAY_CLASS: PCWSTR = w!("TrayNotifyWnd");
const START_CLASS: PCWSTR = w!("Start");

fn run(shared: Arc<Shared>, main: HWND, test: bool) {
    register(CONTROL_CLASS, Some(control_procedure), None);
    register(WINDOW_CLASS, Some(window_procedure), None);
    let control = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CONTROL_CLASS,
            w!("Argus"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance()),
            None,
        )
    };
    let Ok(control) = control else {
        argus_core::diagnostics::warn("taskbar monitor control window", "creation failed");
        return;
    };
    unsafe {
        // An elevated Argus still hears the shell restart: the filter drops
        // the registered message's broadcast from a process of lower
        // integrity, the shell's among them. Broadcasts of the settings and
        // display changes pass it anyway; allowed too, they come in even
        // when sent to this window alone.
        for message in [
            super::taskbar_created_message(),
            WM_SETTINGCHANGE,
            WM_DISPLAYCHANGE,
        ] {
            let _ = ChangeWindowMessageFilterEx(control, message, MSGFLT_ALLOW, None);
        }
    }
    shared.control.store(control.0 as isize, Ordering::Release);
    WORKER.with(|worker| *worker.borrow_mut() = Some(Worker::new(shared.clone(), main, test)));
    // Closed before the control window existed to hear it.
    if !shared.state.lock().unwrap().closed {
        with_worker(|worker| worker.power_changed(control));
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    let worker = WORKER.with(|worker| worker.borrow_mut().take());
    if let Some(mut worker) = worker {
        worker.detach();
        worker.drop_stand_ins();
    }
    shared.control.store(0, Ordering::Release);
    unsafe {
        let _ = KillTimer(Some(control), TIMER);
        let _ = DestroyWindow(control);
        let module = Some(instance());
        for class in [
            WINDOW_CLASS,
            CONTROL_CLASS,
            START_CLASS,
            TRAY_CLASS,
            STAND_IN_CLASS,
        ] {
            let _ = UnregisterClassW(class, module);
        }
    }
    crate::memory_pressure::decommit_unused_heaps();
}

unsafe extern "system" fn control_procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    match message {
        POWER_CHANGED => {
            with_worker(|worker| worker.power_changed(hwnd));
            LRESULT(0)
        }
        CHANGED => {
            with_worker(|worker| worker.refresh(Wake::Changed));
            LRESULT(0)
        }
        WM_TIMER => {
            with_worker(|worker| worker.refresh(Wake::Timer));
            LRESULT(0)
        }
        CLOSE => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        TEST_HOVER => {
            with_worker(Worker::test_hover);
            LRESULT(0)
        }
        ADJUST => {
            with_worker(Worker::adjust);
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            if message == WM_DISPLAYCHANGE {
                super::displays::forget();
            }
            with_worker(Worker::shell_changed);
            LRESULT(0)
        }
        _ if message != 0 && message == super::taskbar_created_message() => {
            // The shell restarted: its taskbar is a new window.
            if argus_core::standby::active().is_some() {
                with_worker(|worker| {
                    worker.detach();
                    worker.refresh(Wake::Shell);
                });
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, w, l) },
    }
}

unsafe extern "system" fn window_procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    if super::ignores_pointer(message) {
        return super::ignored_pointer(message);
    }
    match message {
        WM_NCHITTEST => LRESULT(HTCLIENT as isize),
        // A click leaves the active window active, as on the tray icon.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            with_worker(|worker| worker.pointer_moved(hwnd, point(l)));
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with_worker(|worker| worker.pointer_left());
            LRESULT(0)
        }
        WM_MOUSEHOVER => {
            with_worker(|worker| worker.rested(hwnd, point(l)));
            LRESULT(0)
        }
        // While the monitor is being moved: a resize pointer over its room.
        WM_SETCURSOR => match with_worker(|worker| worker.adjust_cursor()).flatten() {
            Some(cursor) => {
                unsafe { SetCursor(LoadCursorW(None, cursor).ok()) };
                LRESULT(1)
            }
            None => unsafe { DefWindowProcW(hwnd, message, w, l) },
        },
        // While the monitor is being moved, a press on its room takes hold
        // of it until the button goes up; capture is taken and let go
        // outside the worker, whose window hears of it at once.
        WM_LBUTTONDOWN => {
            let grabbed = with_worker(|worker| {
                worker.pressed_adjusting = worker.adjusting.is_some();
                worker.grab(hwnd, point(l))
            });
            if grabbed == Some(true) {
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            with_worker(|worker| worker.released());
            // Whatever ended meanwhile, the pointer goes free with the
            // button: held on, every later click on the taskbar would come
            // here.
            unsafe {
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            with_worker(|worker| worker.let_go());
            LRESULT(0)
        }
        // A right click opens the panel, but not while the monitor is
        // being moved (the strip over it shows then).
        WM_RBUTTONUP => {
            with_worker(|worker| {
                if worker.adjusting.is_none() {
                    worker.ask(Action::Context);
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            with_worker(|worker| {
                if worker.adjusting.is_none() {
                    worker.ask(Action::Press);
                }
            });
            LRESULT(0)
        }
        // Handled here: passed on, they would reach the taskbar and open
        // its own menu.
        WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK | WM_CONTEXTMENU => LRESULT(0),
        WM_DESTROY => {
            with_worker(|worker| {
                if worker.window == Some(hwnd) {
                    worker.window = None;
                    worker.placed = None;
                    worker.surface.release();
                    worker.image.clear();
                    worker.applied_revision = None;
                    worker.last_geometry = None;
                    worker.shown(None);
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, w, l) },
    }
}

unsafe extern "system" fn stand_in_procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => {
            let light = super::taskbar_light();
            let mut tray = [0u16; 32];
            let length = unsafe { GetClassNameW(hwnd, &mut tray) } as usize;
            let tray = String::from_utf16_lossy(&tray[..length]) == "TrayNotifyWnd";
            let color = match (light, tray) {
                (_, false) => super::taskbar_color(light),
                (true, true) => 0x00e3_e3e3,
                (false, true) => 0x0030_3030,
            };
            let mut rect = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rect);
                let brush = CreateSolidBrush(COLORREF(color));
                FillRect(HDC(w.0 as _), &rect, brush);
                let _ = DeleteObject(brush.into());
            }
            LRESULT(1)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, w, l) },
    }
}

/// The physical pixels of a window, as left, top, right, bottom.
fn rect_of(window: HWND) -> Option<[i32; 4]> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some([rect.left, rect.top, rect.right, rect.bottom])
}

/// Whether the taskbar `bar` (its rect, `rect`) reaches past its display:
/// hidden automatically, it lies off the display but for a strip at the
/// edge, where the pointer brings it back.
fn tucked_away(bar: HWND, rect: [i32; 4]) -> bool {
    let display = unsafe { MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(display, &mut info) }.as_bool() {
        return false;
    }
    let whole = info.rcMonitor;
    rect[0] < whole.left || rect[1] < whole.top || rect[2] > whole.right || rect[3] > whole.bottom
}

/// Lets the pointer through the monitor's window (`through`) while the
/// taskbar is tucked away: on the strip it leaves at the display's edge, the
/// window would take the pointer meant to bring the taskbar back. Its pixels
/// all answer the pointer, and a hit test answered `HTTRANSPARENT` passes it
/// on only to windows of the same thread; a transparent layered window lets
/// it through to the taskbar's.
fn pass_pointer(window: HWND, through: bool) {
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) };
    let transparent = WS_EX_TRANSPARENT.0 as isize;
    if (style & transparent != 0) != through {
        let style = if through {
            style | transparent
        } else {
            style & !transparent
        };
        unsafe { SetWindowLongPtrW(window, GWL_EXSTYLE, style) };
    }
}

fn alive(window: HWND) -> bool {
    unsafe { IsWindow(Some(window)) }.as_bool()
}

impl Worker {
    fn new(shared: Arc<Shared>, main: HWND, test: bool) -> Self {
        Self {
            shared,
            main,
            test,
            host: None,
            stand_ins: Vec::new(),
            stand_in_edge: Edge::Bottom,
            stand_in_length: None,
            window: None,
            painter: None,
            scratch: PaintScratch::default(),
            candidate: Vec::new(),
            surface: LayeredSurface::default(),
            layout: Layout::default(),
            image: Vec::new(),
            placed: None,
            light: super::taskbar_light(),
            hover: false,
            tracking: false,
            resting: false,
            under: None,
            classic: ClassicSpace::default(),
            reserve: WidthReserve::default(),
            shell_flags: ShellFlags::default(),
            parts: parts::Reader::default(),
            noted: None,
            adjusting: None,
            pressed_adjusting: false,
            band: None,
            composed: Vec::new(),
            applied_revision: None,
            distinct_revisions: 0,
            reserve_dirty_until: None,
            last_layout_at: None,
            last_geometry: None,
            last_shown: None,
            sought: Sought::default(),
            failed: false,
        }
    }

    /// The test stand-ins: taskbar-sized strips along the edge of the
    /// primary display a test chose (`set_test_edge`), one for each display
    /// a test names (else one for the primary display), the primary
    /// display's outermost and with a tray at its end (its right end, or its
    /// bottom on the left or right); beneath every other window and never
    /// active. When only the displays change, the primary display's stays
    /// and serves whichever display is primary now, as the shell keeps its
    /// one `Shell_TrayWnd` and moves it there; the others are made again.
    fn stand_ins(&mut self) -> &[(String, HWND)] {
        let edge = *TEST_EDGE.lock().unwrap();
        let length = *TEST_LENGTH.lock().unwrap();
        let displays = if super::displays::testing() {
            super::displays::displays()
        } else {
            super::displays::displays()
                .into_iter()
                .filter(|display| display.primary)
                .take(1)
                .collect()
        };
        let keys = displays
            .iter()
            .map(|display| display.key.clone())
            .collect::<Vec<_>>();
        let current = self.stand_ins.len() == keys.len().max(1)
            && self.stand_in_edge == edge
            && self.stand_in_length == length
            && self.stand_ins.iter().all(|(_, window)| alive(*window))
            && self
                .stand_ins
                .iter()
                .zip(&keys)
                .all(|((made, _), key)| made == key);
        if current {
            return &self.stand_ins;
        }
        let kept = if self.stand_in_edge == edge
            && self.stand_in_length == length
            && !self.stand_ins.is_empty()
        {
            let (_, window) = self.stand_ins.remove(0);
            alive(window).then_some(window)
        } else {
            None
        };
        self.drop_stand_ins();
        register(STAND_IN_CLASS, Some(stand_in_procedure), None);
        register(TRAY_CLASS, Some(stand_in_procedure), None);
        register(START_CLASS, Some(stand_in_procedure), None);
        let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
        let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96) as f32 / 96.;
        let px = |logical: f32| (logical * scale).round() as i32;
        let whole = info.rcMonitor;
        let vertical = matches!(edge, Edge::Left | Edge::Right);
        let along = |display: i32, most: f32| {
            length.map_or(display.min(px(most)), |length| px(length as f32))
        };
        let (width, height) = if vertical {
            (px(48.), along(whole.bottom - whole.top, 900.))
        } else {
            (along(whole.right - whole.left, 1280.), px(48.))
        };
        // The tray: at the right end of a horizontal stand-in, at the bottom
        // of a vertical one. A vertical one also has the shell's hidden
        // `Start` window, where centred buttons would start: room for a
        // few readings above them, for one above the tray.
        let tray = if vertical {
            [0, height - px(300.), width, px(300.)]
        } else {
            [width - px(280.), 0, px(280.), height]
        };
        let start = [0, height / 2 - px(90.), width, px(33.)];
        self.stand_in_edge = edge;
        self.stand_in_length = length;
        let keys = if keys.is_empty() {
            vec![String::new()]
        } else {
            keys
        };
        for (index, key) in keys.into_iter().enumerate() {
            if index == 0
                && let Some(window) = kept
            {
                self.stand_ins.push((key, window));
                continue;
            }
            let step = index as i32;
            let (x, y) = match edge {
                Edge::Bottom => (whole.left, whole.bottom - height * (step + 1)),
                Edge::Top => (whole.left, whole.top + height * step),
                Edge::Left => (whole.left + width * step, whole.top),
                Edge::Right => (whole.right - width * (step + 1), whole.top),
            };
            // "Argus taskbar stand-in" for the primary display, then
            // "… stand-in 2", "… stand-in 3", for captures to tell apart.
            let title = if index == 0 {
                "Argus taskbar stand-in".to_owned()
            } else {
                format!("Argus taskbar stand-in {}", index + 1)
            };
            let title = windows::core::HSTRING::from(title);
            unsafe {
                let Ok(window) = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    STAND_IN_CLASS,
                    &title,
                    WS_POPUP | WS_CLIPCHILDREN,
                    x,
                    y,
                    width,
                    height,
                    None,
                    None,
                    Some(instance()),
                    None,
                ) else {
                    continue;
                };
                // Only the primary display's taskbar has the tray.
                if index == 0 {
                    let _ = CreateWindowExW(
                        WS_EX_NOPARENTNOTIFY,
                        TRAY_CLASS,
                        PCWSTR::null(),
                        WS_CHILD | WS_VISIBLE,
                        tray[0],
                        tray[1],
                        tray[2],
                        tray[3],
                        Some(window),
                        None,
                        Some(instance()),
                        None,
                    );
                }
                if vertical {
                    let _ = CreateWindowExW(
                        WS_EX_NOPARENTNOTIFY,
                        START_CLASS,
                        PCWSTR::null(),
                        WS_CHILD,
                        start[0],
                        start[1],
                        start[2],
                        start[3],
                        Some(window),
                        None,
                        Some(instance()),
                        None,
                    );
                }
                let _ = SetWindowPos(
                    window,
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
                self.stand_ins.push((key, window));
            }
        }
        &self.stand_ins
    }

    fn drop_stand_ins(&mut self) {
        for (_, window) in self.stand_ins.drain(..) {
            unsafe {
                let _ = DestroyWindow(window);
            }
        }
    }

    /// The stand-in for the display `wanted` names, or the primary
    /// display's.
    fn stand_in_for(&mut self, wanted: &str) -> Option<Found> {
        let stand_ins = self.stand_ins();
        let primary = stand_ins.first()?.1;
        Some(
            match stand_ins
                .iter()
                .position(|(key, _)| !wanted.is_empty() && key == wanted)
            {
                Some(index) => Found {
                    window: stand_ins[index].1,
                    fallback: false,
                    primary: index == 0,
                },
                None => Found {
                    window: primary,
                    fallback: !wanted.is_empty(),
                    primary: true,
                },
            },
        )
    }

    /// The taskbar to attach to for the display `wanted` names: looked for
    /// again while it is missing, or while the primary display's stands in
    /// for it (at most every two seconds), and after the displays changed
    /// once it is no longer that display's (`still_serves`). A taskbar
    /// other than the one the monitor sits on takes it over.
    fn find_host(&mut self, wanted: &str) -> Option<HWND> {
        // A display a test took away takes its stand-in along, as the shell
        // closes a display's taskbar.
        if self.test {
            self.stand_ins();
        }
        // Read before the displays are: a change after it has the next call
        // look again.
        let changes = super::displays::changes();
        let current = self
            .host
            .as_mut()
            .filter(|host| alive(host.window) && host.wanted == wanted)
            .map(|host| {
                // After the displays changed, a taskbar found for the display
                // chosen is kept only while it is still that display's.
                let settled = host.changes == changes
                    || (!host.fallback && still_serves(host.primary, wanted));
                if settled {
                    host.changes = changes;
                }
                (host.window, host.fallback, settled)
            });
        let now = Instant::now();
        let lately = self.sought.lately(now);
        match current {
            Some((window, false, true)) => return Some(window),
            Some((window, true, true)) if lately => return Some(window),
            None if lately && !self.test => return None,
            _ => {}
        }
        self.sought.last = Some(now);
        let found = if self.test {
            self.stand_in_for(wanted)
        } else {
            shell_taskbar(wanted)
        };
        let Some(found) = found else {
            if self.host.take().is_some() {
                self.detach();
            }
            return None;
        };
        if self.host.as_ref().map(|host| host.window) != Some(found.window) {
            // The monitor's window is a child of the taskbar it was made on.
            self.detach();
        }
        self.host = Some(Host {
            window: found.window,
            stand_in: self.test,
            wanted: wanted.to_owned(),
            fallback: found.fallback,
            primary: found.primary,
            changes,
        });
        Some(found.window)
    }

    /// Makes the monitor's window on `host`.
    fn attach(&mut self, host: HWND) -> Option<HWND> {
        if let Some(window) = self.window.filter(|window| alive(*window)) {
            return Some(window);
        }
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOPARENTNOTIFY,
                WINDOW_CLASS,
                w!("Argus"),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                Some(host),
                None,
                Some(instance()),
                None,
            )
        };
        match window {
            Ok(window) => {
                input::untie(host);
                self.window = Some(window);
                self.placed = None;
                self.image.clear();
                self.failed = false;
                log::info!(target: "argus_taskbar", "taskbar monitor attached");
                Some(window)
            }
            Err(error) => {
                if !std::mem::replace(&mut self.failed, true) {
                    argus_core::diagnostics::warn(
                        "taskbar monitor window",
                        format!("code={:#x}", error.code().0),
                    );
                }
                None
            }
        }
    }

    /// Takes the monitor's window off the taskbar and gives the task buttons
    /// back their width.
    fn detach(&mut self) {
        self.hide();
        self.parts.rest();
        self.classic = ClassicSpace::default();
        self.painter = None;
        self.noted = None;
        self.set_cut(&[]);
    }

    /// The readings the monitor has no room for changed: the interface
    /// lists them anew.
    fn set_cut(&self, cut: &[String]) {
        let mut held = CUT.lock().unwrap();
        if held.as_slice() == cut {
            return;
        }
        *held = cut.to_vec();
        drop(held);
        self.ask(Action::Cut);
    }

    /// Hide the monitor while the current taskbar has no room. Its painter
    /// still measures the next layout when the readings or available space change.
    fn hide(&mut self) {
        self.classic.restore();
        if let Some(window) = self.window.take() {
            unsafe {
                let _ = DestroyWindow(window);
            }
        }
        self.surface.release();
        self.scratch.clear();
        self.candidate = Vec::new();
        self.image = Vec::new();
        self.placed = None;
        self.applied_revision = None;
        self.distinct_revisions = 0;
        self.reserve_dirty_until = None;
        self.last_layout_at = None;
        self.last_geometry = None;
        self.hover = false;
        self.tracking = false;
        self.resting = false;
        self.under = None;
        *HOVERED.lock().unwrap() = None;
        *LIT.lock().unwrap() = None;
        SPOTS.lock().unwrap().clear();
        // Gone from the taskbar, it stops being moved.
        self.pressed_adjusting = false;
        self.band = None;
        self.composed = Vec::new();
        if self.adjusting.take().is_some() {
            log::info!(target: "argus_taskbar", "taskbar monitor adjusting ended; hidden");
            self.note_adjusted(None);
        }
        self.shown(None);
    }

    /// Where the readings lie on screen while the monitor's window shows:
    /// the window, or the part of it they take while the monitor is being
    /// moved and the window covers its room.
    fn readings_rect(&self, window: HWND) -> Option<[i32; 4]> {
        let rect = rect_of(window)?;
        let Some(band) = self.band else {
            return Some(rect);
        };
        let [x, y] = [rect[0] + band.inner[0], rect[1] + band.inner[1]];
        Some([x, y, x + self.layout.width, y + self.layout.height])
    }

    fn shown(&mut self, rect: Option<[i32; 4]>) {
        let on = rect.and_then(|_| {
            let host = self.host.as_ref()?;
            Some((host.wanted.clone(), host.fallback))
        });
        let next = ShownState { rect, on };
        if self.last_shown.as_ref() == Some(&next) {
            return;
        }
        *SHOWN.lock().unwrap() = next.rect;
        *ON.lock().unwrap() = next.on.clone();
        let previous = self.last_shown.replace(next);
        if rect.is_none() && previous.is_some_and(|state| state.rect.is_some()) {
            // The pointer can have crossed to the card before its source disappeared.
            self.ask(Action::Leave);
        }
        let before = LIVE.swap(rect.is_some(), Ordering::Relaxed);
        // On the taskbar while the window is away: a fresh sample at the
        // faster pace.
        if rect.is_some()
            && !before
            && let Some(app) = super::RUNTIME.host.get()
        {
            app.app().sampler.send(crate::sampler::Control::Refresh);
        }
    }

    fn shell_flags(&mut self) -> (bool, bool) {
        self.shell_flags.get()
    }

    /// The layout of the taskbar `host`, with the shell's parts of a
    /// Windows 11 taskbar as last read (`parts`), which goes on reading
    /// them while the monitor sits there.
    fn geometry(
        &mut self,
        host: HWND,
        bar: [i32; 4],
        scale: f32,
        stand_in: bool,
        primary: bool,
    ) -> Geometry {
        let flags = self.shell_flags();
        let mut geometry = Geometry::read(host, bar, scale, stand_in, primary, flags);
        let content = geometry
            .content
            .filter(|_| geometry.windows11 && geometry.classic_buttons.is_none());
        let control = HWND(self.shared.control.load(Ordering::Acquire) as _);
        let centred = geometry.centred.then_some(geometry.bar);
        geometry.parts = self.parts.watch(content, centred, control, CHANGED);
        geometry
    }

    /// Logs where the monitor lies on what kind of taskbar, when that
    /// changed (`side`: the room's end it lies at, or none without room),
    /// so that a report of a misplaced monitor says which layout it took.
    fn note_place(
        &mut self,
        host: HWND,
        geometry: &Geometry,
        place: TaskbarPlace,
        side: Option<bool>,
    ) {
        let taskbar = match (geometry.classic_buttons.is_some(), geometry.windows11) {
            (true, _) => "classic",
            (false, true) => "windows11",
            (false, false) => "unrecognised",
        };
        // Windows 11 without its taskbar's content window known: the
        // taskbar's windows, so that a report names the window to look for.
        let content = if geometry.content_missing {
            format!("; content=none; children={}", child_classes(host))
        } else {
            String::new()
        };
        let asked = match place {
            TaskbarPlace::Tray => "tray",
            TaskbarPlace::Start => "start",
            TaskbarPlace::StartButton => "startButton",
        };
        let room = side.is_some();
        let side = match side {
            Some(true) => "tray",
            Some(false) => "start",
            None => "none (no room)",
        };
        // Which of the shell's parts UI Automation found (`parts`), not where.
        let read = geometry.parts.map_or_else(
            || "none".to_owned(),
            |parts| {
                let found = [
                    ("start", parts.start.is_some()),
                    ("buttons", parts.buttons.is_some()),
                    ("widgets", parts.widgets.is_some()),
                    ("tray", parts.tray.is_some()),
                ];
                let found: Vec<_> = found
                    .iter()
                    .filter(|(_, is)| *is)
                    .map(|(name, _)| *name)
                    .collect();
                if found.is_empty() {
                    "nothing".to_owned()
                } else {
                    found.join("+")
                }
            },
        );
        let vertical = geometry.vertical();
        let axis = usize::from(vertical);
        let edges = geometry.tray_edges(axis);
        let tray_from = match edges {
            (Some(window), Some(uia)) => {
                note_tray_edge(window, uia, geometry.bar[axis + 2]);
                "; tray_from=both"
            }
            (Some(_), None) => "; tray_from=window",
            (None, Some(_)) => "; tray_from=uia",
            (None, None) => "",
        };
        // Without room, where what bounds the rooms lies along the taskbar
        // (from its start, of its length), and the rooms that left.
        let bounds = if room {
            String::new()
        } else {
            let from = geometry.bar[axis];
            let span = |rect: Option<[i32; 4]>| {
                rect.map_or_else(
                    || "-".to_owned(),
                    |rect| format!("{}..{}", rect[axis] - from, rect[axis + 2] - from),
                )
            };
            let parts = geometry.parts.unwrap_or_default();
            let spans: Vec<_> = rooms(geometry, place)
                .iter()
                .map(|room| format!("{}..{}", room.start, room.end))
                .collect();
            format!(
                "; length={}; start_window={}; start_read={}; kept_read={}; buttons_read={}; \
                 tray_at={}; rooms={}",
                geometry.bar[axis + 2] - from,
                span(geometry.start),
                span(parts.start),
                span(parts.kept),
                span(parts.buttons),
                edges
                    .0
                    .into_iter()
                    .chain(edges.1)
                    .min()
                    .map_or_else(|| "-".to_owned(), |at| (at - from).to_string()),
                if spans.is_empty() {
                    "-".to_owned()
                } else {
                    spans.join(",")
                },
            )
        };
        let noted = format!(
            "taskbar={taskbar}{content}; vertical={}; centred={}; widgets={}; start_button={}; \
             tray={}{tray_from}; clock={}; feeds={}; read={read}; place={asked}; \
             placed={side}{bounds}",
            vertical,
            geometry.centred,
            geometry.widgets,
            geometry.start.is_some(),
            geometry.tray.is_some(),
            geometry.clock.is_some(),
            geometry.feeds.is_some(),
        );
        if self.noted.as_deref() != Some(noted.as_str()) {
            log::info!(target: "argus_taskbar", "taskbar monitor layout: {noted}");
            self.noted = Some(noted);
        }
    }

    fn power_changed(&mut self, control: HWND) {
        if argus_core::standby::active().is_none() {
            unsafe {
                let _ = KillTimer(Some(control), TIMER);
            }
            self.parts.rest();
        } else {
            unsafe {
                SetTimer(Some(control), TIMER, CHECK.as_millis() as u32, None);
            }
            self.shell_changed();
        }
    }

    fn shell_changed(&mut self) {
        if argus_core::standby::active().is_none() {
            return;
        }
        self.shell_flags.forget();
        self.parts.refresh();
        self.classic.settings_changed();
        self.applied_revision = None;
        self.last_geometry = None;
        self.light = super::taskbar_light();
        self.image.clear();
        // A display came or went: the taskbar chosen may have too.
        self.refresh(Wake::Shell);
    }

    /// Lays the monitor out, places it and draws it as the state, the
    /// taskbar and the pointer now are.
    fn refresh(&mut self, wake: Wake) {
        if argus_core::standby::active().is_none() {
            return;
        }
        let now = Instant::now();
        let locale_tag = argus_core::i18n::locale().tag();
        self.sought.woken(wake, &self.shared);
        if wake == Wake::Timer {
            let state_guard = self.shared.state.lock().unwrap();
            if state_guard.closed {
                return;
            }
            let same_revision = self.applied_revision == Some(state_guard.revision)
                && !state_guard.groups.is_empty();
            drop(state_guard);
            if same_revision && self.test {
                self.stand_ins();
            }
            if same_revision
                && let Some(window) = self.window.filter(|window| alive(*window))
                && let Some((host_hwnd, stand_in, primary)) = self
                    .host
                    .as_ref()
                    .filter(|host| !host.fallback && alive(host.window))
                    .map(|host| (host.window, host.stand_in, host.primary))
                && let Some(bar) = rect_of(host_hwnd)
            {
                let scale = unsafe { GetDpiForWindow(host_hwnd) }.max(96) as f32 / 96.;
                let geometry = self.geometry(host_hwnd, bar, scale, stand_in, primary);
                let reserve_settled = match self.reserve_dirty_until {
                    None => true,
                    Some(until) => {
                        now < until
                            && self.last_layout_at.is_some_and(|at| {
                                now.saturating_duration_since(at) < Duration::from_secs(2)
                            })
                    }
                };
                if geometry.windows11
                    && reserve_settled
                    && self.last_geometry == Some(geometry)
                    && self
                        .painter
                        .as_ref()
                        .is_some_and(|painter| painter.locale_tag == locale_tag)
                    && !self.image.is_empty()
                {
                    let on_top = unsafe { GetWindow(host_hwnd, GW_CHILD) }.ok() == Some(window);
                    if !on_top && let Some((x, y, width, height)) = self.placed {
                        unsafe {
                            let _ = SetWindowPos(
                                window,
                                Some(HWND_TOP),
                                x,
                                y,
                                width,
                                height,
                                SWP_NOACTIVATE | SWP_SHOWWINDOW,
                            );
                        }
                    }
                    self.shown(self.readings_rect(window));
                    return;
                }
                if self.reserve_dirty_until.is_some_and(|until| now >= until) {
                    self.reserve_dirty_until = None;
                    self.distinct_revisions = 1;
                }
            }
        }
        let state = self.shared.state.lock().unwrap().clone();
        if state.closed {
            return;
        }
        let Some(host) = self.find_host(&state.display) else {
            self.detach();
            return;
        };
        self.refresh_on(host, &state, now, locale_tag);
    }

    fn refresh_on(&mut self, host: HWND, state: &State, now: Instant, locale_tag: &str) {
        let Some(bar) = rect_of(host) else {
            return;
        };
        let (width, height) = (bar[2] - bar[0], bar[3] - bar[1]);
        if state.groups.is_empty() || width <= 0 || height <= 0 {
            self.detach();
            return;
        }
        // Down a vertical taskbar, the readings stack across its width.
        let vertical = height > width;
        let scale = unsafe { GetDpiForWindow(host) }.max(96) as f32 / 96.;
        let across = if vertical { width } else { height };
        let font = super::taskbar_draw::font_size(
            super::taskbar_draw::size_scale(across, scale) * state.look.size.factor(),
        );
        let font_weight = state.look.font_weight;
        let face_changed = self.painter.as_ref().is_none_or(|painter| {
            painter.chosen != state.font || painter.font_weight != font_weight
        });
        if face_changed
            || self
                .painter
                .as_ref()
                .is_some_and(|painter| painter.font != font || painter.locale_tag != locale_tag)
        {
            if face_changed {
                self.reserve = Default::default();
            }
            self.painter = Painter::new(font, &state.font, font_weight);
            self.image.clear();
            self.distinct_revisions = 0;
            self.reserve_dirty_until = None;
        }
        let stand_in = self.host.as_ref().is_some_and(|host| host.stand_in);
        let primary = self.host.as_ref().is_none_or(|host| host.primary);
        let geometry = self.geometry(host, bar, scale, stand_in, primary);
        let Some(painter) = &self.painter else {
            return;
        };
        // The first room along the taskbar that holds a reading, with the
        // readings that fit it.
        let mut lay = |groups: &[Group], length| {
            if length <= 0 {
                return None;
            }
            let reserve = Some((self.reserve.for_format(state.format), now));
            let look = state.look;
            let layout = if vertical {
                lay_out_column(groups, width, scale, look, painter, reserve, length)
            } else {
                lay_out_within(groups, height, scale, look, painter, reserve, length)
            };
            (layout.width > 0 && layout.height > 0).then_some(layout)
        };
        let mut fit = |length| lay(&state.groups, length);
        let along = |layout: &Layout| {
            if vertical {
                layout.height
            } else {
                layout.width
            }
        };
        let pixels = |offset: u16| (f32::from(offset) * scale).round() as i32;
        // Being moved, the monitor lies at the offset it was moved to, on
        // the side it lay on as it began.
        let adjusting = self.adjusting.as_ref().map(|adjusting| adjusting.side);
        let offsets = match (adjusting, &self.adjusting) {
            (Some(Some(side)), Some(moved)) => state.offsets.with(side, moved.offset),
            _ => state.offsets,
        };
        let found = rooms(&geometry, state.place).into_iter().find_map(|room| {
            let offset = pixels(offsets.of(room.side));
            if room.narrows
                && let Some(buttons) = geometry.classic_buttons
            {
                let placed = self
                    .classic
                    .place(buttons, &geometry, room, offset, &mut fit)?;
                return Some((placed, room));
            }
            let length = room.end - room.start;
            let (layout, offset) = offset::reach(length, offset, &mut fit, offset::counted)?;
            // Free space: the classic buttons, narrowed for another room
            // before, get their length back.
            self.classic.clear();
            let at = room.at(along(&layout), offset);
            Some((
                offset::Placed {
                    layout,
                    at,
                    length,
                    offset,
                },
                room,
            ))
        });
        // How far the monitor may go, while the settings page asks or while
        // it is being moved: the length of all the readings, laid out again
        // only where some are cut and the offset may be why, and the
        // farthest the first reading and the mark still fit, found as an
        // offset past the room is.
        let page = offset::watched(now);
        let reach = found
            .as_ref()
            .filter(|_| page || adjusting.is_some())
            .map(|(placed, room)| {
                let cut = !placed.layout.cut.is_empty();
                let whole = match (cut, placed.offset > 0) {
                    (false, _) => Some(along(&placed.layout)),
                    (true, false) => None,
                    (true, true) => lay(&state.groups, i32::MAX).map(|layout| along(&layout)),
                };
                let fit = |length| lay(&state.groups, length);
                let most = offset::reach(placed.length, i32::MAX, fit, offset::counted)
                    .map_or(0, |(_, most)| most);
                let side = room.side;
                let lengths = offset::Lengths { whole, most };
                let asked = offsets.of(side);
                offset::Reach::of(side, vertical, placed, lengths, asked, scale)
            });
        let noted = reach.filter(|_| page);
        if (noted.is_some() || found.is_none()) && offset::note(noted) {
            self.ask(Action::Reach);
        }
        let Some((
            offset::Placed {
                layout,
                at,
                length,
                offset: lies,
            },
            Room { at_end, .. },
        )) = found
        else {
            // No room for a reading: every one is cut.
            let all = state
                .groups
                .iter()
                .filter_map(|group| group.cells.first())
                .map(|cell| cell.key.clone())
                .collect::<Vec<_>>();
            self.set_cut(&all);
            self.hide();
            self.note_place(host, &geometry, state.place, None);
            return;
        };
        self.note_place(host, &geometry, state.place, Some(at_end));
        self.set_cut(&layout.cut);
        let Some(window) = self.attach(host) else {
            self.classic.restore();
            return;
        };
        if self.applied_revision != Some(state.revision) {
            self.applied_revision = Some(state.revision);
            self.distinct_revisions = self.distinct_revisions.saturating_add(1);
            if self.distinct_revisions >= 2 {
                self.reserve_dirty_until = Some(now + Duration::from_secs(61));
            }
        }
        self.last_layout_at = Some(now);
        self.last_geometry = Some(geometry);
        // Being moved: where it may go now, told to the interface, and the
        // room its window covers.
        let extent = along(&layout);
        let band = match (&mut self.adjusting, reach) {
            (Some(adjusting), Some(reach)) => {
                adjusting.side = Some(reach.side);
                adjusting.offset = reach.offset;
                adjusting.reach = Some(reach);
                let (start, long) = adjust::band(at, length, lies, at_end, extent);
                Some(if vertical {
                    adjust::Band {
                        size: [layout.width, long],
                        inner: [0, at - start],
                    }
                } else {
                    adjust::Band {
                        size: [long, layout.height],
                        inner: [at - start, 0],
                    }
                })
            }
            _ => None,
        };
        if let Some(adjusting) = &self.adjusting
            && let Some(reach) = adjusting.reach
        {
            self.note_adjusted(Some(Adjusted {
                reach,
                cut: layout.cut.len(),
                moved: adjusting.moved,
                held: adjusting.grab.is_some(),
                taskbar: self.taskbar_root(),
            }));
        }
        let (x, y, width, height) = match band {
            Some(band) if vertical => (0, at - band.inner[1], band.size[0], band.size[1]),
            Some(band) => (at - band.inner[0], 0, band.size[0], band.size[1]),
            None if vertical => (0, at, layout.width, layout.height),
            None => (at, 0, layout.width, layout.height),
        };
        let placed = (x, y, width, height);
        let on_top = unsafe { GetWindow(host, GW_CHILD) }.ok() == Some(window);
        let moved = self.band != band;
        self.band = band;
        let changed = layout != self.layout || self.image.is_empty() || moved;
        if changed {
            self.layout = layout;
            *SPOTS.lock().unwrap() = self.layout.spots.clone();
        }
        let mut drawn = false;
        if self.placed != Some(placed) || !on_top {
            // The room coming or going moves the window and changes its
            // image at once, in one update: moved first, the window would
            // show its old image where it went for a moment. A child
            // window's place is in its taskbar's pixels, as for
            // `SetWindowPos`.
            let carried = moved && self.draw_at(window, scale, Some(POINT { x, y }));
            drawn = carried;
            let flags = if carried {
                SWP_NOMOVE | SWP_NOSIZE
            } else {
                SET_WINDOW_POS_FLAGS(0)
            };
            unsafe {
                let _ = SetWindowPos(
                    window,
                    Some(HWND_TOP),
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | flags,
                );
            }
            self.placed = Some(placed);
        }
        pass_pointer(window, tucked_away(host, bar));
        if changed && !drawn {
            self.draw(window, scale);
        }
        self.shown(self.readings_rect(window));
    }

    /// Draws the layout into the window, unless it shows that already.
    fn draw(&mut self, window: HWND, scale: f32) {
        self.draw_at(window, scale, None);
    }

    /// Draws the layout into the window, moving the window to `at` (its
    /// taskbar's pixels) with the same update; whether it did, which it does
    /// not when it shows that already.
    fn draw_at(&mut self, window: HWND, scale: f32, at: Option<POINT>) -> bool {
        let lit = self.lit();
        *LIT.lock().unwrap() = lit.clone();
        let Some(painter) = &self.painter else {
            return false;
        };
        if !painter.paint_into(
            &self.layout,
            self.light,
            lit.as_ref(),
            scale,
            &mut self.scratch,
            &mut self.candidate,
        ) {
            return false;
        }
        // Being moved: drawn in the room its window covers.
        let size = [self.layout.width, self.layout.height];
        let size = match self.band {
            Some(band) => {
                let vertical = self.layout.vertical;
                let (monitor, light) = (&self.candidate, self.light);
                adjust::compose(
                    &mut self.composed,
                    band,
                    vertical,
                    monitor,
                    size,
                    light,
                    scale,
                );
                std::mem::swap(&mut self.candidate, &mut self.composed);
                band.size
            }
            None => size,
        };
        if self.candidate == self.image {
            return false;
        }
        if self
            .surface
            .present(window, &self.candidate, size[0], size[1], at)
        {
            std::mem::swap(&mut self.image, &mut self.candidate);
            true
        } else {
            if !std::mem::replace(&mut self.failed, true) {
                argus_core::diagnostics::warn("taskbar monitor drawing", "layered update failed");
            }
            false
        }
    }

    fn redraw(&mut self) {
        if let Some(window) = self.window {
            let scale = self.scale();
            self.draw(window, scale);
        }
    }

    /// The scale of the taskbar the monitor sits on.
    fn scale(&self) -> f32 {
        self.host
            .as_ref()
            .map_or(96, |host| unsafe { GetDpiForWindow(host.window) })
            .max(96) as f32
            / 96.
    }

    /// What lights up under the pointer: the block of readings it is on
    /// (a device's, all of them at once) when that has a card (a battery's
    /// charge and the time since Windows started have none), or the mark
    /// counting the readings cut.
    fn lit(&self) -> Option<Glow> {
        if !self.hover {
            return None;
        }
        let target = self.under.as_ref()?;
        if let Target::Reading(key) = target
            && Device::of_reading(key).is_none()
        {
            return None;
        }
        self.layout.lit(target)
    }

    /// The pointer moved over the monitor, to `at` in its window: what it
    /// is on lights up (`lit`) until it moves off that or leaves, the
    /// panel's window is made ahead of a right click, and once the pointer
    /// rests there for the system's hover time the card of what it rests on
    /// may show (`rested`). After that, moving to another block of readings
    /// shows that one's card at once; moving among the readings of one
    /// block (`Layout::at`) changes nothing.
    fn pointer_moved(&mut self, window: HWND, at: [i32; 2]) {
        // Being moved, it lights nothing up and opens nothing; held, it
        // follows the pointer.
        if self.adjusting.is_some() {
            self.drag(window, at);
            return;
        }
        let under = self.layout.at(at[0], at[1]).cloned();
        if under != self.under {
            self.under = under;
            if self.resting {
                self.note_hovered(window);
                self.ask(Action::Rest);
            }
            if self.tracking {
                self.redraw();
            }
        }
        if self.tracking {
            return;
        }
        unsafe {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_HOVER,
                hwndTrack: window,
                dwHoverTime: HOVER_DEFAULT,
            };
            self.tracking = TrackMouseEvent(&mut track).is_ok();
        }
        self.hover = true;
        self.redraw();
        self.ask(Action::Warm);
    }

    /// The pointer rested at `at` for the system's hover time.
    fn rested(&mut self, window: HWND, at: [i32; 2]) {
        if self.adjusting.is_some() {
            return;
        }
        self.under = self.layout.at(at[0], at[1]).cloned();
        self.resting = true;
        self.note_hovered(window);
        self.ask(Action::Rest);
    }

    /// Notes what the pointer is on, and where on screen (`hovered`).
    fn note_hovered(&self, window: HWND) {
        let origin = rect_of(window).map_or([0, 0], |rect| [rect[0], rect[1]]);
        let hovered = self.under.as_ref().and_then(|target| {
            let [left, top, right, bottom] = self.layout.span(target)?;
            Some(Hovered {
                target: target.clone(),
                rect: [
                    origin[0] + left,
                    origin[1] + top,
                    origin[0] + right,
                    origin[1] + bottom,
                ],
            })
        });
        *HOVERED.lock().unwrap() = hovered;
    }

    /// The pointer left the monitor. A card it opened stays while the
    /// pointer goes over to it, and watches the pointer itself
    /// (`Desktop::watch_monitor_card`).
    fn pointer_left(&mut self) {
        self.tracking = false;
        self.hover = false;
        self.resting = false;
        self.under = None;
        *HOVERED.lock().unwrap() = None;
        self.redraw();
    }

    /// A test's pointer moved onto what it names, or off the monitor
    /// (`Monitor::test_hover`): the block of what it is on lights up, as
    /// under the system's pointer.
    fn test_hover(&mut self) {
        if !self.test {
            return;
        }
        let target = self.shared.test_hover.lock().unwrap().clone();
        self.hover = target.is_some();
        self.under = target.map(|target| self.layout.block(&target).cloned().unwrap_or(target));
        self.redraw();
    }

    /// What the interface asked of the monitor being moved
    /// (`Monitor::adjust`): it begins, moves or ends, and is laid out again
    /// at once.
    fn adjust(&mut self) {
        let asks = std::mem::take(&mut *self.shared.adjust.lock().unwrap());
        for ask in asks {
            match ask {
                Adjust::Start => {
                    if self.adjusting.is_none() {
                        log::info!(target: "argus_taskbar", "taskbar monitor adjusting began");
                        self.adjusting = Some(adjust::Adjusting::default());
                        self.hover = false;
                        self.resting = false;
                        self.under = None;
                        *HOVERED.lock().unwrap() = None;
                    }
                }
                Adjust::End { keep } => self.end_adjusting(keep),
                Adjust::To(offset) => self.move_to(|_, reach| offset.min(reach.most)),
                Adjust::By(by) => self.move_to(|offset, reach| adjust::nudged(offset, by, reach)),
                Adjust::TestDrag(moved) if self.test => {
                    let scale = self.scale();
                    let moved = (moved as f32 * scale).round() as i32;
                    self.move_to(|offset, reach| adjust::dragged(offset, moved, scale, reach));
                }
                Adjust::TestDrag(_) => {}
            }
        }
        self.applied_revision = None;
        self.refresh(Wake::Changed);
    }

    /// Moves the monitor being moved to the offset `to` gives for where it
    /// lies and how far it may go, once it was laid out so.
    fn move_to(&mut self, to: impl FnOnce(u16, &Reach) -> u16) {
        let Some(adjusting) = &mut self.adjusting else {
            return;
        };
        let Some(reach) = adjusting.reach else {
            return;
        };
        let offset = to(adjusting.offset, &reach);
        if offset != adjusting.offset {
            adjusting.offset = offset;
            adjusting.moved = true;
        }
    }

    /// The monitor stops being moved: kept, it stays at the offset it was
    /// moved to until the settings bring that offset (the interface saves
    /// it), rather than going back for a moment.
    fn end_adjusting(&mut self, keep: bool) {
        let Some(adjusting) = self.adjusting.take() else {
            return;
        };
        log::info!(
            target: "argus_taskbar",
            "taskbar monitor adjusting ended; keep={keep}; moved={}",
            adjusting.moved
        );
        if keep
            && adjusting.moved
            && let Some(side) = adjusting.side
        {
            let mut state = self.shared.state.lock().unwrap();
            state.offsets = state.offsets.with(side, adjusting.offset);
        }
        // The band stays until the next layout, which sees it go and draws
        // the readings alone in its place.
        self.composed = Vec::new();
        self.release_pointer();
        self.note_adjusted(None);
    }

    /// The left button went up over the monitor's window, or anywhere while
    /// the monitor held the pointer: a click shows or hides the window,
    /// unless it began while the monitor was being moved; the monitor being
    /// moved is let go.
    fn released(&mut self) {
        let pressed = std::mem::take(&mut self.pressed_adjusting);
        if self.adjusting.is_some() {
            self.let_go();
        } else if !pressed {
            self.ask(Action::Toggle);
        }
    }

    /// The pointer no longer holds the monitor being moved; the interface
    /// hears of it (and takes the foreground back from the taskbar).
    fn let_go(&mut self) {
        let Some(adjusting) = &mut self.adjusting else {
            return;
        };
        if adjusting.grab.take().is_some() {
            self.note_adjusting();
        }
    }

    /// Lets the pointer go, when the monitor's window holds it.
    fn release_pointer(&self) {
        if let Some(window) = self.window
            && unsafe { GetCapture() } == window
        {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    /// Tells the interface where the monitor being moved lies, as last laid
    /// out, and whether the pointer holds it.
    fn note_adjusting(&self) {
        let Some(adjusting) = &self.adjusting else {
            return;
        };
        let Some(reach) = adjusting.reach else {
            return;
        };
        self.note_adjusted(Some(Adjusted {
            reach,
            cut: self.layout.cut.len(),
            moved: adjusting.moved,
            held: adjusting.grab.is_some(),
            taskbar: self.taskbar_root(),
        }));
    }

    /// The top-level window of the taskbar the monitor sits on.
    fn taskbar_root(&self) -> isize {
        self.host.as_ref().map_or(0, |host| {
            let root = unsafe { GetAncestor(host.window, GA_ROOT) };
            if root.is_invalid() { host.window } else { root }.0 as isize
        })
    }

    /// Tells the interface where the monitor being moved lies, when that
    /// changed.
    fn note_adjusted(&self, adjusted: Option<Adjusted>) {
        let mut held = ADJUSTED.lock().unwrap();
        if *held == adjusted {
            return;
        }
        *held = adjusted;
        drop(held);
        self.ask(Action::Adjust);
    }

    /// The pointer for the monitor's window while it is being moved: one
    /// that resizes along the taskbar.
    fn adjust_cursor(&self) -> Option<PCWSTR> {
        self.adjusting.as_ref()?;
        Some(if self.layout.vertical {
            IDC_SIZENS
        } else {
            IDC_SIZEWE
        })
    }

    /// The left button went down at `at` in the window of the monitor being
    /// moved: the pointer takes hold of the monitor, first bringing the
    /// monitor's middle there when pressed beside it. Whether it took hold.
    fn grab(&mut self, window: HWND, at: [i32; 2]) -> bool {
        let axis = usize::from(self.layout.vertical);
        let extent = [self.layout.width, self.layout.height][axis];
        let scale = self.scale();
        let (Some(band), Some(origin)) = (self.band, rect_of(window)) else {
            return false;
        };
        let Some(adjusting) = &mut self.adjusting else {
            return false;
        };
        let Some(reach) = adjusting.reach else {
            return false;
        };
        let start = band.inner[axis];
        let beside = at[axis] < start || at[axis] >= start + extent;
        let before = adjusting.offset;
        if beside {
            let middle = start + extent / 2;
            let offset = adjust::dragged(before, at[axis] - middle, scale, &reach);
            adjusting.moved |= offset != before;
            adjusting.offset = offset;
        }
        adjusting.grab = Some((origin[axis] + at[axis], adjusting.offset));
        if adjusting.offset != before {
            self.applied_revision = None;
            self.refresh(Wake::Changed);
        }
        self.note_adjusting();
        true
    }

    /// The pointer holding the monitor being moved went to `at` in its
    /// window: the monitor follows along the taskbar, snapping
    /// (`adjust::dragged`).
    fn drag(&mut self, window: HWND, at: [i32; 2]) {
        let axis = usize::from(self.layout.vertical);
        let scale = self.scale();
        let Some(origin) = rect_of(window) else {
            return;
        };
        let Some(adjusting) = &mut self.adjusting else {
            return;
        };
        let (Some((from, offset)), Some(reach)) = (adjusting.grab, adjusting.reach) else {
            return;
        };
        let to = adjust::dragged(offset, origin[axis] + at[axis] - from, scale, &reach);
        if to == adjusting.offset {
            return;
        }
        adjusting.offset = to;
        adjusting.moved = true;
        self.applied_revision = None;
        self.refresh(Wake::Changed);
    }

    /// Passes what the pointer asks for to the main window's thread.
    fn ask(&self, action: Action) {
        unsafe {
            let _ = PostMessageW(Some(self.main), MESSAGE, WPARAM(action as usize), LPARAM(0));
        }
    }
}

/// Reusable memory DC and 32-bit DIB section for `UpdateLayeredWindow`,
/// released immediately when the monitor detaches or shuts down.
struct LayeredSurface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Default for LayeredSurface {
    fn default() -> Self {
        Self {
            dc: HDC::default(),
            bitmap: HBITMAP::default(),
            old: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            width: 0,
            height: 0,
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        self.release();
    }
}

impl LayeredSurface {
    fn release(&mut self) {
        unsafe {
            if !self.dc.is_invalid() {
                if !self.bitmap.is_invalid() {
                    SelectObject(self.dc, self.old);
                    let _ = DeleteObject(self.bitmap.into());
                }
                let _ = DeleteDC(self.dc);
            }
        }
        self.dc = HDC::default();
        self.bitmap = HBITMAP::default();
        self.old = HGDIOBJ::default();
        self.bits = std::ptr::null_mut();
        self.width = 0;
        self.height = 0;
    }

    /// Gives a layered window `image` (premultiplied BGRA) at its size.
    /// Shows `image` in `window`, moved to `at` with it: for this child
    /// window, its taskbar's pixels, as for `SetWindowPos`.
    fn present(
        &mut self,
        window: HWND,
        image: &[u8],
        width: i32,
        height: i32,
        at: Option<POINT>,
    ) -> bool {
        if width <= 0 || height <= 0 || image.len() != (width * height * 4) as usize {
            return false;
        }
        unsafe {
            if self.dc.is_invalid()
                || self.bits.is_null()
                || self.width != width
                || self.height != height
            {
                self.release();
                let memory = CreateCompatibleDC(None);
                if memory.is_invalid() {
                    return false;
                }
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let Ok(bitmap) =
                    CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                else {
                    let _ = DeleteDC(memory);
                    return false;
                };
                if bits.is_null() {
                    let _ = DeleteObject(bitmap.into());
                    let _ = DeleteDC(memory);
                    return false;
                };
                let old = SelectObject(memory, bitmap.into());
                self.dc = memory;
                self.bitmap = bitmap;
                self.old = old;
                self.bits = bits.cast::<u8>();
                self.width = width;
                self.height = height;
            }
            std::ptr::copy_nonoverlapping(image.as_ptr(), self.bits, image.len());
            let size = SIZE {
                cx: width,
                cy: height,
            };
            let origin = POINT::default();
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let screen = GetDC(None);
            let shown = UpdateLayeredWindow(
                window,
                Some(screen),
                at.as_ref().map(std::ptr::from_ref),
                Some(&size),
                Some(self.dc),
                Some(&origin),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok();
            ReleaseDC(None, screen);
            shown
        }
    }
}

/// The first band of a classic taskbar's strip after its task buttons, in the
/// same row, screen pixels: a toolbar, or the language bar docked in the
/// taskbar (GitHub issue 655). Explorer lays the buttons out anew to end
/// before it, which may be about where the monitor narrowed them: taken for
/// its own narrowing, the buttons' end by the tray would still lie under the
/// band. Each band's window is a child of the strip, shown by its own style
/// as `leading` reads the taskbar's own windows. Only the strip's own bands
/// count: another program's window beside the buttons (as TrafficMonitor's)
/// moves whenever their length changes, and the room ending before it would
/// narrow them again and again.
fn next_band(strip: HWND, buttons: HWND, axis: usize) -> Option<[i32; 4]> {
    let tasks = rect_of(buttons)?;
    let across = 1 - axis;
    let mut first: Option<[i32; 4]> = None;
    let mut next = unsafe { GetWindow(strip, GW_CHILD) }.ok();
    while let Some(window) = next {
        next = unsafe { GetWindow(window, GW_HWNDNEXT) }.ok();
        let shown = unsafe { GetWindowLongW(window, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0;
        if window == buttons || !shown {
            continue;
        }
        let Some(rect) = rect_of(window) else {
            continue;
        };
        if rect[axis] > tasks[axis]
            && rect[axis + 2] > rect[axis]
            && rect[across] < tasks[across + 2]
            && rect[across + 2] > tasks[across]
            && first.is_none_or(|first| rect[axis] < first[axis])
        {
            first = Some(rect);
        }
    }
    first
}

/// The taskbar's layout, as far as the monitor's place depends on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geometry {
    /// The taskbar, screen pixels.
    pub bar: [i32; 4],
    /// The notification area, screen pixels.
    pub tray: Option<[i32; 4]>,
    /// Without one, as on another display's classic taskbar, the clock's
    /// window it ends in (`ClockButton`), screen pixels, while it shows.
    pub clock: Option<[i32; 4]>,
    /// Windows 10's news and interests button before the tray, screen
    /// pixels, while it shows.
    pub feeds: Option<[i32; 4]>,
    /// The first band of a classic taskbar's strip after its task buttons,
    /// screen pixels (`next_band`).
    pub next_band: Option<[i32; 4]>,
    /// The container and task buttons of a classic taskbar.
    classic_buttons: Option<(HWND, HWND)>,
    /// The native Windows 11 layout, also used by the test stand-in.
    pub windows11: bool,
    /// The taskbar's buttons are centred (Windows 11).
    pub centred: bool,
    /// The widgets button shows (Windows 11, the primary display's
    /// taskbar, turned on and not disabled by group policy): at the start
    /// of a centred taskbar, beside the tray otherwise.
    pub widgets: bool,
    /// The start button, screen pixels: the shell's `Start` window, which
    /// keeps the button's place though hidden.
    pub start: Option<[i32; 4]>,
    /// The last of a classic taskbar's own buttons before its start button,
    /// screen pixels (`leading`).
    pub leading: Option<[i32; 4]>,
    pub scale: f32,
    /// The content window of a native Windows 11 taskbar, which draws its
    /// buttons, the tray's and the clock.
    content: Option<HWND>,
    /// On Windows 11, no such content window was found: a classic taskbar
    /// restored by a tool, or the system's own taskbar in a window this
    /// does not know (`laid_out_classic`), whose windows the layout log
    /// names.
    pub content_missing: bool,
    /// Where those lie, once read (`parts`).
    pub parts: Option<parts::Parts>,
}

impl Geometry {
    fn read(
        host: HWND,
        bar: [i32; 4],
        scale: f32,
        stand_in: bool,
        primary: bool,
        (shell_centred, shell_widgets): (bool, bool),
    ) -> Self {
        // The tray, and the start button, start within the taskbar along
        // it: right of its left end, or below its top on a vertical one.
        let vertical = bar[3] - bar[1] > bar[2] - bar[0];
        let axis = usize::from(vertical);
        let child = |class: PCWSTR| {
            unsafe { FindWindowExW(Some(host), None, class, PCWSTR::null()) }
                .ok()
                .and_then(rect_of)
                .filter(|rect| rect[axis] >= bar[axis] && rect[axis] < bar[axis + 2])
        };
        let tray = child(w!("TrayNotifyWnd")).filter(|tray| tray[axis] > bar[axis]);
        // Another display's classic taskbar (Windows 10) has no notification
        // area: it ends in a clock of its own window, unless turned off.
        // Shown by its own style, as `leading` reads the taskbar's windows.
        let clock = tray
            .is_none()
            .then(|| unsafe { FindWindowExW(Some(host), None, w!("ClockButton"), PCWSTR::null()) })
            .and_then(Result::ok)
            .filter(|window| {
                let style = unsafe { GetWindowLongW(*window, GWL_STYLE) } as u32;
                style & WS_VISIBLE.0 != 0
            })
            .and_then(rect_of)
            .filter(|rect| {
                rect[axis] > bar[axis] && rect[axis] < bar[axis + 2] && rect[axis + 2] > rect[axis]
            });
        // A window of the taskbar's own (`DynamicContent2`, build 19045),
        // laid out after the task buttons' strip. When it comes or widens,
        // the shell may leave the strip reaching under it.
        let feeds =
            unsafe { FindWindowExW(Some(host), None, w!("DynamicContent2"), PCWSTR::null()) }
                .ok()
                .filter(|window| unsafe { IsWindowVisible(*window) }.as_bool())
                .and_then(rect_of)
                .filter(|rect| {
                    rect[axis] > bar[axis]
                        && rect[axis + 2] > rect[axis]
                        && tray.is_none_or(|tray| rect[axis] < tray[axis])
                });
        let on_windows11 = !stand_in && windows11();
        let content = on_windows11
            .then(|| unsafe {
                FindWindowExW(
                    Some(host),
                    None,
                    w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                    PCWSTR::null(),
                )
            })
            .and_then(Result::ok);
        let native_content = content.is_some();
        let classic_buttons = if stand_in || native_content {
            None
        } else {
            classic_task_buttons(host, primary).filter(|&(_, buttons)| {
                laid_out_classic(on_windows11, classic_list_shown(buttons, primary))
            })
        };
        // The stand-in is a Windows 11 taskbar with centred buttons and no
        // widgets, whatever the system.
        let shell = on_windows11 && classic_buttons.is_none();
        let start = child(w!("Start"));
        let leading = start
            .filter(|_| classic_buttons.is_some())
            .and_then(|start| leading(host, bar, axis, start[axis]));
        let next_band =
            classic_buttons.and_then(|(strip, buttons)| next_band(strip, buttons, axis));
        Self {
            bar,
            tray,
            clock,
            feeds,
            next_band,
            classic_buttons,
            windows11: shell || stand_in,
            centred: stand_in || (shell && shell_centred),
            widgets: shell && primary && shell_widgets,
            start,
            leading,
            scale,
            content,
            content_missing: on_windows11 && !native_content,
            parts: None,
        }
    }

    /// The taskbar is taller than wide: on the left or right of its display.
    pub fn vertical(&self) -> bool {
        self.bar[3] - self.bar[1] > self.bar[2] - self.bar[0]
    }

    /// Window (the tray's, or the clock's that stands for it) and first
    /// tray button, in screen pixels along the taskbar. At sign-in the XAML
    /// tray can grow ahead of its window. Check the button against the
    /// current bar and the task buttons read with it.
    fn tray_edges(&self, axis: usize) -> (Option<i32>, Option<i32>) {
        let window = self.tray.or(self.clock).map(|rect| rect[axis]);
        let uia = self.parts.and_then(|parts| {
            let rect = parts.tray?;
            let inside = (0..2).all(|i| {
                self.bar[i] <= rect[i] && rect[i] < rect[i + 2] && rect[i + 2] <= self.bar[i + 2]
            });
            let after = parts
                .buttons
                .is_none_or(|buttons| rect[axis] >= buttons[axis + 2]);
            (inside && after).then_some(rect[axis])
        });
        (window, uia)
    }
}

/// Only a pair of usable readings can start or end a disagreement.
#[derive(Default)]
struct TrayEdgeLog {
    different: bool,
    last: Option<Instant>,
}

impl TrayEdgeLog {
    fn admit(&mut self, window: i32, uia: i32, now: Instant) -> bool {
        let different = window.abs_diff(uia) > 8;
        let was_different = std::mem::replace(&mut self.different, different);
        if !different
            || was_different
            || self
                .last
                .is_some_and(|at| now.duration_since(at) < Duration::from_secs(60))
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

fn note_tray_edge(window: i32, uia: i32, end: i32) {
    // Keep the limit across restarts of the monitor within this process.
    static LOG: Mutex<TrayEdgeLog> = Mutex::new(TrayEdgeLog {
        different: false,
        last: None,
    });
    if LOG.lock().unwrap().admit(window, uia, Instant::now()) {
        log::info!(target: "argus_taskbar", "taskbar tray edge: window={}; uia={}",
            end - window, end - uia);
    }
}

/// The last of the taskbar's own windows wholly before `before`, screen
/// pixels along it: buttons a classic taskbar keeps before a start button
/// away from its start, as StartAllBack keeps the weather at the taskbar's
/// start while it centres the start button with the task buttons. Shown by
/// their own style, as they are while an auto-hidden taskbar is away; the
/// monitor's own window is left out.
fn leading(host: HWND, bar: [i32; 4], axis: usize, before: i32) -> Option<[i32; 4]> {
    let ours = |window: HWND| {
        let mut class = [0u16; 32];
        let length = unsafe { GetClassNameW(window, &mut class) } as usize;
        class[..length] == *unsafe { WINDOW_CLASS.as_wide() }
    };
    let mut last: Option<[i32; 4]> = None;
    let mut next = unsafe { GetWindow(host, GW_CHILD) }.ok();
    while let Some(window) = next {
        next = unsafe { GetWindow(window, GW_HWNDNEXT) }.ok();
        let shown = unsafe { GetWindowLongW(window, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0;
        if !shown || ours(window) {
            continue;
        }
        let Some(rect) = rect_of(window) else {
            continue;
        };
        if rect[axis] >= bar[axis]
            && rect[axis + 2] > rect[axis]
            && rect[axis + 2] <= before
            && last.is_none_or(|last| rect[axis + 2] > last[axis + 2])
        {
            last = Some(rect);
        }
    }
    last
}

/// Whether a taskbar whose classic task button windows were found is laid
/// out as a classic one. Windows 11's own taskbar keeps those windows, the
/// strip shown about the middle and the list of buttons hidden, and draws
/// its buttons in its content window; where that window goes unfound (build
/// 28000, #673), taken for a classic taskbar's, the strip would put the
/// monitor far from the tray and keep it from going nearer. A classic
/// taskbar on Windows 11 (StartAllBack, ExplorerPatcher) shows the list.
fn laid_out_classic(on_windows11: bool, list_shown: bool) -> bool {
    !on_windows11 || list_shown
}

/// Whether the list that draws a classic taskbar's buttons shows, by its
/// own style: within `MSTaskSwWClass` on the primary display's taskbar,
/// `buttons` itself on another display's.
fn classic_list_shown(buttons: HWND, primary: bool) -> bool {
    let list = if primary {
        unsafe { FindWindowExW(Some(buttons), None, w!("MSTaskListWClass"), PCWSTR::null()) }.ok()
    } else {
        Some(buttons)
    };
    list.is_some_and(|list| {
        let style = unsafe { GetWindowLongW(list, GWL_STYLE) } as u32;
        style & WS_VISIBLE.0 != 0
    })
}

/// The classes of the taskbar's own windows, in their order: on Windows 11
/// without a content window known (`Geometry::content_missing`), what the
/// layout log names in its place.
fn child_classes(host: HWND) -> String {
    let mut classes = Vec::new();
    let mut next = unsafe { GetWindow(host, GW_CHILD) }.ok();
    while let Some(window) = next.filter(|_| classes.len() < 16) {
        next = unsafe { GetWindow(window, GW_HWNDNEXT) }.ok();
        let mut name = [0u16; 96];
        let len = unsafe { GetClassNameW(window, &mut name) };
        if len > 0 {
            classes.push(String::from_utf16_lossy(&name[..len as usize]));
        }
    }
    classes.join(",")
}

fn classic_task_buttons(host: HWND, primary: bool) -> Option<(HWND, HWND)> {
    let (strip, buttons) = if primary {
        (w!("ReBarWindow32"), w!("MSTaskSwWClass"))
    } else {
        (w!("WorkerW"), w!("MSTaskListWClass"))
    };
    let strip = unsafe { FindWindowExW(Some(host), None, strip, PCWSTR::null()) }.ok()?;
    let buttons = unsafe { FindWindowExW(Some(strip), None, buttons, PCWSTR::null()) }.ok()?;
    Some((strip, buttons))
}

/// Room along the taskbar: from `start` to `end` in its client pixels
/// (across a horizontal taskbar, down a vertical one); the monitor lies at
/// its end when `at_end`, else at its start. `side` is the side whose offset
/// a monitor in it takes (`TaskbarOffsets`): the tray's at a room's end, the
/// taskbar's start at its start, the start button's at its left edge. A room
/// that `narrows` is the classic task buttons' own, made by narrowing them
/// (`ClassicSpace`); the others are free space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    pub start: i32,
    pub end: i32,
    pub at_end: bool,
    pub narrows: bool,
    pub side: TaskbarPlace,
}

impl Room {
    /// Where a monitor `length` long starts in it, `offset` from the end
    /// it lies at.
    fn at(&self, length: i32, offset: i32) -> i32 {
        if self.at_end {
            self.end - offset - length
        } else {
            self.start + offset
        }
    }
}

/// The rooms along the taskbar the monitor may take, in the order tried,
/// each holding the readings that fit it. With Windows 11's buttons
/// centred: the free space before them (the taskbar's start, past the
/// widgets button: `TaskbarPlace::Start`) and after them (by the tray), the
/// one asked for first and the other should it hold no reading. Beside the
/// start button (`TaskbarPlace::StartButton`), the free space before the
/// start button with the monitor lying at its end, its offset the gap from
/// the button's left edge; where the start button is kept at the taskbar's
/// start or not read, the same rooms as `TaskbarPlace::Start`. Centred
/// buttons lie about the taskbar's middle as far as the tray lets them, as
/// long a space after them as before them from the start button on, none
/// once the tray pushes them. Otherwise by the tray, past the start button
/// (classic task buttons are narrowed within this room). On a classic
/// taskbar, `TaskbarPlace::Start` takes the same room at its start, the
/// buttons narrowed from theirs; where the start button lies away from the
/// taskbar's start (as StartAllBack centres it with the buttons), it tries
/// the free space before the start button first, past the taskbar's own
/// buttons there (`Geometry::leading`), then the room by the tray.
/// Without the start button known, a room reaches the tray, or the
/// taskbar's start. Once the shell's parts of a Windows 11 taskbar were
/// read (`Geometry::parts`), the rooms keep clear of where they truly lie:
/// the start button rather than the shell's `Start` window, the task
/// buttons, however far their labels take them, the widgets button only
/// where it shows, and the clock of another display's taskbar. Read with
/// the start button, the buttons alone bound the room after them, wherever
/// the start button lies; one kept at the taskbar's start apart from them
/// (`Parts::kept`) leaves the taskbar's start between it and them.
pub(crate) fn rooms(geometry: &Geometry, place: TaskbarPlace) -> Vec<Room> {
    let px = |logical: f32| (logical * geometry.scale).round() as i32;
    let vertical = geometry.vertical();
    let axis = usize::from(vertical);
    let from = geometry.bar[axis];
    let length = geometry.bar[axis + 2] - from;
    let gap = px(4.);
    let along = |rect: [i32; 4]| (rect[axis] - from, rect[axis + 2] - from);
    let parts = geometry.parts;
    // Where the room by the tray ends: a gap before it (or before the news
    // and interests button, or a band of a classic taskbar's strip such as
    // the language bar, that comes first), or, on another display's
    // taskbar, before the clock as read or its window, else as long as it
    // may be (with a few icons beside it along a horizontal taskbar, its two
    // lines and the desktop button down a vertical one).
    let (window, uia) = geometry.tray_edges(axis);
    let tray = window.into_iter().chain(uia).min().map_or_else(
        || length - if vertical { px(72.) } else { px(160.) },
        |tray| {
            let ends = [geometry.feeds, geometry.next_band]
                .into_iter()
                .flatten()
                .map(|rect| rect[axis])
                .fold(tray, i32::min);
            ends - from - gap
        },
    );
    // The widgets button: the weather beside it along a horizontal
    // taskbar, a button high down a vertical one; at the start of a
    // centred taskbar, by the tray otherwise.
    let widgets = match (geometry.widgets, vertical) {
        (false, _) => 0,
        (true, false) => px(160.),
        (true, true) => px(48.),
    };
    // The start button as read where it shows within the taskbar: the
    // shell's `Start` window may lie at the taskbar's start for a while,
    // which leaves a centred taskbar no room on either side.
    let start_read = parts.and_then(|parts| parts.start).filter(|start| {
        (0..2).all(|i| geometry.bar[i] <= start[i] && start[i + 2] <= geometry.bar[i + 2])
    });
    let start = start_read
        .or(geometry.start)
        .map(|start| (start[axis] - from, start[axis + 2] - from));
    // Read, the buttons' true ends, and the widgets button where it shows
    // (not read, it keeps its reserve: it may not read as a button).
    let buttons = parts.and_then(|parts| parts.buttons).map(along);
    let widgets_at = parts.and_then(|parts| parts.widgets).map(along);
    if !(geometry.windows11 && geometry.centred) {
        let classic = geometry.classic_buttons.is_some();
        let mut by_tray = Room {
            start: start.map_or(0, |(_, end)| end + gap),
            end: tray - widgets,
            at_end: true,
            narrows: classic,
            side: TaskbarPlace::Tray,
        };
        if let Some((_, end)) = buttons {
            by_tray.start = by_tray.start.max(end + gap);
        }
        if let Some((at, _)) = widgets_at {
            by_tray.end = if at >= by_tray.start {
                tray.min(at - gap)
            } else {
                tray
            };
        }
        if !(classic && matches!(place, TaskbarPlace::Start | TaskbarPlace::StartButton)) {
            return vec![by_tray];
        }
        let leading = geometry.leading.map(along);
        let before_start = start
            .map(|(start, _)| Room {
                start: leading.map_or(gap, |(_, end)| end + gap),
                end: start - gap,
                at_end: false,
                narrows: false,
                side: TaskbarPlace::Start,
            })
            .filter(|room| room.end > room.start);
        // The start button at the taskbar's start: the same room, the
        // buttons giving up their start. Only this one is tried: by the
        // tray, they would give up as much.
        let Some(before_start) = before_start else {
            return vec![Room {
                at_end: false,
                side: TaskbarPlace::Start,
                ..by_tray
            }];
        };
        return vec![before_start, by_tray];
    }
    // The start button kept at the taskbar's start by a tool such as
    // Windhawk's "Start button always on the left", with the buttons kept
    // beside it (#656): the taskbar's start is the room between them and
    // the buttons centred, the widgets button following them.
    let kept = parts.and_then(|parts| parts.kept).map(along);
    let lead = kept.map_or(0, |(_, end)| end);
    let mut before = Room {
        start: lead + gap + widgets,
        end: match (kept, start) {
            (None, Some((start, _))) => start - gap,
            _ => tray,
        },
        at_end: false,
        narrows: false,
        side: TaskbarPlace::Start,
    };
    let mut after = Room {
        start: start.map_or(0, |(start, _)| length - start + gap),
        end: tray,
        at_end: true,
        narrows: false,
        side: TaskbarPlace::Tray,
    };
    // The mirror above follows the shell's `Start` window sooner than the
    // buttons as read come and go; labelled, they reach further. The start
    // button read with them is no sooner, and need not lead buttons centred
    // about the taskbar's middle (a tool such as Windhawk's "Start button
    // always on the left" keeps it at the taskbar's start, #656): there the
    // buttons alone bound the room by the tray.
    if let Some((first, last)) = buttons {
        before.end = before.end.min(first - gap);
        after.start = if start_read.is_some() {
            last + gap
        } else {
            after.start.max(last + gap)
        };
    }
    // The widgets button before the buttons bounds the taskbar's start, one
    // past them the room by the tray. Read among them, it is no bound of its
    // own: a tool keeping it beside the start button at the taskbar's start
    // (#656) leaves it within the buttons read from the start button on
    // when they were not read apart (`Parts::kept`).
    if let Some((at, end)) = widgets_at {
        match buttons {
            Some((first, last)) if end > first => {
                before.start = lead + gap;
                if at >= last {
                    after.end = after.end.min(at - gap);
                }
            }
            _ => before.start = lead.max(end) + gap,
        }
    }
    // Beside the start button (#777): with the buttons centred and the start
    // button among them, the free space before it is anchored at the start
    // button's left edge, the monitor extending leftward from there; the
    // offset is the gap from the button (0 sits right against it). One that
    // holds no reading falls back to the room by the tray, as the taskbar's
    // start does. A start button kept at the taskbar's start or not read
    // leaves the rooms as `TaskbarPlace::Start` has them.
    if place == TaskbarPlace::StartButton
        && kept.is_none()
        && let Some((start_left, _)) = start
    {
        let beside = Room {
            start: before.start,
            end: buttons.map_or(start_left, |(first, _)| start_left.min(first)),
            at_end: true,
            narrows: false,
            side: TaskbarPlace::StartButton,
        };
        return vec![beside, after];
    }
    if matches!(place, TaskbarPlace::Start | TaskbarPlace::StartButton) {
        vec![before, after]
    } else {
        vec![after, before]
    }
}

/// Whether a taskbar found for the display `wanted` names, the primary
/// display's or another's as `primary` says, is still that display's after
/// the displays changed. The shell keeps one primary taskbar and moves it to
/// whichever display is primary: a display that became primary, or stopped
/// being primary (as Win+P can leave the one chosen alone, then extend the
/// desktop again), has another taskbar now, and one away has none.
fn still_serves(primary: bool, wanted: &str) -> bool {
    wanted.is_empty()
        || super::displays::displays()
            .iter()
            .find(|display| display.key == wanted)
            .is_some_and(|display| display.primary == primary)
}

/// The shell's taskbar on the display `wanted` names (the primary
/// display's for none), or the primary display's while that display is away
/// or shows no taskbar of its own.
fn shell_taskbar(wanted: &str) -> Option<Found> {
    let primary = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok();
    let on_primary = |fallback| {
        primary.map(|window| Found {
            window,
            fallback,
            primary: true,
        })
    };
    if wanted.is_empty() {
        return on_primary(false);
    }
    let Some(display) = super::displays::displays()
        .into_iter()
        .find(|display| display.key == wanted)
    else {
        return on_primary(true);
    };
    if display.primary {
        return on_primary(false);
    }
    let mut after = None;
    while let Ok(window) =
        unsafe { FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) }
    {
        if unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONULL) }.0 as isize == display.monitor
        {
            return Some(Found {
                window,
                fallback: false,
                primary: false,
            });
        }
        after = Some(window);
    }
    on_primary(true)
}

fn windows11() -> bool {
    super::os_build().is_some_and(|build| build >= 22000)
}

#[cfg(test)]
mod tests {
    use super::flags::widgets_allowed;
    use super::parts::Parts;
    use super::{Geometry, Room, rooms};
    use crate::settings::TaskbarPlace;
    use windows::Win32::Foundation::HWND;

    #[test]
    fn new_readings_leave_a_missing_taskbar_to_be_looked_for_every_two_seconds() {
        use super::{
            CHECK, Group, Look, Monitor, Shared, Sought, State, TaskbarOffsets, ValueFormat, Wake,
        };
        use argus_view_logic::taskbar_layout::Cell;
        use std::sync::atomic::AtomicIsize;
        use std::sync::{Arc, Condvar, Mutex};
        use std::time::Instant;

        let monitor = Monitor {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    place: TaskbarPlace::default(),
                    offsets: TaskbarOffsets::default(),
                    look: Look::default(),
                    display: String::new(),
                    font: String::new(),
                    groups: Arc::default(),
                    format: ValueFormat::default(),
                    revision: 1,
                    closed: false,
                    seek: false,
                }),
                control: AtomicIsize::new(0),
                done: (Mutex::new(false), Condvar::new()),
                test_hover: Mutex::new(None),
                adjust: Mutex::new(Vec::new()),
            }),
        };
        // The taskbar missing, the timer refreshes the monitor each half
        // second, new readings each second, new settings once and a change
        // of the displays once, on a clock of the test's own. Each refresh
        // looks for the taskbar as `Worker::refresh` and `find_host` do.
        let start = Instant::now();
        let mut sought = Sought::default();
        let mut looked = Vec::new();
        for half in 0..12u32 {
            let now = start + CHECK * half;
            let mut wakes = Vec::new();
            if half % 2 == 0 {
                let cell = Cell {
                    value: format!("{half}%"),
                    ..Cell::default()
                };
                let group = Group {
                    cells: vec![cell],
                    ..Group::default()
                };
                monitor.readings(vec![group], ValueFormat::default());
                wakes.push(Wake::Changed);
            }
            if half == 5 {
                let (display, font) = (String::new(), String::new());
                let offsets = TaskbarOffsets::default();
                monitor.place(
                    TaskbarPlace::default(),
                    offsets,
                    Look::default(),
                    display,
                    font,
                );
                wakes.push(Wake::Changed);
            }
            if half == 11 {
                wakes.push(Wake::Shell);
            }
            wakes.push(Wake::Timer);
            for wake in wakes {
                sought.woken(wake, &monitor.shared);
                if !sought.lately(now) {
                    sought.last = Some(now);
                    looked.push(half);
                }
            }
        }
        // Two seconds apart, and at once after the new settings and the
        // change of the displays.
        assert_eq!(looked, [0, 4, 5, 9, 11]);
    }

    #[test]
    fn standard_format_drops_tenths_width_with_the_same_widest_sample() {
        use super::{Group, Look, ValueFormat, WidthReserve};
        use crate::settings::{Decimals, TaskbarStyle};
        use argus_view_logic::taskbar_layout::{Cell, Fonts, lay_out};
        use std::time::{Duration, Instant};

        struct Font;
        impl Fonts for Font {
            fn width(&self, text: &str, _: i32, _: bool) -> i32 {
                text.chars().count() as i32 * 10
            }
            fn cap(&self, size: i32) -> f32 {
                size as f32
            }
        }
        let look = Look {
            style: TaskbarStyle::Labels,
            ..Default::default()
        };
        let standard = ValueFormat::default();
        let tenths = ValueFormat {
            decimals: Decimals::One,
            ..standard
        };
        let start = Instant::now();
        let width = |reserve: &mut WidthReserve, format, value: &str, seconds| {
            let group = Group {
                cells: vec![Cell {
                    label: "↓".into(),
                    key: "network".into(),
                    value: value.into(),
                    widest: "999.9 MB/s".into(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            lay_out(
                &[group],
                48,
                1.,
                look,
                &Font,
                Some((
                    reserve.for_format(format),
                    start + Duration::from_secs(seconds),
                )),
            )
            .width
        };
        let mut reserve = WidthReserve::default();
        let wide = width(&mut reserve, tenths, "64.0 KB/s", 0);
        assert_eq!(width(&mut reserve, tenths, "1.0 KB/s", 1), wide);
        let after = width(&mut reserve, standard, "64 KB/s", 2);
        assert_eq!(
            after,
            width(&mut WidthReserve::default(), standard, "64 KB/s", 2)
        );
        assert!(after < wide);
    }

    #[test]
    fn a_policy_that_disables_widgets_hides_the_button_the_setting_still_shows() {
        // Never changed, or turned on, with no policy: shown.
        assert!(widgets_allowed(None, None));
        assert!(widgets_allowed(Some(true), None));
        // Disabled by policy, the setting kept as it was: hidden.
        assert!(!widgets_allowed(None, Some(0)));
        assert!(!widgets_allowed(Some(true), Some(0)));
        // Enabled by policy, the setting decides.
        assert!(widgets_allowed(None, Some(1)));
        assert!(!widgets_allowed(Some(false), Some(1)));
        assert!(!widgets_allowed(Some(false), None));
    }

    fn geometry() -> Geometry {
        Geometry {
            bar: [0, 1392, 2560, 1440],
            tray: Some([2047, 1392, 2560, 1440]),
            clock: None,
            feeds: None,
            next_band: None,
            classic_buttons: None,
            windows11: true,
            centred: true,
            widgets: false,
            start: None,
            leading: None,
            scale: 1.,
            content: None,
            content_missing: false,
            parts: None,
        }
    }

    /// Issue 673: Windows 11's own taskbar keeps classic task button windows
    /// about the middle, their list hidden. Where its content window goes
    /// unfound (build 28000), those are not a classic taskbar's: the monitor
    /// would lie at their end, far from the tray. A classic taskbar shows
    /// the list, on Windows 10 and restored on Windows 11 alike.
    #[test]
    fn only_a_shown_button_list_makes_a_classic_taskbar_on_windows_11() {
        use super::laid_out_classic;
        assert!(!laid_out_classic(true, false));
        assert!(laid_out_classic(true, true));
        assert!(laid_out_classic(false, true));
        // Windows 10 keeps its own rule, whatever the list's style says.
        assert!(laid_out_classic(false, false));
    }

    /// Where a monitor `length` long goes along the taskbar: in the first
    /// room that holds it.
    fn place(geometry: &Geometry, length: i32, place: TaskbarPlace) -> Option<i32> {
        rooms(geometry, place)
            .into_iter()
            .find(|room| room.end - room.start >= length)
            .map(|room| room.at(length, 0))
    }

    #[test]
    fn the_monitor_sits_beside_the_tray_or_at_the_start() {
        let g = geometry();
        assert!(!g.vertical());
        assert_eq!(place(&g, 200, TaskbarPlace::Tray), Some(2047 - 4 - 200));
        assert_eq!(place(&g, 200, TaskbarPlace::Start), Some(4));
        // The widgets button takes the start of a centred taskbar…
        let widgets = Geometry { widgets: true, ..g };
        assert_eq!(place(&widgets, 200, TaskbarPlace::Start), Some(164));
        assert_eq!(place(&widgets, 200, TaskbarPlace::Tray), Some(1843));
        // …and the end of one whose buttons start at the left, where the
        // start belongs to them.
        let left = Geometry {
            centred: false,
            ..widgets
        };
        assert_eq!(
            place(&left, 200, TaskbarPlace::Start),
            Some(2047 - 4 - 160 - 200)
        );
        // Windows 10 always puts it beside the tray.
        let ten = Geometry {
            windows11: false,
            centred: false,
            widgets: false,
            ..g
        };
        assert_eq!(place(&ten, 200, TaskbarPlace::Start), Some(1843));
    }

    #[test]
    fn without_a_tray_it_leaves_room_for_the_clock_and_scales() {
        let g = Geometry {
            bar: [1920, 1032, 3840, 1080],
            tray: None,
            scale: 1.5,
            ..geometry()
        };
        assert_eq!(place(&g, 300, TaskbarPlace::Tray), Some(1920 - 240 - 300));
        // Longer than the taskbar has room for: nowhere.
        assert_eq!(place(&g, 5000, TaskbarPlace::Tray), None);
    }

    #[test]
    fn centred_buttons_leave_as_much_room_after_them_as_before() {
        // The shell's start button at 796 on a 2560 px taskbar: its
        // buttons ended at 1765, the mirror of where they start.
        let g = Geometry {
            start: Some([796, 1392, 841, 1440]),
            ..geometry()
        };
        let before = Room {
            start: 4,
            end: 792,
            at_end: false,
            narrows: false,
            side: TaskbarPlace::Start,
        };
        let after = Room {
            start: 2560 - 796 + 4,
            end: 2043,
            at_end: true,
            narrows: false,
            side: TaskbarPlace::Tray,
        };
        assert_eq!(rooms(&g, TaskbarPlace::Start), [before, after]);
        assert_eq!(rooms(&g, TaskbarPlace::Tray), [after, before]);
        // Beside the tray while it fits there, else at the start.
        assert_eq!(place(&g, 200, TaskbarPlace::Tray), Some(1843));
        assert_eq!(place(&g, 768, TaskbarPlace::Tray), Some(4));
        // Buttons that start at the left: past the start button.
        let left = Geometry {
            centred: false,
            start: Some([12, 1392, 57, 1440]),
            ..g
        };
        assert_eq!(
            rooms(&left, TaskbarPlace::Start),
            [Room {
                start: 61,
                end: 2043,
                at_end: true,
                narrows: false,
                side: TaskbarPlace::Tray,
            }]
        );
    }

    #[test]
    fn a_classic_taskbar_narrows_its_buttons_or_takes_the_space_before_a_centred_start_button() {
        let classic = HWND(std::ptr::dangling_mut());
        let g = Geometry {
            windows11: false,
            centred: false,
            classic_buttons: Some((classic, classic)),
            start: Some([0, 1392, 48, 1440]),
            ..geometry()
        };
        let by_tray = Room {
            start: 52,
            end: 2043,
            at_end: true,
            narrows: true,
            side: TaskbarPlace::Tray,
        };
        // The start button at the taskbar's start: the room the buttons give
        // up, by the tray or at its start.
        assert_eq!(rooms(&g, TaskbarPlace::Tray), [by_tray]);
        assert_eq!(
            rooms(&g, TaskbarPlace::Start),
            [Room {
                at_end: false,
                side: TaskbarPlace::Start,
                ..by_tray
            }]
        );
        // Without the start button found, the same.
        let unseen = Geometry { start: None, ..g };
        assert_eq!(
            rooms(&unseen, TaskbarPlace::Start),
            [Room {
                start: 0,
                at_end: false,
                side: TaskbarPlace::Start,
                ..by_tray
            }]
        );
        // Centred with the buttons (StartAllBack): the space before it is
        // free, tried first when the place asks for the start.
        let centred = Geometry {
            start: Some([900, 1392, 948, 1440]),
            ..g
        };
        let by_tray = Room {
            start: 952,
            ..by_tray
        };
        let before = Room {
            start: 4,
            end: 896,
            at_end: false,
            narrows: false,
            side: TaskbarPlace::Start,
        };
        assert_eq!(rooms(&centred, TaskbarPlace::Start), [before, by_tray]);
        assert_eq!(rooms(&centred, TaskbarPlace::Tray), [by_tray]);
        assert_eq!(place(&centred, 200, TaskbarPlace::Start), Some(4));
        // Past the taskbar's own buttons before it (StartAllBack's weather).
        let weather = Geometry {
            leading: Some([0, 1392, 72, 1440]),
            ..centred
        };
        assert_eq!(
            rooms(&weather, TaskbarPlace::Start),
            [
                Room {
                    start: 76,
                    ..before
                },
                by_tray
            ]
        );
        // Windows 10 without its buttons found: by the tray, nothing narrowed.
        let unknown = Geometry {
            classic_buttons: None,
            ..centred
        };
        assert_eq!(
            rooms(&unknown, TaskbarPlace::Start),
            [Room {
                narrows: false,
                ..by_tray
            }]
        );
    }

    #[test]
    fn on_windows_10_the_room_by_the_tray_ends_before_news_and_interests() {
        // As build 19045 lays its taskbar out: the strip of task buttons,
        // the news and interests button, then the tray.
        let classic = HWND(std::ptr::dangling_mut());
        let g = Geometry {
            bar: [0, 728, 1024, 768],
            tray: Some([835, 728, 1024, 768]),
            feeds: Some([779, 728, 827, 768]),
            windows11: false,
            centred: false,
            classic_buttons: Some((classic, classic)),
            start: Some([0, 728, 48, 768]),
            ..geometry()
        };
        let by_tray = Room {
            start: 52,
            end: 775,
            at_end: true,
            narrows: true,
            side: TaskbarPlace::Tray,
        };
        assert_eq!(rooms(&g, TaskbarPlace::Tray), [by_tray]);
        // Without it, the room reaches the tray.
        let off = Geometry { feeds: None, ..g };
        assert_eq!(
            rooms(&off, TaskbarPlace::Tray),
            [Room {
                end: 831,
                ..by_tray
            }]
        );
    }

    #[test]
    fn another_displays_classic_taskbar_ends_before_its_clock_window() {
        // Windows 10 on a 1366 px display right of the primary one, at
        // 100 % (#672): no tray, the clock's window at the taskbar's end.
        let classic = HWND(std::ptr::dangling_mut());
        let row = |from: i32, to: i32| [2560 + from, 728, 2560 + to, 768];
        let g = Geometry {
            bar: row(0, 1366),
            tray: None,
            clock: Some(row(1291, 1366)),
            windows11: false,
            centred: false,
            classic_buttons: Some((classic, classic)),
            start: Some(row(0, 48)),
            ..geometry()
        };
        let by_tray = Room {
            start: 52,
            end: 1291 - 4,
            at_end: true,
            narrows: true,
            side: TaskbarPlace::Tray,
        };
        assert_eq!(rooms(&g, TaskbarPlace::Tray), [by_tray]);
        // The clock turned off or not found: as long as it may be.
        let unseen = Geometry { clock: None, ..g };
        assert_eq!(
            rooms(&unseen, TaskbarPlace::Tray),
            [Room {
                end: 1366 - 160,
                ..by_tray
            }]
        );
    }

    #[test]
    fn on_a_classic_taskbar_the_room_by_the_tray_ends_before_a_band_after_the_buttons() {
        // Windows 10 with the language bar docked in the taskbar: a band of
        // the buttons' strip between them and the tray.
        let classic = HWND(std::ptr::dangling_mut());
        let g = Geometry {
            bar: [0, 728, 1024, 768],
            tray: Some([835, 728, 1024, 768]),
            next_band: Some([771, 728, 831, 768]),
            windows11: false,
            centred: false,
            classic_buttons: Some((classic, classic)),
            start: Some([0, 728, 48, 768]),
            ..geometry()
        };
        let by_tray = Room {
            start: 52,
            end: 767,
            at_end: true,
            narrows: true,
            side: TaskbarPlace::Tray,
        };
        assert_eq!(rooms(&g, TaskbarPlace::Tray), [by_tray]);
        // News and interests too: the room ends before whichever comes first.
        let feeds = Geometry {
            feeds: Some([719, 728, 767, 768]),
            ..g
        };
        assert_eq!(
            rooms(&feeds, TaskbarPlace::Tray),
            [Room {
                end: 715,
                ..by_tray
            }]
        );
    }

    #[test]
    fn down_a_vertical_taskbar_it_takes_the_free_space_by_the_buttons() {
        // Windows 11's taskbar on the left of a 2560 × 1440 display, as the
        // shell lays it out with many buttons: the tray from 924, the
        // start button at 161, the buttons pushed up against the tray.
        let g = Geometry {
            bar: [0, 0, 48, 1440],
            tray: Some([0, 924, 48, 1440]),
            start: Some([0, 161, 48, 194]),
            ..geometry()
        };
        assert!(g.vertical());
        let top = Room {
            start: 4,
            end: 157,
            at_end: false,
            narrows: false,
            side: TaskbarPlace::Start,
        };
        // No room above the tray: as much after the buttons as before them
        // would reach past it.
        let pushed = Room {
            start: 1440 - 161 + 4,
            end: 920,
            at_end: true,
            narrows: false,
            side: TaskbarPlace::Tray,
        };
        assert_eq!(rooms(&g, TaskbarPlace::Start), [top, pushed]);
        assert_eq!(rooms(&g, TaskbarPlace::Tray), [pushed, top]);
        // Fewer buttons, the start button at 600: room above the tray,
        // where the monitor lies at its end.
        let few = Geometry {
            start: Some([0, 600, 48, 633]),
            ..g
        };
        let above = rooms(&few, TaskbarPlace::Tray)[0];
        assert_eq!((above.start, above.end), (844, 920));
        assert_eq!(above.at(60, 0), 860);
        assert_eq!(top.at(60, 0), 4);
        // An offset keeps it from the tray, or from the top.
        assert_eq!(above.at(60, 16), 844);
        assert_eq!(top.at(60, 16), 20);
        assert_eq!(
            (above.side, top.side),
            (TaskbarPlace::Tray, TaskbarPlace::Start)
        );
        // On the right, the same in the taskbar's own pixels; the widgets
        // button, a button high, takes the top.
        let right = Geometry {
            bar: [2512, 0, 2560, 1440],
            tray: Some([2512, 924, 2560, 1440]),
            start: Some([2512, 161, 2560, 194]),
            widgets: true,
            ..g
        };
        assert_eq!(
            rooms(&right, TaskbarPlace::Start)[0],
            Room { start: 52, ..top }
        );
        // Buttons from the top: above the tray, past the start button,
        // the widgets button by the tray.
        let from_top = Geometry {
            centred: false,
            start: Some([2512, 8, 2560, 41]),
            ..right
        };
        let only = Room {
            start: 45,
            end: 920 - 48,
            at_end: true,
            narrows: false,
            side: TaskbarPlace::Tray,
        };
        assert_eq!(rooms(&from_top, TaskbarPlace::Start), [only]);
        // Another display's taskbar, without a tray, leaves the clock its
        // room; without the start button known, a room reaches the tray.
        let secondary = Geometry {
            tray: None,
            start: None,
            widgets: false,
            scale: 1.5,
            ..right
        };
        assert_eq!(
            rooms(&secondary, TaskbarPlace::Tray)[0],
            Room {
                start: 0,
                end: 1440 - 108,
                at_end: true,
                narrows: false,
                side: TaskbarPlace::Tray,
            }
        );
    }

    /// The shell's parts as read, along a horizontal taskbar.
    fn parts(buttons: Option<(i32, i32)>, widgets: Option<(i32, i32)>, tray: Option<i32>) -> Parts {
        let rect = |(from, to): (i32, i32)| [from, 1392, to, 1440];
        Parts {
            buttons: buttons.map(rect),
            start: None,
            widgets: widgets.map(rect),
            tray: tray.map(|from| rect((from, 2560))),
            kept: None,
        }
    }

    #[test]
    fn labelled_task_buttons_push_the_monitor_toward_the_tray() {
        // Centred, the start button at 796: the mirror lets the room after
        // the buttons start at 1768, but their labels take them to 1900.
        let g = Geometry {
            start: Some([796, 1392, 841, 1440]),
            parts: Some(parts(Some((796, 1900)), None, None)),
            ..geometry()
        };
        let after = rooms(&g, TaskbarPlace::Tray)[0];
        assert_eq!((after.start, after.end), (1904, 2043));
        assert_eq!(place(&g, 100, TaskbarPlace::Tray), Some(1943));
        // Too long for what is left: at the start instead.
        assert_eq!(place(&g, 200, TaskbarPlace::Tray), Some(4));
        // Buttons from the left, labelled up to 1900.
        let left = Geometry {
            centred: false,
            start: Some([12, 1392, 57, 1440]),
            parts: Some(parts(Some((12, 1900)), None, None)),
            ..g
        };
        assert_eq!(
            rooms(&left, TaskbarPlace::Start),
            [Room {
                start: 1904,
                end: 2043,
                at_end: true,
                narrows: false,
                side: TaskbarPlace::Tray,
            }]
        );
        // Fewer buttons than the start button's mirror allows for: the
        // mirror still holds, the buttons come back where they would.
        let few = Geometry {
            parts: Some(parts(Some((796, 1000)), None, None)),
            ..g
        };
        assert_eq!(rooms(&few, TaskbarPlace::Tray)[0].start, 2560 - 796 + 4);
    }

    #[test]
    fn the_widgets_button_as_read_replaces_its_reserve() {
        let g = Geometry {
            widgets: true,
            start: Some([796, 1392, 841, 1440]),
            ..geometry()
        };
        // Not read: the reserve stays.
        let unread = Geometry {
            parts: Some(parts(Some((796, 1000)), None, None)),
            ..g
        };
        assert_eq!(rooms(&unread, TaskbarPlace::Start)[0].start, 164);
        // Read at the start, narrower than the reserve.
        let read = Geometry {
            parts: Some(parts(Some((796, 1000)), Some((0, 96)), None)),
            ..g
        };
        assert_eq!(rooms(&read, TaskbarPlace::Start)[0].start, 100);
        // Buttons from the left, the widgets button by the tray.
        let left = Geometry {
            centred: false,
            start: Some([12, 1392, 57, 1440]),
            parts: Some(parts(Some((12, 400)), Some((1900, 2000)), None)),
            ..g
        };
        let by_tray = rooms(&left, TaskbarPlace::Tray)[0];
        assert_eq!((by_tray.start, by_tray.end), (404, 1896));
    }

    #[test]
    fn the_tray_can_grow_before_its_window_moves() {
        let mut g = Geometry {
            parts: Some(parts(Some((796, 1600)), None, Some(1847))),
            ..geometry()
        };
        // The window still starts at 2047, 200 pixels past the first icon.
        assert_eq!(rooms(&g, TaskbarPlace::Tray)[0].end, 1847 - 4);
        g.parts = Some(parts(None, None, Some(1847)));
        assert_eq!(rooms(&g, TaskbarPlace::Tray)[0].end, 1847 - 4);
        // A button may end exactly where the tray begins.
        g.parts = Some(parts(Some((796, 1847)), None, Some(1847)));
        assert_eq!(rooms(&g, TaskbarPlace::Tray)[0].end, 1847 - 4);
        // When the window reaches further, keep clear of it instead.
        g.parts = Some(parts(Some((796, 1600)), None, Some(2100)));
        assert_eq!(rooms(&g, TaskbarPlace::Tray)[0].end, 2047 - 4);
        g.parts = None;
        assert_eq!(rooms(&g, TaskbarPlace::Tray)[0].end, 2047 - 4);
    }

    #[test]
    fn a_tray_read_from_the_buttons_group_leaves_room_beside_it() {
        // Build 29728 at 3840 px, centred: the group of buttons reaches the
        // taskbar's end, split into the task buttons and the tray's.
        let g = Geometry {
            bar: [0, 2112, 3840, 2160],
            tray: Some([3202, 2112, 3840, 2160]),
            start: Some([1480, 2112, 1525, 2160]),
            parts: Some(Parts {
                buttons: Some([1480, 2112, 2361, 2160]),
                start: Some([1480, 2112, 1525, 2160]),
                widgets: None,
                tray: Some([3202, 2112, 3840, 2160]),
                kept: None,
            }),
            ..geometry()
        };
        assert_eq!(
            rooms(&g, TaskbarPlace::Tray)[0],
            Room {
                start: 2361 + 4,
                end: 3202 - 4,
                at_end: true,
                narrows: false,
                side: TaskbarPlace::Tray,
            }
        );
        // Left-aligned, the same room.
        let left = Geometry {
            centred: false,
            ..g
        };
        let by_tray = rooms(&left, TaskbarPlace::Tray);
        assert_eq!((by_tray[0].start, by_tray[0].end), (2361 + 4, 3202 - 4));
    }

    #[test]
    fn down_a_vertical_taskbar_the_split_group_leaves_room_above_the_tray() {
        // The taskbar on the right of a 2560 × 1440 display, buttons at the
        // top (26300.10251): the group of buttons reaches its bottom.
        let column = |from: i32, to: i32| [2512, from, 2560, to];
        let merged = Geometry {
            bar: column(0, 1440),
            tray: Some(column(1100, 1440)),
            start: Some(column(0, 48)),
            centred: false,
            parts: Some(Parts {
                buttons: Some(column(0, 1440)),
                start: Some(column(0, 48)),
                widgets: None,
                tray: None,
                kept: None,
            }),
            ..geometry()
        };
        assert!(merged.vertical());
        // Taken whole, the group leaves no room.
        assert_eq!(place(&merged, 200, TaskbarPlace::Tray), None);
        // Split into the task buttons and the tray's, room above the tray.
        let split = Geometry {
            parts: Some(Parts {
                buttons: Some(column(0, 400)),
                tray: Some(column(1100, 1440)),
                ..merged.parts.unwrap()
            }),
            ..merged
        };
        assert_eq!(
            rooms(&split, TaskbarPlace::Tray)[0],
            Room {
                start: 400 + 4,
                end: 1100 - 4,
                at_end: true,
                narrows: false,
                side: TaskbarPlace::Tray,
            }
        );
        assert_eq!(place(&split, 200, TaskbarPlace::Tray), Some(1096 - 200));
    }

    #[test]
    fn the_start_button_as_read_outweighs_a_start_window_left_at_the_taskbars_start() {
        // Another display's taskbar, 1440 px long and centred (26300.10251):
        // the start button at 530, its `Start` window at the taskbar's start.
        let row = |from: i32, to: i32| [2560 + from, 2512, 2560 + to, 2560];
        let stale = Geometry {
            bar: row(0, 1440),
            tray: None,
            start: Some(row(0, 48)),
            parts: Some(Parts {
                buttons: Some(row(530, 840)),
                start: None,
                widgets: None,
                tray: Some(row(1240, 1440)),
                kept: None,
            }),
            ..geometry()
        };
        // The window alone leaves no room on either side.
        assert_eq!(place(&stale, 200, TaskbarPlace::Start), None);
        assert_eq!(place(&stale, 200, TaskbarPlace::Tray), None);
        let read = Geometry {
            parts: Some(Parts {
                start: Some(row(530, 575)),
                ..stale.parts.unwrap()
            }),
            ..stale
        };
        assert_eq!(
            rooms(&read, TaskbarPlace::Start)[0],
            Room {
                start: 4,
                end: 530 - 4,
                at_end: false,
                narrows: false,
                side: TaskbarPlace::Start,
            }
        );
        assert_eq!(place(&read, 200, TaskbarPlace::Tray), Some(1240 - 4 - 200));
        // A start button read outside the taskbar is not taken.
        let outside = Geometry {
            parts: Some(Parts {
                start: Some(row(-48, 0)),
                ..stale.parts.unwrap()
            }),
            ..stale
        };
        assert_eq!(place(&outside, 200, TaskbarPlace::Start), None);
    }

    #[test]
    fn a_start_button_kept_at_the_taskbars_start_leaves_the_room_by_the_tray() {
        // Buttons centred, the start button kept at the taskbar's start by
        // Windhawk's "Start button always on the left" (#656): read there,
        // the other buttons about the middle, split from the group that
        // holds the tray (the start button lies outside it).
        let row = |(from, to): (i32, i32)| [from, 1392, to, 1440];
        let kept = Geometry {
            start: Some(row((1076, 1124))),
            parts: Some(Parts {
                buttons: Some(row((1124, 1460))),
                start: Some(row((0, 48))),
                widgets: None,
                tray: Some(row((2047, 2560))),
                kept: None,
            }),
            ..geometry()
        };
        let by_tray = Room {
            start: 1460 + 4,
            end: 2047 - 4,
            at_end: true,
            narrows: false,
            side: TaskbarPlace::Tray,
        };
        assert_eq!(rooms(&kept, TaskbarPlace::Tray)[0], by_tray);
        assert_eq!(place(&kept, 200, TaskbarPlace::Tray), Some(2043 - 200));
        // Not read apart, no room before the start button: "the taskbar's
        // start" goes by the tray too.
        assert_eq!(place(&kept, 200, TaskbarPlace::Start), Some(2043 - 200));
        // The buttons read from the start button on, as where the widgets
        // button shares their group; the `Start` window not found.
        let from_start = Geometry {
            start: None,
            parts: Some(Parts {
                buttons: Some(row((0, 1460))),
                ..kept.parts.unwrap()
            }),
            ..kept
        };
        assert_eq!(rooms(&from_start, TaskbarPlace::Tray)[0], by_tray);
        // The widgets button kept beside the start button, read among them
        // (the weather shown, as Windows 11 shows it by default): no bound
        // of the room by the tray.
        let with_widgets = Geometry {
            widgets: true,
            parts: Some(Parts {
                widgets: Some(row((58, 102))),
                ..from_start.parts.unwrap()
            }),
            ..from_start
        };
        assert_eq!(rooms(&with_widgets, TaskbarPlace::Tray)[0], by_tray);
        assert_eq!(
            place(&with_widgets, 200, TaskbarPlace::Start),
            Some(2043 - 200)
        );
        // Read past the buttons, it still ends the room by the tray.
        let past = Geometry {
            parts: Some(Parts {
                widgets: Some(row((1700, 1744))),
                ..with_widgets.parts.unwrap()
            }),
            ..with_widgets
        };
        assert_eq!(rooms(&past, TaskbarPlace::Tray)[0].end, 1700 - 4);
    }

    #[test]
    fn the_taskbars_start_lies_between_a_kept_start_button_and_the_centred_buttons() {
        // As above, the group's children read apart (`Parts::kept`): the
        // start button kept at the taskbar's start, the others centred.
        let row = |(from, to): (i32, i32)| [from, 1392, to, 1440];
        let kept = Geometry {
            start: Some(row((1076, 1124))),
            parts: Some(Parts {
                buttons: Some(row((1124, 1460))),
                start: Some(row((0, 48))),
                widgets: None,
                tray: Some(row((2047, 2560))),
                kept: Some(row((0, 48))),
            }),
            ..geometry()
        };
        let between = Room {
            start: 48 + 4,
            end: 1124 - 4,
            at_end: false,
            narrows: false,
            side: TaskbarPlace::Start,
        };
        assert_eq!(
            rooms(&kept, TaskbarPlace::Start),
            [
                between,
                Room {
                    start: 1460 + 4,
                    end: 2047 - 4,
                    at_end: true,
                    narrows: false,
                    side: TaskbarPlace::Tray,
                }
            ]
        );
        assert_eq!(place(&kept, 200, TaskbarPlace::Start), Some(52));
        assert_eq!(place(&kept, 200, TaskbarPlace::Tray), Some(2043 - 200));
        // The widgets button pinned after the start button, read with it.
        let widgets = Geometry {
            widgets: true,
            parts: Some(Parts {
                widgets: Some(row((48, 208))),
                kept: Some(row((0, 208))),
                ..kept.parts.unwrap()
            }),
            ..kept
        };
        assert_eq!(rooms(&widgets, TaskbarPlace::Start)[0].start, 208 + 4);
        // Showing but not read: its room kept after the start button.
        let unread = Geometry {
            parts: Some(Parts {
                widgets: None,
                kept: Some(row((0, 48))),
                ..widgets.parts.unwrap()
            }),
            ..widgets
        };
        assert_eq!(rooms(&unread, TaskbarPlace::Start)[0].start, 48 + 4 + 160);
        // Crowded, the centred buttons reach the kept ones: no room there,
        // the tray's side taken.
        let crowded = Geometry {
            parts: Some(Parts {
                buttons: Some(row((60, 1900))),
                ..kept.parts.unwrap()
            }),
            ..kept
        };
        assert_eq!(place(&crowded, 200, TaskbarPlace::Start), None);
    }

    #[test]
    fn beside_the_start_button_the_monitor_is_anchored_at_the_button_and_follows_it() {
        // Windows 11's taskbar with centred buttons, the start button read by
        // UI Automation at 796; the shell's `Start` window left stale at the
        // taskbar's start.
        let row = |(from, to): (i32, i32)| [from, 1392, to, 1440];
        let g = Geometry {
            start: Some(row((0, 48))),
            parts: Some(Parts {
                buttons: Some(row((796, 1000))),
                kept: None,
                start: Some(row((796, 841))),
                widgets: None,
                tray: None,
            }),
            ..geometry()
        };
        let beside = Room {
            start: 4,
            end: 796,
            at_end: true,
            narrows: false,
            side: TaskbarPlace::StartButton,
        };
        let by_tray = Room {
            start: 1000 + 4,
            end: 2043,
            at_end: true,
            narrows: false,
            side: TaskbarPlace::Tray,
        };
        assert_eq!(rooms(&g, TaskbarPlace::StartButton), [beside, by_tray]);
        // The offset is the gap from the start button's left edge: 0 sits
        // right against it, 24 keeps 24 pixels clear.
        assert_eq!(beside.at(200, 0), 796 - 200);
        assert_eq!(beside.at(200, 24), 796 - 24 - 200);
        assert_eq!(place(&g, 200, TaskbarPlace::StartButton), Some(796 - 200));
        // Task buttons added push the start button left: the monitor moves
        // with it and keeps its gap.
        let moved = Geometry {
            parts: Some(Parts {
                buttons: Some(row((600, 1100))),
                start: Some(row((600, 645))),
                ..g.parts.unwrap()
            }),
            ..g
        };
        let room = rooms(&moved, TaskbarPlace::StartButton)[0];
        assert_eq!((room.end, room.at(200, 24)), (600, 600 - 24 - 200));
        // The widgets button at the taskbar's start bounds the room on the
        // left, read where it shows or by its reserve where not.
        let widgets = Geometry {
            widgets: true,
            parts: Some(Parts {
                widgets: Some(row((0, 96))),
                ..g.parts.unwrap()
            }),
            ..g
        };
        assert_eq!(rooms(&widgets, TaskbarPlace::StartButton)[0].start, 96 + 4);
        let unread = Geometry {
            widgets: true,
            parts: Some(Parts {
                widgets: None,
                ..g.parts.unwrap()
            }),
            ..g
        };
        assert_eq!(rooms(&unread, TaskbarPlace::StartButton)[0].start, 4 + 160);
        // Down a vertical taskbar the monitor sits above the start button.
        let column = |from: i32, to: i32| [0, from, 48, to];
        let vertical = Geometry {
            bar: column(0, 1440),
            tray: Some([0, 924, 48, 1440]),
            start: Some(column(600, 633)),
            parts: Some(Parts {
                buttons: Some(column(600, 1000)),
                kept: None,
                start: Some(column(600, 633)),
                widgets: None,
                tray: None,
            }),
            ..geometry()
        };
        let room = rooms(&vertical, TaskbarPlace::StartButton)[0];
        assert_eq!((room.end, room.at(60, 8)), (600, 600 - 8 - 60));
        // Crowded against the widgets button and the taskbar's start: the
        // room holds nothing, and the room by the tray follows it.
        let crowded = Geometry {
            widgets: true,
            parts: Some(Parts {
                buttons: Some(row((100, 1900))),
                kept: None,
                start: Some(row((100, 145))),
                widgets: None,
                tray: None,
            }),
            ..g
        };
        let found = rooms(&crowded, TaskbarPlace::StartButton);
        assert_eq!(
            (found[0].start, found[0].end, found[0].side),
            (164, 100, TaskbarPlace::StartButton)
        );
        assert_eq!(found[1].side, TaskbarPlace::Tray);
    }

    #[test]
    fn beside_the_start_button_falls_back_to_the_taskbars_start_where_the_button_is_not_centred() {
        let row = |(from, to): (i32, i32)| [from, 1392, to, 1440];
        // Windhawk's "Start button always on the left" (#656): the start
        // button and the widgets button kept at the taskbar's start, the
        // task buttons centred: the taskbar's start's rooms unchanged.
        let kept = Geometry {
            widgets: true,
            start: Some(row((1076, 1124))),
            parts: Some(Parts {
                buttons: Some(row((1124, 1460))),
                kept: Some(row((0, 208))),
                start: Some(row((0, 48))),
                widgets: Some(row((48, 208))),
                tray: Some(row((2047, 2560))),
            }),
            ..geometry()
        };
        assert_eq!(
            rooms(&kept, TaskbarPlace::StartButton),
            rooms(&kept, TaskbarPlace::Start)
        );
        // Not kept apart, the start button read at the taskbar's start: no
        // room before it, so the room by the tray, as the taskbar's start.
        let unmoved = Geometry {
            parts: Some(Parts {
                kept: None,
                ..kept.parts.unwrap()
            }),
            ..kept
        };
        assert_eq!(
            place(&unmoved, 200, TaskbarPlace::StartButton),
            place(&unmoved, 200, TaskbarPlace::Start)
        );
        assert_eq!(
            place(&unmoved, 200, TaskbarPlace::StartButton),
            Some(2043 - 200)
        );
        // Without the start button read, the taskbar's start's rooms.
        let unknown = Geometry {
            widgets: false,
            start: None,
            parts: None,
            ..geometry()
        };
        assert_eq!(
            rooms(&unknown, TaskbarPlace::StartButton),
            rooms(&unknown, TaskbarPlace::Start)
        );
        // A classic taskbar keeps its own rooms: the space before a centred
        // start button, or the buttons narrowed from the taskbar's start.
        let classic = HWND(std::ptr::dangling_mut());
        let g = Geometry {
            windows11: false,
            centred: false,
            classic_buttons: Some((classic, classic)),
            start: Some([900, 1392, 948, 1440]),
            ..geometry()
        };
        assert_eq!(
            rooms(&g, TaskbarPlace::StartButton),
            rooms(&g, TaskbarPlace::Start)
        );
        let at_start = Geometry {
            start: Some([0, 1392, 48, 1440]),
            ..g
        };
        assert_eq!(
            rooms(&at_start, TaskbarPlace::StartButton),
            rooms(&at_start, TaskbarPlace::Start)
        );
    }

    #[test]
    fn a_bad_tray_reading_leaves_the_window_edge_alone() {
        for tray in [
            [1847, 1392, 1847, 1440], // empty
            [1847, 1400, 1871, 1400],
            [1847, 1392, 2561, 1440], // past the end
            [1847, 1391, 1871, 1440], // above the bar
            [1847, 1392, 1871, 1441], // below the bar
            [1599, 1392, 1623, 1440], // overlaps the last task button
        ] {
            let g = Geometry {
                parts: Some(Parts {
                    tray: Some(tray),
                    ..parts(Some((796, 1600)), None, None)
                }),
                ..geometry()
            };
            assert_eq!(rooms(&g, TaskbarPlace::Tray)[0].end, 2047 - 4, "{tray:?}");
        }
    }

    #[test]
    fn a_vertical_bar_uses_the_earlier_top_edge() {
        let g = Geometry {
            bar: [-48, -100, 0, 1340],
            tray: Some([-48, 924, 0, 1340]),
            parts: Some(Parts {
                buttons: Some([-48, 100, 0, 600]),
                start: None,
                widgets: None,
                tray: Some([-48, 724, 0, 748]),
                kept: None,
            }),
            ..geometry()
        };
        assert_eq!(rooms(&g, TaskbarPlace::Tray)[0].end, 724 + 100 - 4);
    }

    #[test]
    fn tray_edge_differences_are_logged_once_per_transition_and_at_most_once_a_minute() {
        use super::TrayEdgeLog;
        use std::time::{Duration, Instant};

        let mut log = TrayEdgeLog::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!log.admit(2047, 2039, at(0)));
        assert!(log.admit(2047, 2038, at(1)));
        assert!(!log.admit(2047, 1847, at(2)));
        assert!(!log.admit(2047, 2047, at(3)));
        assert!(!log.admit(2047, 1847, at(60)));
        // A suppressed transition stays quiet after the minute expires.
        assert!(!log.admit(2047, 1847, at(61)));
        assert!(!log.admit(2047, 2055, at(62)));
        assert!(log.admit(2047, 2056, at(63)));
    }

    #[test]
    fn another_displays_taskbar_ends_at_its_clock_as_read() {
        let g = Geometry {
            tray: None,
            start: Some([796, 1392, 841, 1440]),
            parts: Some(parts(Some((796, 1000)), None, Some(2400))),
            ..geometry()
        };
        assert_eq!(rooms(&g, TaskbarPlace::Tray)[0].end, 2396);
        // Not read: as long as the clock may be.
        let unread = Geometry {
            parts: Some(parts(Some((796, 1000)), None, None)),
            ..g
        };
        assert_eq!(rooms(&unread, TaskbarPlace::Tray)[0].end, 2560 - 160);
    }
}
