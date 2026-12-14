//! Optional host instrumentation. Only the thread that installed the hook
//! reports work. Device recovery and the probe can also run on other threads.
use std::cell::{Cell, RefCell};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_ENTERMENULOOP, WM_ENTERSIZEMOVE, WM_EXITMENULOOP, WM_EXITSIZEMOVE,
};

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage {
    Idle,
    Dispatch,
    Frame,
    Present,
    Commit,
    Device,
    Recovery,
    Ready,
    TrayRect,
    WindowRelaunch,
}

#[derive(Clone, Copy)]
pub enum Milestone {
    DeviceReady,
    WindowCreated,
}

thread_local! {
    static STAGE: Cell<Option<fn(Stage)>> = const { Cell::new(None) };
    static MILESTONE: Cell<Option<fn(Milestone)>> = const { Cell::new(None) };
    static CURRENT: Cell<Stage> = const { Cell::new(Stage::Idle) };
    static MODAL: RefCell<Vec<Scope>> = const { RefCell::new(Vec::new()) };
}

pub fn observe_stages(stage: fn(Stage)) {
    STAGE.set(Some(stage));
}

pub fn observe_startup(milestone: fn(Milestone)) {
    MILESTONE.set(Some(milestone));
}

pub(crate) fn mark(milestone: Milestone) {
    if let Some(callback) = MILESTONE.get() {
        callback(milestone);
    }
}

#[must_use]
pub struct Scope(Option<Stage>);

impl Drop for Scope {
    #[inline]
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            CURRENT.set(previous);
            if let Some(callback) = STAGE.get() {
                callback(previous);
            }
        }
    }
}

/// Restore the enclosing frame or dispatch even on an early error return.
#[inline]
pub fn enter(stage: Stage) -> Scope {
    let previous = CURRENT.get();
    if previous == stage || (stage == Stage::Dispatch && previous != Stage::Idle) {
        return Scope(None);
    }
    if let Some(callback) = STAGE.get() {
        CURRENT.set(stage);
        callback(stage);
        Scope(Some(previous))
    } else {
        Scope(None)
    }
}

/// A subclass can consume a message before the window procedure sees it.
/// Let the window procedure alone own the modal boundaries, or a subclass
/// guard on the exit message would undo the resumed stage on return.
#[inline]
pub fn subclass_dispatch(msg: u32) -> Scope {
    match msg {
        WM_ENTERSIZEMOVE | WM_ENTERMENULOOP | WM_EXITSIZEMOVE | WM_EXITMENULOOP => Scope(None),
        _ => enter(Stage::Dispatch),
    }
}

/// Windows sends these notifications from inside the outer dispatch.
/// Suspend it before measuring the enter message, and resume it before
/// opening the exit message's scope so that no stale guard restores Idle.
#[inline]
pub(crate) fn window_dispatch(msg: u32) -> Scope {
    match msg {
        WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
            MODAL.with_borrow_mut(|stack| stack.push(enter(Stage::Idle)));
        }
        WM_EXITSIZEMOVE | WM_EXITMENULOOP => {
            drop(MODAL.with_borrow_mut(Vec::pop));
        }
        _ => {}
    }
    enter(Stage::Dispatch)
}

#[inline]
pub(crate) fn commit<T>(call: impl FnOnce() -> T) -> T {
    let _stage = enter(Stage::Commit);
    call()
}

#[cfg(test)]
mod tests {
    use super::{
        CURRENT, Stage, WM_ENTERMENULOOP, WM_ENTERSIZEMOVE, WM_EXITMENULOOP, WM_EXITSIZEMOVE,
        enter, observe_stages, subclass_dispatch, window_dispatch,
    };

    #[test]
    fn move_and_menu_loops_restore_the_outer_stage_after_inner_dispatches() {
        observe_stages(|_| {});
        let _frame = enter(Stage::Frame);
        drop(window_dispatch(WM_ENTERSIZEMOVE));
        assert!(CURRENT.get() == Stage::Idle);
        {
            let _message = window_dispatch(0);
            assert!(CURRENT.get() == Stage::Dispatch);
            drop(window_dispatch(WM_ENTERMENULOOP));
            assert!(CURRENT.get() == Stage::Idle);
            drop(window_dispatch(WM_EXITMENULOOP));
            assert!(CURRENT.get() == Stage::Dispatch);
        }
        assert!(CURRENT.get() == Stage::Idle);
        {
            let _subclass = subclass_dispatch(WM_EXITSIZEMOVE);
            drop(window_dispatch(WM_EXITSIZEMOVE));
        }
        assert!(CURRENT.get() == Stage::Frame);
    }
}
