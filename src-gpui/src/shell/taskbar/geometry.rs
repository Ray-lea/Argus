//! The layout of the shell's taskbar, as its windows tell it, and the rooms
//! along it that the monitor may take.
use super::{WINDOW_CLASS, parts};
use crate::settings::TaskbarPlace;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetWindowRgnBox, RGN_ERROR};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

pub(super) fn windows11() -> bool {
    super::super::os_build().is_some_and(|build| build >= 22000)
}

/// The physical pixels of a window, as left, top, right, bottom.
pub(super) fn rect_of(window: HWND) -> Option<[i32; 4]> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some([rect.left, rect.top, rect.right, rect.bottom])
}

/// The part of a window's rect its window region leaves visible, screen
/// pixels: the region's own pixels count from the window's top left, so
/// they move with `rect`. Windows 11's taskbar window is taller than the
/// shell shows it, at 150% or 200% scaling: a buffer above (before, on a
/// vertical one) the strip its readings share, cut away by `SetWindowRgn`
/// (GitHub issue 1169). A monitor that takes the window's rect for its
/// place would reach into the buffer, and be clipped away with it.
pub(super) fn visible_rect(window: HWND, rect: [i32; 4]) -> [i32; 4] {
    let mut region = RECT::default();
    let kind = unsafe { GetWindowRgnBox(window, &mut region) };
    if kind == RGN_ERROR {
        return rect;
    }
    clipped_rect(rect, [region.left, region.top, region.right, region.bottom])
}

/// The part of a window's rect its region box leaves visible: the box's
/// own pixels count from the window's top left, and they clip it on every
/// side. An empty box leaves the window as its rect has it.
fn clipped_rect(rect: [i32; 4], region: [i32; 4]) -> [i32; 4] {
    if region[2] <= region[0] || region[3] <= region[1] {
        return rect;
    }
    [
        rect[0].max(rect[0] + region[0]),
        rect[1].max(rect[1] + region[1]),
        rect[2].min(rect[0] + region[2]),
        rect[3].min(rect[1] + region[3]),
    ]
}

/// The first band of a classic taskbar's strip after its task buttons, in the
/// same row, screen pixels: a toolbar, or the language bar docked in the
/// taskbar (GitHub issue 655). Explorer lays the buttons out anew to end
/// before it, which may be about where the monitor narrowed them: taken for
/// its own narrowing, the buttons' end by the tray would still lie under the
/// band. Each band's window is a child of the strip, shown by its own style
/// as `leading` reads the taskbar's own windows. Only the shell's bands count,
/// which run in the strip's process (the language bar's too): TrafficMonitor
/// makes its window a child of the strip as well, right after the buttons, and
/// moves it whenever their length changes. The room ending before it would
/// narrow them again and again, until none is left (issues 784 and 1177).
pub(super) fn next_band(strip: HWND, buttons: HWND, axis: usize) -> Option<[i32; 4]> {
    let tasks = rect_of(buttons)?;
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(strip, Some(&mut owner)) };
    if owner == 0 {
        return None;
    }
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
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        if band_after_buttons(tasks, rect, axis, owner == process)
            && first.is_none_or(|first| rect[axis] < first[axis])
        {
            first = Some(rect);
        }
    }
    first
}

/// Whether a window of the buttons' strip is a band after them in their row:
/// the shell's own (`owned`), and starting no sooner than they end. While
/// Explorer lays the strip out anew, a band may still lie within the buttons'
/// span, where it cannot end the room yet.
fn band_after_buttons(tasks: [i32; 4], rect: [i32; 4], axis: usize, owned: bool) -> bool {
    let across = 1 - axis;
    owned
        && tasks[axis + 2] > tasks[axis]
        && rect[axis] >= tasks[axis + 2]
        && rect[axis + 2] > rect[axis]
        && rect[across + 2] > rect[across]
        && rect[across] < tasks[across + 2]
        && rect[across + 2] > tasks[across]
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
    pub(super) classic_buttons: Option<(HWND, HWND)>,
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
    pub(super) content: Option<HWND>,
    /// On Windows 11, no such content window was found: a classic taskbar
    /// restored by a tool, or the system's own taskbar in a window this
    /// does not know (`laid_out_classic`), whose windows the layout log
    /// names.
    pub content_missing: bool,
    /// Where those lie, once read (`parts`).
    pub parts: Option<parts::Parts>,
}

impl Geometry {
    pub(super) fn read(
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
        // The stand-in is a Windows 11 taskbar with centred buttons and no
        // widgets, whatever the system.
        let (content, classic_buttons) = if stand_in {
            (None, None)
        } else {
            drawn_by(host, primary, on_windows11)
        };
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
            content_missing: on_windows11 && content.is_none(),
            parts: None,
        }
    }

    /// The place the monitor takes on this taskbar: the one `chosen`, or
    /// the taskbar's usual one.
    pub(super) fn place(&self, chosen: Option<TaskbarPlace>) -> TaskbarPlace {
        chosen.unwrap_or_else(|| TaskbarPlace::usual(self.windows11 && self.centred))
    }

    /// The taskbar is taller than wide: on the left or right of its display.
    pub fn vertical(&self) -> bool {
        self.bar[3] - self.bar[1] > self.bar[2] - self.bar[0]
    }

    /// Window (the tray's, or the clock's that stands for it) and first
    /// tray button, in screen pixels along the taskbar. At sign-in the XAML
    /// tray can grow ahead of its window. Check the button against the
    /// current bar and the task buttons read with it.
    pub(super) fn tray_edges(&self, axis: usize) -> (Option<i32>, Option<i32>) {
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

/// What draws the buttons of the shell's taskbar `host`: the content window
/// of Windows 11's own, or the container and task buttons of a classic one.
/// Neither where the system's own taskbar draws them in a window this does
/// not know (`Geometry::content_missing`).
pub(super) fn drawn_by(
    host: HWND,
    primary: bool,
    on_windows11: bool,
) -> (Option<HWND>, Option<(HWND, HWND)>) {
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
    let classic = if content.is_some() {
        None
    } else {
        classic_task_buttons(host, primary).filter(|&(_, buttons)| {
            laid_out_classic(on_windows11, classic_list_shown(buttons, primary))
        })
    };
    (content, classic)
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

pub(super) fn note_tray_edge(window: i32, uia: i32, end: i32) {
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
pub(super) fn child_classes(host: HWND) -> String {
    let mut classes = Vec::new();
    let mut next = unsafe { GetWindow(host, GW_CHILD) }.ok();
    while let Some(window) = next.filter(|_| classes.len() < 16) {
        next = unsafe { GetWindow(window, GW_HWNDNEXT) }.ok();
        let name = class_of(window);
        if !name.is_empty() {
            classes.push(name);
        }
    }
    classes.join(",")
}

pub(super) fn class_of(window: HWND) -> String {
    let mut name = [0u16; 96];
    let len = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..len.max(0) as usize])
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
/// its end (by the tray) when `at_end`, else at its start. A room that
/// `narrows` is the classic task buttons' own, made by narrowing them
/// (`ClassicSpace`); the others are free space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    pub start: i32,
    pub end: i32,
    pub at_end: bool,
    pub narrows: bool,
}

impl Room {
    /// Where a monitor `length` long starts in it, `offset` from the end
    /// it lies at.
    pub(super) fn at(&self, length: i32, offset: i32) -> i32 {
        if self.at_end {
            self.end - offset - length
        } else {
            self.start + offset
        }
    }

    /// The side whose offset a monitor in it takes (`TaskbarOffsets`): the
    /// tray's at the room's end, the taskbar's start at its start.
    pub(super) fn side(&self) -> TaskbarPlace {
        if self.at_end {
            TaskbarPlace::Tray
        } else {
            TaskbarPlace::Start
        }
    }
}

/// The rooms along the taskbar the monitor may take, in the order tried,
/// each holding the readings that fit it. With Windows 11's buttons
/// centred: the free space before them (the taskbar's start, past the
/// widgets button: `TaskbarPlace::Start`) and after them (by the tray), the
/// one asked for first and the other should it hold no reading. Centred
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
        if !(classic && place == TaskbarPlace::Start) {
            return vec![by_tray];
        }
        let leading = geometry.leading.map(along);
        let before_start = start
            .map(|(start, _)| Room {
                start: leading.map_or(gap, |(_, end)| end + gap),
                end: start - gap,
                at_end: false,
                narrows: false,
            })
            .filter(|room| room.end > room.start);
        // The start button at the taskbar's start: the same room, the
        // buttons giving up their start. Only this one is tried: by the
        // tray, they would give up as much.
        let Some(before_start) = before_start else {
            return vec![Room {
                at_end: false,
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
    };
    let mut after = Room {
        start: start.map_or(0, |(start, _)| length - start + gap),
        end: tray,
        at_end: true,
        narrows: false,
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
    if place == TaskbarPlace::Start {
        vec![before, after]
    } else {
        vec![after, before]
    }
}

#[cfg(test)]
mod tests {
    use super::{Geometry, Room, clipped_rect, rooms};
    use crate::settings::TaskbarPlace;
    use crate::shell::taskbar::parts::Parts;
    use windows::Win32::Foundation::HWND;

    #[test]
    fn only_a_shell_band_beyond_the_buttons_can_limit_the_room() {
        use super::band_after_buttons as accept;
        let tasks = [-1800, 1360, -300, 1440];
        assert!(!accept(tasks, [-1780, 1360, -320, 1440], 0, true));
        assert!(!accept(tasks, [-301, 1360, -100, 1440], 0, true));
        assert!(accept(tasks, [-300, 1360, -100, 1440], 0, true));
        assert!(!accept(tasks, [-300, 1360, -100, 1440], 0, false));
        assert!(!accept(tasks, [-300, 1280, -100, 1360], 0, true));
        assert!(accept([0, 80, 64, 600], [0, 600, 64, 680], 1, true));
        assert!(!accept([0, 80, 64, 600], [0, 592, 64, 680], 1, true));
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
    fn with_no_place_chosen_only_windows_11_with_centred_buttons_starts_at_the_start() {
        let centred = geometry();
        assert!(centred.windows11 && centred.centred);
        assert_eq!(centred.place(None), TaskbarPlace::Start);
        // A vertical one likewise, at its top.
        let vertical = Geometry {
            bar: [0, 0, 48, 1080],
            ..centred
        };
        assert_eq!(vertical.place(None), TaskbarPlace::Start);
        let left = Geometry {
            centred: false,
            ..centred
        };
        assert_eq!(left.place(None), TaskbarPlace::Tray);
        // Windows 10's, and a classic one on Windows 11.
        let classic = Geometry {
            windows11: false,
            centred: false,
            ..centred
        };
        assert_eq!(classic.place(None), TaskbarPlace::Tray);
        // A place chosen holds on every taskbar.
        for taskbar in [centred, vertical, left, classic] {
            for chosen in [TaskbarPlace::Tray, TaskbarPlace::Start] {
                assert_eq!(taskbar.place(Some(chosen)), chosen);
            }
        }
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
        };
        let after = Room {
            start: 2560 - 796 + 4,
            end: 2043,
            at_end: true,
            narrows: false,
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
        };
        // The start button at the taskbar's start: the room the buttons give
        // up, by the tray or at its start.
        assert_eq!(rooms(&g, TaskbarPlace::Tray), [by_tray]);
        assert_eq!(
            rooms(&g, TaskbarPlace::Start),
            [Room {
                at_end: false,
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
        };
        // No room above the tray: as much after the buttons as before them
        // would reach past it.
        let pushed = Room {
            start: 1440 - 161 + 4,
            end: 920,
            at_end: true,
            narrows: false,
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
            (above.side(), top.side()),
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

    /// Windows 11 at 200% scaling keeps a buffer of 48 pixels above the
    /// taskbar's readings, clipped away by the window's region (issue 1169).
    #[test]
    fn a_region_cut_above_the_readings_leaves_them_the_shown_strip() {
        let window = [0, 1456, 2560, 1600];
        let region = [0, 48, 2560, 144];
        assert_eq!(clipped_rect(window, region), [0, 1504, 2560, 1600]);
        // A vertical taskbar's buffer comes before its readings.
        let vertical = [0, 0, 144, 2560];
        assert_eq!(
            clipped_rect(vertical, [48, 0, 144, 2560]),
            [48, 0, 144, 2560]
        );
        // The region shown whole (or none at all) leaves the window as it
        // lies.
        assert_eq!(clipped_rect(window, [0, 0, 2560, 144]), window);
        // An empty region's box is not shown, and clips nothing.
        assert_eq!(clipped_rect(window, [0, 0, 0, 0]), window);
        assert_eq!(clipped_rect(window, [10, 10, 10, 10]), window);
    }
}
