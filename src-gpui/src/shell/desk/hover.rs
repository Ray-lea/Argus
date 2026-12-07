//! What the pointer rests on in the desktop monitor. Its groups of readings
//! lie where the interface last drew them (`set_spots`); once the pointer
//! has rested on one for the system's hover time, the card of that group's
//! device is asked for (`DesktopMonitorEvent::Rest`), and after that,
//! moving on to another group asks for that one's at once, until the
//! pointer leaves the window or a button goes down on it. The card stays
//! while the pointer goes over to it, and watches the pointer itself
//! (`Desktop::watch_monitor_card`).
use crate::native_runtime::DesktopMonitorEvent;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::Controls::HOVER_DEFAULT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_HOVER, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, IsWindowVisible};

/// A group of readings in the monitor's window: its first reading's key,
/// as saved, and where it lies in the client area, physical pixels (left,
/// top, right, bottom).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spot {
    pub reading: String,
    pub rect: [i32; 4],
}

/// A group on screen: its first reading's key, and where the group and the
/// monitor's client area are, physical pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    pub reading: String,
    pub part: [i32; 4],
    pub window: [i32; 4],
}

struct Pointer {
    /// The system tells the window when the pointer rests or leaves.
    tracking: bool,
    /// The pointer has rested on a group since it came over the window.
    resting: bool,
    /// The group whose card was last asked for, by its first reading.
    asked: Option<String>,
}

const AWAY: Pointer = Pointer {
    tracking: false,
    resting: false,
    asked: None,
};

static POINTER: Mutex<Pointer> = Mutex::new(AWAY);
/// Where the groups lie, as last drawn.
static SPOTS: Mutex<Vec<Spot>> = Mutex::new(Vec::new());
/// What the pointer rests on, while it stays on the window.
static HOVERED: Mutex<Option<Placed>> = Mutex::new(None);
/// The monitor's window while it exists, `HWND` as a number (0 for none).
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// A card was asked for since the last press, which sends it away.
static CARD: AtomicBool = AtomicBool::new(false);

/// The monitor's window was made.
pub(super) fn installed(hwnd: HWND) {
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
}

/// The monitor's window went: nothing of it is left. A window made before
/// it was gone (the monitor turned off and on at once) keeps its own.
pub(super) fn destroyed(hwnd: HWND) {
    let own = hwnd.0 as isize;
    if WINDOW
        .compare_exchange(own, 0, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    SPOTS.lock().unwrap().clear();
    *POINTER.lock().unwrap() = AWAY;
    *HOVERED.lock().unwrap() = None;
    CARD.store(false, Ordering::Relaxed);
}

/// Where the interface drew the groups.
pub(crate) fn set_spots(spots: Vec<Spot>) {
    let mut kept = SPOTS.lock().unwrap();
    if *kept != spots {
        *kept = spots;
    }
}

/// How many groups the pointer can rest on.
pub(crate) fn spot_count() -> usize {
    SPOTS.lock().unwrap().len()
}

/// The pointer moved over the window, to `l` in its client area. The
/// system is asked to tell when it rests or leaves; once it has rested,
/// coming to another group asks for that one's card.
pub(super) fn moved(hwnd: HWND, l: LPARAM) {
    let under = spot_at(point(l));
    let mut pointer = POINTER.lock().unwrap();
    if !pointer.tracking {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE | TME_HOVER,
            hwndTrack: hwnd,
            dwHoverTime: HOVER_DEFAULT,
        };
        pointer.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
    }
    let Some(spot) = under else {
        return;
    };
    if pointer.resting && pointer.asked.as_ref() != Some(&spot.reading) {
        pointer.asked = Some(spot.reading.clone());
        drop(pointer);
        ask(hwnd, &spot);
    }
}

/// The pointer rested at `l` for the system's hover time: on a group, its
/// card is asked for; elsewhere (between groups) the system is asked to
/// tell again when the pointer next rests.
pub(super) fn rested(hwnd: HWND, l: LPARAM) {
    let under = spot_at(point(l));
    let mut pointer = POINTER.lock().unwrap();
    let Some(spot) = under else {
        pointer.tracking = false;
        return;
    };
    pointer.resting = true;
    pointer.asked = Some(spot.reading.clone());
    drop(pointer);
    ask(hwnd, &spot);
}

/// The pointer left the window. A card it opened stays while the pointer
/// goes over to it.
pub(super) fn left() {
    *POINTER.lock().unwrap() = AWAY;
    *HOVERED.lock().unwrap() = None;
}

/// A button went down on the window: the card goes, and the pointer has to
/// rest again for another.
pub(super) fn pressed() {
    *POINTER.lock().unwrap() = AWAY;
    *HOVERED.lock().unwrap() = None;
    if CARD.swap(false, Ordering::Relaxed) {
        super::emit(DesktopMonitorEvent::Press);
    }
}

/// What the pointer rests on, while it stays there.
pub(crate) fn hovered() -> Option<Placed> {
    HOVERED.lock().unwrap().clone()
}

/// Where the group whose first reading is `reading` is on screen, while the
/// monitor shows it: what a test's card opens beside, as the pointer
/// resting there would open it.
pub(crate) fn spot(reading: &str) -> Option<Placed> {
    let hwnd = window()?;
    let spot = SPOTS
        .lock()
        .unwrap()
        .iter()
        .find(|spot| spot.reading == reading)
        .cloned()?;
    Some(placed(hwnd, &spot))
}

/// The monitor's client area on screen, physical pixels, while it shows.
pub(crate) fn shown_rect() -> Option<[i32; 4]> {
    let hwnd = window()?;
    unsafe { IsWindowVisible(hwnd) }
        .as_bool()
        .then(|| client_rect(hwnd))
}

fn window() -> Option<HWND> {
    let value = WINDOW.load(Ordering::Relaxed);
    (value != 0).then_some(HWND(value as *mut _))
}

/// Notes what the pointer rests on and asks for its card.
fn ask(hwnd: HWND, spot: &Spot) {
    *HOVERED.lock().unwrap() = Some(placed(hwnd, spot));
    CARD.store(true, Ordering::Relaxed);
    super::emit(DesktopMonitorEvent::Rest);
}

fn spot_at([x, y]: [i32; 2]) -> Option<Spot> {
    SPOTS
        .lock()
        .unwrap()
        .iter()
        .find(|spot| {
            let [left, top, right, bottom] = spot.rect;
            (left..right).contains(&x) && (top..bottom).contains(&y)
        })
        .cloned()
}

fn placed(hwnd: HWND, spot: &Spot) -> Placed {
    let window = client_rect(hwnd);
    let [left, top, right, bottom] = spot.rect;
    Placed {
        reading: spot.reading.clone(),
        part: [
            window[0] + left,
            window[1] + top,
            window[0] + right,
            window[1] + bottom,
        ],
        window,
    }
}

/// The client area on screen, physical pixels.
fn client_rect(hwnd: HWND) -> [i32; 4] {
    let origin = super::client_origin(hwnd);
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut client) };
    [
        origin.x,
        origin.y,
        origin.x + client.right,
        origin.y + client.bottom,
    ]
}

/// A point of the client area from a pointer message's `LPARAM`.
fn point(l: LPARAM) -> [i32; 2] {
    [
        i32::from((l.0 & 0xffff) as u16 as i16),
        i32::from(((l.0 >> 16) & 0xffff) as u16 as i16),
    ]
}
