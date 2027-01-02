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
mod geometry;
mod input;
mod offset;
mod order;
mod parts;
mod surface;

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
use geometry::{
    Geometry, Room, child_classes, drawn_by, note_tray_edge, rect_of, rooms, windows11,
};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};
use surface::LayeredSurface;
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

/// The monitor started last, which the statics above speak of.
/// `Monitor::close` waits only so long for a thread that the shell holds up:
/// it may go on beside the next monitor's, whose state it must neither
/// change nor clear (`Shared::publish`).
static NEWEST: Mutex<Weak<Shared>> = Mutex::new(Weak::new());

/// Clears what a monitor says of itself in the statics above.
fn clear_published() {
    LIVE.store(false, Ordering::Relaxed);
    *SHOWN.lock().unwrap() = None;
    *ON.lock().unwrap() = None;
    CUT.lock().unwrap().clear();
    offset::note(None);
    *ADJUSTED.lock().unwrap() = None;
    *HOVERED.lock().unwrap() = None;
    SPOTS.lock().unwrap().clear();
    *LIT.lock().unwrap() = None;
}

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
    /// The place chosen; none to go by the taskbar (`Geometry::place`).
    place: Option<TaskbarPlace>,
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
    /// Another monitor was started since: the process-wide state is that
    /// one's now (`publish`).
    replaced: Mutex<bool>,
}

impl Shared {
    /// Runs `write`, which changes what the monitor says of itself in the
    /// process-wide statics, unless another monitor has taken them over: none
    /// then. One that takes over meanwhile waits for `write`.
    fn publish<R>(&self, write: impl FnOnce() -> R) -> Option<R> {
        let replaced = self.replaced.lock().unwrap();
        (!*replaced).then(write)
    }

    /// Another monitor starts: what this one said of itself goes, and nothing
    /// it does from now on is said.
    fn replace(&self) {
        *self.replaced.lock().unwrap() = true;
        clear_published();
    }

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
        place: Option<TaskbarPlace>,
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
            replaced: Mutex::new(false),
        });
        // One whose thread has ended is gone, or cleared its state itself.
        let previous =
            std::mem::replace(&mut *NEWEST.lock().unwrap(), Arc::downgrade(&shared)).upgrade();
        if let Some(previous) = previous {
            previous.replace();
            // What it said is gone without a word of its thread.
            for action in [Action::Leave, Action::Cut, Action::Reach, Action::Adjust] {
                ask(main, action);
            }
        }
        let worker = shared.clone();
        let main = main.0 as isize;
        std::thread::Builder::new()
            .name("argus-taskbar".into())
            .spawn(move || {
                run(worker.clone(), HWND(main as _), test);
                worker.publish(clear_published);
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
        place: Option<TaskbarPlace>,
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
    /// What keeps the monitor above the taskbar's other windows.
    order: order::Order,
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

/// Registers a window class, which then stays for as long as the process
/// runs: a monitor's thread that unregistered it as it went would take it from
/// the next monitor, whose thread may have started already and found it there.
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
            order: order::Order::default(),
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
        let changed = self.shared.publish(|| {
            let mut held = CUT.lock().unwrap();
            let changed = held.as_slice() != cut;
            if changed {
                *held = cut.to_vec();
            }
            changed
        });
        if changed == Some(true) {
            self.ask(Action::Cut);
        }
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
        self.order.rest();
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
        self.shared.publish(|| {
            *HOVERED.lock().unwrap() = None;
            *LIT.lock().unwrap() = None;
            SPOTS.lock().unwrap().clear();
        });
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
        let before = self.shared.publish(|| {
            *SHOWN.lock().unwrap() = next.rect;
            *ON.lock().unwrap() = next.on.clone();
            LIVE.swap(rect.is_some(), Ordering::Relaxed)
        });
        let previous = self.last_shown.replace(next);
        let Some(before) = before else {
            return;
        };
        if rect.is_none() && previous.is_some_and(|state| state.rect.is_some()) {
            // The pointer can have crossed to the card before its source disappeared.
            self.ask(Action::Leave);
        }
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
            self.order.rest();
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
        let locale_tag = argus_core::i18n::shown_tag();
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
                && let Some(rect) = rect_of(host_hwnd)
            {
                let bar = geometry::visible_rect(host_hwnd, rect);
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
                    self.order.settle(now);
                    if !on_top && let Some((x, y, width, height)) = self.placed {
                        if let Some(by) = order::covering(window) {
                            self.order.covered(by, now);
                        }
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
        let Some(rect) = rect_of(host) else {
            return;
        };
        let bar = geometry::visible_rect(host, rect);
        // A child's pixels count from the taskbar's own top left, while the
        // rooms lie in the part the shell clips it to (`visible_rect`): a
        // Windows 11 taskbar at 150% or 200% scaling is cut above (before,
        // on a vertical one) its readings' strip (GitHub issue 1169).
        let client = [bar[0] - rect[0], bar[1] - rect[1]];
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
        let mut lay = |groups: &[Group], length, look: Look| {
            if length <= 0 {
                return None;
            }
            // The temporary smaller font must not reset the normal width history.
            let reserve = if look == state.look {
                Some((self.reserve.for_format(state.format), now))
            } else {
                None
            };
            let layout = if vertical {
                lay_out_column(groups, width, scale, look, painter, reserve, length)
            } else {
                lay_out_within(groups, height, scale, look, painter, reserve, length)
            };
            (layout.width > 0 && layout.height > 0).then_some(layout)
        };
        let mut chosen = state.look;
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
        let place = geometry.place(state.place);
        let found = rooms(&geometry, place).into_iter().find_map(|room| {
            let offset = pixels(offsets.of(room.side()));
            if room.narrows
                && let Some(buttons) = geometry.classic_buttons
            {
                let mut fit = |length| lay(&state.groups, length, state.look);
                let placed = self
                    .classic
                    .place(buttons, &geometry, room, offset, &mut fit)?;
                return Some((placed, room));
            }
            let length = room.end - room.start;
            let preferred_tray = !vertical
                && geometry.windows11
                && geometry.centred
                && state.place == Some(TaskbarPlace::Tray)
                && room.side() == TaskbarPlace::Tray;
            let (layout, offset, applied) = fit_room(
                length,
                offset,
                state.look,
                preferred_tray,
                |length, look| lay(&state.groups, length, look),
            )?;
            chosen = applied;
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
                    (true, true) => {
                        lay(&state.groups, i32::MAX, chosen).map(|layout| along(&layout))
                    }
                };
                let fit = |length| lay(&state.groups, length, chosen);
                let most = offset::reach(placed.length, i32::MAX, fit, offset::counted)
                    .map_or(0, |(_, most)| most);
                let side = room.side();
                let lengths = offset::Lengths { whole, most };
                let asked = offsets.of(side);
                offset::Reach::of(side, vertical, placed, lengths, asked, scale)
            });
        let noted = reach.filter(|_| page);
        if (noted.is_some() || found.is_none())
            && self.shared.publish(|| offset::note(noted)) == Some(true)
        {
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
            self.note_place(host, &geometry, place, None);
            return;
        };
        self.note_place(host, &geometry, place, Some(at_end));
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
        // The rooms' places are the taskbar's clipped pixels; its child's
        // are its whole window's: the two differ by where the shell clips
        // it (a buffer above, on a vertical one before, the strip).
        let (x, y) = (x + client[0], y + client[1]);
        let placed = (x, y, width, height);
        let on_top = unsafe { GetWindow(host, GW_CHILD) }.ok() == Some(window);
        self.order.settle(now);
        if !on_top
            && self.placed.is_some()
            && let Some(by) = order::covering(window)
        {
            self.order.covered(by, now);
        }
        let moved = self.band != band;
        self.band = band;
        let changed = layout != self.layout || self.image.is_empty() || moved;
        if changed {
            self.layout = layout;
            self.shared
                .publish(|| *SPOTS.lock().unwrap() = self.layout.spots.clone());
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
        // Turning the cards on or off under the pointer changes nothing but
        // what lights up.
        let relit = self.lit() != *LIT.lock().unwrap();
        if (changed || relit) && !drawn {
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
        self.shared.publish(|| *LIT.lock().unwrap() = lit.clone());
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
    /// counting the readings cut. Nothing does while the cards are turned
    /// off.
    fn lit(&self) -> Option<Glow> {
        if !self.hover || !self.shared.state.lock().unwrap().look.card {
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
        self.shared.publish(|| *HOVERED.lock().unwrap() = hovered);
    }

    /// The pointer left the monitor. A card it opened stays while the
    /// pointer goes over to it, and watches the pointer itself
    /// (`Desktop::watch_monitor_card`).
    fn pointer_left(&mut self) {
        self.tracking = false;
        self.hover = false;
        self.resting = false;
        self.under = None;
        self.shared.publish(|| *HOVERED.lock().unwrap() = None);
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
                        self.shared.publish(|| *HOVERED.lock().unwrap() = None);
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
        let changed = self.shared.publish(|| {
            let mut held = ADJUSTED.lock().unwrap();
            std::mem::replace(&mut *held, adjusted) != adjusted
        });
        if changed == Some(true) {
            self.ask(Action::Adjust);
        }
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
        ask(self.main, action);
    }
}

/// Asks `action` of the main window.
fn ask(main: HWND, action: Action) {
    unsafe {
        let _ = PostMessageW(Some(main), MESSAGE, WPARAM(action as usize), LPARAM(0));
    }
}

/// Try the chosen look first, then the temporary stacked look where allowed.
/// The applied look accompanies the layout so all subsequent reach
/// calculations use the same style.
fn fit_room(
    length: i32,
    offset: i32,
    look: Look,
    preferred_tray: bool,
    mut fit: impl FnMut(i32, Look) -> Option<Layout>,
) -> Option<(Layout, i32, Look)> {
    if let Some((layout, at)) =
        offset::reach(length, offset, |length| fit(length, look), offset::counted)
    {
        return Some((layout, at, look));
    }
    if !preferred_tray || length <= 0 {
        return None;
    }
    let compact = stacked(look);
    let (layout, at) = offset::reach(
        length,
        offset,
        |length| fit(length, compact),
        offset::counted,
    )?;
    Some((layout, at, compact))
}

/// Keep the label above its value instead of dropping either in a narrow gap.
fn stacked(look: Look) -> Look {
    Look {
        style: crate::settings::TaskbarStyle::Figures,
        size: crate::settings::TaskbarSize::Small,
        ..look
    }
}

/// Where the monitor sits on the taskbar of the display `wanted` names while
/// no place was chosen, as `Geometry::place` tells for the monitor running:
/// for the settings page, which offers the place while it is off too. A
/// test's stand-in is a Windows 11 taskbar with centred buttons.
pub(crate) fn usual_place(wanted: &str, test: bool) -> TaskbarPlace {
    let centred = test
        || (windows11()
            && flags::centred()
            && shell_taskbar(wanted)
                .is_none_or(|found| drawn_by(found.window, found.primary, true).1.is_none()));
    TaskbarPlace::usual(centred)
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

#[cfg(test)]
mod tests {
    use super::flags::widgets_allowed;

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
                    place: None,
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
                replaced: Mutex::new(false),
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
                monitor.place(None, offsets, Look::default(), display, font);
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
    fn a_stacked_reading_fits_the_measured_tray_gap_without_covering_buttons() {
        use super::{Group, Look, lay_out_within, stacked};
        use crate::settings::TaskbarStyle;
        use argus_view_logic::taskbar_layout::{Cell, Fonts};

        struct Font;
        impl Fonts for Font {
            fn width(&self, text: &str, _: i32, _: bool) -> i32 {
                text.chars().count() as i32 * 17
            }
            fn cap(&self, size: i32) -> f32 {
                size as f32 * 0.7
            }
        }
        let groups = [Group {
            cells: vec![Cell {
                label: "CPU".into(),
                value: "12%".into(),
                widest: "100%".into(),
                ..Default::default()
            }],
            ..Default::default()
        }];
        let look = Look {
            style: TaskbarStyle::Labels,
            ..Default::default()
        };
        let draw = |look, room| lay_out_within(&groups, 96, 2., look, &Font, None, room);
        let room = 2139 - 2040;
        assert_eq!(draw(look, room).width, 0);
        let compact = draw(stacked(look), room);
        assert!((1..=room).contains(&compact.width));
        assert!(compact.cut.is_empty());
        assert_eq!(draw(stacked(look), 30).width, 0);
    }

    #[test]
    fn preferred_tray_uses_compact_only_when_normal_does_not_fit() {
        use super::{Layout, Look, fit_room, stacked};
        use crate::settings::TaskbarStyle;

        let normal = Look {
            style: TaskbarStyle::Labels,
            ..Default::default()
        };
        let compact = stacked(normal);
        // Model the available widths independently of font rasterization.
        // The real layout of each style is covered by the preceding test.
        let fit = |room, look| {
            let width = if look == normal { 120 } else { 80 };
            (room >= width).then_some(Layout {
                width,
                height: 48,
                ..Layout::default()
            })
        };
        let choose = |length, offset, preferred| {
            fit_room(length, offset, normal, preferred, fit)
                .map(|(layout, at, look)| (layout.width, at, look))
        };

        assert_eq!(choose(160, 12, true), Some((120, 12, normal)));
        assert_eq!(choose(99, 12, true), Some((80, 12, compact)));
        assert_eq!(choose(99, 40, true), Some((80, 19, compact)));
        assert_eq!(choose(79, 0, true), None);
        // Automatic/left placement must not silently change appearance.
        assert_eq!(choose(99, 0, false), None);
        // Once the room grows, the normal look wins again, without
        // persisting the temporary look as a preference.
        assert_eq!(choose(160, 12, true), Some((120, 12, normal)));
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
        // Exceed the shared width sample so the format reset has extra
        // room to discard.
        let wide = width(&mut reserve, tenths, "1023.9 KB/s", 0);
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
}
