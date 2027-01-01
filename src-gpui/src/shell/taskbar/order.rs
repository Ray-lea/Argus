//! Keeps the monitor above the taskbar's other child windows.
//!
//! The monitor lies over room that is part of the shell's own windows: the
//! strip of a classic taskbar's buttons reaches to the tray. Once anything
//! raises such a window, it covers the monitor, which then looks gone while
//! its place and its style stay as they were, until the check every half
//! second raises it again (issue 1194, tried on Windows 10 22H2). Where that
//! happened, the system tells of every change of order for a while, and the
//! monitor is back within milliseconds. Elsewhere nothing is listened to.
use super::*;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};

/// How long changes of order are listened to after the monitor was covered.
const WATCH: Duration = Duration::from_secs(600);
/// How often in a second the monitor is raised at once. Against a program
/// that keeps raising its own window in turn, the check has to do.
const PER_SECOND: u32 = 10;

#[derive(Default)]
pub(super) struct Order {
    hook: Option<HWINEVENTHOOK>,
    covered: Option<Instant>,
    /// The raises in the second begun then.
    raised: Option<(Instant, u32)>,
}

impl Order {
    /// The check found the monitor covered by the window `by`.
    pub(super) fn covered(&mut self, by: HWND, now: Instant) {
        self.covered = Some(now);
        if self.hook.is_some() {
            return;
        }
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_REORDER,
                EVENT_OBJECT_REORDER,
                None,
                Some(reordered),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        self.hook = (!hook.is_invalid()).then_some(hook);
        log::info!(
            target: "argus_taskbar",
            "taskbar monitor covered; by={}; listening={}",
            geometry::class_of(by),
            self.hook.is_some()
        );
    }

    /// Stops listening once the monitor has long stayed uncovered.
    pub(super) fn settle(&mut self, now: Instant) {
        if self
            .covered
            .is_some_and(|at| now.saturating_duration_since(at) >= WATCH)
        {
            self.rest();
        }
    }

    pub(super) fn rest(&mut self) {
        if let Some(hook) = self.hook.take() {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
        self.covered = None;
        self.raised = None;
    }

    /// Whether the monitor may be raised at once again.
    fn may_raise(&mut self, now: Instant) -> bool {
        let (began, count) = self
            .raised
            .filter(|(began, _)| now.saturating_duration_since(*began) < Duration::from_secs(1))
            .unwrap_or((now, 0));
        self.raised = Some((began, count + 1));
        count < PER_SECOND
    }
}

impl Drop for Order {
    fn drop(&mut self) {
        self.rest();
    }
}

/// The window of the taskbar's that lies over the monitor's `window`.
pub(super) fn covering(window: HWND) -> Option<HWND> {
    let own = rect_of(window)?;
    let mut above = unsafe { GetWindow(window, GW_HWNDPREV) }.ok();
    while let Some(sibling) = above {
        if unsafe { GetWindowLongPtrW(sibling, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0
            && rect_of(sibling)
                .is_some_and(|r| r[0] < own[2] && own[0] < r[2] && r[1] < own[3] && own[1] < r[3])
        {
            return Some(sibling);
        }
        above = unsafe { GetWindow(sibling, GW_HWNDPREV) }.ok();
    }
    None
}

impl Worker {
    /// The children of `parent` changed their order.
    pub(super) fn children_reordered(&mut self, parent: HWND, now: Instant) {
        let Some(window) = self.window else {
            return;
        };
        if self.host.as_ref().is_none_or(|host| host.window != parent)
            || covering(window).is_none()
            || !self.order.may_raise(now)
        {
            return;
        }
        unsafe {
            let _ = SetWindowPos(
                window,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        self.order.covered = Some(now);
    }
}

unsafe extern "system" fn reordered(
    _hook: HWINEVENTHOOK,
    _event: u32,
    parent: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    with_worker(|worker| worker.children_reordered(parent, Instant::now()));
}

#[cfg(test)]
mod tests {
    use super::{Order, PER_SECOND, WATCH};
    use std::time::{Duration, Instant};

    #[test]
    fn raising_at_once_is_limited_in_every_second() {
        let mut order = Order::default();
        let start = Instant::now();
        for second in 0..3 {
            let now = start + Duration::from_secs(second);
            let raised = (0..50).filter(|_| order.may_raise(now)).count();
            assert_eq!(raised, PER_SECOND as usize);
        }
    }

    #[test]
    fn listening_ends_once_the_monitor_has_long_stayed_uncovered() {
        let mut order = Order::default();
        let start = Instant::now();
        order.covered(Default::default(), start);
        assert!(order.hook.is_some());
        order.settle(start + WATCH / 2);
        assert!(order.hook.is_some());
        order.covered(Default::default(), start + WATCH / 2);
        order.settle(start + WATCH);
        assert!(order.hook.is_some());
        order.settle(start + WATCH / 2 + WATCH);
        assert!(order.hook.is_none());
    }
}
