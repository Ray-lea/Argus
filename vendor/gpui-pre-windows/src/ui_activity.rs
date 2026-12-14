//! Optional host instrumentation. Only the thread that installed the hook
//! reports milestones.
use std::cell::Cell;

#[derive(Clone, Copy)]
pub enum Milestone {
    DeviceReady,
    WindowCreated,
}

thread_local! {
    static MILESTONE: Cell<Option<fn(Milestone)>> = const { Cell::new(None) };
}

pub fn observe_startup(milestone: fn(Milestone)) {
    MILESTONE.set(Some(milestone));
}

pub(crate) fn mark(milestone: Milestone) {
    if let Some(callback) = MILESTONE.get() {
        callback(milestone);
    }
}
