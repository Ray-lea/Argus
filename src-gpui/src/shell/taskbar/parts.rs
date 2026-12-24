//! The parts of a Windows 11 taskbar that the shell draws in its own content
//! rather than in windows of their own: the start button with the task
//! buttons after it, the widgets button, and the notification area's buttons
//! with the clock. Only UI Automation tells where they lie, and the monitor
//! keeps clear of them: task buttons showing their labels can reach the tray
//! (#299), the tray may grow ahead of its window at sign-in (#316), and
//! another display's taskbar ends in a clock of its own width with no
//! notification area window to measure (#267).
//!
//! Searching the content's elements walks them all in Explorer, some ten
//! milliseconds; reading where one found lies takes a fraction of one. So
//! the elements are found once, and again only now and then, when the shell
//! settings changed or one went away: the group holding the start button
//! and the task buttons (`TaskbarFrameRepeater`, which bounds them however
//! far their labels take them) with the start button, the widgets button,
//! and the notification area's first button. The group holds the widgets
//! button too, first while the buttons are centred and last otherwise: the
//! task buttons then end at the button before it. Later builds (26300.10253,
//! 29728) lay the notification area's buttons and the clock in that group
//! too, which then reaches the taskbar's end: there the task buttons and the
//! tray are each told apart by their classes, all the group's children read
//! in one call (`Automation::split`). Reading crosses into Explorer, which may be busy,
//! so it runs on a thread of its own (`argus-taskbar-parts`), only while the
//! monitor sits on such a taskbar: when asked, then every `EVERY`. A reading
//! that changed wakes the monitor's thread to lay itself out again. Nothing
//! is read of a task button: its name and id tell its window and program.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest,
    IUIAutomationCondition, IUIAutomationElement, IUIAutomationTreeWalker, TreeScope,
    TreeScope_Children, TreeScope_Descendants, UIA_AutomationIdPropertyId,
    UIA_BoundingRectanglePropertyId, UIA_ClassNamePropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::Interface;

/// How often a taskbar is read again while the monitor sits on it: its
/// buttons come, go and change their labels' widths without telling.
const EVERY: Duration = Duration::from_secs(1);
/// Readings before the elements are searched for again, should the shell
/// have built its content anew without them going away: half a minute.
const SEARCH_EVERY: u32 = 30;
/// Readings before the notification area's first button is looked for
/// again, should one have come before it: five seconds.
const TRAY_EVERY: u32 = 5;
/// How long a call may wait on Explorer, milliseconds.
const TIMEOUT: u32 = 1_000;

/// Where the shell's parts of a taskbar lie, screen pixels; none of a part
/// not found or not showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Parts {
    /// From the start button to the last task button (or the button that
    /// opens those that do not fit), with the search and task view buttons
    /// between; only those past `kept` where it is known.
    pub buttons: Option<[i32; 4]>,
    /// The start button and those beside it (the search, task view and
    /// widgets buttons may be), where a tool such as Windhawk's "Start button
    /// always on the left" keeps them at the start of a taskbar whose other
    /// buttons are centred, apart from those (#656).
    pub kept: Option<[i32; 4]>,
    /// The start button itself. The shell's `Start` window, meant to lie
    /// over it, may lie at the taskbar's start instead for a while
    /// (26300.10251, on another display's taskbar).
    pub start: Option<[i32; 4]>,
    /// The widgets button.
    pub widgets: Option<[i32; 4]>,
    /// Where the notification area starts: its first button, or all its
    /// buttons as one where they lie in the group of task buttons.
    pub tray: Option<[i32; 4]>,
}

/// What the monitor's thread asks: which taskbar content to read, and whom
/// to wake with what message when the reading changed.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Ask {
    /// The taskbar's content window (`DesktopWindowContentBridge`); none
    /// while the monitor sits on no such taskbar.
    content: isize,
    wake: isize,
    message: u32,
    /// Where the taskbar lies, screen pixels, when its buttons are centred:
    /// a start button read at its start may be kept apart from them
    /// (`Parts::kept`).
    centred: Option<[i32; 4]>,
    /// Search for the elements now rather than read those found.
    fresh: bool,
    quit: bool,
}

#[derive(Default)]
struct Inner {
    ask: Mutex<Ask>,
    asked: Condvar,
    /// The last reading, and of which content window.
    read: Mutex<Option<(isize, Parts)>>,
}

/// Reads the parts of the taskbar the monitor sits on, on a thread of its
/// own, started at the first ask.
#[derive(Default)]
pub(super) struct Reader {
    inner: Arc<Inner>,
    started: bool,
    /// The thread could not be started: no reading.
    failed: bool,
}

impl Reader {
    /// Asks for the parts of the taskbar whose content window is `content`
    /// (none: no taskbar to read), lying at `centred` when its buttons are
    /// centred, waking `wake` with `message` when they changed; the parts as
    /// last read of that taskbar, if any yet.
    pub(super) fn watch(
        &mut self,
        content: Option<HWND>,
        centred: Option<[i32; 4]>,
        wake: HWND,
        message: u32,
    ) -> Option<Parts> {
        let content = content.map_or(0, |window| window.0 as isize);
        {
            let mut ask = self.inner.ask.lock().unwrap();
            let next = Ask {
                content,
                wake: wake.0 as isize,
                message,
                centred,
                fresh: ask.fresh || ask.content != content,
                quit: false,
            };
            if *ask != next {
                *ask = next;
                self.inner.asked.notify_all();
            }
        }
        if content != 0 && !self.started && !self.failed {
            let inner = self.inner.clone();
            match std::thread::Builder::new()
                .name("argus-taskbar-parts".into())
                .spawn(move || run(&inner))
            {
                Ok(_) => self.started = true,
                Err(_) => {
                    self.failed = true;
                    argus_core::diagnostics::warn("taskbar parts", "thread could not start");
                }
            }
        }
        let read = *self.inner.read.lock().unwrap();
        read.filter(|(of, _)| *of == content && content != 0)
            .map(|(_, parts)| parts)
    }

    /// Reads no taskbar: the monitor left its own.
    pub(super) fn rest(&mut self) {
        let mut ask = self.inner.ask.lock().unwrap();
        if ask.content != 0 {
            ask.content = 0;
            self.inner.asked.notify_all();
        }
    }

    /// Searches the taskbar again now: the shell's settings changed, and
    /// with them maybe which parts show.
    pub(super) fn refresh(&self) {
        let mut ask = self.inner.ask.lock().unwrap();
        ask.fresh = true;
        self.inner.asked.notify_all();
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.inner.ask.lock().unwrap().quit = true;
        self.inner.asked.notify_all();
    }
}

fn run(inner: &Inner) {
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let automation = Automation::new();
    if automation.is_none() {
        argus_core::diagnostics::warn("taskbar parts", "UI Automation unavailable");
    }
    let mut found = None;
    let mut ask = inner.ask.lock().unwrap();
    loop {
        if ask.quit {
            break;
        }
        let Some(automation) = automation
            .as_ref()
            .filter(|_| ask.content != 0 && argus_core::standby::active().is_some())
        else {
            found = None;
            *inner.read.lock().unwrap() = None;
            ask = inner.asked.wait(ask).unwrap();
            continue;
        };
        let asked = *ask;
        ask.fresh = false;
        drop(ask);
        let parts = automation.read(&mut found, asked.content, asked.centred, asked.fresh);
        let next = parts.map(|parts| (asked.content, parts));
        let changed = {
            let mut read = inner.read.lock().unwrap();
            std::mem::replace(&mut *read, next) != next
        };
        if changed && asked.wake != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(asked.wake as _)),
                    asked.message,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        ask = inner.ask.lock().unwrap();
        if !ask.quit && !ask.fresh && ask.content == asked.content {
            ask = inner.asked.wait_timeout(ask, EVERY).unwrap().0;
        }
    }
    drop(ask);
    drop(found);
    drop(automation);
    if initialized {
        unsafe { CoUninitialize() };
    }
}

/// The elements of a taskbar's content found by a search.
struct Found {
    content: isize,
    /// The group of buttons, and the start button in it.
    buttons: Option<IUIAutomationElement>,
    start: Option<IUIAutomationElement>,
    widgets: Option<IUIAutomationElement>,
    /// The element holding the notification area's buttons, and the first
    /// of them.
    site: Option<IUIAutomationElement>,
    tray: Option<IUIAutomationElement>,
    /// The notification area's buttons lie in the group of buttons, not
    /// beside it: both are read from the group's children.
    merged: bool,
    readings: u32,
}

/// UI Automation, with what a search asks of it made once.
struct Automation {
    automation: IUIAutomation,
    /// Searches every element, not only those UI Automation counts as
    /// controls: the group of buttons is not one.
    raw: IUIAutomationCacheRequest,
    /// As `raw`, bringing each element's place and class along: the
    /// group's children read in one call. Not their names or ids, which
    /// tell a task button's window and program.
    placed: IUIAutomationCacheRequest,
    any: IUIAutomationCondition,
    walker: IUIAutomationTreeWalker,
    buttons: IUIAutomationCondition,
    start: IUIAutomationCondition,
    widgets: IUIAutomationCondition,
    site: IUIAutomationCondition,
    tray: IUIAutomationCondition,
}

impl Automation {
    fn new() -> Option<Self> {
        unsafe {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            if let Ok(bounded) = automation.cast::<IUIAutomation2>() {
                let _ = bounded.SetConnectionTimeout(TIMEOUT);
                let _ = bounded.SetTransactionTimeout(TIMEOUT);
            }
            let raw = automation.CreateCacheRequest().ok()?;
            raw.SetTreeFilter(&automation.RawViewCondition().ok()?)
                .ok()?;
            let placed = raw.Clone().ok()?;
            placed.AddProperty(UIA_BoundingRectanglePropertyId).ok()?;
            placed.AddProperty(UIA_ClassNamePropertyId).ok()?;
            let id = |id: &str| {
                automation.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id))
            };
            let tray = automation
                .CreateOrCondition(&id("SystemTrayIcon").ok()?, &id("NotifyItemIcon").ok()?)
                .ok()?;
            Some(Self {
                walker: automation.RawViewWalker().ok()?,
                buttons: id("TaskbarFrameRepeater").ok()?,
                start: id("StartButton").ok()?,
                widgets: id("WidgetsButton").ok()?,
                site: automation
                    .CreatePropertyCondition(
                        UIA_ClassNamePropertyId,
                        &VARIANT::from("Windows.UI.Input.InputSite.WindowClass"),
                    )
                    .ok()?,
                tray,
                raw,
                placed,
                any: automation.CreateTrueCondition().ok()?,
                automation,
            })
        }
    }

    /// Reads the parts of the taskbar content window `content`, with the
    /// elements `found` before, searched for anew when asked (`search`), when
    /// due, or when one went away; none when it could not be read.
    fn read(
        &self,
        found: &mut Option<Found>,
        content: isize,
        centred: Option<[i32; 4]>,
        search: bool,
    ) -> Option<Parts> {
        let due = found
            .as_ref()
            .is_none_or(|found| found.content != content || found.readings >= SEARCH_EVERY);
        if search || due {
            *found = self.search(content);
        }
        if let Some(parts) = found.as_mut().and_then(|found| self.parts(found, centred)) {
            return Some(parts);
        }
        // One went away: search once more.
        *found = self.search(content);
        found.as_mut().and_then(|found| self.parts(found, centred))
    }

    fn search(&self, content: isize) -> Option<Found> {
        unsafe {
            let root = self.automation.ElementFromHandle(HWND(content as _)).ok()?;
            let site = self.first(&root, TreeScope_Children, &self.site);
            let beside = site
                .as_ref()
                .and_then(|site| self.first(site, TreeScope_Children, &self.tray));
            let buttons = self.first(&root, TreeScope_Descendants, &self.buttons);
            let within = |condition| {
                buttons
                    .as_ref()
                    .and_then(|buttons| self.first(buttons, TreeScope_Children, condition))
            };
            let merged = beside.is_none() && within(&self.tray).is_some();
            let widgets = within(&self.widgets)
                .or_else(|| self.first(&root, TreeScope_Descendants, &self.widgets));
            Some(Found {
                content,
                start: within(&self.start),
                buttons,
                widgets,
                site,
                tray: beside,
                merged,
                readings: 0,
            })
        }
    }

    fn first(
        &self,
        within: &IUIAutomationElement,
        scope: TreeScope,
        condition: &IUIAutomationCondition,
    ) -> Option<IUIAutomationElement> {
        unsafe { within.FindFirstBuildCache(scope, condition, &self.raw) }.ok()
    }

    /// Where the elements found lie now, on a taskbar lying at `centred`
    /// when its buttons are centred; none when one went away.
    fn parts(&self, found: &mut Found, centred: Option<[i32; 4]>) -> Option<Parts> {
        found.readings += 1;
        if !found.merged && found.readings.is_multiple_of(TRAY_EVERY) {
            found.tray = found
                .site
                .as_ref()
                .and_then(|site| self.first(site, TreeScope_Children, &self.tray));
        }
        let group = place(found.buttons.as_ref())?;
        let widgets = place(found.widgets.as_ref())?;
        let start = place(found.start.as_ref())?;
        let mut parts = if found.merged {
            let (buttons, tray) = match (found.buttons.as_ref(), group) {
                (Some(within), Some(bounds)) => self.split(within, bounds, widgets)?,
                _ => (None, None),
            };
            Parts {
                buttons,
                start,
                widgets,
                tray,
                kept: None,
            }
        } else {
            let buttons = match (&found.buttons, group, widgets) {
                (Some(within), Some(_), Some(widgets)) => {
                    self.buttons_beside(found, within, widgets)?
                }
                (_, group, _) => group,
            };
            Parts {
                buttons,
                start,
                widgets,
                tray: place(found.tray.as_ref())?,
                kept: None,
            }
        };
        // Only a start button at a centred taskbar's start may be kept apart
        // from the others: the group's children are read then alone.
        if let (Some(bar), Some(start), Some(within)) = (centred, start, found.buttons.as_ref())
            && let Some(axis) = at_start(bar, start)
            && let Some((kept, others)) = self.kept_apart(within, start, axis)?
        {
            parts.kept = Some(kept);
            parts.buttons = Some(others);
        }
        Some(parts)
    }
}

impl Automation {
    /// Where the buttons in the group `within` lie apart from the widgets
    /// button there (`widgets`): from the start button, the group's first
    /// other one, to its last other one; none when one of those is not
    /// known, none twice when the start button went away.
    fn buttons_beside(
        &self,
        found: &Found,
        within: &IUIAutomationElement,
        widgets: [i32; 4],
    ) -> Option<Option<[i32; 4]>> {
        let Some(start) = place(found.start.as_ref())? else {
            return Some(None);
        };
        let last = unsafe { self.walker.GetLastChildElement(within) }.ok();
        let mut at = place(last.as_ref()).flatten();
        if at == Some(widgets) {
            let before =
                last.and_then(|last| unsafe { self.walker.GetPreviousSiblingElement(&last) }.ok());
            at = place(before.as_ref()).flatten();
        }
        Some(at.map(|last| {
            [
                start[0].min(last[0]),
                start[1].min(last[1]),
                start[2].max(last[2]),
                start[3].max(last[3]),
            ]
        }))
    }

    /// Where the task buttons and the notification area's buttons lie in
    /// the group `within` that holds both (`bounds`, where it lies), the
    /// widgets button there (`widgets`) apart; none when a child could not
    /// be read.
    fn split(
        &self,
        within: &IUIAutomationElement,
        bounds: [i32; 4],
        widgets: Option<[i32; 4]>,
    ) -> Option<Split> {
        unsafe {
            let all = within
                .FindAllBuildCache(TreeScope_Children, &self.any, &self.placed)
                .ok()?;
            let count = all.Length().ok()?;
            let mut children = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
            for index in 0..count {
                let child = all.GetElement(index).ok()?;
                let class = child.CachedClassName().ok()?;
                let tray = String::from_utf16_lossy(&class).starts_with(TRAY_PREFIX);
                let RECT {
                    left,
                    top,
                    right,
                    bottom,
                } = child.CachedBoundingRectangle().ok()?;
                children.push((tray, [left, top, right, bottom]));
            }
            Some(split_group(bounds, widgets, children))
        }
    }

    /// Where the buttons of the group `within` lie when its start button
    /// (`start`) is kept apart from the others along `axis`: those kept
    /// with it, and the others (`split_kept`); none when nothing parts
    /// them, none twice when a child could not be read.
    fn kept_apart(
        &self,
        within: &IUIAutomationElement,
        start: [i32; 4],
        axis: usize,
    ) -> Option<Option<([i32; 4], [i32; 4])>> {
        unsafe {
            let all = within
                .FindAllBuildCache(TreeScope_Children, &self.any, &self.placed)
                .ok()?;
            let count = all.Length().ok()?;
            let mut children = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
            for index in 0..count {
                let child = all.GetElement(index).ok()?;
                let class = child.CachedClassName().ok()?;
                if String::from_utf16_lossy(&class).starts_with(TRAY_PREFIX) {
                    continue;
                }
                let RECT {
                    left,
                    top,
                    right,
                    bottom,
                } = child.CachedBoundingRectangle().ok()?;
                children.push([left, top, right, bottom]);
            }
            Some(split_kept(start, axis, children))
        }
    }
}

/// The axis along a centred taskbar lying at `bar` (0 across, 1 down) when
/// its start button lies at its start (`start`): no further from it than
/// the button is long, as where a tool keeps it there.
fn at_start(bar: [i32; 4], start: [i32; 4]) -> Option<usize> {
    let axis = usize::from(bar[3] - bar[1] > bar[2] - bar[0]);
    (start[axis] - bar[axis] < start[axis + 2] - start[axis]).then_some(axis)
}

/// Splits the buttons of a group whose start button (`start`) a tool may
/// keep at the taskbar's start, apart from the others centred (the group's
/// children, `children`, where each lies along `axis`): those from the start
/// button to the first gap after it, and those past that gap, each as one
/// span; none when no gap parts them, as when the tool lets the others
/// push the start button along, or keeps nothing apart. Buttons in a row
/// may leave a few pixels between them: a gap narrower than half the start
/// button parts nothing (such a tool keeps the start button apart only with
/// room for it to spare).
fn split_kept(
    start: [i32; 4],
    axis: usize,
    children: impl IntoIterator<Item = [i32; 4]>,
) -> Option<([i32; 4], [i32; 4])> {
    let join = |a: [i32; 4], b: [i32; 4]| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    };
    let mut children: Vec<_> = children
        .into_iter()
        .filter(|rect| rect[2] > rect[0] && rect[3] > rect[1])
        .collect();
    children.sort_by_key(|rect| rect[axis]);
    let slack = (start[axis + 2] - start[axis]) / 2;
    let mut kept = start;
    let mut others = children.into_iter().skip_while(|&rect| {
        let beside = rect[axis] <= kept[axis + 2] + slack;
        if beside {
            kept = join(kept, rect);
        }
        beside
    });
    let first = others.next()?;
    let others = others.fold(first, join);
    Some((kept, others))
}

/// The prefix of the classes of the notification area's buttons, the clock
/// and the show desktop button among them (`SystemTray.NormalButton`,
/// `SystemTray.OmniButtonLeft`, …).
const TRAY_PREFIX: &str = "SystemTray.";

/// Where the task buttons and the tray's buttons lie, each as one span.
type Split = (Option<[i32; 4]>, Option<[i32; 4]>);

/// Splits the children of a group of buttons that holds the notification
/// area's too, each read as whether it is one of the tray's and where it
/// lies: the task buttons from the start button on, and the tray's buttons,
/// each as one span. Children are not in the order they show, so each span
/// takes in all of its own. The widgets button, and children that do not
/// show or lie outside the group (`bounds`), take no part.
fn split_group(
    bounds: [i32; 4],
    widgets: Option<[i32; 4]>,
    children: impl IntoIterator<Item = (bool, [i32; 4])>,
) -> Split {
    let mut buttons: Option<[i32; 4]> = None;
    let mut tray: Option<[i32; 4]> = None;
    for (in_tray, rect) in children {
        let shows = rect[2] > rect[0] && rect[3] > rect[1];
        let inside = (0..2).all(|i| bounds[i] <= rect[i] && rect[i + 2] <= bounds[i + 2]);
        if !shows || !inside || (!in_tray && Some(rect) == widgets) {
            continue;
        }
        let span = if in_tray { &mut tray } else { &mut buttons };
        *span = Some(span.map_or(rect, |span| {
            [
                span[0].min(rect[0]),
                span[1].min(rect[1]),
                span[2].max(rect[2]),
                span[3].max(rect[3]),
            ]
        }));
    }
    (buttons, tray)
}

/// Where `element` lies: none when there is no element, or it does not
/// show; none twice when it went away.
fn place(element: Option<&IUIAutomationElement>) -> Option<Option<[i32; 4]>> {
    let Some(element) = element else {
        return Some(None);
    };
    let RECT {
        left,
        top,
        right,
        bottom,
    } = unsafe { element.CurrentBoundingRectangle() }.ok()?;
    Some((right > left && bottom > top).then_some([left, top, right, bottom]))
}

#[cfg(test)]
mod tests {
    use super::{at_start, split_group, split_kept};

    /// A child along a taskbar 2112 to 2160 down the screen.
    fn at(tray: bool, from: i32, to: i32) -> (bool, [i32; 4]) {
        (tray, [from, 2112, to, 2160])
    }

    #[test]
    fn a_group_holding_the_tray_splits_into_task_buttons_and_tray() {
        // Build 29728, centred, as read: the start and search buttons and
        // eighteen task buttons, then the tray's buttons out of order (one
        // read last lies between the first two), up to show desktop.
        let mut children = vec![at(false, 1480, 1525), at(false, 1525, 1569)];
        children.extend((0..18).map(|i| at(false, 1569 + 44 * i, 1613 + 44 * i)));
        children.extend([
            at(true, 3202, 3234),
            at(true, 3266, 3298),
            at(true, 3630, 3654),
            at(true, 3828, 3840),
            at(true, 3234, 3266),
        ]);
        let bounds = [1480, 2112, 3840, 2160];
        assert_eq!(
            split_group(bounds, None, children),
            (
                Some([1480, 2112, 2361, 2160]),
                Some([3202, 2112, 3840, 2160])
            )
        );
    }

    #[test]
    fn another_displays_group_ends_in_its_clock() {
        let bounds = [5054, 1828, 6396, 1876];
        let row = |from, to| [from, 1828, to, 1876];
        let children = [
            (false, row(5054, 5099)),
            (false, row(5099, 5143)),
            (false, row(5143, 5187)),
            (true, row(6295, 6364)),
            (true, row(6368, 6392)),
        ];
        assert_eq!(
            split_group(bounds, None, children),
            (Some(row(5054, 5187)), Some(row(6295, 6392)))
        );
    }

    #[test]
    fn the_widgets_button_and_children_not_showing_take_no_part() {
        let bounds = [0, 2112, 3840, 2160];
        let widgets = [12, 2112, 172, 2160];
        let children = [
            (false, widgets),
            at(false, 1480, 1525),
            at(false, 1525, 1569),
            at(false, 1569, 1569),             // empty
            at(false, -44, 0),                 // outside the group
            (false, [3000, 2112, 3044, 2161]), // below it
            at(true, 3300, 3300),              // empty
        ];
        assert_eq!(
            split_group(bounds, Some(widgets), children),
            (Some([1480, 2112, 1569, 2160]), None)
        );
        assert_eq!(split_group(bounds, None, []), (None, None));
    }

    /// A button along a taskbar 1392 to 1440 down the screen.
    fn button(from: i32, to: i32) -> [i32; 4] {
        [from, 1392, to, 1440]
    }

    #[test]
    fn a_start_button_kept_at_the_start_splits_from_the_centred_buttons() {
        // Windhawk's "Start button always on the left" (#656): the start
        // button at the taskbar's start, the widgets button pinned after
        // it, the search button and six task buttons centred; children read
        // out of order.
        let start = button(0, 48);
        let mut children = vec![button(1124, 1168), start, button(48, 208)];
        children.extend((0..6).map(|i| button(1168 + 48 * i, 1216 + 48 * i)));
        let split = split_kept(start, 0, children.clone());
        assert_eq!(split, Some((button(0, 208), button(1124, 1456))));
        // The search and task view buttons kept beside the start button
        // too, a pixel apart.
        children.extend([button(209, 253), button(253, 297)]);
        assert_eq!(
            split_kept(start, 0, children).map(|(kept, _)| kept),
            Some(button(0, 297))
        );
    }

    #[test]
    fn buttons_in_a_row_keep_nothing_apart() {
        // The tool lets crowded buttons push the start button along, or
        // the buttons lie at the taskbar's start of their own: a few pixels
        // between, or none.
        let start = button(0, 48);
        let row = (0..20).map(|i| button(48 + 50 * i, 96 + 50 * i));
        assert_eq!(split_kept(start, 0, row.chain([start])), None);
        // Nothing but the start button, or nothing that shows.
        assert_eq!(split_kept(start, 0, [start, button(600, 600)]), None);
        // Down a vertical taskbar, along the other axis.
        let down = |from, to| [0, from, 48, to];
        assert_eq!(
            split_kept(down(0, 48), 1, [down(0, 48), down(400, 448)]),
            Some((down(0, 48), down(400, 448)))
        );
    }

    #[test]
    fn only_a_start_button_at_the_taskbars_start_may_be_kept() {
        let bar = [0, 1392, 2560, 1440];
        assert_eq!(at_start(bar, button(0, 48)), Some(0));
        assert_eq!(at_start(bar, button(12, 60)), Some(0));
        // Centred with the others.
        assert_eq!(at_start(bar, button(1076, 1124)), None);
        // Down a vertical taskbar on a display to the right.
        let bar = [2560, 0, 2608, 1440];
        assert_eq!(at_start(bar, [2560, 4, 2608, 52]), Some(1));
        assert_eq!(at_start(bar, [2560, 700, 2608, 748]), None);
    }

    /// Reads this desktop's taskbars (`ARGUS_TASKBAR_PARTS=<readings>`):
    /// how long a search and a reading take and what they found, for a
    /// look at a taskbar the tests cannot stand in for. Only reads.
    #[test]
    #[ignore]
    fn read_this_desktops_taskbars() {
        use super::Automation;
        use std::time::Instant;
        use windows::Win32::Foundation::RECT;
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowRect};
        use windows::core::{PCWSTR, w};
        let Some(count) = std::env::var("ARGUS_TASKBAR_PARTS")
            .ok()
            .and_then(|count| count.parse::<u32>().ok())
        else {
            return;
        };
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let automation = Automation::new().expect("UI Automation");
        let mut bars = Vec::new();
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut after = None;
            while let Ok(bar) = unsafe { FindWindowExW(None, after, class, PCWSTR::null()) } {
                bars.push(bar);
                after = Some(bar);
            }
        }
        let ms = |at: Instant| at.elapsed().as_secs_f64() * 1000.;
        for bar in bars {
            let content = unsafe {
                FindWindowExW(
                    Some(bar),
                    None,
                    w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                    PCWSTR::null(),
                )
            };
            let Ok(content) = content else {
                println!("taskbar {bar:?}: no content window");
                continue;
            };
            let at = Instant::now();
            let mut found = automation.search(content.0 as isize);
            let searched = ms(at);
            // Read as a centred taskbar's: a start button kept at its start
            // is read apart.
            let mut rect = RECT::default();
            let centred = unsafe { GetWindowRect(bar, &mut rect) }
                .ok()
                .map(|()| [rect.left, rect.top, rect.right, rect.bottom]);
            let mut took = Vec::new();
            let mut parts = None;
            for _ in 0..count.max(1) {
                let at = Instant::now();
                parts = found
                    .as_mut()
                    .and_then(|found| automation.parts(found, centred));
                took.push(ms(at));
            }
            took.sort_by(f64::total_cmp);
            println!(
                "taskbar {bar:?}: search {searched:.1} ms, reading median {:.2} ms, max {:.2} ms",
                took[took.len() / 2],
                took[took.len() - 1]
            );
            println!("  {parts:?}");
        }
    }
}
